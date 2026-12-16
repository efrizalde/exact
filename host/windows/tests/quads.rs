use exact_windows::{dispatch_layers, Animation, Effect, Frame, Host, Input, Quad};
use std::time::Duration;

#[path = "quads/labels.rs"]
mod labels;

#[test]
fn seeded_hardware_labels_match_the_cpu_frame() {
    labels::frames(|expected, commands| {
        let blank = Frame::new(expected.width, expected.height, display::paint::GROUND);
        assert!(commands.iter().any(|c| c.glyph.is_some()));
        assert_eq!(std::mem::size_of::<Quad>(), 40);
        let mut missing = commands.to_vec();
        missing.retain(|c| c.glyph.is_none());
        assert!(&replay(blank.clone(), &missing) != expected);
        assert!(&replay(blank, commands) == expected);
    });
}

#[test]
fn seeded_tally_labels_survive_keyboard_focus_and_a_new_count() {
    use exact_windows::{Held, Input::*};
    let plan = contract::compile(include_str!("tally.contract")).unwrap();
    let mut display = exact_windows::Display::boot(plan, (320, 240), 96).unwrap();
    let targets = display.targets();
    let mut image = None;
    let mut send = |window: &mut exact_windows::Display, input| {
        window
            .composed(targets.capture(input), None, |base, commands, _| {
                let labels = commands.iter().any(|c| c.glyph.is_some());
                assert_eq!(base.pixels.is_empty(), labels);
                image = Some((replay(base.clone(), &commands), labels));
                Ok((base, commands))
            })
            .unwrap();
        let expected = window.host.stage();
        assert_eq!(window.host.presented().unwrap().controls, expected.controls);
        let (shown, labels) = image.as_ref().unwrap();
        assert!(shown == &expected.frame);
        *labels
    };
    assert!(send(&mut display, Expose));
    let button = display.host.presented().unwrap().controls[0].rect;
    let (x, y) = (button.x + 8, button.y + 8);
    send(&mut display, Down(x, y));
    assert!(send(&mut display, Up(x, y)));
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 1"));
    assert!(send(&mut display, Expose));
    assert!(!send(&mut display, Stroke("Tab", Held::default(), false)));
    send(&mut display, Stroke("Enter", Held::default(), false));
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 0"));
    send(&mut display, Down(x, y));
    assert!(send(&mut display, Up(x, y)));
    assert!(send(&mut display, Resize((480, 360), 144)));
}

const BOXES: &str = r##"component App:
  view:
    column(width=43, height=42, position="relative", overflow="hidden", background-color="#eeeedd"):
      box(position="absolute", left=3, top=4, width=31, height=31, border-radius=40, background-color="#925323")
      box(position="absolute", left=15, top=17, width=34, height=30, border-radius=9, background-color="#117799")
"##;

fn boot(source: &str) -> Host {
    Host::boot(contract::compile(source).unwrap(), "/", (), (), (64, 64)).unwrap()
}

fn replay(mut frame: Frame, quads: &[Quad]) -> Frame {
    for quad in quads {
        quad.rasterize(&mut frame);
    }
    frame
}

#[test]
fn seeded_clipped_overlaps_replay_in_order_even_on_expose() {
    let mut host = boot(BOXES);
    let expected = host.stage().frame;
    let mut batch = Vec::new();
    let mut calls = 0;
    for _ in 0..2 {
        dispatch_layers(
            &mut host,
            Input::Expose,
            &mut Vec::new(),
            Some(&mut batch),
            |base, quads| {
                calls += 1;
                assert_eq!(quads.len(), 3);
                assert_eq!(replay(base.clone(), &quads), expected);
                assert_ne!(replay(base.clone(), &quads[..2]), expected);
                let mut reversed = quads.clone();
                reversed.swap(1, 2);
                assert_ne!(replay(base.clone(), &reversed), expected);
                let mut square = quads.clone();
                square[1].radius = 0;
                assert_ne!(replay(base.clone(), &square), expected);
                Ok((base, quads))
            },
        )
        .unwrap();
    }
    assert_eq!(calls, 2);
    let err = dispatch_layers(
        &mut host,
        Input::Size(72, 64),
        &mut Vec::new(),
        Some(&mut batch),
        |_, _| Err("device lost".into()),
    )
    .unwrap_err();
    assert_eq!(err, "device lost");
    let displayed = &host.presented().unwrap().frame;
    assert_eq!(displayed.width, 64);
    assert_eq!(
        batch.len(),
        3,
        "lost the displayed commands on a failed resize"
    );
    assert_eq!(replay(displayed.clone(), &batch), expected);
    assert!(host.stale());
}

