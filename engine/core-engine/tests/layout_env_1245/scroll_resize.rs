use super::*;

#[test]
fn contained_header_moves_a_long_document_without_visiting_the_rows() {
    check_header(false, "flex=1", false);
    check_header(false, FULL_PORT, false);
}

#[test]
fn safe_area_padding_translates_fixed_rows_without_measuring_text() {
    check_header(true, "flex=1", false);
    check_header(true, FULL_PORT, false);
    check_header(true, FULL_PORT, true);
}

const FULL_PORT: &str = r#"width="100%" height="100%" box-sizing="border-box""#;

fn long_list(size: &str, padding: &str, grouped: bool) -> Plan {
    let mut rows = vec![
        r#"text "A row whose text must wrap when its available width becomes narrower." testId="row""#,
    ];
    rows.extend(std::iter::repeat_n("column height=44", 512));
    rows.push(r#"column height=24 testId="last""#);
    let body = if grouped {
        format!(
            "column testId=\"body\"\n              {}",
            rows.join("\n              ")
        )
    } else {
        rows.join("\n            ")
    };
    compile(&format!(
        r#"
routes nav
  home "/"
component App
  view
    main width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${{e.id}}` width="100%" height=180 testId="owner"
          scroll {size} testId="list" {padding}
            {body}
"#
    ))
}

#[test]
fn side_clearance_moves_rows_without_revisiting_them() {
    for (size, grouped) in [("flex=1", false), (FULL_PORT, false), (FULL_PORT, true)] {
        let plan = long_list(
            size,
            r#"padding-top="var(--exact-safe-area-inset-top, 0px)" padding-left="var(--exact-safe-area-inset-left, 0px)" padding-right="var(--exact-safe-area-inset-right, 0px)""#,
            grouped,
        );
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(466., 678.).viewport())).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let id = mounted(&mut engine, &scene, "owner");
        let mut report = OwnerSample {
            width: 466.,
            height: 678.,
            cover: 1,
            safe_area: SafeAreaInsets {
                top: 106.,
                right: 84.,
                ..Default::default()
            },
        };
        assert_eq!(
            engine.update_controller(id, report, None, [16., 16.]),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        let moving = if grouped { "body" } else { "last" };
        let (_, y, w, h) = node_frame(&mut engine, &scene, moving);
        assert_eq!(w, 382.);
        for (top, left) in [(106., 84.), (98., 0.), (98., 84.), (106., 0.)] {
            report.safe_area.top = top;
            report.safe_area.left = left;
            report.safe_area.right = 84. - left;
            assert_eq!(
                engine.update_controller(id, report, None, [16., 16.]),
                Verdict::Accepted
            );
            let work = engine.work().unwrap().1;
            assert_eq!(work.host_measurements, 0);
            assert!(
                work.child_visits <= 3,
                "visited {} children at {left}, {top}",
                work.child_visits
            );
            let revision = engine.take_revision().unwrap().unwrap();
            assert_eq!(revision.nodes.len(), if grouped { 1 } else { 514 });
            let header = &revision.header;
            scene.apply(&revision).unwrap();
            assert_eq!(
                engine.acknowledge(Acknowledgement::new(
                    header.session,
                    header.revision,
                    header.generation
                )),
                Verdict::Accepted
            );
            assert_eq!(
                node_frame(&mut engine, &scene, moving),
                (left, y + top - 106., w, h)
            );
        }
    }
}

fn check_header(padded: bool, size: &str, grouped: bool) {
    let padding = if padded {
        r#"padding-top="max(96px, var(--exact-safe-area-inset-top, 0px))" padding-bottom="var(--exact-safe-area-inset-bottom, 0px)""#
    } else {
        ""
    };
    let plan = long_list(size, padding, grouped);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(466., 678.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let id = mounted(&mut engine, &scene, "owner");
    let mut report = OwnerSample {
        width: 466.,
        height: 678.,
        cover: u32::from(padded),
        safe_area: SafeAreaInsets {
            top: 106.,
            right: 84.,
            bottom: 34.,
            left: 0.,
        },
    };
    assert_eq!(
        engine.update_controller(id, report, None, [16., 16.]),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    let last = node_frame(&mut engine, &scene, "last");
    let mut worst = 0;
    for top in [98., 90., 82., 47., 106.] {
        report.safe_area.top = top;
        let result = engine.update_controller(id, report, None, [16., 16.]);
        let unchanged = padded && matches!(top, 82. | 47.);
        assert_eq!(
            result,
            if unchanged {
                Verdict::Idle
            } else {
                Verdict::Accepted
            }
        );
        let work = engine.work().unwrap().1;
        assert_eq!(work.host_measurements, 0);
        if unchanged {
            assert_eq!(work.solver_work, 0);
        }
        worst = worst.max(work.child_visits);
        if grouped && !unchanged {
            let body = node_id(&mut engine, "body");
            let revision = engine.take_revision().unwrap().unwrap();
            assert_eq!(revision.nodes.len(), 1);
            assert_eq!(revision.nodes[0].node, body);
            let h = &revision.header;
            scene.apply(&revision).unwrap();
            assert_eq!(
                engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
                Verdict::Accepted
            );
        } else {
            sync_snapshot(&mut engine, &mut scene);
        }
        let owner = if padded {
            (0., 0., 466., 678.)
        } else {
            (0., top, 382., 644. - top)
        };
        assert_eq!(node_frame(&mut engine, &scene, "owner"), owner);
        assert_eq!(node_frame(&mut engine, &scene, "list").3, owner.3);
        let mut expected = last;
        if grouped {
            assert_eq!(node_frame(&mut engine, &scene, "body").1, top.max(96.));
        } else if padded {
            expected.1 += top.max(96.) - 106.;
        }
        assert_eq!(node_frame(&mut engine, &scene, "last"), expected);
    }
    report.width = 215.;
    assert_eq!(
        engine.update_controller(id, report, None, [16., 16.]),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert!(node_frame(&mut engine, &scene, "last").1 > last.1);
    assert!(
        worst < 20,
        "visited {worst} children for a change in height only"
    );
}

#[test]
fn navigation_clearance_keeps_matching_sources_at_zero() {
    let plan = compile(
        r#"
routes nav
  home "/"
component App
  view
    main viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 navigationBar="auto" navigationScroll="choices" testId="options"
          scroll id="choices" testId="choices" position="absolute" inset=0 padding-top="max(96px, var(--exact-safe-area-inset-top, 0px))" padding-right="env(safe-area-inset-right)" padding-bottom="var(--exact-safe-area-corners-inset-bottom, 0px)" padding-left="max(12px, env(safe-area-inset-right))"
            column height=1200
          scroll testId="fixed" width=200 height=180 padding-top=96
            column height=600
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(800., 600.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "options");
    let choices = node_id(&mut engine, "choices");
    let fixed = node_id(&mut engine, "fixed");
    let mut report = OwnerSample {
        width: 412.,
        height: 301.,
        cover: 1,
        safe_area: SafeAreaInsets::default(),
    };
    assert_eq!(engine.update_owner(owner, Some(report)), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    let revision = scene.header.revision;
    assert!(engine.navigation_clearance(revision - 1, choices).is_none());
    let ordinary = engine.navigation_clearance(revision, fixed).unwrap();
    assert_eq!((ordinary.padding.top, ordinary.edges), (96., 0));
    for top in [0., 18., 46., 12., 0.] {
        report.safe_area.top = top;
        assert_eq!(engine.update_owner(owner, Some(report)), Verdict::Idle);
        let value = engine.navigation_clearance(revision, choices).unwrap();
        assert_eq!(value.edges, 0b0111);
        assert_eq!((value.padding.top, value.credit.top), (96., top));
        let legacy = engine.scroll_clearance(revision, choices).unwrap();
        assert_eq!(value.padding, legacy.padding);
        assert_eq!(value.credit, legacy.credit);
    }
}

#[cfg(exact_native)]
fn controller_plans(source: &str) -> [Plan; 2] {
    // A sheet in a cover window and a pushed page in a default window
    // both start inside the controller’s safe area.
    let page = source
        .replace("/sheet\" modal", "/sheet\"")
        .replace(" viewport-fit=\"cover\"", "");
    [compile(source), compile(&page)]
}

#[cfg(exact_native)]
#[test]
fn sheet_scroll_under_a_clear_bar_keeps_the_other_controller_edges() {
    let source = r#"
routes nav
  home "/"
    sheet "/sheet" modal
component App
  state clear = true
  state ignore = false
  state ignoreTop = false
  action topEdge
    ignoreTop = !ignoreTop
  action bar
    clear = !clear
  action edges
    ignore = !ignore
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%" viewport-fit="cover"
      for e in stack(nav) key=e.id
        if e.name == "sheet"
          column testId="sheet" navigationKey=`${e.id}` navigationBar=(clear ? "transparent" : "auto") navigationScroll="list" position="absolute" inset=0 -exact-safe-area-ignore=(ignoreTop ? "container top" : ignore ? "container bottom" : "none")
            header
              h1 "Sheet"
            scroll testId="list" id="list" width="100%" height="100%" padding-top="var(--exact-safe-area-inset-top, 0px)"
              button press=bar testId="bar"
                text "Bar"
              button press=edges testId="edges"
                text "Edges"
              button press=topEdge testId="top"
                text "Top"
              column height=1200
            column position="absolute" inset=0 pointer-events="none" padding-top="var(--exact-safe-area-inset-top, 0px)"
              column testId="safe" flex=1 position="relative"
                column testId="rail" position="absolute" right=15 bottom=16 width=76 max-height="calc(100% - 32px)" gap=20
                  scroll testId="badges" width="100%" min-height=0 flex-shrink=1 pointer-events="auto"
                    column height=436
                  button testId="toggle" width=48 height=46 flex-shrink=0 pointer-events="auto" press=bar
                    text "Badges"
        else
          column navigationKey=`${e.id}` position="absolute" inset=0
"#;
    for plan in controller_plans(source) {
        check_controller_edges(plan);
    }
}

#[cfg(exact_native)]
fn check_controller_edges(plan: Plan) {
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(951., 669.).viewport())).unwrap();
    engine.open("/sheet").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let sheet = mounted(&mut engine, &scene, "sheet");
    let report = OwnerSample {
        width: 402.,
        height: 470.,
        cover: 0,
        safe_area: SafeAreaInsets {
            top: 70.,
            left: 17.,
            right: 13.,
            bottom: 34.,
        },
    };
    assert_eq!(
        engine.update_controller(sheet, report, None, [16., 16.]),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    // Check the first snapshot for each action, before UIKit reports again.
    for (action, top, bottom) in [
        ("", 0., 34.),
        ("edges", 0., 0.),
        ("edges", 0., 34.),
        ("bar", 70., 34.),
        ("bar", 0., 34.),
        // Changing the bar while the top is ignored has no visible effect.
        // Restoring the edge must use the new bar even without a report.
        ("top", 0., 34.),
        ("bar", 0., 34.),
        ("top", 70., 34.),
        ("bar", 0., 34.),
    ] {
        if !action.is_empty() {
            let node = node_id(&mut engine, action);
            engine.post(exact_engine_api::Event::Press { node });
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
        }
        assert_eq!(
            node_frame(&mut engine, &scene, "sheet"),
            (17., top, 372., 470. - top - bottom)
        );
        let list = mounted(&mut engine, &scene, "list");
        assert_eq!(engine.local_safe_area(list).unwrap().top, 70. - top);
        assert_eq!(node_frame(&mut engine, &scene, "bar").1, 70. - top);
        check_badge_port(&mut engine, &scene, report, top, bottom);
        if action == "bar" && top > 0. {
            assert_eq!(
                engine.update_controller(sheet, report, None, [16., 16.]),
                Verdict::Idle
            );
        }
    }
    assert_eq!(
        engine.update_controller(sheet, report, None, [16., 16.]),
        Verdict::Idle
    );
    assert_eq!(
        engine.update_controller(sheet, report, Some(190.), [16., 16.]),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_frame(&mut engine, &scene, "sheet"),
        (17., 0., 372., 280.)
    );
    check_badge_port(&mut engine, &scene, report, 0., 190.);
}

#[cfg(exact_native)]
fn check_badge_port(
    engine: &mut CoreEngine,
    scene: &Snapshot,
    report: OwnerSample,
    top: f32,
    bottom: f32,
) {
    let (_, y, _, height) = node_frame(engine, scene, "safe");
    // The photo list can start under the bar. The sibling overlay clears it once.
    let clearance = report.safe_area.top;
    assert_eq!(top + y, clearance);
    assert_eq!(height, report.height - bottom - clearance);
    let (_, start, _, extent) = node_frame(engine, scene, "rail");
    assert_eq!((start, extent), (16., height - 32.));
    let badges = mounted(engine, scene, "badges");
    assert_eq!(engine.local_safe_area(badges).unwrap().top, 0.);
    let (_, offset, width, visible) = node_frame(engine, scene, "badges");
    assert_eq!((offset, width, visible), (0., 76., extent - 20. - 46.));
    assert_eq!(node_frame(engine, scene, "toggle").1, visible + 20.);
}

#[cfg(exact_native)]
#[test]
fn sheet_top_tracks_a_late_scroll_binding_without_another_measurement() {
    let source = r#"
routes nav
  home "/"
    sheet "/sheet" modal
component App
  state ready = false
  action toggle
    ready = !ready
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%" viewport-fit="cover"
      for e in stack(nav) key=e.id
        if e.name == "sheet"
          column testId="sheet" navigationKey=`${e.id}` navigationBar="transparent" navigationScroll="body" position="absolute" inset=0
            header
              h1 "Sheet"
            if ready
              scroll id="body" testId="body" width="100%" height="100%" padding-top="var(--exact-safe-area-inset-top, 0px)"
                text "First row" testId="first"
                column height=1100
            else
              text "Loading" testId="loading"
            button testId="toggle" press=toggle position="absolute" bottom=0
              text "Toggle"
        else
          column navigationKey=`${e.id}` position="absolute" inset=0
            scroll id="body" height=300
              text "Presenter"
"#;
    for plan in controller_plans(source) {
        check_late_binding(plan);
    }
}

#[cfg(exact_native)]
fn check_late_binding(plan: Plan) {
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(951., 669.).viewport())).unwrap();
    engine.open("/sheet").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let sheet = mounted(&mut engine, &scene, "sheet");
    let report = OwnerSample {
        width: 402.,
        height: 470.,
        cover: 0,
        safe_area: SafeAreaInsets {
            top: 70.,
            left: 17.,
            right: 13.,
            bottom: 34.,
        },
    };
    assert_eq!(
        engine.update_controller(sheet, report, None, [16., 16.]),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    for step in 0..5 {
        if step != 0 {
            let node = node_id(&mut engine, "toggle");
            assert_eq!(
                engine.post(exact_engine_api::Event::Press { node }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
        }
        let bound = step % 2 == 1;
        let top = if bound { 0. } else { 70. };
        let (chrome, _) = scene.row::<exact_scene::Chrome>(sheet.node).unwrap();
        assert_eq!(chrome.scroll != 0, bound);
        assert_eq!(
            node_frame(&mut engine, &scene, "sheet"),
            (17., top, 372., 436. - top),
            "step {step}"
        );
        if bound {
            let body = mounted(&mut engine, &scene, "body");
            assert_eq!(chrome.scroll, body.node);
            assert_eq!(engine.local_safe_area(body).unwrap().top, 70.);
            assert_eq!(node_frame(&mut engine, &scene, "first").1, 70.);
        } else {
            assert_eq!(node_frame(&mut engine, &scene, "loading").1, 0.);
        }
    }
    assert_eq!(
        engine.update_controller(sheet, report, None, [16., 16.]),
        Verdict::Idle
    );
}

#[test]
fn horizontal_snap_reports_the_selected_page_with_or_without_explicit_overflow() {
    use exact_engine_api::{scroll_observation, Event};
    use exact_scene::{ScrollExtent, Target};

    for overflow in [r#"overflow-x="auto""#, ""] {
        let plan = compile(&format!(
            r#"component App:
  state at = 0
  action moved(x: number, y: number):
    at = max(0, min(3, round(max(x, -x) / 320)))
  view:
    column width="100%" height="100%":
      scroll testId="slides" scroll-snap-type="x mandatory" scrollbar-width="none" {overflow} overflow-y="hidden" flex=1 min-height=0 scroll=moved:
        row height="100%":
          for i in range(4) key=i:
            view width=320 flex-shrink=0 scroll-snap-align="start"
      text `Page ${{at + 1}}` testId="page"
"#
        ));
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(320., 640.).viewport())).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let slides = mounted(&mut engine, &scene, "slides");
        let (extent, _) = scene.row::<ScrollExtent>(slides.node).unwrap();
        let axis = extent.report_axis;
        assert_eq!(extent.width, 1280.);
        assert_eq!(node_text(&mut engine, &scene, "page"), "Page 1");
        for (offset, page) in [(320., "Page 2"), (960., "Page 4"), (0., "Page 1")] {
            let h = scene.header;
            let target = Target::new(h.revision, slides.node, slides.generation);
            let (record, value) =
                scroll_observation(h.session, h.generation, target, offset, 960., false);
            assert_eq!(
                engine.post(Event::Observed { record, value }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(
                node_text(&mut engine, &scene, "page"),
                page,
                "{overflow:?} axis={axis} offset={offset}"
            );
        }
        assert_eq!(axis, 1);
    }
}

#[test]
fn scroll_reports_follow_the_listener_axis_even_without_layout_overflow() {
    let plan = compile(
        r#"
component App
  state vertical = false
  state left = 0
  action toggle
    vertical = !vertical
  action moved(x: number, y: number)
    left = x + y
  action settled
    left = 0
  view
    column
      scroll testId="port" width=240 height=40 display="flex" overflow-x="auto" overflow-y="auto" flex-direction=(vertical ? "column" : "row") scroll=moved
        -exact-scroll-content-inset="10px 84px 10px 16px"
        column width=220 height=40
      scroll testId="down" width=240 height=40 display="flex" flex-direction="row" overflow-x="hidden" scroll=moved
        column width=220 height=160
      scroll testId="completion" width=240 height=40 overflow-x="auto" overflow-y="hidden" scrollend=settled
        column width=220 height=40
      scroll testId="plain" width=240 height=40
        column width=220 height=40
      list testId="list" virtualized=true listStyle="none" estimated-item-height=40 height=120 scroll=moved
        for i in range(20) key=i
          row width=720 height=40
            text `Row ${i}`
      button "Toggle" press=toggle testId="toggle"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let port = node_id(&mut engine, "port");
    let list = node_id(&mut engine, "list");
    let plain = node_id(&mut engine, "plain");
    let toggle = node_id(&mut engine, "toggle");
    let down = node_id(&mut engine, "down");
    let completion = node_id(&mut engine, "completion");
    for horizontal in [true, false, true] {
        assert_eq!(engine.reports_scroll_x(port), horizontal);
        let axis = |id| {
            scene
                .row::<exact_scene::ScrollExtent>(id)
                .map(|(row, _)| row.report_axis)
        };
        assert_eq!(axis(port), Some(if horizontal { 1 } else { 2 }));
        assert_eq!(axis(list), Some(2));
        assert_eq!(axis(down), Some(2));
        assert_eq!(axis(completion), Some(1));
        assert_eq!(axis(plain).unwrap_or(0), 0);
        engine.post(exact_engine_api::Event::Press { node: toggle });
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
    }
}

#[cfg(exact_native)]
#[test]
fn scroll_drag_start_delivers_only_to_the_live_listener() {
    use exact_engine_api::{Event, ScrollMotion, ShownInputs};
    use exact_scene::{NativeEvent, Target};

    let plan = compile(
        r#"component App:
  state count = 0
  action grab(step: number):
    count = count + step
  view:
    column:
      scroll height=120 testId="port" scrolldragstart=grab(1):
        text "Today"
      list height=120 testId="list" scrolldragstart=grab(10):
        for i in range(12) key=i:
          text `Day ${i}` height=40
      scroll height=120 testId="plain":
        text "Plain"
      scroll height=120 testId="disabled" disabled=true scrolldragstart=grab(100):
        text "Disabled"
      scroll height=120 testId="blocked" inert=true scrolldragstart=grab(100):
        text "Inert"
      text `Grabs ${count}` testId="status"
"#,
    );
    let mut ios = host(sample_at(402., 874.).viewport());
    ios.column = exact_core_plan::StyleColumn::Ios;
    let mut engine = CoreEngine::new(plan, 1, ios).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let status = node_id(&mut engine, "status");
    let list = node_id(&mut engine, "list");
    engine.post(Event::Scroll {
        node: list,
        motion: ScrollMotion::Offset(50.),
        position: None,
    });
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(scene.row::<Text>(status).unwrap().1, "Grabs 0");
    let kind = NativeEvent::ScrollDragStart;
    for (name, stale, expected) in [
        ("plain", false, None),
        ("blocked", false, None),
        ("disabled", false, None),
        ("port", true, None),
        ("port", false, Some("Grabs 1")),
        ("list", false, Some("Grabs 11")),
    ] {
        let owner = mounted(&mut engine, &scene, name);
        let extent = scene.row::<exact_scene::ScrollExtent>(owner.node);
        assert_eq!(
            extent.is_some_and(|(e, _)| e.drag_start != 0),
            name != "plain"
        );
        assert_eq!(extent.map_or(0, |(e, _)| e.report_axis), 0);
        let generation = owner.generation + u32::from(stale);
        let revision = scene.header.revision;
        let event = |request, value: &str| Event::Native {
            target: Target::new(revision, owner.node, generation),
            kind,
            request,
            value: value.into(),
        };
        let identity = engine.shown_identity();
        if name == "port" && !stale {
            for malformed in [event(1, ""), event(0, "50")] {
                assert_eq!(
                    engine.post_shown(identity, revision, generation, malformed),
                    Verdict::AppRefused
                );
            }
        }
        assert_eq!(
            engine.post_shown(identity, revision, generation, event(0, "")),
            Verdict::Queued
        );
        if let Some(text) = expected {
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(scene.row::<Text>(status).unwrap().1, text);
        } else {
            assert_eq!(engine.run(), Verdict::Dropped);
            assert!(engine.take_revision().unwrap().is_none());
        }
    }
}

#[cfg(exact_native)]
#[test]
fn authored_scroll_policy_is_local_signed_and_reactive_without_a_layout_edit() {
    let source = r#"
component App
  state changed = false
  action toggle
    changed = !changed
  view
    column
      scroll testId="port" height=140 -exact-scroll-inset-adjustment=(changed ? "never" : "automatic") -exact-scroll-content-inset=(changed ? "20px" : "-1.5px 2px 0 4px") -exact-scroll-indicator-adjustment=(changed ? "none" : "auto") -exact-scroll-vertical-indicator-insets="1px -2px" -exact-scroll-horizontal-indicator-insets="3px 4px 5px"
        column height=420 testId="child"
      scroll testId="temporary" height=100 -exact-scroll-content-inset=(changed ? "unset" : "6px") -exact-scroll-inset-adjustment=(changed ? "unset" : "always")
        column height=200
      scroll testId="plain" height=100
        column height=200
      button "Toggle" press=toggle testId="toggle"
"#;
    let plan = compile(source);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let port = node_id(&mut engine, "port");
    let plain = node_id(&mut engine, "plain");
    let child = node_id(&mut engine, "child");
    let revision = scene.header.revision;
    use exact_scene::ScrollPolicy;
    let (first, _) = scene.row::<ScrollPolicy>(port).unwrap();
    assert_eq!((first.mode, first.indicators), (1, 1));
    assert_eq!(
        [
            first.content_top,
            first.content_right,
            first.content_bottom,
            first.content_left
        ],
        [-1.5, 2., 0., 4.]
    );
    assert_eq!(
        [
            first.vertical_top,
            first.vertical_right,
            first.vertical_bottom,
            first.vertical_left
        ],
        [1., -2., 1., -2.]
    );
    assert_eq!(
        [
            first.horizontal_top,
            first.horizontal_right,
            first.horizontal_bottom,
            first.horizontal_left
        ],
        [3., 4., 5., 4.]
    );
    assert!(scene.row::<ScrollPolicy>(child).is_none());
    assert!(scene.row::<ScrollPolicy>(plain).is_none());
    let temporary = node_id(&mut engine, "temporary");
    assert_eq!(
        scene.row::<ScrollPolicy>(temporary).unwrap().0.content_top,
        6.
    );
    let frame = node_frame(&mut engine, &scene, "child");
    let node = node_id(&mut engine, "toggle");
    engine.post(exact_engine_api::Event::Press { node });
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert!(scene.header.revision > revision);
    let (next, _) = scene.row::<ScrollPolicy>(port).unwrap();
    assert!(scene.row::<ScrollPolicy>(temporary).is_none());
    assert_eq!((next.mode, next.indicators), (4, 2));
    assert_eq!(
        [
            next.content_top,
            next.content_right,
            next.content_bottom,
            next.content_left
        ],
        [20.; 4]
    );
    let work = engine.work().unwrap().1;
    assert_eq!(
        (
            work.child_visits,
            work.nodes_measured,
            work.containers_laid_out
        ),
        (0, 0, 0)
    );
    assert_eq!(node_frame(&mut engine, &scene, "child"), frame);
    for (value, invalid) in [
        ("1px -2px", "1rem"),
        ("3px 4px 5px", "1px 2px 3px 4px 5px"),
        ("1px -2px", "NaNpx"),
    ] {
        assert!(
            contract::compile(&source.replace(value, invalid)).is_err(),
            "{invalid}"
        );
    }
}

#[cfg(exact_native)]
#[test]
fn authored_view_margins_keep_direction_and_defaults_without_layout_work() {
    use exact_scene::ViewMargins;
    let plan = compile(
        r#"
component App
  state changed = false
  action toggle
    changed = !changed
  view
    column
      column testId="logical" -exact-directional-layout-margins=(changed ? "unset" : "0 30 0 5") -exact-preserves-superview-layout-margins=(changed ? "false" : "true") -exact-insets-layout-margins-from-safe-area=(changed ? "unset" : "false")
        text "Body" testId="child"
      column testId="physical" -exact-layout-margins=(changed ? "2.5px 0 8" : "unset")
      column testId="plain"
      button "Toggle" press=toggle testId="toggle"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let logical = node_id(&mut engine, "logical");
    let physical = node_id(&mut engine, "physical");
    let child = node_id(&mut engine, "child");
    let plain = node_id(&mut engine, "plain");
    assert!(scene.row::<ViewMargins>(child).is_none());
    assert!(scene.row::<ViewMargins>(plain).is_none());
    let edges = |r: &ViewMargins| [r.top, r.right_or_leading, r.bottom, r.left_or_trailing];
    let row = scene.row::<ViewMargins>(logical).unwrap().0;
    assert_eq!((row.mode, row.preserve, row.from_safe_area), (2, 1, 2));
    assert_eq!(edges(&row), [0., 30., 0., 5.]);
    assert_eq!(scene.row::<ViewMargins>(physical).unwrap().0.mode, 0);
    let frame = node_frame(&mut engine, &scene, "child");
    let node = node_id(&mut engine, "toggle");
    engine.post(exact_engine_api::Event::Press { node });
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    let row = scene.row::<ViewMargins>(logical).unwrap().0;
    assert_eq!((row.mode, row.preserve, row.from_safe_area), (0, 2, 0));
    let row = scene.row::<ViewMargins>(physical).unwrap().0;
    assert_eq!(row.mode, 1);
    assert_eq!(edges(&row), [2.5, 0., 8., 0.]);
    let work = engine.work().unwrap().1;
    assert_eq!(
        (
            work.child_visits,
            work.nodes_measured,
            work.containers_laid_out
        ),
        (0, 0, 0)
    );
    assert_eq!(node_frame(&mut engine, &scene, "child"), frame);
}

#[cfg(exact_native)]
#[test]
fn controller_minimum_is_scoped_to_the_owner_without_allocating_a_view() {
    use exact_scene::{ControllerMargins, ViewMargins};
    let plan = compile(
        r#"
routes nav
  home "/"
component App
  state relaxed = false
  action toggle
    relaxed = !relaxed
  view
    main viewport-fit="cover"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` testId="owner" -exact-respects-system-minimum-layout-margins=(relaxed ? "false" : "unset")
          column testId="child" -exact-layout-margins="3"
          button "Toggle" press=toggle testId="toggle"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let root = node_id(&mut engine, "owner");
    let child = node_id(&mut engine, "child");
    let node = node_id(&mut engine, "toggle");
    let frame = node_frame(&mut engine, &scene, "child");
    for expected in [0, 2, 0] {
        assert_eq!(
            scene.row::<ControllerMargins>(root).unwrap().0.minimum,
            expected
        );
        assert!(scene.row::<ControllerMargins>(child).is_none());
        assert!(scene.row::<ViewMargins>(root).is_none());
        assert_eq!(scene.row::<ViewMargins>(child).unwrap().0.top, 3.);
        assert_eq!(node_frame(&mut engine, &scene, "child"), frame);
        engine.post(exact_engine_api::Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        let work = engine.work().unwrap().1;
        assert_eq!((work.nodes_measured, work.containers_laid_out), (0, 0));
    }
}

#[cfg(exact_native)]
#[test]
fn viewport_fit_belongs_to_the_first_window_root() {
    for (root, child, expected) in [
        ("", "cover", false),
        ("auto", "cover", false),
        ("cover", "auto", true),
        ("contain", "cover", false),
    ] {
        let fit = if root.is_empty() {
            String::new()
        } else {
            format!(r#"viewport-fit="{root}""#)
        };
        let plan = compile(&format!(
            r#"
component App
  view
    main {fit} width="100%" height="100%" testId="document"
      column viewport-fit="{child}" testId="child" -exact-layout-margins="3"
        text "Notes"
"#
        ));
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 844.).viewport())).unwrap();
        let opening = engine.viewport_cover();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            scene.roots().first().copied(),
            Some(node_id(&mut engine, "document"))
        );
        let child_id = node_id(&mut engine, "child");
        assert!(scene.row::<exact_scene::ViewportFit>(child_id).is_none());
        assert_eq!(
            scene
                .row::<exact_scene::ViewMargins>(child_id)
                .unwrap()
                .0
                .top,
            3.
        );
        assert_eq!(
            (opening, engine.viewport_cover()),
            (expected, expected),
            "{root:?} child {child}"
        );
    }
}

#[cfg(exact_native)]
#[test]
fn viewport_fit_changes_only_with_the_document() {
    for (root, expected) in [
        ("", [false, false, false]),
        (
            r#"viewport-fit=(covered ? "cover" : "auto")"#,
            [false, true, false],
        ),
    ] {
        let plan = compile(&format!(
            r#"
component App
  state covered = false
  action toggle
    covered = !covered
  view
    main {root} width="100%" height="100%"
      column viewport-fit=(covered ? "auto" : "cover")
        button testId="toggle" press=toggle
          text "Change fit"
"#
        ));
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 844.).viewport())).unwrap();
        assert!(!engine.viewport_cover());
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let mut observed = [engine.viewport_cover(); 3];
        for value in &mut observed[1..] {
            let node = node_id(&mut engine, "toggle");
            assert_eq!(
                engine.post(exact_engine_api::Event::Press { node }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(
                scene.rows::<exact_scene::ViewportFit>().len(),
                usize::from(!root.is_empty())
            );
            *value = engine.viewport_cover();
        }
        assert_eq!(observed, expected, "{root:?}");
    }
}
