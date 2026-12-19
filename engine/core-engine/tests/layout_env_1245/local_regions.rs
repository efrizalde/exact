use super::*;

fn observed(terms: &str, regions: LayoutRegions) -> [f32; 5] {
    let plan = compile(&format!(
        r#"
routes nav
  home "/"
component App
  view
    main viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${{e.id}}` position="absolute" inset=0 testId="owner"
          scroll testId="port" width="100%" height=220 margin-top=8 box-sizing="border-box" padding-top="calc({terms} + 24px)" padding-left="max(16px, var(--exact-layout-margins-inset-left, 1px))"
            column testId="row" height=500 padding-top="var(--exact-safe-area-corners-inset-top, 12px)"
              column testId="inside" height=4
"#
    ));
    let mut window = sample_at(912., 420.);
    window.regions = LayoutRegions::some([[61., 24., 12., 24.]; 5]);
    let mut engine = CoreEngine::new(&plan, 1, host(window.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(engine.resize_with_sample(window), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    let id = mounted(&mut engine, &scene, "owner");
    let port = node_id(&mut engine, "port");
    let report = OwnerSample {
        width: 640.,
        height: 400.,
        cover: 1,
        safe_area: SafeAreaInsets {
            top: 12.,
            left: 8.,
            ..Default::default()
        },
    };
    let mut update =
        |values| engine.update_controller_regions(id, report, None, [16., 16.], values);
    assert_eq!(update(regions), Verdict::Accepted);
    assert_eq!(update(regions), Verdict::Idle);
    let mut invalid = regions;
    invalid.present = true;
    invalid.edges[0][0] = f32::NAN;
    assert_eq!(update(invalid), Verdict::AppRefused);
    sync_snapshot(&mut engine, &mut scene);
    let row = node_frame(&mut engine, &scene, "row");
    let inside = node_frame(&mut engine, &scene, "inside");
    let credit = engine.scroll_padding(scene.header.revision, port).unwrap();
    assert_eq!(credit.left, 8.);
    let mut shifted = regions;
    shifted.present = true;
    shifted.edges[0][0] = 26.5;
    let verdict = engine.update_controller_regions(id, report, None, [16., 16.], shifted);
    sync_snapshot(&mut engine, &mut scene);
    let next = node_frame(&mut engine, &scene, "row").1;
    assert_eq!(
        verdict,
        if row.1 == next {
            Verdict::Idle
        } else {
            Verdict::Accepted
        },
        "{terms}"
    );
    let result = [row.0, row.1, inside.1, credit.top, next];
    assert_eq!(engine.update_owner(id, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_frame(&mut engine, &scene, "row").0, 24.);
    result
}

#[test]
fn pane_regions_follow_placement_scroll_consumption_and_withdrawal() {
    let local = "var(--exact-safe-area-corners-inset-top, 0px)";
    let mut regions = LayoutRegions::some([[18.5, 0., 22., 8.]; 5]);
    regions.edges[1][3] = 20.;
    let expected = [20., 34.5, 0., 4., 42.5];
    assert_eq!(observed(local, regions), expected);
    assert_eq!(
        observed(local, LayoutRegions::none()),
        [16., 28., 0., 4., 42.5]
    );
    assert_ne!(
        observed("env(-exact-safe-area-corners-inset-top)", regions),
        expected
    );
    assert_ne!(
        observed("var(--exact-safe-area-inset-top)", regions),
        expected
    );
}

#[test]
fn controller_pinned_footer_stays_inside_the_sheet_as_its_height_changes() {
    let plan = compile(
        r#"
routes nav
  home "/"
    order "/order" modal detents="fit-content,large"
component App
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
        else
          column navigationKey=`${e.id}` position="absolute" inset=0 testId="order"
            column flex=1 min-height=0
            column height=56 flex-shrink=0 testId="footer"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(466., 678.).viewport())).unwrap();
    engine.open("/order").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let order = mounted(&mut engine, &scene, "order");
    for height in [660., 570.] {
        let report = OwnerSample {
            width: 450.,
            height,
            safe_area: SafeAreaInsets {
                right: 76.,
                bottom: 16.,
                ..Default::default()
            },
            cover: 0,
        };
        assert_eq!(
            engine.update_controller(order, report, None, [16., 16.]),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        let (_, y, _, h) = node_frame(&mut engine, &scene, "footer");
        assert_eq!(y + h, height - 16.);
    }
}

#[test]
fn edge_to_edge_scroll_ignores_top_but_keeps_bottom_scroll_clearance() {
    let plan = compile(
        r#"
component App
  view
    main viewport-fit="cover" width="100%" height="100%"
      scroll height="100%" -exact-safe-area-ignore="container top" testId="feed"
        column height=1200
"#,
    );
    let mut sample = sample_at(669., 951.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    for top in [82., 24.] {
        sample.safe_area.top = top;
        sample.safe_area.bottom = 34.;
        assert!(matches!(
            engine.resize_with_sample(sample),
            Verdict::Accepted | Verdict::Idle
        ));
        sync_snapshot(&mut engine, &mut scene);
        let feed = node_id(&mut engine, "feed");
        let terms = engine.scroll_terms(scene.header.revision, feed).unwrap();
        assert_eq!(terms.overlap.top, 0.);
        assert_eq!(terms.overlap.bottom, 34.);
    }
}

#[test]
fn a_mounted_route_can_restore_its_top_inset() {
    let plan = compile(
        r#"
routes nav
  home "/"
component App
  state hero = false
  action toggle
    hero = !hero
  view
    main navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 -exact-safe-area-ignore=(hero ? "container top" : "none") testId="page"
          button "Toggle" press=toggle testId="toggle"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let page = mounted(&mut engine, &scene, "page");
    let owner = OwnerSample {
        width: 402.,
        height: 874.,
        safe_area: SafeAreaInsets {
            top: 62.,
            ..Default::default()
        },
        cover: 0,
    };
    engine.update_owner(page, Some(owner));
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_frame(&mut engine, &scene, "page").1, 62.);
    for top in [0., 62.] {
        let node = node_id(&mut engine, "toggle");
        assert_eq!(
            engine.post(exact_engine_api::Event::Press { node }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_frame(&mut engine, &scene, "page").1, top);
    }
}

fn panes() -> (CoreEngine, Snapshot) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/duo-lab/app.contract");
    let plan = contract::compile_path(&path).unwrap();
    let viewport = sample_at(951., 669.);
    let mut engine = grouped::uikit(&plan, host(viewport.viewport()));
    engine.open("/panes").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    (engine, scene)
}

#[test]
fn duo_panes_keep_the_policy_inside_the_first_scroll_and_clear_only_the_outer_sides() {
    let (mut engine, mut scene) = panes();
    let owner = mounted(&mut engine, &scene, "screen-panes");
    let first = node_id(&mut engine, "panes-workspace-pane");
    let second = node_id(&mut engine, "panes-activity-pane");
    let policy = node_id(&mut engine, "panes-policy");
    let activity = node_id(&mut engine, "panes-activity-heading");
    for (node, port) in [(policy, first), (activity, second)] {
        assert_eq!(
            scene.parent(node).and_then(|row| scene.parent(row)),
            Some(port)
        );
    }
    for (left, right) in [(0., 84.), (56., 0.), (0., 84.)] {
        let report = OwnerSample {
            width: 951.,
            height: 669.,
            cover: 1,
            safe_area: SafeAreaInsets {
                top: 82.,
                left,
                right,
                bottom: 34.,
            },
        };
        assert_eq!(
            engine.update_controller(owner, report, None, [20.; 2]),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        let a = engine.scroll_padding(scene.header.revision, first).unwrap();
        let b = engine
            .scroll_padding(scene.header.revision, second)
            .unwrap();
        assert_eq!((a.left, a.right, b.left, b.right), (left, 0., 0., right));
        assert_eq!((a.top, b.top, a.bottom, b.bottom), (0., 0., 0., 0.));
        // Two equal reading widths share the space around a 12pt gap.
        let width = (report.width - left - right - 12.) / 2. - 32.;
        for node in [policy, activity] {
            let item = scene.item(node).unwrap().node;
            assert_eq!((item.x, item.y, item.width), (16., 16., width));
        }
    }
}

#[test]
fn duo_panes_keep_the_hinge_fixed_as_the_keyboard_covers_each_segment() {
    let (mut engine, mut scene) = panes();
    let (_, laptop) = duo_poses();
    assert_eq!(engine.resize_with_sample(laptop), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    let page = mounted(&mut engine, &scene, "screen-panes");
    let owner = OwnerSample {
        width: laptop.width,
        height: laptop.height,
        safe_area: laptop.safe_area,
        cover: 1,
    };
    for (keys, upper, lower) in [
        (0., 455.5, 455.5),
        (328., 455.5, 127.5),
        (480., 455.5, 0.),
        (520., 431., 0.),
        (0., 455.5, 455.5),
    ] {
        assert_eq!(
            engine.update_owner_with_keyboard(page, Some(owner), keys),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            node_frame(&mut engine, &scene, "panes-container").3,
            laptop.height - keys
        );
        assert_eq!(
            node_frame(&mut engine, &scene, "panes-workspace-pane"),
            (0., 0., 669., upper)
        );
        assert_eq!(
            node_frame(&mut engine, &scene, "panes-activity-pane"),
            (0., 495.5, 669., lower)
        );
    }
}

#[cfg(exact_native)]
#[test]
fn duo_panes_bind_back_to_the_bar_and_keep_the_action_when_folded() {
    let (mut engine, mut scene) = panes();
    let route = node_id(&mut engine, "screen-panes");
    let next = node_id(&mut engine, "panes-next");
    let press = |engine: &mut CoreEngine, scene: &mut Snapshot, node| {
        assert_eq!(
            engine.post(exact_engine_api::Event::Press { node }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(engine, scene);
    };
    press(&mut engine, &mut scene, next);
    let pushed = node_id(&mut engine, "screen-panes-next");
    let bar = scene.row::<exact_scene::Chrome>(pushed).unwrap().0;
    assert_ne!(bar.back, 0);
    assert_eq!(bar.back, node_id(&mut engine, "pushed-back"));
    assert!(scene.row::<exact_scene::ChromeItem>(bar.back).is_none());
    let (book, laptop) = duo_poses();
    for sample in [book, laptop] {
        assert_eq!(engine.resize_with_sample(sample), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_id(&mut engine, "screen-panes-next"), pushed);
        assert_eq!(scene.row::<exact_scene::Chrome>(pushed).unwrap().0.bar, 2);
    }
    let back = node_id(&mut engine, "pushed-back");
    press(&mut engine, &mut scene, back);
    assert_eq!(node_id(&mut engine, "screen-panes"), route);
    assert!(scene.item(pushed).is_none());
}

#[cfg(exact_native)]
#[test]
fn duo_measured_panes_take_and_release_only_their_own_allocation() {
    use exact_scene::NativeViewData;
    let (mut e, mut s) = panes();
    let container = node_id(&mut e, "panes-container");
    let first = mounted(&mut e, &s, "panes-workspace-pane");
    let second = mounted(&mut e, &s, "panes-activity-pane");
    let report = OwnerSample {
        width: 320.,
        height: 480.,
        cover: 1,
        safe_area: SafeAreaInsets {
            top: 73.,
            left: 22.,
            right: 0.,
            bottom: 12.,
        },
    };
    assert!(s.row::<NativeViewData>(container).is_none());
    assert_eq!(e.update_owner(first, Some(report)), Verdict::AppRefused);
    let mut viewport = sample_at(951., 669.);
    viewport.preferences = 1 << 31;
    assert_eq!(e.resize_with_sample(viewport), Verdict::Accepted);
    sync_snapshot(&mut e, &mut s);
    assert_eq!(
        s.row::<NativeViewData>(container).unwrap().1,
        "arranged-panes\0{\"pane-layout\":\"split\"}"
    );
    let other = mounted(&mut e, &s, "panes-workspace-heading");
    assert_eq!(e.update_owner(other, Some(report)), Verdict::AppRefused);
    assert_eq!(
        e.update_owner_with_keyboard(first, Some(report), 0.),
        Verdict::Accepted
    );
    sync_snapshot(&mut e, &mut s);
    let mut peer = report;
    peer.width = 631.;
    peer.safe_area.left = 0.;
    peer.safe_area.right = 84.;
    assert_eq!(
        e.update_owner_with_keyboard(second, Some(peer), 0.),
        Verdict::Accepted
    );
    sync_snapshot(&mut e, &mut s);
    assert_eq!(
        node_frame(&mut e, &s, "panes-workspace-pane"),
        (0., 0., 320., 480.)
    );
    assert_eq!(
        node_frame(&mut e, &s, "panes-activity-pane"),
        (0., 0., 631., 480.)
    );
    assert_eq!(e.local_safe_area(first).unwrap().left, 22.);
    assert_eq!(e.local_safe_area(second).unwrap().right, 84.);
    // A docked keyboard reaches only the lower of two stacked panes.
    for (overlap, height) in [(160., 320.), (0., 480.)] {
        assert_eq!(
            e.update_owner_with_keyboard(first, Some(report), 0.),
            Verdict::Idle
        );
        assert_eq!(
            e.update_owner_with_keyboard(second, Some(peer), overlap),
            Verdict::Accepted
        );
        sync_snapshot(&mut e, &mut s);
        assert_eq!(node_frame(&mut e, &s, "panes-workspace-pane").3, 480.);
        assert_eq!(node_frame(&mut e, &s, "panes-activity-pane").3, height);
    }
    for (name, mode) in [("panes-overlay", Some("overlay")), ("panes-css", None)] {
        let node = node_id(&mut e, name);
        assert_eq!(
            e.post(exact_engine_api::Event::Press { node }),
            Verdict::Queued
        );
        assert_eq!(e.run(), Verdict::Accepted);
        sync_snapshot(&mut e, &mut s);
        assert_eq!(mounted(&mut e, &s, "panes-workspace-pane"), first);
        let binding = s.row::<NativeViewData>(container);
        assert_eq!(binding.is_some(), mode.is_some());
        if let Some(mode) = mode {
            assert!(binding.unwrap().1.contains(mode));
        }
    }
    assert_eq!(e.update_owner(first, Some(report)), Verdict::AppRefused);
    for pane in [first, second] {
        assert_eq!(e.update_owner(pane, None), Verdict::Accepted);
        sync_snapshot(&mut e, &mut s);
    }
    assert_eq!(node_frame(&mut e, &s, "panes-workspace-pane").2, 469.5);
}

#[cfg(exact_native)]
#[test]
fn duo_arrange_options_follow_the_visit_and_release_with_the_capability() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/duo-lab/app.contract");
    let plan = contract::compile_path(&path).unwrap();
    let mut viewport = sample_at(951., 669.);
    let mut engine = grouped::uikit(&plan, host(viewport.viewport()));
    engine.open("/arrangement").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let root = node_id(&mut engine, "arrangement-1-container");
    let payload = |scene: &Snapshot, id| {
        scene
            .row::<exact_scene::NativeViewData>(id)
            .map(|(_, text)| text.to_string())
    };
    assert_eq!(payload(&scene, root), None);
    viewport.preferences = 1 << 31;
    assert_eq!(engine.resize_with_sample(viewport), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    let defaults = payload(&scene, root).expect("the live viewport enables Arrange");
    assert!(defaults.contains("\"title-display\":\"automatic\""));
    let press = |e: &mut CoreEngine, s: &mut Snapshot, name: &str| {
        let node = node_id(e, name);
        assert_eq!(
            e.post(exact_engine_api::Event::Press { node }),
            Verdict::Queued
        );
        assert_eq!(e.run(), Verdict::Accepted);
        sync_snapshot(e, s);
    };
    for suffix in [
        "content-scroll-secondary",
        "title-display-large",
        "bar-minimization-on-scroll-down",
        "safe-area-disabled",
        "layout-vertical",
    ] {
        press(&mut engine, &mut scene, &format!("arrangement-1-{suffix}"));
    }
    let chosen = payload(&scene, root).unwrap();
    for (key, value) in [
        ("content-scroll", "secondary"),
        ("title-display", "large"),
        ("bar-minimization", "on-scroll-down"),
        ("safe-area-adjustment", "disabled"),
        ("pane-layout", "vertical"),
    ] {
        assert!(
            chosen.contains(&format!("\"{key}\":\"{value}\"")),
            "{chosen}"
        );
    }
    press(&mut engine, &mut scene, "arrangement-1-next");
    let next = node_id(&mut engine, "arrangement-2-container");
    assert_eq!(payload(&scene, next), Some(chosen.clone()));
    press(
        &mut engine,
        &mut scene,
        "arrangement-2-content-scroll-primary",
    );
    assert!(payload(&scene, next)
        .unwrap()
        .contains("\"content-scroll\":\"primary\""));
    assert_eq!(payload(&scene, root), Some(chosen));
    viewport.preferences = 0;
    assert_eq!(engine.resize_with_sample(viewport), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(payload(&scene, root), None);
    assert_eq!(payload(&scene, next), None);
}

/// A visit's first keyed child owns its fit detent. A sibling with the
/// same key can receive a controller allocation without inheriting it.
#[test]
fn only_the_presented_owner_uses_the_fit_detent() {
    let plan = compile(
        r#"
routes nav
  home "/"
    order "/order" modal detents="fit-content,large"
component App
  action dismiss
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="dismiss" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
        else
          column navigationKey=`${e.id}` position="absolute" top=0 left=0 width="100%" testId="sheet"
            column height=120
          column navigationKey=`${e.id}` position="absolute" top=0 left=0 width="100%" testId="peer"
            column height=120
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(466., 678.).viewport())).unwrap();
    engine.open("/order").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let sheet = mounted(&mut engine, &scene, "sheet");
    let peer = mounted(&mut engine, &scene, "peer");
    assert!(scene
        .entries()
        .iter()
        .any(|(e, _)| e.node == sheet.node && e.modal_group != 0));
    for top in [47., 22.] {
        let sample = OwnerSample {
            width: 400.,
            height: 600.,
            safe_area: SafeAreaInsets {
                top,
                ..Default::default()
            },
            cover: 0,
        };
        for id in [sheet, peer] {
            assert_eq!(
                engine.update_controller(id, sample, None, [16., 16.]),
                Verdict::Accepted
            );
            sync_snapshot(&mut engine, &mut scene);
        }
        assert_eq!(
            node_frame(&mut engine, &scene, "sheet"),
            (0., top, 400., 120.)
        );
        assert_eq!(
            node_frame(&mut engine, &scene, "peer"),
            (0., top, 400., 600. - top)
        );
    }
}

#[test]
fn duo_row_tracks_the_keyboard_and_the_trailing_strip_independently() {
    let plan = compile(
        r#"
routes nav
  home "/"
component App
  view
    main interactive-widget="resizes-content" width="100%" height="100%" testId="window"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="page"
          column position="absolute" inset=0 -exact-safe-area-ignore="container keyboard" testId="probe"
          column flex=1
          row height=40 -exact-safe-area-ignore="container left right" testId="sides"
          row height=84 align-items="flex-end" testId="row"
            column flex=1 height=84 testId="ordinary"
            column flex=1 height=84 -exact-safe-area-ignore="container bottom" testId="container"
            column flex=1 height=84 -exact-safe-area-ignore="keyboard bottom" testId="keyboard"
            column flex=1 height=84 -exact-safe-area-ignore="bottom" testId="both"
            column width=44 height=44 -exact-safe-area-ignore="container bottom align bottom" testId="aligned"
"#,
    );
    let sample = sample_at(402., 874.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let page = mounted(&mut engine, &scene, "page");
    let down = [840., 840., 874., 840., 874., 874.];
    let up = [546., 546., 546., 840., 874., 546.];
    for (keys, right, bottoms) in [
        (0., 0., down),
        (328., 0., up),
        (0., 0., down),
        (0., 84., down),
        (328., 84., up),
        (328., 0., up),
        (0., 0., down),
    ] {
        let owner = OwnerSample {
            width: 402.,
            height: 874.,
            cover: 0,
            safe_area: SafeAreaInsets {
                top: 62.,
                right,
                bottom: 34.,
                left: 0.,
            },
        };
        assert_eq!(
            engine.update_owner_with_keyboard(page, Some(owner), keys),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        let (left, top, width, height) = node_frame(&mut engine, &scene, "page");
        let row_top = top + node_frame(&mut engine, &scene, "row").1;
        let [ordinary, container, keyboard, both, aligned] =
            ["ordinary", "container", "keyboard", "both", "aligned"].map(|name| {
                let (_, y, _, h) = node_frame(&mut engine, &scene, name);
                row_top + y + h
            });
        assert_eq!(
            [top + height, ordinary, container, keyboard, both, aligned],
            bottoms,
            "keyboard {keys}, strip {right}"
        );
        assert_eq!(node_frame(&mut engine, &scene, "aligned").3, 44.);
        assert_eq!(node_frame(&mut engine, &scene, "window").3, 874.);
        assert_eq!((left, width), (0., 402. - right));
        let (x, _, w, _) = node_frame(&mut engine, &scene, "sides");
        assert_eq!((left + x, w), (0., 402.));
        assert_eq!(
            node_frame(&mut engine, &scene, "probe"),
            (-left, -top, 402., 874.)
        );
        let mut local = |id| {
            let node = mounted(&mut engine, &scene, id);
            engine.local_safe_area(node).unwrap()
        };
        assert_eq!(local("probe"), owner.safe_area);
        assert_eq!(local("sides").right, right);
        assert_eq!(local("container").bottom, if keys == 0. { 34. } else { 0. });
    }
}

#[cfg(exact_native)]
#[test]
fn duo_scroll_policy_compares_the_mounted_controller_with_the_live_port() {
    use exact_core_plan::NativeBand;
    use exact_engine_api::Event;
    use exact_scene::{ScrollPolicy, TabBar};

    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/duo-lab/app.contract");
    let plan = contract::compile_path(&path).unwrap();
    let mut engine = grouped::uikit(&plan, host(sample_at(466., 678.).viewport()));
    engine.open("/safe-areas/scroll-policies").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "screen-sa-scroll-policies");
    let port = mounted(&mut engine, &scene, "sa-scroll-list");
    let tabs = node_id(&mut engine, "tab-bar");
    assert_eq!(scene.row::<TabBar>(tabs).unwrap().0.minimize, 2);
    let edge = |engine: &mut CoreEngine, scene: &Snapshot| {
        node_text(engine, scene, "sa-scroll-vertical-bar-edge")
    };
    assert_eq!(
        edge(&mut engine, &scene),
        "Preferred vertical bar edge  unavailable"
    );
    assert_eq!(
        node_text(&mut engine, &scene, "sa-scroll-sidebar"),
        "Sidebar  No reading"
    );
    let top = 82.;
    let bottom = 34.;
    let safe_area = SafeAreaInsets {
        top,
        bottom,
        right: 84.,
        left: 0.,
    };
    let band = NativeBand {
        frame: [0., 0., 466., 678.],
        insets: [top, 84., bottom, 0.],
        vertical_bar_edge: 2,
        sidebar_available: 1,
        available: 1,
        ..Default::default()
    };
    let allocation = OwnerSample {
        width: 466.,
        height: 678.,
        cover: 1,
        safe_area,
    };
    assert_eq!(
        engine.update_controller_chain(
            owner,
            allocation,
            None,
            [0.; 2],
            Default::default(),
            &[band]
        ),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    // The system preference need not agree with the wider physical inset.
    assert_eq!(
        edge(&mut engine, &scene),
        "Preferred vertical bar edge  leading"
    );
    assert_eq!(
        node_text(&mut engine, &scene, "sa-scroll-sidebar"),
        "Sidebar  Unavailable"
    );
    let read = |engine: &mut CoreEngine, scene: &Snapshot| {
        node_text(engine, scene, "sa-scroll-adjusted-verdict")
    };
    assert_ne!(read(&mut engine, &scene), "as expected");
    let supply = |engine: &mut CoreEngine, scene: &mut Snapshot, t, b| {
        let inset = SafeAreaInsets {
            top: t,
            bottom: b,
            ..Default::default()
        };
        let sample = exact_engine_api::ScrollMeasurement {
            adjusted: inset,
            frame: exact_engine_api::SegmentRect::new(0., 0., 466., 678.),
            content: exact_engine_api::SegmentRect::new(0., 0., 466., 1340.5),
        };
        assert_eq!(
            engine.update_scroll_geometry(scene.header.revision, port, Some(sample)),
            Verdict::Accepted
        );
        sync_snapshot(engine, scene);
    };
    assert_eq!(engine.next_scroll_geometry(&mut 0), Some((port, 7)));
    supply(&mut engine, &mut scene, top, bottom);
    assert_eq!(
        node_text(&mut engine, &scene, "sa-scroll-guides"),
        "Frame height 678, content height 1340.5"
    );
    assert_eq!(read(&mut engine, &scene), "as expected");
    for (name, mode, extra) in [
        ("sa-scroll-mode-scrollable-axes", 2, 0.),
        ("sa-scroll-mode-always", 3, 0.),
        ("sa-scroll-mode-never", 4, 0.),
        ("sa-scroll-authored", 4, 20.),
        ("sa-scroll-indicators", 4, 20.),
        ("sa-scroll-mode-automatic", 1, 20.),
    ] {
        let node = node_id(&mut engine, name);
        engine.post(Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        let policy = scene.row::<ScrollPolicy>(port.node).unwrap().0;
        assert_eq!(
            (policy.mode, policy.content_top, policy.content_bottom),
            (mode, extra, extra)
        );
        if name == "sa-scroll-authored" {
            assert_ne!(read(&mut engine, &scene), "as expected");
            supply(&mut engine, &mut scene, top + extra, bottom);
            assert_ne!(read(&mut engine, &scene), "as expected");
            supply(&mut engine, &mut scene, top + extra, bottom + extra);
        }
        if name == "sa-scroll-indicators" {
            assert_eq!(policy.indicators, 2);
        }
        assert_eq!(read(&mut engine, &scene), "as expected");
    }
}

#[cfg(exact_native)]
#[test]
fn mounted_regions_drive_only_the_reading_boxes_even_under_a_scroll_view() {
    use exact_scene::ViewMargins;
    let plan = compile(
        r#"
component App
  view
    column
      scroll height=220
        column width=320 height=120 testId="card" box-sizing="border-box" padding-left="var(--exact-layout-margins-inset-left, 1px)" padding-right="var(--exact-readable-content-inset-right, 1px)" padding-top="var(--exact-layout-margins-corners-inset-top, 1px)" padding-bottom="var(--exact-readable-content-corners-inset-bottom, 1px)"
          column flex=1 testId="inside"
        column testId="other" height=80 width=320 box-sizing="border-box" padding-left="max(4px, var(--exact-readable-content-inset-left, 1px))"
          column height=20 testId="second"
        column testId="safe" height=36 padding-top="var(--exact-safe-area-corners-inset-top, 1px)"
      column testId="window" height=36 padding-left="env(-exact-layout-margins-inset-left)"
        column height=8 testId="unchanged"
"#,
    );
    let mut env = sample_at(402., 874.);
    env.regions = LayoutRegions::some([[51., 12., 9., 15.]; 5]);
    let mut engine = CoreEngine::new(&plan, 1, host(env.viewport())).unwrap();
    engine.resize_with_sample(env);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let card = mounted(&mut engine, &scene, "card");
    let other = mounted(&mut engine, &scene, "other");
    let mut cursor = 0;
    let mut targets = Vec::new();
    while let Some(pair) = engine.next_view_geometry(&mut cursor) {
        targets.push(pair);
    }
    assert_eq!(targets.len(), 2);
    for id in [card, other] {
        assert!(targets.contains(&(id, 1)));
        assert!(scene.row::<ViewMargins>(id.node).is_some());
    }
    assert_eq!(
        node_frame(&mut engine, &scene, "inside"),
        (0., 0., 320., 120.)
    );
    assert_eq!(node_frame(&mut engine, &scene, "second").0, 4.);
    let document = node_frame(&mut engine, &scene, "unchanged");
    assert_eq!(document.0, 15.);
    let mut regions = LayoutRegions::some([[0.; 4]; 5]);
    regions.edges[1][3] = 30.;
    regions.edges[2][0] = 6.5;
    regions.edges[3] = [0., 17.5, 0., 21.];
    regions.edges[4][2] = 4.;
    let report = |engine: &mut CoreEngine, revision, id, values| {
        engine.update_view_geometry(revision, id, values, None)
    };
    let rev = scene.header.revision;
    assert_eq!(
        report(&mut engine, rev + 1, card, regions),
        Verdict::StaleGeneration
    );
    for id in [card, other] {
        assert_eq!(report(&mut engine, rev, id, regions), Verdict::Accepted);
    }
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_frame(&mut engine, &scene, "inside"),
        (30., 6.5, 272.5, 109.5)
    );
    assert_eq!(node_frame(&mut engine, &scene, "second").0, 21.);
    assert_eq!(node_frame(&mut engine, &scene, "unchanged"), document);
    let pass = engine.viewport_layout_pass();
    let rev = scene.header.revision;
    assert_eq!(report(&mut engine, rev, card, regions), Verdict::Idle);
    regions.edges[1][2] = 91.;
    assert_eq!(report(&mut engine, rev, card, regions), Verdict::Idle);
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(engine.viewport_layout_pass(), pass);
    assert_eq!(
        report(&mut engine, rev, card, LayoutRegions::none()),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_frame(&mut engine, &scene, "inside"),
        (0., 0., 320., 120.)
    );
    assert_eq!(node_frame(&mut engine, &scene, "second").0, 21.);
}

#[cfg(exact_native)]
#[test]
fn mounted_regions_retire_with_the_style_even_if_the_guide_stays_live() {
    let plan = compile(
        r#"
type Insets = { top: number, right: number, bottom: number, left: number }
type Guide = { readableContentGuide: Insets? }
type Box = { observations: Guide? }
style Read
  padding-left="var(--exact-layout-margins-inset-left, 2px)"
style Fixed
  padding-left=7
component App
  state local = true
  action toggle
    local = !local
  resource card = exactGeometry("card") as shape Box
  view
    column
      column id="card" class=(local ? Read : Fixed) testId="card"
        column height=20 testId="child"
      button "Toggle" press=toggle testId="toggle"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(400., 800.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let id = mounted(&mut engine, &scene, "card");
    let mut cursor = 0;
    assert_eq!(engine.next_view_geometry(&mut cursor), Some((id, 3)));
    assert_eq!(engine.next_view_geometry(&mut cursor), None);
    let actual = LayoutRegions::some([[0., 0., 0., 33.]; 5]);
    assert_eq!(
        engine.update_view_geometry(scene.header.revision, id, actual, None),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_frame(&mut engine, &scene, "child").0, 33.);
    for (fields, x) in [(2, 7.), (3, 0.)] {
        let node = node_id(&mut engine, "toggle");
        assert_eq!(
            engine.post(exact_engine_api::Event::Press { node }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        let mut cursor = 0;
        assert_eq!(engine.next_view_geometry(&mut cursor), Some((id, fields)));
        assert_eq!(engine.next_view_geometry(&mut cursor), None);
        assert_eq!(node_frame(&mut engine, &scene, "child").0, x);
    }
}

#[test]
fn outside_overlay_reads_only_the_session_edges_it_overlaps() {
    let plan = compile(
        r#"
type Insets = { top: number, right: number, bottom: number, left: number }
type Observed = { safeArea: Insets? }
type Box = { observations: Observed? }
fn edges(b: Box) -> string = match b.observations { case some(o) => match o.safeArea { case some(i) => `${i.top} ${i.right} ${i.bottom} ${i.left}`, case none => "unmeasured" }, case none => "absent" }
component App
  resource page = exactGeometry("page") as shape Box
  resource bar = exactGeometry("bar") as shape Box
  view
    main id="page" viewport-fit="cover" width="100%" height="100%"
      scroll width="100%" height="100%"
        column height=1000
      column id="bar" position="absolute" top=0 left=0 right=0 height="calc(env(safe-area-inset-top) + 56px)" testId="overlay"
        text `${edges(bar)} / ${edges(page)}` testId="insets"
"#,
    );
    let mut phone = sample_at(402., 874.);
    phone.safe_area.top = 62.;
    phone.safe_area.bottom = 34.;
    let mut landscape = sample_at(874., 402.);
    landscape.safe_area.left = 62.;
    landscape.safe_area.right = 62.;
    landscape.safe_area.bottom = 21.;
    let mut strip = landscape;
    strip.safe_area.right = 84.;
    let mut engine = CoreEngine::new(&plan, 1, host(phone.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    for (sample, width, height, expected) in [
        (phone, 402., 118., "62 0 0 0 / 62 0 34 0"),
        (landscape, 874., 56., "0 62 0 62 / 0 62 21 62"),
        (strip, 874., 56., "0 84 0 62 / 0 84 21 62"),
        (phone, 402., 118., "62 0 0 0 / 62 0 34 0"),
    ] {
        assert_eq!(engine.resize_with_sample(sample), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            node_frame(&mut engine, &scene, "overlay"),
            (0., 0., width, height)
        );
        assert_eq!(node_text(&mut engine, &scene, "insets"), expected);
    }
}

#[cfg(exact_native)]
#[test]
fn measured_pane_starts_in_its_own_controller_below_a_toolbar() {
    let plan = compile(
        r#"
routes nav:
  home "/"
component App:
  action goBack:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="goBack" viewport-fit="cover" interactive-widget="resizes-visual" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` position="absolute" inset=0 padding-left=24:
          column height=138
          column hatch="arranged-panes" data-pane-layout="split" testId="pair" flex=1 min-height=0 display="flex" flex-direction="row":
            scroll testId="pane" flex=1 min-width=0:
              text "First"
            scroll testId="peer" position="absolute" top=0 left=0 width=464 height=531 box-sizing="border-box":
              text "Second"
"#,
    );
    let window = sample_at(951., 669.);
    let mut e = CoreEngine::new(&plan, 1, host(window.viewport())).unwrap();
    e.open("/").unwrap();
    let mut s = Snapshot::default();
    sync_snapshot(&mut e, &mut s);
    let pane = mounted(&mut e, &s, "pane");
    let before = node_frame(&mut e, &s, "pane");
    let report = OwnerSample {
        width: 464.,
        height: 531.,
        cover: 1,
        safe_area: SafeAreaInsets {
            left: 16.,
            bottom: 34.,
            ..Default::default()
        },
    };
    for (overlap, expected) in [
        (0., Verdict::Accepted),
        (264., Verdict::Idle),
        (0., Verdict::Idle),
    ] {
        assert_eq!(
            e.update_owner_with_keyboard(pane, Some(report), overlap),
            expected
        );
        sync_snapshot(&mut e, &mut s);
        assert_eq!(node_frame(&mut e, &s, "pair"), (24., 138., 927., 531.));
        assert_eq!(node_frame(&mut e, &s, "pane"), (0., 0., 464., 531.));
        assert_eq!(e.local_safe_area(pane).unwrap().bottom, 34.);
        let terms = e.scroll_terms(s.header.revision, pane.node).unwrap();
        assert_eq!(terms.keyboard.bottom, overlap);
    }
    assert_eq!(e.update_owner(pane, None), Verdict::Accepted);
    sync_snapshot(&mut e, &mut s);
    assert_eq!(node_frame(&mut e, &s, "pane"), before);

    // The solver can reuse the peer's entire box when only its owner changes.
    let peer = mounted(&mut e, &s, "peer");
    let authored = (-24., -138., 464., 531.);
    assert_eq!(node_frame(&mut e, &s, "peer"), authored);
    for (sample, frame) in [(Some(report), (0., 0., 464., 531.)), (None, authored)] {
        assert_eq!(e.update_owner(peer, sample), Verdict::Accepted);
        sync_snapshot(&mut e, &mut s);
        assert_eq!(node_frame(&mut e, &s, "peer"), frame);
    }
}

#[test]
fn geometry_resource_tracks_keyboard_guide_without_resizing_the_owner() {
    use exact_core_plan::NativeBand;
    let plan = compile(
        r#"
type Rect = { x: number, y: number, width: number, height: number }
type Sides = { top: number, right: number, bottom: number, left: number }
type Observed = { keyboardUndocked: Sides?, keyboard: Sides? }
type Keys = { guide: Rect?, occupancy: Rect?, docked: bool? }
type Box = { observations: Observed?, keyboard: Keys? }
fn describe(b: Box) -> string = match b.keyboard { case some(k) => match k.guide { case some(r) => `${r.x},${r.y},${r.width},${r.height}`, case none => "none" }, case none => "absent" }
fn overlap(b: Box) -> string = match b.observations { case some(o) => match o.keyboardUndocked { case some(i) => `${i.top},${i.right},${i.bottom},${i.left}`, case none => "none" }, case none => "absent" }
fn depth(b: Box) -> number = match b.keyboard { case some(k) => match k.occupancy { case some(r) => r.height, case none => -1 }, case none => -2 }
fn docking(b: Box) -> string = match b.keyboard { case some(k) => match k.docked { case some(d) => (d ? "docked" : "free"), case none => "unknown" }, case none => "absent" }
routes nav
  home "/"
component App
  resource card = exactGeometry("card") as shape Box
  view
    main width="100%" height="100%" viewport-fit="cover" interactive-widget="overlays-content"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="owner"
          column id="card" position="absolute" top=50 left=20 width=100 height=80
          text `${describe(card)} ${overlap(card)} ${depth(card)}` testId="result"
          text docking(card) testId="docking"
"#,
    );
    let sample = sample_at(390., 844.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let measured = |keyboard_kind, keyboard_frame| NativeBand {
        available: 1,
        keyboard_kind,
        keyboard_frame,
        ..Default::default()
    };
    let window = measured(3, [60., 100., 90., 70.]);
    assert_eq!(
        engine.resize_placed_chain(sample, 0., &[window]),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_text(&mut engine, &scene, "result"),
        "60,100,90,70 0,60,30,0 0"
    );
    let report = OwnerSample {
        width: 280.,
        height: 180.,
        cover: 1,
        safe_area: SafeAreaInsets::default(),
    };
    let send = |engine: &mut CoreEngine, band, depth| {
        engine.update_controller_chain(
            owner,
            report,
            Some(depth),
            [0.; 2],
            Default::default(),
            &[band],
        )
    };
    for (kind, rect, depth, expected) in [
        (0, [0.; 4], 0., "none none 0"),
        (1, [0.; 4], 0., "20,130,100,0 0,0,0,0 0"),
        (
            3,
            [-10.5, 40., 80., 40.],
            0.,
            "-10.5,40,80,40 30,0,0,49.5 0",
        ),
        (3, [20., 70., 100., 40.], 0., "20,70,100,40 0,0,0,0 0"),
        (3, [40., 80., 30., 60.], 0., "40,80,30,60 0,0,50,0 0"),
        (2, [-5., 205., 390., 250.], 0., "-5,205,390,250 0,0,0,0 0"),
        (3, [130., 50., 40., 20.], 0., "130,50,40,20 0,0,0,0 0"),
        (
            2,
            [-5., 100., 390., 250.],
            80.,
            "-5,100,390,250 0,0,30,0 80",
        ),
        (1, [0.; 4], 0., "20,130,100,0 0,0,0,0 0"),
    ] {
        let band = measured(kind, rect);
        assert_eq!(send(&mut engine, band, depth), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "result"), expected);
        assert_eq!(
            node_text(&mut engine, &scene, "docking"),
            if kind == 2 { "docked" } else { "free" }
        );
        assert_eq!(send(&mut engine, band, depth), Verdict::Idle);
    }
    for bad in [
        measured(4, [0.; 4]),
        measured(1, [1.; 4]),
        measured(3, [0., 0., -1., 40.]),
        measured(2, [f32::NAN, 0., 80., 20.]),
    ] {
        assert_eq!(send(&mut engine, bad, 0.), Verdict::AppRefused);
    }
    assert_eq!(send(&mut engine, measured(1, [0.; 4]), 0.), Verdict::Idle);
}

#[test]
fn geometry_keyboard_tracking_is_measured_independently_of_frame_and_depth() {
    use exact_core_plan::NativeBand;
    let plan = compile(
        r#"
type Edges = { top: bool, right: bool, bottom: bool, left: bool }
type Tracking = { near: Edges?, away: Edges? }
type Box = { keyboard: Tracking?, generation: number }
fn flags(e: Edges?) -> string = match e { case some(v) => `${v.top ? "T" : "-"}${v.right ? "R" : "-"}${v.bottom ? "B" : "-"}${v.left ? "L" : "-"}`, case none => "none" }
fn describe(b: Box) -> string = match b.keyboard { case some(k) => `${flags(k.near)} ${flags(k.away)}`, case none => "absent" }
component App
  resource card = exactGeometry("card") as shape Box
  view
    main viewport-fit="cover" width="100%" height="100%"
      column id="card" width=100 height=80
      text describe(card) testId="result"
      text `${card.generation}` testId="generation"
"#,
    );
    let sample = sample_at(390., 844.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut band = NativeBand {
        available: 1,
        keyboard_kind: 1,
        ..Default::default()
    };
    let mut last = String::new();
    for (tracking, near, away, expected) in [
        (0, 0, 0, "none none"),
        (1, 0, 0, "---- ----"),
        (1, 4, 1, "--B- T---"),
        (1, 10, 5, "-R-L T-B-"),
        (1, 9, 2, "T--L -R--"),
        (0, 0, 0, "none none"),
    ] {
        band.keyboard_tracking = tracking;
        band.keyboard_near = near;
        band.keyboard_away = away;
        assert_eq!(
            engine.resize_placed_chain(sample, 0., &[band]),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "result"), expected);
        let generation = node_text(&mut engine, &scene, "generation");
        assert_ne!(generation, last);
        last = generation;
        assert_eq!(
            engine.resize_placed_chain(sample, 0., &[band]),
            Verdict::Idle
        );
    }
    // Only the edge states are requested. Moving the guide alone must leave
    // the answer and its generation unchanged.
    band.keyboard_kind = 3;
    band.keyboard_frame = [50., 90., 200., 100.];
    assert_eq!(
        engine.resize_placed_chain(sample, 0., &[band]),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "generation"), last);
    assert!(!NativeBand::valid_chain(&[NativeBand {
        available: 1,
        keyboard_tracking: 1,
        ..Default::default()
    }]));
    for (present, near, away) in [(0, 1, 0), (0, 0, 2), (2, 0, 0), (1, 16, 0), (1, 0, 128)] {
        band.keyboard_tracking = present;
        band.keyboard_near = near;
        band.keyboard_away = away;
        assert_eq!(
            engine.resize_placed_chain(sample, 0., &[band]),
            Verdict::AppRefused
        );
    }
}