#[test]
fn an_unsupported_draw_keeps_the_prefix_and_finishes_on_cpu() {
    let mut quads = Vec::new();
    for suffix in [
        "      text \"Ab\"\n",
        "      box(width=29, height=19, background-color=\"#539529\", opacity=0.5)\n",
        "      box(width=29, height=19, background-color=\"#539529\", border-top-width=2, border-top-style=\"solid\", border-top-color=\"#551122\")\n",
    ] {
        let mut host = boot(&format!("{BOXES}{suffix}"));
        let expected = host.stage().frame;
        dispatch_layers(&mut host, Input::Expose, &mut Vec::new(), Some(&mut quads), |base, batch| {
            assert!(batch.is_empty(), "{suffix}");
            assert!(base.pixels.iter().all(|pixel| pixel >> 24 == 255));
            assert_eq!(base, expected);
            Ok((base, batch))
        }).unwrap();
    }
}

const BUTTON: &str = r##"component App:
  state x = 2
  action moveBox():
    x = x + 20
  view:
    column(width=64, height=64, position="relative"):
      button(aria-label="Move", position="absolute", left=x, top=8, width=16, height=18, press=moveBox):
        box(width=16, height=18, background-color="#335577")
"##;

#[test]
fn seeded_press_follows_the_presented_shape() {
    let mut host = boot(BUTTON);
    let mut batch = Vec::new();
    let mut spare = Vec::new();
    for (x, expected) in [(6, 22), (6, 22), (25, 42)] {
        for input in [Input::Expose, Input::Down(x, 12), Input::Up(x, 12)] {
            dispatch_layers(
                &mut host,
                input,
                &mut spare,
                Some(&mut batch),
                |frame, quads| Ok((frame, quads)),
            )
            .unwrap();
        }
        let shown = host.presented().unwrap();
        assert_eq!(shown.controls[0].rect.x, expected);
        assert_eq!(replay(shown.frame.clone(), &batch), host.stage().frame);
    }
}

#[test]
fn seeded_motion_samples_the_current_scene_and_reclips_the_leaf() {
    let mut host = boot(BOXES);
    let root = host.snapshot().roots()[0];
    let id = host.snapshot().item(root).unwrap().children[1];
    let mut animation = Animation::new(move |_, elapsed, effects| {
        if elapsed == Duration::ZERO {
            effects.insert(
                id,
                Effect {
                    dx: 4,
                    dy: -19,
                    background: Some(0x335577ff),
                },
            );
            return Ok(Some(Duration::from_millis(10)));
        }
        Ok(None)
    });
    let alternate = BOXES
        .replace("left=15, top=17", "left=19, top=-2")
        .replace("#117799", "#335577");
    let moved = boot(&alternate).stage().frame;
    let initial = host.stage().frame;
    assert_ne!(initial, moved);
    let mut spare = Vec::new();
    let mut batch = Vec::new();
    let mut shown = Vec::new();
    for ms in [0, 9, 16, 27] {
        animation
            .dispatch(
                &mut host,
                Input::Tick,
                Duration::from_millis(ms),
                &mut spare,
                &mut batch,
                |frame, quads| {
                    shown.push(replay(frame.clone(), &quads));
                    Ok((frame, quads))
                },
            )
            .unwrap();
        assert_eq!(
            animation.deadline(),
            (ms < 10).then_some(Duration::from_millis(10))
        );
        assert_eq!(host.stage().frame, initial);
    }
    assert_eq!(shown, [moved, initial]);
}

