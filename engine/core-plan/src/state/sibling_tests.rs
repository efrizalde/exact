//! Compare each turn to the same session with reuse disabled before the turn.
//! Both sessions acknowledge each delta so a later turn can recycle slots.
use super::*;

const FRAMES: crate::Links = crate::Links {
    property_mask: crate::DYNAMIC.property_mask | crate::COMPONENTS,
    ..crate::DYNAMIC
};

fn pair(p: &Plan, links: crate::Links) -> [Session; 2] {
    let mut sessions =
        core::array::from_fn(|_| boot_selected(p, 1, Default::default(), "/", 0., links).unwrap());
    compare(&mut sessions);
    sessions
}

fn compare([fast, full]: &mut [Session; 2]) {
    let (a, b) = (fast.reader(), full.reader());
    assert_eq!(a.len(), b.len());
    assert_eq!(a.epoch(), b.epoch());
    assert_eq!(
        fast.windows().map(Windows::charges),
        full.windows().map(Windows::charges)
    );
    assert_eq!(fast.virtualized_list_slots(), full.virtualized_list_slots());
    for id in fast.virtualized_list_slots() {
        assert_eq!(fast.window_position(id), full.window_position(id));
        assert_eq!(fast.list_rows(id), full.list_rows(id));
        assert_eq!(fast.list_shift(id), full.list_shift(id));
        assert_eq!(
            fast.window_quiet_interval(id),
            full.window_quiet_interval(id)
        );
    }
    for i in 0..a.len() {
        let node = a.node_at(i).unwrap();
        assert_eq!(Some(&node), b.node_at(i).as_ref());
        assert_eq!(a.extended(node.id), b.extended(node.id));
        let (x, y) = (a.child_order(node.id), b.child_order(node.id));
        assert_eq!(x.len(), y.len());
        for j in 0..x.len() {
            assert_eq!(x.get(j), y.get(j));
        }
    }
    assert_eq!(fast.journal(), full.journal());
    #[cfg(debug_assertions)]
    assert_eq!(fast.retained(), full.retained());
    let take = |s: &mut Session| {
        s.take_revision().map(|r| {
            s.acknowledge(r.epoch).unwrap();
            (r.base, r.epoch, r.delta.encode().unwrap())
        })
    };
    assert_eq!(take(fast), take(full));
    let region = full.state.as_mut().unwrap().region.as_mut().unwrap();
    region.reads.invalidate();
    if let Some((kept, _)) = &mut region.rows {
        // A sole keyed subject can bypass the forest via a row patch.
        // Make the control rebuild the occurrences on every affected turn.
        kept.fns.turn = |_, _, _, _, _, _, _, _, _| Ok(None);
    }
}

/// The control visits every node. Check the difference as well as the encoded
/// delta so a full render on both sides cannot pass as reuse.
fn saved_nodes(sessions: &mut [Session; 2], mut turn: impl FnMut(&mut Session)) -> usize {
    let [fast, full] = sessions.each_mut().map(|s| {
        let before = s.state.as_ref().unwrap().evaluations;
        turn(s);
        s.state.as_ref().unwrap().evaluations - before
    });
    compare(sessions);
    full - fast
}

fn action(sessions: &mut [Session; 2], id: u32) -> usize {
    saved_nodes(sessions, |s| s.action(ActionsId(id), &[]).unwrap())
}