#[test]
fn geometry_bar_tracks_the_adjoining_controller_even_inside_a_narrow_reader() {
    use exact_core_plan::NativeBand;
    let plan = compile(
        r#"
type Insets = { top: number, right: number, bottom: number, left: number }
type Observed = { bar: Insets? }
type Box = { observations: Observed?, generation: number }
fn describe(b: Box) -> string = match b.observations { case some(o) => match o.bar { case some(v) => `${v.top} ${v.right} ${v.bottom} ${v.left}`, case none => "none" }, case none => "absent" }
component App
  resource card = exactGeometry("card") as shape Box
  view
    main viewport-fit="cover" width="100%" height="100%"
      column id="card" position="absolute" top=100 left=126 width=32 height=32
      text describe(card) testId="result"
      text `${card.generation}` testId="generation"
"#,
    );
    let sample = sample_at(390., 844.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut band = NativeBand {
        available: 1,
        ..Default::default()
    };
    let mut last = String::new();
    for (side, width, expected) in [
        (0, 0., "none"),
        (1, 0., "0 0 0 0"),
        (2, 84.5, "0 0 0 84.5"),
        (3, 84.5, "0 84.5 0 0"),
        (3, 72., "0 72 0 0"),
        (1, 0., "0 0 0 0"),
        (0, 0., "none"),
    ] {
        band.bar_side = side;
        band.bar_width = width;
        assert_eq!(
            engine.resize_placed_chain(sample, 0., &[band]),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "result"), expected);
        let generation = node_text(&mut engine, &scene, "generation");
        assert_ne!(generation, last);
        last = generation;
        assert_eq!(
            engine.resize_placed_chain(sample, 0., &[band]),
            Verdict::Idle
        );
    }
    for (side, width) in [
        (0, 1.),
        (1, 1.),
        (2, 0.),
        (3, -1.),
        (4, 1.),
        (2, f32::NAN),
        (3, f32::INFINITY),
    ] {
        band.bar_side = side;
        band.bar_width = width;
        assert!(!NativeBand::valid_chain(&[band]));
    }
    band.bar_side = 2;
    band.bar_width = 80.;
    assert!(!NativeBand::valid_chain(&[band, band]));
    band.available = 0;
    assert!(!NativeBand::valid_chain(&[band]));
}

