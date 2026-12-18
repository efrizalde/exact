//! Verification for `LLP 1232.000` D4:
//! - Calm-atmosphere `SurfacePattern::Water` & `SurfaceEffect` wakeups (`wants_frame`), view scope & `Renderer::forget`.
//! - `Particles3D` fail-closed pre-mutation validation, shader-aligned effective duration (`max(hz, 1.0)` &
//!   `max(life, 0.05)`), saturating arithmetic, per-view deadline recomputation across removals/updates/`Renderer::forget`,
//!   alpha emitter back-to-front GPU rendering, and `LookReport` entries.
#![cfg(not(target_arch = "wasm32"))]

use crate::device;
use exact_game_3d::{
    Atmosphere, Emitter3D, Material, MaterialId, ParticleBlend, ParticleShape, Particles3D, Shape,
    ShapeId, Solid, Solids, SurfaceEffect, SurfacePattern,
};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::{
    components, Camera, Data, Game, Identity, Input, Lens, Present, Read, Registration, Settings,
    Sim, Size as CoreSize, View, ViewId, ViewTick, World,
};
use exact_game_post::{Grade, Post, ToneCurve, ToneMap, ViewPost};
use exact_game_render_core::{Place, Renderer, TARGET_FORMAT};
use exact_gpu_device::{
    Command, Device, Frame, Handle, PresentTarget, ReplyBody, SampleCount, Size, SubmissionId,
    Texture, TextureDesc, TextureUsage,
};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default, Debug, PartialEq, Data)]
struct WaterState {
    show_water: bool,
    show_view_gold: bool,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Data)]
struct StepCounter(u32);

components! {
    resources: [WaterState, StepCounter],
}

static STATE_LOCK: Mutex<()> = Mutex::new(());
static WATER_CFG: Mutex<WaterState> = Mutex::new(WaterState {
    show_water: true,
    show_view_gold: false,
});

fn at_pose(x: f32, y: f32, z: f32) -> Place {
    Place(Pose {
        translation: Vec3::new(x, y, z),
        ..Pose::IDENTITY
    })
}

fn settle_frame(r: &mut Renderer, sim: &Sim, view: &View) {
    let target = Handle::new(0, 1);
    let _ = r.frame(sim, view, 1.0, PresentTarget::SharedTexture(target));
}

struct WaterGame;

impl Game for WaterGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_3d::list())
            .list(exact_game_3d::effects_list())
            .list(exact_game_post::list())
            .list(exact_game_post::grade_list())
            .list(exact_game_post::tone_map_list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(StepCounter(0));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let mut s = *w.resource::<StepCounter>();
        s.0 += 1;
        w.insert_resource(s);
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let s = *WATER_CFG.lock().unwrap_or_else(|e| e.into_inner());
        p.global(|out| {
            let _ = out.resource::<StepCounter>(w);
            // Calm atmosphere: wind[2] == 0.0 (tip sway off), wind[3] == 2.2 (default wave speed).
            out.instance("atmo").look(Atmosphere::default());
            if s.show_water {
                out.instance("pond")
                    .look(Solid::new(ShapeId(0), MaterialId(0)));
            } else {
                out.instance("stone")
                    .look(Solid::new(ShapeId(0), MaterialId(1)));
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        let s = *WATER_CFG.lock().unwrap();
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(4.0)));
        // View 1 uses width 64.0, View 0 uses width 32.0.
        if s.show_view_gold && v.size_points().width > 40.0 {
            v.instance("overlay_fx")
                .look(Solid::new(ShapeId(0), MaterialId(2)));
        }
    }
}

fn water_renderer() -> Renderer {
    let mut r = Renderer::new(Default::default(), 1, 1);
    let mut solids = Solids::new();
    solids.shape(Shape::plane(2.0, 2.0));
    solids.material(Material::new([0.2, 0.5, 0.8]).pattern(SurfacePattern::Water, 1.0, 0.7));
    solids.material(Material::new([0.5, 0.5, 0.5]).pattern(SurfacePattern::Stone, 1.0, 0.5));
    solids.material(Material::new([0.9, 0.8, 0.2]).surface_fx(SurfaceEffect::Gold));
    solids.effects();
    r.add(solids);
    r.add(Post::builtins().lit());
    r.light(ViewId(0));
    r
}

