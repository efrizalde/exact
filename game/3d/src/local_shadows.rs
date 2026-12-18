//! Opt-in shadowed local lights (`Spot` and `Lamp`) packed into a shared depth atlas
//! (`LLP 1232.004`). Reached only via static [`Hooks`] when [`Solids::local_shadows`]
//! is configured (`P9`).

use crate::lamps::{Lamp, Lamps, RowKey, Spot};
use crate::producer::{Solids, LAMP_PART, SPOT_PART};
use crate::Shadows;
#[cfg(not(exact_baked_shaders))]
use exact_game_core::data::{decimal, Replaced};
use exact_game_core::math::{tan, Lerp, Pose, Vec3};
use exact_game_core::{components, Owner, Tick, ViewId};
use exact_game_render_core::{
    Changes, Filter, Fitted, FrameAt, FrameData, Pipeline, PipelineId, Records, Registrar, Sampled,
};
use exact_gpu_device::Stages;

/// Named depth-atlas target shared by all local-light shadow tiles.
pub(crate) const ATLAS_NAME: &str = "local.atlas";

/// Maximum outer half-angle (80 degrees) for shadowed [`Spot`] lights (`LLP 1232.004 D2`).
pub const MAX_SPOT_OUTER: f32 = 1.396_263_4;

/// Companion look opting a [`Lamp`] or [`Spot`] entity into local shadow casting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LampShadow;

components! { looks: [LampShadow] }

/// Configuration for opt-in local-light shadow maps packed into one depth atlas.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct LocalShadows {
    /// Side length of the square depth atlas texture in texels (power of two in `8..=8192`).
    pub atlas_size: u32,
    /// Side length of each square tile in texels (power of two in `8..=2048`).
    pub tile_size: u32,
    /// Maximum tiles allocated per frame (`1..=64`, fitting inside `(atlas_size / tile_size)^2`).
    pub max_tiles: u32,
    /// Reverse-Z constant receiver bias (`>= 0.0`).
    pub bias: f32,
    /// World-space normal offset bias in metres (`>= 0.0`).
    pub normal_bias: f32,
}

impl Default for LocalShadows {
    fn default() -> Self {
        Self::new()
    }
}

impl LocalShadows {
    pub const fn new() -> Self {
        Self {
            atlas_size: 1024,
            tile_size: 256,
            max_tiles: 16,
            bias: 0.0015,
            normal_bias: 0.03,
        }
    }

    pub const fn atlas_size(mut self, texels: u32) -> Self {
        self.atlas_size = texels;
        self
    }

    pub const fn tile_size(mut self, texels: u32) -> Self {
        self.tile_size = texels;
        self
    }

    pub const fn max_tiles(mut self, tiles: u32) -> Self {
        self.max_tiles = tiles;
        self
    }

    pub const fn bias(mut self, bias: f32) -> Self {
        self.bias = bias;
        self
    }

    pub const fn normal_bias(mut self, metres: f32) -> Self {
        self.normal_bias = metres;
        self
    }

    pub(crate) fn validate(&self) {
        assert!(
            self.tile_size.is_power_of_two() && (8..=2048).contains(&self.tile_size),
            "A-local-shadows-tile: tile_size must be a power of two in 8..=2048"
        );
        assert!(
            self.atlas_size.is_power_of_two()
                && (8..=8192).contains(&self.atlas_size)
                && self.atlas_size >= self.tile_size,
            "A-local-shadows-atlas: atlas_size must be a power of two in 8..=8192 and >= tile_size"
        );
        let grid = self.atlas_size / self.tile_size;
        let fits = grid
            .checked_mul(grid)
            .is_some_and(|cap| self.max_tiles <= cap);
        assert!(
            (1..=64).contains(&self.max_tiles) && fits,
            "A-local-shadows-max-tiles: max_tiles must be in 1..=64 and fit in (atlas_size / tile_size)^2"
        );
        assert!(
            self.bias.is_finite()
                && self.bias >= 0.0
                && self.normal_bias.is_finite()
                && self.normal_bias >= 0.0,
            "A-local-shadows-bias: bias and normal_bias must be finite and nonnegative"
        );
    }
}

