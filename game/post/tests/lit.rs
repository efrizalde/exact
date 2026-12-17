//! A float scene, its colour transfer, and depth-tested encoded sprites.
#![cfg(not(target_arch = "wasm32"))]
use crate::lit_scene;
#[cfg(debug_assertions)]
use exact_gpu_device::Command;
use exact_gpu_device::{Capabilities, Device, Frame, ReplyBody, SubmissionId};
use exact_gpu_wgpu::WgpuDevice;
use lit_scene::frame;
pub(super) fn pixels(frame: &Frame) -> Vec<u8> {
    read_pixels(
        &mut pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap(),
        frame,
    )
}
fn read_pixels(gpu: &mut WgpuDevice, frame: &Frame) -> Vec<u8> {
    gpu.submit(SubmissionId(1), frame);
    let watchdog = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        for reply in gpu.poll() {
            match reply.body {
                ReplyBody::Readback { bytes, .. } => return bytes,
                ReplyBody::Fault { reason, .. } => panic!("{reason}"),
                ReplyBody::Refused(r) => panic!("{r:?}"),
                _ => {}
            }
        }
        assert!(std::time::Instant::now() < watchdog, "GPU watchdog");
        std::thread::yield_now();
    }
}
#[test]
fn linear_scene_encodes_mesh_and_keeps_sprite_colour_and_depth() {
    let (frame, report) = frame();
    assert_eq!(report.seen.len(), 3);
    let pixels = pixels(&frame);
    let at = |x: usize| &pixels[(16 * 32 + x) * 4..(16 * 32 + x + 1) * 4];
    // Piecewise sRGB encode of [128,64,32]/255, rounded to bytes.
    assert_eq!(at(16), [188, 137, 99, 255], "linear mesh");
    assert_eq!(at(8), [188, 137, 99, 255], "sprite behind mesh");
    assert_eq!(
        at(24),
        [17, 81, 153, 255],
        "sprite in front retains encoded colour"
    );
}

#[cfg(debug_assertions)]
fn accepts(frame: &Frame) -> bool {
    let p = pixels(frame);
    [
        (8, [188, 137, 99, 255]),
        (16, [188, 137, 99, 255]),
        (24, [17, 81, 153, 255]),
    ]
    .iter()
    .all(|(x, colour)| p[(16 * 32 + x) * 4..(16 * 32 + x + 1) * 4] == *colour)
}

