//! A scaled world and an unscaled HUD through the normal host frame path.
#![cfg(not(target_arch = "wasm32"))]
use crate::{lit::pixels, lit_scene};
use exact_gpu_device::{Command, Frame, SampleCount};

fn edge(image: &[u8]) -> [u8; 4] {
    let at = |x: usize, y: usize| (y * 32 + x) * 4;
    [
        image[at(15, 12)],
        image[at(16, 12)],
        image[at(8, 15) + 2],
        image[at(8, 16) + 2],
    ]
}

fn filtered(image: &[u8]) -> bool {
    // The hard edge at the halfway mark becomes two bilinearly filtered pixels.
    matches!(edge(image), [63..=64, 191..=192, 63..=64, 191..=192])
}

fn ink(image: &[u8]) -> Vec<u8> {
    image.as_chunks::<4>().0.iter().map(|p| p[1]).collect()
}

#[test]
fn scaling_filters_only_the_world_and_preserves_the_hud() {
    for samples in [SampleCount::One, SampleCount::Four] {
        let full = pixels(&lit_scene::scaled::frame::<100>(samples));
        let small = pixels(&lit_scene::scaled::frame::<50>(samples));
        assert_eq!(edge(&full), [0, 255, 0, 255]);
        assert!(filtered(&small));
        // The safe-area marker starts on an odd pixel. It and the text stay sharp.
        for image in [&small, &full] {
            let green: Vec<_> = image
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .filter(|(_, p)| **p == [0, 255, 0, 255])
                .map(|(i, _)| (i % 32, i / 32))
                .collect();
            assert_eq!(green, [(3, 5), (4, 5), (3, 6), (4, 6)]);
        }
        assert_eq!(ink(&small), ink(&full));
        assert!(ink(&small).iter().filter(|&&g| g != 0).count() > 4);
    }
}

