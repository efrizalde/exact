//! Real Metal GPU rendering, baked Metal shader manifest registration, pixel
//! readback verification, and W1 seeded refusals for `exact-apple-world`
//! (`LLP 1221.000` D4.2).
#![cfg(target_os = "macos")]

use exact_apple_world::host::CAPABILITIES;
use exact_apple_world::{AppleWindow, RenderedWorld, Sides, WorldRow, WorldSession};
use exact_game_host::{Frame, FrameClock, HostTime, Made, Refusal, ViewFacts, WallTime};
use exact_game_render_core::{Renderer, ShaderKeys};
use exact_gpu_bake::{bake_game, shader_key, GameShaderLedger, GameTarget, ShaderRequest};
use exact_gpu_device::{Capabilities, Command, Device, ReplyBody, SubmissionId, VertexLayout};
use exact_gpu_manifest::{decode_metal_manifest, MetalMathMode, MetalTarget};
use exact_gpu_metal::{MetalDevice, WINDOW_FORMAT};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const PERIOD: u64 = 16_666_667;
const WIDTH: u32 = 272;
const HEIGHT: u32 = 272;

struct GameSpec {
    name: &'static str,
    hosted: fn(&str, Option<&[u8]>) -> Result<exact_game_hosted::HostedWorld, Refusal>,
    table: fn() -> ShaderKeys,
}

fn shader_table(renderer: &mut Renderer, producers: fn(&mut Renderer)) -> ShaderKeys {
    renderer.record_selections().unwrap();
    producers(renderer);
    renderer
        .shader_table(|text| shader_key(text).expect("shader key"))
        .expect("shader table")
}

fn drift_spec() -> GameSpec {
    GameSpec {
        name: "drift",
        hosted: exact_game_drift::hosted_from_args,
        table: || {
            let mut renderer = Renderer::new(Capabilities::default(), 1, 0);
            shader_table(&mut renderer, exact_game_drift::interactive::producers)
        },
    }
}

fn greybox_spec() -> GameSpec {
    GameSpec {
        name: "greybox",
        hosted: exact_game_greybox::hosted_from_args,
        table: || {
            let mut renderer = Renderer::for_post(Capabilities::default(), 1, 0);
            shader_table(&mut renderer, exact_game_greybox::host::producers)
        },
    }
}

fn facts() -> ViewFacts {
    ViewFacts {
        points: [WIDTH as f32, HEIGHT as f32],
        scale: 1.0,
        safe: [0.0; 4],
    }
}

/// Collects every shader module and vertex layout emitted by the game's first
/// frames and bakes a Metal shader bundle (`ShaderKeys` + `MetalManifest`).
fn bake_metal_bundle(spec: &GameSpec) -> Vec<u8> {
    let made = (spec.hosted)("{}", None)
        .expect("fresh hosted world")
        .into_made(None, WallTime(0))
        .expect("into_made");
    let Made::Ready { mut world, .. } = made else {
        panic!("fresh world unexpectedly set save aside");
    };
    world
        .shaders(WINDOW_FORMAT, 1, &mut |_| Ok(()))
        .expect("bind format");
    world.view(facts()).expect("attach view");

    let mut modules: Vec<(String, Vec<Vec<VertexLayout>>)> = Vec::new();
    let mut handles = BTreeMap::new();
    for index in 0..8 {
        let mut frame = Frame {
            commands: Vec::new(),
            bytes: Vec::new(),
        };
        let clock = FrameClock {
            began: HostTime(index * PERIOD),
            target: HostTime((index + 1) * PERIOD),
            period: PERIOD,
        };
        world.frame(clock, &mut frame).expect("collect frame");
        for command in &frame.commands {
            match command {
                Command::CreateShaderModule(handle, code, _) => {
                    let slice = &frame.bytes[code.offset as usize..][..code.length as usize];
                    let text = String::from_utf8(slice.to_vec()).expect("wgsl utf8");
                    let idx = match modules.iter().position(|(t, _)| *t == text) {
                        Some(idx) => idx,
                        None => {
                            modules.push((text, Vec::new()));
                            modules.len() - 1
                        }
                    };
                    handles.insert(handle.index, idx);
                }
                Command::CreateRenderPipeline(_, desc) => {
                    let layouts = &mut modules[handles[&desc.shader.index]].1;
                    if !layouts.contains(&desc.vertices) {
                        layouts.push(desc.vertices.clone());
                    }
                }
                _ => {}
            }
        }
    }
    assert!(!modules.is_empty(), "{} requested no shaders", spec.name);
    let mut requests = Vec::new();
    for (text, layouts) in &modules {
        for layout in layouts {
            requests.push(ShaderRequest {
                source_sha256: exact_gpu_manifest::sha256(text.as_bytes()),
                wgsl: text,
                vertices: layout,
            });
        }
    }
    let ledger: GameShaderLedger<'_> = [(spec.name, requests)].into();
    let manifest = bake_game(
        &ledger,
        spec.name,
        &GameTarget::Metal(MetalTarget::MacOs, MetalMathMode::DefaultFast),
    )
    .expect("bake Metal shader manifest");
    [(spec.table)().encode(), manifest].concat()
}

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    pred()
}