#[test]
fn seeded_motion_aims_at_the_last_successful_presentation() {
    let mut host = boot(
        r##"component App:
  state x = 2
  action moveBox():
    x = x + 10
  view:
    column(width=64, height=64, position="relative"):
      button(aria-label="Move", position="absolute", left=x, top=8, width=16, height=18, press=moveBox):
        box(width=16, height=18, background-color="#335577")
"##,
    );
    let root = host.snapshot().roots()[0];
    let mut animation = Animation::new(move |_, elapsed, effects| {
        effects.insert(
            root,
            Effect {
                dx: if elapsed.is_zero() { 20 } else { 0 },
                ..Effect::default()
            },
        );
        Ok(Some(elapsed + Duration::from_millis(10)))
    });
    let mut batch = Vec::new();
    let mut spare = Vec::new();
    for event in [
        Input::Tick,
        Input::Down(6, 12),
        Input::Up(6, 12),
        Input::Down(25, 12),
        Input::Up(25, 12),
    ] {
        animation
            .dispatch(
                &mut host,
                event,
                Duration::ZERO,
                &mut spare,
                &mut batch,
                |frame, quads| Ok((frame, quads)),
            )
            .unwrap();
    }
    assert_eq!(host.presented().unwrap().controls[0].rect.x, 32);
    let result = animation.dispatch(
        &mut host,
        Input::Tick,
        Duration::from_millis(10),
        &mut spare,
        &mut batch,
        |_, _| Err("device lost".into()),
    );
    assert_eq!(result.unwrap_err(), "device lost");
    assert_eq!(host.presented().unwrap().controls[0].rect.x, 32);
    assert_eq!(animation.deadline(), Some(Duration::from_millis(10)));
}

#[test]
fn seeded_motion_refuses_a_busy_loop_before_display() {
    let mut host = boot(BOXES);
    let mut animation = Animation::new(|_, now, _| Ok(Some(now)));
    let error = animation
        .dispatch(
            &mut host,
            Input::Tick,
            Duration::ZERO,
            &mut Vec::new(),
            &mut Vec::new(),
            |_, _| panic!("invalid sample reached display"),
        )
        .unwrap_err();
    assert!(error.contains("deadline"));
    assert!(host.presented().is_none() && host.stale());
}

#[test]
fn seeded_motion_preserves_the_cpu_fallback_and_expose() {
    let mut host = boot(BOXES);
    let root = host.snapshot().roots()[0];
    let id = host.snapshot().item(root).unwrap().children[1];
    let mut animation = Animation::new(move |_, _, effects| {
        effects.insert(
            id,
            Effect {
                dx: -8,
                dy: 0,
                background: Some(0x33557780),
            },
        );
        Ok(None)
    });
    let mut spare = Vec::new();
    let mut batch = Vec::new();
    let mut images = Vec::new();
    for input in [Input::Tick, Input::Expose, Input::Size(29, 33)] {
        animation
            .dispatch(
                &mut host,
                input,
                Duration::ZERO,
                &mut spare,
                &mut batch,
                |frame, quads| {
                    assert!(quads.is_empty());
                    images.push(frame.clone());
                    Ok((frame, quads))
                },
            )
            .unwrap();
    }
    assert_eq!(images.len(), 3);
    assert_ne!(images[0], boot(BOXES).stage().frame);
    assert_eq!(images[0], images[1]);
    assert_eq!((images[2].width, images[2].height), (29, 33));
    for (a, b) in images[0].pixels.chunks(64).zip(images[2].pixels.chunks(29)) {
        assert_eq!(&a[..29], b);
    }
}

const MOVERS: &str = r##"component App:
  state tick = 0
  task animate mount:
    every(8, advance)
  action advance():
    tick = tick + 1
  derive data = [3, 7, 11]
  view:
    column(width=41, height=34, position="relative", overflow="hidden"):
      for i in data key=i:
        box(position="absolute", left=i + tick * 13, top=i - tick * 3, width=i, height=14, background-color="#aa2424")
"##;