/// Observable per-frame allocation counters for local shadows (`LLP 1232.004 D2`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalShadowWork {
    pub tiles_allocated: u32,
    pub dropped_shadowed_lights: u32,
}

/// Seeded faults for local shadow W1 acceptance checks (development builds).
#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum LocalShadowFault {
    /// Replaces local-shadow sampling with constant `1.0`.
    SkipSampling,
    /// Drops the `[1.5 * texel, 1.0 - 1.5 * texel]` PCF tile-inset clamp.
    SkipInset,
}

static DEPTH_NAMES: [&[&str]; 4] = [
    &[ATLAS_NAME],
    &["sun.0", ATLAS_NAME],
    &["sun.0", "sun.1", ATLAS_NAME],
    &["sun.0", "sun.1", "sun.2", ATLAS_NAME],
];

const TILE_BYTES: usize = 96;

struct TrackedLight {
    key: RowKey,
    is_spot: bool,
    range: f32,
    outer: f32,
    before: Pose,
    now: Pose,
}

struct ViewCache {
    view: ViewId,
    pending: Vec<u8>,
    uploaded: Vec<u8>,
}

#[doc(hidden)]
pub struct State {
    config: LocalShadows,
    last_tick: Option<Tick>,
    shadowed: Vec<(Option<ViewId>, Owner)>,
    lights: Vec<TrackedLight>,
    views: Vec<ViewCache>,
    atlas_depth: Vec<(PipelineId, PipelineId)>,
    pub(crate) work: LocalShadowWork,
    #[cfg(debug_assertions)]
    pub(crate) seed: Option<LocalShadowFault>,
}

impl State {
    fn new(config: LocalShadows) -> Self {
        Self {
            config,
            last_tick: None,
            shadowed: Vec::new(),
            lights: Vec::new(),
            views: Vec::new(),
            atlas_depth: Vec::new(),
            work: LocalShadowWork::default(),
            #[cfg(debug_assertions)]
            seed: None,
        }
    }

    fn is_shadowed(&self, scope: Option<ViewId>, owner: &Owner) -> bool {
        self.shadowed
            .binary_search_by(|k| k.0.cmp(&scope).then_with(|| k.1.cmp(owner)))
            .is_ok()
    }
}

pub(crate) type SocketLookup<'a> =
    dyn FnMut(Option<ViewId>, &Owner) -> Option<Option<exact_game_asset::skeleton::Matrix>> + 'a;

