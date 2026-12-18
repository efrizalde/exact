//! The producer that draws solids, and the payloads its shader reads.
//!
//! Every payload is 128 bytes, eight `vec4f` slots. A material's: base colour and
//! alpha; emissive and metallic; roughness, the cut-out threshold and whether it
//! declines the sun's shadow; the rest free.
//! The world's lights: toward the sun and its illuminance; the sun's colour and
//! its disc's radius; toward the fill and its illuminance; the fill's colour;
//! zenith and the ambient scale; horizon and the fog's density; ground and the
//! fog's falloff; the fog's base height. The lights' payload is the first the
//! producer allocates, so the shader reads it at index 0.
//!
//! A solid's record: its material's payload or its own; word 0 reserved, zero,
//! for the lanes after this one; word 1 its shape (the low 24 bits) and whether
//! its payload is its own ([`OWN`]).

use crate::cascade::Parts;
use crate::panes::Panes;
use crate::shapes::{Shape, LAYOUT};
use crate::{AlphaMode, Environment, Fill, Material, MaterialId, Override, Shadows, ShapeId};
use crate::{Solid, Sun};
#[cfg(not(exact_baked_shaders))]
use exact_game_core::data::Replaced;
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::{Camera, Look, Owner, ViewId};
use exact_game_render_core::{
    Batch, Changes, Draw, Filter, Fitted, FrameAt, GeometryId, Pass, PassTarget, PayloadId,
    Pipeline, PipelineId, Placed, Posed, Producer, Records, Registrar, Reported, Role,
    VertexFormat, ViewMath,
};

#[path = "culling.rs"]
mod culling;
#[path = "shape_order.rs"]
mod shape_order;
use shape_order::ShapeOrder;

#[path = "encode.rs"]
pub(crate) mod encode_mod;
use encode_mod::{bytes, check, check_environment, check_fill, check_sun, encode, PAYLOAD};

#[path = "models.rs"]
pub(crate) mod models;
#[path = "producer_config.rs"]
mod producer_config;
#[path = "producer_impl.rs"]
mod producer_impl;

#[cfg(not(exact_baked_shaders))]
const WGSL: &str = crate::text::shader!("lit.wgsl");
/// The sort key's top byte: what draws a record. Classes 0 to 31 are solids (bit
/// 0 double-sided, bit 1 cut-out, bit 2 [`MIRRORED`], bit 3 [`NO_CAST`], bit 4
/// [`BLENDED`]); the sky's record, which names the lights' payload, is class 32.
const SKY: u64 = 32;
/// The class bit of a solid whose material casts no shadow.
const NO_CAST: u64 = 8;
/// The class bit of a blended solid, drawn in the blended phase.
const BLENDED: u64 = 16;
/// The class bit of a solid whose owner's pose reverses handedness. Such a solid
/// is drawn from its shape's triangles with their order reversed, so its fronts
/// stay counter-clockwise on the screen: culling, `front_facing` and the normal
/// agree in every pass that draws it ([`Solids::draw`] picks the triangles for a
/// class, colour and depth alike).
const MIRRORED: u64 = 4;
/// An owner's parts the producer's records are: a solid's, and past a model's
/// (1 to [`MODEL_PARTS`]), its stand-in's, a lamp's, a spot's and the sky's.
const SOLID_PART: u32 = 0;
const STAND_PART: u32 = 65532;
pub(crate) const LAMP_PART: u32 = 65533;
pub(crate) const SPOT_PART: u32 = 65534;
const SKY_PART: u32 = 65535;
#[doc(hidden)]
pub const RESERVED_PARTS: [u32; 5] = [SOLID_PART, STAND_PART, LAMP_PART, SPOT_PART, SKY_PART];
/// The most parts a model has (LLP 1183.007).
pub const MODEL_PARTS: u32 = 256;
/// Word 1's bit for a solid whose payload is its own, not its material's.
const OWN: u32 = 1 << 31;
/// Word 1's bits that hold the shape.
const SHAPE: u32 = (1 << 24) - 1;
/// How far from one a normal's length may be.
const UNIT: f32 = 1e-3;

