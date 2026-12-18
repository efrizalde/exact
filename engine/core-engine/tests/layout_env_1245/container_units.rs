use super::*;

const APP: &str = r#"
routes nav
  home "/"
    detail "/detail" modal detents="large"
component App
  state pull = 0
  action stretch
    pull = 24
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            column width="50cqw" height="50cqh" testId="library"
        else
          column navigationKey=`${e.id}` position="absolute" inset=0 testId="detail"
            scroll height=210 width=240
              column width=200
                column width="calc(100% - 10cqw)" height=`calc(50cqh - env(safe-area-inset-top) / 2 + ${pull}px)` testId="hero"
                column width="25cqi" height="25cqb" testId="relative"
                column width="10cqmin" height="10cqmax" testId="extremes"
                column width="25vw" height="25vh" testId="screen"
                button testId="stretch" press=stretch "Pull"
"#;

#[test]
fn photo_uses_the_allocated_pane_across_a_scroll_boundary() {
    let plan = compile(APP);
    let mut sample = sample_at(800., 900.);
    sample.safe_area.top = 62.;
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/detail").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    engine.resize_with_sample(sample);
    sync_snapshot(&mut engine, &mut scene);
    let detail = mounted(&mut engine, &scene, "detail");
    let group = scene
        .entries()
        .into_iter()
        .find(|(e, _)| e.node == detail.node)
        .unwrap()
        .0
        .modal_group;
    let check = |engine: &mut CoreEngine, scene: &Snapshot, w: f32, h: f32, pull: f32| {
        for (id, width, height) in [
            ("library", 400., 450.),
            ("hero", 200. - w / 10., h / 2. - 31. + pull),
            ("relative", w / 4., h / 4.),
            ("extremes", w.min(h) / 10., w.max(h) / 10.),
            ("screen", 200., 225.),
        ] {
            let (_, _, actual_w, actual_h) = node_frame(engine, scene, id);
            assert_eq!((actual_w, actual_h), (width, height), "{id}");
        }
    };
    engine.set_modal_container_bounds(group, 440., 560.);
    sync_snapshot(&mut engine, &mut scene);
    check(&mut engine, &scene, 440., 560., 0.);
    let node = node_id(&mut engine, "stretch");
    engine.post(exact_engine_api::Event::Press { node });
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    for (top, cover, width, height, w, h) in [
        (106., 0, 390., 840., 360., 700.),
        (46., 0, 390., 840., 360., 760.),
        (46., 1, 660., 380., 660., 380.),
    ] {
        let report = OwnerSample {
            width,
            height,
            cover,
            safe_area: SafeAreaInsets {
                top,
                right: 10.,
                bottom: 34.,
                left: 20.,
            },
        };
        assert_eq!(engine.update_owner(detail, Some(report)), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        check(&mut engine, &scene, w, h, 24.);
        assert_eq!(engine.update_owner(detail, Some(report)), Verdict::Idle);
    }
    let report = OwnerSample {
        width: 390.,
        height: 840.,
        cover: 0,
        safe_area: SafeAreaInsets {
            top: 106.,
            right: 10.,
            bottom: 34.,
            left: 20.,
        },
    };
    for (keys, content) in [(284., 450.), (0., 700.)] {
        assert_eq!(
            engine.update_owner_with_keyboard(detail, Some(report), keys),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        check(&mut engine, &scene, 360., content, 24.);
    }
    assert_eq!(engine.update_owner(detail, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    check(&mut engine, &scene, 440., 560., 24.);
}

#[test]
fn fitted_height_looks_past_the_sheet_but_width_is_fixed() {
    let plan = compile(&APP.replace("detents=\"large\"", "detents=\"fit-content,large\""));
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(800., 900.).viewport())).unwrap();
    engine.open("/detail").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let detail = mounted(&mut engine, &scene, "detail");
    for height in [650., 310.] {
        let report = OwnerSample {
            width: 400.,
            height,
            cover: 0,
            safe_area: SafeAreaInsets::default(),
        };
        assert_eq!(
            engine.update_owner(detail, Some(report)),
            if height == 650. {
                Verdict::Accepted
            } else {
                Verdict::Idle
            }
        );
        sync_snapshot(&mut engine, &mut scene);
        let (_, _, w, h) = node_frame(&mut engine, &scene, "relative");
        assert_eq!((w, h), (100., 225.));
    }
}

#[test]
fn the_projected_split_supplies_the_inline_axis_before_a_host_report() {
    let plan = compile(SPLIT);
    let wide = sample_at(900., 680.);
    let mut engine = CoreEngine::new(&plan, 1, host(wide.viewport())).unwrap();
    engine.open("/item").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    for (sample, widths) in [
        (wide, [160., 290.]),
        (sample_at(402., 874.), [201., 201.]),
        (duo_poses().0, [228., 227.5]),
        (wide, [160., 290.]),
    ] {
        engine.resize_with_sample(sample);
        sync_snapshot(&mut engine, &mut scene);
        for (id, width) in ["list-photo", "detail-photo"].into_iter().zip(widths) {
            assert_eq!(node_frame(&mut engine, &scene, id).2, width, "{id}");
        }
    }
}

const SPLIT: &str = r#"
routes nav:
  home "/" split:
    item "/item"
component App:
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` position="absolute" inset=0:
            column width="50cqw" height=10 testId="list-photo"
        if e.name == "item":
          column testId="detail" navigationKey=`${e.id}` position="absolute" inset=0:
            column width="50cqw" height=10 testId="detail-photo"
"#;

#[test]
fn compact_split_reads_a_constrained_outlet_until_the_host_takes_over() {
    for width in ["600", "\"50%\"", "\"100%\" max-width=600"] {
        let source = SPLIT
            .replace("split:", "split width=320 minWidth=1400:")
            .replace(
                "width=\"100%\" height=\"100%\"",
                &format!("width={width} height=550 position=\"relative\""),
            );
        let plan = compile(&source);
        let mut engine =
            CoreEngine::new(&plan, 1, host(sample_at(1200., 800.).viewport())).unwrap();
        engine.open("/item").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let photo = mounted(&mut engine, &scene, "detail-photo");
        assert_eq!(node_frame(&mut engine, &scene, "detail-photo").2, 300.);
        let detail = mounted(&mut engine, &scene, "detail");
        let report = OwnerSample {
            width: 440.,
            height: 480.,
            safe_area: SafeAreaInsets::default(),
            cover: 0,
        };
        for (allocation, width) in [(Some(report), 220.), (None, 300.)] {
            assert_eq!(engine.update_owner(detail, allocation), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(node_frame(&mut engine, &scene, "detail-photo").2, width);
            assert_eq!(
                mounted(&mut engine, &scene, "detail-photo").node,
                photo.node
            );
        }
        for (viewport, expected) in [(800., 200.), (1., 0.25), (1200., 300.)] {
            assert!(matches!(
                engine.resize_with_sample(sample_at(viewport, 800.)),
                Verdict::Accepted | Verdict::Idle
            ));
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(
                node_frame(&mut engine, &scene, "detail-photo").2,
                match width {
                    "600" => 300.,
                    "\"50%\"" => expected,
                    _ => viewport.min(600.) / 2.,
                },
                "outlet {width}, viewport {viewport}"
            );
        }
    }
}

#[test]
fn zero_width_is_a_fixed_axis_and_reopening_uses_the_same_reader() {
    let photo_row = r#"            column width="50cqw" height=10 testId="detail-photo""#;
    let src = SPLIT
        .replace("split:", "split width=320 minWidth=1400:")
        .replace(
            "component App:",
            "component App:\n  state collapsed = false\n  action toggle:\n    collapsed = !collapsed",
        )
        .replace(
            r#"width="100%" height="100%""#,
            r#"width=(collapsed ? 0 : 600) height=500 position="relative""#,
        )
        .replace(
            photo_row,
            &format!("{photo_row}\n            button testId=\"toggle\" press=toggle \"Toggle\""),
        );
    let plan = compile(&src);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(800., 800.).viewport())).unwrap();
    engine.open("/item").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let node = node_id(&mut engine, "toggle");
    let photo = mounted(&mut engine, &scene, "detail-photo");
    assert_eq!(node_frame(&mut engine, &scene, "detail-photo").2, 300.);
    for expected in [0., 300.] {
        engine.post(exact_engine_api::Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_frame(&mut engine, &scene, "detail-photo").2, expected);
        let retained = mounted(&mut engine, &scene, "detail-photo");
        assert_eq!(
            (retained.node, retained.generation),
            (photo.node, photo.generation)
        );
    }
}

#[test]
fn an_intrinsic_outlet_cannot_feed_its_photo_back_into_the_next_turn() {
    let plan = compile(
        r#"
routes nav:
  home "/" split width=320 minWidth=1400:
    item "/item"
component App:
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" position="absolute" top=0 left=0 max-width=700 testId="outlet":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          if e.name == "item":
            column width="50cqw" height=10 testId="photo"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(800., 800.).viewport())).unwrap();
    engine.open("/item").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    for height in [801., 802., 803., 800.] {
        engine.resize_with_sample(sample_at(800., height));
        sync_snapshot(&mut engine, &mut scene);
        for id in ["photo", "outlet"] {
            assert_eq!(node_frame(&mut engine, &scene, id).2, 400., "{id}");
        }
    }
}

#[test]
fn scrollbar_width_changes_only_the_native_indicators() {
    use exact_scene::flag::{SCROLLBARHIDDEN, SCROLLBARTHIN};
    let plan = compile(
        r#"
component App
  state hide = false
  action toggle
    hide = !hide
  view
    column
      button testId="toggle" press=toggle "Toggle"
      scroll testId="outer" height=240 scrollbar-width=(hide ? "none" : "auto")
        column testId="hero" height="calc(50cqh - env(safe-area-inset-top) / 2)"
        list testId="inner" height=100 scrollbar-width="thin"
          text "Nested"
      scroll testId="sibling" height=100
        text "Default"
"#,
    );
    let mut sample = sample_at(400., 800.);
    sample.safe_area.top = 62.;
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    engine.resize_with_sample(sample);
    sync_snapshot(&mut engine, &mut scene);
    let node = node_id(&mut engine, "toggle");
    let outer = mounted(&mut engine, &scene, "outer");
    let flags = |scene: &Snapshot, id| scene.item(id).unwrap().node.flags;
    let initial = flags(&scene, outer.node);
    let mask = SCROLLBARHIDDEN | SCROLLBARTHIN;
    assert_eq!(initial & mask, 0);
    assert_ne!(initial & exact_scene::flag::SCROLLS, 0);
    for expected in [SCROLLBARHIDDEN, 0, SCROLLBARHIDDEN, 0] {
        engine.post(exact_engine_api::Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(mounted(&mut engine, &scene, "outer"), outer);
        assert_eq!(flags(&scene, outer.node), initial | expected);
        assert_eq!(
            flags(&scene, node_id(&mut engine, "inner")) & mask,
            SCROLLBARTHIN
        );
        assert_eq!(flags(&scene, node_id(&mut engine, "sibling")) & mask, 0);
        assert_eq!(node_frame(&mut engine, &scene, "hero").3, 369.);
    }
}

#[test]
fn split_readers_and_scroll_ports_use_the_displayed_column() {
    let source = SPLIT.replace("main navigationKey", r#"main viewport-fit="cover" navigationKey"#)
        .replace(r#"column width="50cqw" height=10 testId="detail-photo""#,r#"scroll testId="port" position="absolute" inset=0:
              column height=1200
            column testId="overlay" position="absolute" inset=0 padding-left="var(--exact-safe-area-inset-left)" padding-right="var(--exact-safe-area-inset-right)":
              column height=10 testId="inside""#);
    for rtl in [false, true] {
        let source = if rtl {
            source.replace("main viewport-fit", r#"main direction="rtl" viewport-fit"#)
        } else {
            source.clone()
        };
        let plan = compile(&source);
        let mut wide = sample_at(990., 688.);
        wide.safe_area.left = 31.;
        wide.safe_area.right = 68.;
        let mut compact = sample_at(390., 844.);
        compact.safe_area = wide.safe_area;
        let mut engine = CoreEngine::new(&plan, 1, host(wide.viewport())).unwrap();
        engine.open("/item").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let pane = mounted(&mut engine, &scene, "detail");
        let port = node_id(&mut engine, "port");
        let check = |engine: &mut CoreEngine, scene: &mut Snapshot, x, width, left, right| {
            sync_snapshot(engine, scene);
            let r = node_frame(engine, scene, "detail");
            assert_eq!((r.0, r.2), (x, width), "pane, rtl={rtl}");
            let inside = node_frame(engine, scene, "inside");
            assert_eq!(
                (inside.0, inside.2),
                (left, width - left - right),
                "overlay, rtl={rtl}"
            );
            let band = engine
                .scroll_terms(scene.header.revision, port)
                .unwrap()
                .overlap;
            assert_eq!((band.left, band.right), (left, right), "scroll, rtl={rtl}");
        };
        for sample in [wide, compact, wide] {
            engine.resize_with_sample(sample);
            let (x, w, l, r) = if sample.width == 390. {
                (0., 390., 31., 68.)
            } else if !cfg!(exact_host_appkit) || rtl {
                (0., 670., 31., 0.)
            } else {
                (320., 670., 0., 68.)
            };
            check(&mut engine, &mut scene, x, w, l, r);
        }
        engine.update_owner(
            pane,
            Some(OwnerSample {
                width: 488.,
                height: 412.,
                cover: 1,
                safe_area: SafeAreaInsets {
                    left: 17.,
                    right: 19.,
                    ..Default::default()
                },
            }),
        );
        check(&mut engine, &mut scene, 0., 488., 17., 19.);
        engine.update_owner(pane, None);
        if cfg!(exact_host_appkit) && !rtl {
            check(&mut engine, &mut scene, 320., 670., 0., 68.);
        } else {
            check(&mut engine, &mut scene, 0., 670., 31., 0.);
        }

        let constrained = source.replace(
            r#"width="100%" height="100%""#,
            r#"position="absolute" left=40 width=928 height=600"#,
        );
        let plan = compile(&constrained);
        let mut engine = CoreEngine::new(&plan, 1, host(wide.viewport())).unwrap();
        engine.open("/item").unwrap();
        engine.resize_with_sample(wide);
        let mut scene = Snapshot::default();
        // The outlet already clears the left band and 22 points of the right one.
        if cfg!(exact_host_appkit) && !rtl {
            check(&mut engine, &mut scene, 320., 608., 0., 46.);
        } else {
            check(&mut engine, &mut scene, 0., 608., 0., 0.);
        }
    }
}

#[test]
fn duo_geometry_follows_the_route_while_the_screen_stays_fixed() {
    let plan = compile(
        r#"
routes nav
  home "/"
component App
  view
    main width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="owner"
          column width="50cqw" height="10cqh" testId="box"
          column width="50vw" height="10vh" testId="screen"
"#,
    );
    let window = sample_at(402., 874.);
    let mut engine = CoreEngine::new(&plan, 1, host(window.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let route = mounted(&mut engine, &scene, "owner");
    for (width, half) in [(402., 201.), (300., 150.), (402., 201.)] {
        let report = OwnerSample {
            width,
            height: 874.,
            cover: 0,
            safe_area: SafeAreaInsets {
                top: 62.,
                bottom: 34.,
                ..Default::default()
            },
        };
        assert_eq!(engine.update_owner(route, Some(report)), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        for (id, w, h) in [("box", half, 77.8), ("screen", 201., 87.4)] {
            let (_, _, actual_w, actual_h) = node_frame(&mut engine, &scene, id);
            assert_eq!(actual_w, w, "{id}");
            assert!((actual_h - h).abs() < 1. / 64., "{id}: {actual_h}");
        }
    }
}