#[cfg(debug_assertions)]
#[test]
fn seeded_float_entry_decode_is_refused_by_the_pixels() {
    let (mut frame, _) = frame();
    let payload = frame
        .commands
        .iter()
        .find_map(|command| match command {
            Command::WriteBuffer { bytes, .. } if bytes.length == 272 => Some(*bytes),
            _ => None,
        })
        .expect("one effect payload");
    let at = payload.offset as usize + 260;
    frame.bytes[at..at + 4].copy_from_slice(&1u32.to_le_bytes());
    assert!(
        !accepts(&frame),
        "decoding a float scene must change the mesh pixels"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_later_pass_without_scene_depth_is_refused_by_the_pixels() {
    let (mut frame, _) = frame();
    let pass = frame
        .commands
        .iter_mut()
        .rev()
        .find_map(|c| match c {
            Command::BeginRenderPass(pass) => Some(pass),
            _ => None,
        })
        .unwrap();
    pass.depth.as_mut().unwrap().load =
        exact_gpu_device::DepthLoad::Clear(exact_gpu_device::Scalar::new(0.0));
    assert!(
        !accepts(&frame),
        "clearing depth must reveal the rear sprite"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_sprite_in_float_scene_is_refused_by_the_pixels() {
    let (mut frame, _) = frame();
    let begin: Vec<_> = frame
        .commands
        .iter()
        .enumerate()
        .filter_map(|(at, c)| matches!(c, Command::BeginRenderPass(_)).then_some(at))
        .collect();
    assert_eq!(begin.len(), 3, "scene, encode, sprites");
    let end = frame.commands[begin[2]..]
        .iter()
        .position(|c| matches!(c, Command::EndRenderPass))
        .unwrap()
        + begin[2];
    let draws: Vec<_> = frame.commands.drain(begin[2] + 1..end).collect();
    let handles: Vec<_> = draws
        .iter()
        .filter_map(|c| match c {
            Command::SetPipeline(h) => Some(*h),
            _ => None,
        })
        .collect();
    for c in &mut frame.commands {
        match c {
            Command::CreateRenderPipeline(h, d) if handles.contains(h) => {
                d.targets[0].format = exact_gpu_device::Format::Rgba16Float;
            }
            _ => {}
        }
    }
    let scene_end = frame.commands[begin[0]..]
        .iter()
        .position(|c| matches!(c, Command::EndRenderPass))
        .unwrap()
        + begin[0];
    let reads = match &frame.commands[begin[2]] {
        Command::BeginRenderPass(p) => p.reads.clone(),
        _ => unreachable!(),
    };
    if let Command::BeginRenderPass(p) = &mut frame.commands[begin[0]] {
        p.reads.extend(reads);
    }
    frame.commands.splice(scene_end..scene_end, draws);
    assert!(
        !accepts(&frame),
        "encoding an encoded sprite must change its pixels"
    );
}

#[test]
fn a_lit_view_without_an_effect_encodes_its_scene() {
    let (frame, _) = lit_scene::options::<false>(true);
    let p = pixels(&frame);
    assert_eq!(
        &p[(16 * 32 + 16) * 4..(16 * 32 + 17) * 4],
        &[188, 137, 99, 255]
    );
}
#[test]
fn an_unlit_view_under_a_lit_producer_keeps_encoded_colours() {
    let (frame, _) = lit_scene::options::<true>(false);
    let p = pixels(&frame);
    assert_eq!(
        &p[(16 * 32 + 16) * 4..(16 * 32 + 17) * 4],
        &[128, 64, 32, 255]
    );
}

#[test]
fn one_mesh_registration_draws_both_views() {
    use exact_game_core::*;
    let (mut sim, mut lit, mut renderer) = lit_scene::prepare::<true>(true);
    let mut encoded = View::new(
        ViewId(1),
        Size {
            width: 32.0,
            height: 32.0,
        },
        1.0,
    );
    renderer.advance(
        &mut sim,
        &mut [&mut lit, &mut encoded],
        0,
        &Settings::default(),
    );
    let mut gpu = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    for (view, first, expected) in [
        (&lit, true, [188, 137, 99, 255]),
        (&encoded, false, [128, 64, 32, 255]),
    ] {
        let p = read_pixels(&mut gpu, &lit_scene::draw(&sim, view, &mut renderer, first));
        assert_eq!(&p[(16 * 32 + 16) * 4..(16 * 32 + 17) * 4], &expected);
    }
}
#[test]
fn registration_names_the_producer_with_a_wrong_declared_target() {
    use exact_game_render_core::*;
    struct Wrong(bool);
    impl Producer for Wrong {
        fn register(&mut self, r: &mut Registrar<'_>) {
            r.name("wrong-target");
            let pipeline = Pipeline::new(Role::Color, "vertex", &[]).fragment("fragment");
            let pipeline = if self.0 { pipeline.linear() } else { pipeline };
            r.pipeline_for(
                pipeline,
                if self.0 {
                    PassTarget::View
                } else {
                    PassTarget::Linear("float", [8, 8])
                },
            );
        }
        fn sync(&mut self, _: &Changes<'_>, _: &mut Records<'_>) {}
        fn draw(&self, _: Role, _: &mut Pass<'_>) {}
        fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
    }
    for linear in [false, true] {
        let e = std::panic::catch_unwind(|| {
            Renderer::new(Capabilities::default(), 1, 1).add(Wrong(linear))
        })
        .unwrap_err();
        let message = e.downcast_ref::<String>().unwrap();
        assert!(message.contains("wrong-target") && message.contains("wrong target"));
    }
}
#[test]
fn shared_depth_is_checked_before_uploads_are_consumed() {
    use exact_game_render_core::*;
    use exact_gpu_device::{Handle, PresentTarget};
    for bad in 0..3 {
        let (sim, view, mut renderer) = lit_scene::prepare::<true>(true);
        let source = PassTarget::Linear("scene", [32, 32]);
        let mut passes = vec![
            ScheduledPass::color().target(source),
            ScheduledPass::color().depth_from(source),
        ];
        match bad {
            0 => passes.swap(0, 1),
            1 => passes[1].target = PassTarget::Color("smaller", [16, 16]),
            _ => passes[1].clear_depth = true,
        }
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            renderer.frame_scheduled(
                &sim,
                &view,
                1.0,
                PresentTarget::SharedTexture(Handle::new(0, 1)),
                &passes,
            )
        }));
        assert!(failed.is_err(), "invalid shared depth {bad}");
        let recovered = renderer.frame(
            &sim,
            &view,
            1.0,
            PresentTarget::SharedTexture(Handle::new(0, 1)),
        );
        let (other_sim, other_view, mut other) = lit_scene::prepare::<true>(true);
        assert_eq!(
            recovered,
            other.frame(
                &other_sim,
                &other_view,
                1.0,
                PresentTarget::SharedTexture(Handle::new(0, 1))
            )
        );
    }
}

#[test]
fn an_explicit_schedule_checks_shared_depth_with_an_unlit_post_producer() {
    use exact_game_core::Settings;
    use exact_game_render_core::{PassTarget, Renderer, ScheduledPass};
    use exact_gpu_device::{Handle, PresentTarget};
    let (mut sim, mut view, _) = lit_scene::prepare::<false>(false);
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(exact_game_post::Post::builtins());
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    let passes = [ScheduledPass::color().depth_from(PassTarget::Linear("missing", [32, 32]))];
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        renderer.frame_scheduled(
            &sim,
            &view,
            1.0,
            PresentTarget::SharedTexture(Handle::new(0, 1)),
            &passes,
        )
    }));
    assert!(
        failed.is_err(),
        "an explicit schedule must check shared depth"
    );
}

