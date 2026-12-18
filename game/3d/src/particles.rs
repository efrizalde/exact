//! GPU-evaluated 3D particle producer ([`Particles3D`]) for linear HDR scenes.
//!
//! Each [`Emitter3D`] look writes one 160-byte payload once and evaluates all
//! particle motion, turbulence, velocity-aligned streaks, and colour/size ramps
//! on the GPU from the renderer's displayed tick — zero per-frame CPU stepping.

use exact_game_core::math::{Pose, Vec3};
use exact_game_core::{components, Owner, Tick, ViewId};
use exact_game_render_core::{
    Batch, Blend, Changes, Draw, Pass, PassTarget, PayloadId, Pipeline, PipelineId, Placed,
    Producer, Records, Registrar, Reported, Role, ViewMath,
};

const PAYLOAD: usize = 160;
#[cfg(not(exact_baked_shaders))]
const WGSL: &str = crate::text::shader!("particles.wgsl");

/// Blending mode for a 3D particle emitter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParticleBlend {
    #[default]
    Alpha,
    Additive,
}

/// Procedural billboard shape drawn for each particle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParticleShape {
    #[default]
    SoftDisc = 0,
    Droplet = 1,
    Streak = 2,
    Sparkle = 3,
}

/// Volume within which particles spawn relative to the emitter origin.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SpawnShape {
    #[default]
    Point,
    Box(Vec3),
    Sphere(f32),
    Cone(f32),
}

/// One GPU-evaluated 3D particle burst or looping stream.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emitter3D {
    pub count: u32,
    pub start_tick: u64,
    pub seed: u32,
    pub tick_hz: f32,
    pub life: [f32; 2],
    pub spawn: SpawnShape,
    pub velocity: Vec3,
    pub velocity_spread: f32,
    pub accel: Vec3,
    pub drag: f32,
    pub turbulence: f32,
    pub colour_start: [f32; 4],
    pub colour_end: [f32; 4],
    pub size: [f32; 2],
    pub stretch: f32,
    pub shape: ParticleShape,
    pub blend: ParticleBlend,
    pub looping: bool,
    pub world_space: bool,
    pub fade_in: bool,
}

impl Emitter3D {
    pub fn burst(count: u32, start_tick: u64, seed: u32) -> Self {
        Self {
            count: count.clamp(1, 4096),
            start_tick,
            seed,
            tick_hz: 60.0,
            life: [0.4, 0.8],
            spawn: SpawnShape::Point,
            velocity: Vec3::new(0.0, 2.0, 0.0),
            velocity_spread: 1.2,
            accel: Vec3::new(0.0, -9.8, 0.0),
            drag: 0.5,
            turbulence: 0.0,
            colour_start: [4000.0, 4000.0, 4000.0, 1.0],
            colour_end: [4000.0, 4000.0, 4000.0, 0.0],
            size: [0.12, 0.04],
            stretch: 1.0,
            shape: ParticleShape::Droplet,
            blend: ParticleBlend::Alpha,
            looping: false,
            world_space: true,
            fade_in: false,
        }
    }

    pub fn stream(count: u32, seed: u32) -> Self {
        Self {
            looping: true,
            fade_in: true,
            world_space: false,
            ..Self::burst(count, 0, seed)
        }
    }

    pub fn life(mut self, min_s: f32, max_s: f32) -> Self {
        self.life = [min_s, max_s.max(min_s)];
        self
    }

    pub fn spawn(mut self, spawn: SpawnShape) -> Self {
        self.spawn = spawn;
        self
    }

    pub fn velocity(mut self, velocity: Vec3, spread: f32) -> Self {
        self.velocity = velocity;
        self.velocity_spread = spread;
        self
    }

    pub fn accel(mut self, accel: Vec3) -> Self {
        self.accel = accel;
        self
    }

    pub fn drag(mut self, drag: f32) -> Self {
        self.drag = drag;
        self
    }

    pub fn turbulence(mut self, turbulence: f32) -> Self {
        self.turbulence = turbulence;
        self
    }

    pub fn colour(mut self, start: [f32; 4], end: [f32; 4]) -> Self {
        self.colour_start = start;
        self.colour_end = end;
        self
    }

    pub fn size(mut self, start: f32, end: f32) -> Self {
        self.size = [start, end];
        self
    }