fn attachments(frame: &Frame) -> Vec<([u32; 2], SampleCount)> {
    frame
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::CreateTexture(_, d)
                if d.usage
                    .contains(exact_gpu_device::TextureUsage::RENDER_ATTACHMENT) =>
            {
                Some(([d.size.width, d.size.height], d.samples))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn only_the_world_has_depth_and_msaa_and_only_scaling_needs_a_colour_target() {
    use exact_gpu_device::SampleCount::{Four, One};
    for samples in [One, Four] {
        for (frame, scaled) in [
            (lit_scene::scaled::frame::<50>(samples), true),
            (lit_scene::scaled::frame::<100>(samples), false),
        ] {
            let passes: Vec<_> = frame
                .commands
                .iter()
                .filter_map(|command| match command {
                    Command::BeginRenderPass(p) => Some(p),
                    _ => None,
                })
                .collect();
            assert_eq!(passes.len(), if scaled { 3 } else { 2 });
            let scene = passes[0];
            assert!(scene.depth.is_some());
            assert_eq!(scene.colors[0].resolve.is_some(), samples == Four);
            // Round the text clip in presentation pixels and intersect it with the view.
            assert!(frame.commands.iter().any(|cmd| matches!(
                cmd,
                Command::SetScissor(exact_gpu_device::Rect {
                    x: 0,
                    y: 3,
                    width: 25,
                    height: 29
                })
            )));
            for p in &passes[1..] {
                assert!(p.depth.is_none() && p.colors[0].resolve.is_none());
            }
            let mut targets = attachments(&frame);
            assert_eq!(targets.remove(0), ([32, 32], One), "presentation texture");
            if scaled {
                assert_eq!(targets.remove(0), ([16, 16], One), "filtered source");
                assert_eq!(passes[1].reads.len(), 1);
                assert_eq!(passes[1].colors[0].view, passes[2].colors[0].view);
            }
            let size = if scaled { [16; 2] } else { [32; 2] };
            let count = if samples == Four { 2 } else { 1 };
            assert_eq!(
                targets,
                vec![(size, samples); count],
                "depth and optional MSAA colour"
            );
        }
    }
}

#[test]
fn held_resize_keeps_views_independent_and_disabling_retires_the_target() {
    use exact_game_core::{Rect, Settings, Size, View, ViewId};
    use exact_gpu_device::{Handle, PresentTarget};
    let (mut sim, mut view, mut renderer) = lit_scene::scaled::prepare::<80>(SampleCount::Four);
    let state = (sim.tick(), sim.hash(), sim.save());
    let settings = Settings::default();
    let target = || PresentTarget::SharedTexture(Handle::new(0, 1));
    let mut other = View::new(
        ViewId(1),
        Size {
            width: 32.,
            height: 32.,
        },
        1.,
    )
    .with_anchor("full-size", Rect::default());
    let sizes = [
        (1280., 720., 2., [2048, 1152]),
        (721., 1281., 1.5, [865, 1537]),
        (16., 16., 2., [25, 25]),
    ];
    for (i, (w, h, scale, expected)) in sizes.into_iter().enumerate() {
        if i > 0 {
            renderer.retire_resized_view_target(target(), view.id());
        }
        view.resize(
            Size {
                width: w,
                height: h,
            },
            scale,
        );
        renderer.advance(&mut sim, &mut [&mut other, &mut view], 0, &settings);
        let report = renderer.report(&sim, &view, 1.);
        assert_eq!(report.pixels, view.size_pixels());
        assert_eq!(report.totals.passes, 3);
        assert_eq!(renderer.report(&sim, &other, 1.).totals.passes, 2);
        let first = renderer.frame(&sim, &view, 1., target());
        assert_eq!(attachments(&first)[0], (expected, SampleCount::One));
        assert!(!renderer.wants_frame(&sim, &view));
        let warm = renderer.frame(&sim, &view, 1., target());
        assert!(attachments(&warm).is_empty());
    }
    // Only the scale changes. Retiring the presentation target would itself wake the view.
    assert!(!renderer.wants_frame(&sim, &view));
    view = view.with_anchor("full-size", Rect::default());
    renderer.advance(&mut sim, &mut [&mut view], 0, &settings);
    assert!(renderer.wants_frame(&sim, &view));
    assert_eq!(renderer.report(&sim, &view, 1.).totals.passes, 2);
    let direct = renderer.frame(&sim, &view, 1., target());
    assert!(!renderer.wants_frame(&sim, &view));
    assert_eq!(attachments(&direct), vec![([32; 2], SampleCount::Four); 2]);
    let released = direct
        .commands
        .iter()
        .filter(|c| matches!(c, Command::Destroy(exact_gpu_device::Kind::Texture, _)))
        .count();
    assert_eq!(released, 3, "scaled colour, depth and resolve");
    #[cfg(debug_assertions)]
    assert_eq!(renderer.counters().named_targets_released, 3);
    renderer.retire_view_target(target(), view.id());
    renderer.forget(view.id());
    let mut replacement = View::new(
        view.id(),
        Size {
            width: 32.,
            height: 32.,
        },
        1.,
    );
    renderer.advance(&mut sim, &mut [&mut replacement], 0, &settings);
    let again = renderer.frame(&sim, &replacement, 1., target());
    assert_eq!(attachments(&again)[0], ([25; 2], SampleCount::One));
    assert_eq!((sim.tick(), sim.hash(), sim.save()), state);
}

#[cfg(debug_assertions)]
#[test]
fn bypassing_scale_or_using_the_wrong_hud_camera_or_clip_changes_pixels() {
    use exact_game_render_core::RenderFault;
    let (sim, view, mut renderer) = lit_scene::scaled::prepare::<50>(SampleCount::One);
    let good = pixels(&lit_scene::draw(&sim, &view, &mut renderer, true));
    assert!(filtered(&good));
    for fault in [
        RenderFault::PostSkipped,
        RenderFault::HudUsesViewCamera,
        RenderFault::HudIgnoresClip,
    ] {
        let (sim, view, mut renderer) = lit_scene::scaled::prepare::<50>(SampleCount::One);
        renderer.inject(fault);
        renderer.sync(&sim, &[&view]);
        let bad = pixels(&lit_scene::draw(&sim, &view, &mut renderer, true));
        assert!(!filtered(&bad) || ink(&bad) != ink(&good), "{fault:?}");
    }
}

#[test]
fn a_device_rebuild_keeps_the_resized_safe_area_in_points() {
    use exact_game_core::{Insets, Settings, Size};
    let (mut sim, mut view, mut renderer) = lit_scene::scaled::prepare::<50>(SampleCount::Four);
    view.resize(
        Size {
            width: 32.,
            height: 32.,
        },
        1.,
    );
    view.set_safe_area(Insets {
        left: 5.,
        top: 8.,
        ..Insets::default()
    });
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    let before = pixels(&lit_scene::draw(&sim, &view, &mut renderer, true));
    assert!(filtered(&before));
    let rgba = before.as_chunks::<4>().0;
    assert_eq!(rgba[8 * 32 + 5], [0, 255, 0, 255]);
    assert_eq!(rgba.iter().filter(|p| **p == [0, 255, 0, 255]).count(), 1);
    renderer.rebuild(1);
    let after = pixels(&lit_scene::draw(&sim, &view, &mut renderer, true));
    assert_eq!(before, after);
}

#[test]
fn drift_can_scale_its_existing_save_without_a_hud_pass() {
    use exact_game_core::*;
    use exact_game_drift::{self as drift, Drift};
    use exact_game_post::{scene_scale, scene_scale_list, ScaledScene};
    use exact_game_render_core::Renderer;
    struct ScaledDrift;
    impl Game for ScaledDrift {
        type Args = drift::Args;
        fn registration() -> Registration {
            Drift::registration().list(scene_scale_list())
        }
        fn setup(w: &mut World, args: &Self::Args) {
            Drift::setup(w, args);
        }
        fn tick(w: &mut World, input: &Input, args: &Self::Args) {
            Drift::tick(w, input, args);
        }
        fn present(w: &Read, p: &mut Present, settings: &Settings) {
            Drift::present(w, p, settings);
        }
        fn view(w: &Read, v: &mut ViewTick) {
            Drift::view(w, v);
            scene_scale(v, 40);
        }
    }
    let original = drift::drawn(Default::default());
    let mut sim = Sim::load::<ScaledDrift>(&original.save()).unwrap();
    let mut renderer = Renderer::new(Default::default(), 1, 1);
    renderer.add(drift::sprites());
    renderer.add(drift::meshes());
    renderer.add(ScaledScene::default());
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 3840.,
            height: 2160.,
        },
        1.,
    );
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    let report = renderer.report(&sim, &view, 1.);
    assert_eq!(report.totals.passes, 2);
    assert!(!report.seen.is_empty());
    let frame = lit_scene::draw(&sim, &view, &mut renderer, true);
    assert_eq!(attachments(&frame)[1], ([1536, 864], SampleCount::One));
    assert_eq!(original.save(), sim.save());
    assert_eq!(original.hash(), sim.hash());
}