#[test]
fn calm_atmosphere_water_and_view_surface_fx_drive_wants_frame_and_forget_view() {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *WATER_CFG.lock().unwrap() = WaterState {
        show_water: true,
        show_view_gold: false,
    };
    let mut sim = Sim::new::<WaterGame>((), 1, Identity::default()).unwrap();
    let mut v0 = View::new(
        ViewId(0),
        CoreSize {
            width: 32.0,
            height: 32.0,
        },
        1.0,
    )
    .lit();
    let mut v1 = View::new(
        ViewId(1),
        CoreSize {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    )
    .lit();
    let mut r = water_renderer();
    r.light(ViewId(1));

    // Tick 1: global Water in calm atmosphere wakes wants_frame even after settling at phase 1.0!
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default());
    settle_frame(&mut r, &sim, &v0);
    assert!(
        r.wants_frame(&sim, &v0),
        "calm-atmosphere Water must keep requesting frames"
    );

    // Tick 2: replace Water with static Stone -> wants_frame becomes false once settled!
    *WATER_CFG.lock().unwrap() = WaterState {
        show_water: false,
        show_view_gold: false,
    };
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default());
    settle_frame(&mut r, &sim, &v0);
    settle_frame(&mut r, &sim, &v1);
    assert!(!r.wants_frame(&sim, &v0));
    assert!(!r.wants_frame(&sim, &v1));

    // Tick 3: add Gold surface_fx ONLY on v1 overlay -> v1 wakes, v0 stays idle!
    *WATER_CFG.lock().unwrap() = WaterState {
        show_water: false,
        show_view_gold: true,
    };
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default());
    settle_frame(&mut r, &sim, &v0);
    settle_frame(&mut r, &sim, &v1);
    assert!(!r.wants_frame(&sim, &v0));
    assert!(
        r.wants_frame(&sim, &v1),
        "view-scoped animated surface FX must keep v1 awake"
    );

    // Forgetting v1 cleans up view-scoped animated surface state cleanly; re-attaching without gold stays idle.
    r.forget(ViewId(1));
    *WATER_CFG.lock().unwrap() = WaterState {
        show_water: false,
        show_view_gold: false,
    };
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default());
    settle_frame(&mut r, &sim, &v0);
    settle_frame(&mut r, &sim, &v1);
    assert!(!r.wants_frame(&sim, &v0));
    assert!(!r.wants_frame(&sim, &v1));
}

#[derive(Clone, Copy, Default)]
struct ParticleCase {
    global_a: Option<Emitter3D>,
    global_a_x: f32,
    global_b: Option<Emitter3D>,
    view0: Option<Emitter3D>,
    view1: Option<Emitter3D>,
}

static CURRENT_CASE: Mutex<ParticleCase> = Mutex::new(ParticleCase {
    global_a: None,
    global_a_x: 0.0,
    global_b: None,
    view0: None,
    view1: None,
});

struct ParticleGame;

