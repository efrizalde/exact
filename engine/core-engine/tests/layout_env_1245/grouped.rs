use super::*;
use exact_kernel_style::style::metrics::Column;

fn uikit_links() -> exact_core_plan::Links {
    use exact_core_plan::{native_tables::NativeTables, AdmissionHost};

    // UIKit uses shared metrics. A portable native test selects UIKit through the iOS column.
    let column = if cfg!(exact_native) && AdmissionHost::CURRENT == AdmissionHost::Portable {
        Column::Ios
    } else {
        Column::Web
    };
    exact_core_plan::Links {
        #[cfg(exact_native)]
        native: Some(&const { NativeTables::select::<{ u8::MAX }>() }),
        #[cfg(not(exact_native))]
        native: Some(&NativeTables::UIKIT_TEST),
        ..exact_core_link::DYNAMIC.in_column(column)
    }
}

fn press_toggle(engine: &mut CoreEngine) {
    let node = node_id(engine, "toggle");
    assert_eq!(
        engine.post(exact_engine_api::Event::Press { node }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
}

fn list(style: &str, attrs: &str) -> (CoreEngine, Snapshot, ContentOwnerId) {
    list_in(style, attrs, Column::Web)
}

fn list_in(style: &str, attrs: &str, column: Column) -> (CoreEngine, Snapshot, ContentOwnerId) {
    let projection = if style.is_empty() {
        String::new()
    } else {
        format!(r#"listStyle="{style}""#)
    };
    let plan = compile(&format!(
        r#"
routes nav:
  home "/"
style Sum = Tint with:
  padding=(6 + 6)
style Edges:
  padding=12
style Flush:
  padding-right=0
style Tint:
  background-color="white"
style Cards:
  listStyle="inset-grouped"
style FlushCards:
  listStyle="inset-grouped"
  padding-right=0
component App:
  state custom = false
  action toggle:
    custom = !custom
  view:
    main viewport-fit="cover" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${{e.id}}` position="absolute" inset=0 testId="owner":
          list {projection} height=300 testId="list" {attrs}:
            section:
              row min-height=52 testId="row":
                text "Mount Fuji"
          list listStyle="none" class=(custom ? FlushCards : Cards) display="flex" height=120 overflow-x="scroll" overflow-y="hidden" testId="favorites":
            for i in range(3) key=i:
              view width=200 height=100 flex-shrink=0
          button "Toggle" testId="toggle" press=toggle
"#
    ));
    let mut inputs = host(sample_at(466., 678.).viewport());
    inputs.column = column;
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    (engine, scene, owner)
}

#[test]
fn grouped_list_pays_the_remaining_sides_once_inside_its_width() {
    for (style, attrs) in [
        ("inset-grouped", r#"width="100%""#),
        ("inset-grouped", r#"width="100%" cardInset=8"#),
        ("grouped", r#"width="100%""#),
        ("plain", r#"width="100%""#),
        ("", r#"width="100%" class=Cards"#),
    ] {
        let (mut engine, mut scene, owner) = list(style, attrs);
        let port = node_id(&mut engine, "list");
        let initial = node_frame(&mut engine, &scene, "row").2;
        for (cover, left, right) in [
            (1, 0., 84.),
            (1, 84., 0.),
            (1, 12., 42.),
            (0, 0., 84.),
            (1, 0., 0.),
        ] {
            let report = OwnerSample {
                width: 466.,
                height: 678.,
                cover,
                safe_area: SafeAreaInsets {
                    left,
                    right,
                    top: 106.,
                    bottom: 34.,
                },
            };
            assert!(matches!(
                engine.update_owner(owner, Some(report)),
                Verdict::Accepted | Verdict::Idle
            ));
            sync_snapshot(&mut engine, &mut scene);
            let clearance = engine
                .scroll_clearance(scene.header.revision, port)
                .unwrap();
            let expected = if cover == 1 { [left, right] } else { [0., 0.] };
            assert_eq!(
                [clearance.credit.left, clearance.credit.right],
                expected,
                "{style}"
            );
            assert_eq!([clearance.padding.left, clearance.padding.right], expected);
            assert_eq!([clearance.padding.top, clearance.padding.bottom], [0., 0.]);
            assert_eq!(
                node_frame(&mut engine, &scene, "list").2,
                if cover == 1 {
                    466.
                } else {
                    466. - left - right
                }
            );
            assert_eq!(
                node_frame(&mut engine, &scene, "row").2,
                initial - left - right
            );
            if cover == 1 {
                let mut moved = report;
                moved.safe_area.top = 54.;
                assert_eq!(engine.update_owner(owner, Some(moved)), Verdict::Idle);
                assert_eq!(
                    engine
                        .scroll_terms(scene.header.revision, port)
                        .unwrap()
                        .overlap
                        .top,
                    54.
                );
                assert!(engine.take_revision().unwrap().is_none());
            }
            let favorites = node_id(&mut engine, "favorites");
            let edges = engine
                .scroll_clearance(scene.header.revision, favorites)
                .unwrap();
            assert_eq!([edges.padding.left, edges.padding.right], [0., 0.]);
            assert_eq!(
                scene
                    .row::<exact_scene::ScrollExtent>(favorites)
                    .unwrap()
                    .0
                    .width,
                600.
            );
            let port_width = scene.item(port).unwrap().node.width;
            if let Some((extent, _)) = scene.row::<exact_scene::ScrollExtent>(port) {
                assert!(extent.width <= port_width);
            }
        }
    }
}

#[test]
fn grouped_authored_class_and_side_take_precedence() {
    for (attrs, padding, credit) in [
        ("class=Edges width=300", [12., 12.], [0., 0.]),
        (r#"min-width="100%""#, [30., 84.], [30., 84.]),
        (
            r#"width=300 box-sizing="content-box""#,
            [30., 0.],
            [30., 0.],
        ),
        ("padding-inline=9", [9., 9.], [0., 0.]),
        ("padding-left=5", [5., 84.], [0., 84.]),
        ("padding-right=0", [30., 0.], [30., 0.]),
        (
            "margin-left=11 margin-right=17 width=438",
            [19., 67.],
            [19., 67.],
        ),
    ] {
        let (mut engine, mut scene, owner) = list("inset-grouped", attrs);
        let report = OwnerSample {
            width: 466.,
            height: 678.,
            cover: 1,
            safe_area: SafeAreaInsets {
                left: 30.,
                right: 84.,
                ..Default::default()
            },
        };
        assert!(matches!(
            engine.update_owner(owner, Some(report)),
            Verdict::Idle | Verdict::Accepted
        ));
        sync_snapshot(&mut engine, &mut scene);
        let port = node_id(&mut engine, "list");
        let edges = engine
            .scroll_clearance(scene.header.revision, port)
            .unwrap();
        assert_eq!(
            [edges.padding.left, edges.padding.right],
            padding,
            "{attrs}"
        );
        assert_eq!([edges.credit.left, edges.credit.right], credit, "{attrs}");
        let (_, _, width, height) = node_frame(&mut engine, &scene, "list");
        match attrs {
            "class=Edges width=300" => assert_eq!((width, height), (324., 324.)),
            r#"min-width="100%""# => assert_eq!(width, 466.),
            r#"width=300 box-sizing="content-box""# => assert_eq!(width, 330.),
            _ => {}
        }
    }
}

#[test]
fn grouped_list_reinstates_defaults_when_a_class_drops_its_padding() {
    for (style, attrs, custom_padding, custom_width) in [
        (
            "inset-grouped",
            r#"width="100%" class=(custom ? Sum : Tint)"#,
            [12., 12.],
            490.,
        ),
        (
            "inset-grouped",
            r#"width="100%" class=(!custom ? Tint : Sum)"#,
            [12., 12.],
            490.,
        ),
        (
            "",
            r#"width="100%" class=(custom ? FlushCards : Cards)"#,
            [0., 0.],
            466.,
        ),
        (
            "inset-grouped",
            r#"width="100%" class=(!custom ? Tint : Flush)"#,
            [0., 0.],
            466.,
        ),
        (
            "inset-grouped",
            r#"width="100%" class=(custom ? Flush : Tint)"#,
            [0., 0.],
            466.,
        ),
        (
            "inset-grouped",
            r#"width="100%" class=(custom ? Edges : Tint)"#,
            [12., 12.],
            490.,
        ),
    ] {
        let (mut engine, mut scene, owner) = list(style, attrs);
        let port = node_id(&mut engine, "list");
        let report = OwnerSample {
            width: 466.,
            height: 678.,
            cover: 1,
            safe_area: SafeAreaInsets {
                right: 84.,
                ..Default::default()
            },
        };
        assert!(matches!(
            engine.update_owner(owner, Some(report)),
            Verdict::Accepted | Verdict::Idle
        ));
        for step in 0..3 {
            let custom = step == 1;
            if step > 0 {
                press_toggle(&mut engine);
            }
            sync_snapshot(&mut engine, &mut scene);
            let edge = engine
                .scroll_clearance(scene.header.revision, port)
                .unwrap();
            let padding = if custom { custom_padding } else { [0., 84.] };
            assert_eq!(
                [edge.padding.left, edge.padding.right],
                padding,
                "{attrs} custom={custom}"
            );
            assert_eq!(edge.credit.right, if custom { 0. } else { 84. });
            let width = scene.item(port).unwrap().node.width;
            assert_eq!(width, if custom { custom_width } else { 466. });
            if let Some((extent, _)) = scene.row::<exact_scene::ScrollExtent>(port) {
                assert!(extent.width <= width);
            }
        }
    }
}

#[test]
fn grouped_class_padding_keeps_one_class_origin_and_refuses_computed_lists() {
    for (choice, origin) in [
        ("custom ? Sum : Tint", "class:Sum/Tint"),
        ("!custom ? Tint : Sum", "class:Tint/Sum"),
    ] {
        let src = format!(
            r#"
style Tint:
  background-color="white"
style Sum = Tint with:
  padding=(6 + 6)
component App:
  state custom = false
  view:
    main viewport-fit="cover":
      list listStyle="inset-grouped" class=({choice}) width="100%":
        section:
          row:
            text "Mount Fuji"
"#
        );
        let (plan, map) =
            contract::compile_path_source_mapped(std::path::Path::new("app.contract"), &src)
                .unwrap();
        let json: serde_json::Value = serde_json::from_str(&map.json(&plan.encode())).unwrap();
        let nodes = json["nodes"].as_array().unwrap();
        for side in ["padding_left", "padding_right"] {
            let origins = nodes
                .iter()
                .filter_map(|node| node["bindings"].as_array())
                .flatten()
                .filter(|row| row["row"] == side)
                .filter_map(|row| row["origin"].as_str())
                .filter(|s| s.starts_with("class:"))
                .collect::<Vec<_>>();
            assert_eq!(origins, [origin]);
        }
        let refused = src.replace("(6 + 6)", r#"("6px " + "8px")"#);
        assert_eq!(
            contract::compile(&refused).err().unwrap().id,
            "lower-css-shorthand"
        );
        for overridden in [src, refused] {
            let explicit = overridden.replace("list listStyle", "list padding=9 listStyle");
            let (plan, map) = contract::compile_path_source_mapped(
                std::path::Path::new("app.contract"),
                &explicit,
            )
            .unwrap();
            let json: serde_json::Value = serde_json::from_str(&map.json(&plan.encode())).unwrap();
            assert!(!json["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|node| node["bindings"].as_array())
                .flatten()
                .any(|row| row["origin"] == origin
                    && row["row"]
                        .as_str()
                        .is_some_and(|name| name.starts_with("padding_"))));
        }
    }
}

#[test]
fn inset_cards_follow_the_current_controllers_physical_minimum_margins() {
    // UIKit's release product uses the web metric column.
    for column in [Column::Web, Column::Ios] {
        check_controller_margins(column);
    }
}

fn check_controller_margins(column: Column) {
    let (mut engine, mut scene, owner) = list_in("inset-grouped", r#"width="100%""#, column);
    let port = node_id(&mut engine, "list");
    let mut report = OwnerSample {
        width: 466.,
        height: 678.,
        cover: 1,
        safe_area: SafeAreaInsets {
            left: 0.,
            right: 84.,
            top: 106.,
            bottom: 34.,
        },
    };
    let default_width = node_frame(&mut engine, &scene, "row").2;
    assert_eq!(default_width, 434.);
    for (width, margins, expected) in [
        (466., [20., 0.], 362.),
        (951., [20., 0.], 847.),
        (466., [20., 0.], 362.),
        (466., [0., 20.], 362.),
        (466., [0., 0.], 382.),
    ] {
        report.width = width;
        let result = engine.update_controller(owner, report, None, margins);
        assert_eq!(result, Verdict::Accepted, "{width} {margins:?}");
        sync_snapshot(&mut engine, &mut scene);
        let row = node_frame(&mut engine, &scene, "row");
        assert_eq!(row.2, expected, "{width} {margins:?}, {result:?}");
        assert_eq!(
            scene.window_frame(node_id(&mut engine, "row")).unwrap().0,
            margins[0],
            "{width} {margins:?}, {result:?}"
        );
        let clearance = engine
            .scroll_clearance(scene.header.revision, port)
            .unwrap();
        assert_eq!([clearance.credit.left, clearance.credit.right], [0., 84.]);
        assert_eq!(
            engine.update_controller(owner, report, None, margins),
            Verdict::Idle
        );
    }
    for sides in [[-1., 0.], [0., f32::NAN], [f32::INFINITY, 0.]] {
        assert_eq!(
            engine.update_controller(owner, report, None, sides),
            Verdict::AppRefused
        );
    }
    report.safe_area.top = 47.;
    assert_eq!(
        engine.update_controller(owner, report, None, [0., 0.]),
        Verdict::Idle
    );
    assert_eq!(engine.update_owner(owner, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_frame(&mut engine, &scene, "row").2, default_width);
}

#[test]
fn inset_section_labels_follow_the_card_and_keep_authored_edges() {
    let plan = compile(
        r#"
routes nav:
  home "/"
component App:
  view:
    main viewport-fit="cover" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="owner":
          list listStyle="inset-grouped" width="100%" height=480:
            section:
              header position="sticky" top=0 testId="header":
                text "Metadata" testId="heading"
              row:
                text "Map" testId="label"
              footer testId="footer":
                text "Notes below" testId="note"
            section:
              header padding-left=7 testId="custom":
                text "Choices" testId="override"
              row:
                text "More"
"#,
    );
    let mut inputs = host(sample_at(466., 678.).viewport());
    inputs.column = Column::Ios;
    let links = uikit_links();
    let mut engine = CoreEngine::product(&plan, 1, inputs, links).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let report = OwnerSample {
        width: 466.,
        height: 678.,
        cover: 1,
        safe_area: SafeAreaInsets {
            left: 0.,
            right: 84.,
            top: 0.,
            bottom: 34.,
        },
    };
    for margins in [Some([20., 0.]), Some([0., 20.]), Some([16., 16.]), None] {
        if let Some(sides) = margins {
            assert_eq!(
                engine.update_controller(owner, report, None, sides),
                Verdict::Accepted
            );
        } else {
            assert_eq!(engine.update_owner(owner, None), Verdict::Accepted);
        }
        sync_snapshot(&mut engine, &mut scene);
        let [left, right] = margins.unwrap_or([16., 16.]);
        for (parent, text, start) in [
            ("header", "heading", left + 20.),
            ("footer", "note", left + 20.),
            ("custom", "override", 7.),
        ] {
            let frame = node_frame(&mut engine, &scene, parent);
            let (x, _, w, _) = node_frame(&mut engine, &scene, text);
            assert_eq!(x, start, "{text} at {margins:?}");
            assert_eq!(
                frame.2 - x - w,
                right + 20.,
                "{text} trailing at {margins:?}"
            );
        }
        assert_eq!(node_frame(&mut engine, &scene, "label").0, 20.);
        if let Some(sides) = margins {
            assert_eq!(
                engine.update_controller(owner, report, None, sides),
                Verdict::Idle
            );
        }
    }
}

#[test]
fn ordinary_lists_ignore_reported_controller_minimums() {
    for (column, style) in [
        (Column::Web, "grouped"),
        (Column::Ios, "grouped"),
        (Column::Ios, "plain"),
    ] {
        let (mut engine, mut scene, owner) = list_in(style, r#"width="100%""#, column);
        let initial = node_frame(&mut engine, &scene, "row");
        let report = OwnerSample {
            width: 466.,
            height: 678.,
            cover: 1,
            ..Default::default()
        };
        assert!(matches!(
            engine.update_controller(owner, report, None, [20., 0.]),
            Verdict::Accepted | Verdict::Idle
        ));
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            node_frame(&mut engine, &scene, "row"),
            initial,
            "{column:?} {style}"
        );
    }
}

#[test]
fn controller_starts_a_headerless_first_section_at_the_list_origin() {
    for style in ["inset-grouped", "grouped"] {
        for (attrs, start) in [("", 0.), ("margin-top=12", 12.), ("class=Space", 7.)] {
            let plan = compile(&format!(
                r#"
routes nav:
  home "/"
style Space:
  margin-top=7
component App:
  view:
    main viewport-fit="cover" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${{e.id}}` position="absolute" inset=0 testId="owner":
          list listStyle="{style}" height=400 testId="list":
            section testId="first" {attrs}:
              row min-height=52:
                text "Mount Fuji"
            section testId="second":
              row min-height=52:
                text "Mount Everest"
"#
            ));
            let mut engine =
                CoreEngine::new(&plan, 1, host(sample_at(466., 678.).viewport())).unwrap();
            engine.open("/").unwrap();
            let mut scene = Snapshot::default();
            sync_snapshot(&mut engine, &mut scene);
            let owner = mounted(&mut engine, &scene, "owner");
            let port = node_id(&mut engine, "list");
            let first = node_id(&mut engine, "first");
            let second = node_id(&mut engine, "second");
            let positions = |s: &Snapshot| {
                let a = s.window_frame(first).unwrap();
                let b = s.window_frame(second).unwrap();
                (a.1 - s.window_frame(port).unwrap().1, b.1 - a.1 - a.3)
            };
            let original = positions(&scene);
            assert_eq!(
                original,
                (if attrs.is_empty() { 35.328125 } else { start }, 35.)
            );
            let report = OwnerSample {
                width: 466.,
                height: 678.,
                cover: 1,
                safe_area: SafeAreaInsets {
                    top: 82.,
                    ..Default::default()
                },
            };
            let result = engine.update_controller(owner, report, None, [20., 0.]);
            assert!(matches!(result, Verdict::Accepted | Verdict::Idle));
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(
                positions(&scene),
                (start, original.1),
                "{style} {attrs}, initial {original:?}"
            );
            assert!(matches!(
                engine.update_owner(owner, Some(report)),
                Verdict::Accepted | Verdict::Idle
            ));
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(positions(&scene), original);
        }
    }
}

#[test]
fn keyboard_dismissal_follows_the_scroll_owner_through_edits() {
    for (mode, code) in [
        ("on-drag", 1),
        ("interactive", 2),
        ("on-drag-with-accessory", 3),
        ("interactive-with-accessory", 4),
    ] {
        let attrs = format!(r#"keyboardDismissMode=(custom ? "none" : "{mode}")"#);
        let (mut engine, mut scene, _) = list_in("inset-grouped", &attrs, Column::Ios);
        let port = node_id(&mut engine, "list");
        let other = node_id(&mut engine, "favorites");
        for step in 0..3 {
            if step != 0 {
                press_toggle(&mut engine);
                sync_snapshot(&mut engine, &mut scene);
            }
            let extent = scene.row::<exact_scene::ScrollExtent>(port);
            if step == 1 {
                assert!(extent.is_none(), "short list returned to the default");
            } else {
                let (row, _) = extent.expect("short lists also carry keyboard dismissal");
                assert_eq!(
                    (row.width, row.height, row.keyboard_dismissal),
                    (0., 0., code)
                );
            }
            let (row, _) = scene.row::<exact_scene::ScrollExtent>(other).unwrap();
            assert!(row.width > 0.);
            assert_eq!(row.keyboard_dismissal, 0);
        }
    }
}

#[test]
fn pinned_section_headers_follow_the_resolved_top_edge() {
    let plan = compile(
        r#"
routes nav:
  home "/"
component App:
  state pinned = true
  action toggle:
    pinned = !pinned
  view:
    column flex=1:
      list listStyle="inset-grouped" height=200 testId="list":
        section:
          header position=(pinned ? "sticky" : "static") top=0 testId="first":
            text "First"
          row min-height=240:
            text "One"
        section:
          header testId="ordinary":
            text "Ordinary"
          row min-height=120:
            text "Two"
        section:
          header position="sticky" top=(pinned ? 12 : 0) testId="third":
            text "Third"
          row min-height=180:
            text "Three"
        section:
          header position="sticky" testId="automatic":
            text "Automatic"
          row min-height=130:
            text "Four"
      button "Toggle" testId="toggle" press=toggle
"#,
    );
    let mut inputs = host(sample_at(466., 678.).viewport());
    inputs.column = Column::Ios;
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut natural = None;
    for step in 0..3 {
        if step != 0 {
            press_toggle(&mut engine);
        }
        sync_snapshot(&mut engine, &mut scene);
        let frame = node_frame(&mut engine, &scene, "first");
        assert_eq!(frame, *natural.get_or_insert(frame));
        for (name, expected) in [
            ("first", step != 1),
            ("ordinary", false),
            ("third", step == 1),
            ("automatic", false),
        ] {
            let id = node_id(&mut engine, name);
            let flags = scene.item(id).unwrap().node.flags;
            assert_eq!(
                flags & exact_scene::flag::STICKYTOPHEADER != 0,
                expected,
                "{name} at step {step}"
            );
        }
    }
}

#[test]
fn reorder_list_publishes_credited_padding_and_document_rows_together() {
    let plan = compile(
        r#"
component App
  state rows = range(40)
  view
    main viewport-fit="cover" width="100%" height="100%"
      list id="cards" testId="cards" virtualized=true listStyle="none" estimated-item-height=40 height=400 width="100%" box-sizing="border-box" padding-top="max(110px, env(safe-area-inset-top))"
        for i in rows key=`r${i}`
          row height=40 testId=`card-${i}`
            box reorderFor="cards" width=24 height=24
            text `Card ${i}`
"#,
    );
    let mut sample = sample_at(360., 400.);
    let mut inputs = host(sample.viewport());
    inputs.column = Column::Ios;
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let list = node_id(&mut engine, "cards");
    #[cfg(exact_native)]
    {
        let record = &scene.row::<exact_scene::Reorder>(list).unwrap().0;
        assert_eq!((record.index, record.first_y), (40, 0.));
    }
    let revision = scene.header.revision;
    for top in [64., 96., 0.] {
        sample.safe_area.top = top;
        assert_eq!(engine.resize_with_sample(sample), Verdict::Idle);
        assert!(engine.take_revision().unwrap().is_none());
        let clearance = engine.scroll_clearance(revision, list).unwrap();
        assert_eq!(clearance.credit.top, top);
        assert_eq!(clearance.padding.top, 110.);
        for (card, y) in [("card-0", 110.), ("card-1", 150.)] {
            // The virtual list owns the wrapper that supplies the drag slot.
            let row = scene.parent(node_id(&mut engine, card)).unwrap();
            assert_eq!(scene.parent(row), Some(list));
            assert_eq!(scene.item(row).unwrap().node.y, y);
            #[cfg(exact_native)]
            assert_eq!(
                scene.row::<exact_scene::Reorder>(row).unwrap().0.row_node,
                row
            );
        }
    }
}

#[cfg(exact_native)]
#[test]
fn empty_reorder_target_tracks_the_first_slot_through_safe_area_changes() {
    let plan = compile(
        r#"
component App
  state rows = range(1)
  state empty = range(0)
  state dropped = ""
  action drop(item: string, before: option<string>, event: ReorderEvent)
    dropped = item
  view
    main viewport-fit="cover" width="100%" height="100%"
      list id="todo" testId="todo" virtualized=true reorderGroup="board" reorderdrop=drop listStyle="none" estimated-item-height=40 height=180 width="100%" box-sizing="border-box" border-top-width=3 border-top-color="red" border-top-style="solid" padding-top=12 padding-bottom=7
        for i in rows key=`r${i}`
          row height=40 testId="first"
            box reorderFor="todo" width=24 height=24
      list id="done" testId="done" virtualized=true reorderGroup="board" reorderdrop=drop listStyle="none" estimated-item-height=40 height=180 width="100%" box-sizing="border-box" border-top-width=3 border-top-color="red" border-top-style="solid" padding-top="max(12px, env(safe-area-inset-top))" padding-bottom=7
        for i in empty key=`r${i}`
          row height=40
            box reorderFor="done" width=24 height=24
"#,
    );
    let mut sample = sample_at(360., 400.);
    let mut inputs = host(sample.viewport());
    inputs.column = Column::Ios;
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let list = node_id(&mut engine, "done");
    let source = node_id(&mut engine, "todo");
    let wrapper = scene.parent(node_id(&mut engine, "first")).unwrap();
    // The populated list stays fixed. Only the empty destination reads the moving edge.
    for (top, expected) in [(0., 15.), (64.5, 67.5), (96., 99.), (0., 15.)] {
        sample.safe_area.top = top;
        let verdict = engine.resize_with_sample(sample);
        assert!(matches!(verdict, Verdict::Accepted | Verdict::Idle));
        sync_snapshot(&mut engine, &mut scene);
        let record = &scene.row::<exact_scene::Reorder>(list).unwrap().0;
        assert_eq!(record.index, 0);
        assert_eq!(record.first_y, expected);
        let source = &scene.row::<exact_scene::Reorder>(source).unwrap().0;
        assert_eq!((source.index, source.first_y), (1, 0.));
        assert_eq!(scene.item(wrapper).unwrap().node.y, 15.);
        assert_eq!(engine.resize_with_sample(sample), Verdict::Idle);
        assert!(engine.take_revision().unwrap().is_none());
    }
}

const ROUTE_SCROLL: &str = r#"
routes nav:
  home "/"
style Flush:
  padding-right=0
style Ordinary:
  background-color="white"
component App:
  state custom = false
  action toggle:
    custom = !custom
  view:
    main navigationKey=`${top(nav).id}` viewport-fit="cover" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` navigationScroll="photos" position="absolute" inset=0 testId="owner":
          scroll id="photos" testId="port" width="100%" height=300 class=(custom ? Flush : Ordinary):
            column padding-left=26 padding-right=26:
              view testId="cards" height=500
          scroll id="other" testId="other" height=80:
            view width=900 height=60
          button "Toggle" testId="toggle" press=toggle
"#;

#[test]
fn dynamic_fit_keeps_primary_and_grouped_documents_inside_the_same_safe_width() {
    let source = ROUTE_SCROLL
        .replace(
            r#"viewport-fit="cover""#,
            r#"viewport-fit=(custom ? "cover" : "auto")"#,
        )
        .replace("class=(custom ? Flush : Ordinary)", "padding-top=9");
    let grouped = source
        .replace(
            "scroll id=\"photos\"",
            "list listStyle=\"plain\" id=\"photos\"",
        )
        .replace("column padding-left=26 padding-right=26:", "section:")
        .replace("view testId=", "row testId=");
    for (source, column) in [
        (&source, Column::Web),
        (&source, Column::Ios),
        (&grouped, Column::Ios),
    ] {
        let plan = compile(source);
        let mut inputs = host(sample_at(412., 678.).viewport());
        inputs.column = column;
        let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let owner = mounted(&mut engine, &scene, "owner");
        let port = node_id(&mut engine, "port");
        for (index, cover) in [0, 1, 0, 1].into_iter().enumerate() {
            if index > 0 {
                press_toggle(&mut engine);
                sync_snapshot(&mut engine, &mut scene);
            }
            let mut sample = OwnerSample {
                width: 412.,
                height: 678.,
                cover,
                safe_area: SafeAreaInsets::default(),
            };
            sample.safe_area.left = 17.;
            sample.safe_area.right = 13.;
            assert!(matches!(
                engine.update_owner(owner, Some(sample)),
                Verdict::Accepted | Verdict::Idle
            ));
            sync_snapshot(&mut engine, &mut scene);
            let p = engine
                .scroll_clearance(scene.header.revision, port)
                .unwrap();
            let sides = if cover == 1 { [17., 13.] } else { [0., 0.] };
            assert_eq!([p.credit.left, p.credit.right], sides);
            assert_eq!([p.padding.left, p.padding.right], sides);
            assert_eq!(p.padding.top, 9.);
            assert_eq!(
                node_frame(&mut engine, &scene, "port").2 - sides[0] - sides[1],
                382.
            );
        }
    }
}

#[test]
fn named_route_scroll_pays_local_sides_without_widening_the_document() {
    let plan = compile(ROUTE_SCROLL);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(636., 440.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let port = node_id(&mut engine, "port");
    let other = node_id(&mut engine, "other");
    for (left, right, toggle, paid) in [
        (0., 62., false, 62.),
        (0., 62., true, 0.),
        (18., 42., false, 0.),
        (18., 42., true, 42.),
        (0., 0., false, 0.),
    ] {
        if toggle {
            press_toggle(&mut engine);
        } else {
            let sample = OwnerSample {
                width: 636.,
                height: 440.,
                cover: 1,
                safe_area: SafeAreaInsets {
                    left,
                    right,
                    top: 78.,
                    bottom: 21.,
                },
            };
            assert!(matches!(
                engine.update_owner(owner, Some(sample)),
                Verdict::Accepted | Verdict::Idle
            ));
        }
        sync_snapshot(&mut engine, &mut scene);
        let clearance = engine
            .scroll_clearance(scene.header.revision, port)
            .unwrap();
        assert_eq!(
            [clearance.credit.left, clearance.credit.right],
            [left, paid]
        );
        assert_eq!([clearance.padding.top, clearance.padding.bottom], [0., 0.]);
        assert_eq!(node_frame(&mut engine, &scene, "port").2, 636.);
        assert_eq!(
            node_frame(&mut engine, &scene, "cards").2,
            636. - 52. - left - paid
        );
        let secondary = engine
            .scroll_clearance(scene.header.revision, other)
            .unwrap();
        assert_eq!([secondary.padding.left, secondary.padding.right], [0., 0.]);
    }
}

#[test]
fn named_route_scroll_leaves_explicit_sides_and_overflow_to_the_app() {
    let plain = ROUTE_SCROLL.replace("class=(custom ? Flush : Ordinary)", "EXTRA");
    let scroll = |attrs: &str| plain.replace("EXTRA", attrs);
    for (source, expected) in [
        (scroll(""), [30., 62.]),
        (scroll("padding-top=7 padding-bottom=13"), [30., 62.]),
        (scroll("padding-left=5"), [5., 62.]),
        (scroll("padding-inline=9"), [9., 9.]),
        (scroll(r#"overflow-x="scroll""#), [0., 0.]),
        (
            scroll("class=Ordinary").replace(r#"background-color="white""#, r#"overflow-x="auto""#),
            [0., 0.],
        ),
        (scroll("").replace(r#"viewport-fit="cover""#, ""), [0., 0.]),
        (
            scroll("").replace(
                r#"navigationScroll="photos""#,
                r#"navigationScroll="other""#,
            ),
            [0., 0.],
        ),
    ] {
        let plan = compile(&source);
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(636., 440.).viewport())).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let owner = mounted(&mut engine, &scene, "owner");
        let sample = OwnerSample {
            width: 636.,
            height: 440.,
            cover: 1,
            safe_area: SafeAreaInsets {
                left: 30.,
                right: 62.,
                top: 78.,
                bottom: 21.,
            },
        };
        assert!(matches!(
            engine.update_owner(owner, Some(sample)),
            Verdict::Accepted | Verdict::Idle
        ));
        sync_snapshot(&mut engine, &mut scene);
        let port = node_id(&mut engine, "port");
        let p = engine
            .scroll_clearance(scene.header.revision, port)
            .unwrap()
            .padding;
        assert_eq!([p.left, p.right], expected, "{source}");
        if source.contains("padding-top=7") {
            assert_eq!([p.top, p.bottom], [7., 13.]);
            assert_eq!(node_frame(&mut engine, &scene, "port").3, 300.);
        }
    }
}

#[test]
fn grouped_headers_leave_ios_leading_to_the_host() {
    use std::{cell::Cell, rc::Rc};

    #[derive(Default, Clone)]
    struct Label(Rc<Cell<Option<(f32, Option<f32>)>>>);
    impl exact_engine_api::StyledPlatform for Label {
        fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> exact_engine_api::Metrics {
            let run = &r.runs[0];
            if run.text == "Heading" {
                self.0
                    .set(Some((run.style.font_size, run.style.line_height)));
            }
            exact_engine_api::Metrics::new(60., 20., 16.)
        }
    }

    for (outer, local, height) in [
        ("", "", None),
        (r#"line-height="36px""#, "", Some(36.)),
        (r#"line-height="36px""#, r#"line-height="38px""#, Some(38.)),
        ("", r#"font-size="-exact-body""#, Some(22.)),
    ] {
        let plan = compile(&format!(
            r#"
component App:
  view:
    column flex=1 {outer}:
      list listStyle="inset-grouped" height=300:
        section:
          header position="sticky" top=0 {local}:
            text "Heading"
          row:
            text "Row"
"#
        ));
        let label = Label::default();
        let at = |font| Viewport {
            width: 360.,
            height: 600.,
            font,
        };
        let mut inputs = host(at(17.));
        inputs.column = Column::Ios;
        inputs.platform = Box::new(label.clone());
        let links = uikit_links();
        let mut engine = CoreEngine::product(&plan, 1, inputs, links).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(label.0.take(), Some((17., height)), "{outer} / {local}");
        assert_eq!(engine.resize(at(33.)), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        let larger = if local.contains("font-size") {
            Some(40.)
        } else {
            height
        };
        assert_eq!(label.0.take(), Some((33., larger)), "{outer} / {local}");
    }
}

#[test]
fn grouped_row_label_clears_the_controller_edge_and_leading_symbol() {
    let plan = compile(
        r#"
component App:
  view:
    column flex=1:
      list listStyle="inset-grouped" height=360:
        section:
          row testId="first":
            text "Map" testId="title"
          row testId="second":
            image "symbol:sf/star" testId="star"
            text "Favorites" testId="favorite"
          row border-top-width=0 border-bottom-width=0 padding-left=31 testId="custom":
            text "Trail" testId="trail"
          row testId="last":
            text "Notes" testId="notes"
"#,
    );
    let mut inputs = host(Viewport {
        width: 466.,
        height: 678.,
        font: 17.,
    });
    inputs.column = Column::Ios;
    let links = uikit_links();
    let mut engine = CoreEngine::product(&plan, 1, inputs, links).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    for (name, x) in [
        ("title", 20.),
        ("favorite", 60.),
        ("trail", 31.),
        ("notes", 20.),
    ] {
        assert_eq!(node_frame(&mut engine, &scene, name).0, x, "{name}");
    }
}

#[test]
fn grouped_headers_inherit_the_host_label_colour() {
    // UIKit products can share the web metrics. Exercise AppKit's header
    // role on a plain section without requesting a platform card material.
    for (column, list, reference) in [
        (Column::Web, "inset-grouped", "-exact-secondary-label"),
        (Column::Ios, "inset-grouped", "-exact-secondary-label"),
        (Column::Mac, "plain", "-exact-label"),
    ] {
        let plan = compile(&format!(
            r#"
component App:
  view:
    column flex=1:
      list listStyle="{list}" height=420:
        section:
          header:
            text "Heading" testId="heading"
          row:
            text "Row"
        section:
          header position="sticky" top=0:
            text "Pinned" testId="pinned"
          row:
            text "Row"
        section:
          header:
            text "Override" color="red" testId="override"
          row:
            text "Row"
      text "Reference" color="{reference}" testId="reference"
      text "Red" color="red" testId="red"
"#
        ));
        let mut inputs = host(Viewport {
            width: 390.,
            height: 780.,
            font: 17.,
        });
        inputs.column = if column == Column::Web {
            Column::Ios
        } else {
            column
        };
        let mut engine = CoreEngine::product(&plan, 1, inputs, exact_core_link::dynamic(column))
            .unwrap_or_else(|err| panic!("{column:?} {err}"));
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let mut ink = |name| {
            let node = node_id(&mut engine, name);
            (
                scene
                    .row::<exact_scene::TextColour>(node)
                    .map(|(c, _)| (c.light, c.dark)),
                scene
                    .row::<exact_scene::ColourRoles>(node)
                    .map(|(c, _)| c.text),
            )
        };
        let expected = ink("reference");
        let red = ink("red");
        assert!(expected.0.is_some(), "{column:?}");
        if column == Column::Ios {
            use exact_kernel_style::style::roles;
            let role = roles::role(reference).and_then(roles::role_of).unwrap();
            assert_eq!(expected, (Some((role.light, role.dark)), None));
        }
        assert_ne!(expected, red);
        assert_eq!(ink("override"), red);
        assert_eq!(ink("heading"), expected, "{column:?}");
        assert_eq!(ink("pinned"), expected, "{column:?}");
    }
}

#[test]
fn grouped_row_padding_preserves_vertical_margins_for_nested_rows() {
    for (column, list_style, pad, min_height, sub_gap) in [
        (Column::Ios, "inset-grouped", 15., 52., 0.),
        (Column::Web, "inset-grouped", 15., 52., 0.),
        (Column::Mac, "plain", 10., 36., 3.),
    ] {
        let plan = compile(&format!(
            r##"
component App:
  view:
    column flex=1:
      list listStyle="{list_style}" height=1200:
        section:
          row gap=12 testId="nested":
            row flex=1 gap=10 align-items="center" testId="left":
              image "symbol:star" width=24 height=24
              column:
                text "Steps"
                text "42"
            row flex=1 gap=10 align-items="center" testId="right":
              image "symbol:heart" width=24 height=24
              column:
                text "Score"
                text "99"
          row testId="plain":
            text "Title" testId="plain-title"
          row testId="sub-row":
            column testId="sub-col":
              text "Title" testId="sub-title"
              text "Detail" testId="sub-detail"
          row height=68 testId="fixed":
            view width=40 height=52 testId="fixed-child"
          row testId="boxed-sub-row":
            column testId="boxed-sub" background-color="#eeeeee" height=56:
              text "Title"
              text "Detail"
          row padding-block=4 testId="pad-block":
            row flex=1 testId="pad-block-child":
              view width=24 height=50
          row padding=8 testId="pad-all":
            row flex=1 testId="pad-all-child":
              view width=24 height=50
          row background-color="#eeeeee" border-radius=8 testId="tinted":
            view width=40 height=40 testId="tinted-child"
          row background-color="#eeeeee" testId="tinted-sub-row":
            column testId="tinted-sub-col":
              text "Title" testId="tinted-sub-title"
              text "Detail" testId="tinted-sub-detail"
          row gap=12 testId="avatar-row":
            view width=40 height=40 testId="avatar"
            column:
              text "Name"
              text "Status"
"##
        ));
        let at = |font| Viewport {
            width: 390.,
            height: 1200.,
            font,
        };
        let mut inputs = host(at(17.));
        inputs.column = column;
        let mut engine =
            CoreEngine::selected(&plan, 1, inputs, exact_core_link::dynamic_images(column))
                .unwrap_or_else(|err| panic!("{column:?}: {err}"));
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        for font in [17., 33.] {
            if font != 17. {
                assert_eq!(engine.resize(at(font)), Verdict::Accepted);
            }
            sync_snapshot(&mut engine, &mut scene);

            let nested = node_frame(&mut engine, &scene, "nested");
            let left = node_frame(&mut engine, &scene, "left");
            let right = node_frame(&mut engine, &scene, "right");
            assert_eq!(left.1, pad, "{column:?} font={font} nested left top");
            assert_eq!(right.1, pad, "{column:?} font={font} nested right top");
            assert_eq!(
                nested.3,
                left.3 + 2. * pad,
                "{column:?} font={font} nested height"
            );
            assert_eq!(
                nested.3 - (left.1 + left.3),
                pad,
                "{column:?} font={font} nested bottom"
            );
            if font == 33. {
                assert!(left.3 >= 66., "{column:?} AX nested content should scale");
            }

            let plain = node_frame(&mut engine, &scene, "plain");
            let plain_title = node_frame(&mut engine, &scene, "plain-title");
            assert_eq!(
                plain.3,
                (plain_title.3 + 2. * pad).max(min_height),
                "{column:?} font={font} plain height"
            );
            assert_eq!(
                plain_title.1,
                (plain.3 - plain_title.3) / 2.,
                "{column:?} font={font} plain centered"
            );
            assert!(plain_title.1 >= pad, "{column:?} font={font} plain top");
            assert!(
                plain.3 - (plain_title.1 + plain_title.3) >= pad,
                "{column:?} font={font} plain bottom"
            );

            let sub_row = node_frame(&mut engine, &scene, "sub-row");
            let sub_col = node_frame(&mut engine, &scene, "sub-col");
            let sub_title = node_frame(&mut engine, &scene, "sub-title");
            let sub_detail = node_frame(&mut engine, &scene, "sub-detail");
            assert_eq!(
                sub_col.3,
                sub_title.3 + sub_detail.3 + sub_gap,
                "{column:?} font={font} subtitle column avoids double padding"
            );
            assert_eq!(sub_col.1, pad, "{column:?} font={font} subtitle top");
            assert_eq!(
                sub_row.3,
                sub_col.3 + 2. * pad,
                "{column:?} font={font} subtitle row height"
            );

            let fixed = node_frame(&mut engine, &scene, "fixed");
            let fixed_child = node_frame(&mut engine, &scene, "fixed-child");
            assert_eq!(fixed.3, 68., "{column:?} font={font} fixed height");
            assert_eq!(fixed_child.1, 8., "{column:?} font={font} fixed child y");

            let boxed_sub_row = node_frame(&mut engine, &scene, "boxed-sub-row");
            let boxed_sub = node_frame(&mut engine, &scene, "boxed-sub");
            assert_eq!(boxed_sub_row.3, 56., "{column:?} font={font} boxed sub row");
            assert_eq!(boxed_sub.1, 0., "{column:?} font={font} boxed sub y");

            let pad_block = node_frame(&mut engine, &scene, "pad-block");
            let pad_block_child = node_frame(&mut engine, &scene, "pad-block-child");
            assert_eq!(pad_block_child.1, 4., "{column:?} font={font} pad-block y");
            assert_eq!(pad_block.3, 58., "{column:?} font={font} pad-block height");

            let pad_all = node_frame(&mut engine, &scene, "pad-all");
            let pad_all_child = node_frame(&mut engine, &scene, "pad-all-child");
            assert_eq!(pad_all_child.0, 8., "{column:?} font={font} pad-all x");
            assert_eq!(pad_all_child.1, 8., "{column:?} font={font} pad-all y");
            assert_eq!(pad_all.3, 66., "{column:?} font={font} pad-all height");

            let tinted = node_frame(&mut engine, &scene, "tinted");
            let tinted_child = node_frame(&mut engine, &scene, "tinted-child");
            assert_eq!(
                tinted.3,
                40_f32.max(min_height),
                "{column:?} font={font} tinted row omits block padding"
            );
            assert_eq!(
                tinted_child.1,
                (tinted.3 - 40.) / 2.,
                "{column:?} font={font} tinted child y"
            );

            let tinted_sub_row = node_frame(&mut engine, &scene, "tinted-sub-row");
            let tinted_sub_col = node_frame(&mut engine, &scene, "tinted-sub-col");
            let tinted_sub_title = node_frame(&mut engine, &scene, "tinted-sub-title");
            let tinted_sub_detail = node_frame(&mut engine, &scene, "tinted-sub-detail");
            assert_eq!(
                tinted_sub_col.3,
                tinted_sub_title.3 + tinted_sub_detail.3 + sub_gap,
                "{column:?} font={font} tinted subtitle col height"
            );
            assert_eq!(
                tinted_sub_row.3,
                tinted_sub_col.3.max(min_height),
                "{column:?} font={font} tinted subtitle row omits block padding"
            );
            assert_eq!(
                tinted_sub_col.1,
                (tinted_sub_row.3 - tinted_sub_col.3) / 2.,
                "{column:?} font={font} tinted subtitle col y"
            );

            let avatar_row = node_frame(&mut engine, &scene, "avatar-row");
            let avatar = node_frame(&mut engine, &scene, "avatar");
            if font == 17. {
                assert_eq!(
                    avatar_row.3,
                    40. + 2. * pad,
                    "{column:?} font={font} taller part pays row block padding"
                );
                assert_eq!(avatar.1, pad, "{column:?} font={font} avatar top");
            } else {
                assert!(
                    avatar_row.3 > 40. + 2. * pad,
                    "{column:?} font={font} AX avatar row grows with text"
                );
                assert!(avatar.1 >= pad, "{column:?} font={font} AX avatar top");
            }
        }
    }
}

#[cfg(all(exact_canvas_images, not(exact_no_scene_colours)))]
#[test]
fn grouped_symbol_uses_the_row_metric_unless_coloured() {
    let plan = compile(
        r##"
component App:
  view:
    main accent-color="#8844cc":
      list listStyle="inset-grouped" height=260:
        section:
          link href="/first" min-height=52:
            image "symbol:sf/book.closed" testId="lead"
            text "Books"
            image "symbol:forward-chevron" testId="arrow"
          link href="/second" min-height=52:
            image "symbol:sf/map" color="#cc4411" testId="explicit"
            text "Map"
            image "symbol:forward-chevron"
"##,
    );
    let mut inputs = host(sample_at(402., 874.).viewport());
    inputs.column = Column::Ios;
    let links = uikit_links();
    let mut engine = CoreEngine::product(&plan, 1, inputs, links).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let mut ink = |key| {
        let id = node_id(&mut engine, key);
        let s = scene.row::<exact_scene::ImageStyle>(id).unwrap().0;
        (s.tint, s.symbol_ink, s.light, s.dark)
    };
    assert_eq!(ink("explicit"), (1, 0, 0xcc4411ff, 0xcc4411ff));
    let arrow = ink("arrow");
    let lead = ink("lead");
    assert_ne!(lead, arrow);
    assert!(lead.1 > 0 && exact_kernel_style::style::roles::is_tint_role((lead.1 - 1) as u8));
}

#[test]
fn grouped_image_size_belongs_to_the_cell_only_when_implicit() {
    for (attrs, automatic) in [
        ("", true),
        (r##"color="#cc4411""##, true),
        ("width=15", false),
        ("height=14", false),
        ("font-size=24", false),
        ("font-weight=600", false),
        (r#"object-fit="contain""#, false),
    ] {
        let plan = compile(&format!(
            r#"
component App:
  view:
    column:
      image "symbol:sf/map"
      list listStyle="inset-grouped" height=260:
        section:
          link href="/first":
            image "symbol:sf/book.closed" {attrs}
            text "Books"
            image "symbol:forward-chevron"
"#,
        ));
        let policy = exact_core_plan::presentation::resolve(&plan);
        let images: Vec<_> = plan
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.node_type == exact_schema::NodeType::Image as u8)
            .map(|(i, _)| {
                policy
                    .iter()
                    .any(|(id, row)| *id == i as u32 && row.grouped_edges & 8 != 0)
            })
            .collect();
        use exact_core_plan::AdmissionHost;
        if matches!(
            AdmissionHost::CURRENT,
            AdmissionHost::AppKit | AdmissionHost::AndroidCanvas
        ) {
            assert_eq!(images, [false; 3], "{attrs}");
        } else {
            assert_eq!(images, [false, automatic, false], "{attrs}");
        }
    }
}

#[path = "grouped/card_inset.rs"]
mod card_inset;