#[doc(hidden)]
pub struct Hooks {
    pub register: fn(&State, &mut Registrar<'_>, Option<Shadows>, Filter),
    pub read: fn(Pipeline, u32) -> Pipeline,
    pub split_depth: fn(
        &mut State,
        Pipeline,
        &'static str,
        &mut dyn FnMut(Pipeline) -> PipelineId,
    ) -> PipelineId,
    pub atlas_depth: fn(&State, PipelineId) -> PipelineId,
    #[cfg(not(exact_baked_shaders))]
    pub text: fn(&State, u32, &mut String),
    pub sync: fn(&mut State, &Changes<'_>, &mut Records<'_>),
    pub fit: fn(
        &mut State,
        &mut Lamps,
        &FrameAt,
        Option<Shadows>,
        Option<&mut SocketLookup<'_>>,
        &mut Fitted<'_>,
    ),
    pub frame: fn(&mut State, &FrameAt, &mut FrameData<'_>),
    pub forget: fn(&mut State, ViewId),
}

pub(crate) static HOOKS: Hooks = Hooks {
    // Without sun cascades the atlas shares the camera's pipelines until a fade needs different coverage.
    split_depth: |state, p, entry, register| {
        let local = register(p.clone());
        let view = register(p.fragment(entry));
        state.atlas_depth.push((view, local));
        view
    },
    atlas_depth: |state, view| {
        state
            .atlas_depth
            .iter()
            .find(|p| p.0 == view)
            .map_or(view, |p| p.1)
    },
    register: |state, r, shadows, filter| {
        r.look::<LampShadow>();
        r.shader_part(19, &[1]);
        #[cfg(debug_assertions)]
        if let Some(seed) = state.seed {
            r.shader_part(20, &[seed as u32]);
        }
        r.frame_buffer(
            16,
            u64::from(state.config.max_tiles) * TILE_BYTES as u64,
            Stages::Fragment,
        );
        let cascades = shadows.map_or(0, |s| s.cascades as usize);
        let mut targets = [([0u32; 2], false); 4];
        if let Some(s) = shadows {
            for target in &mut targets[..cascades] {
                *target = ([s.size; 2], false);
            }
        }
        targets[cascades] = ([state.config.atlas_size; 2], true);
        r.depth_targets(DEPTH_NAMES[cascades], &targets[..=cascades]);
        if shadows.is_none() {
            r.comparison_sampler(1, filter);
        }
    },
    read: |pipeline, cascades| pipeline.samples(cascades, ATLAS_NAME, Sampled::Depth),
    #[cfg(not(exact_baked_shaders))]
    text: |state, cascades, out| {
        if cascades == 0 {
            out.push_str("@group(1) @binding(1) var lit_compare: sampler_comparison;\n");
        }
        out.push_str("@group(2) @binding(");
        out.push_str(&decimal(u64::from(cascades)));
        out.push_str(") var lit_local_atlas: texture_depth_2d;\n");
        out.push_str(crate::text::shader!("local_shadows.wgsl"));
        *out = out.replaced(
            "weight, base, metallic, alpha);",
            "weight * lit_local_shadow(l, in.world, n, in.material), base, metallic, alpha);",
        );
        #[cfg(debug_assertions)]
        match state.seed {
            Some(LocalShadowFault::SkipSampling) => {
                *out = out.replaced("lit_local_shadow(l, in.world, n, in.material)", "1.0");
            }
            Some(LocalShadowFault::SkipInset) => {
                *out = out.replaced("clamp(uv, vec2f(1.5 * t), vec2f(1.0 - 1.5 * t))", "uv");
            }
            None => {}
        }
        let _ = state;
    },
    sync: sync_local_shadows,
    fit: fit_local_shadows,
    frame: frame_local_shadows,
    forget: |state, view| {
        state.views.retain(|v| v.view != view);
        state.shadowed.retain(|(scope, _)| *scope != Some(view));
        state.lights.retain(|l| l.key.0 != Some(view));
    },
};

fn sync_local_shadows(state: &mut State, changes: &Changes<'_>, out: &mut Records<'_>) {
    let scope = out.view();
    let tick = changes.tick();
    let starts_over = changes.starts_over();
    if state.last_tick != Some(tick) {
        state.last_tick = Some(tick);
        for light in &mut state.lights {
            light.before = light.now;
        }
    }
    for (owner, value) in changes.of::<LampShadow>() {
        let key = (scope, owner.clone());
        match state.shadowed.binary_search(&key) {
            Ok(pos) if value.is_none() => {
                state.shadowed.remove(pos);
            }
            Err(pos) if value.is_some() => {
                state.shadowed.insert(pos, key);
            }
            _ => {}
        }
    }
    let mut upsert = |owner: &Owner, part: u32, info: Option<(bool, f32, f32)>| {
        let key = (scope, owner.clone(), part);
        let found = state.lights.iter().position(|l| l.key == key);
        match info {
            None => {
                if let Some(at) = found {
                    state.lights.swap_remove(at);
                }
            }
            Some((is_spot, range, outer)) => {
                let pose = changes.pose(owner);
                match found {
                    Some(at) => {
                        let l = &mut state.lights[at];
                        l.is_spot = is_spot;
                        l.range = range;
                        l.outer = outer;
                        l.now = pose;
                        if starts_over {
                            l.before = pose;
                        }
                    }
                    None => {
                        state.lights.push(TrackedLight {
                            key,
                            is_spot,
                            range,
                            outer,
                            before: pose,
                            now: pose,
                        });
                    }
                }
            }
        }
    };
    for (owner, lamp) in changes.of::<Lamp>() {
        upsert(owner, LAMP_PART, lamp.map(|l| (false, l.range, 0.0)));
    }
    for (owner, spot) in changes.of::<Spot>() {
        upsert(
            owner,
            SPOT_PART,
            spot.map(|s| (true, s.lamp.range, s.outer)),
        );
    }
    for (owner, pose) in changes.changed_poses() {
        for light in &mut state.lights {
            if light.key.0 == scope && &light.key.1 == owner {
                light.now = *pose;
                if starts_over {
                    light.before = *pose;
                }
            }
        }
    }
    // Validate domain invariants for every shadowed Lamp or Spot (`LLP 1232.004 D2`, `P13`).
    for light in &state.lights {
        if !state.is_shadowed(light.key.0, &light.key.1) {
            continue;
        }
        assert!(
            light.range.is_finite() && light.range > 0.05,
            "L-shadow-range: shadowed Lamp/Spot requires finite range > 0.05"
        );
        if light.is_spot {
            assert!(
                light.outer.is_finite() && light.outer <= MAX_SPOT_OUTER,
                "L-shadow-spot-cone: shadowed Spot requires outer <= 80 deg ({MAX_SPOT_OUTER} rad)"
            );
        }
    }
}

/// Finite reverse-Z perspective projection matrix (`near -> 1.0`, `far -> 0.0`), column-major.
fn perspective_reverse_z(
    eye: Vec3,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
    focal: f32,
    near: f32,
    far: f32,
) -> [f32; 16] {
    let a = -near / (far - near);
    let b = (far * near) / (far - near);
    let rows = [
        [
            right.x * focal,
            right.y * focal,
            right.z * focal,
            -right.dot(eye) * focal,
        ],
        [
            up.x * focal,
            up.y * focal,
            up.z * focal,
            -up.dot(eye) * focal,
        ],
        [
            forward.x * a,
            forward.y * a,
            forward.z * a,
            b - forward.dot(eye) * a,
        ],
        [forward.x, forward.y, forward.z, -forward.dot(eye)],
    ];
    let mut m = [0.0f32; 16];
    for (r, row) in rows.into_iter().enumerate() {
        for (c, v) in row.into_iter().enumerate() {
            m[c * 4 + r] = v;
        }
    }
    m
}

fn write_tile(dst: &mut [u8], matrix: &[f32; 16], rect: [f32; 4], params: [f32; 4]) {
    let mut at = 0usize;
    for v in matrix.iter().chain(&rect).chain(&params) {
        dst[at..at + 4].copy_from_slice(&v.to_le_bytes());
        at += 4;
    }
}

const CUBE_FACES: [(Vec3, Vec3); 6] = [
    (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
    (Vec3::new(-1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
    (Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)),
    (Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, 0.0, -1.0)),
    (Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 1.0, 0.0)),
    (Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, 1.0, 0.0)),
];

fn fit_local_shadows(
    state: &mut State,
    lamps: &mut Lamps,
    at: &FrameAt,
    shadows: Option<Shadows>,
    mut socket: Option<&mut SocketLookup<'_>>,
    out: &mut Fitted<'_>,
) {
    let atlas_idx = shadows.map_or(0, |s| s.cascades as usize);
    struct Candidate<'a> {
        dist_q: u64,
        key: &'a RowKey,
        is_spot: bool,
        range: f32,
        outer: f32,
        pos: Vec3,
        right: Vec3,
        up: Vec3,
        forward: Vec3,
    }
    let mut candidates = Vec::new();
    for light in &state.lights {
        if light.key.0.is_some_and(|v| v != at.view)
            || !state.is_shadowed(light.key.0, &light.key.1)
        {
            continue;
        }
        let (pos, right, up, forward) = if let Some(lookup) = socket.as_deref_mut() {
            match lookup(light.key.0, &light.key.1) {
                Some(Some(matrix)) => {
                    let pos = matrix.point(Vec3::ZERO);
                    let forward = (matrix.point(-Vec3::Z) - pos).normalize_or_zero();
                    let up = (matrix.point(Vec3::Y) - pos).normalize_or_zero();
                    let right = forward.cross(up).normalize_or_zero();
                    let up = right.cross(forward).normalize_or_zero();
                    (pos, right, up, forward)
                }
                Some(None) => continue,
                None => {
                    let pose = light.before.lerp(light.now, at.phase);
                    (
                        pose.translation,
                        pose.rotation.rotate(Vec3::X),
                        pose.rotation.rotate(Vec3::Y),
                        pose.rotation.rotate(-Vec3::Z),
                    )
                }
            }
        } else {
            let pose = light.before.lerp(light.now, at.phase);
            (
                pose.translation,
                pose.rotation.rotate(Vec3::X),
                pose.rotation.rotate(Vec3::Y),
                pose.rotation.rotate(-Vec3::Z),
            )
        };
        let d2 = (pos - at.camera.pose.translation).length_squared();
        let dist_q = (d2 * 1000.0).clamp(0.0, u64::MAX as f32) as u64;
        candidates.push(Candidate {
            dist_q,
            key: &light.key,
            is_spot: light.is_spot,
            range: light.range,
            outer: light.outer,
            pos,
            right,
            up,
            forward,
        });
    }
    exact_game_core::data::shared_sort_by(&mut candidates, |a, b| {
        a.dist_q.cmp(&b.dist_q).then_with(|| a.key.cmp(b.key))
    });