impl Game for ParticleGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_3d::particles_list())
            .list(exact_game_post::list())
            .list(exact_game_post::grade_list())
            .list(exact_game_post::tone_map_list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(StepCounter(0));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let mut s = *w.resource::<StepCounter>();
        s.0 += 1;
        w.insert_resource(s);
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let c = *CURRENT_CASE.lock().unwrap_or_else(|e| e.into_inner());
        p.global(|out| {
            let _ = out.resource::<StepCounter>(w);
            if let Some(e) = c.global_a {
                out.instance("ea")
                    .look(at_pose(c.global_a_x, 0.0, -3.0))
                    .look(e);
            }
            if let Some(e) = c.global_b {
                out.instance("eb").look(at_pose(0.0, 0.0, -5.0)).look(e);
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        let c = *CURRENT_CASE.lock().unwrap();
        v.camera(Camera::new(Pose::IDENTITY, Lens::perspective(0.8, 0.1)));
        v.post(Grade {
            exposure: -10.0,
            ..Grade::default()
        });
        v.post(ToneMap {
            curve: ToneCurve::Filmic,
        });
        // View 0 uses width 64.0, View 1 uses width 80.0.
        let e = if v.size_points().width < 72.0 {
            c.view0
        } else {
            c.view1
        };
        if let Some(e) = e {
            // Same instance name across both views exercises per-view keying.
            v.instance("shared_view_owner")
                .look(at_pose(0.0, 0.0, -4.0))
                .look(e);
        }
    }
}

fn particle_renderer() -> Renderer {
    let mut r = Renderer::new(Default::default(), 1, 1);
    r.add(Particles3D::new());
    r.add(Post::builtins().lit());
    r.light(ViewId(0));
    r
}

#[test]
fn particle_report_tracks_the_owner_only_for_attached_bursts() {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for world_space in [false, true] {
        let burst = Emitter3D::burst(1, 0, 1)
            .world_space(world_space)
            .velocity(Vec3::ZERO, 0.0)
            .accel(Vec3::ZERO);
        *CURRENT_CASE.lock().unwrap() = ParticleCase {
            global_a: Some(burst),
            global_a_x: -0.5,
            ..Default::default()
        };
        let mut sim = Sim::new::<ParticleGame>((), 1, Identity::default()).unwrap();
        let mut view = View::new(
            ViewId(0),
            CoreSize {
                width: 64.0,
                height: 64.0,
            },
            1.0,
        )
        .lit();
        let mut r = particle_renderer();
        r.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
        let start = r.report(&sim, &view, 1.0).seen[0].placed.rect;
        CURRENT_CASE.lock().unwrap().global_a_x = 0.5;
        r.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
        let middle = r.report(&sim, &view, 0.5).seen[0].placed.rect;
        let end = r.report(&sim, &view, 1.0).seen[0].placed.rect;
        assert!(start[2] < 32.0);
        if world_space {
            assert_eq!(middle, start);
            assert_eq!(end, start);
        } else {
            assert!(middle[0] < 32.0 && 32.0 < middle[2]);
            assert!(end[0] > 32.0);
        }
    }
}

#[test]
fn particles_effective_durations_recompute_per_view_and_forget_view() {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut sim = Sim::new::<ParticleGame>((), 1, Identity::default()).unwrap();
    let mut v0 = View::new(
        ViewId(0),
        CoreSize {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    )
    .lit();
    let mut v1 = View::new(
        ViewId(1),
        CoreSize {
            width: 80.0,
            height: 80.0,
        },
        1.0,
    )
    .lit();
    let mut r = particle_renderer();
    r.light(ViewId(1));

    // 1. Shader-aligned low tick_hz clamp: start_tick=0, tick_hz=0.0 (clamped to 1.0 Hz),
    //    life=[10.0, 10.0] => deadline = 12 (NOT 2!).
    let mut low_hz = Emitter3D::burst(8, 0, 1);
    low_hz.tick_hz = 0.0;
    low_hz.life = [10.0, 10.0];
    *CURRENT_CASE.lock().unwrap() = ParticleCase {
        global_a: Some(low_hz),
        ..Default::default()
    };
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 12, &Settings::default());
    settle_frame(&mut r, &sim, &v0);
    assert!(
        r.wants_frame(&sim, &v0),
        "tick 12 must still be active under clamped 1 Hz rate"
    );
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default()); // tick 13
    settle_frame(&mut r, &sim, &v0);
    assert!(
        !r.wants_frame(&sim, &v0),
        "tick 13 must settle once low-hz burst expires"
    );

    // 2. Shader-aligned sub-minimum life clamp: start_tick=13, life=[0, 0] (clamped to 0.05s),
    //    tick_hz=1000.0 => dur = 50 + 2 = 52 => deadline = 65!
    let mut tiny_life = Emitter3D::burst(8, 13, 2);
    tiny_life.tick_hz = 1000.0;
    tiny_life.life = [0.0, 0.0];
    *CURRENT_CASE.lock().unwrap() = ParticleCase {
        global_a: Some(tiny_life),
        ..Default::default()
    };
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 52, &Settings::default()); // tick 65
    settle_frame(&mut r, &sim, &v0);
    assert!(
        r.wants_frame(&sim, &v0),
        "tick 65 must still be active under clamped 0.05s lifetime"
    );
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default()); // tick 66
    settle_frame(&mut r, &sim, &v0);
    assert!(!r.wants_frame(&sim, &v0));

    // 3. Saturating huge finite product never overflows `+ 2`.
    let mut huge = Emitter3D::burst(4, 66, 3);
    huge.life = [1e30, 1e30];
    huge.tick_hz = 1.0;
    *CURRENT_CASE.lock().unwrap() = ParticleCase {
        global_a: Some(huge),
        ..Default::default()
    };
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default()); // tick 67
    settle_frame(&mut r, &sim, &v0);
    assert!(r.wants_frame(&sim, &v0));

    // 4. Looping <-> burst transition and removing longer burst recomputes exact deadline!
    //    At tick 68: short ends at 68 + 12 = 80; long ends at 68 + 52 = 120.
    let short = Emitter3D::burst(8, 68, 4).life(1.0, 1.0).tick_hz(10.0);
    let long = Emitter3D::burst(8, 68, 5).life(5.0, 5.0).tick_hz(10.0);
    let stream = Emitter3D::stream(8, 6);
    *CURRENT_CASE.lock().unwrap() = ParticleCase {
        global_a: Some(short),
        global_b: Some(stream),
        ..Default::default()
    };
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 23, &Settings::default()); // tick 90 (past short=80!)
    settle_frame(&mut r, &sim, &v0);
    assert!(r.wants_frame(&sim, &v0), "looping stream keeps view awake");

    // Transition stream -> long burst (deadline 120 -> still active at tick 91).
    *CURRENT_CASE.lock().unwrap() = ParticleCase {
        global_a: Some(short),
        global_b: Some(long),
        ..Default::default()
    };
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default()); // tick 91
    settle_frame(&mut r, &sim, &v0);
    assert!(r.wants_frame(&sim, &v0));

    // Remove longer burst -> remaining short burst already expired at tick 80 => settles immediately!
    *CURRENT_CASE.lock().unwrap() = ParticleCase {
        global_a: Some(short),
        global_b: None,
        ..Default::default()
    };
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default()); // tick 92
    settle_frame(&mut r, &sim, &v0);
    assert!(
        !r.wants_frame(&sim, &v0),
        "removing the longer burst must drop the deadline back to the shorter expired burst"
    );

    // 5. Two views sharing an owner name do not interfere, LookReport reports live emitters,
    //    and Renderer::forget(v1) cleans up v1's deadline and payloads cleanly!
    let view0_short = Emitter3D::burst(8, 92, 8).life(1.0, 1.0).tick_hz(10.0); // ends 104
    let view1_long = Emitter3D::burst(8, 92, 7).life(5.0, 5.0).tick_hz(10.0); // ends 144
    *CURRENT_CASE.lock().unwrap() = ParticleCase {
        view0: Some(view0_short),
        view1: Some(view1_long),
        ..Default::default()
    };
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 15, &Settings::default()); // tick 107 (past v0=104, before v1=144)
    settle_frame(&mut r, &sim, &v0);
    settle_frame(&mut r, &sim, &v1);
    assert!(
        !r.wants_frame(&sim, &v0),
        "v0's short burst must not inherit v1's longer burst deadline"
    );
    assert!(
        r.wants_frame(&sim, &v1),
        "v1's long burst must stay active independently of v0"
    );

    // LookReport must report live emitters!
    let report = r.report(&sim, &v1, 0.0);
    assert!(
        !report.seen.is_empty(),
        "Particles3D::report must emit LookReport entries for live emitters"
    );

    // Forgetting v1 cleans up v1 cleanly without affecting v0; re-attaching v1 without an emitter settles!
    r.forget(ViewId(1));
    *CURRENT_CASE.lock().unwrap() = ParticleCase {
        view0: Some(view0_short),
        ..Default::default()
    };
    r.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default()); // tick 108
    settle_frame(&mut r, &sim, &v0);
    settle_frame(&mut r, &sim, &v1);
    assert!(!r.wants_frame(&sim, &v0));
    assert!(!r.wants_frame(&sim, &v1));
}