/// Counts distinct packed RGBA/BGRA colors in a rendered pixel buffer and
/// rejects uniform single-color clear stubs.
fn verify_non_stub_pixels(name: &str, bytes: &[u8]) -> Result<usize, String> {
    if bytes.len() < 16 || bytes.len() % 4 != 0 {
        return Err(format!(
            "{name}: invalid pixel buffer length {}",
            bytes.len()
        ));
    }
    let mut distinct = BTreeSet::new();
    for px in bytes.chunks_exact(4) {
        distinct.insert([px[0], px[1], px[2], px[3]]);
        if distinct.len() >= 16 {
            break;
        }
    }
    if distinct.len() < 4 {
        return Err(format!(
            "{name}: rendered only {} distinct pixel colour(s); stub solid-color clear refused",
            distinct.len()
        ));
    }
    Ok(distinct.len())
}

/// Renders `spec` offscreen through `MetalDevice::new(CAPABILITIES)` using its
/// baked Metal shader bundle, returning `(bgra_pixels, state_hash_hex)`.
fn render_offscreen_metal(spec: &GameSpec, bundle: &[u8]) -> (Vec<u8>, String) {
    let mut device = MetalDevice::new(CAPABILITIES).expect("open MetalDevice with BASE_INSTANCE");
    let wake = Arc::new(|| {});
    let hosted = (spec.hosted)("{}", Some(bundle)).expect("hosted with bundle");
    let mut world = match RenderedWorld::from_hosted(hosted, Sides::new(wake), None, WallTime(0))
        .expect("from_hosted")
    {
        Made::Ready { world, .. } => world,
        Made::SetAside { why, .. } => panic!("unexpected set-aside: {why:?}"),
    };

    let mut manifest_registered = false;
    world
        .shaders(WINDOW_FORMAT, 1, &mut |manifest| {
            let variants = decode_metal_manifest(manifest)?;
            device.register_shaders(variants)?;
            manifest_registered = true;
            Ok(())
        })
        .expect("register Metal shaders");
    assert!(
        manifest_registered,
        "{} must register baked Metal manifest",
        spec.name
    );
    world.view(facts()).expect("attach view");

    let mut last_pixels = None;
    for idx in 0..4u64 {
        let mut frame = Frame {
            commands: Vec::new(),
            bytes: Vec::new(),
        };
        let clock = FrameClock {
            began: HostTime(idx * PERIOD),
            target: HostTime((idx + 1) * PERIOD),
            period: PERIOD,
        };
        let answer = world.frame(clock, &mut frame).expect("world.frame");
        if frame.commands.is_empty() && answer.picture.is_none() {
            continue;
        }
        let read_tex = answer.picture;
        let want_readback = read_tex.is_some();
        frame
            .commands
            .retain(|cmd| !matches!(cmd, Command::Present { .. }));
        if let Some(tex) = read_tex {
            frame.commands.push(Command::ReadTexture {
                texture: tex,
                into: 0,
            });
        }
        device.submit(SubmissionId(idx + 1), &frame);

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut committed = false;
        let mut got_readback = !want_readback;
        while !committed || !got_readback {
            for reply in device.poll() {
                match reply.body {
                    ReplyBody::Committed => committed = true,
                    ReplyBody::Readback { id, bytes, .. } if id == 0 => {
                        last_pixels = Some(bytes);
                        got_readback = true;
                    }
                    ReplyBody::PassTime { .. } | ReplyBody::PipelineReady(_) => {}
                    ReplyBody::Fault { reason, .. } => {
                        panic!("{} Metal GPU fault: {reason}", spec.name)
                    }
                    other => panic!("{} unexpected Metal reply: {other:?}", spec.name),
                }
            }
            assert!(
                Instant::now() < deadline,
                "{} Metal readback timed out",
                spec.name
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    let save_bytes = world.save(WallTime(4 * PERIOD)).expect("save world");
    let digest = exact_gpu_manifest::sha256(&save_bytes);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    (last_pixels.expect("readback pixels"), hex)
}

/// Runs the identical 4 frames on raw `exact_game_hosted::HostedWorld` and returns
/// its deterministic save digest hex.
fn raw_hosted_save_digest(spec: &GameSpec, bundle: &[u8]) -> String {
    let Made::Ready { mut world, .. } = (spec.hosted)("{}", Some(bundle))
        .expect("hosted")
        .into_made(None, WallTime(0))
        .expect("into_made")
    else {
        panic!("unexpected set-aside");
    };
    world
        .shaders(WINDOW_FORMAT, 1, &mut |_| Ok(()))
        .expect("shaders");
    world.view(facts()).expect("view");
    for idx in 0..4u64 {
        let mut frame = Frame {
            commands: Vec::new(),
            bytes: Vec::new(),
        };
        let clock = FrameClock {
            began: HostTime(idx * PERIOD),
            target: HostTime((idx + 1) * PERIOD),
            period: PERIOD,
        };
        world.frame(clock, &mut frame).expect("frame");
    }
    let save_bytes = world.save(WallTime(4 * PERIOD)).expect("save");
    exact_gpu_manifest::sha256(&save_bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn metal_drift_and_greybox_bake_mount_and_present_real_frames() {
    assert!(
        CAPABILITIES.contains(Capabilities::BASE_INSTANCE),
        "apple/world must request Capabilities::BASE_INSTANCE for exact-game-render-core"
    );
    for spec in [drift_spec(), greybox_spec()] {
        let bundle = bake_metal_bundle(&spec);

        // 1. Offscreen Metal GPU pixel readback & deterministic save digest check.
        let (pixels, metal_digest) = render_offscreen_metal(&spec, &bundle);
        let distinct = verify_non_stub_pixels(spec.name, &pixels)
            .unwrap_or_else(|e| panic!("Metal pixel verification failed: {e}"));
        let expected_digest = raw_hosted_save_digest(&spec, &bundle);
        assert_eq!(
            metal_digest, expected_digest,
            "{}: RenderedWorld save digest must equal raw HostedWorld",
            spec.name
        );
        eprintln!(
            "metal_hosted: {} rendered {}x{} BGRA8 ({} distinct colors, save digest {})",
            spec.name, WIDTH, HEIGHT, distinct, metal_digest
        );

        // 2. Live CAMetalLayer mount through AppleMetalHost + MetalFrameExecutor.
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = wakes.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            w.fetch_add(1, Ordering::Relaxed);
        });
        let mut sides = Sides::new(wake);
        // A generated world table embeds these bytes for the life of the program.
        sides.shaders = Some(bundle.leak());
        let row = WorldRow {
            surface: spec.name,
            make: if spec.name == "greybox" {
                exact_game_greybox::apple_world
            } else {
                |args, kept, at, sides| {
                    let hosted = exact_game_drift::hosted_from_args(args, sides.shaders)?;
                    RenderedWorld::from_hosted(hosted, sides, kept, at)
                }
            },
        };
        let session =
            WorldSession::start_row_with(&row, AppleWindow::Standalone, facts(), sides, None)
                .expect("start_row_with");

        let target_pictures = if spec.name == "drift" { 3 } else { 1 };
        assert!(
            wait_until(Duration::from_secs(5), || {
                session.pictures() >= target_pictures || session.refusal().is_some()
            }),
            "{}: Metal mount never reached 3 frames (frames={}, pictures={}, refusal={:?})",
            spec.name,
            session.frame_count(),
            session.pictures(),
            session.refusal()
        );
        assert_eq!(
            session.refusal(),
            None,
            "{}: unexpected refusal on Metal mount",
            spec.name
        );
        assert_eq!(session.wants_gamepad(), spec.name == "greybox");
        if spec.name == "greybox" {
            let record = session.take_record().unwrap_or_default();
            assert!(
                record.contains("beacons"),
                "greybox must publish its beacons surface record, got: {record:?}"
            );
        }
        session.close();
    }
}

#[test]
fn seeded_uniform_clear_stub_is_refused() {
    let stub_bgra = vec![0x1c, 0x24, 0x18, 0xff].repeat((WIDTH * HEIGHT) as usize);
    let err = verify_non_stub_pixels("stub", &stub_bgra)
        .expect_err("uniform solid-color clear stub must be refused");
    assert!(err.contains("solid-color clear refused"), "{err}");
}

#[test]
fn seeded_corrupt_metal_bundle_is_refused() {
    let spec = drift_spec();
    let mut corrupt = bake_metal_bundle(&spec);
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0xff;

    let wake = Arc::new(|| {});
    let sides = Sides::new(wake);
    let sides_inner = sides.clone();
    let hosted_fn = spec.hosted;
    let session = WorldSession::start_rendered(
        "drift-corrupt",
        AppleWindow::Standalone,
        facts(),
        sides,
        None,
        move |_args, kept, at| {
            let hosted = hosted_fn("{}", Some(&corrupt))?;
            RenderedWorld::from_hosted(hosted, sides_inner, kept, at)
        },
    )
    .expect("start_rendered");

    assert!(
        wait_until(Duration::from_secs(5), || {
            session.ended() || session.refusal().is_some()
        }),
        "corrupt Metal shader bundle must refuse and end mount"
    );
    assert!(
        session.refusal().is_some(),
        "corrupt Metal shader bundle must report a refusal"
    );
    session.close();
}

#[test]
fn seeded_missing_base_instance_capability_is_refused() {
    let spec = drift_spec();
    let bundle = bake_metal_bundle(&spec);
    let mut device =
        MetalDevice::new(Capabilities::default()).expect("open device without BASE_INSTANCE");
    let wake = Arc::new(|| {});
    let hosted = (spec.hosted)("{}", Some(&bundle)).expect("hosted");
    let Made::Ready { mut world, .. } =
        RenderedWorld::from_hosted(hosted, Sides::new(wake), None, WallTime(0)).expect("made")
    else {
        panic!("unexpected set-aside");
    };
    world
        .shaders(WINDOW_FORMAT, 1, &mut |manifest| {
            let variants = decode_metal_manifest(manifest)?;
            device.register_shaders(variants)?;
            Ok(())
        })
        .expect("register shaders");
    world.view(facts()).expect("view");

    assert!(CAPABILITIES.contains(Capabilities::BASE_INSTANCE));
    assert!(!Capabilities::default().contains(Capabilities::BASE_INSTANCE));

    let mut frame = Frame {
        commands: Vec::new(),
        bytes: Vec::new(),
    };
    world
        .frame(
            FrameClock {
                began: HostTime(0),
                target: HostTime(PERIOD),
                period: PERIOD,
            },
            &mut frame,
        )
        .expect("frame");
    let mut patched = false;
    for cmd in &mut frame.commands {
        match cmd {
            Command::Draw(_, instances) | Command::DrawIndexed(_, _, instances) => {
                instances.start = 1;
                instances.end = instances.end.max(2);
                patched = true;
                break;
            }
            _ => {}
        }
    }
    assert!(patched, "drift frame must contain a draw command");
    frame
        .commands
        .retain(|cmd| !matches!(cmd, Command::Present { .. }));
    device.submit(SubmissionId(1), &frame);
    let mut saw_fault = false;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !saw_fault && Instant::now() < deadline {
        for reply in device.poll() {
            match reply.body {
                ReplyBody::Refused(exact_gpu_device::Refusal { reason, .. })
                | ReplyBody::Fault { reason, .. } => {
                    assert!(
                        reason.contains("BASE_INSTANCE")
                            || reason.contains("first instance")
                            || reason.contains("instance")
                            || reason.contains("BaseInstance")
                            || reason.contains("capability"),
                        "unexpected refusal/fault reason: {reason}"
                    );
                    saw_fault = true;
                    break;
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        saw_fault,
        "MetalDevice without Capabilities::BASE_INSTANCE must refuse nonzero first_instance draws"
    );
}
