use super::*;
use crate::failure_tests::{Host, Op};
use exact_scene::{NativeEvent, Observed, Phase};

const SOURCE: &str = r#"routes nav
  home "/"
    edit "/edit" modal detents="medium"
    next "/next"
component App
  state inertNow = false
  state disabledNow = false
  state visible = true
  state tall = false
  action block
    inertNow = !inertNow
  action disable
    disabledNow = !disabledNow
  action toggle
    visible = !visible
  action resize
    tall = !tall
  action open
    nav = push(nav, "/edit")
  action next
    nav = push(nav, "/next")
  action show
    showModal("sheet")
  action hide
    close("sheet")
  view
    main navigationBack="back" navigationKey=`${top(nav).id}` width=320 height=640
      button "Block" press=block testId="block"
      button "Disable" press=disable testId="disable"
      button "Toggle" press=toggle testId="toggle"
      button "Resize" press=resize testId="resize"
      button "Open" press=open testId="open"
      button "Next" press=next testId="next"
      button "Show" press=show testId="show"
      button "Hide" press=hide testId="hide"
      dialog id="sheet"
        text "Edit"
      if tall
        view height=16
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          if e.name == "home"
            column inert=inertNow
              if visible
                button "Target" testId="target" disabled=disabledNow press=toggle
            Feed()
          else
            text "Details"
component Feed
  state offset = 0
  action moved(x: number, y: number)
    offset = y
  view
    list testId="feed" virtualized=true listStyle="none" estimated-item-height=64 width=320 height=256 scroll=moved
      for i in range(1000) key=i
        view height=64 testId=`item-${i}`
"#;

fn boot() -> Host {
    let mut h = Host::new(&contract::compile(SOURCE).unwrap());
    h.engine.select_dialog_commands().unwrap();
    h.engine.open("/").unwrap();
    assert!(h.apply(&Op::Present).starts_with("taken"));
    h
}

fn target(h: &mut Host, name: &str) -> Target {
    let node = h.node(name);
    Target::new(
        h.scene.header.revision,
        node,
        h.scene.item(node).unwrap().node.generation,
    )
}

fn scroll(h: &mut Host, port: Target, y: usize) -> Verdict {
    let event = if y % 2 == 0 {
        Event::Scroll {
            node: port.node,
            motion: ScrollMotion::Offset(y as f64),
            position: None,
        }
    } else {
        let head = h.scene.header;
        let mut record = Observation::new(
            head.session,
            head.revision,
            head.generation,
            port.node,
            port.generation,
            1,
            Observed::Scroll as u32,
            Phase::Changed as u32,
        );
        let value = format!("{y}/63744").into_bytes();
        record.value_count = value.len() as u32;
        Event::Observed { record, value }
    };
    assert_eq!(h.engine.post(event), Verdict::Queued);
    h.engine.run()
}

fn compare(h: &Host, button: Target, port: Target) {
    let e = &h.engine;
    let s = e.session.as_ref().unwrap();
    let mut numbers = e.view.numbers.clone();
    let full = e
        .view
        .sites
        .project::<true>(&s.style_reader(), &e.view.entries, &mut numbers)
        .unwrap();
    let mut producer = Producer::new(e.view.scene.session(), e.view.generation).unwrap();
    producer.walked(full.tables).unwrap();
    let live = producer.snapshot();
    let accepts = |scene: &exact_scene::Snapshot| {
        scene.item(button.node).is_some_and(|i| {
            i.node.generation == button.generation
                && i.node.flags & exact_scene::flag::DISABLED == 0
        }) && !scene.inert(button.node)
    };
    let enabled = !e.view.status.recovering() && accepts(e.view.scene.snapshot()) && accepts(live);
    assert_eq!(
        e.navigable(button, NativeEvent::Activate).is_some(),
        enabled
    );
    let id = numbers.resolve(&s.reader(), port.node).unwrap();
    assert_eq!(e.covers(id, port.node), live.inert(port.node));
}

