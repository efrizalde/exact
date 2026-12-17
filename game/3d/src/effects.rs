//! Opt-in GPU effects for [`crate::Solids`]: GPU growth tracks, procedural wind
//! sway, animated surface FX, dithered opacity & distance range fading,
//! world-space grid, clearcoat, Fresnel rim, linear fog, and dusk horizon glow.

#[cfg(not(exact_baked_shaders))]
use exact_game_core::data::{find, Replaced};
use exact_game_core::{components, Owner, Tick, ViewId};
use exact_game_render_core::{Changes, PayloadId, Records, Registrar};

/// World atmosphere parameters evaluated in the GPU shader when
/// [`crate::Solids::effects`] is enabled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Atmosphere {
    /// Wind direction `(x, z)`, tip-sway strength in metres, and wave speed (rad/s).
    pub wind: [f32; 4],
    /// Warm sunrise/dusk horizon glow linear luminance (cd/m²).
    pub dusk_colour: [f32; 3],
    /// Horizon glow strength (`0.0` disables).
    pub dusk_strength: f32,
    /// Optional linear fog `(start_m, end_m, max_opacity)`; disabled when `end <= start`.
    pub linear_fog: [f32; 3],
    /// Simulation tick rate in Hz used to turn displayed ticks into seconds (default `60.0`).
    pub tick_hz: f32,
    /// Global Fresnel rim highlight linear luminance (cd/m²).
    pub rim_colour: [f32; 3],
    /// Global Fresnel rim strength (`0.0` disables global rim).
    pub rim_strength: f32,
    /// Procedural sunlit sky clouds: `[coverage (0..1), softness, drift_speed, scale]`.
    /// `coverage <= 0.0` disables clouds (default `0.0`).
    pub clouds: [f32; 4],
}

impl Default for Atmosphere {
    fn default() -> Self {
        Self {
            wind: [0.85, 0.52, 0.0, 2.2],
            dusk_colour: [14_000.0, 4_200.0, 1_400.0],
            dusk_strength: 0.0,
            linear_fog: [0.0, 0.0, 0.0],
            tick_hz: 60.0,
            rim_colour: [5_000.0, 4_600.0, 3_800.0],
            rim_strength: 0.0,
            clouds: [0.0, 0.45, 0.015, 0.45],
        }
    }
}

/// World-space triplanar procedural PBR surface pattern evaluated on the GPU
/// when [`crate::Solids::effects`] is enabled — zero external texture files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfacePattern {
    #[default]
    None = 0,
    /// Coursed ashlar masonry blocks with mortar joints and bevel bump.
    Stone = 1,
    /// Running-bond clay brickwork with recessed mortar and tonal breakup.
    Brick = 2,
    /// Timber floorboards / siding with wood grain and plank grooves.
    Planks = 3,
    /// Overlapping pitched roof shingles / clay tiles with shadow steps.
    Shingles = 4,
    /// Organic troweled plaster / stucco micro-variation and bump.
    Stucco = 5,
    /// Rounded cobblestone pavers with earthy mortar crevices.
    Cobble = 6,
    /// Dappled meadow turf and directional grass-blade breakup.
    Grass = 7,
    /// Animated dual-scroll reflective water ripples, depth tint, and sun sparkle.
    Water = 8,
    /// Continuous grain along world X for individually modelled boards.
    TimberX = 9,
    /// Continuous grain along world Y for posts.
    TimberY = 10,
    /// Continuous grain along world Z for individually modelled boards.
    TimberZ = 11,
}

/// GPU-animated procedural surface effect (zero per-tick CPU cost).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfaceEffect {
    #[default]
    None = 0,
    /// Continuous iridescent HSV colour cycle + soft emissive sheen.
    Rainbow = 1,
    /// Warm metallic sheen with sweeping golden glint.
    Gold = 2,
    /// Crackling electric cyan-white arcs.
    Shocked = 3,
}

/// GPU-evaluated smooth scale ramp evaluated from the renderer's displayed tick
/// and presentation phase — zero CPU scope wakes during growth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrowTrack {
    pub start_tick: u64,
    pub duration_ticks: u32,
    pub from_scale: f32,
    pub to_scale: f32,
}

