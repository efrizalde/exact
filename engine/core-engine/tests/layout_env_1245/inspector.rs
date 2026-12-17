use super::*;

const SOURCE: &str = r#"
routes nav:
  home "/":
    detail "/detail"
    info "/info"
component App:
  state segment = "Map"
  action follow(url: string):
    nav = push(nav, url)
  action pop:
    nav = back(nav)
  action selectActivities:
    segment = "Activities"
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationSplit="split" testId="sidebar" position="absolute" inset=0:
            header:
              h2 "Library"
            link href="/detail" height=64:
              text "Open landmark"
        if e.name == "detail":
          column navigationKey=`${e.id}` testId="detail" position="absolute" inset=0:
            header:
              h2 "Landmark"
            link href="/info" height=64:
              text "Show Info"
            text "Mountain trail"
        if e.name == "info":
          for l in ["one"] key=l:
            column navigationKey=`${e.id}` navigationPresentation="modal" navigationInspector=true testId="info" position="absolute" inset=0 display="flex" flex-direction="column":
              text "Information"
              button "Close" press=pop
              button "Show activities" press=selectActivities
              text segment
              column flex=1
              text "End of information"
"#;

#[test]
fn keyed_info_is_a_sheet_until_the_host_attaches_it() {
    let plan = compile(SOURCE);
    assert_eq!(
        plan.routes[2].presentation,
        exact_plan::RoutePresentation::Sheet
    );
    assert_eq!(plan.route_inspectors.len(), 1);
    assert_eq!(plan.route_inspectors[0].route.0, 2);
    assert!(!plan.uses_frames_format());
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(1024., 810.).viewport())).unwrap();
    engine.open("/info").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let id = node_id(&mut engine, "info");
    let row = scene
        .entries()
        .into_iter()
        .find(|(e, _)| e.node == id)
        .unwrap()
        .0;
    assert_ne!(row.modal_group, 0);
    assert!(!scene.inert(id));
    assert!(scene.inert(node_id(&mut engine, "sidebar")));
}

