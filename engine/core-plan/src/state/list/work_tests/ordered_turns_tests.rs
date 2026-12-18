use super::*;

fn boot(p: &Plan) -> Session {
    crate::boot(p, 1, Constraints::new(240 * 64, 480 * 64)).unwrap()
}

fn window_regions(p: &Plan) -> Vec<u32> {
    p.regions
        .iter()
        .enumerate()
        .filter_map(|(i, r)| crate::lists::enabled(p, r.parent?).then_some(i as u32))
        .collect()
}

/// The site of the first test id a state sets: the wrapping column's, before the rows'.
fn wrapping_test_id(p: &Plan) -> ReadSite {
    let found = (0..p.nodes.len() as u32).find_map(|n| {
        let node = p.node(exact_plan::NodesId(n));
        node.bindings.iter().find(|&id| {
            let b = p.binding(id);
            b.id == exact_schema::PropId::TestId as u16 && crate::literal_value(p, &b).is_none()
        })
    });
    ReadSite::Binding(found.unwrap())
}

/// The shared limit crossed at `site`, which names itself.
fn oversized_at(error: ActionError, site: ReadSite) {
    assert!(
        matches!(&error, ActionError::Trap(Trap::Reader { site: at, cause })
            if *at == site && matches!(**cause, Trap::ValueTooLarge { .. })),
        "{error:?}"
    );
}

fn oversized(error: ActionError, region: u32) {
    assert!(
        matches!(&error, ActionError::Trap(Trap::Reader {
            site: ReadSite::Region(at), cause,
        }) if *at == region && matches!(**cause, Trap::ValueTooLarge { .. })),
        "{error:?}"
    );
}

#[test]
fn an_outer_only_edit_counts_the_retained_window() {
    let p = contract::compile(
        r#"component App
  state weight = ""
  state label = "old"
  action fill(value: string)
    weight = value
  action rename(value: string)
    label = value
  view
    column position="relative"
      for group in [1, 2] key=group
        column position="relative" testId=(group == 2 ? label : "first-group")
          if group == 1
            list listStyle="none" virtualized=true estimated-item-height=24 initial-item-count=12 height=96 width=120 testId="port"
              for i in range(32) key=i
                view height=24 testId=weight
"#,
    )
    .unwrap();
    let mut s = boot(&p);
    s.action(ActionsId(0), &[Value::str(&"x".repeat(4 * 1024 * 1024))])
        .unwrap();
    drain(&mut s);
    let epoch = s.reader().epoch();
    let old = s.target("old").unwrap();
    let port = s.target("port").unwrap();
    let position = s.window_position(port);
    let error = s
        .action(ActionsId(1), &[Value::str(&"y".repeat(24 * 1024 * 1024))])
        .unwrap_err();
    oversized_at(error, wrapping_test_id(&p));
    assert_eq!(s.target("old"), Some(old));
    assert_eq!(s.window_position(port), position);
    assert_eq!(s.reader().epoch(), epoch);
    assert!(s.take_revision().is_none());
    assert!(matches!(
        s.action_with(ActionsId(1), &[Value::str("aborted")], |_, _| Err(
            CoreFault::BudgetExceeded
        )),
        Err(ActionError::Core(CoreVerdict::Refused(
            exact_core::RefusalCause::Fault(CoreFault::BudgetExceeded)
        )))
    ));
    assert_eq!(s.target("old"), Some(old));
    assert_eq!(s.window_position(port), position);
    assert_eq!(s.reader().epoch(), epoch);
    assert!(s.take_revision().is_none());
    s.action(ActionsId(1), &[Value::str("new")]).unwrap();
    assert_eq!(s.target("new"), Some(old));
}