    pub fn stretch(mut self, stretch: f32) -> Self {
        self.stretch = stretch;
        self
    }

    pub fn shape(mut self, shape: ParticleShape) -> Self {
        self.shape = shape;
        self
    }

    pub fn blend(mut self, blend: ParticleBlend) -> Self {
        self.blend = blend;
        self
    }

    pub fn world_space(mut self, world_space: bool) -> Self {
        self.world_space = world_space;
        self
    }

    pub fn tick_hz(mut self, hz: f32) -> Self {
        self.tick_hz = hz.max(1.0);
        self
    }
}

components! {
    looks: [Emitter3D],
}
pub use self::list as particles_list;

struct LiveEmitter {
    view: Option<ViewId>,
    owner: Owner,
    payload: PayloadId,
    blend: usize,
    looping: bool,
    end_tick: Option<Tick>,
}

/// Producer that draws [`Emitter3D`] looks in linear HDR views with depth testing.
///
/// Alpha-blended emitters are ordered back-to-front per view by emitter origin
/// (not per individual particle within one emitter); additive emitters are
/// order-independent.
#[derive(Default)]
pub struct Particles3D {
    pipelines: Option<[PipelineId; 3]>,
    dummy: Option<exact_game_render_core::GeometryId>,
    counts: [u32; 2],
    live: Vec<LiveEmitter>,
}

fn keep_key(key: u64, _pose: &Pose) -> u64 {
    key
}

fn validate_emitter(emitter: &Emitter3D, origin: Vec3) -> Option<Tick> {
    let finite_v3 = |v: Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
    assert!(
        finite_v3(origin),
        "A-particle-emitter: emitter origin must be finite"
    );
    match emitter.spawn {
        SpawnShape::Point => {}
        SpawnShape::Box(v) => assert!(
            finite_v3(v) && v.x >= 0.0 && v.y >= 0.0 && v.z >= 0.0,
            "A-particle-emitter: SpawnShape::Box half-extents must be finite and non-negative"
        ),
        SpawnShape::Sphere(r) | SpawnShape::Cone(r) => assert!(
            r.is_finite() && r >= 0.0,
            "A-particle-emitter: spawn radius must be finite and non-negative"
        ),
    }
    assert!(
        finite_v3(emitter.velocity)
            && emitter.velocity_spread.is_finite()
            && emitter.velocity_spread >= 0.0
            && finite_v3(emitter.accel)
            && emitter.drag.is_finite()
            && emitter.drag >= 0.0
            && emitter.turbulence.is_finite()
            && emitter.turbulence >= 0.0,
        "A-particle-emitter: kinematics (velocity, spread, accel, drag, turbulence) must be finite"
    );
    assert!(
        emitter.colour_start.iter().all(|c| c.is_finite())
            && emitter.colour_end.iter().all(|c| c.is_finite()),
        "A-particle-emitter: colour_start and colour_end must be finite"
    );
    assert!(
        emitter.size[0].is_finite()
            && emitter.size[0] >= 0.0
            && emitter.size[1].is_finite()
            && emitter.size[1] >= 0.0
            && emitter.stretch.is_finite()
            && emitter.stretch >= 0.0,
        "A-particle-emitter: size and stretch must be finite and non-negative"
    );
    burst_end_tick(emitter)
}

fn burst_end_tick(emitter: &Emitter3D) -> Option<Tick> {
    // Ordinary panics in a web delivery report a code without formatting the values.
    const WEB_DELIVERY: bool = cfg!(all(target_arch = "wasm32", not(debug_assertions)));
    let [min, max] = emitter.life;
    let hz = emitter.tick_hz;
    if !(min.is_finite() && min >= 0.0 && max.is_finite() && max >= min) {
        if WEB_DELIVERY {
            panic!("A-particle-emitter: life must be finite, non-negative, and ordered");
        }
        panic!("A-particle-emitter: life [{min}, {max}] must be finite, non-negative, and ordered (life[1] >= life[0])");
    }
    if !hz.is_finite() || hz < 0.0 {
        if WEB_DELIVERY {
            panic!("A-particle-emitter: tick_hz must be finite and non-negative");
        }
        panic!("A-particle-emitter: tick_hz {hz} must be finite and non-negative");
    }
    if emitter.looping {
        return None;
    }
    // Match `particles.wgsl` clamps: effective rate >= 1.0 Hz, effective life >= 0.05 s.
    let eff_hz = hz.max(1.0);
    let eff_life = max.max(min).max(0.05);
    let raw_ticks = eff_life * eff_hz;
    if !raw_ticks.is_finite() {
        if WEB_DELIVERY {
            panic!("A-particle-emitter: effective duration overflowed f32");
        }
        panic!("A-particle-emitter: effective duration ({eff_life} * {eff_hz}) overflowed f32");
    }
    let dur = (raw_ticks.ceil() as u64).saturating_add(2);
    Some(Tick(emitter.start_tick.saturating_add(dur)))
}

