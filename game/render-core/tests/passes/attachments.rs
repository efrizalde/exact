use super::*;

#[test]
fn pixel_clear_clears_the_bars_once_per_colour_attachment() {
    use exact_gpu_device::{ColorLoad, Scalar};

    let (mut renderer, sim, view, [scene]) =
        pixel_clear_offscreen([20, 15], false, 1, SampleCount::One);
    let color = ScheduledPass::color();
    let frame = renderer.frame_scheduled(
        &sim,
        &view,
        1.0,
        target(0, 1),
        &[scene, color, color, scene],
    );
    let loads: Vec<_> = frame
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::BeginRenderPass(pass) => Some(&pass.colors[0].load),
            _ => None,
        })
        .collect();
    let bars = ColorLoad::Clear([9, 19, 29, 255].map(|x| Scalar::new(x as f32 / 255.0)));
    assert_eq!(loads, [&bars, &bars, &ColorLoad::Load, &ColorLoad::Load]);

    if let Some(mut gpu) = open("pixel_clear_clears_the_bars_once_per_colour_attachment") {
        attach(&mut gpu, 0, [40, 30]).unwrap();
        assert_eq!(draw(&mut gpu, frame, 0).unwrap()[0], [9, 19, 29, 255]);
    }
}

#[test]
fn pixel_clear_encoded_pass_uses_the_prepass_resolved_depth() {
    let frame = lit_wall(true, true, SampleCount::Four);
    let depth: Vec<_> = frame
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::BeginRenderPass(pass) => Some(pass.depth.as_ref().unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(depth[1].view, depth[0].view);
    assert_eq!(depth[4].view, depth[0].view);
    assert_eq!(depth[4].load, exact_gpu_device::DepthLoad::Load);

    if let Some(mut gpu) = open("pixel_clear_encoded_pass_uses_the_prepass_resolved_depth") {
        attach(&mut gpu, 0, [64, 64]).unwrap();
        assert_eq!(
            draw(&mut gpu, frame, 0).unwrap()[32 * 64 + 32],
            [255, 0, 0, 255]
        );
    }
}

#[test]
fn pixel_clear_prepasses_split_by_a_rewritten_read_keep_the_scene_depth() {
    const OTHER: [f32; 16] = [
        0.5, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    for rewrite in [false, true] {
        let frame = lit_wall_scheduled(SampleCount::Four, false, |scene, prepass, encoded| {
            let shade = ScheduledPass::color()
                .named("shade")
                .target(PassTarget::Linear("shade", [64, 64]))
                .color_only();
            let between = match rewrite {
                true => shade.camera(OTHER),
                false => shade
                    .named("aside")
                    .target(PassTarget::Linear("aside", [64, 64]))
                    .camera(OTHER),
            };
            let prepass = prepass.reads(&["shade"]);
            vec![
                shade,
                prepass,
                between,
                prepass.clear(None, false),
                ScheduledPass::color()
                    .named("post.scene")
                    .target(scene)
                    .reads(&["shade"]),
                encoded,
            ]
        });
        let depth: Vec<_> = frame
            .commands
            .iter()
            .filter_map(|command| match command {
                Command::BeginRenderPass(pass) => pass.depth.as_ref(),
                _ => None,
            })
            .collect();
        let [first, again, scene, encoded] = depth[..] else {
            panic!("four depth attachments, not {}", depth.len());
        };
        assert_eq!(again.view, first.view, "rewrite={rewrite}");
        assert_eq!(encoded.load, exact_gpu_device::DepthLoad::Load);
        // The first prepass read the texture the pass between rewrote through
        // another camera, so its depth no longer stands for the scene's.
        let expected = if rewrite { scene.view } else { first.view };
        assert_eq!(encoded.view, expected, "rewrite={rewrite}");
    }
}

#[test]
fn pixel_clear_prepass_requires_matching_face_coverage() {
    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    for (coverage, front, msaa, center) in [
        ("", [false, false], true, RED),
        ("", [true, true], true, BLUE),
        ("", [true, false], false, RED),
        ("", [false, true], false, BLUE),
        ("// never discard\n", [false; 2], true, RED),
        (
            "/* frag_depth /* nested */ discard sample_mask */ let πdiscard = 0u;",
            [false; 2],
            true,
            RED,
        ),
        ("/* keep this */ discard;", [false; 2], false, BLUE),
    ] {
        let frame = lit_wall_coverage(
            SampleCount::Four,
            false,
            coverage,
            front,
            |scene, prepass, encoded| {
                vec![
                    prepass,
                    ScheduledPass::color().named("post.scene").target(scene),
                    ScheduledPass::color()
                        .named("post.copy")
                        .reads(&["post.scene"]),
                    encoded,
                ]
            },
        );
        let scene = frame
            .commands
            .iter()
            .find_map(|command| match command {
                Command::BeginRenderPass(pass) if pass.pass == 1 => Some(pass),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            scene.colors[0].resolve.is_some(),
            msaa,
            "{coverage:?} {front:?}"
        );
        if let Some(mut gpu) = open("pixel_clear_prepass_requires_matching_face_coverage") {
            attach(&mut gpu, 0, [64, 64]).unwrap();
            assert_eq!(
                draw(&mut gpu, frame, 0).unwrap()[32 * 64 + 32],
                center,
                "{coverage:?} {front:?}"
            );
        }
    }
}

#[test]
fn pixel_clear_later_or_recleared_prepass_cannot_replace_scene_depth() {
    use exact_gpu_device::{DepthLoad, Store};

    for earlier in [false, true] {
        let frame = lit_wall_scheduled(SampleCount::Four, false, |scene, prepass, encoded| {
            let colour = ScheduledPass::color().named("post.scene").target(scene);
            let clear = prepass.named("clear only");
            let mut passes = vec![
                colour,
                clear,
                encoded.clear(Some([0.0, 0.0, 0.0, 1.0]), false),
            ];
            if earlier {
                passes.insert(0, prepass);
            }
            passes
        });
        let passes: Vec<_> = frame
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::BeginRenderPass(pass) => pass.depth.as_ref(),
                _ => None,
            })
            .collect();
        let scene = passes[usize::from(earlier)];
        let encoded = passes.last().unwrap();
        assert_eq!(scene.store, Store::Store);
        assert_eq!(encoded.load, DepthLoad::Load);
        assert_eq!(encoded.view, scene.view);
        let cleared = passes[passes.len() - 2].view;
        assert_ne!(encoded.view, cleared);
        let mut seeded = frame.clone();
        let attachment = seeded
            .commands
            .iter_mut()
            .rev()
            .find_map(|command| match command {
                Command::BeginRenderPass(pass) => pass.depth.as_mut(),
                _ => None,
            })
            .unwrap();
        attachment.view = cleared;
        let centre = |frame| {
            let mut gpu = open("pixel_clear_later_or_recleared_prepass")?;
            attach(&mut gpu, 0, [64, 64]).unwrap();
            Some(draw(&mut gpu, frame, 0).unwrap()[32 * 64 + 32])
        };
        if let Some(pixel) = centre(frame) {
            assert_eq!(pixel, [0, 0, 0, 255]);
            assert_eq!(centre(seeded), Some([0, 0, 255, 255]));
        }
    }
}

#[test]
fn pixel_clear_view_depth_masks_the_same_off_centre_pixels_as_colour() {
    for (depth, colour) in [(false, false), (true, true), (true, false), (false, true)] {
        check_depth_mask(depth, colour);
    }
}

/// A 40 by 30 view showing a 16 by 8 integer-scaled grid: a black blocker in
/// front of a blue pane, over bars.
fn pixel_mask_rig() -> (Renderer, Sim, View) {
    use exact_game_2d::PixelArt;

    let size = [40, 30];
    let (mut sim, mut view) = (yard(), view(size[0], size[1]));
    prop(&mut sim, 1, [0; 4], at(4.0, 2.0, 2.0, [6.0, 4.0]));
    prop(
        &mut sim,
        2,
        [0, 0, 255, 255],
        at(0.0, 0.0, 1.0, [32.0, 16.0]),
    );
    let grid = PixelArt::new([16, 8]).integer_scale([9, 19, 29, 255]);
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(exact_game_drift::sprites().pixel_art(grid.clone()));
    renderer.add(Blockers::default());
    renderer.add(Panes::default());
    grid.attach(&mut renderer, view.id());
    renderer.advance(&mut sim, &mut [&mut view], 0, &settings());
    (renderer, sim, view)
}

/// The scissor each pass sets and the viewport size its globals carry.
fn pass_rasters(frame: &Frame) -> Vec<(Option<[u32; 4]>, [f32; 2])> {
    let (mut rasters, mut globals, mut scissor) = (Vec::new(), None, None);
    for command in &frame.commands {
        match command {
            Command::WriteBuffer { bytes, .. } => {
                let bytes = exact_gpu_device::arena(frame, *bytes).unwrap();
                if bytes.len() == 80 + 64 * MAX_READS {
                    let float =
                        |at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
                    globals = Some([float(64), float(68)]);
                }
            }
            Command::BeginRenderPass(_) => scissor = None,
            Command::SetScissor(r) => scissor = Some([r.x, r.y, r.width, r.height]),
            Command::EndRenderPass => rasters.push((scissor, globals.expect("pass globals"))),
            _ => {}
        }
    }
    rasters
}

#[test]
fn pixel_clear_depth_passes_raster_like_the_pass_that_loads_their_depth() {
    let (mut renderer, sim, view) = pixel_mask_rig();
    let grid = Some([4, 7, 32, 16]);
    let (snapped, whole) = ([16.0, 8.0], [40.0, 30.0]);
    let depth = PassTarget::Depth("depth", [40, 30]);
    let flat = PassTarget::Color("flat", [40, 30]);
    let mut other = *ViewMath::of(view.camera().unwrap().0, [16, 8]).matrix();
    other[12] += 0.125;
    let cases = [
        (
            "an offscreen scene loads a named prepass",
            vec![
                ScheduledPass::depth_only().target(depth),
                ScheduledPass::color()
                    .named("post.scene")
                    .target(PassTarget::Color("scene", [40, 30]))
                    .depth_from(depth),
            ],
            vec![(grid, snapped), (grid, snapped)],
        ),
        (
            "the view loads a named prepass",
            vec![
                ScheduledPass::depth_only().target(depth),
                ScheduledPass::color().depth_from(depth),
            ],
            vec![(grid, snapped), (grid, snapped)],
        ),
        (
            "a clear separates the first prepass from the view",
            vec![
                ScheduledPass::depth_only(),
                ScheduledPass::depth_only().named("again"),
                ScheduledPass::color().depth_from(PassTarget::View),
            ],
            vec![(None, whole), (grid, snapped), (grid, snapped)],
        ),
        (
            "a clear of another depth leaves the prepass to the view",
            vec![
                ScheduledPass::depth_only(),
                ScheduledPass::depth_only().target(depth),
                ScheduledPass::color().depth_from(PassTarget::View),
            ],
            vec![(grid, snapped), (None, whole), (grid, snapped)],
        ),
        (
            "a colour-only pass leaves the prepass to the view",
            vec![
                ScheduledPass::depth_only(),
                ScheduledPass::color()
                    .target(PassTarget::Color("flat", [40, 30]))
                    .color_only(),
                ScheduledPass::color().depth_from(PassTarget::View),
            ],
            vec![(grid, snapped), (None, whole), (grid, snapped)],
        ),
        (
            "the prepass draws through another camera",
            vec![
                ScheduledPass::depth_only().camera(other),
                ScheduledPass::color().depth_from(PassTarget::View),
            ],
            vec![(None, whole), (grid, snapped)],
        ),
        (
            "the view loads the depth of an offscreen colour pass",
            vec![
                ScheduledPass::color().target(flat),
                ScheduledPass::color().depth_from(flat),
            ],
            vec![(grid, snapped), (grid, snapped)],
        ),
        (
            "the view loads a named depth an offscreen colour pass wrote",
            vec![
                ScheduledPass::depth_only().target(depth),
                ScheduledPass::color().target(flat).depth_from(depth),
                ScheduledPass::color().depth_from(depth),
            ],
            vec![(grid, snapped), (grid, snapped), (grid, snapped)],
        ),
        (
            "no pixel scene loads the offscreen colour pass's depth",
            vec![ScheduledPass::color().target(flat), ScheduledPass::color()],
            vec![(None, whole), (grid, snapped)],
        ),
        (
            "the offscreen colour pass draws through another camera",
            vec![
                ScheduledPass::color().target(flat).camera(other),
                ScheduledPass::color().depth_from(flat),
            ],
            vec![(None, whole), (grid, snapped)],
        ),
    ];
    let mut wrong = Vec::new();
    for (case, passes, expected) in cases {
        let frame = renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), &passes);
        let rasters = pass_rasters(&frame);
        if rasters != expected {
            wrong.push(format!("{case}: {rasters:?}, not {expected:?}"));
        }
        let report = renderer.report_scheduled(&sim, &view, 1.0, &passes);
        assert_eq!(report.totals.passes, passes.len() as u64, "{case}");
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_pixel_grid_the_view_cannot_fit_is_refused_and_keeps_the_working_grid() {
    use exact_game_2d::PixelArt;

    let (mut renderer, sim, view) = pixel_mask_rig();
    let passes = [ScheduledPass::color()];
    let before = pass_rasters(&renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), &passes));
    let rect = renderer
        .report(&sim, &view, 1.0)
        .virtual_rect([4.0, 7.0, 36.0, 23.0]);
    assert_eq!(rect, [0.0, 0.0, 16.0, 8.0]);
    assert!(!renderer.wants_frame(&sim, &view));
    let message = crate::round3::refusal(|| {
        PixelArt::new([64, 64])
            .integer_scale([9, 19, 29, 255])
            .attach(&mut renderer, view.id());
    })
    .expect("a grid larger than the view must be refused when attached");
    assert!(message.contains("cannot fit"), "{message}");
    assert!(!renderer.wants_frame(&sim, &view));
    let after = renderer
        .report(&sim, &view, 1.0)
        .virtual_rect([4.0, 7.0, 36.0, 23.0]);
    assert_eq!(after, rect);
    let frame = renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), &passes);
    assert_eq!(pass_rasters(&frame), before);
}