#[test]
fn native_lit_frames_match_the_look_report() {
    let cases = [
        frame(),
        lit_scene::options::<false>(true),
        lit_scene::options::<true>(false),
    ];
    fn record(frame: &Frame, picture: &[u8]) -> String {
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        format!(
            "{{\"frame\":\"{}\",\"picture\":\"{}\"}}",
            hex(&exact_gpu_device::encode(frame)),
            hex(picture)
        )
    }
    let mut rows = Vec::new();
    for (case, (frame, report)) in cases.into_iter().enumerate() {
        let picture = pixels(&frame);
        for x in [8, 16, 24] {
            let winner = report
                .seen
                .iter()
                .filter(|s| {
                    let [left, top, right, bottom] = s.placed.rect;
                    left <= x as f32 && right > x as f32 && top <= 16.0 && bottom > 16.0
                })
                .max_by(|a, b| a.placed.depth.total_cmp(&b.placed.depth))
                .unwrap();
            let mut expected = winner.placed.tint;
            if case < 2 && winner.producer == "meshes" {
                for channel in &mut expected[..3] {
                    let x = *channel as f32 / 255.0;
                    *channel = ((if x <= 0.0031308 {
                        12.92 * x
                    } else {
                        1.055 * x.powf(1.0 / 2.4) - 0.055
                    }) * 255.0)
                        .round() as u8;
                }
            }
            assert_eq!(
                &picture[(16 * 32 + x) * 4..(16 * 32 + x + 1) * 4],
                &expected,
                "case {case}, x={x}, producer={}",
                winner.producer
            );
        }
        rows.push(record(&frame, &picture));
    }
    if let Ok(path) = std::env::var("LIT_RECORD") {
        for frame in lit_scene::scaled::comparison() {
            rows.push(record(&frame, &pixels(&frame)));
        }
        std::fs::write(path, format!("[{}]", rows.join(","))).unwrap();
    }
}

#[test]
fn a_lit_view_refuses_a_missing_or_incapable_post_provider() {
    use exact_game_render_core::Renderer;
    for post in [false, true] {
        let (mut sim, mut view, _) = lit_scene::prepare::<true>(true);
        let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
        if post {
            renderer.add(exact_game_post::Post::builtins());
        }
        renderer.advance(
            &mut sim,
            &mut [&mut view],
            0,
            &exact_game_core::Settings::default(),
        );
        let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            lit_scene::draw(&sim, &view, &mut renderer, true)
        }))
        .unwrap_err();
        assert!(error
            .downcast_ref::<&str>()
            .is_some_and(|s| s.contains("register Post::lit")));
    }
}

#[cfg(debug_assertions)]
#[test]
fn scaling_keeps_encoded_geometry_on_the_world_depth() {
    for percent in [50, 100] {
        let (sim, view, mut renderer) = lit_scene::prepare_at::<true>(true, Some(percent));
        assert!(accepts(&lit_scene::draw(&sim, &view, &mut renderer, true)));
    }
}

#[test]
#[should_panic(expected = "scene scale must be 1 to 100 percent")]
fn lit_scale_rejects_zero() {
    let _ = exact_game_post::post!(lit; builtins).scaled(0);
}