#[test]
fn particles_refuse_invalid_emitter_before_mutating_prior_state() {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut sim = Sim::new::<ParticleGame>((), 1, Identity::default()).unwrap();
    let mut v0 = View::new(
        ViewId(0),
        CoreSize {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    )
    .lit();
    let mut r = particle_renderer();

    let valid = Emitter3D::burst(8, 0, 1).life(2.0, 2.0).tick_hz(10.0); // ends at tick 22
    *CURRENT_CASE.lock().unwrap() = ParticleCase {
        global_a: Some(valid),
        ..Default::default()
    };
    r.advance(&mut sim, &mut [&mut v0], 5, &Settings::default());
    settle_frame(&mut r, &sim, &v0);
    assert!(r.wants_frame(&sim, &v0));

    for (life, tick_hz, detail) in [
        ([f32::NAN, 1.0], 10.0, "life [NaN, 1]"),
        ([-0.5, 1.0], 10.0, "life [-0.5, 1]"),
        ([2.0, 1.0], 10.0, "life [2, 1]"),
        (valid.life, -10.0, "tick_hz -10"),
        (valid.life, f32::INFINITY, "tick_hz inf"),
        ([1.0, f32::MAX], 2.0, " * 2) overflowed f32"),
    ] {
        let bad = Emitter3D {
            life,
            tick_hz,
            ..valid
        };
        let mut sim_case = Sim::new::<ParticleGame>((), 1, Identity::default()).unwrap();
        let mut v_case = View::new(
            ViewId(0),
            CoreSize {
                width: 64.0,
                height: 64.0,
            },
            1.0,
        )
        .lit();
        let mut r_case = particle_renderer();
        *CURRENT_CASE.lock().unwrap_or_else(|e| e.into_inner()) = ParticleCase {
            global_a: Some(valid),
            global_b: None,
            ..Default::default()
        };
        r_case.advance(&mut sim_case, &mut [&mut v_case], 5, &Settings::default());
        settle_frame(&mut r_case, &sim_case, &v_case);
        assert!(r_case.wants_frame(&sim_case, &v_case));
        assert_eq!(r_case.report(&sim_case, &v_case, 0.0).seen.len(), 1);

        // Now attach the invalid emitter on the view overlay (same sim present count)
        // and verify sync panics fail-closed BEFORE mutating any prior state!
        *CURRENT_CASE.lock().unwrap_or_else(|e| e.into_inner()) = ParticleCase {
            global_a: Some(valid),
            view0: Some(bad),
            ..Default::default()
        };
        sim_case.view(&mut v_case, &Settings::default());
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            r_case.sync(&sim_case, &[&mut v_case]);
        }));
        let panic = result.expect_err("invalid emitter must panic fail-closed");
        let message = panic.downcast_ref::<String>().expect("timing diagnostic");
        assert!(
            message.starts_with("A-particle-emitter: ") && message.contains(detail),
            "{message}"
        );

        // Restore valid view overlay and re-sync: the prior valid global emitter
        // must still be intact with seen.len() == 1 and zero corrupted entries!
        *CURRENT_CASE.lock().unwrap_or_else(|e| e.into_inner()) = ParticleCase {
            global_a: Some(valid),
            view0: None,
            ..Default::default()
        };
        sim_case.view(&mut v_case, &Settings::default());
        r_case.sync(&sim_case, &[&mut v_case]);
        assert!(
            r_case.wants_frame(&sim_case, &v_case),
            "prior valid emitter must survive refused sync untouched"
        );
        assert_eq!(
            r_case.report(&sim_case, &v_case, 0.0).seen.len(),
            1,
            "only the prior valid emitter must exist after a refused sync"
        );
    }
}