fn check_depth_mask(depth: bool, colour: bool) {
    use exact_gpu_device::Rect;

    let size = [40, 30];
    let (blue, bars, black) = ([0, 0, 255, 255], [9, 19, 29, 255], [0, 0, 0, 255]);
    let (mut renderer, sim, view) = pixel_mask_rig();
    let passes = [
        ScheduledPass::depth_only(),
        ScheduledPass::color().depth_from(PassTarget::View),
    ];
    let camera = ViewMath::of(view.camera().unwrap().0, [16, 8]);
    let [depth_pass, colour_pass] = passes;
    let explicit = |pass: ScheduledPass, set| {
        if set {
            pass.camera(*camera.matrix())
        } else {
            pass
        }
    };
    let passes = [explicit(depth_pass, depth), explicit(colour_pass, colour)];
    let frame = renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), &passes);
    let scissors: Vec<_> = frame
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::SetScissor(rect) => Some(rect),
            _ => None,
        })
        .collect();
    let viewport = Rect {
        x: 4,
        y: 7,
        width: 32,
        height: 16,
    };
    assert_eq!(scissors, [&viewport; 2]);
    let raster: Vec<_> = frame
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::SetViewport(v) => Some([v.x, v.y, v.width, v.height]),
            _ => None,
        })
        .collect();
    assert_eq!(
        raster,
        [[4.0, 7.0, 32.0, 16.0].map(exact_gpu_device::Scalar::new); 2]
    );

    if depth && !colour {
        let mut other = *camera.matrix();
        other[12] += 0.125;
        let mismatched = [passes[0].camera(other), passes[1]];
        let frame = renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), &mismatched);
        assert_eq!(
            frame
                .commands
                .iter()
                .filter(|command| matches!(command, Command::SetScissor(_)))
                .count(),
            1
        );
    }

    if let Some(mut gpu) = open("pixel_clear_view_depth_masks_the_same_off_centre_pixels_as_colour")
    {
        attach(&mut gpu, 0, size).unwrap();
        let image = draw(&mut gpu, frame, 0).unwrap();
        for y in 0..30 {
            for x in 0..40 {
                let expected = if (21..27).contains(&x) && (11..15).contains(&y) {
                    black
                } else if (4..36).contains(&x) && (7..23).contains(&y) {
                    blue
                } else {
                    bars
                };
                assert_eq!(image[y * 40 + x], expected, "pixel ({x}, {y})");
            }
        }
    }
}