#[test]
fn one_percent_stops_at_one_pixel_and_a_one_pixel_view_draws_directly() {
    use exact_game_core::{Settings, Size};
    let (mut sim, mut view, mut renderer) = lit_scene::scaled::prepare::<1>(SampleCount::One);
    let frame = lit_scene::draw(&sim, &view, &mut renderer, true);
    assert_eq!(attachments(&frame)[1], ([1, 1], SampleCount::One));
    view.resize(
        Size {
            width: 1.,
            height: 1.,
        },
        1.,
    );
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    assert_eq!(renderer.report(&sim, &view, 1.).totals.passes, 2);
}

#[test]
#[should_panic(expected = "scene scale must be 1 to 100 percent")]
fn zero_scale_is_refused() {
    lit_scene::scaled::prepare::<0>(SampleCount::One);
}

#[test]
#[should_panic(expected = "scene scale must be 1 to 100 percent")]
fn oversized_scale_is_refused() {
    lit_scene::scaled::prepare::<101>(SampleCount::One);
}

#[test]
fn lit_resolution_filters_the_world_after_bloom_and_before_the_hud() {
    fn render<const PERCENT: u8>(samples: SampleCount) -> Frame {
        let (sim, view, mut renderer) = lit_scene::scaled::prepare_world::<PERCENT, true>(samples);
        lit_scene::draw(&sim, &view, &mut renderer, true)
    }
    for samples in [SampleCount::One, SampleCount::Four] {
        let full = render::<100>(samples);
        let small = render::<50>(samples);
        let original = pixels(&full);
        let scaled = pixels(&small);
        assert_eq!(edge(&original), [0, 255, 0, 255]);
        assert!(filtered(&scaled), "{:?}", edge(&scaled));
        assert_eq!(ink(&original), ink(&scaled));
        assert!(attachments(&small).contains(&([16, 16], samples)));
        assert!(attachments(&small).contains(&([8, 8], SampleCount::One)));
        let passes = |frame: &Frame| {
            frame
                .commands
                .iter()
                .filter(|c| matches!(c, Command::BeginRenderPass(_)))
                .count()
        };
        // The smaller bloom pyramid skips one reduction and expansion, then adds a stretch.
        assert_eq!(passes(&small) + 1, passes(&full));
    }
}

#[test]
fn scaled_lit_resize_distinguishes_a_direct_pixel_from_a_filtered_one() {
    use exact_game_core::{Settings, Size};
    let (mut sim, mut view, mut renderer) = lit_scene::prepare_at::<true>(true, Some(50));
    let mut passes = |side| {
        view.resize(
            Size {
                width: side,
                height: side,
            },
            1.,
        );
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        renderer.report(&sim, &view, 1.).totals.passes
    };
    let direct = passes(1.);
    assert_eq!(passes(2.), direct + 1);
    assert_eq!(passes(1.), direct);
}