    let cfg = state.config;
    let max_tiles = cfg.max_tiles as usize;
    let grid = cfg.atlas_size / cfg.tile_size;
    let inv_atlas = 1.0 / cfg.atlas_size as f32;
    let uv_scale = cfg.tile_size as f32 * inv_atlas;
    let texel_tile = 1.0 / cfg.tile_size as f32;
    let cube_focal = 1.0 / (1.0 + 2.0 * texel_tile);
    let params = [cfg.bias, cfg.normal_bias, texel_tile, 0.0];

    let mut gpu_bytes = vec![0u8; max_tiles * TILE_BYTES];
    let mut assignments = Vec::new();
    let mut next_tile = 0usize;
    let mut dropped = 0u32;

    for cand in candidates {
        let needed = if cand.is_spot { 1 } else { 6 };
        if next_tile + needed > max_tiles {
            dropped += 1;
            continue;
        }
        let tile_base = next_tile;
        let near = (cand.range * 0.01).clamp(0.02, 0.15);
        let far = cand.range;
        if cand.is_spot {
            let fov = (cand.outer * 2.0).min(2.85);
            let focal = 1.0 / tan(fov * 0.5);
            let m = perspective_reverse_z(
                cand.pos,
                cand.right,
                cand.up,
                cand.forward,
                focal,
                near,
                far,
            );
            let tx = (tile_base as u32) % grid;
            let ty = (tile_base as u32) / grid;
            let px_rect = [
                tx * cfg.tile_size,
                ty * cfg.tile_size,
                cfg.tile_size,
                cfg.tile_size,
            ];
            let uv_rect = [
                px_rect[0] as f32 * inv_atlas,
                px_rect[1] as f32 * inv_atlas,
                uv_scale,
                uv_scale,
            ];
            out.push_tile(atlas_idx, m, px_rect);
            write_tile(
                &mut gpu_bytes[tile_base * TILE_BYTES..(tile_base + 1) * TILE_BYTES],
                &m,
                uv_rect,
                params,
            );
            next_tile += 1;
        } else {
            for (face, &(fwd, up)) in CUBE_FACES.iter().enumerate() {
                let right = fwd.cross(up);
                let m = perspective_reverse_z(cand.pos, right, up, fwd, cube_focal, near, far);
                let slot = tile_base + face;
                let tx = (slot as u32) % grid;
                let ty = (slot as u32) / grid;
                let px_rect = [
                    tx * cfg.tile_size,
                    ty * cfg.tile_size,
                    cfg.tile_size,
                    cfg.tile_size,
                ];
                let uv_rect = [
                    px_rect[0] as f32 * inv_atlas,
                    px_rect[1] as f32 * inv_atlas,
                    uv_scale,
                    uv_scale,
                ];
                out.push_tile(atlas_idx, m, px_rect);
                write_tile(
                    &mut gpu_bytes[slot * TILE_BYTES..(slot + 1) * TILE_BYTES],
                    &m,
                    uv_rect,
                    params,
                );
            }
            next_tile += 6;
        }
        assignments.push((cand.key.clone(), [tile_base as f32, needed as f32]));
    }
    exact_game_core::data::shared_sort_by(&mut assignments, |a, b| a.0.cmp(&b.0));
    lamps.shadow_tiles = assignments;
    state.work = LocalShadowWork {
        tiles_allocated: next_tile as u32,
        dropped_shadowed_lights: dropped,
    };
    if let Some(cache) = state.views.iter_mut().find(|v| v.view == at.view) {
        cache.pending = gpu_bytes;
    } else {
        state.views.push(ViewCache {
            view: at.view,
            pending: gpu_bytes,
            uploaded: Vec::new(),
        });
    }
}