/// The handedness rule, run by the core whenever a solid's owner moves: the
/// solid is in a [`MIRRORED`] class while its pose's scale has an odd number of
/// negative components.
fn handed(sort: u64, pose: &Pose) -> u64 {
    sort & !(MIRRORED << 56) | (mirrors(pose.scale) as u64 * MIRRORED) << 56
}

/// Whether a scale reverses handedness: an odd count of negative components.
fn mirrors(s: Vec3) -> bool {
    (s.x < 0.0) ^ (s.y < 0.0) ^ (s.z < 0.0)
}

// Expanding the rule preserves the rigid producer's delivery body.
macro_rules! drawn_scale {
    ($pose:ident, $before:ident, $now:ident, $($after:tt)*) => {
        if mirrors($before.scale) != mirrors($now.scale) {
            $pose.scale = $now.scale;
            $($after)*
        }
    };
}

/// The scale follows the current winding class across a handedness break.
#[inline(always)]
pub(crate) fn drawn_pose(mut pose: Pose, before: Pose, now: Pose) -> Pose {
    drawn_scale!(pose, before, now,);
    pose
}

/// The rule a seed puts in its place: every solid is drawn as unmirrored.
fn unhanded(sort: u64, _: &Pose) -> u64 {
    sort & !(MIRRORED << 56)
}

#[path = "faults.rs"]
mod faults;
pub use faults::SolidsFault;

/// A shape as it is drawn: where its indices, as given and reversed, and its
/// vertices start among every shape's, how many indices it has, and its box.
struct Held {
    first_index: u32,
    reversed: u32,
    count: u32,
    base_vertex: i32,
    bounds: (Vec3, Vec3),
}

/// What it registered.
struct Drawn {
    /// Pipelines by kind: opaque, opaque double-sided, cut-out, cut-out
    /// double-sided, a pane, a pane double-sided; depth's the first four.
    pipelines: Vec<PipelineId>,
    /// Where each run of kinds starts: colour's first four, depth's and the
    /// panes'; without the sun's shadow, and in the cascades and reading them.
    at: [[usize; 3]; 2],
    sky: PipelineId,
    solids: GeometryId,
    triangle: GeometryId,
    /// The handedness rule the core runs, and sync with it.
    rule: fn(u64, &Pose) -> u64,
}

/// What a view's cascades were last fitted to, and the fit.
struct Fit {
    view: ViewId,
    to: (Camera, [u32; 2], Vec3),
    matrices: Option<[[f32; 16]; 3]>,
}