impl GrowTrack {
    pub const fn new(start_tick: u64, duration_ticks: u32, from_scale: f32, to_scale: f32) -> Self {
        Self {
            start_tick,
            duration_ticks,
            from_scale,
            to_scale,
        }
    }

    pub const fn end_tick(self) -> Tick {
        Tick(self.start_tick.saturating_add(self.duration_ticks as u64))
    }
}

components! {
    looks: [Atmosphere],
}
pub use self::list as effects_list;

#[cfg(not(exact_baked_shaders))]
const WGSL: &str = crate::text::shader!("effects.wgsl");

#[derive(Default)]
pub(crate) struct Effects {
    atmo: Option<PayloadId>,
    held: Option<(Owner, Atmosphere)>,
    deadlines: Vec<(Option<ViewId>, Owner, Tick)>,
    animated_records: Vec<(Option<ViewId>, Owner, u32)>,
    pub(super) translucency: bool,
    patterns: u32,
    pub(super) no_dither_discard: bool,
}

pub(crate) struct Hooks {
    pub register: fn(&mut Effects, &mut Registrar<'_>, &mut Option<PayloadId>, &[u8; 128]),
    #[cfg(not(exact_baked_shaders))]
    pub text: fn(&Effects, bool, &mut String),
    pub sync: fn(&mut Effects, &Changes<'_>, &mut Records<'_>),
    pub note_record: fn(&mut Effects, Option<ViewId>, &Owner, u32, bool),
    pub forget_view: fn(&mut Effects, ViewId),
    pub until: fn(&Effects, ViewId) -> Option<Tick>,
}

pub(crate) fn hooks<const PATTERNS: bool>() -> &'static Hooks {
    &Hooks {
        register: Effects::register::<PATTERNS>,
        #[cfg(not(exact_baked_shaders))]
        text: Effects::text::<PATTERNS>,
        sync: Effects::sync,
        note_record: Effects::note_record,
        forget_view: Effects::forget_view,
        until: Effects::until,
    }
}

#[cfg(not(exact_baked_shaders))]
fn apply_translucency(text: &mut String) {
    text.push_str(TRANSLUCENCY_WGSL);
    *text = text
        .replaced("rim: f32,\n}", "rim: f32,\ntranslucency: f32,\n}")
        .replaced(
            "s.rim = m[7].w;",
            "s.rim = m[7].w;\ns.translucency = f32((fx_packed >> 19u) & 31u) / 31.0;",
        )
        .replaced(
            "if ((flags & 512u) != 0u) {\ns.rim = o[3].z;\n}",
            "if ((flags & 512u) != 0u) {\ns.rim = o[3].z;\n}\nif ((flags & 1024u) != 0u && (o[2].w < 0.0 || m[2].w == o[2].w)) {\ns.translucency = o[6].w;\n}",
        );
}

#[cfg(not(exact_baked_shaders))]
const TRANSLUCENCY_WGSL: &str = include_str!("translucency.wgsl");

impl Effects {
    // Overrides can change scale and strength, but never the registered pattern.
    pub(crate) fn include(&mut self, pattern: SurfacePattern) {
        use SurfacePattern::*;
        let branch = match pattern {
            None => return,
            TimberY | TimberZ => TimberX,
            other => other,
        };
        self.patterns |= 1 << branch as u32;
    }

    fn register<const PATTERNS: bool>(
        &mut self,
        r: &mut Registrar<'_>,
        light: &mut Option<PayloadId>,
        initial_light: &[u8; 128],
    ) {
        assert!(
            PATTERNS || self.patterns == 0,
            "a patterned material needs Solids::effects(): replace effects_without_patterns()"
        );
        r.look::<Atmosphere>();
        r.displayed_tick();
        r.deadline();
        if light.is_none() {
            *light = Some(r.payload_record(initial_light));
        }
        let atmo = r.payload_record(&encode(&Atmosphere::default()));
        r.shader_part(12, &[1, atmo.index()]);
        r.shader_part(22, &[self.patterns]);
        if self.translucency {
            r.shader_part(15, &[1]);
        }
        if self.no_dither_discard {
            r.shader_part(16, &[1]);
        }
        self.atmo = Some(atmo);
    }