#[test]
fn scroll_checks_follow_the_live_projection_across_edits_and_receipts() {
    let mut h = boot();
    let port = target(&mut h, "feed");
    let button = target(&mut h, "target");
    for y in 1..=16 {
        assert_eq!(scroll(&mut h, port, y), Verdict::Accepted);
        compare(&h, button, port);
    }
    for op in [
        Op::Press("block"),
        Op::Press("block"),
        Op::Press("disable"),
        Op::Press("disable"),
        Op::Press("show"),
        Op::Press("hide"),
        Op::Press("open"),
        Op::Back,
        Op::Press("next"),
        Op::Back,
        Op::Press("toggle"),
    ] {
        assert_eq!(h.apply(&op), "(Queued, Accepted)", "{op:?}");
        compare(&h, button, port);
    }
    assert!(h.apply(&Op::Present).starts_with("taken"));
    assert_eq!(h.apply(&Op::Press("toggle")), "(Queued, Accepted)");
    assert!(h.apply(&Op::Present).starts_with("taken"));
    let rebound = target(&mut h, "target");
    assert_ne!(
        (button.node, button.generation),
        (rebound.node, rebound.generation)
    );
    compare(&h, button, port);
    compare(&h, rebound, port);
    let stale = Target {
        generation: rebound.generation.wrapping_add(1),
        ..rebound
    };
    compare(&h, stale, port);
    h.apply(&Op::Press("resize"));
    assert!(h.apply(&Op::Take).starts_with("taken"));
    assert_eq!(scroll(&mut h, port, 18), Verdict::Accepted);
    compare(&h, rebound, port);
    assert_eq!(h.engine.refuse(h.last.take().unwrap()), Verdict::Accepted);
    assert_eq!(scroll(&mut h, port, 19), Verdict::Dropped);
    compare(&h, rebound, port);
    assert!(h.apply(&Op::Present).starts_with("taken"));
    compare(&h, rebound, port);
}

#[cfg(debug_assertions)]
#[test]
fn offset_reports_leave_both_checks_on_the_published_rows_until_a_mount_changes() {
    let mut h = boot();
    let port = target(&mut h, "feed");
    let button = target(&mut h, "target");
    assert_eq!(scroll(&mut h, port, 32008), Verdict::Accepted);
    while h.apply(&Op::Present).starts_with("taken") {}
    for y in 32009..32040 {
        let before = h.engine.table_work().unwrap().sites_projected;
        assert_eq!(scroll(&mut h, port, y), Verdict::Accepted);
        assert!(
            h.engine
                .view
                .status
                .offset_only(h.engine.session.as_ref().unwrap().core()),
            "{y}"
        );
        assert!(h.engine.navigable(button, NativeEvent::Activate).is_some());
        assert_eq!(h.engine.table_work().unwrap().sites_projected, before);
        compare(&h, button, port);
    }
    let old = target(&mut h, "item-500");
    assert_eq!(scroll(&mut h, port, 48000), Verdict::Accepted);
    let before = h.engine.table_work().unwrap().sites_projected;
    assert!(h.engine.navigable(old, NativeEvent::Activate).is_none());
    assert!(h.engine.navigable(button, NativeEvent::Activate).is_some());
    assert!(h.engine.table_work().unwrap().sites_projected > before);
    compare(&h, button, port);
}

#[cfg(all(feature = "development", debug_assertions))]
#[test]
fn replacing_the_design_discards_the_scroll_proof() {
    let mut h = boot();
    let port = target(&mut h, "feed");
    let button = target(&mut h, "target");
    assert_eq!(scroll(&mut h, port, 2), Verdict::Accepted);
    let replacement = contract::compile(SOURCE).unwrap().encode();
    h.engine.replace_design_plan(&replacement).unwrap();
    let before = h.engine.table_work().unwrap().sites_projected;
    assert!(h.engine.navigable(button, NativeEvent::Activate).is_some());
    assert!(h.engine.table_work().unwrap().sites_projected > before);
    compare(&h, button, port);
}

#[cfg(debug_assertions)]
#[test]
fn a_cancelled_delta_leaves_the_head_ahead_without_changing_input() {
    let mut h = boot();
    let port = target(&mut h, "feed");
    let button = target(&mut h, "target");
    assert_eq!(scroll(&mut h, port, 32008), Verdict::Accepted);
    while h.apply(&Op::Present).starts_with("taken") {}
    for _ in 0..2 {
        assert_eq!(h.apply(&Op::Press("disable")), "(Queued, Accepted)");
        compare(&h, button, port);
    }
    assert!(h.engine.take_revision().unwrap().is_none());
    let base = h.engine.session.as_ref().unwrap().core().scene_base();
    assert_ne!(base.head, base.acknowledged);
    assert_eq!(scroll(&mut h, port, 32009), Verdict::Accepted);
    let before = h.engine.table_work().unwrap().sites_projected;
    for y in 32010..=32016 {
        assert!(h.engine.navigable(button, NativeEvent::Activate).is_some());
        assert_eq!(scroll(&mut h, port, y), Verdict::Accepted);
    }
    assert_eq!(h.engine.table_work().unwrap().sites_projected, before);
    compare(&h, button, port);
}
