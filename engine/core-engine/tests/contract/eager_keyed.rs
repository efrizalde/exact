use super::{host, received, sample, Engine, Event, Snapshot, Verdict, VIEWPORT};

#[test]
fn zero_list_radius_tracks_paint_without_changing_scroll_extent() {
    use exact_engine_api::{Cause, ScrollMotion};
    for background in ["", r#"background-color="light-dark(#eef2f6, #224466)""#] {
        let source = format!(
            r#"component App:
  state rounded = false
  action toggle:
    rounded = !rounded
  view:
    column:
      list listStyle="none" height=48 overflow-y="auto" {background} border-radius=(rounded ? "8px" : "0%"):
        for i in range(4) key=i:
          view height=24
      button "Toggle" press=toggle
"#
        );
        let plan = contract::compile(&source).unwrap();
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        let mut check = |engine: &mut exact_core_engine::CoreEngine, width, radius| {
            let ack = received(engine, &mut scene);
            assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
            let root = scene.item(scene.tables().roots[0]).unwrap();
            let list = root.children[0];
            let frame = &scene.item(list).unwrap().node;
            assert_eq!((frame.width, frame.height), (width, 48.));
            let corners = scene.row::<exact_scene::Paint>(list).map(|(paint, _)| {
                [
                    (paint.top_left_x, paint.top_left_y),
                    (paint.top_right_x, paint.top_right_y),
                    (paint.bottom_right_x, paint.bottom_right_y),
                    (paint.bottom_left_x, paint.bottom_left_y),
                ]
            });
            let drawn = !background.is_empty() || radius != 0.;
            assert_eq!(corners, drawn.then_some([(radius, radius); 4]));
            let end = Event::Scroll {
                node: list,
                motion: ScrollMotion::End,
                position: None,
            };
            assert_eq!(engine.post(end), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            let Cause::Event(Event::Scroll {
                position: Some(pos),
                ..
            }) = engine.turns(0).last().unwrap().cause
            else {
                panic!("missing scroll position");
            };
            assert_eq!((pos.offset, pos.maximum), (48., 48.));
            root.children[1]
        };
        check(&mut engine, VIEWPORT.width, 0.);
        assert_eq!(engine.resize(sample(237.)), Verdict::Accepted);
        let node = check(&mut engine, 237., 0.);
        for radius in [8., 0.] {
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            check(&mut engine, 237., radius);
        }
    }
}

#[test]
fn eager_keyed_width_preserves_the_scroll_range_after_row_changes() {
    let source = r#"component App:
  state count = 3
  action toggle:
    count = (count == 3 ? 2 : 3)
  view:
    row:
      list listStyle="none" height=40 overflow-y="auto":
        for i in range(count) key=i:
          view min-width=120 height=24
      button "Toggle" press=toggle
"#;
    check_eager_rows(source, false);
    check_eager_rows(&source.replace("height=40", "height=40 width=0"), true);
    check_eager_rows(
        &source.replace("height=24", "height=24 width=0 max-width=0"),
        false,
    );
}

fn check_eager_rows(source: &str, zero_width: bool) {
    use exact_engine_api::{Cause, ScrollMotion};
    let plan = contract::compile(source).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(sample(64.))).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut button = None;
    for (count, maximum) in [(3, 32.), (2, 8.), (3, 32.)] {
        if let Some(node) = button {
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        button = Some(root.children[1]);
        let list = scene.item(root.children[0]).unwrap();
        if zero_width {
            assert_eq!(list.node.width, 0.);
        }
        assert_eq!(list.children.len(), count);
        let mut height = 0.;
        for &id in &list.children {
            let row = &scene.item(id).unwrap().node;
            assert!(row.width >= 120.);
            assert_eq!(row.height, 24.);
            assert_eq!(row.y, height);
            height += row.height;
        }
        assert_eq!(f64::from(height - list.node.height), maximum);
        let end = Event::Scroll {
            node: list.node.node,
            motion: ScrollMotion::End,
            position: None,
        };
        assert_eq!(engine.post(end), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let Cause::Event(Event::Scroll {
            position: Some(pos),
            ..
        }) = engine.turns(0).last().unwrap().cause
        else {
            panic!("missing scroll position");
        };
        assert_eq!((pos.offset, pos.maximum), (maximum, maximum));
    }
}

#[test]
fn horizontal_cards_follow_the_strip_after_resize() {
    use exact_engine_api::{Cause, ScrollMotion, Viewport};
    use exact_kernel_style::style::metrics::Column;
    let source = r#"component App:
  view:
    column width="100%" height="100%":
      list class=StripRow gap=8:
        for i in range(12) key=i:
          view height="100%" aspect-ratio=1.4 flex-shrink=0 position="relative":
            view position="absolute" inset=0 width="100%" height="100%"
style StripRow:
  display="flex"
  width="100%"
  height="max(140px, 20cqh)"
  overflow-x="scroll"
  overflow-y="hidden"
  padding-left=28
  padding-right=14
  box-sizing="border-box"
  scrollbar-width="none"
"#;
    let nested = source.replace(
        "          view height=\"100%\" aspect-ratio=1.4 flex-shrink=0 position=\"relative\":\n            view",
        r#"          view height="100%" display="flex" flex-shrink=0:
            view display="flex" flex-direction="column" height="100%" aspect-ratio="1.4" flex-shrink=0 position="relative":
              view"#,
    );
    let scaled = source.replace("aspect-ratio=1.4", r#"aspect-ratio="17.500182 / 12.50013""#);
    // This spelling checks the exact quotient in LLP 1186 §1.2.
    // The browser probe collapses these tiny components to zero width.
    let tiny = source.replace(
        "aspect-ratio=1.4",
        r#"aspect-ratio="0.00000014 / 0.0000001""#,
    );
    for (source, wrapped) in [
        (tiny.as_str(), false),
        (source, false),
        (nested.as_str(), true),
        (scaled.as_str(), false),
    ] {
        let plan = contract::compile(source).unwrap();
        for column in [Column::Ios, Column::Mac, Column::Web] {
            let mut inputs = host(VIEWPORT);
            inputs.column = column;
            let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, inputs).unwrap();
            engine.open("/").unwrap();
            let mut scene = Snapshot::default();
            let mut apple = exact_apple_session::Held::default();
            // Reference 1.4 border boxes before scrolling, including a nonintegral
            // container height and a return to the original viewport.
            for (height, card_height, card_width) in [
                (640., 140., 196.),
                (900., 180., 252.),
                (843.75, 168.75, 236.25),
                (701.25, 140.25, 196.34375),
                (843.141, 168.625, 236.0625),
                (640., 140., 196.),
            ] {
                if !scene.tables().roots.is_empty() {
                    assert_eq!(
                        engine.resize(Viewport { height, ..VIEWPORT }),
                        Verdict::Accepted
                    );
                }
                let revision = engine.take_revision().unwrap().unwrap();
                scene.apply(&revision).unwrap();
                let ack = super::receipt(revision.header);
                let raw = std::ptr::addr_of_mut!(apple).cast();
                // Both Apple hosts install this same revision and read its document extent.
                assert!(unsafe {
                    exact_apple_session::exact_snapshot_apply(
                        raw,
                        std::ptr::addr_of!(revision).cast(),
                    )
                });
                assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
                let root = scene.item(scene.tables().roots[0]).unwrap();
                let strip = scene.item(root.children[0]).unwrap();
                assert_eq!(
                    (strip.node.width, strip.node.height),
                    (VIEWPORT.width, card_height)
                );
                assert_eq!(strip.children.len(), 12);
                let mut x = 28.;
                for &id in &strip.children {
                    let card = scene.item(id).unwrap();
                    let inner = if wrapped {
                        let inner = scene.item(card.children[0]).unwrap();
                        assert_eq!(
                            (inner.node.width, inner.node.height),
                            (card_width, card_height)
                        );
                        inner
                    } else {
                        card
                    };
                    let photo = &scene.item(inner.children[0]).unwrap().node;
                    assert_eq!((card.node.x, card.node.y), (x, 0.));
                    assert_eq!(
                        (card.node.width, card.node.height),
                        (card_width, card_height)
                    );
                    assert_eq!(
                        (photo.x, photo.y, photo.width, photo.height),
                        (0., 0., card_width, card_height)
                    );
                    x += card_width + 8.;
                }
                let maximum = f64::from(x - 8. + 14. - VIEWPORT.width);
                let end = Event::Scroll {
                    node: strip.node.node,
                    motion: ScrollMotion::End,
                    position: None,
                };
                assert_eq!(engine.post(end), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
                let Cause::Event(Event::Scroll {
                    position: Some(pos),
                    ..
                }) = engine.turns(0).last().unwrap().cause
                else {
                    panic!("missing scroll position")
                };
                assert_eq!((pos.offset, pos.maximum), (maximum, maximum));
                let (mut width, mut height) = (0., 0.);
                unsafe {
                    exact_apple_session::exact_snapshot_scroll_extent(
                        raw,
                        strip.node.node,
                        &mut width,
                        &mut height,
                    )
                };
                assert_eq!(
                    (f64::from(width - strip.node.width), height),
                    (maximum, card_height)
                );
            }
        }
    }
}

#[test]
fn horizontal_padding_refreshes_the_document_without_moving_cards() {
    let plan = contract::compile(r#"component App:
  state padded = false
  action toggle:
    padded = !padded
  view:
    column:
      list display="flex" height=140 width=280 overflow-x="scroll" overflow-y="hidden" padding-right=(padded ? 14 : 0) box-sizing="border-box":
        for i in range(3) key=i:
          view height="100%" aspect-ratio=(padded ? "17.500182 / 12.50013" : "0.00000014 / 0.0000001") flex-shrink=0
      button "Toggle" press=toggle
"#).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut previous = vec![];
    for padding in [0., 14., 0.] {
        let rev = engine.take_revision().unwrap().unwrap();
        scene.apply(&rev).unwrap();
        assert_eq!(
            engine.acknowledge(super::receipt(rev.header)),
            Verdict::Accepted
        );
        let root = scene.item(scene.tables().roots[0]).unwrap();
        let strip = scene.item(root.children[0]).unwrap();
        let id = strip.node.node;
        let frames: Vec<_> = strip
            .children
            .iter()
            .map(|&n| scene.item(n).unwrap().node)
            .collect();
        if !previous.is_empty() {
            assert_eq!(frames, previous);
        }
        previous = frames;
        assert!(rev
            .scroll_extents
            .iter()
            .any(|e| e.node == id && e.width == 588. + padding && e.height == 0.));
        assert_eq!(
            engine.post(Event::Press {
                node: root.children[1]
            }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
    }
}

#[test]
fn native_document_reverts_to_short_content_when_overflow_ends() {
    let plan = contract::compile(
        r#"component App:
  state tall = false
  action toggle:
    tall = !tall
  view:
    column:
      scroll height=100 width=200 padding-bottom=12 box-sizing="border-box":
        column height=(tall ? 180 : 50) width=200
      button "Toggle" press=toggle
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut apple = exact_apple_session::Held::default();
    let raw = std::ptr::addr_of_mut!(apple).cast();
    for expected in [50., 192., 50., 192.] {
        let revision = engine.take_revision().unwrap().unwrap();
        scene.apply(&revision).unwrap();
        assert!(unsafe {
            exact_apple_session::exact_snapshot_apply(raw, std::ptr::addr_of!(revision).cast())
        });
        assert_eq!(
            engine.acknowledge(super::receipt(revision.header)),
            Verdict::Accepted
        );
        let root = scene.item(scene.tables().roots[0]).unwrap();
        let (mut width, mut height) = (0., 0.);
        unsafe {
            exact_apple_session::exact_snapshot_scroll_extent(
                raw,
                root.children[0],
                &mut width,
                &mut height,
            )
        };
        assert_eq!((width, height), (200., expected));
        assert_eq!(
            engine.post(Event::Press {
                node: root.children[1]
            }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
    }
}

#[test]
fn overflowing_axes_keep_the_other_native_span() {
    for (overflow, child_height, expected_height) in [
        ("scroll", 50., 50.),
        ("scroll", 180., 180.),
        ("hidden", 50., 50.),
        ("hidden", 100.65625, 100.),
        ("clip", 180., 100.),
    ] {
        let source = format!(
            r#"component App:
  state wide = false
  action toggle:
    wide = !wide
  view:
    column:
      scroll display="flex" flex-direction="column" height=100 width=200 overflow-x="scroll" overflow-y="{overflow}":
        view width=(wide ? 300 : 150) height={child_height} flex-shrink=0
      button "Toggle" press=toggle
"#
        );
        let plan = contract::compile(&source).unwrap();
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        let mut apple = exact_apple_session::Held::default();
        let raw = std::ptr::addr_of_mut!(apple).cast();
        for expected_width in [150., 300., 150.] {
            let revision = engine.take_revision().unwrap().unwrap();
            scene.apply(&revision).unwrap();
            assert!(unsafe {
                exact_apple_session::exact_snapshot_apply(raw, std::ptr::addr_of!(revision).cast())
            });
            assert_eq!(
                engine.acknowledge(super::receipt(revision.header)),
                Verdict::Accepted
            );
            let root = scene.item(scene.tables().roots[0]).unwrap();
            let id = root.children[0];
            let (mut width, mut height) = (0., 0.);
            unsafe {
                exact_apple_session::exact_snapshot_scroll_extent(raw, id, &mut width, &mut height)
            };
            assert_eq!((width, height), (expected_width, expected_height));
            if child_height == 50. {
                let adjusted_vertical_insets = 30.;
                assert_eq!((height + adjusted_vertical_insets - 100.).max(0.), 0.);
            }
            assert_eq!(
                engine.post(Event::Press {
                    node: root.children[1]
                }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
        }
    }
}

#[test]
fn grouped_symbols_track_the_session_body_and_row_font() {
    use exact_core_engine::CoreEngine;
    use exact_engine_api::{Answered, Question, Viewport};
    use exact_kernel_style::style::metrics::Column;
    let source = r#"component App:
  view:
    column width="100%" height="100%":
      list listStyle="inset-grouped" flex=1 min-height=0:
        section:
          link href="/landmarks" display="flex" align-items="center" gap=12 min-height=52 testId="row":
            image "symbol:sf/building.columns" testId="leading"
            text "Landmarks" testId="title"
            image "symbol:forward-chevron" testId="trailing"
"#;
    let plan = contract::compile(source).unwrap();
    let generated = exact_core_link::emit_images(&plan).unwrap();
    assert!(generated.contains("named: Some(exact_core::style_ir::named::WITH_LENGTHS)"));
    let mut links = exact_core_link::dynamic_images(Column::Ios);
    let mut styles = *links.styles.unwrap();
    styles.named = Some(exact_core_plan::NAMED_STYLES);
    links.styles = Some(Box::leak(Box::new(styles)));
    assert_eq!(
        links
            .admit(&plan)
            .unwrap()
            .missing
            .get("style.named-unlinked"),
        Some(&3)
    );

    let custom = source
        .replace(
            "testId=\"leading\"",
            "width=48 margin-right=14 testId=\"leading\"",
        )
        .replace("testId=\"trailing\"", "font-size=20 testId=\"trailing\"");
    // Isolate fixed Mac metrics from the separate window-dependent card fill.
    let clear = source.replace("section:", r#"section background-color="transparent":"#);
    for (column, markup, override_sizes) in [
        (Column::Ios, source, false),
        (Column::Web, source, false),
        (Column::Mac, clear.as_str(), false),
        (Column::Web, custom.as_str(), true),
    ] {
        let plan = contract::compile(markup).unwrap();
        let mut inputs = host(Viewport {
            font: 17.,
            ..VIEWPORT
        });
        inputs.column = column;
        let mut engine =
            CoreEngine::selected(&plan, 1, inputs, exact_core_link::dynamic_images(column))
                .unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        for font in [17., 13., 18., 19., 21., 33., 40., 53., 60., 17.] {
            if !scene.tables().roots.is_empty() {
                assert_eq!(
                    engine.resize(Viewport { font, ..VIEWPORT }),
                    Verdict::Accepted
                );
            }
            let ack = received(&mut engine, &mut scene);
            assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
            let [lead, title, trail] = ["leading", "title", "trailing"].map(|s| {
                let Answered::Node(Some(id)) =
                    engine.sync(Question::Find { test_id: s.into() }).unwrap()
                else {
                    panic!("{s}")
                };
                #[cfg(exact_typography)]
                if s == "title" && !override_sizes {
                    let style = scene.row::<exact_scene::TextStyle>(id).unwrap().0;
                    assert_eq!(style.hyphens, exact_schema::Hyphens::Auto as u32);
                }
                scene.item(id).unwrap().node
            });
            let points = |n: f32| (n * 64.).trunc() / 64.;
            let ramp = |name: &str| {
                let (_, sizes) = exact_schema::LENGTH_RAMPS
                    .iter()
                    .find(|(n, _)| *n == name)
                    .unwrap();
                points(exact_schema::metrics::ramp(sizes, font))
            };
            let chevron = points(0.82 * if override_sizes { 20. } else { font });
            let expected = if column == Column::Mac {
                [16., 16., 2., 9., 11.]
            } else {
                [
                    if override_sizes {
                        48.
                    } else {
                        ramp("list-symbol-width")
                    },
                    ramp("list-symbol-height"),
                    if override_sizes {
                        14.
                    } else {
                        ramp("list-symbol-gap")
                    },
                    chevron,
                    chevron,
                ]
            };
            assert_eq!(
                [
                    lead.width,
                    lead.height,
                    title.x - lead.x - lead.width - 12.,
                    trail.width,
                    trail.height
                ],
                expected,
                "{column:?}, body {font}, custom {override_sizes}"
            );
        }
    }
}

#[test]
fn rem_corners_follow_the_body_below_a_fixed_font() {
    let plan = contract::compile(
        r#"component App:
  state wide = false
  action resize:
    setRootFontSize("150%")
  action toggle:
    wide = !wide
  view:
    column font-size=10:
      view width=160 height=60 border-radius="1rem"
      view width=160 height=60 border-top-left-radius=(wide ? "1.5rem" : "0.5rem") border-top-right-radius="1em" border-bottom-right-radius="10%" border-bottom-left-radius=6
      button "Resize" press=resize
      button "Toggle" press=toggle
      for i in [1, 2] key=i:
        if wide || i == 1:
          view width=160 height=60 border-radius="0.25rem"
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut check = |engine: &mut exact_core_engine::CoreEngine, body, multiple| {
        let ack = received(engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let nodes = &scene.item(scene.tables().roots[0]).unwrap().children;
        let corners = |node| {
            let p = scene.row::<exact_scene::Paint>(node).unwrap().0;
            [
                [p.top_left_x, p.top_left_y],
                [p.top_right_x, p.top_right_y],
                [p.bottom_right_x, p.bottom_right_y],
                [p.bottom_left_x, p.bottom_left_y],
            ]
        };
        assert_eq!(corners(nodes[0]), [[body; 2]; 4]);
        assert_eq!(
            corners(nodes[1]),
            [[body * multiple; 2], [10.; 2], [16., 6.], [6.; 2]]
        );
        assert_eq!(nodes.len(), if multiple == 0.5 { 5 } else { 6 });
        for &node in &nodes[4..] {
            assert_eq!(corners(node), [[body / 4.; 2]; 4]);
        }
        [nodes[2], nodes[3]]
    };
    let [resize, toggle] = check(&mut engine, 16., 0.5);
    assert_eq!(engine.post(Event::Press { node: resize }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    check(&mut engine, 24., 0.5);
    assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    check(&mut engine, 24., 1.5);
    assert_eq!(
        engine.resize(super::Viewport {
            font: 20.,
            ..VIEWPORT
        }),
        Verdict::Accepted
    );
    check(&mut engine, 30., 1.5);
    assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    check(&mut engine, 30., 0.5);
    assert_eq!(engine.resize(VIEWPORT), Verdict::Accepted);
    check(&mut engine, 24., 0.5);
}

#[test]
fn vertical_feed_cannot_pan_sideways_but_its_carousel_can() {
    let plan = contract::compile(
        r#"component App:
  view:
    scroll height=300 width=200 overflow-x="hidden":
      view width=310 height=450 flex-shrink=0
      scroll width=200 height=100 overflow-x="scroll" overflow-y="hidden" flex-shrink=0:
        view width=360 height=100 flex-shrink=0 position="relative":
          view position="absolute" top=99.65625 height=1 width=1
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let revision = engine.take_revision().unwrap().unwrap();
    scene.apply(&revision).unwrap();
    let mut apple = exact_apple_session::Held::default();
    let raw = std::ptr::addr_of_mut!(apple).cast();
    assert!(unsafe {
        exact_apple_session::exact_snapshot_apply(raw, std::ptr::addr_of!(revision).cast())
    });
    let root = scene.item(scene.tables().roots[0]).unwrap();
    let extent = |id| {
        let (mut width, mut height) = (0., 0.);
        unsafe {
            exact_apple_session::exact_snapshot_scroll_extent(raw, id, &mut width, &mut height)
        };
        (width, height)
    };
    assert_eq!(extent(scene.tables().roots[0]), (200., 550.));
    assert_eq!(extent(root.children[1]), (360., 100.));
}

#[test]
fn mounted_rows_follow_an_authored_length_ramp() {
    let plan = contract::compile(
        r#"component App:
  view:
    column:
      for i in range(2) key=i:
        row column-gap="-exact-accessibility-stack-gap" flex-wrap="wrap" width=100:
          view width=20 height=10
          view width=20 height=10 testId=`item${i}`
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for (font, x) in [(16., 28.), (28., 0.), (16., 28.)] {
        if !scene.tables().roots.is_empty() {
            let viewport = exact_engine_api::Viewport { font, ..VIEWPORT };
            assert_eq!(engine.resize(viewport), Verdict::Accepted);
        }
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        for name in ["item0", "item1"] {
            let id = super::find(&mut engine, name).unwrap();
            assert_eq!(scene.item(id).unwrap().node.x, x, "{name} at {font}");
        }
    }
    let links = exact_core_link::emit(&plan).unwrap();
    assert!(links.contains("named::LENGTHS_ONLY"));
}
