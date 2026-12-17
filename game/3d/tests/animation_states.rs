use crate::animation_scene;
use crate::device;
use exact_game_3d::{Animate, AnimationState, ModelLook};
use exact_game_asset::Model;
use exact_game_clips::{Clip, ClipId, FrameClips, Library, Mode, Playing};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_render_core::Renderer;

#[derive(Clone, Copy, Default, PartialEq, Data)]
struct Control {
    hidden: bool,
    tinted: bool,
    overlay: bool,
    scenery: bool,
}
#[derive(Clone, Copy, Default, Data)]
struct Args {
    paused: bool,
    moving: bool,
}
components! { resources: [Control] }
struct Scene;
impl Game for Scene {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_clips::list())
            .list(exact_game_3d::list())
            .list(exact_game_3d::animation_list())
            .pause("paused")
    }
    fn setup(w: &mut World, args: &Args) {
        w.insert_resource(Control::default());
        w.insert_resource(
            Library::new(vec![Clip::build("turn", 1).finish().unwrap()], vec![]).unwrap(),
        );
        let e = w.spawn(Transform(Pose::IDENTITY));
        let mut playing = Playing::new(ClipId::of("turn"), Mode::Loop);
        playing.seek(32768);
        playing.set_rate(if args.moving { 32768 } else { 0 });
        w.insert(e, playing);
    }
    fn tick(w: &mut World, _: &Input, _: &Args) {
        exact_game_clips::advance_into(w, &mut Vec::new());
        w.query::<&mut Transform>()
            .for_each(|mut pose| pose.0.translation.x += 1.0);
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let control = *w.resource::<Control>();
        let library = w.resource::<Library>();
        p.global(|out| {
            if control.scenery {
                out.instance("scenery").look(ModelLook::of(Model(1)));
            }
            out.instance("sun")
                .look(exact_game_3d::Sun::new(Vec3::new(-0.7, -0.3, -1.0), 1000.0));
        });
        p.each::<Playing>(w, |_, playing, out| {
            out.look(Animate(FrameClips::read(
                &library,
                exact_game_clips::Playback::Playing(playing),
            )));
            if !control.hidden {
                let mut model = ModelLook::of(Model(1));
                if control.tinted {
                    model = model.base([0.5, 1.0, 1.0, 1.0]);
                }
                out.look(model);
            }
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(
            Pose {
                translation: Vec3::new(0.0, 0.0, 5.0),
                ..Pose::IDENTITY
            },
            Lens::orthographic(3.0),
        ));
        if w.resource::<Control>().overlay && v.size_points().width > 96.0 {
            let library = w.resource::<Library>();
            let playing = Playing::new(ClipId::of("turn"), Mode::Loop);
            v.instance("overlay")
                .look(ModelLook::of(Model(1)))
                .look(Animate(FrameClips::read(
                    &library,
                    exact_game_clips::Playback::Playing(&playing),
                )));
        }
    }
}
fn view(id: u32) -> View {
    View::new(
        ViewId(id),
        Size {
            width: 96.0 + id as f32 * 8.0,
            height: 64.0,
        },
        1.0,
    )
    .lit()
}
fn setup(args: Args, capacity: u32, rows: u32) -> (Sim, View, Renderer, AnimationState) {
    let (mut r, state, refusal) = animation_scene::renderer(
        animation_scene::Args {
            count: 1,
            playing: 1,
            shadows: false,
        },
        animation_scene::record(),
        true,
        capacity,
        rows,
    );
    assert!(refusal.is_none());
    let mut sim = Sim::new::<Scene>(args, 1, Identity::default()).unwrap();
    let mut v = view(0);
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    (sim, v, r, state.unwrap())
}
fn owner() -> Owner {
    Owner::Entity(Entity {
        index: 0,
        generation: 0,
    })
}
#[test]
fn a_new_owner_holds_its_clock_until_the_next_tick() {
    let (sim, v, r, state) = setup(
        Args {
            moving: true,
            ..Args::default()
        },
        1,
        8,
    );
    let first = state.node(None, &owner(), (sim.tick(), 0.5), 1).unwrap();
    let wrist = first.point(Vec3::ZERO);
    assert!((wrist.x - core::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
    assert!((wrist.y - core::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
    for phase in [0.25, 0.75, 1.0] {
        assert_eq!(
            state.node(None, &owner(), (sim.tick(), phase), 1),
            Some(first)
        );
        assert_eq!(r.report(&sim, &v, phase).seen, r.report(&sim, &v, 0.0).seen);
    }
}

#[test]
fn the_last_tick_supplies_the_limb_interval_and_its_endpoint() {
    let (mut sim, mut v, mut r, state) = setup(
        Args {
            moving: true,
            ..Args::default()
        },
        1,
        8,
    );
    sim.edit(|w| {
        let mut p = Playing::new(ClipId::of("turn"), Mode::Once);
        p.seek(0);
        w.insert(
            Entity {
                index: 0,
                generation: 0,
            },
            p,
        );
    });
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    let wrist = state
        .node(None, &owner(), (sim.tick(), 0.5), 1)
        .unwrap()
        .point(Vec3::ZERO);
    assert!((wrist.length() - 1.0).abs() < 1e-5);
    assert!((wrist.x - core::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
    assert!((wrist.y - core::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
    let end = state
        .node(None, &owner(), (sim.tick(), 1.0), 1)
        .unwrap()
        .point(Vec3::ZERO);
    assert!(end.x.abs() < 1e-5 && (end.y - 1.0).abs() < 1e-5);
}
fn edit(sim: &mut Sim, v: &mut View, r: &mut Renderer, control: Control) {
    sim.edit(|w| w.insert_resource(control));
    r.advance(sim, &mut [v], 0, &Settings::default());
}
#[test]
fn replacing_only_the_model_keeps_its_playback() {
    let (mut sim, mut v, mut r, state) = setup(Args::default(), 1, 8);
    let before = state.node(None, &owner(), (sim.tick(), 0.5), 1).unwrap();
    edit(
        &mut sim,
        &mut v,
        &mut r,
        Control {
            hidden: true,
            ..Control::default()
        },
    );
    assert!(state.node(None, &owner(), (sim.tick(), 0.5), 1).is_none());
    edit(&mut sim, &mut v, &mut r, Control::default());
    assert_eq!(
        state.node(None, &owner(), (sim.tick(), 0.5), 1),
        Some(before)
    );
}
#[test]
#[cfg(debug_assertions)]
fn a_tint_edit_does_not_pair_or_compose_a_paused_instance() {
    let (mut sim, mut v, mut r, state) = setup(Args::default(), 1, 8);
    animation_scene::frame(&sim, &v, &mut r, 0.0, true);
    state.clear_work();
    edit(
        &mut sim,
        &mut v,
        &mut r,
        Control {
            tinted: true,
            ..Control::default()
        },
    );
    animation_scene::frame(&sim, &v, &mut r, 0.5, false);
    assert_eq!(state.work().composed, 0);
    assert_eq!(state.work().written, 0);
}
#[test]
fn a_paused_world_freezes_playback_and_settles() {
    let (mut sim, mut v, mut r, _) = setup(
        Args {
            moving: true,
            ..Args::default()
        },
        1,
        8,
    );
    r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    animation_scene::frame(&sim, &v, &mut r, 0.0, true);
    sim.set_args(Args {
        paused: true,
        moving: true,
    });
    let tick = sim.tick();
    r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    assert_eq!(sim.tick(), tick);
    for phase in [0.25, 0.75, 1.0] {
        animation_scene::frame(&sim, &v, &mut r, phase, false);
    }
    let before = r.report(&sim, &v, 1.0);
    animation_scene::frame(&sim, &v, &mut r, 1.0, false);
    assert_eq!(before.seen, r.report(&sim, &v, 1.0).seen);
    assert!(!r.wants_frame(&sim, &v));
}

#[test]
#[ignore = "paused owner pixels run hourly"]
fn a_moved_paused_owner_and_its_palette_use_the_same_frame_phase() {
    let draw = |paused| {
        let (mut sim, mut v, mut r, _) = setup(
            Args {
                moving: true,
                ..Args::default()
            },
            1,
            8,
        );
        // Avoid a full loop returning to an indistinguishable saved clock.
        sim.edit(|w| {
            w.require_mut::<Playing>(Entity {
                index: 0,
                generation: 0,
            })
            .set_rate(32768)
        });
        r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
        r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        sim.set_args(Args {
            paused,
            moving: true,
        });
        r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
        let mut frames = Vec::new();
        let mut reports = Vec::new();
        for phase in [0.25, 0.75, 1.0, 1.0] {
            frames.push(animation_scene::frame(
                &sim,
                &v,
                &mut r,
                phase,
                frames.is_empty(),
            ));
            reports.push(r.report(&sim, &v, phase).seen);
        }
        assert_eq!(reports[2], reports[3]);
        assert_eq!(r.wants_frame(&sim, &v), !paused);
        let pixels = device::draw(&mut device::device().expect("adapter"), &frames);
        assert_eq!(pixels[2], pixels[3]);
        (reports, pixels)
    };
    let moving = draw(false);
    let paused = draw(true);
    assert_eq!(moving, paused);
    assert_ne!(paused.0[0], paused.0[1]);
    assert!(
        paused.1[0] != paused.1[1],
        "moving owner must change pixels"
    );
}
#[test]
#[cfg(debug_assertions)]
fn a_freed_slot_cannot_enter_another_views_frame() {
    let (mut sim, mut a, mut r, state) = setup(
        Args {
            moving: true,
            ..Args::default()
        },
        1,
        8,
    );
    let mut b = view(1);
    r.advance(&mut sim, &mut [&mut a, &mut b], 0, &Settings::default());
    r.advance(&mut sim, &mut [&mut a, &mut b], 1, &Settings::default());
    animation_scene::frame(&sim, &a, &mut r, 1.0, true);
    state.node(None, &owner(), (sim.tick(), 0.25), 1).unwrap();
    sim.edit(|w| {
        w.insert_resource(Control {
            hidden: true,
            overlay: true,
            ..Control::default()
        })
    });
    r.advance(&mut sim, &mut [&mut a, &mut b], 0, &Settings::default());
    state.clear_work();
    animation_scene::frame(&sim, &a, &mut r, 1.0, false);
    assert_eq!(state.work().composed, 0);
    assert_eq!(state.work().written, 0);
    assert!(!r.wants_frame(&sim, &a));
}
#[test]
fn a_waiting_model_takes_a_slot_when_its_holder_leaves() {
    let (mut sim, mut v, mut r, state) = setup(Args::default(), 1, 8);
    let waiting = sim.edit(|w| {
        let e = w.spawn(Transform(Pose::IDENTITY));
        let mut playing = Playing::new(ClipId::of("turn"), Mode::Loop);
        playing.seek(32768);
        playing.set_rate(0);
        w.insert(e, playing);
        e
    });
    let waiting = Owner::Entity(waiting);
    let expected = state.node(None, &owner(), (sim.tick(), 0.5), 1).unwrap();
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    let report = r.report(&sim, &v, 0.5);
    assert!(report
        .rejected
        .iter()
        .any(|r| r.reason == "A-animate-capacity" && r.owner == waiting));
    let Owner::Entity(first) = owner() else {
        unreachable!()
    };
    sim.edit(|w| {
        assert!(w.despawn(first));
    });
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    assert!(r.report(&sim, &v, 0.5).rejected.is_empty());
    assert_eq!(
        state.node(None, &waiting, (sim.tick(), 0.5), 1),
        Some(expected)
    );
}

#[test]
fn a_waiting_model_draws_its_own_pose_after_a_slot_opens() {
    let draw = |capacity| {
        let (mut sim, mut v, mut r, _) = setup(Args::default(), capacity, 8);
        sim.edit(|w| {
            let waiting = w.spawn(Transform(Pose {
                translation: Vec3::new(-1.5, 0.0, 0.0),
                ..Pose::IDENTITY
            }));
            let mut playing = Playing::new(ClipId::of("turn"), Mode::Loop);
            playing.seek(49152);
            playing.set_rate(0);
            w.insert(waiting, playing);
        });
        r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
        let before = animation_scene::frame(&sim, &v, &mut r, 1.0, true);
        let Owner::Entity(first) = owner() else {
            unreachable!()
        };
        sim.edit(|w| assert!(w.despawn(first)));
        r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
        let after = animation_scene::frame(&sim, &v, &mut r, 1.0, false);
        device::draw(&mut device::device().expect("adapter"), &[before, after])
    };
    let reference = draw(2);
    let limited = draw(1);
    assert!(reference[1].iter().step_by(4).any(|&red| red > 20));
    assert!(limited[0] != reference[0], "waiting pose was not visible");
    assert!(
        limited[1] == reference[1],
        "the recovered draw still uses the rest pose"
    );
}

#[test]
fn a_waiting_overlay_recovers_when_a_world_owner_leaves() {
    let (mut sim, mut v, mut r, _) = setup(Args::default(), 1, 8);
    let mut overlay = view(1);
    sim.edit(|w| w.resource_mut::<Control>().overlay = true);
    r.advance(
        &mut sim,
        &mut [&mut v, &mut overlay],
        0,
        &Settings::default(),
    );
    let refused = r.report(&sim, &overlay, 0.5);
    assert!(refused
        .rejected
        .iter()
        .any(|r| r.overlay && r.reason == "A-animate-capacity"));
    sim.edit(|w| w.resource_mut::<Control>().hidden = true);
    r.advance(
        &mut sim,
        &mut [&mut v, &mut overlay],
        0,
        &Settings::default(),
    );
    let recovered = r.report(&sim, &overlay, 0.5);
    assert!(recovered.rejected.is_empty());
    assert_eq!(recovered.capacities[0].used, 1);
    assert_eq!(recovered.capacities[0].refused, 0);
}

#[test]
fn excess_instances_keep_a_fallback_and_other_instances() {
    let (mut sim, mut v, mut r, state) = setup(Args::default(), 1, 8);
    let before = state.node(None, &owner(), (sim.tick(), 0.5), 1).unwrap();
    sim.edit(|w| {
        let e = w.spawn(Transform(Pose::IDENTITY));
        w.insert(e, Playing::new(ClipId::of("turn"), Mode::Loop));
    });
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    let report = r.report(&sim, &v, 0.5);
    assert!(report
        .rejected
        .iter()
        .any(|r| r.reason == "A-animate-capacity"));
    assert_eq!(report.seen.len(), 2);
    let mut slots = report.capacities[0];
    assert_eq!(slots.code, "A-animate-capacity");
    assert_eq!(
        (slots.used, slots.peak, slots.capacity, slots.refused),
        (1, 1, 1, 1)
    );
    assert_eq!(
        state.node(None, &owner(), (sim.tick(), 0.5), 1),
        Some(before)
    );
    sim.edit(|w| w.resource_mut::<Control>().hidden = true);
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    slots.used = 0;
    slots.refused = 0;
    assert_eq!(r.report(&sim, &v, 0.5).capacities, [slots]);
    sim.edit(|w| w.resource_mut::<Control>().scenery = true);
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    slots.used = 1;
    assert_eq!(r.report(&sim, &v, 0.5).capacities, [slots]);
    let mut overlay = view(1);
    sim.edit(|w| {
        let mut control = w.resource_mut::<Control>();
        control.scenery = false;
        control.overlay = true;
    });
    r.advance(
        &mut sim,
        &mut [&mut v, &mut overlay],
        0,
        &Settings::default(),
    );
    for view in [&v, &overlay] {
        assert_eq!(r.report(&sim, view, 0.5).capacities, [slots]);
    }
}

#[test]
#[ignore = "capacity fallback pixels run hourly"]
fn the_excess_instance_draws_rest_in_its_own_place() {
    let draw = |capacity| {
        let (mut sim, mut v, mut r, _) = setup(Args::default(), capacity, 8);
        sim.edit(|w| {
            let e = w.spawn(Transform(Pose {
                translation: Vec3::new(-1.5, 0.0, 0.0),
                ..Pose::IDENTITY
            }));
            let mut rest = Playing::new(ClipId::of("turn"), Mode::Once);
            rest.set_rate(0);
            w.insert(e, rest);
        });
        r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
        let frame = animation_scene::frame(&sim, &v, &mut r, 1.0, true);
        let pixels = device::draw(&mut device::device().expect("adapter"), &[frame]).remove(0);
        assert!(
            pixels.chunks_exact(4).any(|p| p[0] > 20),
            "lit geometry absent"
        );
        pixels
    };
    let expected = draw(2);
    let actual = draw(1);
    assert!(
        expected == actual,
        "the fallback borrowed the admitted instance's palette"
    );
}
#[test]
fn zero_and_overflowing_reservations_refuse_before_allocation() {
    for (capacity, rows) in [(0, 8), (1, 0), (u32::MAX, u32::MAX)] {
        let catalogue = exact_game_asset::catalogue::write(256, [0; 2], &[], &[]);
        let assets =
            exact_game_3d::ModelAssets::new(exact_game_asset::Shelf::default(), &catalogue)
                .unwrap();
        let solids = exact_game_3d::Solids::new();
        assert!(matches!(
            solids.animated_models(assets, capacity, rows),
            Err("A-animate-capacity")
        ));
    }
}