fn frame_local_shadows(state: &mut State, at: &FrameAt, out: &mut FrameData<'_>) {
    let bytes_len = state.config.max_tiles as usize * TILE_BYTES;
    let cache = match state.views.iter_mut().find(|v| v.view == at.view) {
        Some(cache) => cache,
        None => {
            state.views.push(ViewCache {
                view: at.view,
                pending: vec![0u8; bytes_len],
                uploaded: Vec::new(),
            });
            state.views.last_mut().unwrap()
        }
    };
    if out.fresh() || cache.pending != cache.uploaded {
        out.write(16, 0, &cache.pending);
        cache.uploaded.clone_from(&cache.pending);
    }
}

macro_rules! local_shadows_impl {
    ($mode:ty; $($generic:tt)*) => {
        impl $($generic)* Solids<$mode> {
            /// Enables opt-in shadowed local lights (`LampShadow` on `Lamp`/`Spot`)
            /// packed into a shared depth atlas (`LLP 1232.004`).
            ///
            /// # Panics
            /// When registered already, when neither `lamps()` nor `socket_lamps()`
            /// was called first, or when `config` violates power-of-two / capacity bounds.
            pub fn local_shadows(&mut self, config: LocalShadows) {
                self.unregistered("local_shadows", 0);
                assert!(
                    self.lamps.is_some(),
                    "A-local-shadows-lamps: call lamps() or socket_lamps() before local_shadows()"
                );
                config.validate();
                self.local_shadows = Some((State::new(config), &HOOKS));
            }

            /// Allocation counters from the most recent local-shadow frame fit.
            pub fn local_shadow_work(&self) -> LocalShadowWork {
                self.local_shadows
                    .as_ref()
                    .map_or(LocalShadowWork::default(), |(s, _)| s.work)
            }

            #[cfg(debug_assertions)]
            #[doc(hidden)]
            pub fn local_shadow_seed(&mut self, seed: LocalShadowFault) {
                self.local_shadows
                    .as_mut()
                    .expect("enable local_shadows")
                    .0
                    .seed = Some(seed);
            }
        }
    };
}
local_shadows_impl!((););
local_shadows_impl!(M; <M: crate::producer::models::Moving>);