#[test]
fn an_eager_edit_does_not_prepare_a_removed_groups_window() {
    let p = contract::compile(
        r#"component App
  state groups = [1, 2]
  state divisor = 1
  state label = "old"
  action remove
    groups = [2]
    divisor = 0
    label = "new"
  view
    column position="relative"
      for group in groups key=group
        column position="relative" testId=`group-${group}`
          if group == 1
            list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="port"
              for i in range(32) key=(i / divisor)
                view height=24
          column position="relative"
            for j in [1] key=j
              text label testId=`label-${group}`
"#,
    )
    .unwrap();
    let mut s = boot(&p);
    let kept = s.target("group-2").unwrap();
    let text = s.target("label-2").unwrap();
    assert_eq!(s.reader().get(text).unwrap().text, "old");
    assert!(s.target("port").is_some());
    drain(&mut s);
    let epoch = s.reader().epoch();
    let port = s.target("port").unwrap();
    assert!(matches!(
        s.action_with(ActionsId(0), &[], |_, _| Err(CoreFault::BudgetExceeded)),
        Err(ActionError::Core(CoreVerdict::Refused(
            exact_core::RefusalCause::Fault(CoreFault::BudgetExceeded)
        )))
    ));
    assert_eq!(s.target("port"), Some(port));
    assert_eq!(s.target("group-2"), Some(kept));
    assert_eq!(s.reader().get(text).unwrap().text, "old");
    assert_eq!(s.reader().epoch(), epoch);
    assert!(s.take_revision().is_none());
    s.action(ActionsId(0), &[]).unwrap();
    assert!(s.target("port").is_none());
    assert!(s.target("group-1").is_none());
    assert_eq!(s.target("group-2"), Some(kept));
    assert_eq!(s.reader().get(text).unwrap().text, "new");
}

#[test]
fn a_kept_window_budget_refuses_before_the_later_eager_key() {
    window_budget_refuses_before_the_later_eager_key("[1]");
}

#[test]
fn a_full_window_render_refuses_before_the_later_eager_key() {
    window_budget_refuses_before_the_later_eager_key("groups");
}

fn window_budget_refuses_before_the_later_eager_key(repeat: &str) {
    let p = contract::compile(&format!(
            r#"component App
  state groups = [1, 2]
  state divisor = 1
  state label = "old"
  action weigh(value: string)
    divisor = 0
    label = value
  view
    column position="relative"
      for group in {repeat} key=group
        column position="relative"
          list listStyle="none" virtualized=true estimated-item-height=24 initial-item-count=12 height=96 width=120 testId="first"
            for i in range(32) key=i
              view height=24 testId=label
          list listStyle="none" virtualized=true estimated-item-height=24 initial-item-count=12 height=96 width=120 testId="second"
            for i in range(32) key=i
              view height=24 testId=label
          column position="relative"
            for j in [1] key=(j / divisor)
              view height=24
        if group == 2
          view height=24
"#,
        ))
        .unwrap();
    let mut s = boot(&p);
    drain(&mut s);
    let epoch = s.reader().epoch();
    let before = ["first", "second"].map(|name| s.target(name).unwrap());
    let error = s
        .action(ActionsId(0), &[Value::str(&"x".repeat(4 * 1024 * 1024))])
        .unwrap_err();
    oversized(error, window_regions(&p)[1]);
    assert_eq!(s.reader().epoch(), epoch);
    assert!(s.take_revision().is_none());
    assert_eq!(
        ["first", "second"].map(|name| s.target(name).unwrap()),
        before
    );
}

#[test]
fn earlier_ports_are_ordered_once_and_consumed_once() {
    for n in [8, 64] {
        let p = contract::compile(&format!(
            r#"component App
  state label = "old"
  action change
    label = "new"
  view
    column position="relative"
      for group in range({n}) key=group
        column position="relative"
          list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId=`port-${{group}}`
            for i in [1] key=i
              text label height=24 testId=`window-${{group}}`
          column position="relative"
            for j in [1] key=j
              text label height=24 testId=`eager-${{group}}`
"#,
        ))
        .unwrap();
        for seed in [false, true] {
            let mut s = boot(&p);
            let payload = s
                .state
                .as_mut()
                .unwrap()
                .region
                .as_mut()
                .unwrap()
                .program
                .downcast_mut::<forest::Payload>()
                .unwrap();
            payload.windows.rescan_schedule = seed;
            drain(&mut s);
            let before = s.core().table_work().read();
            let now = std::time::Instant::now();
            s.action(ActionsId(0), &[]).unwrap();
            drain(&mut s);
            let counts = s.core().table_work().read();
            let entries = counts.port_schedule_entries - before.port_schedule_entries;
            eprintln!(
                "{n} affected ports, seed={seed}: {entries} schedule entries in {:?}",
                now.elapsed()
            );
            if cfg!(debug_assertions) {
                assert_eq!(entries == 2 * n, !seed);
                assert_eq!(counts.ports_visited - before.ports_visited, n);
            }
            for i in 0..n {
                for kind in ["window", "eager"] {
                    let id = s.target(&format!("{kind}-{i}")).unwrap();
                    assert_eq!(s.reader().get(id).unwrap().text, "new");
                }
            }
        }
    }
}

