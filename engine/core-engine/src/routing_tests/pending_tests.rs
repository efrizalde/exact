#![cfg(exact_native)]

use super::*;
use exact_scene::NativeEvent;

const ROUTED: &str = r#"routes nav
  home "/"
    edit "/edit" modal detents="medium"
    detail "/detail"
component App
  state quiet = false
  action quietTurn
    quiet = !quiet
  state blocked = false
  state sidebar = false
  action block
    blocked = !blocked
  action toggle
    sidebar = !sidebar
  action edit
    nav = push(nav, "/edit")
  action detail
    nav = push(nav, "/detail")
  action dismiss
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="dismiss" width="100%" height="100%"
      button "Quiet" press=quietTurn testId="quiet"
      button "Block" press=block testId="block"
      button "Toggle" press=toggle testId="toggle"
      button "Edit" press=edit testId="edit"
      button "Detail" press=detail testId="detail"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          if e.name == "home"
            column inert=blocked
              list height=40 overflow-y="auto" testId="rows"
                view height=400
              input aria-label="Search" testId="field"
          else
            list height=40 overflow-y="auto" testId="front"
              view height=400
          if sidebar
            column position="absolute" z-index=2 width=100 height=200
              text "Sidebar"
"#;

fn target(h: &mut Host, name: &str) -> Target {
    let node = h.node(name);
    Target::new(
        h.scene.header.revision,
        node,
        h.scene.item(node).unwrap().node.generation,
    )
}

#[test]
fn pending_input_tracks_modal_route_inert_and_generation() {
    let (mut h, _) = host(&contract::compile(ROUTED).unwrap());
    let field = target(&mut h, "field");
    let stale = Target {
        generation: field.generation + 1,
        ..field
    };
    let check = |h: &mut Host, enabled: bool| {
        assert!(h.engine.navigable(stale, NativeEvent::Focus).is_none());
        assert_eq!(
            h.engine.navigable(field, NativeEvent::Focus).is_some(),
            enabled
        );
        assert_eq!(
            h.apply(&Op::Scroll("rows")),
            if enabled {
                "(Queued, Accepted)"
            } else {
                "(Queued, Dropped)"
            }
        );
    };
    check(&mut h, true);
    for op in [Op::Press("block"), Op::Press("edit"), Op::Press("detail")] {
        assert_eq!(h.apply(&op), "(Queued, Accepted)");
        check(&mut h, false);
        if matches!(op, Op::Press("block")) {
            h.apply(&op);
        } else {
            assert_eq!(h.apply(&Op::Scroll("front")), "(Queued, Accepted)");
            assert_eq!(h.apply(&Op::Back), "(Queued, Accepted)");
        }
        check(&mut h, true);
    }
    h.apply(&Op::Press("edit"));
    assert!(h.apply(&Op::Present).starts_with("taken"));
    check(&mut h, false);
    h.apply(&Op::Back);
    assert_eq!(h.apply(&Op::Scroll("rows")), "(Queued, Accepted)");
    assert!(h.engine.navigable(field, NativeEvent::Focus).is_none());
    assert!(h.apply(&Op::Present).starts_with("taken"));
    check(&mut h, true);
}

#[cfg(debug_assertions)]
#[test]
fn navigation_and_scroll_share_one_walk_and_sidebar_keeps_other_records() {
    let plan = contract::compile(ROUTED).unwrap();
    for seed in [false, true] {
        let (mut h, _) = host(&plan);
        let rows = target(&mut h, "rows");
        let projected = |h: &Host| h.engine.table_work().unwrap().sites_projected;
        let nodes = u64::from(h.engine.session.as_ref().unwrap().reader().len());
        for _ in 0..2 {
            assert_eq!(h.apply(&Op::Press("toggle")), "(Queued, Accepted)");
            let before = projected(&h);
            assert!(h.engine.navigable(rows, NativeEvent::Key).is_some());
            let full = projected(&h) - before;
            assert!(full >= nodes);
            if seed {
                h.engine.view.covered.forget();
                h.engine.tests.seed = Seed::FullProjection;
            }
            assert_eq!(h.apply(&Op::Scroll("rows")), "(Queued, Accepted)");
            assert!(h.engine.navigable(rows, NativeEvent::Key).is_some());
            assert_eq!(projected(&h) - before == full, !seed);
            let before = projected(&h);
            assert!(h.apply(&Op::Present).starts_with("taken"));
            assert_eq!(projected(&h) - before < nodes, !seed);
            let session = h.engine.session.as_ref().unwrap();
            let cold = h
                .engine
                .view
                .sites
                .project::<true>(
                    &session.style_reader(),
                    &h.engine.view.entries,
                    &mut h.engine.view.numbers.clone(),
                )
                .unwrap();
            assert_eq!(h.engine.view.last.as_ref().unwrap().tables, cold.tables);
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn quiet_turns_use_the_published_snapshot_even_in_flight() {
    let (mut h, _) = host(&contract::compile(ROUTED).unwrap());
    for held in [false, true] {
        if held {
            h.apply(&Op::Press("toggle"));
            assert!(h.apply(&Op::Take).starts_with("taken"));
        }
        let rows = target(&mut h, "rows");
        assert_eq!(h.apply(&Op::Press("quiet")), "(Queued, Accepted)");
        assert!(h.engine.view.status.dirty());
        let before = h.engine.table_work().unwrap().sites_projected;
        assert!(h.engine.navigable(rows, NativeEvent::Key).is_some());
        assert_eq!(h.apply(&Op::Scroll("rows")), "(Queued, Accepted)");
        assert_eq!(h.engine.table_work().unwrap().sites_projected, before);
    }
}
