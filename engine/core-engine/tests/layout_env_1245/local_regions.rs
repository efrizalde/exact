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