/// The producer that draws [`Solid`] looks under the world's [`Sun`], [`Fill`]
/// and [`Environment`].
pub struct Solids<M: models::Mode = ()> {
    shape_order: Box<dyn ShapeOrder>,
    pub(crate) lamps: Option<(crate::lamps::Lamps, &'static crate::lamps::Hooks)>,
    pub(crate) local_shadows: Option<(
        crate::local_shadows::State,
        &'static crate::local_shadows::Hooks,
    )>,
    /// The glows, once told it draws them.
    glows: Option<Box<dyn crate::glow::Glowing>>,
    bounce: Option<Box<dyn crate::bounce::Bouncing>>,
    effects: Option<(crate::effects::Effects, &'static crate::effects::Hooks)>,
    cloud_shadow: Option<(
        crate::cloud_shadow::CloudShadows,
        &'static crate::cloud_shadow::Hooks,
    )>,
    ibl: Option<(crate::ibl::Ibl, &'static crate::ibl::Hooks)>,
    draw_sky: bool,
    models: Option<(models::Attached<M>, &'static models::Hooks<M>)>,
    shapes: Vec<(Shape, Held)>,
    materials: Vec<(Material, Option<PayloadId>)>,
    drawn: Option<Drawn>,
    /// The lights' payload, once the first sync allocated it.
    light: Option<PayloadId>,
    sun: Option<(Owner, Sun)>,
    fill: Option<(Owner, Fill)>,
    environment: Option<(Owner, Environment)>,
    /// Gradient scale (`2^mip_lod_bias`) applied to model texture sampling (`1.0` = no bias).
    mip_grad_scale: f32,
    /// Max anisotropic filtering clamp (`1..=16`) for model texture samplers (`1` = isotropic).
    pub(crate) anisotropy: u8,
    /// The cascades, and what draws them.
    shadows: Option<(Shadows, &'static Parts<M>)>,
    #[cfg(debug_assertions)]
    pub(crate) shadow_quality_fault: Option<crate::ShadowQualityFault>,
    /// What draws panes, once told it draws them.
    panes: Option<&'static Panes<M>>,
    fits: Vec<Fit>,
    fitted: u64,
    faults: u64,
    /// Material rows read to sync changed solids.
    visits: u64,
}

impl Default for Solids {
    fn default() -> Solids {
        Solids::new()
    }
}

impl Solids {
    /// A producer with no shape and no material.
    pub fn new() -> Solids {
        Solids {
            shape_order: Box::new(()),
            lamps: None,
            local_shadows: None,
            glows: None,
            bounce: None,
            effects: None,
            cloud_shadow: None,
            ibl: None,
            draw_sky: true,
            models: None,
            shapes: Vec::new(),
            materials: Vec::new(),
            drawn: None,
            light: None,
            sun: None,
            fill: None,
            environment: None,
            mip_grad_scale: 1.0,
            anisotropy: 1,
            shadows: None,
            #[cfg(debug_assertions)]
            shadow_quality_fault: None,
            panes: None,
            fits: Vec::new(),
            fitted: 0,
            faults: 0,
            visits: 0,
        }
    }
}

impl<M: models::Mode> Solids<M> {
    // Keep the guard inline so a later dither_discard(false) can drop the default shader.
    #[inline(always)]
    pub(crate) fn unregistered(&self, what: &str, id: u32) {
        #[cold]
        fn already_registered(what: &str, id: u32) -> ! {
            panic!("{what} {id} is given to a producer a renderer has: give every {what} first")
        }
        if self.drawn.is_some() {
            already_registered(what, id);
        }
    }

    /// Marks a pipeline lazy unless `SolidsFault::EagerPipelines` is seeded.
    fn lazy(&self, pipeline: Pipeline) -> Pipeline {
        match self.fault(SolidsFault::EagerPipelines) {
            true => pipeline,
            false => pipeline.lazy(),
        }
    }

    /// A colour pipeline of a kind, drawing with the fragment stage `entry`.
    /// The default opaque pipeline (`kind == 0`, `"lit_opaque"`) stays eager so each
    /// vertex layout (`shapes`, `models`) appears on frame 0 for shader baking; all
    /// other variants compile lazily on first draw.
    pub(crate) fn colour(&self, kind: usize, entry: &'static str) -> Pipeline {
        let mut pipeline = Pipeline::new(Role::Color, "lit_vertex", &LAYOUT)
            .fragment(entry)
            .linear();
        if let Some((_, hooks)) = &self.local_shadows {
            pipeline = (hooks.read)(pipeline, self.shadows.map_or(0, |(s, _)| s.cascades));
        }
        let pipeline = match kind == 0 && entry == "lit_opaque" {
            true => pipeline,
            false => self.lazy(pipeline),
        };
        self.face_cull(pipeline, kind)
    }

    /// A depth-only pipeline of one of the first four kinds: a cut-out's
    /// discards where its colour pipeline does.
    pub(crate) fn depth(&self, kind: usize) -> Pipeline {
        let mut pipeline = Pipeline::new(Role::DepthOnly, "lit_vertex", &LAYOUT);
        if kind >= 2 && !self.fault(SolidsFault::CutOutWholeInDepth) {
            pipeline = pipeline.fragment("lit_cutout_depth");
        }
        self.face_cull(self.lazy(pipeline), kind)
    }

    fn view_depth(
        &mut self,
        kind: usize,
        mut register: impl FnMut(Pipeline) -> PipelineId,
    ) -> PipelineId {
        let p = self.depth(kind);
        let Some(dither) = self.effects.as_ref().and_then(|(fx, _)| fx.dither) else {
            return register(p);
        };
        let entry = dither.entries[usize::from(p.fragment.is_some())];
        match &mut self.local_shadows {
            Some((state, hooks)) if self.shadows.is_none() => {
                (hooks.split_depth)(state, p, entry, &mut register)
            }
            _ => register(p.fragment(entry)),
        }
    }

    fn pass_depth(&self, pass: &Pass<'_>, view: PipelineId) -> PipelineId {
        match &self.local_shadows {
            Some((state, hooks))
                if self.shadows.is_none() && pass.name() == crate::local_shadows::ATLAS_NAME =>
            {
                (hooks.atlas_depth)(state, view)
            }
            _ => view,
        }
    }

    /// A pipeline of a kind that culls its back faces unless the kind is
    /// double-sided.
    fn face_cull(&self, pipeline: Pipeline, kind: usize) -> Pipeline {
        match kind & 1 == 1 && !self.fault(SolidsFault::CullAlways) {
            true => pipeline,
            false => pipeline.cull_back(),
        }
    }

    pub(crate) fn fault(&self, fault: SolidsFault) -> bool {
        cfg!(debug_assertions) && self.faults & 1 << fault as u64 != 0
    }
}

macro_rules! solids {
    ($mode:ty; $($generic:tt)*) => {
impl $($generic)* Solids<$mode> {
    /// The shader text: the crate's, with each seeded fault's change made.
    #[cfg(not(exact_baked_shaders))]
    fn text(&self) -> String {
        let mut text = WGSL.to_owned();
        if let Some((shadows, parts)) = self.shadows {
            (parts.text)(&mut text, &shadows);
        }
        if let Some(panes) = self.panes {
            (panes.text)(&mut text, self.shadows.is_some());
        }
        if let Some(dither) = self.effects.as_ref().and_then(|(fx, _)| fx.dither) {
            // Animated models also wrap these fragments for mirrored winding.
            let over = if self.models.is_some() { "in.over" } else { "0u" };
            text.push_str(&dither.text.replaced("FX_OVER", over));
        }
        if let Some((models, hooks)) = &self.models {
            (hooks.text)(models, &mut text);
            if self.mip_grad_scale != 1.0 {
                models::patch_mip_bias(&mut text);
            }
        }
        if let Some((lamps, hooks)) = &self.lamps {
            (hooks.text)(lamps, &mut text);
        }
        if let Some((local, hooks)) = &self.local_shadows {
            (hooks.text)(local, self.shadows.map_or(0, |(s, _)| s.cascades), &mut text);
        }
        if let Some(glows) = &self.glows {
            glows.text(&mut text);
        }
        if let Some((effects, hooks)) = &self.effects {
            (hooks.text)(effects, self.models.is_some(), &mut text);
        }
        if let Some((cloud_shadow, hooks)) = &self.cloud_shadow {
            (hooks.text)(cloud_shadow, &mut text);
        }
        if let Some((ibl, hooks)) = &self.ibl {
            (hooks.text)(ibl, &mut text);
        }
        if let Some(bounce) = &self.bounce {
            bounce.text(&mut text);
        }
        #[cfg(all(exact_3d_seed_host, target_arch = "wasm32"))]
        {
            text = text.replace("3.14159265;", "3.1415926;");
        }
        #[cfg(debug_assertions)]
        faults::apply_shader_faults(self.faults, &mut text);
        #[cfg(debug_assertions)]
        if self
            .shadows
            .as_ref()
            .is_some_and(|(s, _)| s.quality == crate::ShadowQuality::High)
        {
            text = crate::shadow_quality::apply_high_shadow_fault(text, self.shadow_quality_fault);
        }
        text
    }

    /// A solid's pose between two ticks as `lit_pose` draws it: mixed at the
    /// phase, with the later tick's scale where its handedness changed.
    fn drawn(&self, posed: &Posed<'_>) -> Pose {
        let (before, now) = posed.pair();
        let mut pose = posed.pose;
        drawn_scale!(pose, before, now, {
            if self.fault(SolidsFault::FlipWhole) {
                pose = now;
            }
        });
        pose
    }

    /// The bytes of the world's lights.
    pub(crate) fn lights(&self) -> [u8; PAYLOAD] {
        let mut slots = [0.0f32; PAYLOAD / 4];
        let toward = |direction: Vec3| (-direction).normalize_or_zero();
        if let Some((_, sun)) = &self.sun {
            let to = toward(sun.direction);
            slots[0..4].copy_from_slice(&[to.x, to.y, to.z, sun.illuminance]);
            slots[4..7].copy_from_slice(&sun.colour);
        }
        if let Some((_, fill)) = &self.fill {
            let to = toward(fill.direction);
            slots[8..12].copy_from_slice(&[to.x, to.y, to.z, fill.illuminance]);
            slots[12..15].copy_from_slice(&fill.colour);
        }
        if let Some((_, env)) = &self.environment {
            slots[7] = env.sun_disc;
            for (at, colour, last) in [
                (16, env.zenith, env.ambient),
                (20, env.horizon, env.fog.density),
                (24, env.ground, env.fog.falloff),
            ] {
                slots[at..at + 3].copy_from_slice(&colour);
                slots[at + 3] = last;
            }
            slots[28] = env.fog.base;
        }
        slots[29] = self.mip_grad_scale;
        if let Some((shadows, _)) = &self.shadows {
            if shadows.quality == crate::ShadowQuality::High {
                slots[30] = shadows.filter_radius;
                slots[31] = crate::HIGH_CASCADE_BLEND_FRAC;
            }
        }
        bytes(&slots)
    }

    /// Makes the record of `part` of `owner` the solid's, or removes it: its
    /// sort key a solid's with `key`'s bits added (a model's stand-in's).
    fn put(
        &mut self,
        changes: &Changes<'_>,
        out: &mut Records<'_>,
        (owner, part): (&Owner, u32),
        solid: Option<&Solid>,
        key: u64,
    ) {
        let had = out.record(owner, part);
        let mut own = had
            .filter(|had| had.words[1] & OWN != 0)
            .and_then(|had| had.payload);
        if self.fault(SolidsFault::OwnershipScanned) {
            let mut shared = |p: &PayloadId| {
                self.materials.iter().any(|(_, s)| {
                    self.visits += 1;
                    s.as_ref() == Some(p)
                })
            };
            own = had.and_then(|had| had.payload).filter(|p| !shared(p));
        }
        let Some(solid) = solid else {
            if let Some((effects, hooks)) = &mut self.effects {
                (hooks.note_record)(effects, out.view(), owner, part, false);
            }
            if had.is_some() {
                out.remove(owner, part);
            }
            if let Some(own) = own {
                out.free_payload(own);
            }
            return;
        };
        assert!(
            (solid.shape.0 as usize) < self.shapes.len()
                && (solid.material.0 as usize) < self.materials.len(),
            "a `Solid` names shape {} and material {}, and the producer was given {} and {}: \
             name ones given to `Solids::shape` and `Solids::material`",
            solid.shape.0,
            solid.material.0,
            self.shapes.len(),
            self.materials.len()
        );
        self.visits += 1;
        let payload = self.payload(out, (owner, solid), own);
        let (material, shared) = &self.materials[solid.material.0 as usize];
        let animated = material.pattern == crate::SurfacePattern::Water
            || material.surface_fx != crate::SurfaceEffect::None;
        let class = class(material);
        if let Some((effects, hooks)) = &mut self.effects {
            (hooks.note_record)(effects, out.view(), owner, part, animated);
        }
        let index = match owner {
            Owner::Entity(entity) => entity.index,
            Owner::Instance { .. } => u32::MAX,
        };
        let sort = key | class << 56 | (solid.shape.0 as u64) << 32 | index as u64;
        let rule = self.drawn.as_ref().expect("a registered producer").rule;
        let pose = changes.pose(owner);
        let sort = rule(sort, &pose);
        let mine = (*shared != Some(payload)) as u32 * OWN;
        let mut words = [0, solid.shape.0 | mine];
        if self.fault(SolidsFault::WordZeroScribbled) {
            words[0] = u32::MAX;
        }
        let draw = Draw::new(sort).payload(payload).words(words).ordered_by_pose(true);
        self.shape_order.put(out, (owner, part), solid.shape.0, pose, draw, had);
        if let Some(own) = own.filter(|own| *own != payload) {
            out.free_payload(own);
        }
    }

    /// The batch of each class and shape of `pairs`, its keys a solid's with
    /// `key`'s bits added: the solids' (0), or a model's stand-ins', of the
    /// first 256 shapes. Returns how many it gave.
    pub(crate) fn batches(
        &self,
        (role, pass): (Role, &mut Pass<'_>),
        [sun, lit]: [usize; 2],
        key: u64,
        pairs: impl Iterator<Item = (u64, usize)>,
    ) -> u64 {
        let drawn = self.drawn.as_ref().expect("a registered producer");
        let colour = role == Role::Color;
        let casting = self.fault(SolidsFault::PaneCasts);
        let shadow_pass = sun == 1 || pass.name() == crate::local_shadows::ATLAS_NAME;
        let mut given = 0;
        for (class, shape) in pairs {
            let blended = class & BLENDED != 0;
            let declined = class & NO_CAST != 0 && !self.fault(SolidsFault::DeclinedCasts);
            if !colour && (blended && !casting || shadow_pass && declined) {
                continue;
            }
            let kind = match blended {
                true => 4 | class as usize & 1,
                false => class as usize & 3,
            };
            let pipeline = match (colour, kind >= 4) {
                (true, false) => drawn.pipelines[drawn.at[lit][0] + kind],
                (true, true) => drawn.pipelines[drawn.at[lit][2] + kind - 4],
                (false, _) => self.pass_depth(pass, drawn.pipelines[drawn.at[sun][1] + (kind & 3)]),
            };
            let held = &self.shapes[shape].1;
            let first = key | class << 56 | (shape as u64) << 32;
            let start = match class & MIRRORED {
                0 => held.first_index,
                _ => held.reversed,
            };
            let batch = Batch::new(pipeline, drawn.solids)
                .range(start, held.count)
                .base_vertex(held.base_vertex)
                .keys(first..first + (1 << 32));
            pass.draw(batch);
            given += 1;
        }
        given
    }

    /// The rectangle around a solid's box where its owner's pose puts it, and its
    /// base colour as linear bytes.
    pub(crate) fn place(&self, view: &ViewMath, posed: &Posed<'_>) -> Option<Placed> {
        let shape = posed.record.words[1] & SHAPE;
        let (low, high) = self.shapes[shape as usize].1.bounds;
        let pose = self.drawn(posed);
        let place = |at: Vec3| view.project(pose.transform(at));
        let mut rect = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for corner in 0..8 {
            let pick = |bit: u32, low: f32, high: f32| match corner >> bit & 1 {
                0 => low,
                _ => high,
            };
            let at = Vec3::new(
                pick(0, low.x, high.x),
                pick(1, low.y, high.y),
                pick(2, low.z, high.z),
            );
            let [x, y, _] = place(at)?;
            rect = [
                rect[0].min(x),
                rect[1].min(y),
                rect[2].max(x),
                rect[3].max(y),
            ];
        }
        let depth = place((low + high) * 0.5)?[2];
        let p = posed.payload;
        let tint = [0, 1, 2, 3].map(|c| {
            let at = c * 4;
            let float = f32::from_le_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]]);
            (float * 255.0 + 0.5) as u8
        });
        Some(Placed::new(rect, depth).tint(tint))
    }

    /// The payload a solid draws with: its material's, shared, or one of its own
    /// for an override, written into `own` when it has one.
    fn payload(
        &mut self,
        out: &mut Records<'_>,
        (owner, solid): (&Owner, &Solid),
        own: Option<PayloadId>,
    ) -> PayloadId {
        let index = solid.material.0 as usize;
        let into_shared = self.fault(SolidsFault::OverrideShared);
        let glows = self.glows.as_ref().filter(|glows| glows.has(owner));
        let plain = solid.over == Override::default() && glows.is_none();
        // Allocated at the material's first use, with an override or not, so a
        // solid that drops its override writes its record alone.
        let late = self.fault(SolidsFault::SharedAtPlainUse) && !plain;
        let (material, shared) = &mut self.materials[index];
        if shared.is_none() && !late {
            *shared = Some(out.payload(&encode(material)));
        }
        if plain {
            let bytes = encode(material);
            return *shared.get_or_insert_with(|| out.payload(&bytes));
        }
        let drawn = solid.over.apply(*material);
        let cutoff = match drawn.alpha {
            AlphaMode::CutOut(cutoff) => cutoff,
            _ => 0.0,
        };
        check(&drawn, cutoff);
        let mut bytes = encode(&drawn);
        if let Some(glows) = glows {
            glows.write(owner, &mut bytes);
        }
        if into_shared {
            let payload = *shared.get_or_insert_with(|| out.payload(&bytes));
            out.update_payload(payload, &bytes);
            return payload;
        }
        match own {
            Some(own) => {
                out.update_payload(own, &bytes);
                own
            }
            None => out.payload(&bytes),
        }
    }

    /// Refuses a changed light of one kind: its value, its scope, and an owner
    /// beside the one that holds it. Run for every kind before anything changes.
    fn check<L: Look>(
        changes: &Changes<'_>,
        out: &Records<'_>,
        held: &Option<(Owner, L)>,
        (name, check): (&str, fn(&L)),
    ) {
        let goes = |owner: &Owner| changes.of::<L>().any(|(by, v)| by == owner && v.is_none());
        let mut coming: Option<&Owner> = None;
        for (owner, value) in changes.of::<L>() {
            let Some(value) = value else {
                continue;
            };
            assert!(
                out.view().is_none(),
                "a view declares a `{name}`: declare it in the world's present (`Present::global`)"
            );
            check(value);
            let kept = held.as_ref().map(|(by, _)| by).filter(|by| !goes(by));
            if let Some(by) = kept.or(coming).filter(|by| *by != owner) {
                panic!("two owners declare a `{name}` ({by:?} and {owner:?}): declare one a world");
            }
            coming = Some(owner);
        }
    }

    /// Syncs one kind of light, checked, and the sky's record when `sky` names
    /// the lights' payload. Rows that go are taken first, so a light that moves
    /// from one owner to another is never two.
    fn light<L: Look + Clone>(
        changes: &Changes<'_>,
        out: &mut Records<'_>,
        held: &mut Option<(Owner, L)>,
        sky: Option<PayloadId>,
        (check, late): (fn(&L), bool),
    ) -> bool {
        let mut changed = false;
        for (owner, _) in changes.of::<L>().filter(|(_, value)| value.is_none()) {
            if held.as_ref().is_some_and(|(by, _)| by == owner) {
                *held = None;
                if sky.is_some() {
                    out.remove(owner, SKY_PART);
                }
                changed = true;
            }
        }
        for (owner, value) in changes.of::<L>() {
            let Some(value) = value else {
                continue;
            };
            if let Some(light) = sky.filter(|_| out.record(owner, SKY_PART).is_none()) {
                out.set(owner, SKY_PART, Draw::new(SKY << 56).payload(light));
            }
            *held = Some((owner.clone(), value.clone()));
            if late {
                check(value);
            }
            changed = true;
        }
        changed
    }
}
    };
}
solids!((););
solids!(M; <M: models::Moving>);

/// The class a material's solids are drawn in, before their handedness.
fn class(m: &Material) -> u64 {
    let cut = matches!(m.alpha, AlphaMode::CutOut(_)) as u64;
    let blended = matches!(m.alpha, AlphaMode::Blended);
    let cast = !m.casts as u64 * NO_CAST;
    (blended as u64 * BLENDED) | cast | cut << 1 | m.double_sided as u64
}