#[test]
fn a_wrapping_charge_refuses_before_a_later_sibling_key() {
    let p = contract::compile(
        r#"component App
  state weight = ""
  state label = "old"
  state divisor = 1
  action fill(value: string)
    weight = value
  action rename(value: string)
    label = value
    divisor = 0
  view
    column position="relative"
      for group in [1] key=group
        column position="relative" testId=label
          list listStyle="none" virtualized=true estimated-item-height=24 initial-item-count=12 height=96 width=120 testId="port"
            for i in range(32) key=i
              view height=24 testId=weight
          column position="relative"
            for j in [1] key=(j / divisor)
              view height=24
"#,
    )
    .unwrap();
    let mut s = boot(&p);
    s.action(ActionsId(0), &[Value::str(&"x".repeat(4 << 20))])
        .unwrap();
    drain(&mut s);
    let epoch = s.reader().epoch();
    let old = s.target("old").unwrap();
    let port = s.target("port").unwrap();
    let position = s.window_position(port);
    let error = s
        .action(ActionsId(1), &[Value::str(&"y".repeat(24 << 20))])
        .unwrap_err();
    // The re-rendered row's window is spent before the row renders: the 24 MiB label
    // fits, and the window's 48 MiB after it crosses, as a cold render crosses.
    oversized(error, window_regions(&p)[0]);
    assert_eq!(s.target("old"), Some(old));
    assert_eq!(s.window_position(port), position);
    assert_eq!(s.reader().epoch(), epoch);
    assert!(s.take_revision().is_none());
}

#[test]
fn a_replacement_window_spends_the_released_outer_charge() {
    let p = contract::compile(
        r#"component App
  state outer = "old"
  state weight = "light"
  action fill(value: string)
    outer = value
  action replace(value: string)
    outer = ""
    weight = value
  view
    column position="relative"
      for group in [1] key=group
        column position="relative" testId=outer
          list listStyle="none" virtualized=true estimated-item-height=24 initial-item-count=8 height=96 width=120 testId="port"
            for i in range(32) key=i
              view height=24 testId=weight
"#,
    )
    .unwrap();
    let mut s = boot(&p);
    let heavy = "x".repeat(40 << 20);
    s.action(ActionsId(0), &[Value::str(&heavy)]).unwrap();
    let outer = s.target(&heavy).unwrap();
    let port = s.target("port").unwrap();
    let weight = "y".repeat(4 << 20);
    s.action(ActionsId(1), &[Value::str(&weight)]).unwrap();
    assert_eq!(s.core().layout_output(port).unwrap().parent, Some(outer));
    assert_eq!(s.target("port"), Some(port));
    assert!(s.target(&weight).is_some());
    assert!(s.target(&heavy).is_none());
}

#[test]
fn a_closing_window_precedes_a_later_groups_dirty_eager_loop() {
    let p = contract::compile(
        r#"component App:
  state shown = true
  state divisor = 1
  state label = "old"
  action hide:
    shown = false
    divisor = 0
    label = "new"
  view:
    column position="relative":
      for group in [1, 2] key=group:
        column position="relative" testId=`group-${group}`:
          if group == 1 && shown:
            list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="port":
              for i in range(32) key=(i / divisor):
                view height=24
          column position="relative":
            for j in [1] key=j:
              text (group == 2 ? label : "first") testId=`label-${group}`
"#,
    )
    .unwrap();
    let mut s = boot(&p);
    let port = s.target("port").unwrap();
    let label = s.target("label-2").unwrap();
    drain(&mut s);
    let epoch = s.reader().epoch();
    assert!(matches!(
        s.action_with(ActionsId(0), &[], |_, _| Err(CoreFault::BudgetExceeded)),
        Err(ActionError::Core(CoreVerdict::Refused(
            exact_core::RefusalCause::Fault(CoreFault::BudgetExceeded)
        )))
    ));
    assert_eq!(s.target("port"), Some(port));
    assert_eq!(s.reader().get(label).unwrap().text, "old");
    assert_eq!(s.reader().epoch(), epoch);
    assert!(s.take_revision().is_none());
    s.action(ActionsId(0), &[]).unwrap();
    assert!(s.target("port").is_none());
    assert_eq!(s.target("label-2"), Some(label));
    assert_eq!(s.reader().get(label).unwrap().text, "new");
}

