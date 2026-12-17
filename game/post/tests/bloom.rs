//! A white patch of known radiance, drawn through the same chain as a game.
#[path = "bloom/live.rs"]
mod live;
#[path = "patch/mod.rs"]
mod patch;

use exact_gpu_device::{Capabilities, Device, ReplyBody, SubmissionId};
use exact_gpu_wgpu::WgpuDevice;

fn pixels(frame: exact_gpu_device::Frame) -> Vec<u8> {
    let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    submitted(&mut device, 1, frame)
}

fn submitted(device: &mut WgpuDevice, id: u64, frame: exact_gpu_device::Frame) -> Vec<u8> {
    device.submit(SubmissionId(id), &frame);
    let watchdog = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        for reply in device.poll() {
            match reply.body {
                ReplyBody::Readback { bytes, .. } => return bytes,
                ReplyBody::Fault { reason, .. } => panic!("{reason}"),
                ReplyBody::Refused(r) => panic!("{r:?}"),
                _ => {}
            }
        }
        assert!(std::time::Instant::now() < watchdog);
        std::thread::yield_now();
    }
}

fn halo(p: &[u8]) -> bool {
    let at = |x: usize| p[4 * (32 * 64 + x)];
    at(32) == 255 && at(40) >= 12 && at(63) <= 1
}

#[cfg(debug_assertions)]
fn mutated(mut frame: exact_gpu_device::Frame, from: &str, to: &str) -> exact_gpu_device::Frame {
    for command in &mut frame.commands {
        let exact_gpu_device::Command::CreateShaderModule(_, range, _) = command else {
            continue;
        };
        let at = range.offset as usize;
        let shader = std::str::from_utf8(&frame.bytes[at..at + range.length as usize]).unwrap();
        if !shader.contains(from) {
            continue;
        }
        let changed = shader.replace(from, to);
        range.offset = frame.bytes.len() as u32;
        range.length = changed.len() as u32;
        frame.bytes.extend_from_slice(changed.as_bytes());
        return frame;
    }
    panic!("the seed must change the shader the game drew");
}

#[test]
#[ignore = "hourly bloom pixels on the native device"]
fn radiance_threshold_and_order() {
    let mut rows = Vec::new();
    let mut picture = |radiance, order| {
        let frame = patch::frame([64, 64], radiance, order);
        let encoded = std::env::var_os("BLOOM_RECORD").map(|_| exact_gpu_device::encode(&frame));
        let p = pixels(frame);
        if let Some(encoded) = encoded {
            let hex = |b: &[u8]| b.iter().map(|v| format!("{v:02x}")).collect::<String>();
            rows.push(format!(
                r#"{{"frame":"{}","picture":"{}"}}"#,
                hex(&encoded),
                hex(&p)
            ));
        }
        p
    };
    let [bright, under, under_bloom, equal, equal_bloom, before, after, twice, bypass] =
        patch::CASES.map(|(radiance, order)| picture(radiance, order));
    println!(
        "4.0 centre, edge + 1, far corner: {:?}",
        [32, 40, 63].map(|x| bright[4 * (32 * 64 + x)])
    );
    assert!(halo(&bright));
    assert_eq!(under, under_bloom);
    assert_eq!(equal, equal_bloom);
    let edge = 4 * (32 * 64 + 40);
    assert!(before[edge] >= 12 && after[edge] == 0);
    #[cfg(debug_assertions)]
    {
        let seeded = mutated(
            patch::frame([64, 64], 1., 1),
            "return c * smoothstep(threshold, threshold + max(threshold, 0.00001), peak);",
            "return c;",
        );
        assert_ne!(
            pixels(seeded),
            equal,
            "a missing threshold must brighten the field around the patch"
        );
    }
    if let Ok(path) = std::env::var("BLOOM_PICTURE") {
        std::fs::write(path, &bright).unwrap();
    }
    assert_ne!(bright, twice);
    #[cfg(debug_assertions)]
    assert!(!halo(&bypass), "a bypassed bloom must lose its halo");
    let _ = bypass;
    if let Ok(path) = std::env::var("BLOOM_RECORD") {
        std::fs::write(path, format!("[{}]", rows.join(","))).unwrap();
    }
}