    #[cfg(not(exact_baked_shaders))]
    fn write_patterns(&self, text: &mut String) {
        use crate::text::shader;
        use SurfacePattern::*;
        let has = |kind: SurfacePattern| self.patterns & (1 << kind as u32) != 0;
        let mut branches = String::new();
        for (pattern, body) in [
            (Stone, shader!("patterns/stone.wgsl")),
            (Brick, shader!("patterns/brick.wgsl")),
            (Planks, shader!("patterns/planks.wgsl")),
            (Shingles, shader!("patterns/shingles.wgsl")),
            (Stucco, shader!("patterns/stucco.wgsl")),
            (Cobble, shader!("patterns/cobble.wgsl")),
            (Grass, shader!("patterns/grass.wgsl")),
        ] {
            if has(pattern) {
                let id = pattern as u32;
                branches.push_str(&format!("if (pat == {id}u) {{\n{body}}}\n"));
            }
        }
        let mut apply = String::from("let inv_s = 1.0 / pat_scale;\n");
        if has(Water) {
            apply.push_str(shader!("patterns/water.wgsl"));
        }
        if !branches.is_empty() {
            branches.push_str("return out;");
            text.push_str(&shader!("patterns/sample.wgsl").replaced("return out;", &branches));
            apply.push_str(shader!("patterns/project.wgsl"));
        }
        if has(TimberX) {
            text.push_str(shader!("timber.wgsl"));
            *text = text.replaced(
                "var s: FxSurface;",
                "let footprint = fwidth(world);\nvar s: FxSurface;",
            );
            apply.push_str("if (pat >= 9u) {\ns = fx_timber(s, world * inv_s, footprint * inv_s, pat, pat_strength);\n}\n");
        }
        *text = text.replaced("let inv_s = 1.0 / pat_scale;", &apply);
    }