#[test]
fn pixel_clear_prepass_without_the_scene_wall_cannot_replace_scene_depth() {
    let frame = lit_wall_scheduled(SampleCount::Four, true, |scene, depth, encoded| {
        vec![
            depth,
            ScheduledPass::color().named("post.scene").target(scene),
            encoded.clear(Some([0.0, 0.0, 0.0, 1.0]), false),
        ]
    });
    let depth: Vec<_> = frame
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::BeginRenderPass(pass) => pass.depth.as_ref(),
            _ => None,
        })
        .collect();
    assert_eq!(depth[2].load, exact_gpu_device::DepthLoad::Load);
    assert_eq!(depth[2].view, depth[1].view);
    assert_ne!(depth[2].view, depth[0].view);
    let mut seeded = frame.clone();
    let encoded = seeded
        .commands
        .iter_mut()
        .rev()
        .find_map(|command| match command {
            Command::BeginRenderPass(pass) => pass.depth.as_mut(),
            _ => None,
        })
        .unwrap();
    encoded.view = depth[0].view;
    let centre = |frame| {
        let mut gpu =
            open("pixel_clear_prepass_without_the_scene_wall_cannot_replace_scene_depth")?;
        attach(&mut gpu, 0, [64, 64]).unwrap();
        Some(draw(&mut gpu, frame, 0).unwrap()[32 * 64 + 32])
    };
    if let Some(pixel) = centre(frame) {
        assert_eq!(pixel, [0, 0, 0, 255]);
        assert_eq!(centre(seeded), Some([0, 0, 255, 255]));
    }
}