#[test]
#[ignore = "hourly bloom pixels on the native device"]
fn moving_source_and_resolution() {
    let linear = |byte: u8| {
        let c = f64::from(byte) / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let mut energies = Vec::new();
    for quarter in 0..=8 {
        let offset = quarter as f32 / 4.;
        let energy = |order| {
            pixels(patch::image([64, 64], 8., order, offset))
                .chunks_exact(4)
                .map(|p| linear(p[0]))
                .sum::<f64>()
        };
        energies.push(energy(1) - energy(0));
    }
    let change = |e: &[f64]| {
        e.windows(2)
            .map(|p| (p[0] / p[1] - 1.).abs())
            .fold(0., f64::max)
    };
    println!(
        "quarter-pixel energies {energies:?}, largest change {:.3}%",
        change(&energies) * 100.
    );
    assert!(energies.iter().all(|e| *e > 0.) && change(&energies) <= 0.05);
    #[cfg(debug_assertions)]
    {
        let energy = |p: Vec<u8>| p.chunks_exact(4).map(|pixel| linear(pixel[0])).sum::<f64>();
        let seeded = mutated(
            patch::image([64, 64], 8., 1, 0.25),
            "weight.x * weight.y",
            "weight.x * weight.y * select(0.0, 1.0, x % 2 == 0)",
        );
        energies[1] = energy(pixels(seeded)) - energy(pixels(patch::image([64, 64], 8., 0, 0.25)));
        assert!(
            change(&energies) > 0.05,
            "skipping alternate columns must flicker"
        );
    }
    let one = pixels(patch::frame([64, 64], 4., 1));
    let two = pixels(patch::frame([128, 128], 4., 1));
    let difference = |two: &[u8]| {
        let mut max = 0;
        for y in 0..64 {
            for x in 0..64 {
                let samples = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .map(|(a, b)| u32::from(two[4 * ((2 * y + b) * 128 + 2 * x + a)]));
                let reduced = ((samples.iter().sum::<u32>() + 2) / 4) as u8;
                max = max.max(reduced.abs_diff(one[4 * (y * 64 + x)]));
            }
        }
        max
    };
    let max = difference(&two);
    println!("twice-resolution reduction, maximum channel difference {max}");
    assert!(max <= 8);
    #[cfg(debug_assertions)]
    {
        let parameter = "mix(post_payloads[id].before[slot].x, post_payloads[id].now[slot].x, exact_globals.phase)";
        let half_radius = format!("{parameter} * select(1.0, 0.5, slot == 2u)");
        let seeded = mutated(patch::frame([128, 128], 4., 1), parameter, &half_radius);
        assert!(
            difference(&pixels(seeded)) > 8,
            "holding radius in pixels must lose the scaled halo"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn grade_keeps_overflowing_highlights_local_before_bloom() {
    let scene = || patch::frame([64, 64], 65504., 9);
    let reference = pixels(scene());
    let at = |x: usize| reference[4 * (32 * 64 + x)];
    assert!(at(32) > 180 && at(40) >= 12 && at(63) <= 1);
    let difference = |actual: &[u8]| {
        actual
            .iter()
            .zip(&reference)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap()
    };
    // Some devices saturate the half-float write. Reproduce the other
    // outcome at the texture read, before exposure can change the value.
    let overflow = || {
        mutated(
            scene(),
            "let sampled = textureLoad(post_colour, pixel, 0);",
            r#"let raw = textureLoad(post_colour, pixel, 0);
    let bits = select(bitcast<vec3u>(raw.rgb), vec3u(0x7f800000u), raw.rgb == vec3f(65504.0));
    let sampled = vec4f(bitcast<vec3f>(bits), raw.a);"#,
        )
    };
    let error = difference(&pixels(overflow()));
    assert!(
        error <= 1,
        "overflow changed the graded picture by {error}/255"
    );
    let unbounded = mutated(
        overflow(),
        "clamp(colour.rgb, vec3f(-65504.0), vec3f(65504.0))",
        "colour.rgb",
    );
    assert!(difference(&pixels(unbounded)) > 1);
}

#[test]
fn missing_registration_names_the_fix() {
    let refusal = std::panic::catch_unwind(|| {
        patch::prepare([64, 64], 4., 1, -1., false);
    })
    .unwrap_err();
    let message = refusal.downcast_ref::<String>().unwrap();
    assert!(
        message.contains("Bloom") && message.contains("effect::<"),
        "{message}"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "hourly bloom target memory and device lifecycle"]
fn fractional_targets_follow_each_view() {
    use exact_game_core::{Settings, Size, View, ViewId};
    use exact_gpu_device::{Command, Handle, PresentTarget};
    let size = |[w, h]: [u32; 2]| Size {
        width: w as f32,
        height: h as f32,
    };
    let draw =
        |renderer: &mut exact_game_render_core::Renderer, sim: &exact_game_core::Sim, v: &View| {
            renderer.frame(
                sim,
                v,
                1.,
                PresentTarget::SharedTexture(Handle::new(v.id().0, 1)),
            )
        };
    let allocations = |f: &exact_gpu_device::Frame| {
        f.commands
            .iter()
            .filter(|c| {
                matches!(
                    c,
                    Command::CreateTexture(..)
                        | Command::CreateTextureView(..)
                        | Command::CreateBindGroup(..)
                        | Command::CreateBuffer(..)
                        | Command::CreateSampler(..)
                        | Command::CreateRenderPipeline(..)
                        | Command::CreateShaderModule(..)
                        | Command::CreateBakedShaderModule(..)
                        | Command::CreateBindGroupLayout(..)
                        | Command::CreatePipelineLayout(..)
                        | Command::CreateMipTexture(..)
                )
            })
            .count()
    };
    let (mut sim, mut bloom, mut renderer) = patch::prepare([1280, 720], 4., 5, -1., true);
    let mut plain = View::new(ViewId(1), size([32, 32]), 1.).lit();
    for pixels in [[1280, 720], [2560, 1440], [375, 667], [17, 9], [1, 1]] {
        bloom.resize(size(pixels), 1.);
        renderer.advance(
            &mut sim,
            &mut [&mut bloom, &mut plain],
            0,
            &Settings::default(),
        );
        let f = draw(&mut renderer, &sim, &bloom);
        let levels = f.commands.iter().filter(|cmd| matches!(cmd, Command::CreateTexture(_, d) if [d.size.width, d.size.height] != pixels)).count();
        let passes = f
            .commands
            .iter()
            .filter(|c| matches!(c, Command::BeginRenderPass(_)))
            .count();
        assert_eq!(levels, pixels[0].min(pixels[1]).ilog2().min(6) as usize);
        assert_eq!(passes, 3 + (2 * levels).max(1));
        let plain_frame = draw(&mut renderer, &sim, &plain);
        assert_eq!(
            plain_frame
                .commands
                .iter()
                .filter(|c| matches!(c, Command::BeginRenderPass(_)))
                .count(),
            3
        );
        assert_eq!(allocations(&draw(&mut renderer, &sim, &bloom)), 0);
    }
    #[cfg(debug_assertions)]
    {
        bloom.resize(size([1280, 720]), 1.);
        renderer.advance(
            &mut sim,
            &mut [&mut bloom, &mut plain],
            0,
            &Settings::default(),
        );
        draw(&mut renderer, &sim, &bloom);
        let counts = renderer.counters();
        renderer.forget(bloom.id());
        draw(&mut renderer, &sim, &plain);
        assert_eq!(
            renderer.counters().named_targets_released - counts.named_targets_released,
            8
        );
    }
}

#[test]
fn registration_owns_the_filtered_pipelines() {
    use exact_gpu_device::{Command, Handle, PresentTarget};
    let count = |register, materialize| {
        let (sim, view, mut renderer) = patch::prepare([16, 16], 0.5, 0, -1., register);
        if materialize {
            renderer.materialize_pipelines();
        }
        let f = renderer.frame(
            &sim,
            &view,
            1.,
            PresentTarget::SharedTexture(Handle::new(0, 1)),
        );
        let mut pipelines = 0;
        let mut samplers = 0;
        for c in f.commands {
            match c {
                Command::CreateSampler(..) => samplers += 1,
                Command::CreateRenderPipeline(..) => pipelines += 1,
                _ => {}
            }
        }
        (pipelines, samplers)
    };
    let ordinary = count(false, true);
    let registered = count(true, true);
    println!("patch + grade + tone: {ordinary:?}; with bloom {registered:?} (pipelines, samplers)");
    assert_eq!(ordinary, (36, 0));
    assert_eq!(registered, (61, 1));
    // A step's variants are created when drawn: the first frame creates the one it draws,
    // and registering bloom still owns its sampler.
    assert_eq!(count(false, false), (1, 0));
    assert_eq!(count(true, false), (1, 1));
}

// Two successive uniform fields distinguish the composed scene from a clear or a retained frame.
fn current_scene(size: [u32; 2], order: u32) {
    use exact_game_core::Settings;
    let (mut sim, mut view, mut renderer) = patch::prepare(size, 0.25, order, -2., true);
    let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    for (n, radiance) in [0.25, 0.5f32].into_iter().enumerate() {
        patch::change(&mut sim, radiance, order);
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        let mut frame = patch::readback(size, &sim, &view, &mut renderer);
        if n != 0 {
            frame.commands.remove(0);
        }
        let pixels = submitted(&mut device, n as u64 + 1, frame);
        let linear = if order == 7 {
            radiance / (1. + radiance)
        } else {
            radiance
        };
        let want = (255. * (1.055 * linear.powf(1. / 2.4) - 0.055)).round() as u8;
        assert_eq!(pixels.len(), (4 * size[0] * size[1]) as usize);
        assert!(
            pixels
                .chunks_exact(4)
                .all(|c| c[..3].iter().all(|v| v.abs_diff(want) <= 1) && c[3] == 255),
            "size {size:?} effect order {order} frame {n}: expected {want}, got {:?}",
            &pixels[..4]
        );
    }
}

#[test]
fn a_quarter_size_effect_finishes_in_either_position() {
    for order in [6, 7] {
        current_scene([2, 2], order);
        #[cfg(debug_assertions)]
        {
            let frame = patch::image([2, 2], 0.5, order, -2.);
            // Discarding the fallback leaves the previous contents of its output attachment.
            let skipped = mutated(
                frame,
                "return bloom_add(c,bloom_bright(c.rgb,bloom_parameter(v.payload,0u)),v.payload);",
                "if v.position.x >= 0.0 { discard; } return c;",
            );
            let want = if order == 6 { 188u8 } else { 156u8 };
            assert!(pixels(skipped)
                .chunks_exact(4)
                .any(|c| c[0].abs_diff(want) > 1));
        }
    }
}

#[test]
fn bloom_finishes_the_smallest_view() {
    current_scene([1, 1], 1);
}

#[test]
#[ignore = "hourly bloom pixels on the native device"]
fn bloom_finishes_every_small_rectangle() {
    for w in 1..=9 {
        for h in 1..=9 {
            current_scene([w, h], 1);
        }
    }
}

#[test]
fn kernel_has_the_expected_axis_and_diagonal_profile() {
    // An 8-unit impulse deposits 2, 1/2 and 1/8 in its aligned half-, quarter- and eighth-size texels.
    // Blend their four bilinear taps at smoothstep(.25,1,r), compose at r=1.28, divide by 16 and encode sRGB.
    let expected = [(1, 44, 45), (3, 18, 12), (5, 8, 5)];
    let profile = |pixels: &[u8]| {
        expected.map(|(d, _, _)| [32, 32 + d].map(|y| pixels[4 * (y * 64 + 32 + d)]))
    };
    let agrees = |values: [[u8; 2]; 3]| {
        values
            .iter()
            .zip(expected)
            .all(|(pair, (_, axis, diagonal))| {
                pair[0].abs_diff(axis) <= 2 && pair[1].abs_diff(diagonal) <= 2
            })
    };
    let frame = || patch::image([64, 64], 8., 1, 0.);
    let measured = profile(&pixels(frame()));
    println!("axial and diagonal samples {measured:?}");
    assert!(agrees(measured));
    #[cfg(debug_assertions)]
    for (from, to) in [
        ("bloom_parameter(v.payload,2u)*0.01", "bloom_parameter(v.payload,2u)*0.02"),
        ("return 0.25 * (textureSampleLevel", "return textureLoad(tex,vec2i(clamp(uv,vec2f(0),vec2f(0.99999))*vec2f(textureDimensions(tex))),0).rgb + 0.0 * (textureSampleLevel"),
    ] {
        let measured = profile(&pixels(mutated(frame(), from, to)));
        println!("mutated kernel {measured:?}");
        assert!(!agrees(measured));
    }
}
