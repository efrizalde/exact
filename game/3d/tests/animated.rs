use crate::device;
use crate::socket_scene;
use exact_game_3d::{ModelAssets, Solids};
use exact_game_asset::animation::AnimatedModel;
use exact_game_asset::{Model, Refused, Shelf};
use exact_game_render_core::Renderer;
use socket_scene::animation_scene;

#[test]
#[ignore = "animation device laws run hourly"]
fn the_arm_turns_on_a_device() {
    let frames = socket_scene::frames();
    let mut gpu = device::device().expect("animation needs an adapter");
    let images = device::draw(&mut gpu, &frames);
    assert_eq!(images.len(), 2);
    if let Ok(path) = std::env::var("ANIMATED_RECORD") {
        let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let rows: Vec<_> = frames
            .iter()
            .zip(&images)
            .map(|(f, p)| {
                format!(
                    "{{\"frame\":\"{}\",\"picture\":\"{}\"}}",
                    hex(&exact_gpu_device::encode(f)),
                    hex(p)
                )
            })
            .collect();
        std::fs::write(path, format!("[{}]", rows.join(","))).unwrap();
    }
    assert!(
        images[0]
            .chunks_exact(4)
            .zip(images[1].chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count()
            > 20
    );
}

#[test]
fn the_wrist_follows_the_named_rotation_before_composition() {
    use exact_game_core::math::Vec3;
    use exact_game_core::{Entity, Owner};
    let (sim, view, r, state) = animation_scene::setup(
        animation_scene::Args {
            count: 1,
            playing: 1,
            shadows: false,
        },
        animation_scene::record(),
        true,
    );
    let state = state.unwrap();
    let owner = Owner::Entity(Entity {
        index: 0,
        generation: 0,
    });
    let wrist = state
        .node(None, &owner, (sim.tick(), 0.5), 1)
        .unwrap()
        .point(Vec3::ZERO);
    assert!((wrist.length() - 1.0).abs() < 1e-5);
    assert!((wrist.x - core::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
    assert!((wrist.y - core::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
    assert!(!r.report(&sim, &view, 0.5).seen.is_empty());
}

#[test]
#[cfg(debug_assertions)]
#[ignore = "animation work laws run hourly"]
fn palette_work_follows_playing_instances_and_views_share_composition() {
    use exact_game_core::*;
    for count in [8, 64] {
        let (mut sim, mut view, mut r, state) = animation_scene::setup(
            animation_scene::Args {
                count,
                playing: count / 2,
                shadows: false,
            },
            animation_scene::record(),
            true,
        );
        let state = state.unwrap();
        let mut other = View::new(
            ViewId(1),
            Size {
                width: 96.0,
                height: 64.0,
            },
            1.0,
        )
        .lit();
        let mut dormant = View::new(
            ViewId(2),
            Size {
                width: 96.0,
                height: 64.0,
            },
            1.0,
        )
        .lit();
        state.clear_work();
        r.advance(
            &mut sim,
            &mut [&mut view, &mut other, &mut dormant],
            0,
            &Settings::default(),
        );
        assert_eq!(
            state.work().composed,
            0,
            "advancing a dormant view composed rows"
        );
        animation_scene::frame(&sim, &view, &mut r, 0.0, true);
        animation_scene::frame(&sim, &other, &mut r, 0.0, false);
        state.clear_work();
        r.report(&sim, &view, 0.5);
        assert_eq!(state.work().composed, u64::from(count));
        assert_eq!(state.work().bytes, 0);
        animation_scene::frame(&sim, &view, &mut r, 0.5, false);
        assert_eq!(state.work().composed, u64::from(count));
        animation_scene::frame(&sim, &other, &mut r, 0.5, false);
        assert_eq!(state.work().composed, u64::from(count));
        assert!(r.wants_frame(&sim, &view));
        animation_scene::frame(&sim, &view, &mut r, 0.75, false);
        assert_eq!(state.work().composed, u64::from(count) * 2);
    }
}

#[test]
#[cfg(debug_assertions)]
#[ignore = "animation steady-frame laws run hourly"]
fn a_resting_crowd_writes_nothing_in_steady_frames() {
    for count in [1000, 8000] {
        let (sim, view, mut r, state) = animation_scene::setup(
            animation_scene::Args {
                count,
                playing: 0,
                shadows: false,
            },
            animation_scene::record(),
            true,
        );
        let state = state.unwrap();
        animation_scene::frame(&sim, &view, &mut r, 0.0, true);
        state.clear_work();
        let before = r.counters();
        animation_scene::frame(&sim, &view, &mut r, 0.5, false);
        assert_eq!(state.work().composed, 0);
        assert_eq!(state.work().written, 0);
        assert_eq!(state.work().bytes, 0);
        assert_eq!(r.counters().bytes_uploaded - before.bytes_uploaded, 0);
        assert!(!r.wants_frame(&sim, &view));
    }
}

#[test]
fn an_animated_producer_admits_node_local_geometry() {
    let baked = exact_game_asset_bake::gltf::bake_at(
        include_bytes!("../../asset-bake/tests/models/arm.gltf"),
        "arm.gltf",
        1,
    )
    .unwrap();
    if let Ok(path) = std::env::var("ANIMATION_RECORD") {
        let text = baked
            .record
            .chunks(32)
            .map(|row| row.iter().map(|b| format!("{b:02x}")).collect::<String>() + "\n")
            .collect::<String>();
        std::fs::write(path, text).unwrap();
    }
    let model = AnimatedModel::read(&baked.record).unwrap();
    assert_eq!((model.node_count(), model.joint_count()), (3, 2));
    let entry = animation_scene::entry(1, &baked.record);
    let catalogue = exact_game_asset::catalogue::write(256, [0; 2], &[entry], &[]);
    let arrive = |sockets, rows| -> Result<(), Refused> {
        let assets = ModelAssets::new(Shelf::default(), &catalogue).unwrap();
        let (solids, state) = if sockets {
            Solids::new().socket_models(assets, 8, rows)
        } else {
            Solids::new().animated_models(assets, 8, rows)
        }
        .unwrap();
        let mut renderer = Renderer::new(Default::default(), 1, 1);
        renderer.add(solids);
        let mut arrival = state.assets().group("start", 256).unwrap();
        arrival.record(entry.digest, baked.record.clone()).unwrap();
        while !arrival.step(&mut renderer)? {
            assert!(arrival.written() <= 256);
        }
        assert!(state.assets().ready(Model(1)));
        Ok(())
    };
    for sockets in [false, true] {
        arrive(sockets, 5).unwrap();
        let error = arrive(sockets, 4).unwrap_err();
        assert_eq!(error.code(), "E0840");
        assert_eq!(
            error.fix(),
            "set `rows` in `animated_models` or `socket_models` to at least `node_count() + joint_count()` for every model"
        );
    }
}

#[test]
#[ignore = "animation frame timing runs hourly"]
fn measure_animated_frame() {
    let mut readings = Vec::new();
    for _ in 0..6 {
        let run = |loops| {
            let at = std::time::Instant::now();
            std::hint::black_box(animation_scene::benchmark(loops));
            at.elapsed().as_secs_f64() * 1e6
        };
        let short = run(40);
        let long = run(240);
        readings.push((long - short) / 200.0);
    }
    println!("64 characters x 64 entries, full frame CPU us/frame: {readings:?}; GPU timestamps unavailable");
}

#[test]
#[cfg(debug_assertions)]
#[ignore = "palette write counts run hourly"]
fn a_dirty_crowd_writes_only_consumed_rows_in_one_run() {
    use exact_gpu_device::{BindingResource, Command};
    for count in [8, 64] {
        let (sim, view, mut r, state) = animation_scene::setup(
            animation_scene::Args {
                count,
                playing: count,
                shadows: false,
            },
            animation_scene::unhex(include_str!("crowd.hex")),
            true,
        );
        let state = state.unwrap();
        let first = animation_scene::frame(&sim, &view, &mut r, 0.0, true);
        let buffer = first
            .commands
            .iter()
            .find_map(|command| match command {
                Command::CreateBindGroup(_, _, bindings) => {
                    bindings.iter().find_map(|b| match b.resource {
                        BindingResource::Buffer(handle, _, _) if b.binding == 12 => Some(handle),
                        _ => None,
                    })
                }
                _ => None,
            })
            .unwrap();
        state.clear_work();
        let frame = animation_scene::frame(&sim, &view, &mut r, 0.5, false);
        assert_eq!(state.work().composed, u64::from(count) * 64);
        assert_eq!(state.work().written, u64::from(count) * 64);
        assert_eq!(state.work().bytes, u64::from(count) * 64 * 48);
        let writes: Vec<_> = frame
            .commands
            .iter()
            .filter_map(|command| match command {
                Command::WriteBuffer {
                    buffer: handle,
                    offset,
                    bytes,
                } if *handle == buffer => Some((*offset, bytes.length)),
                _ => None,
            })
            .collect();
        assert_eq!(writes, [(0, count * 64 * 48)]);
    }
}