#[test]
fn a_window_stops_realizing_rows_at_the_shared_limit() {
    let p = contract::compile(
        r#"component App
  state heavy = ""
  state weight = ""
  state divisor = 1
  action fill(value: string)
    heavy = value
  action weigh(value: string)
    weight = value
    divisor = 0
  view
    column position="relative"
      for group in [1] key=group
        column position="relative"
          list listStyle="none" virtualized=true estimated-item-height=24 initial-item-count=12 height=96 width=120 testId="first"
            for i in range(32) key=i
              view height=24 testId=heavy
          list listStyle="none" virtualized=true estimated-item-height=24 initial-item-count=8 height=96 width=120 testId="second"
            for i in range(32) key=i
              column height=24 testId=(i < 6 ? weight : "light")
                if i == 7
                  for j in [1] key=(j / divisor)
                    view height=24
          column position="relative"
            for k in [1] key=k
              text (divisor == 0 ? "changed" : "ready") testId="status"
"#,
    )
    .unwrap();
    let mut s = boot(&p);
    s.action(ActionsId(0), &[Value::str(&"x".repeat(4 << 20))])
        .unwrap();
    drain(&mut s);
    let epoch = s.reader().epoch();
    let status = s.target("status").unwrap();
    let error = s
        .action(ActionsId(1), &[Value::str(&"y".repeat(3 << 20))])
        .unwrap_err();
    oversized(error, window_regions(&p)[1]);
    assert_eq!(s.reader().get(status).unwrap().text, "ready");
    assert_eq!(s.reader().epoch(), epoch);
    assert!(s.take_revision().is_none());
}
#[test]
fn scrolling_one_row_does_not_copy_the_retained_window_keys() {
    fn cost(padding: usize, copy: bool) -> usize {
        let source = DOC
            .replace("height=96", "height=288")
            .replace("key=i:", &format!("key=`{}${{i}}`:", "r".repeat(padding)));
        let p = contract::compile(&source).unwrap();
        let mut s = crate::boot(&p, 1, Constraints::new(120 * 64, 288 * 64)).unwrap();
        let id = s.target("list").unwrap();
        s.action(ActionsId(0), &[numbers(0..200)]).unwrap();
        settle(&mut s, id, 2400.);
        let held = rows(&s, id);
        let (_, bytes) = crate::state::work_tests::allocation_work(|| {
            if copy {
                let old = s.list(id).unwrap();
                for m in old.mounted.iter() {
                    std::hint::black_box(old.key(m.child));
                }
            }
            settle(&mut s, id, 2424.);
        });
        let next = rows(&s, id);
        assert_eq!(next.difference(&held).count(), 1);
        assert_eq!(held.difference(&next).count(), 1);
        bytes
    }
    let short = cost(1, false);
    let long = cost(1025, false);
    let copied = cost(1025, true);
    eprintln!("one row scroll: {short} short, {long} long, {copied} copied");
    assert!(
        short <= 100 * 1024,
        "one row refill allocated {short} bytes"
    );
    let bound = short + 32 * 1024;
    assert!(long <= bound && copied > bound);
}