#[test]
fn keyed_info_declined_by_an_expanded_host_keeps_the_sheet_until_back() {
    let plan = compile(
        &SOURCE
            .replace("    info \"/info\"", "      info \"/detail/info\"")
            .replace("href=\"/info", "href=\"/detail/info"),
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 810.).viewport())).unwrap();
    engine.open("/detail/info").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let id = node_id(&mut engine, "info");
    let detail = node_id(&mut engine, "detail");
    assert_eq!(
        engine.resize_with_sample(sample_at(1024., 810.)),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    let owner = ContentOwnerId {
        node: id,
        generation: scene.item(id).unwrap().node.generation,
    };
    let row = scene
        .entries()
        .into_iter()
        .find(|(e, _)| e.node == id)
        .unwrap()
        .0;
    assert_ne!(row.modal_group, 0);
    assert_eq!(
        engine.attach_inspector(row.visit, owner, false),
        Verdict::Idle
    );
    assert!(scene.inert(detail) && !scene.inert(id));
    assert_eq!(engine.post(exact_engine_api::Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(engine.url(), "/detail");
    assert!(!scene.inert(detail));
}

#[test]
fn keyed_info_attaches_only_to_its_live_detail_and_back_commits_once() {
    use exact_engine_api::Event;
    let src = SOURCE
        .replace("    info \"/info\"", "      info \"/detail/info\"")
        .replace("href=\"/info", "href=\"/detail/info");
    let plan = compile(&src);
    for action in ["back", "close", "compact", "fold", "reopen"] {
        let mut engine =
            CoreEngine::new(&plan, 1, host(sample_at(1024., 810.).viewport())).unwrap();
        engine.open("/detail/info").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let id = node_id(&mut engine, "info");
        let detail = node_id(&mut engine, "detail");
        let owner = ContentOwnerId {
            node: id,
            generation: scene.item(id).unwrap().node.generation,
        };
        let visit = scene
            .entries()
            .into_iter()
            .find(|(e, _)| e.node == id)
            .unwrap()
            .0
            .visit;
        assert!(scene.inert(detail));
        let stale = ContentOwnerId {
            generation: owner.generation + 1,
            ..owner
        };
        assert_eq!(engine.attach_inspector(visit, stale, true), Verdict::Idle);
        assert_eq!(
            engine.attach_inspector(visit + 1, owner, true),
            Verdict::Idle
        );
        assert_eq!(
            engine.attach_inspector(visit, owner, true),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert!(!scene.inert(detail) && !scene.inert(id));
        assert_eq!(engine.attach_inspector(visit, owner, true), Verdict::Idle);
        assert!(engine.take_revision().unwrap().is_none());
        if matches!(action, "fold" | "reopen") {
            assert_eq!(
                engine.resize_with_sample(sample_at(390., 810.)),
                Verdict::Accepted
            );
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(node_id(&mut engine, "info"), id);
            assert_eq!(scene.item(id).unwrap().node.generation, owner.generation);
            assert!(scene.inert(detail));
            assert_eq!(engine.attach_inspector(visit, owner, true), Verdict::Idle);
            if action == "reopen" {
                assert_eq!(
                    engine.resize_with_sample(sample_at(1024., 810.)),
                    Verdict::Accepted
                );
                sync_snapshot(&mut engine, &mut scene);
                assert_eq!(
                    engine.attach_inspector(visit, owner, true),
                    Verdict::Accepted
                );
                sync_snapshot(&mut engine, &mut scene);
                assert!(!scene.inert(detail));
            }
        }
        if action == "compact" {
            assert_eq!(
                engine.attach_inspector(visit, owner, false),
                Verdict::Accepted
            );
            sync_snapshot(&mut engine, &mut scene);
            assert!(scene.inert(detail));
        }
        let event = if action == "close" {
            Event::DismissModal {
                modal_root_visit: visit,
            }
        } else {
            Event::Back
        };
        assert_eq!(engine.post(event), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            engine.url(),
            if matches!(action, "back" | "reopen") {
                "/"
            } else {
                "/detail"
            }
        );
        assert_eq!(engine.attach_inspector(visit, owner, true), Verdict::Idle);
    }
}

#[test]
fn keyed_modal_without_an_inspector_is_an_ordinary_sheet() {
    use exact_plan::RoutePresentation::{FullScreen, Push, Sheet};

    let source = SOURCE.replace("navigationInspector=true", "");
    for src in [
        source.clone(),
        source.replace("          for l in [\"one\"] key=l:\n", ""),
    ] {
        let plan = compile(&src);
        assert_eq!(plan.routes[2].presentation, Sheet);
        assert!(plan.route_inspectors.is_empty());
        assert_eq!(plan.routes[1].presentation, Push);
    }
    for (src, expected) in [
        (
            source.replace(
                "navigationKey=`${e.id}` navigationPresentation",
                "navigationKey=\"info\" navigationPresentation",
            ),
            Push,
        ),
        (source.replace("navigationPresentation=\"modal\"", ""), Push),
        (
            source.replace("info \"/info\"", "info \"/info\" fullscreen"),
            FullScreen,
        ),
    ] {
        assert_eq!(compile(&src).routes[2].presentation, expected);
    }
}

#[test]
fn keyed_info_requires_a_keyed_sheet_and_unique_valid_routes() {
    for src in [
        SOURCE.replace("navigationPresentation=\"modal\"", ""),
        SOURCE.replace("navigationInspector=true", "navigationInspector=false"),
        SOURCE.replace("for l in", "for e in"),
        SOURCE.replace(
            "navigationKey=`${e.id}` navigationPresentation",
            "navigationKey=\"info\" navigationPresentation",
        ),
    ] {
        assert!(contract::compile(&src).is_err(), "{src}");
    }
    let mut plan = compile(SOURCE);
    plan.route_inspectors.push(plan.route_inspectors[0].clone());
    assert!(Plan::decode(&plan.encode()).is_err());
    plan.route_inspectors.pop();
    for route in [0, 1, 3] {
        plan.route_inspectors[0].route.0 = route;
        assert!(Plan::decode(&plan.encode()).is_err());
    }
}

#[cfg(exact_native)]
#[test]
fn keyed_info_back_guard_survives_sheet_to_inspector_move() {
    let src = SOURCE
        .replace("    info \"/info\"", "      second \"/detail/second\":\n        info \"/detail/second/info\"")
        .replace("            link href=\"/info\"", r#"            link href="/detail/second" height=64:
              text "Go deeper"
        if e.name == "second":
          column navigationKey=`${e.id}` testId="second" position="absolute" inset=0:
            header:
              h2 "Second Landmark"
            link href="/detail/second/info""#)
        .replace("  action pop:", "  action guarded:\n    if segment == \"Activities\":\n      nav = back(nav)\n    else:\n      segment = \"Activities\"\n  action pop:");
    for guard_info in [true, false] {
        let guarded = if guard_info {
            src.replace(
                "button \"Close\" press=pop",
                "button id=\"back\" press=guarded \"Close\"",
            )
        } else {
            src.replace("            link href=\"/detail/second/info\"", "            button id=\"back\" press=guarded \"Leave\"\n            link href=\"/detail/second/info\"")
        };
        let plan = compile(&guarded);
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 810.).viewport())).unwrap();
        engine.attach_app(exact_core_engine::ExactApp::new(plan), true, || {});
        engine.open("/detail/second/info").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let id = node_id(&mut engine, "info");
        let owner = ContentOwnerId {
            node: id,
            generation: scene.item(id).unwrap().node.generation,
        };
        let visit = scene
            .entries()
            .into_iter()
            .find(|(e, _)| e.node == id)
            .unwrap()
            .0
            .visit;
        assert_eq!(
            engine.resize_with_sample(sample_at(1024., 810.)),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            engine.attach_inspector(visit, owner, true),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        let second = node_id(&mut engine, "second");
        let selected = |scene: &Snapshot| {
            let rows = scene.entries();
            let row = rows.into_iter().find(|(e, _)| e.node == second).unwrap().0;
            assert_eq!(row.column, 1);
            assert_ne!(row.back_guarded(), guard_info);
            assert!(!scene.inert(second));
            row.visit
        };
        let original = selected(&scene);
        for target in ["/detail/second/info", "/detail/second"] {
            let entry = scene
                .entries()
                .into_iter()
                .find(|(e, _)| e.visit == visit)
                .unwrap()
                .0;
            assert_eq!(entry.back_guarded(), guard_info);
            assert_eq!(entry.column, 3);
            assert_eq!(engine.post(exact_engine_api::Event::Back), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(engine.url(), target);
            assert_eq!(selected(&scene), original);
        }
    }
}

#[test]
fn keyed_info_replacement_must_establish_its_own_attachment() {
    use exact_engine_api::Event;
    let src = SOURCE
        .replace("    info \"/info\"", "      info \"/detail/info\"")
        .replace("href=\"/info", "href=\"/detail/info")
        .replace("for l in [\"one\"]", "for l in [segment]")
        .replace(
            "press=selectActivities",
            "press=selectActivities testId=\"change\"",
        );
    let plan = compile(&src);
    for attach in [false, true] {
        let mut engine =
            CoreEngine::new(&plan, 1, host(sample_at(1024., 810.).viewport())).unwrap();
        engine.open("/detail/info").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let id = node_id(&mut engine, "info");
        let owner = ContentOwnerId {
            node: id,
            generation: scene.item(id).unwrap().node.generation,
        };
        let visit = scene
            .entries()
            .into_iter()
            .find(|(e, _)| e.node == id)
            .unwrap()
            .0
            .visit;
        assert_eq!(
            engine.attach_inspector(visit, owner, true),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        let node = node_id(&mut engine, "change");
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        let id = node_id(&mut engine, "info");
        let fresh = ContentOwnerId {
            node: id,
            generation: scene.item(id).unwrap().node.generation,
        };
        assert_ne!(owner, fresh);
        let row = scene
            .entries()
            .into_iter()
            .find(|(e, _)| e.visit == visit)
            .unwrap()
            .0;
        assert_eq!(row.node, id);
        assert_ne!(row.modal_group, 0);
        assert_eq!(engine.attach_inspector(visit, owner, true), Verdict::Idle);
        assert_eq!(
            engine.attach_inspector(visit, fresh, attach),
            if attach {
                Verdict::Accepted
            } else {
                Verdict::Idle
            }
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(scene.inert(node_id(&mut engine, "detail")), !attach);
        assert_eq!(engine.post(Event::Back), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(engine.url(), if attach { "/" } else { "/detail" });
    }
}

#[cfg(exact_native)]
#[test]
fn inspector_defaults_preserve_authored_route_and_list_colors() {
    const DEFAULTS: &str = r#"
style Page:
  background-color="-exact-grouped-background"
style ListGround:
  background-color="light-dark(#f2f2f7, #000000)"
"#;
    let grouped = SOURCE
        .replace("    info \"/info\"", "      info \"/detail/info\"")
        .replace("href=\"/info", "href=\"/detail/info")
        .replace("component App:", &format!("{DEFAULTS}\ncomponent App:"))
        .replace(
            "navigationInspector=true",
            "navigationInspector=true navigationScroll=\"form\"",
        )
        .replace(
            "              column flex=1",
            r#"              list id="form" listStyle="inset-grouped" flex=1 testId="form":
                section:
                  text "Map""#,
        );
    for (page, list, expected) in [
        ("", "", 3),
        (r#"background-color="-exact-grouped-background""#, "", 2),
        ("class=Page", "", 2),
        ("", r#"background-color="light-dark(#f2f2f7, #000000)""#, 1),
        ("", "class=ListGround", 1),
        ("class=Page", "class=ListGround", 0),
        (
            r##"background-color=(segment == "Map" ? "#ffeecc" : "#ffaaaa")"##,
            "",
            2,
        ),
    ] {
        let source = grouped
            .replace(
                "navigationInspector=true",
                &format!("navigationInspector=true {page}"),
            )
            .replace("list id=", &format!("list {list} id="));
        let plan = compile(&source);
        let mut engine =
            CoreEngine::new(&plan, 1, host(sample_at(1024., 810.).viewport())).unwrap();
        engine.open("/detail/info").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let info = node_id(&mut engine, "info");
        let list_id = node_id(&mut engine, "form");
        let row = &scene.row::<exact_scene::Chrome>(info).unwrap().0;
        assert_eq!(row.scroll, list_id);
        assert!(scene.row::<exact_scene::Paint>(info).is_some());
        assert!(scene.row::<exact_scene::Paint>(list_id).is_some());
        assert_eq!(row.implicit_backgrounds, expected, "{page} / {list}");
        assert_eq!(
            engine.resize_with_sample(sample_at(390., 810.)),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        let sheet = scene.row::<exact_scene::Chrome>(info).unwrap().0;
        assert_eq!(
            sheet.implicit_backgrounds, expected,
            "sheet {page} / {list}"
        );
    }
}

#[cfg(exact_native)]
#[test]
fn implicit_fills_follow_the_named_scroll_and_the_live_inspector_pair() {
    let source = SOURCE
        .replace("    info \"/info\"", "      info \"/detail/info\"")
        .replace("href=\"/info", "href=\"/detail/info")
        .replace("navigationInspector=true", "navigationInspector=true navigationScroll=\"form\"")
        .replace("press=selectActivities", "press=selectActivities testId=\"change\"")
        .replace("              column flex=1", r#"              if segment == "Map":
                list id="form" listStyle="inset-grouped" flex=1 testId="map":
                  section:
                    text "Map"
              else:
                list id="form" listStyle="inset-grouped" background-color="red" flex=1 testId="activities":
                  section:
                    text "Activities""#);
    for inspector in [true, false] {
        let plan = compile(&source.replace(
            "navigationInspector=true",
            if inspector {
                "navigationInspector=true"
            } else {
                ""
            },
        ));
        let mut engine =
            CoreEngine::new(&plan, 1, host(sample_at(1024., 810.).viewport())).unwrap();
        engine.open("/detail/info").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let info = node_id(&mut engine, "info");
        let check = |scene: &Snapshot, scroll, expected| {
            let row = scene.row::<exact_scene::Chrome>(info).unwrap().0;
            assert_eq!(row.scroll, scroll);
            assert_eq!(
                row.implicit_backgrounds,
                if inspector { expected } else { 0 }
            );
        };
        check(&scene, node_id(&mut engine, "map"), 3);
        let node = node_id(&mut engine, "change");
        assert_eq!(
            engine.post(exact_engine_api::Event::Press { node }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        check(&scene, node_id(&mut engine, "activities"), 1);
        for width in [390., 1024.] {
            assert_eq!(
                engine.resize_with_sample(sample_at(width, 810.)),
                Verdict::Accepted
            );
            sync_snapshot(&mut engine, &mut scene);
            check(&scene, node_id(&mut engine, "activities"), 1);
        }
    }
}

#[cfg(exact_native)]
#[test]
fn split_defaults_follow_the_primary_list_without_an_inspector() {
    let base = SOURCE
        .replace("navigationInspector=true", "")
        .replace(
            "navigationSplit=\"split\"",
            "navigationSplit=\"split\" navigationScroll=\"pages\"",
        )
        .replace(
            r#"            link href="/detail" height=64:
              text "Open landmark""#,
            r#"            list id="pages" listStyle="inset-grouped" flex=1 testId="pages":
              section:
                link href="/detail" height=64:
                  text "Open landmark""#,
        );
    for (page, list, expected) in [
        ("", "", 3),
        (r#"background-color="-exact-grouped-background""#, "", 2),
        ("", r#"background-color="-exact-grouped-background""#, 1),
        ("class=Fill", "class=Fill", 0),
    ] {
        let source = base
            .replace(
                "component App:",
                "style Fill:\n  background-color=\"-exact-grouped-background\"\ncomponent App:",
            )
            .replace("navigationSplit=", &format!("{page} navigationSplit="))
            .replace("listStyle=", &format!("{list} listStyle="));
        let plan = compile(&source);
        assert!(plan.route_inspectors.is_empty());
        let mut engine =
            CoreEngine::new(&plan, 1, host(sample_at(1024., 810.).viewport())).unwrap();
        engine.open("/detail").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let root = node_id(&mut engine, "sidebar");
        let pages = node_id(&mut engine, "pages");
        let row = scene.row::<exact_scene::Chrome>(root).unwrap().0;
        assert_eq!(row.scroll, pages);
        assert_eq!(row.implicit_backgrounds, expected, "{page} / {list}");
        let detail = node_id(&mut engine, "detail");
        assert_eq!(
            scene
                .row::<exact_scene::Chrome>(detail)
                .unwrap()
                .0
                .implicit_backgrounds,
            0
        );
    }
}

#[test]
fn mounted_presentation_controls_both_the_scene_and_the_pane_bounds() {
    use exact_scene::Presentation::{FullScreen, Push, Sheet};
    let source = r#"
routes nav:
  home "/":
    checkout "/checkout" ROUTE detents="STOPS"
component App:
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` testId="storefront":
            text "Store"
        if e.name == "checkout":
          column navigationKey=`${e.id}` navigationPresentation="REQUEST" position="absolute" inset=0 testId="checkout":
            text "Checkout"
"#;
    for (route, stops, request, width, expected) in [
        ("modal", "large", "fullscreen", 402., FullScreen),
        ("modal-on-compact", "large", "push", 402., Push),
        ("modal-on-compact", "large", "modal", 980., Sheet),
        ("modal", "fit-content,large", "fullscreen", 402., FullScreen),
    ] {
        let plan = compile(
            &source
                .replace("ROUTE", route)
                .replace("STOPS", stops)
                .replace("REQUEST", request),
        );
        let mut engine =
            CoreEngine::new(&plan, 1, host(sample_at(width, 874.).viewport())).unwrap();
        engine.open("/checkout").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let id = node_id(&mut engine, "checkout");
        let entry = scene
            .entries()
            .into_iter()
            .find(|(e, _)| e.node == id)
            .unwrap()
            .0;
        assert_eq!(entry.presentation, expected as u32);
        assert_eq!(entry.modal_group == 0, request == "push");
        assert!(scene.inert(node_id(&mut engine, "storefront")));
        if entry.modal_group != 0 {
            engine.set_modal_container_bounds(entry.modal_group, 320., 600.);
            sync_snapshot(&mut engine, &mut scene);
            let (_, _, w, h) = node_frame(&mut engine, &scene, "checkout");
            assert_eq!((w, h), (320., 600.), "{route} {request} {stops}");
        }
    }
}

#[cfg(exact_native)]
#[test]
fn inspector_sheet_can_extend_the_list_without_giving_up_scroll_clearance() {
    let source = r#"
routes nav
  home "/"
    info "/info"
component App
  action pop
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="pop" viewport-fit="cover" interactive-widget="resizes-visual" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "info"
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationInspector=true navigationScroll="form" testId="pane" position="absolute" inset=0 display="flex" flex-direction="column" PANE
            column height=81 testId="picker"
            list id="form" testId="form" listStyle="inset-grouped" flex=1 min-height=0 LIST
              section
                column height=750
        else
          column navigationKey=`${e.id}` position="absolute" inset=0
"#;
    let edge = r#"-exact-safe-area-ignore="container bottom""#;
    for (pane, list, height, overlap, reach) in [
        ("", "", 555., 0., 34.),
        (edge, "", 589., 34., 0.),
        ("", edge, 589., 0., 0.),
    ] {
        let plan = compile(&source.replace("PANE", pane).replace("LIST", list));
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(466., 678.).viewport())).unwrap();
        engine.open("/info").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let owner = mounted(&mut engine, &scene, "pane");
        let report = OwnerSample {
            width: 450.,
            height: 670.,
            cover: 0,
            safe_area: SafeAreaInsets {
                top: 0.,
                right: 76.,
                bottom: 34.,
                left: 0.,
            },
        };
        for (keyboard, expected) in [
            (0., Verdict::Accepted),
            (210., Verdict::Idle),
            (0., Verdict::Idle),
        ] {
            assert_eq!(
                engine.update_controller(owner, report, Some(keyboard), [16., 16.]),
                expected
            );
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(
                node_frame(&mut engine, &scene, "picker"),
                (0., 0., 374., 81.)
            );
            assert_eq!(
                node_frame(&mut engine, &scene, "form"),
                (0., 81., 374., height)
            );
            let form = mounted(&mut engine, &scene, "form");
            let terms = engine
                .scroll_terms(scene.header.revision, form.node)
                .unwrap();
            assert_eq!(terms.overlap.bottom, overlap);
            assert_eq!(terms.reach.bottom, reach);
            assert_eq!(terms.keyboard.bottom, keyboard);
            assert_eq!(engine.local_safe_area(form).unwrap().bottom, 34. - reach);
        }
    }
}

#[test]
fn compact_host_keeps_the_full_detail_without_overriding_authored_breakpoints() {
    let landscape = sample_at(667., 375.);
    let mut compact = landscape;
    compact.preferences |= 1 << 30;
    let mut divided = duo_poses().0;
    divided.preferences |= 1 << 30;
    for (source, expected) in [
        (SOURCE.to_string(), 667.),
        (
            SOURCE
                .replace(r#" navigationSplit="split""#, "")
                .replace(r#"home "/":"#, r#"home "/" split minWidth=600:"#),
            347.,
        ),
    ] {
        let plan = compile(&source);
        let mut engine = CoreEngine::new(&plan, 1, host(landscape.viewport())).unwrap();
        engine.open("/detail").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let id = node_id(&mut engine, "detail");
        for (sample, width) in [
            (landscape, 347.),
            (compact, expected),
            (landscape, 347.),
            (sample_at(375., 667.), 375.),
            (compact, expected),
            (divided, 455.),
            (compact, expected),
        ] {
            assert!(matches!(
                engine.resize_with_sample(sample),
                Verdict::Accepted | Verdict::Idle
            ));
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(node_id(&mut engine, "detail"), id);
            assert_eq!(node_frame(&mut engine, &scene, "detail").2, width);
            assert_eq!(engine.resize_with_sample(sample), Verdict::Idle);
        }
    }
}