    #[cfg(not(exact_baked_shaders))]
    fn text<const PATTERNS: bool>(&self, has_models: bool, text: &mut String) {
        let index = self.atmo.expect("effects registered").index();
        text.push_str(&format!("\nconst LIT_ATMO: u32 = {index}u;\n"));
        text.push_str(WGSL);
        if PATTERNS && self.patterns != 0 {
            self.write_patterns(text);
        }

        // Hook lit_vertex (Solid): GPU wind sway.
        let lit_v = "out.world = exact_world(pose, at);\nout.position = exact_clip(out.world);";
        let solid_v = "out.world = fx_solid_world(pose, at, record.payload);\nout.position = exact_clip(out.world);";
        let at = find(text, lit_v).expect("lit_vertex world line");
        text.replace_range(at..at + lit_v.len(), solid_v);

        // Hook model_vertex (ModelLook): GPU grow track, wind sway, distance culling.
        if has_models {
            if let Some(m_at) = find(text, lit_v) {
                let model_v = "let fx_over = select(0u, record.payload, (record.word1 & 0x80000000u) != 0u);\nout.world = fx_model_world(pose, at, fx_over);\nout.position = select(exact_clip(out.world), vec4f(0.0, 0.0, 0.0, 1.0), fx_model_culled(pose, fx_over));";
                text.replace_range(m_at..m_at + lit_v.len(), model_v);
            }
        }

        // Hook lit_shade: dithered opacity, procedural PBR patterns, bump normals,
        // grid, animated surface FX, clearcoat, rim, clouds in reflections, and linear fog.
        let over_expr = if has_models { "in.over" } else { "0u" };
        let base_anchor = if has_models {
            "let base = m[0].rgb * in.colour.rgb * model_picture(in).rgb;"
        } else {
            "let base = m[0].rgb * in.colour.rgb;"
        };
        let base_var = if has_models {
            "var base = m[0].rgb * in.colour.rgb * model_picture(in).rgb;"
        } else {
            "var base = m[0].rgb * in.colour.rgb;"
        };
        let normal_anchor = if has_models {
            "let n = model_normal(in, front, m[5].x, m[6].x);"
        } else {
            "let n = lit_normal(in, front);"
        };
        let normal_geom = if has_models {
            "let fx_n_geom = model_normal(in, front, m[5].x, m[6].x);"
        } else {
            "let fx_n_geom = lit_normal(in, front);"
        };
        *text = text
            .replaced(base_anchor, base_var)
            .replaced("let metallic = m[1].w;", "var metallic = m[1].w;")
            .replaced(
                "let rough = clamp(m[2].x, 0.045, 1.0);",
                "var rough = clamp(m[2].x, 0.045, 1.0);",
            )
            .replaced("let alpha = rough * rough;", "");
        let dither_line = if self.no_dither_discard {
            String::new()
        } else {
            format!(
                "if (fx_dither_discard(in.position.xy, in.world, m, {over_expr})) {{ discard; }}\n    "
            )
        };
        let after_normal = format!(
            "{normal_geom}\n    {dither_line}let fx_s = fx_eval_surface(in.world, fx_n_geom, m, base, m[1].rgb, metallic, rough, {over_expr});\n    base = fx_s.base;\n    metallic = fx_s.metallic;\n    rough = clamp(fx_s.roughness, 0.045, 1.0);\n    let alpha = rough * rough;\n    let n = fx_s.normal;"
        );
        *text = text
            .replaced(normal_anchor, &after_normal)
            .replaced(
                "let ab = lit_env(rough, nv);",
                "let ab = lit_env(rough, nv);\n    let fx_glossy = glossy + fx_sky_clouds(r) * (1.0 - rough);",
            )
            .replaced(
                "let ambient = diffuse + glossy * (f0 * ab.x + ab.y);",
                "let ambient = diffuse + fx_glossy * (f0 * ab.x + ab.y);",
            )
            .replaced(
                "c = mix(c, l[5].rgb, 1.0 - exp(-optical));",
                if self.translucency {
                    "c += (fx_s.emissive - m[1].rgb) + fx_clearcoat_and_rim(n, v, nv, sun, fx_s.clearcoat, fx_s.rim) + fx_translucency(n, v, base, metallic, sun, fx_s.translucency);\nc = mix(c, l[5].rgb, fx_fog_factor(optical, far));"
                } else {
                    "c += (fx_s.emissive - m[1].rgb) + fx_clearcoat_and_rim(n, v, nv, sun, fx_s.clearcoat, fx_s.rim);\nc = mix(c, l[5].rgb, fx_fog_factor(optical, far));"
                },
            )
            .replaced(
                "var c = lit_sky(d);",
                "var c = lit_sky(d) + fx_sky_dusk(d) + fx_sky_clouds(d);",
            );
        if self.translucency {
            apply_translucency(text);
        }
    }

    pub(crate) fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        if out.view().is_none() {
            let mut changed = false;
            for (owner, value) in changes.of::<Atmosphere>() {
                match value {
                    Some(atmo) => {
                        self.held = Some((owner.clone(), *atmo));
                        changed = true;
                    }
                    None if self.held.as_ref().is_some_and(|(o, _)| o == owner) => {
                        self.held = None;
                        changed = true;
                    }
                    None => {}
                }
            }
            if changed {
                if let Some(id) = self.atmo {
                    let atmo = self
                        .held
                        .as_ref()
                        .map_or_else(Atmosphere::default, |(_, a)| *a);
                    out.update_payload(id, &encode(&atmo));
                }
            }
        }
    }

    pub(crate) fn sync_models(&mut self, changes: &Changes<'_>, view: Option<ViewId>) {
        for (owner, look) in changes.of::<crate::ModelLook>() {
            self.deadlines
                .retain(|(v, o, _)| !(*v == view && o == owner));
            if let Some(end) = look.and_then(|l| l.grow_end()) {
                self.deadlines.push((view, owner.clone(), end));
            }
            self.note_record(
                view,
                owner,
                u32::MAX,
                look.is_some_and(|l| l.animated_surface()),
            );
        }
    }

    pub(crate) fn note_record(
        &mut self,
        view: Option<ViewId>,
        owner: &Owner,
        part: u32,
        animated: bool,
    ) {
        let pos = self
            .animated_records
            .iter()
            .position(|(v, o, p)| *v == view && o == owner && *p == part);
        match (animated, pos) {
            (true, None) => self.animated_records.push((view, owner.clone(), part)),
            (false, Some(i)) => {
                self.animated_records.swap_remove(i);
            }
            _ => {}
        }
    }

    pub(crate) fn forget_view(&mut self, view: ViewId) {
        self.deadlines.retain(|(v, _, _)| *v != Some(view));
        self.animated_records.retain(|(v, _, _)| *v != Some(view));
    }

    pub(crate) fn until(&self, view: ViewId) -> Option<Tick> {
        let atmo_animated = self
            .held
            .as_ref()
            .is_some_and(|(_, a)| a.wind[2] > 0.0 || (a.clouds[0] > 0.0 && a.clouds[2] > 0.0));
        let surface_animated = self
            .animated_records
            .iter()
            .any(|(v, _, _)| v.is_none() || *v == Some(view));
        if atmo_animated || surface_animated {
            Some(Tick(u64::MAX))
        } else {
            self.deadlines
                .iter()
                .filter(|(v, _, _)| v.is_none() || *v == Some(view))
                .map(|(_, _, t)| *t)
                .max_by_key(|t| t.0)
        }
    }
}