#[test]
fn a_toggle_skips_the_nested_list_but_its_own_reads_still_wake_it() {
    let p = contract::compile(
        r#"component App:
  state open = false
  state selected = some("A")
  state values = [1, 2, 3]
  state muted = false
  state name = "start"
  derive shared = `value ${name}`
  action toggle:
    open = !open
  action choose:
    selected = some("B")
  action move:
    values = [3, 1, 4, 2]
  action mute:
    muted = !muted
  action rename:
    name = "next"
  action clear:
    selected = none
  view:
    view:
      if open:
        text shared testId="drawer"
      match selected:
        some(label):
          column inert=muted:
            for value, index in values key=value:
              if value > 0:
                button press=toggle testId=`button-${value}` tabindex=(muted ? -1 : 0):
                  text `${label} ${shared} ${index}`
        none:
          text "empty"
      if muted:
        text shared
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    let before = sessions
        .each_ref()
        .map(|s| s.state.as_ref().unwrap().evaluations);
    action(&mut sessions, 0);
    let [fast, full] =
        core::array::from_fn(|i| sessions[i].state.as_ref().unwrap().evaluations - before[i]);
    assert_eq!(fast, 1);
    assert_eq!(full, 8, "the control must visit the entire nested list");
    for id in [1, 2, 3, 4, 0, 3, 5, 0, 1, 0].into_iter().chain([0; 24]) {
        action(&mut sessions, id);
    }
    for s in &mut sessions {
        let target = s.target("button-3").unwrap();
        s.dispatch(target, EventKind::Press, None).unwrap();
    }
    compare(&mut sessions);
}

#[test]
fn captured_props_and_local_slots_survive_only_while_their_arm_is_mounted() {
    let p = contract::compile_at_tier(
        r#"component App:
  state open = false
  state visible = true
  state title = "first"
  action toggle:
    open = !open
  action hide:
    visible = !visible
  action rename:
    title = "second"
  view:
    view:
      if open:
        text "open"
      if visible:
        Counter(title=title)
      Counter(title="other")
component Counter(title: string):
  state count = 0
  action hit:
    count = count + 1
  view:
    button press=hit testId=title:
      text `${title} ${count}`
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    assert!(!p.component_defs.is_empty());
    let mut sessions = pair(&p, FRAMES);
    for id in [0, 2, 0, 1, 0, 1, 0] {
        action(&mut sessions, id);
        for s in &mut sessions {
            if let Some(target) = s.target("second").or_else(|| s.target("first")) {
                s.dispatch(target, EventKind::Press, None).unwrap();
            }
        }
        compare(&mut sessions);
    }
}

#[test]
fn a_newly_waiting_panel_reads_the_retained_tab_selection() {
    let p = contract::compile(
        r#"component App:
  state open = false
  state shown = false
  action toggle:
    open = !open
  action reveal:
    shown = !shown
  view:
    main navigationKey="none" navigationBack="back" position="relative":
      if open:
        text "drawer"
      row role="tablist":
        button role="tab" aria-selected=true aria-controls="panel" press=toggle:
          text "choose"
      if shown:
        column position="static" role="tabpanel" id="panel":
          column navigationKey="none":
            text "contents" testId="inside"
"#,
    )
    .unwrap();
    let mut sessions = pair(
        &p,
        crate::Links {
            regions: Some(crate::TAB_REGIONS),
            columns: Some(&crate::TAB_COLUMNS),
            ..crate::DYNAMIC
        },
    );
    for id in [0, 1, 0, 0, 0] {
        action(&mut sessions, id);
    }
    assert!(sessions[0].target("inside").is_some());
    for id in [1, 0, 1, 0] {
        action(&mut sessions, id);
    }
}

#[test]
fn a_refused_turn_keeps_the_prior_reads_and_handler_addresses() {
    let p = contract::compile(
        r#"component App:
  state open = false
  state divisor = 1
  action toggle:
    open = !open
  action fail:
    divisor = 0
  view:
    column:
      if open:
        button press=toggle testId="dismiss":
          text "close"
      for i in [1, 2] key=(i / divisor):
        text `${i}`
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    action(&mut sessions, 0);
    let errors = sessions
        .each_mut()
        .map(|s| format!("{:?}", s.action(ActionsId(1), &[]).unwrap_err()));
    assert_eq!(errors[0], errors[1]);
    assert!(errors[0].contains("NonFiniteKey"));
    compare(&mut sessions);
    for s in &mut sessions {
        let result = s.action_with(ActionsId(0), &[], |_, _| Err(CoreFault::BudgetExceeded));
        assert!(matches!(result, Err(ActionError::Core(_))));
    }
    compare(&mut sessions);
    for s in &mut sessions {
        let target = s.target("dismiss").unwrap();
        s.dispatch(target, EventKind::Press, None).unwrap();
    }
    compare(&mut sessions);
}

#[test]
fn a_resource_reply_wakes_a_list_after_repeated_skips() {
    let p = contract::compile(
        r#"type Row = {
  id: number,
  title: string,
}
source rows() as shape Row[]:
  url "https://rows.example/rows"
component App:
  resource list = rows() as shape Row[] else empty()
  state open = false
  action toggle:
    open = !open
  action again:
    refresh list
  view:
    column:
      if open:
        text "drawer"
      for item in list key=item.id:
        text item.title testId="row"
"#,
    )
    .unwrap();
    let mut sessions = pair(
        &p,
        crate::Links {
            fetches: Some(exact_core_fetch::FETCHES),
            ..crate::DYNAMIC
        },
    );
    for title in ["first", "next"] {
        if title == "next" {
            action(&mut sessions, 1);
        }
        for s in &mut sessions {
            let cap = s.take_http().pop().unwrap().capability;
            let body = format!(r#"[{{"id":1,"title":"{title}"}}]"#);
            let value = s.decode_http(cap, body.as_bytes());
            s.settle_answer(cap, value).unwrap();
            assert_eq!(
                s.reader().get(s.target("row").unwrap()).unwrap().text,
                title
            );
        }
        compare(&mut sessions);
        action(&mut sessions, 0);
        action(&mut sessions, 0);
    }
}

#[test]
fn edits_on_both_sides_of_a_retained_range_use_absolute_positions() {
    let p = contract::compile(
        r#"component App:
  state open = false
  state items = [1, 2, 1]
  action toggle:
    open = !open
  action reorder:
    items = [2, 1, 3, 1]
    open = !open
  view:
    column:
      if open:
        text "before"
      for n in range(256) key=n:
        text `${n}`
      for item, i in items key=item:
        text `${i} ${item}`
      if open:
        text "after"
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    #[cfg(debug_assertions)]
    let before = sessions
        .each_ref()
        .map(|s| s.core().table_work().read().keys_compared);
    action(&mut sessions, 0);
    #[cfg(debug_assertions)]
    {
        let [fast, full] = core::array::from_fn(|i| {
            sessions[i].core().table_work().read().keys_compared - before[i]
        });
        assert!(fast < 10, "{fast}");
        assert!(full >= 256, "{full}");
    }
    for id in [1, 0, 0, 1, 0] {
        action(&mut sessions, id);
    }
}

#[test]
fn an_ask_revisits_its_value_reader_even_before_the_reply() {
    let p = contract::compile(
        r#"component App:
  state open = false
  resource reply = read(open) as shape number
  resource other = read(false) as shape number
  action toggle:
    open = !open
  view:
    column:
      if open:
        text "drawer"
      text `answer ${reply}`
      for n in range(3) key=n:
        text `other ${n} ${other}`
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    for s in &mut sessions {
        assert_eq!(s.take_calls().len(), 2);
    }
    for n in 1..=3 {
        let skipped = action(&mut sessions, 0);
        assert_eq!(skipped, 3);
        let [a, b] = sessions.each_mut().map(|s| {
            let [call] = s.take_calls().try_into().ok().expect("one ask");
            call
        });
        assert_eq!(a.call.args, b.call.args);
        for (s, call) in sessions.iter_mut().zip([a, b]) {
            s.settle_work(call.capability, Some(Value::Number(n as f64)))
                .unwrap();
        }
        compare(&mut sessions);
    }
}

#[test]
fn a_page_question_revisits_both_the_projection_and_the_keyed_subject() {
    const LINKS: crate::Links = crate::Links {
        property_mask: crate::DYNAMIC.property_mask | crate::PAGINATED,
        data: Some(&crate::SOURCES.with_pages()),
        fetches: Some(exact_core_fetch::with_pages(
            exact_core_fetch::FAILURE_RECORDS,
        )),
        ..crate::DYNAMIC
    };
    let source = r#"type Page = {
  items: number[64],
  after: number?,
}
component App:
  state open = false
  resource feed = read(cursor)
    pages cursor: number
    next page => page.after
    limit 10
    as shape Page
  derive rows = feed.map(page => page.items).flat()
  action advance:
    open = !open
    more feed
  view:
    column:
      for i in rows key=i:
        text `${i}` testId=`item-${i}`
"#;
    for sole in [false, true] {
        let siblings = if sole {
            ""
        } else {
            r#"      if open:
        text "drawer"
      text `count ${rows.length}` testId="count"
      for n in range(3) key=n:
        text `other ${n}`
"#
        };
        let p = contract::compile(&format!("{source}{siblings}")).unwrap();
        let mut sessions = pair(&p, LINKS);
        let state = sessions[0].state.as_ref().unwrap();
        assert_eq!(state.region.as_ref().unwrap().rows.is_some(), sole);
        assert!(matches!(
            state.derives[0].unwrap().alias,
            Some(Alias::Projection)
        ));
        for n in 1..=3 {
            if n > 1 {
                let existing = n - 1;
                assert_eq!(
                    action(&mut sessions, 0),
                    if sole { 0 } else { 3 + existing }
                );
            }
            let skipped = saved_nodes(&mut sessions, |s| {
                let [call] = s.take_calls().try_into().ok().expect("one page");
                let item = Value::Number(n as f64);
                let page = Value::record(vec![Value::list(vec![item.clone()]), Value::some(item)]);
                s.settle_work(call.capability, Some(page)).unwrap();
                assert!(s.target(&format!("item-{n}")).is_some());
            });
            // On the second landing the open drawer is also retained.
            assert_eq!(skipped, if sole { n - 1 } else { 3 + usize::from(n == 2) });
        }
    }
}

#[test]
fn indexed_member_answers_revisit_only_the_family_and_its_rows() {
    let source = r#"component App:
  state keys = [1, 2, 1]
  resource answers = read(id) for id in keys as shape number
  action reorder:
    keys = [2, 1]
  view:
    column:
      for answer, i in answers key=i:
        text `${answer}`
"#;
    for sole in [false, true] {
        let siblings = if sole {
            ""
        } else {
            r#"      for n in range(3) key=n:
        text `other ${n}`
"#
        };
        let p = contract::compile(&format!("{source}{siblings}")).unwrap();
        let mut sessions = pair(&p, crate::DYNAMIC);
        let mut work = sessions.each_mut().map(Session::take_calls);
        for (n, untouched) in [(7., 2), (8., 1)] {
            let mut calls = work.iter_mut().map(|calls| calls.pop().unwrap());
            let skipped = saved_nodes(&mut sessions, |s| {
                s.settle_work(calls.next().unwrap().capability, Some(Value::Number(n)))
                    .unwrap();
            });
            assert_eq!(skipped, untouched + if sole { 0 } else { 3 });
        }
        let saved = action(&mut sessions, 0);
        if !sole {
            assert_eq!(saved, 3);
        }
    }
}

#[test]
fn a_local_write_follows_the_frame_address_even_when_uses_share_a_slot() {
    let p = contract::compile_at_tier(
        r#"component App:
  state open = false
  resource reply = read(open) as shape number
  view:
    column:
      column:
        Counter(label="first")
      for name in ["key:/0"] key=name:
        Counter(label=name)
      if open:
        text `drawer ${reply}`
      for n in range(3) key=n:
        text `other ${n}`
component Counter(label: string):
  state count = 0
  action hit:
    count = count + 1
  view:
    button press=hit testId=label:
      text `${label} ${count}`
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    let mut sessions = pair(&p, FRAMES);
    assert_eq!(p.component_defs.len(), 1);
    let open = SlotsId(
        p.slots
            .iter()
            .position(|slot| p.str(slot.name) == "open")
            .unwrap() as u32,
    );
    for s in &mut sessions {
        assert_eq!(s.take_calls().len(), 1);
    }
    for (label, toggle) in [
        ("first", None),
        ("key:/0", Some(true)),
        ("first", Some(false)),
        ("key:/0", None),
    ] {
        let skipped = saved_nodes(&mut sessions, |s| {
            if let Some(value) = toggle {
                s.set_slots_direct(&[(open, Value::Bool(value))]);
            }
            let target = s.target(label).unwrap();
            s.dispatch(target, EventKind::Press, None).unwrap();
            assert_eq!(s.take_calls().len(), usize::from(toggle.is_some()));
        });
        assert_eq!(skipped, if label == "first" { 5 } else { 6 });
    }
}

#[test]
fn a_hidden_local_is_committed_for_the_next_handler() {
    let p = contract::compile_at_tier(
        r#"component App:
  view:
    column:
      Counter(label="left")
      Counter(label="right")
component Counter(label: string):
  state count = 0
  state shown = false
  action hit:
    count = count + 1
  action reveal:
    shown = true
  view:
    column:
      button press=hit testId=label:
        text "add"
      button press=reveal testId=`show-${label}`:
        text "show"
      if shown:
        text `${count}` testId=`count-${label}`
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    let mut sessions = pair(&p, FRAMES);
    assert_eq!(p.component_defs.len(), 1);
    for id in ["left", "right", "left", "show-left", "show-right"] {
        let hidden = !id.starts_with("show-");
        if hidden {
            super::local_write_tests::mark_local_read(&sessions[1], id);
        }
        let before = sessions[0].state.as_ref().unwrap().evaluations;
        let skipped = saved_nodes(&mut sessions, |s| {
            let target = s.target(id).unwrap();
            s.dispatch(target, EventKind::Press, None).unwrap();
        });
        if hidden {
            assert_eq!(sessions[0].state.as_ref().unwrap().evaluations, before);
            assert!(skipped > 0);
        } else {
            assert_eq!(skipped, 5 + usize::from(id == "show-right"));
        }
    }
    let s = &sessions[0];
    for (id, count) in [("count-left", "2"), ("count-right", "1")] {
        assert_eq!(s.reader().get(s.target(id).unwrap()).unwrap().text, count);
    }
}

fn panels(n: usize, nested: bool) -> Plan {
    let mut children = String::from(
        r#"if sidebar:
  button press=toggleSidebar testId="hide" tabindex=0:
    text "sidebar"
if showing:
  list virtualized=true estimated-item-height=24 height=96 width=120 testId="port":
    for i in range(count) key=(i / divisor):
      view height=24 testId=`item-${i}`:
        text `${label} ${i}`
"#,
    );
    for i in 0..10 {
        children.push_str(&format!(
            "column width=32:\n  for j in range({n}) key=j:\n    text `panel {i} ${{j}}`\n"
        ));
    }
    children.push_str(
        r#"if drawer:
  text "drawer" testId="drawer"
if modal:
  button press=toggleModal testId="close" tabindex=0:
    text "overlay"
"#,
    );
    let mut source = String::from(
        r#"component App:
  state sidebar = true
  state modal = false
  state drawer = false
  state showing = true
  state count = 100
  state divisor = 1
  state label = "start"
  action toggleSidebar:
    sidebar = !sidebar
  action toggleModal:
    modal = !modal
  action toggleDrawer:
    drawer = !drawer
  action toggleList:
    showing = !showing
  action shrink:
    count = 12
    drawer = !drawer
  action change:
    label = "next"
    modal = !modal
  action fail:
    divisor = 0
    sidebar = !sidebar
  view:
    main:
"#,
    );
    if nested {
        source.push_str("      column:\n        row inert=modal testId=\"wrap\":\n");
    }
    for line in children.lines() {
        source.push_str(if nested { "          " } else { "      " });
        source.push_str(line);
        source.push('\n');
    }
    if nested {
        // Keep the row inside the region interval so it is itself rendered.
        source.push_str("      if !showing:\n        text \"empty\"\n");
    }
    contract::compile(&source).unwrap()
}

fn panel_session(p: &Plan) -> Session {
    let s = crate::boot(p, 1, Constraints::new(960 * 64, 600 * 64)).unwrap();
    assert!(s.windows().is_some());
    assert_eq!(s.keeps_rows(), Some(false));
    s
}

fn refill(sessions: &mut [Session; 2], mut offset: f64) {
    for _ in 0..10 {
        let [a, b] = sessions.each_mut().map(|s| {
            let port = s.target("port").unwrap();
            let f = s.report_window(port, offset).unwrap();
            (f.offset, f.maximum, f.measured, f.reached_start, f.reached)
        });
        assert_eq!(a, b);
        compare(sessions);
        if a.2 && a.0 == offset {
            return;
        }
        offset = a.0;
    }
    panic!("fixed rows did not settle");
}

fn exercise_panels(nested: bool) {
    use crate::vocab::PropId;
    let p = panels(16, nested);
    let mut sessions = core::array::from_fn(|_| panel_session(&p));
    compare(&mut sessions);
    refill(&mut sessions, 0.);
    let port = sessions[0].target("port").unwrap();
    let hide = sessions[0].target("hide").unwrap();
    for id in [1, 1, 2, 0, 0, 2] {
        // Ten columns of sixteen rows, the managed list node, and either
        // the open drawer or the sidebar button and its label.
        let saved = action(&mut sessions, id);
        assert_eq!(saved, 171 + if id == 0 { 1 } else { 2 });
        for name in ["port", "wrap", "hide", "drawer", "close"] {
            assert_eq!(sessions[0].target(name), sessions[1].target(name));
        }
        for s in &sessions {
            assert_eq!(s.target("port"), Some(port));
            if nested {
                let row = s.reader().get(s.target("wrap").unwrap()).unwrap();
                assert_eq!(
                    row.properties.flag(PropId::Inert as u16),
                    Some(s.target("close").is_some())
                );
                if id == 1 {
                    assert_eq!(s.target("hide"), Some(hide));
                    let reader = s.reader();
                    let inert = reader.ancestor(hide, |id| {
                        reader
                            .get(id)
                            .unwrap()
                            .properties
                            .flag(PropId::Inert as u16)
                            == Some(true)
                    });
                    assert_eq!(inert.is_some(), s.target("close").is_some());
                    let button = reader.get(hide).unwrap();
                    assert!(matches!(
                        button
                            .properties
                            .carried()
                            .unwrap()
                            .get(PropId::TabIndex as u16),
                        Some(exact_core::scene_delta::columns::Value::Int(0))
                    ));
                }
            }
        }
    }
    refill(&mut sessions, 1200.);
    assert!(sessions[0].target("item-50").is_some());
    assert!(action(&mut sessions, 2) >= 171);
    for s in &mut sessions {
        assert!(s
            .action_with(ActionsId(4), &[], |_, _| Err(CoreFault::BudgetExceeded))
            .is_err());
    }
    compare(&mut sessions);
    let errors = sessions
        .each_mut()
        .map(|s| format!("{:?}", s.action(ActionsId(6), &[]).unwrap_err()));
    assert_eq!(errors[0], errors[1]);
    assert!(errors[0].contains("NonFiniteKey"));
    compare(&mut sessions);
    for id in [5, 1, 4] {
        assert!(action(&mut sessions, id) >= 170);
    }
    refill(&mut sessions, 180.);
    assert!(sessions[0].target("item-50").is_none());
    action(&mut sessions, 3);
    for s in &sessions {
        assert!(s.target("port").is_none());
        assert!(s.window_position(port).is_none());
    }
    action(&mut sessions, 2);
    action(&mut sessions, 3);
    refill(&mut sessions, 0.);
    saved_nodes(&mut sessions, |s| {
        let target = s.target("hide").unwrap();
        s.dispatch(target, EventKind::Press, None).unwrap();
        assert!(s.target("hide").is_none());
    });
}

#[test]
fn managed_windows_survive_sibling_edits_refills_and_refusals() {
    exercise_panels(false);
}

#[test]
fn changing_a_wrappers_inert_flag_keeps_its_clean_children() {
    exercise_panels(true);
}

#[test]
fn a_gated_walk_retains_nested_sites_until_a_panel_needs_selection() {
    let p = contract::compile(
        r#"component App:
  state open = false
  state shown = false
  action toggle:
    open = !open
  action show:
    shown = !shown
  view:
    main navigationKey="none" navigationBack="back" position="relative":
      row inert=open:
        if open:
          text "drawer"
        for i in range(12) key=i:
          text `item ${i}`
      row role="tablist":
        button role="tab" aria-selected=true aria-controls="panel" press=toggle:
          text "choose"
      if shown:
        column position="static" role="tabpanel" id="panel":
          column navigationKey="none":
            text "contents" testId="inside"
"#,
    )
    .unwrap();
    let mut sessions = pair(
        &p,
        crate::Links {
            regions: Some(crate::TAB_REGIONS),
            columns: Some(&crate::TAB_COLUMNS),
            ..crate::DYNAMIC
        },
    );
    assert_eq!(action(&mut sessions, 0), 15);
    action(&mut sessions, 1);
    assert!(sessions[0].target("inside").is_some());
    for id in [0, 0, 1, 0, 1] {
        action(&mut sessions, id);
    }
}

#[test]
fn two_windows_in_one_branch_keep_their_own_readers_and_scroll_positions() {
    let p = contract::compile(
        r#"component App:
  state open = false
  state label = "a"
  state shown = true
  action toggle:
    open = !open
  action edit:
    open = !open
    label = "b"
  action show:
    shown = !shown
  view:
    column:
      if open:
        text "drawer"
      if shown:
        for group in [1, 2] key=group:
          list virtualized=true height=96 width=120 estimated-item-height=24 testId=(group == 1 ? "port" : "other"):
            for i in range(100) key=i:
              view height=24:
                text (group == 1 ? label : "stable") testId=`row-${group}-${i}`
      for n in range(8) key=n:
        text `fixed ${n}`
"#,
    )
    .unwrap();
    let mut sessions = core::array::from_fn(|_| panel_session(&p));
    compare(&mut sessions);
    refill(&mut sessions, 960.);
    assert_eq!(action(&mut sessions, 0), 10);
    assert_eq!(action(&mut sessions, 1), 8);
    let s = &sessions[0];
    for (id, label) in [("row-1-40", "b"), ("row-2-0", "stable")] {
        assert_eq!(s.reader().get(s.target(id).unwrap()).unwrap().text, label);
    }
    for id in [0, 2, 0, 2] {
        action(&mut sessions, id);
    }
    refill(&mut sessions, 0.);
}

#[test]
fn selection_reuses_unchanged_items_beside_a_conditional_header() {
    let p = contract::compile(
        r#"component App:
  state selected = 0
  derive flags = range(91).map(i => i == selected)
  action select:
    selected = 1 - selected
  view:
    column:
      if selected == 1:
        text "Next" testId="next"
      column:
        for active, i in flags key=i:
          row:
            text i.toString()
            text (active ? "here" : "other") testId=`label-${i}`
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    let ids = (0..91)
        .map(|i| sessions[0].target(&format!("label-{i}")).unwrap())
        .collect::<Vec<_>>();
    for selected in [1, 0, 1, 0] {
        for s in &mut sessions {
            assert!(matches!(
                work_tests::abort_action(s, ActionsId(0)),
                ActionError::Core(_)
            ));
        }
        compare(&mut sessions);
        let saved = action(&mut sessions, 0);
        let s = &sessions[0];
        assert_eq!(s.target("next").is_some(), selected == 1);
        for (i, &id) in ids.iter().enumerate() {
            assert_eq!(s.target(&format!("label-{i}")), Some(id));
            assert_eq!(
                s.reader().get(id).unwrap().text,
                if i == selected { "here" } else { "other" }
            );
        }
        assert_eq!(saved, 89 * 3);
    }
}

#[test]
fn landing_reuses_empty_pages_outside_the_preview_band() {
    let source = r#"component App:
  state current = 0
  state target = 0
  action position(x: number, y: number):
    target = round(x / 360)
  action commit:
    current = target
  view:
    column:
      text `Page ${current}` testId="title"
      scroll width=360 height=440 overflow-x="auto" overflow-y="hidden" scroll-snap-type="x mandatory" scroll=position scrollend=commit:
        row width=32760 flex-shrink=0:
          for i in range(91) key=i:
            column width=360 flex-shrink=0 scroll-snap-align="start":
              if i >= current - 1 && i <= current + 1:
                for j in range(16) key=j:
                  text `Page ${i} row ${j}` testId=`row-${i}-${j}`
"#;
    let mixed = source.replace(
        "      scroll width",
        "      if current == 1:\n        text \"Next\"\n      scroll width",
    );
    for app in [source, mixed.as_str()] {
        let mut p = contract::compile(app).unwrap();
        p.code_mut().resize(64 * 1024, 0);
        let p = Plan::decode_admitted::<{ exact_plan::table_id::ALL_MASK }>(&p.encode()).unwrap();
        assert!(p.is_code_paged());
        let mut sessions = pair(&p, crate::DYNAMIC);
        let mut previous = 0i32;
        for page in [1i32, 2, 90, 0] {
            saved_nodes(&mut sessions, |s| {
                s.action(
                    ActionsId(0),
                    &[Value::Number(f64::from(page * 360)), Value::Number(0.)],
                )
                .unwrap();
            });
            let saved = action(&mut sessions, 1);
            let s = &sessions[0];
            let title = s.target("title").unwrap();
            assert_eq!(
                s.reader().get(title).unwrap().text,
                format!("Page {page}").as_str()
            );
            let mut empty = 0;
            for i in 0..91 {
                let mounted = (page - i).abs() <= 1;
                assert_eq!(s.target(&format!("row-{i}-15")).is_some(), mounted);
                empty += usize::from(!mounted && (previous - i).abs() > 1);
            }
            assert!(saved >= empty, "saved {saved} of {empty} empty pages");
            previous = page;
        }
        assert!(!p.is_code_materialized());
    }
}

#[test]
fn keyed_siblings_retain_local_writes_across_insertions_and_key_changes() {
    let p = contract::compile_at_tier(
        r#"component App:
  state open = false
  state names = ["a", "a:/", "a:/0"]
  action toggle:
    open = !open
  action move:
    names = ["a:/0", "a", "a:/"]
  action shrink:
    names = ["a:/", "a"]
  view:
    column:
      if open:
        text "heading"
      for name, i in names key=name:
        Counter(label=name)
        if i == 1 && open:
          text "detail"
      if open:
        text "footer"
component Counter(label: string):
  state count = 0
  action hit:
    count = count + 1
  view:
    button press=hit testId=label:
      text `${label} ${count}` testId=`count-${label}`
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    let mut sessions = pair(&p, FRAMES);
    let slot = sessions[0].target("count-a:/").unwrap();
    for (turn, id) in [0, 1, 0, 2, 0].into_iter().enumerate() {
        action(&mut sessions, id);
        let saved = saved_nodes(&mut sessions, |s| {
            let button = s.target("a:/").unwrap();
            s.dispatch(button, EventKind::Press, None).unwrap();
            assert_eq!(s.target("count-a:/"), Some(slot));
            assert_eq!(
                s.reader().get(slot).unwrap().text,
                format!("a:/ {}", turn + 1).as_str()
            );
        });
        assert!(saved >= 2);
    }
}

#[test]
fn an_empty_page_can_start_reading_a_second_condition() {
    let source = r#"component App:
  state enabled = false
  state visible = false
  action enable:
    enabled = !enabled
  action show:
    visible = !visible
  view:
    column:
      for i in range(3) key=i:
        column:
          if enabled && visible:
            text "visible" testId=`page-${i}`
"#;
    for tail in ["", "      if enabled:\n        text \"heading\"\n"] {
        let p = contract::compile(&format!("{source}{tail}")).unwrap();
        let mut sessions = pair(&p, crate::DYNAMIC);
        for (id, visible) in [(0, false), (1, true), (0, false), (0, true)] {
            action(&mut sessions, id);
            assert_eq!(sessions[0].target("page-2").is_some(), visible);
        }
    }
}

#[test]
fn keyed_rows_beside_virtual_window_reuse_unchanged_items() {
    let p = contract::compile(
        r#"component App:
  state selected = 0
  derive flags = range(30).map(i => i == selected)
  action select:
    selected = (selected + 1) % 30
  view:
    row:
      column:
        for active, i in flags key=i:
          row:
            text `item ${i}`
            text (active ? "on" : "off") testId=`flag-${i}`
      list virtualized=true height=96 width=120 estimated-item-height=24 testId="port":
        for i in range(40) key=i:
          view height=24:
            text `row ${i}` testId=`wrow-${i}`
"#,
    )
    .unwrap();
    let mut sessions = core::array::from_fn(|_| panel_session(&p));
    compare(&mut sessions);
    refill(&mut sessions, 0.);
    for _ in 0..3 {
        let saved = action(&mut sessions, 0);
        // 28 unchanged keyed rows (3 nodes each) plus the unchanged window column.
        assert!(saved >= 28 * 3, "expected keyed row reuse, saved {saved}");
    }
}

#[test]
fn single_node_conditional_and_stateless_component_reuse_inner_siblings() {
    let p = contract::compile_at_tier(
        r#"component App:
  state ready = true
  state note = "a"
  action edit:
    note = note == "a" ? "b" : "a"
  action toggle:
    ready = !ready
  view:
    column:
      if ready:
        row:
          Shell(note=note)
          list virtualized=true height=96 width=120 estimated-item-height=24 testId="port":
            for i in range(40) key=i:
              view height=24:
                text `row ${i}`
      if false:
        Shell(note="unused")
component Shell(note: string):
  view:
    row:
      text note testId="note"
      column:
        for i in range(20) key=i:
          text `fixed ${i}` testId=`fixed-${i}`
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    assert_eq!(p.component_uses.len(), 2);
    let mut sessions = pair(&p, FRAMES);
    refill(&mut sessions, 0.);
    let saved = action(&mut sessions, 0);
    assert!(saved >= 20, "expected inner sibling reuse, saved {saved}");
    // Unmount and remount cleanly without losing parity or subsequent reuse.
    action(&mut sessions, 1);
    assert!(sessions[0].target("note").is_none());
    action(&mut sessions, 1);
    assert!(sessions[0].target("note").is_some());
    refill(&mut sessions, 0.);
    let saved_after_remount = action(&mut sessions, 0);
    assert!(
        saved_after_remount >= 20,
        "expected reuse after remount, saved {saved_after_remount}"
    );
}

#[test]
fn tabbed_window_without_tab_props_preserves_sibling_reuse() {
    let mut p = contract::compile(
        r#"component App:
  state open = false
  action toggle:
    open = !open
  view:
    main navigationKey="none" navigationBack="back" position="relative":
      row role="tablist":
        button role="tab" aria-selected=true aria-controls="panel-main" press=toggle:
          text "Main"
      if open:
        text "drawer" testId="drawer"
      column:
        for i in range(20) key=i:
          text `side ${i}`
      column position="static" role="tabpanel" id="panel-main":
        column navigationKey="none":
          list virtualized=true height=96 width=120 estimated-item-height=24 testId="port":
            for i in range(40) key=i:
              view height=24 role="group":
                text `row ${i}`
"#,
    )
    .unwrap();
    // Looking up a role should read only its bytecode page.
    p.code_mut().resize(128 * 1024, 0);
    const TABLES: u128 = crate::DYNAMIC.inspection_tables::<{ u32::MAX }>();
    let input = crate::PlanInput::decode::<TABLES>(&p.encode()).unwrap();
    let p = input.plan();
    assert!(p.is_code_paged());
    let links = crate::Links {
        regions: Some(crate::TAB_REGIONS),
        columns: Some(&crate::TAB_COLUMNS),
        ..crate::DYNAMIC
    };
    let mut sessions = pair(p, links);
    assert!(!p.is_code_materialized());
    refill(&mut sessions, 0.);
    // First turn after boot's panel-opening pass seeds sibling parts; later turns reuse them.
    action(&mut sessions, 0);
    let saved = action(&mut sessions, 0);
    assert!(
        saved >= 20,
        "non-tab window should not disable sibling reuse, saved {saved}"
    );
    let saved = action(&mut sessions, 0);
    assert!(
        saved >= 20,
        "subsequent turns should keep reusing siblings, saved {saved}"
    );
}

#[test]
fn window_row_with_multiple_reactive_checks_skips_unchanged_hover_rows() {
    let p = contract::compile(
        r##"component App:
  state hovered = 0
  action next:
    hovered = (hovered + 1) % 6
  view:
    column width=300 height=264:
      text "Header" height=24
      list virtualized=true height=240 width=300 estimated-item-height=24 testId="port":
        for i in range(60) key=i:
          row height=24 background-color=(i == hovered ? "#222222" : "#111111"):
            text `item ${i}` color=(i == hovered ? "#ffffff" : "#888888")
            if i == hovered:
              text "active" testId=`act-${i}`
"##,
    )
    .unwrap();
    let mut s = boot_selected(&p, 1, Default::default(), "/", 0., crate::DYNAMIC).unwrap();
    let port = s.target("port").unwrap();
    let _ = s.report_window(port, 0.).unwrap();
    if let Some(rev) = s.take_revision() {
        s.acknowledge(rev.epoch).unwrap();
    }
    for next_idx in [1usize, 2, 3] {
        let before = s.state.as_ref().unwrap().evaluations;
        s.action(ActionsId(0), &[]).unwrap();
        if let Some(rev) = s.take_revision() {
            s.acknowledge(rev.epoch).unwrap();
        }
        let evaluated = s.state.as_ref().unwrap().evaluations - before;
        // Only the old hovered row (3 nodes) and new hovered row (4 nodes) render.
        assert!(
            evaluated <= 8,
            "unchanged mounted rows should skip re-render, evaluated {evaluated} nodes"
        );
        assert!(s.target(&format!("act-{next_idx}")).is_some());
        assert!(s.target(&format!("act-{}", next_idx - 1)).is_none());
    }
}

#[test]
fn a_binding_inside_a_window_row_condition_reads_the_inner_item() {
    let p = contract::compile(
        r#"component App:
  state selected = 1
  action select:
    selected = 2
  view:
    column:
      for group in [0] key=group:
        list virtualized=true width=120 height=96 estimated-item-height=24 testId="port":
          for i in range(40) key=i:
            view height=24:
              if i >= 0:
                text (i == selected ? "on" : "off") testId=`flag-${i}`
"#,
    )
    .unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(960 * 64, 600 * 64)).unwrap();
    s.report_window(s.target("port").unwrap(), 0.).unwrap();
    let first = s.target("flag-1").unwrap();
    let next = s.target("flag-2").unwrap();
    assert_eq!(s.reader().get(first).unwrap().text, "on");
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(s.reader().get(first).unwrap().text, "off");
    assert_eq!(s.reader().get(next).unwrap().text, "on");
}

#[test]
fn a_window_row_can_start_reading_its_outer_item_without_changing_text() {
    let p = contract::compile(
        r#"component App:
  state show = false
  state name = "old"
  action reveal:
    show = true
  action rename:
    name = "new"
  view:
    column:
      for group, index in [name] key=index:
        list virtualized=true width=120 height=96 estimated-item-height=24 testId="port":
          for i in range(40) key=i:
            text (show ? group : "old") height=24 testId=`flag-${i}`
"#,
    )
    .unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(960 * 64, 600 * 64)).unwrap();
    let first = s.target("flag-0").unwrap();
    assert_eq!(s.reader().get(first).unwrap().text, "old");
    s.action(ActionsId(0), &[]).unwrap();
    s.action(ActionsId(1), &[]).unwrap();
    assert_eq!(s.reader().get(first).unwrap().text, "new");
}

#[test]
fn a_window_fill_can_select_a_sibling_panel() {
    let p = contract::compile_at_tier(
        r#"component App:
  view:
    column navigationKey="none" navigationBack="back" position="relative":
      row role="tablist":
        button height=24 role="tab" aria-controls="panel-a" aria-label="A"
        button height=24 role="tab" aria-controls="panel-b" aria-label="B"
      list virtualized=true listStyle="none" width=120 height=96 estimated-item-height=24 testId="port":
        for i in range(100) key=i:
          view height=24:
            Wrapper():
              text `item ${i}` aria-controls="panel-b" aria-selected=true
            Wrapper()
      column position="static" role="tabpanel" id="panel-a":
        view navigationKey="none" height=12 testId="first"
      column position="static" role="tabpanel" id="panel-b":
        view navigationKey="none" height=12 testId="second"
component Wrapper:
  slot
  view:
    view:
      children
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    assert_eq!(p.component_slots.len(), 1);
    let links = crate::Links {
        regions: Some(crate::TAB_REGIONS),
        columns: Some(&crate::TAB_COLUMNS),
        ..FRAMES
    };
    let s = boot_selected(&p, 1, Constraints::new(240 * 64, 480 * 64), "/", 0., links).unwrap();
    assert!(s.target("first").is_none());
    assert!(s.target("second").is_some());
    let region = s.state.as_ref().unwrap().region.as_ref().unwrap();
    let program = crate::lists::cells::authored(region.program::<{ u32::MAX }>());
    assert!(crate::tabs::window_link(program).is_some());
}