#[test]
fn seeded_contract_motion_tracks_layout_and_reverts_whole_groups() {
    use std::{cell::Cell, rc::Rc};
    for (fractional, marker) in [(false, false), (true, false), (true, true)] {
        let source = if fractional {
            MOVERS.replace(
                "i + tick * 13",
                "(tick == 2 && i == 7 ? 1.5 : i + tick * 13)",
            )
        } else {
            MOVERS.to_string()
        };
        let source = if marker {
            source.replace(
                "height=34,",
                r##"height=34, background-color=(tick == 1 ? "#abcdef" : "#556677"),"##,
            )
        } else {
            source
        };
        let mut plain = boot(&source);
        let mut host = boot(&source);
        let clock = Rc::new(Cell::new(0.));
        for item in [&mut host, &mut plain] {
            let read = clock.clone();
            item.lend_clock(Box::new(move || read.get())).unwrap();
        }
        let mut motion = Animation::from_contract(&mut host).expect("fixed absolute leaves");
        let (mut batch, mut spare) = (Vec::new(), Vec::new());
        for i in 0..=4 {
            let now = i as f64 * 8.;
            clock.set(now);
            if i > 0 {
                host.wake(now).unwrap();
                plain.wake(now).unwrap();
            }
            let expected = plain.stage();
            let mut shown = None;
            motion
                .dispatch(
                    &mut host,
                    Input::Tick,
                    Duration::from_millis(i * 8),
                    &mut spare,
                    &mut batch,
                    |base, quads| {
                        shown = Some(replay(base.clone(), &quads));
                        Ok((base, quads))
                    },
                )
                .unwrap();
            assert!(shown.as_ref() == Some(&expected.frame), "tick {i}");
            assert_eq!(host.companion().nodes, plain.companion().nodes);
            if marker && i <= 2 {
                assert_eq!(host.companion().revision, plain.companion().revision);
            }
            let shifted = host.presentation_offsets().map_or(0, |(_, v)| v.len());
            let applied = i > 0 && (!fractional || i < 2);
            assert_eq!(shifted, if applied { 3 } else { 0 }, "tick {i}");
            plain.present(expected).unwrap();
        }
    }
}