impl Particles3D {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Producer for Particles3D {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("particles3d");
        r.look::<Emitter3D>();
        r.displayed_tick();
        r.deadline();
        r.payload(PAYLOAD);
        r.back_to_front();
        r.pose_order(keep_key);
        r.shader_part(1, &[1]);
        exact_game_render_core::shader_baked_or!(r, WGSL);
        self.dummy = Some(r.geometry(
            &[exact_game_render_core::VertexFormat::Float32],
            vec![0; 4],
            None,
        ));
        let alpha = r.pipeline(
            Pipeline::new(Role::Color, "p3d_vertex", &[])
                .procedural()
                .fragment("p3d_fragment")
                .blend(Blend::Alpha)
                .back_to_front()
                .depth_write(false)
                .linear(),
        );
        let add = r.pipeline(
            Pipeline::new(Role::Color, "p3d_vertex", &[])
                .procedural()
                .fragment("p3d_fragment")
                .blend(Blend::Add)
                .depth_write(false)
                .linear(),
        );
        let base = r.pipeline(
            Pipeline::new(
                Role::Color,
                "p3d_vertex",
                &[exact_game_render_core::VertexFormat::Float32],
            )
            .fragment("p3d_fragment")
            .depth_write(false)
            .linear(),
        );
        self.pipelines = Some([alpha, add, base]);
    }

    fn until(&self, view: ViewId) -> Option<Tick> {
        let mut max_end: Option<Tick> = None;
        for e in &self.live {
            if e.view.is_some() && e.view != Some(view) {
                continue;
            }
            if e.looping {
                return Some(Tick(u64::MAX));
            }
            max_end = max_end.max(e.end_tick);
        }
        max_end
    }