fn submit_and_read_rgba8(
    dev: &mut dyn Device,
    seq: &mut u64,
    mut frame: Frame,
    tex: Handle<Texture>,
    size: [u32; 2],
) -> Vec<[u8; 4]> {
    frame.commands.push(Command::ReadTexture {
        texture: tex,
        into: 0x7701,
    });
    *seq += 1;
    let id = SubmissionId(*seq);
    dev.submit(id, &frame);
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        for r in dev.poll() {
            match r.body {
                ReplyBody::Readback {
                    id: 0x7701, bytes, ..
                } => {
                    let stride = bytes.len() / size[1] as usize;
                    let mut out = Vec::with_capacity((size[0] * size[1]) as usize);
                    for y in 0..size[1] as usize {
                        for x in 0..size[0] as usize {
                            let o = y * stride + x * 4;
                            out.push([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
                        }
                    }
                    return out;
                }
                ReplyBody::Refused(err) => panic!("refused: {err:?}"),
                ReplyBody::Fault { reason, .. } => panic!("fault: {reason}"),
                _ => {}
            }
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for particle readback"
        );
        std::thread::yield_now();
    }
}

#[test]
fn alpha_particle_emitters_render_back_to_front_on_gpu() {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut dev) = device::device() else {
        return;
    };
    let mut seq = 0u64;
    let size = [64u32, 64u32];
    let target = Handle::new(0, 1);
    let create = Frame {
        commands: vec![Command::CreateTexture(
            target,
            TextureDesc {
                size: Size {
                    width: size[0],
                    height: size[1],
                },
                format: TARGET_FORMAT,
                usage: TextureUsage::RENDER_ATTACHMENT
                    | TextureUsage::COPY_SRC
                    | TextureUsage::TEXTURE_BINDING,
                samples: SampleCount::One,
                layers: 0,
            },
        )],
        bytes: Vec::new(),
    };
    seq += 1;
    dev.submit(SubmissionId(seq), &create);
    while dev.pending() {
        let _ = dev.poll();
        std::thread::yield_now();
    }

    // Deterministic bursts at tick 0 with 5.0s lifetime (at tick 5, u ~= 0.017 << 0.65 so alpha is exact!).
    // Test BOTH orders: (1) near red (`ea` at z=-3) + far green (`eb` at z=-5) => red blends OVER green!
    // (2) near green (`ea` at z=-3) + far red (`eb` at z=-5) => green blends OVER red!
    let make_emitter = |seed: u32, colour: [f32; 4], sz: f32| {
        let mut e = Emitter3D::burst(1, 0, seed)
            .life(5.0, 5.0)
            .shape(ParticleShape::SoftDisc)
            .blend(ParticleBlend::Alpha)
            .velocity(Vec3::ZERO, 0.0)
            .accel(Vec3::ZERO)
            .size(sz, sz)
            .colour(colour, colour);
        e.world_space = false;
        e.fade_in = false;
        e
    };
    let red = make_emitter(1, [800.0, 0.0, 0.0, 0.85], 2.5);
    let green = make_emitter(2, [0.0, 800.0, 0.0, 0.85], 3.5);

    *CURRENT_CASE.lock().unwrap_or_else(|e| e.into_inner()) = ParticleCase {
        global_a: Some(red),
        global_b: Some(green),
        ..Default::default()
    };
    let mut sim = Sim::new::<ParticleGame>((), 1, Identity::default()).unwrap();
    let mut v0 = View::new(
        ViewId(0),
        CoreSize {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    )
    .lit();
    let mut r = particle_renderer();
    r.advance(&mut sim, &mut [&mut v0], 5, &Settings::default());
    let frame = r.frame(&sim, &v0, 0.0, PresentTarget::SharedTexture(target));
    let px = submit_and_read_rgba8(&mut dev, &mut seq, frame, target, size);
    let center = px[(32 * 64 + 32) as usize];
    assert!(
        i32::from(center[0]) > i32::from(center[1]) + 40,
        "near alpha red emitter must blend OVER far green emitter (center pixel = {center:?})"
    );
}

#[test]
fn particles_refuse_non_finite_kinematics_colours_sizes_and_spawn() {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = Emitter3D::burst(4, 0, 1);
    let bad_emitters = [
        Emitter3D {
            velocity: Vec3::new(f32::NAN, 0.0, 0.0),
            ..base
        },
        Emitter3D {
            accel: Vec3::new(0.0, f32::INFINITY, 0.0),
            ..base
        },
        Emitter3D {
            colour_start: [f32::NAN, 1.0, 1.0, 1.0],
            ..base
        },
        Emitter3D {
            colour_end: [1.0, f32::INFINITY, 1.0, 0.0],
            ..base
        },
        Emitter3D {
            size: [f32::NAN, 0.1],
            ..base
        },
        Emitter3D { drag: -1.0, ..base },
        Emitter3D {
            spawn: exact_game_3d::SpawnShape::Sphere(f32::NAN),
            ..base
        },
    ];
    for bad in bad_emitters {
        *CURRENT_CASE.lock().unwrap_or_else(|e| e.into_inner()) = ParticleCase {
            global_a: Some(bad),
            ..Default::default()
        };
        let mut sim = Sim::new::<ParticleGame>((), 1, Identity::default()).unwrap();
        let mut v0 = View::new(
            ViewId(0),
            CoreSize {
                width: 64.0,
                height: 64.0,
            },
            1.0,
        )
        .lit();
        let mut r = particle_renderer();
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            r.advance(&mut sim, &mut [&mut v0], 1, &Settings::default());
        }))
        .is_err();
        assert!(panicked, "invalid Emitter3D was admitted: {bad:?}");
    }
}