#[test]
fn seeded_scrolling_matches_rows_and_spaces_without_a_key_table() {
    let plan = contract::compile(DOC).unwrap();
    let mut s = boot(&plan);
    let id = s.target("list").unwrap();
    s.action(ActionsId(0), &[numbers(0..200)]).unwrap();
    settle(&mut s, id, 2400.);
    let old = s.list(id).unwrap();
    let mut next = old.clone();
    let wanted = [
        Child::Row(0),
        Child::Space(0, 1.),
        Child::Row(100),
        Child::Row(101),
        Child::Space(1, 2.),
        Child::Row(199),
    ];
    let expected = wanted.map(|child| {
        old.mounted
            .iter()
            .position(|m| old.mount_key(m.child) == old.mount_key(child))
    });
    assert!(expected[0].is_none() && expected[5].is_none());
    assert!(expected[1..5].iter().all(Option::is_some));
    let cost = |list: &List| {
        crate::state::work_tests::allocations(|| {
            assert_eq!(wanted.map(list.prior_mounts(old)), expected);
        })
    };
    assert_eq!(cost(&next), 0);
    // Force the key table with a separate copy of the same membership.
    next.items = Rc::new((*old.items).clone());
    assert!(cost(&next) > 0);
    Rc::make_mut(&mut next.items).swap(100, 101);
    let pair = [Child::Row(100), Child::Row(101)];
    assert_eq!(pair.map(next.prior_mounts(old)), [expected[3], expected[2]]);

    next = old.clone();
    next.staged_prefix.push(old.row(199).clone());
    assert_eq!(pair.map(next.prior_mounts(old))[1], expected[2]);
}

#[test]
fn moves_among_new_rows_keep_the_matching_mounts() {
    let source = DOC.replace("view height=", "view testId=`item-${i}` height=");
    let p = contract::compile(&source).unwrap();
    let mut s = boot(&p);
    let id = s.target("list").unwrap();
    s.action(ActionsId(0), &[numbers(0..6)]).unwrap();
    let slots = |s: &Session| {
        s.list(id)
            .unwrap()
            .mounted
            .iter()
            .map(|m| m.slot.unwrap())
            .collect::<Vec<_>>()
    };
    let before = slots(&s);
    let nodes = (0..6)
        .map(|i| s.target(&format!("item-{i}")).unwrap())
        .collect::<Vec<_>>();
    let order = [8, 4, 9, 2, 5, 0];
    let next = Value::list(order.iter().map(|&i| Value::Number(i as f64)).collect());
    s.action(ActionsId(0), &[next]).unwrap();
    let after = slots(&s);
    assert_eq!(after.len(), order.len());
    for (at, i) in order.into_iter().enumerate() {
        let item = s.target(&format!("item-{i}")).unwrap();
        if i < before.len() {
            assert_eq!(after[at], before[i]);
            assert_eq!(item, nodes[i]);
        } else {
            assert!(!before.contains(&after[at]));
            assert!(!nodes.contains(&item));
        }
    }
    assert!(s.target("item-1").is_none() && s.target("item-3").is_none());
}

#[test]
fn walking_nested_rows_reuses_storage_and_keeps_preorder() {
    let source = DOC.replace(
        "view height=(taller ? 25 : 24)",
        r#"column height=24:
          row:
            text "a"
            text "b"
          text "c""#,
    );
    let plan = contract::compile(&source).unwrap();
    let mut s = boot(&plan);
    let list = s.target("list").unwrap();
    s.action(ActionsId(0), &[numbers(0..80)]).unwrap();
    settle(&mut s, list, 720.);
    let roots: Vec<_> = s
        .list(list)
        .unwrap()
        .mounted
        .iter()
        .map(|m| m.slot.unwrap())
        .collect();
    assert!(roots.len() > 8);
    s.core
        .turn(|turn| {
            fn visit(turn: &Turn<'_>, root: SlotId, out: &mut Vec<SlotId>) {
                out.push(root);
                if let Some(c) = turn.collection(root) {
                    for child in c.iter() {
                        visit(turn, child, out);
                    }
                }
            }
            let mut expected = Vec::new();
            for &id in &roots {
                visit(turn, id, &mut expected);
            }
            assert!(expected.len() > roots.len() * 4);
            let mut output = Vec::with_capacity(expected.len());
            for copy in [false, true] {
                output.clear();
                let count = crate::state::work_tests::allocations(|| {
                    let mut walk = generations::Walk::default();
                    for &id in &roots {
                        if copy {
                            std::hint::black_box(vec![id]);
                        }
                        output.extend(walk.subtree(turn, id));
                    }
                });
                eprintln!("{count} allocations for {} roots, copy={copy}", roots.len());
                assert_eq!(output, expected);
                assert_eq!(
                    count <= 1,
                    !copy,
                    "{count} allocations for {} roots",
                    roots.len()
                );
            }
            Ok(())
        })
        .unwrap();
}