#[test]
fn seeded_contract_motion_requires_immutable_members_and_simple_geometry() {
    for source in [
        MOVERS.replace("height=14", "height=14, border-radius=tick"),
        MOVERS.replace(r##""#aa2424""##, r##"tick == 2 ? "#eeeeee" : "#aa2424""##),
        MOVERS.replace("width=i", "width=i + tick"),
        MOVERS.replace("overflow=\"hidden\"", "overflow=\"visible\""),
        MOVERS.replace("position=\"absolute\"", "position=\"relative\""),
        MOVERS.replace("height=14", "height=14, right=2"),
        MOVERS.replace("[3, 7, 11]", "[3, 7, 11 + tick]"),
        MOVERS.replace("top=i - tick * 3", "top=0.5"),
        MOVERS.replace("width=i", "width=\"50%\""),
    ] {
        assert!(
            Animation::from_contract(&mut boot(&source)).is_none(),
            "{source}"
        );
    }
}

#[test]
fn seeded_hardware_batch_uses_no_cpu_surface_and_falls_back_completely() {
    for source in [
        BOXES.to_string(),
        format!("{BOXES}      text \"recorded\"\n      text(\"finish\", opacity=0.5)\n"),
        format!("{BOXES}      text \"recorded\"\n      box(width=30, height=8, background-color=\"#226611\", opacity=0.6)\n"),
        "component App:\n  view:\n    box(width=8, height=8)\n".to_owned(),
    ] {
        let mut host = boot(&source);
        let expected = host.stage().frame;
        let mut batch = Vec::new();
        let mut spare = vec![0x12345678; 64 * 64];
        let mut shown = 0;
        for _ in 0..2 {
            exact_windows::dispatch_composed(
                &mut host,
                Input::Expose,
                &mut spare,
                &mut batch,
                None,
                |base, commands| {
                    assert_eq!((base.width, base.height), (64, 64));
                    if source == BOXES {
                        assert_eq!(base.pixels.capacity(), 0);
                        assert_eq!(commands.len(), 3);
                        let white = Frame::new(base.width, base.height, display::paint::GROUND);
                        assert_eq!(base.pixel(1, 1), white.pixel(1, 1));
                        assert_eq!(base.pixel(-1, 1), None);
                        assert_eq!(base.ppm(), white.ppm());
                        assert_eq!(base.scaled(2), white.scaled(2));
                        assert_eq!(replay(base.clone(), &commands), expected);
                    } else {
                        assert!(commands.is_empty());
                        assert_eq!(base, expected);
                    }
                    shown += 1;
                    Ok((base, commands))
                },
            )
            .unwrap();
        }
        assert_eq!(shown, 2);
    }
}

#[test]
fn seeded_hardware_retries_a_mixed_frame_without_losing_the_old_batch() {
    let mut host = boot(BOXES);
    let mut animation = Animation::new(|host, at, effects| {
        if !at.is_zero() {
            let root = host.snapshot().roots()[0];
            effects.insert(
                root,
                Effect {
                    background: Some(0x10558880),
                    ..Effect::default()
                },
            );
        }
        Ok(Some(at + Duration::from_millis(1)))
    });
    let (mut batch, mut spare) = (Vec::new(), Vec::new());
    for attempt in 0..=2 {
        let result = exact_windows::dispatch_composed(
            &mut host,
            Input::Tick,
            &mut spare,
            &mut batch,
            Some((&mut animation, Duration::from_millis(attempt))),
            |base, commands| {
                if attempt == 0 {
                    assert!(base.pixels.is_empty());
                    assert_eq!(commands.len(), 3);
                } else {
                    assert!(commands.is_empty());
                    assert_eq!(base.pixels.len(), 64 * 64);
                    if attempt == 1 {
                        return Err("failed upload".to_string());
                    }
                }
                Ok((base, commands))
            },
        );
        assert_eq!(result.is_err(), attempt == 1);
        assert_eq!(batch.len(), if attempt == 2 { 0 } else { 3 });
        let shown = host.presented().unwrap();
        assert_eq!(shown.frame.pixels.is_empty(), attempt != 2);
    }
}

#[path = "../src/offsets.rs"]
mod offsets;

#[test]
fn seeded_dense_offsets_borrow_only_unbroken_runs() {
    let mut map = std::collections::HashMap::new();
    let top = u32::MAX;
    for (ids, dense) in [
        ([17, 18, 19], true),
        ([top - 2, top - 1, top], true),
        ([17, 19, 20], false),
        ([17, 19, 18], false),
        ([17, 17, 19], false),
        ([top, 0, 1], false),
    ] {
        if dense {
            map = std::collections::HashMap::new();
        }
        let rows = [(ids[0], -1, 7), (ids[1], 0, 4), (ids[2], 9, -3)];
        map.clear();
        let effects = offsets::Effects::rows(&rows, &mut map);
        for id in [0, 1, 16, 17, 18, 19, 20, top - 2, top - 1, top] {
            let effect = effects.get(id);
            let expected = rows
                .iter()
                .rev()
                .find(|r| r.0 == id)
                .map_or((0, 0), |r| (r.1, r.2));
            assert_eq!((effect.dx, effect.dy), expected, "{ids:?} at {id}");
            assert_eq!(effect.background, None);
        }
        assert_eq!(map.capacity() == 0, dense);
    }
}

#[test]
fn seeded_static_scroll_reuses_only_clipped_rows_and_keeps_every_target() {
    let source = r##"component App
  state picked = -1
  action choose(n: number)
    picked = n
  view
    list listStyle="none" width=61 height=53
      for n in range(250) key=n
        button height=20 width=61 appearance="none" display="flex" flex-shrink=0 press=choose(n) background-color=(picked == n ? "#bb5511" : "#123456")
          text `A ${n}`
"##;
    let mut host = boot(source);
    let mut batch = Vec::new();
    let mut picked = false;
    for input in [
        Input::Expose,
        Input::Wheel(10, 10, 3127.),
        Input::Wheel(10, 10, -73.),
        Input::Down(12, 8),
        Input::Up(12, 8),
        Input::Wheel(10, 10, 15.),
        Input::Wheel(10, 10, -5000.),
    ] {
        let wheel = matches!(input, Input::Wheel(..));
        exact_windows::dispatch_composed(
            &mut host,
            input,
            &mut Vec::new(),
            &mut batch,
            None,
            |base, commands| Ok((base, commands)),
        )
        .unwrap();
        let shown = host.presented().unwrap();
        let reference = host.stage();
        assert_eq!(shown.controls, reference.controls);
        assert_eq!(shown.scrollers, reference.scrollers);
        assert_eq!(shown.controls.len(), 250);
        assert_eq!(replay(shown.frame.clone(), &batch), reference.frame);
        picked |= reference.frame.pixels.contains(&0xffbb5511);
        if wheel {
            assert!(shown.visited < 80, "visited {} nodes", shown.visited);
        }
    }
    assert!(picked);
}

#[test]
fn seeded_static_scroll_preserves_overflow_and_falls_back_with_nested_boxes() {
    let source = r##"component App
  state seen = false
  action choose
    seen = true
  view
    list listStyle="none" width=63 height=52
      for n in range(90) key=n
        button height=20 width=60 appearance="none" display="flex" flex-shrink=0 press=choose
          text "a b c d e f g h" width=20 height=10 color="#778899"
"##;
    let nested = source.replace(
        "text \"a b c d e f g h\"",
        "box width=32\n            text \"nested\"",
    );
    for (app, eligible) in [(source, true), (&nested, false)] {
        let mut host = boot(app);
        let mut batch = Vec::new();
        for input in [
            Input::Expose,
            Input::Wheel(8, 8, 444.),
            Input::Wheel(8, 8, -25.),
            Input::Size(60, 53),
        ] {
            exact_windows::dispatch_composed(
                &mut host,
                input,
                &mut Vec::new(),
                &mut batch,
                None,
                |base, commands| Ok((base, commands)),
            )
            .unwrap();
            let shown = host.presented().unwrap();
            let reference = host.stage();
            assert_eq!(shown.controls, reference.controls);
            assert_eq!(shown.scrollers, reference.scrollers);
            assert_eq!(replay(shown.frame.clone(), &batch), reference.frame);
            if shown.scrollers[0].offset > 0. && shown.frame.width == 64 {
                assert_eq!(shown.visited < reference.visited, eligible);
            }
        }
    }
}

#[test]
fn seeded_clipped_rows_only_reuse_a_successful_static_presentation() {
    let mut host = boot(
        r##"component App
  state picked = -1
  action choose(n: number)
    picked = n
  view
    list listStyle="none" width=58 height=53
      for n in range(120) key=n
        button height=21 width=55 appearance="none" display="flex" flex-shrink=0 press=choose(n) background-color="#123456"
          text `row ${n}`
"##,
    );
    let mut batch = Vec::new();
    let mut spare = Vec::new();
    exact_windows::dispatch_composed(
        &mut host,
        Input::Expose,
        &mut spare,
        &mut batch,
        None,
        |f, q| Ok((f, q)),
    )
    .unwrap();
    let initial = host.presented().unwrap().controls.clone();
    let failure = exact_windows::dispatch_composed(
        &mut host,
        Input::Wheel(10, 10, 800.),
        &mut spare,
        &mut batch,
        None,
        |_, _| Err("presentation refused".into()),
    );
    assert_eq!(failure.unwrap_err(), "presentation refused");
    assert_eq!(host.presented().unwrap().controls, initial);
    exact_windows::dispatch_composed(
        &mut host,
        Input::Expose,
        &mut spare,
        &mut batch,
        None,
        |f, q| Ok((f, q)),
    )
    .unwrap();
    let reference = host.stage();
    assert_eq!(host.presented().unwrap().controls, reference.controls);
    let first = initial[0].node;
    let moved = host.stage_layers::<true>(Vec::new(), &mut Vec::new(), |id| {
        let mut e = exact_windows::Effect::default();
        if id == first {
            e.dy = 800;
        }
        e
    });
    assert_eq!(moved.visited, reference.visited);
    assert_eq!(moved.controls[0].rect, initial[0].rect);
    assert_ne!(moved.controls[0].rect, reference.controls[0].rect);
}

#[test]
fn seeded_scale_retry_keeps_the_commands_and_retires_the_old_click() {
    let plan = contract::compile(BUTTON).unwrap();
    let mut window = exact_windows::Display::boot(plan, (64, 64), 96).unwrap();
    let mut frames = Vec::new();
    let mut show = |frame: Frame, batch: Vec<Quad>, pixels| {
        assert!(frame.pixels.is_empty());
        assert_eq!((frame.width, frame.height), (64, 64));
        assert!(!batch.is_empty());
        frames.push(pixels);
        if frames.len() == 2 {
            return Err("lost surface".into());
        }
        Ok((frame, batch))
    };
    let targets = window.targets();
    let mut send = |window: &mut exact_windows::Display, input| {
        window.composed(targets.capture(input), None, &mut show)
    };
    send(&mut window, Input::Tick).unwrap();
    let click = || [Input::Down(9, 18), Input::Up(9, 18)].map(|input| targets.capture(input));
    let before = click();
    let lost = send(&mut window, Input::Resize((96, 96), 144));
    assert_eq!(lost.unwrap_err(), "lost surface");
    send(&mut window, Input::Tick).unwrap();
    send(&mut window, Input::Expose).unwrap();
    assert_eq!(frames, [(64, 64), (96, 96), (96, 96), (96, 96)]);
    for (messages, expected) in [(before, 2), (click(), 22)] {
        for message in messages {
            window
                .composed(message, None, |f, q, _| Ok((f, q)))
                .unwrap();
        }
        assert_eq!(
            window.host.presented().unwrap().controls[0].rect.x,
            expected
        );
    }
}