/// A rebuild to an earlier generation leaves the newest the renderer held
/// unchanged: `rebuild_for` refuses it, and the target format a host queued
/// attachments of that generation in stays, until a later generation.
#[cfg(not(target_arch = "wasm32"))]
fn retargets_only_past_the_newest(fault: Option<RenderFault>) -> Result<(), String> {
    let (mut sim, mut view) = (stage(1), view(40, 30));
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    #[cfg(debug_assertions)]
    if let Some(fault) = fault {
        renderer.inject(fault);
    }
    #[cfg(not(debug_assertions))]
    let _ = fault;
    renderer.add(exact_game_drift::sprites());
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    renderer.frame(&sim, &view, 1.0, target(0, 1));
    renderer.rebuild(0);
    match renderer.rebuild_for(1, Format::Bgra8Unorm) {
        Err(why) if why.contains("generation 1 is no later than 1") => {}
        Err(why) => return Err(format!("refused for another reason: {why}")),
        Ok(()) => return Err("generation 1 was made again in Bgra8Unorm".into()),
    }
    if renderer.target_format() != Format::Rgba8Unorm {
        return Err(format!("a refusal left {:?}", renderer.target_format()));
    }
    renderer.rebuild_for(2, Format::Bgra8Unorm)?;
    let frame = renderer.frame(&sim, &view, 1.0, target(0, 2));
    let made = frame.commands.iter().any(|command| {
        matches!(command, Command::CreateRenderPipeline(_, desc)
            if desc.targets[0].format == Format::Bgra8Unorm)
    });
    match made {
        true => Ok(()),
        false => Err("generation 2 draws in no Bgra8Unorm pipeline".into()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_rebuild_to_an_earlier_generation_cannot_retarget_a_held_one() {
    retargets_only_past_the_newest(None).unwrap();
}

#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
#[test]
fn seeded_retarget_in_place_is_refused() {
    let why = retargets_only_past_the_newest(Some(RenderFault::RetargetInPlace)).unwrap_err();
    assert_eq!(why, "generation 1 was made again in Bgra8Unorm");
}

// A lit 4x renderer whose post producer does not draw in the encoded pass,
// with what `add` adds, and a schedule whose prepass is followed by another
// depth pass, as a sun's cascades follow it.
fn cascade_renderer(add: impl FnOnce(&mut Renderer)) -> (Renderer, Sim, View, [ScheduledPass; 5]) {
    let size = [64, 64];
    let (mut sim, view) = (stage(1), view(size[0], size[1]).lit());
    direct(&mut sim, 0, |actor| actor.lit = 1);
    let sprite = actor(&sim, 0);
    sim.edit(|world| {
        *world.require_mut::<Transform>(sprite) = Transform(at(0.0, 0.0, -4.0, [8.0; 2]))
    });
    let mut renderer = Renderer::for_post(Capabilities::default(), 1, 1);
    add(&mut renderer);
    renderer.add(LitWall::default());
    renderer.msaa(SampleCount::Four);
    let scene = PassTarget::Linear("post.scene", size);
    let passes = [
        ScheduledPass::depth_only()
            .named("post.depth")
            .target(PassTarget::Depth("post.depth", size)),
        ScheduledPass::depth_only()
            .named("cascade")
            .target(PassTarget::Depth("cascade", [32, 32])),
        ScheduledPass::color().named("post.scene").target(scene),
        ScheduledPass::color()
            .named("post.copy")
            .reads(&["post.scene"]),
        ScheduledPass::color()
            .named("post.encoded")
            .encoded_only()
            .clear(None, false)
            .depth_from(scene),
    ];
    (renderer, sim, view, passes)
}

fn sprites(renderer: &mut Renderer) {
    use exact_game_2d::{Atlas, Sprites};
    renderer.add(Sprites::new(Atlas::flat(2, 5, &[[0, 0, 255, 255]; 5])));
}

// The prepass, scene and encoded passes of a frame of the cascade schedule.
fn cascade_frame(
    renderer: &mut Renderer,
    sim: &Sim,
    view: &View,
    passes: &[ScheduledPass],
) -> [exact_gpu_device::PassDesc; 3] {
    let frame = renderer.frame_scheduled(sim, view, 1.0, target(0, 1), passes);
    let mut begun = frame
        .commands
        .into_iter()
        .filter_map(|command| match command {
            Command::BeginRenderPass(pass) => Some(pass),
            _ => None,
        });
    let prepass = begun.next().unwrap();
    let scene = begun.nth(1).unwrap();
    let encoded = begun.nth(1).unwrap();
    assert!(begun.next().is_none(), "five passes");
    [prepass, scene, encoded]
}

// A lit 4x scene after a cascade, with or without a producer that draws in the
// encoded pass.
fn lit_wall_after_cascade(with_sprites: bool) -> [exact_gpu_device::PassDesc; 3] {
    let (mut renderer, mut sim, mut view, passes) = cascade_renderer(|r| {
        if with_sprites {
            sprites(r)
        }
    });
    renderer.advance(&mut sim, &mut [&mut view], 0, &settings());
    cascade_frame(&mut renderer, &sim, &view, &passes)
}

#[test]
fn lit_scene_keeps_its_samples_when_nothing_draws_in_the_encoded_pass() {
    use exact_gpu_device::{DepthLoad, Store};
    let [prepass, scene, encoded] = lit_wall_after_cascade(false);
    assert!(scene.colors[0].resolve.is_some(), "the scene resolves 4x");
    assert_eq!(scene.depth.as_ref().unwrap().store, Store::Discard);
    let (prepass, encoded) = (prepass.depth.unwrap(), encoded.depth.unwrap());
    assert_eq!(
        (encoded.view, encoded.load),
        (prepass.view, DepthLoad::Load)
    );

    // Sprites draw in the encoded pass: their depth must be the scene's, which a
    // prepass that is not adjacent is not shown to be, so the scene is one sample.
    let [_, scene, encoded] = lit_wall_after_cascade(true);
    assert!(
        scene.colors[0].resolve.is_none(),
        "the shared scene is one sample"
    );
    let (scene, encoded) = (scene.depth.unwrap(), encoded.depth.unwrap());
    assert_eq!(scene.store, Store::Store);
    assert_eq!((encoded.view, encoded.load), (scene.view, DepthLoad::Load));
}

/// As many pairs of encoded and linear scene pipelines as its number, and no
/// records. The lit target filter lets none of them draw in the encoded pass,
/// after a search of the pairs for each.
#[cfg(debug_assertions)]
struct Variants(u32);

#[cfg(debug_assertions)]
impl Producer for Variants {
    fn register(&mut self, r: &mut Registrar<'_>) {
        const FLAT: &[VertexFormat] = &[VertexFormat::Float32x2];
        r.name("variants");
        r.shader(
            r#"
@vertex fn v(@location(0) p: vec2f) -> @builtin(position) vec4f { return vec4f(p, 0.5, 1.0); }
@fragment fn f() -> @location(0) vec4f { return vec4f(1.0); }
"#,
        );
        for _ in 0..self.0 {
            r.scene_pipeline(Pipeline::new(Role::Color, "v", FLAT).fragment("f"));
        }
    }
    fn sync(&mut self, _: &Changes<'_>, _: &mut Records<'_>) {}
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

// With `pairs` scene pipeline pairs registered, the pipelines asked whether
// they draw in the encoded pass at the first frame of the cascade schedule,
// and at the three after it.
#[cfg(debug_assertions)]
fn encoded_probes(pairs: u32, fault: Option<RenderFault>) -> (u64, u64) {
    let (mut renderer, mut sim, mut view, passes) = cascade_renderer(|r| r.add(Variants(pairs)));
    if let Some(fault) = fault {
        renderer.inject(fault);
    }
    renderer.advance(&mut sim, &mut [&mut view], 0, &settings());
    let [_, scene, _] = cascade_frame(&mut renderer, &sim, &view, &passes);
    assert!(scene.colors[0].resolve.is_some(), "the scene resolves 4x");
    let cold = renderer.msaa_encoded_probes();
    for _ in 0..3 {
        let [_, scene, _] = cascade_frame(&mut renderer, &sim, &view, &passes);
        assert!(scene.colors[0].resolve.is_some(), "the scene resolves 4x");
    }
    (cold, renderer.msaa_encoded_probes() - cold)
}

// Law: the first frame asks each pipeline of a producer that draws the encoded
// pass at most once (2n for n pairs), and a frame under the same registrations
// and encoded pass asks none, so the n searches of n pairs are not repeated.
#[cfg(debug_assertions)]
#[test]
fn warm_frames_ask_no_pipeline_whether_it_draws_in_the_encoded_pass() {
    for pairs in [8, 64] {
        assert_eq!(
            encoded_probes(pairs, None),
            (2 * pairs as u64, 0),
            "{pairs} pairs"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_rescan_of_the_encoded_pass_is_refused() {
    for pairs in [8, 64] {
        let (cold, warm) = encoded_probes(pairs, Some(RenderFault::EncodedPassRescanned));
        assert_eq!((cold, warm), (2 * pairs as u64, 3 * 2 * pairs as u64));
    }
}

// The kept answer is asked again when the encoded pass changes: the scene
// loses its samples at that frame and has them back at the next. Producers
// cannot change under it: a frame needs a sync, after which an addition is
// refused.
#[cfg(debug_assertions)]
#[test]
fn a_changed_encoded_pass_is_asked_again_at_its_frame() {
    let (mut renderer, mut sim, mut view, mut passes) = cascade_renderer(|r| r.add(Variants(8)));
    renderer.advance(&mut sim, &mut [&mut view], 0, &settings());
    let mut resolves = |passes: &[ScheduledPass]| {
        let [_, scene, _] = cascade_frame(&mut renderer, &sim, &view, passes);
        scene.colors[0].resolve.is_some()
    };
    assert!(resolves(&passes) && resolves(&passes));
    // The variants' linear pipelines draw in a linear pass.
    let encoded = passes[4].target;
    passes[4].target = PassTarget::Linear("post.encoded", [64, 64]);
    assert!(!resolves(&passes), "the variants draw in it");
    passes[4].target = encoded;
    assert!(resolves(&passes) && resolves(&passes));
    // The post producer draws its copy in a pass of that name.
    passes[4] = passes[4].named("post.copy").reads(&["post.scene"]);
    assert!(!resolves(&passes), "the post draws in it");
    // Each change asks again: all 16 pipelines, then the first pair's two,
    // the linear one drawing, then all 16, then the variants' 16 and the
    // post's three.
    assert_eq!(renderer.msaa_encoded_probes(), 16 + 2 + 16 + 16 + 3);
    let added = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sprites(&mut renderer)));
    let refusal = added.unwrap_err();
    let refusal = (refusal.downcast_ref::<String>().map(String::as_str))
        .or_else(|| refusal.downcast_ref::<&str>().copied());
    assert!(refusal.unwrap().contains("added before the first sync"));
}

#[test]
fn pixel_clear_lit_scene_without_prepass_keeps_four_samples_only_for_idle_encoded_depth() {
    use exact_gpu_device::{DepthLoad, Store};

    for (with_sprite, later_reader, custom) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let (mut renderer, mut sim, mut view, passes) = cascade_renderer(|r| {
            if with_sprite {
                sprites(r);
            }
        });
        let mut schedule = passes[1..].to_vec();
        if custom {
            schedule.last_mut().unwrap().name = "custom.encoded";
        }
        if later_reader {
            schedule.push(
                ScheduledPass::color()
                    .named("overlay")
                    .clear(None, false)
                    .depth_from(passes[2].target),
            );
        }
        renderer.advance(&mut sim, &mut [&mut view], 0, &settings());
        let frame = renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), &schedule);
        let mut passes = frame.commands.iter().filter_map(|c| match c {
            Command::BeginRenderPass(pass) => Some(pass),
            _ => None,
        });
        let scene = passes.nth(1).unwrap();
        let encoded = passes.nth(1).unwrap();
        let depth = scene.depth.as_ref().unwrap();
        if with_sprite || later_reader || custom {
            let read = encoded.depth.as_ref().unwrap();
            assert_eq!((read.view, &read.load), (depth.view, &DepthLoad::Load));
            assert_eq!(depth.store, Store::Store);
            assert!(scene.colors[0].resolve.is_none());
        } else {
            assert!(
                scene.colors[0].resolve.is_some(),
                "an empty overlay lost 4x"
            );
            assert_eq!(depth.store, Store::Discard);
            assert!(encoded.depth.is_none());
            let Some(mut gpu) = open("pixel_clear_empty_overlay") else {
                continue;
            };
            attach(&mut gpu, 0, [64, 64]).unwrap();
            let image = draw(&mut gpu, frame, 0).unwrap();
            let partial = image.iter().filter(|p| p[0] > 0 && p[0] < 255).count();
            assert!(partial > 30, "the diagonal lost partial coverage");
        }
    }
}
