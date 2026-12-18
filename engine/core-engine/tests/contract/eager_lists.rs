use super::{host, received, sample, Engine, Event, Snapshot, Verdict, VIEWPORT};
use exact_engine_api::{Cause, ScrollMotion};

#[test]
fn navigation_mounts_a_grouped_switch_at_its_native_size() {
    use exact_core_plan::StyleColumn;
    let mut plan = contract::compile(
        r#"routes nav:
  home "/":
    notifications "/notifications"
component App:
  state value = false
  action toggle(next: bool):
    value = next
  view:
    main navigationKey=`${top(nav).id}`:
      if top(nav).name == "home":
        link "Notifications" href="/notifications" testId="open"
      else:
        list listStyle="inset-grouped":
          section:
            row:
              text "Planned"
              input type="checkbox" switch aria-label="Planned" checked=value change=toggle testId="details"
"#,
    )
    .unwrap();
    plan.code_mut().resize(64 * 1024, 0);
    let plan =
        super::Plan::decode_admitted::<{ exact_plan::table_id::ALL_MASK }>(&plan.encode()).unwrap();
    assert!(plan.is_code_paged());
    for column in [StyleColumn::Ios, StyleColumn::Web] {
        let mut inputs = host(VIEWPORT);
        inputs.column = column;
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, inputs).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        assert!(super::find(&mut engine, "details").is_none());
        let node = super::find(&mut engine, "open").unwrap();
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(engine.url(), "/notifications");
        received(&mut engine, &mut scene);
        let details = super::find(&mut engine, "details").unwrap();
        assert_eq!(
            scene.item(details).unwrap().node.kind,
            exact_scene::Kind::Switch as u32
        );
        #[cfg(exact_native)]
        assert!(scene.row::<exact_scene::Material>(details).is_none());
        assert!(!plan.is_code_materialized());
    }
}

#[test]
fn zero_row_insets_preserve_geometry_across_resize_and_append() {
    let plan = contract::compile(
        r#"component App:
  state count = 3
  state padded = false
  action add:
    count = 4
  action toggle:
    padded = !padded
  view:
    column:
      list listStyle="none" width="100%" height=40 overflow-y="auto":
        for i in range(count) key=i:
          view padding-top=(padded ? "4px" : "0%") padding-bottom="0%" margin-top="0%" margin-bottom="0%":
            view height=24
      button "Add" press=add
      button "Toggle" press=toggle
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(sample(101.))).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut check = |engine: &mut exact_core_engine::CoreEngine, width, count, height, maximum| {
        let ack = received(engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        let list = scene.item(root.children[0]).unwrap();
        assert_eq!(list.node.width, width);
        assert_eq!(list.children.len(), count);
        for (i, &id) in list.children.iter().enumerate() {
            let row = &scene.item(id).unwrap().node;
            assert_eq!((row.y, row.height), (i as f32 * height, height));
        }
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
        (root.children[1], root.children[2])
    };
    check(&mut engine, 101., 3, 24., 32.);
    assert_eq!(engine.resize(sample(217.)), Verdict::Accepted);
    let (add, toggle) = check(&mut engine, 217., 3, 24., 32.);
    for (node, height, maximum) in [(add, 24., 56.), (toggle, 28., 72.), (toggle, 24., 56.)] {
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        check(&mut engine, 217., 4, height, maximum);
    }
}

#[test]
fn eager_percentage_height_updates_the_scene_and_scroll_range() {
    let plan = contract::compile(
        r#"component App:
  state full = true
  action toggle:
    full = !full
  view:
    view:
      button "Toggle" press=toggle
      list listStyle="none" height=48 width=120 overflow-y="auto":
        view height=(full ? "64px" : "64.015625px"):
          view height="100%"
        view height=(full ? 100 : 80):
          view height=(full ? "70%" : "50%")
        for i in range(2) key=i:
          view height=(full ? "100%" : (i > 0 ? "16px" : "0%"))
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut button = None;
    for (basis, part, heights, maximum) in [
        (64., 70., [48., 48.], 212.),
        (64.015625, 40., [0., 16.], 112.015625),
        (64., 70., [48., 48.], 212.),
    ] {
        if let Some(node) = button {
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        button = Some(root.children[0]);
        let list = scene.item(root.children[1]).unwrap();
        let first = scene.item(list.children[0]).unwrap();
        assert_eq!(first.node.height, basis);
        assert_eq!(scene.item(first.children[0]).unwrap().node.height, basis);
        let nested = scene.item(list.children[1]).unwrap();
        assert_eq!(scene.item(nested.children[0]).unwrap().node.height, part);
        assert_eq!(list.children.len(), 4);
        for (&row, height) in list.children[2..].iter().zip(heights) {
            assert_eq!(scene.item(row).unwrap().node.height, height);
        }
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
fn eager_list_fills_its_flex_row_across_resize() {
    let plan = contract::compile(
        r#"component App:
  view:
    row flex=1:
      list id="food" listStyle="inset-grouped" flex=1 min-height=0 min-width=0:
        section:
          row:
            text "Title"
"#,
    )
    .unwrap();
    exact_core_link::admit_ios(&plan, false).unwrap();
    let mut inputs = host(VIEWPORT);
    inputs.column = exact_core_plan::StyleColumn::Ios;
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for width in [320., 0.015625, 768.] {
        if width != VIEWPORT.width {
            assert_eq!(engine.resize(sample(width)), Verdict::Accepted);
        }
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let row = scene.item(scene.tables().roots[0]).unwrap();
        let list = scene.item(row.children[0]).unwrap();
        assert_eq!(list.node.width, width);
        assert!(scene.item(list.children[0]).unwrap().node.width > 0.);
    }
}

#[test]
fn eager_flex_columns_keep_their_scroll_range_at_the_row_minimum() {
    let plan = contract::compile(
        r#"component App:
  view:
    row min-width=80.03125:
      view width=80
      list listStyle="none" flex=1 min-width=0 height=40:
        for i in range(3) key=i:
          view height=24
      view flex=1 min-width=0
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for (width, share) in [(320., 120.), (80., 0.015625), (768., 344.)] {
        if width != VIEWPORT.width {
            assert_eq!(engine.resize(sample(width)), Verdict::Accepted);
        }
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let row = scene.item(scene.tables().roots[0]).unwrap();
        let list = scene.item(row.children[1]).unwrap();
        assert_eq!(list.node.width, share);
        assert_eq!(scene.item(row.children[2]).unwrap().node.width, share);
        assert_eq!(list.children.len(), 3);
        for &child in &list.children {
            assert_eq!(scene.item(child).unwrap().node.width, share);
        }
        let extent = scene
            .row::<exact_scene::ScrollExtent>(list.node.node)
            .unwrap()
            .0;
        assert_eq!(extent.height - list.node.height, 32.);
    }
}