    fn forget_view(&mut self, view: ViewId) {
        let mut i = 0;
        while i < self.live.len() {
            if self.live[i].view == Some(view) {
                let removed = self.live.swap_remove(i);
                self.counts[removed.blend] -= 1;
            } else {
                i += 1;
            }
        }
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        // Validate every incoming emitter BEFORE mutating state (`P13`).
        for (owner, value) in changes.of::<Emitter3D>() {
            if let Some(emitter) = value {
                let _ = validate_emitter(emitter, changes.pose(owner).translation);
            }
        }
        let view = out.view();
        for (owner, value) in changes.of::<Emitter3D>() {
            let existing = self
                .live
                .iter()
                .position(|e| e.view == view && &e.owner == owner);
            let Some(emitter) = value else {
                if let Some(at) = existing {
                    let removed = self.live.swap_remove(at);
                    self.counts[removed.blend] -= 1;
                }
                if let Some(rec) = out.remove(owner, 0) {
                    if let Some(payload) = rec.payload {
                        out.free_payload(payload);
                    }
                }
                continue;
            };
            let end_tick = burst_end_tick(emitter);
            let origin = changes.pose(owner).translation;
            let count = emitter.count.clamp(1, 4096);
            let bytes = encode(emitter, origin, count);
            let blend = usize::from(emitter.blend == ParticleBlend::Additive);
            let key = (blend as u64) << 60;
            let ordered = blend == 0;
            if let Some(at) = existing {
                let entry = &mut self.live[at];
                if entry.blend != blend {
                    self.counts[entry.blend] -= 1;
                    self.counts[blend] += 1;
                    entry.blend = blend;
                }
                entry.looping = emitter.looping;
                entry.end_tick = end_tick;
                out.update_payload(entry.payload, &bytes);
                out.set(
                    owner,
                    0,
                    Draw::new(key)
                        .payload(entry.payload)
                        .count(count)
                        .ordered_by_pose(ordered),
                );
            } else {
                let payload = out.payload(&bytes);
                self.counts[blend] += 1;
                self.live.push(LiveEmitter {
                    view,
                    owner: owner.clone(),
                    payload,
                    blend,
                    looping: emitter.looping,
                    end_tick,
                });
                out.set(
                    owner,
                    0,
                    Draw::new(key)
                        .payload(payload)
                        .count(count)
                        .ordered_by_pose(ordered),
                );
            }
        }
    }

    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        if role != Role::Color || !matches!(pass.target(), PassTarget::Linear(..)) {
            return;
        }
        let (Some(pipelines), Some(dummy)) = (self.pipelines, self.dummy) else {
            return;
        };
        for blend in 0..2 {
            if self.counts[blend] == 0 {
                continue;
            }
            let start = (blend as u64) << 60;
            let end = start + (1u64 << 60);
            pass.draw(
                Batch::new(pipelines[2], dummy)
                    .counted(pipelines[blend], 6)
                    .keys(start..end),
            );
        }
    }

    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        out.each(|posed| {
            let p = posed.payload;
            if p.len() < PAYLOAD {
                return None;
            }
            let read_f32 = |slot: usize| {
                let at = slot * 4;
                f32::from_le_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]])
            };
            let ext = Vec3::new(read_f32(0).abs(), read_f32(1).abs(), read_f32(2).abs());
            let radius = read_f32(20).abs().max(read_f32(21).abs()).max(0.05);
            let half = Vec3::new(ext.x.max(radius), ext.y.max(radius), ext.z.max(radius));
            let world_space = read_f32(32) as u32 & 2 != 0;
            let center = if world_space {
                Vec3::new(read_f32(33), read_f32(34), read_f32(35))
            } else {
                posed.pose.translation
            };
            let [cx, cy, depth] = view.project(center)?;
            let mut rect = [cx, cy, cx, cy];
            for corner in 0..8 {
                let sign = |bit: u32| if corner >> bit & 1 == 0 { -1.0 } else { 1.0 };
                let at = center + Vec3::new(sign(0) * half.x, sign(1) * half.y, sign(2) * half.z);
                if let Some([x, y, _]) = view.project(at) {
                    rect = [
                        rect[0].min(x),
                        rect[1].min(y),
                        rect[2].max(x),
                        rect[3].max(y),
                    ];
                }
            }
            let tint = [0, 1, 2, 3].map(|c| {
                let v = read_f32(12 + c).clamp(0.0, 1.0);
                (v * 255.0 + 0.5) as u8
            });
            Some(Placed::new(rect, depth).tint(tint))
        });
    }
}

fn encode(e: &Emitter3D, origin: Vec3, count: u32) -> [u8; PAYLOAD] {
    let (ext, spawn_kind) = match e.spawn {
        SpawnShape::Point => (Vec3::ZERO, 0.0f32),
        SpawnShape::Box(v) => (v, 0.0),
        SpawnShape::Sphere(r) => (Vec3::splat(r), 1.0),
        SpawnShape::Cone(r) => (Vec3::new(r, 0.0, r), 2.0),
    };
    let flags =
        u32::from(e.looping) | (u32::from(e.world_space) << 1) | (u32::from(e.fade_in) << 2);
    let slots: [f32; 40] = [
        ext.x,
        ext.y,
        ext.z,
        spawn_kind,
        e.velocity.x,
        e.velocity.y,
        e.velocity.z,
        e.velocity_spread,
        e.accel.x,
        e.accel.y,
        e.accel.z,
        e.drag,
        e.colour_start[0],
        e.colour_start[1],
        e.colour_start[2],
        e.colour_start[3],
        e.colour_end[0],
        e.colour_end[1],
        e.colour_end[2],
        e.colour_end[3],
        e.size[0],
        e.size[1],
        e.stretch,
        e.turbulence,
        e.life[0],
        e.life[1],
        e.tick_hz,
        e.shape as u32 as f32,
        f32::from_bits(e.start_tick as u32),
        f32::from_bits((e.start_tick >> 32) as u32),
        count as f32,
        f32::from_bits(e.seed),
        flags as f32,
        origin.x,
        origin.y,
        origin.z,
        0.0,
        0.0,
        0.0,
        0.0,
    ];
    let mut out = [0u8; PAYLOAD];
    for (i, v) in slots.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}