#[test]
fn logical_bar_lengths_follow_the_readers_direction_through_scroll_and_clear_on_hide() {
    use exact_core_plan::NativeBand;
    let plan = compile(
        r#"
routes nav
  home "/"
    detail "/detail" modal detents="large"
component App
  state reverse = true
  action flip
    reverse = !reverse
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            column testId="outside" width="calc(1px + var(--exact-bar-inset-end, 123px))" height=21
        else
          column navigationKey=`${e.id}` position="absolute" inset=0 testId="detail"
            scroll height=400 width=320
              column direction=(reverse ? "rtl" : "ltr") width=300
                column testId="rtl" width="calc(1px + var(--exact-bar-inset-start, 123px))" height="calc(2px + var(--exact-bar-inset-end, 123px))"
                column testId="ltr" direction="ltr" width="calc(1px + var(--exact-bar-inset-start, 123px))" height="calc(2px + var(--exact-bar-inset-end, 123px))"
            button testId="flip" press=flip "Reverse"
"#,
    );
    let sample = sample_at(800., 900.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/detail").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let detail = mounted(&mut engine, &scene, "detail");
    let report = OwnerSample {
        width: 420.,
        height: 640.,
        cover: 0,
        safe_area: SafeAreaInsets {
            left: 21.,
            right: 44.,
            ..Default::default()
        },
    };
    for (side, width, left, right) in [(3, 69., 0., 69.), (2, 84.5, 84.5, 0.), (1, 0., 0., 0.)] {
        let band = NativeBand {
            available: 1,
            bar_side: side,
            bar_width: width,
            ..Default::default()
        };
        let update = |engine: &mut CoreEngine| {
            engine.update_controller_chain(
                detail,
                report,
                None,
                [0.; 2],
                Default::default(),
                &[band],
            )
        };
        assert_eq!(update(&mut engine), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        for (id, start, end) in [("rtl", right, left), ("ltr", left, right)] {
            let (_, _, w, h) = node_frame(&mut engine, &scene, id);
            assert_eq!((w, h), (start + 1., end + 2.), "{id}");
        }
        assert_eq!(node_frame(&mut engine, &scene, "outside").2, 1.);
        assert_eq!(update(&mut engine), Verdict::Idle);
        if side == 3 {
            let node = node_id(&mut engine, "flip");
            for expected in [(1., 71.), (70., 2.)] {
                engine.post(exact_engine_api::Event::Press { node });
                assert_eq!(engine.run(), Verdict::Accepted);
                sync_snapshot(&mut engine, &mut scene);
                let (_, _, w, h) = node_frame(&mut engine, &scene, "rtl");
                assert_eq!((w, h), expected);
                let (_, _, w, h) = node_frame(&mut engine, &scene, "ltr");
                assert_eq!((w, h), (1., 71.));
            }
        }
    }
}