fn encode(a: &Atmosphere) -> [u8; 128] {
    let mut slots = [0.0f32; 32];
    slots[0..4].copy_from_slice(&a.wind);
    slots[4..7].copy_from_slice(&a.dusk_colour);
    slots[7] = a.dusk_strength;
    slots[8..11].copy_from_slice(&a.linear_fog);
    slots[11] = a.tick_hz.max(1.0);
    slots[12..15].copy_from_slice(&a.rim_colour);
    slots[15] = a.rim_strength;
    slots[16..20].copy_from_slice(&a.clouds);
    let mut out = [0u8; 128];
    for (at, float) in slots.iter().enumerate() {
        out[at * 4..at * 4 + 4].copy_from_slice(&float.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Material, Solids};

    #[test]
    fn pack_fx_and_pattern_round_trips_and_preserves_legacy_surface_fx() {
        // Legacy surface FX without pattern/translucency encodes identically to 0..=3.
        for (fx, expected) in [
            (SurfaceEffect::None, 0.0f32),
            (SurfaceEffect::Rainbow, 1.0),
            (SurfaceEffect::Gold, 2.0),
            (SurfaceEffect::Shocked, 3.0),
        ] {
            let m = Material::new([0.5; 3]).surface_fx(fx);
            assert_eq!(
                crate::producer::encode_mod::pack_fx_and_pattern(&m),
                expected
            );
        }

        // Packed 24-bit integer round-trips losslessly through f32 for every pattern + translucency.
        for pat in [
            SurfacePattern::Stone,
            SurfacePattern::Brick,
            SurfacePattern::Planks,
            SurfacePattern::Shingles,
            SurfacePattern::Stucco,
            SurfacePattern::Cobble,
            SurfacePattern::Grass,
            SurfacePattern::Water,
            SurfacePattern::TimberX,
            SurfacePattern::TimberY,
            SurfacePattern::TimberZ,
        ] {
            let m = Material::new([0.5; 3])
                .surface_fx(SurfaceEffect::Gold)
                .pattern(pat, 1.5, 0.75)
                .translucency(0.6);
            let packed = crate::producer::encode_mod::pack_fx_and_pattern(&m);
            assert_eq!(packed.fract(), 0.0, "packed bits must stay exact in f32");
            let bits = packed as u32;
            assert_eq!(bits & 7, SurfaceEffect::Gold as u32);
            assert_eq!((bits >> 3) & 15, pat as u32);
            assert_eq!((bits >> 7) & 127, 12); // 1.5 * 8 = 12
            assert!(((bits >> 14) & 31) >= 22);
            assert!(((bits >> 19) & 31) >= 18);
        }
    }

    #[test]
    #[should_panic(expected = "pattern_scale")]
    fn seeded_zero_pattern_scale_is_refused() {
        let mut solids = Solids::new();
        solids.material(Material::new([0.5; 3]).pattern(SurfacePattern::Stone, 0.0, 0.5));
    }

    #[test]
    #[should_panic(expected = "translucency")]
    fn seeded_out_of_range_translucency_is_refused() {
        let mut solids = Solids::new();
        solids.material(Material::new([0.5; 3]).translucency(1.5));
    }
}
