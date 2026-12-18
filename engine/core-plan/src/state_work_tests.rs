use super::*;
use crate::admit;
use exact_core::scene_delta::StringProperty;

fn compile(source: &str) -> Plan {
    Plan::decode(&contract::compile(source).unwrap().encode()).unwrap()
}

pub(super) fn subtree_size(rows: &[exact_core::keyed::tree::Node<Value>]) -> usize {
    rows.iter()
        .map(|node| 1 + subtree_size(&node.children))
        .sum()
}

#[test]
fn slot_write_updates_the_scene_and_its_reader_only() {
    for size in [8, 64] {
        let mut source = String::from("component App\n");
        for i in 0..size {
            source.push_str(&format!("  state s{i} = \"old\"\n  derive d{i} = s{i}\n"));
        }
        source.push_str("  action change(v: string)\n    s0 = v\n  view\n    view\n");
        for i in 0..size {
            let handler = if i == 0 {
                " input=change testId=\"go\""
            } else {
                ""
            };
            source.push_str(&format!("      text d{i}{handler}\n"));
        }
        for seed in [false, true] {
            let plan = compile(&source);
            let missing = admit(&plan).unwrap().missing;
            assert!(missing.is_empty(), "{missing:?}");
            let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
            let old = s.reader();
            let before = s.core().demand_counters();
            let start = std::time::Instant::now();
            let target = s.target("go").unwrap();
            let payload = Some(Value::str("new"));
            if seed {
                let (action, args, _) = s.invocation(target, EventKind::Input, payload).unwrap();
                s.action_with(action, &args, |turn, state| {
                    for &cell in &state.alias_cells {
                        turn.retain(cell, RootKind::Settlement)?;
                        turn.release(cell, RootKind::Settlement)?;
                    }
                    Ok(())
                })
                .unwrap();
            } else {
                s.dispatch(target, EventKind::Input, payload).unwrap();
            }
            let elapsed = start.elapsed();
            let after = s.core().demand_counters();
            let bodies = after.bodies_executed - before.bodies_executed;
            let marks = after.frontier_marks - before.frontier_marks;
            println!(
                "{size} slots, seed={seed}, {bodies} bodies, {marks} frontier marks, {elapsed:?}"
            );
            if cfg!(debug_assertions) {
                assert_eq!((bodies <= 1 && marks <= 1), !seed);
            }
            for i in 0..size {
                let want = if i == 0 { "new" } else { "old" };
                assert_eq!(s.slot(SlotsId(i)), Some(&Value::str(want)));
                assert_eq!(s.derive(exact_plan::DerivesId(i)), Some(&Value::str(want)));
                assert_eq!(s.reader().node_at(i + 1).unwrap().text, want);
                assert_eq!(old.node_at(i + 1).unwrap().text, "old");
            }
        }
    }
}

#[test]
fn abort_before_settlement_keeps_the_staged_scene_and_slot_private() {
    let p = compile(
        "component App\n  state label = \"old\"\n  derive read = label\n  action change\n    label = \"next\"\n  view\n    text read\n",
    );
    let mut s = crate::boot(&p, 7, Default::default()).unwrap();
    let old = s.reader();
    let first = s.take_revision().unwrap();
    s.acknowledge(first.epoch).unwrap();
    let failed = s.action_with(ActionsId(0), &[], |_, _| Err(CoreFault::BudgetExceeded));
    assert!(matches!(failed, Err(ActionError::Core(_))));
    assert_eq!(s.slot(SlotsId(0)), Some(&Value::str("old")));
    assert_eq!(s.derive(DerivesId(0)), Some(&Value::str("old")));
    assert_eq!(s.reader().epoch(), old.epoch());
    assert_eq!(s.reader().node_at(0), old.node_at(0));
    assert!(s.take_revision().is_none());
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(s.reader().node_at(0).unwrap().text, "next");
    assert_eq!(old.node_at(0).unwrap().text, "old");
}

#[test]
fn region_work_skips_retained_rows_on_an_unrelated_write() {
    for size in [8, 64] {
        for (shape, per_row) in [
            ("text item.toString()", 1),
            ("view\n          view\n            text item.toString()", 3),
        ] {
            let source = format!(
                "component App\n  state rows = range({size})\n  state spare = \"old\"\n  action unrelated\n    spare = \"new\"\n  action append\n    rows = rows.concat([{size}])\n  view\n    view\n      for item in rows key=item\n        {shape}\n"
            );
            let p = compile(&source);
            for seed in [false, true] {
                let mut s = crate::boot(&p, 2, Default::default()).unwrap();
                let parent = s.reader().node_at(0).unwrap().id;
                let counts = |s: &Session| {
                    let c = s.core.collection(parent).unwrap();
                    (c.row_reads(), c.visits())
                };
                let (reads, visits) = counts(&s);
                let before = s.state.as_ref().unwrap().evaluations;
                let start = std::time::Instant::now();
                s.action_with(ActionsId(0), &[], |turn, _| {
                    if seed {
                        let collection = turn.collection(parent).unwrap();
                        for id in collection.iter() {
                            std::hint::black_box(collection.row(id));
                        }
                    }
                    Ok(())
                })
                .unwrap();
                let idle = start.elapsed();
                assert_eq!(s.state.as_ref().unwrap().evaluations, before);
                let (read, visit) = counts(&s);
                if cfg!(debug_assertions) {
                    assert_eq!((read - reads == 0 && visit - visits == 0), !seed);
                }
                let start = std::time::Instant::now();
                s.action(ActionsId(1), &[]).unwrap();
                let elapsed = start.elapsed();
                let (after, done) = counts(&s);
                // Only the appended row renders; the kept rows are not visited.
                assert_eq!(s.state.as_ref().unwrap().evaluations - before, per_row);
                println!(
                    "{size} rows of {per_row} nodes seed={seed}: unrelated reads/edits {}/{} in {idle:?}, append {}/{} in {elapsed:?}",
                    read - reads,
                    visit - visits,
                    after - read,
                    done - visit
                );
                if cfg!(debug_assertions) {
                    assert!(after - read <= size + 1);
                    assert_eq!(done - visit, 1);
                }
                let children = s.reader().child_order(parent);
                assert_eq!(children.len(), size as u32 + 1);
                let reader = s.reader();
                let mut last = children.get(size as u32).unwrap();
                for _ in 1..per_row {
                    last = reader.child_order(last).get(0).unwrap();
                }
                assert_eq!(reader.get(last).unwrap().text, size.to_string().as_str());
                let last = s.reader();
                let refused =
                    s.action_with(ActionsId(1), &[], |_, _| Err(CoreFault::BudgetExceeded));
                assert!(matches!(refused, Err(ActionError::Core(_))));
                assert_eq!(s.reader().epoch(), last.epoch());
                assert_eq!(s.reader().child_order(parent).len(), children.len());
            }
        }
    }
}

/// A standard call is a step of the body that holds it, so the cells its arguments read
/// are that node's dependencies: an edit of one evaluates its derive and the binding that
/// shows it, and an edit no call reads evaluates nothing. Seeded with every derive
/// subscribed to the edited cell, each body runs.
#[test]
fn a_call_is_evaluated_with_its_node_and_by_no_other_edit() {
    for n in [8, 64] {
        let mut source = String::from("component App\n  state idle = 0\n");
        for i in 0..n {
            source.push_str(&format!(
                "  state s{i} = \"old\"\n  derive d{i} = `${{s{i}.toUpperCase().split(\"\").join(\"-\")}} ${{formatDecimal(s{i}.length * 105, 2)}} ${{round(sin(s{i}.length) * 100)}}`\n"
            ));
        }
        source.push_str("  action change(v: string)\n    s0 = v\n  action rest(v: string)\n    idle = idle + 1\n  view\n    view\n");
        for i in 0..n {
            let handler = match i {
                0 => " testId=\"edit\" input=change",
                1 => " testId=\"rest\" input=rest",
                _ => "",
            };
            source.push_str(&format!("      text d{i}{handler}\n"));
        }
        let p = compile(&source);
        for seed in [false, true] {
            let mut session = crate::boot(&p, 1, Default::default()).unwrap();
            if seed {
                let state = session.state.as_mut().unwrap();
                let cell = p.slots.len() - n;
                (0..n).for_each(|i| state.graph.readers[cell].insert(i));
            }
            let evaluations = |s: &Session| s.state.as_ref().unwrap().evaluations;
            let booted = evaluations(&session);
            let rest = session.target("rest").unwrap();
            session
                .dispatch(rest, EventKind::Input, Some(Value::str("")))
                .unwrap();
            assert_eq!(evaluations(&session), booted, "an edit no call reads");
            let target = session.target("edit").unwrap();
            session
                .dispatch(target, EventKind::Input, Some(Value::str("new")))
                .unwrap();
            let ran = evaluations(&session) - booted;
            println!("{n} derives of calls seed={seed}: {ran} bodies");
            assert_eq!(ran, if seed { n + 1 } else { 2 });
            assert_eq!(session.reader().get(target).unwrap().text, "N-E-W 3.15 14");
        }
    }
}

#[test]
fn a_computed_change_visits_one_derive_and_one_mounted_binding() {
    for n in [8, 64] {
        let mut source = String::from("component App\n");
        for i in 0..n {
            source.push_str(&format!(
                "  state s{i} = \"old\"\n  derive d{i} = s{i} + \"!\"\n"
            ));
        }
        source.push_str("  action change(v: string)\n    s0 = v\n  view\n    view\n");
        for i in 0..n {
            let handler = if i == 0 {
                " testId=\"edit\" input=change"
            } else {
                ""
            };
            source.push_str(&format!("      text d{i}{handler}\n"));
        }
        let p = compile(&source);
        for seed in [false, true] {
            let mut session = crate::boot(&p, 1, Default::default()).unwrap();
            if seed {
                let state = session.state.as_mut().unwrap();
                (0..n).for_each(|i| state.graph.readers[0].insert(i));
            }
            let target = session.target("edit").unwrap();
            let start = std::time::Instant::now();
            session
                .dispatch(target, EventKind::Input, Some(Value::str("new")))
                .unwrap();
            let evaluations = session.state.as_ref().unwrap().evaluations;
            println!(
                "{n} computed derives seed={seed}: {evaluations} bodies in {:?}",
                start.elapsed()
            );
            assert_eq!(evaluations, if seed { n + 1 } else { 2 });
            assert_eq!(session.reader().get(target).unwrap().text, "new!");
        }
    }
}

#[test]
fn nested_text_contributions_charge_rows_only_when_their_inputs_change() {
    for n in [8, 64] {
        let source = format!(
            "component App\n  state rows = range({n})\n  state visible = true\n  state idle = false\n  action unrelated\n    idle = true\n  action hide\n    visible = false\n  view\n    view\n      for item in rows key=item\n        text item.toString()\n        if visible\n          text \"detail\"\n"
        );
        let plan = compile(&source);
        for seed in [false, true] {
            let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
            let parent = s.reader().node_at(0).unwrap().id;
            let reads = |s: &Session| s.core().collection(parent).unwrap().row_reads();
            let before = reads(&s);
            if seed {
                let region = s.state.as_mut().unwrap().region.as_mut().unwrap();
                rows::kept(region.rows.as_mut().unwrap().1.as_mut()).seed_reader(2);
            }
            let start = std::time::Instant::now();
            s.action(ActionsId(0), &[]).unwrap();
            let idle = reads(&s) - before;
            let after = reads(&s);
            let elapsed = start.elapsed();
            let start = std::time::Instant::now();
            s.action(ActionsId(1), &[]).unwrap();
            let changed = reads(&s) - after;
            println!(
                "{n} nested rows seed={seed}: unrelated {idle} in {elapsed:?}, hide {changed} in {:?}",
                start.elapsed()
            );
            if cfg!(debug_assertions) {
                // A seeded reader re-renders and updates every row in place.
                if seed {
                    assert!(idle >= 2 * n, "{idle}");
                } else {
                    assert_eq!(idle, 0);
                }
                // Reconciliation reads the old list. Each removed row is
                // also validated and read when its key is removed.
                let old_rows = 2 * n;
                assert!(changed <= old_rows + 2 * n);
            }
            assert_eq!(s.reader().child_order(parent).len(), n as u32);
        }
    }
}

#[test]
fn property_publication_visits_only_the_changed_binding() {
    for size in [8, 64] {
        let mut source = "component App\n  state label = \"before\"\n  state quiet = \"held\"\n  action change(v: string)\n    label = v\n  view\n    view\n".to_owned();
        for i in 0..size {
            let read = if i == 0 { "label" } else { "quiet" };
            source.push_str(&format!(
                "      text \"row\" aria-label={read} testId=\"n{i}\"\n"
            ));
        }
        let plan = compile(&source);
        for seed in [false, true] {
            let mut session = crate::boot(&plan, 1, Default::default()).unwrap();
            let base = session.take_revision().unwrap();
            session.acknowledge(base.epoch).unwrap();
            let held = session.reader();
            let before = session.core().counters();
            let input = [Value::str("after")];
            let start = std::time::Instant::now();
            session
                .action_with(ActionsId(0), &input, |turn, state| {
                    // The seed restages every label at its correct value: the output is
                    // unchanged and only the visits show the excess work.
                    if seed {
                        for binding in &state.graph.bindings {
                            if let Destination::Property(
                                node,
                                Field::String(StringProperty::Label),
                                _,
                            ) = binding.target
                            {
                                let value = if binding.reads.contains(&0) {
                                    "after"
                                } else {
                                    "held"
                                };
                                turn.set_string_property(node, StringProperty::Label, value)?;
                            }
                        }
                    }
                    Ok(())
                })
                .unwrap();
            let elapsed = start.elapsed();
            let visits =
                session.core().counters().settlement_row_visits - before.settlement_row_visits;
            let delta = session.take_revision().unwrap();
            let records = delta.delta.records().count();
            assert_eq!(records, 1, "the seed's output equals the change's");
            if cfg!(debug_assertions) {
                assert_eq!(visits == 1, !seed, "{visits} visits");
            }
            println!(
                "{size} properties, seed={seed}, visits={visits}, records={records}, {elapsed:?}"
            );
            assert_eq!(
                held.node_at(1)
                    .unwrap()
                    .properties
                    .string(StringProperty::Label)
                    .unwrap(),
                "before"
            );
            if !seed {
                let bytes = delta.delta.encode().unwrap();
                assert_ne!(bytes[0] & 0x80, 0);
                assert!(bytes.ends_with(b"after"));
                session.acknowledge(delta.epoch).unwrap();
                let reader = session.reader();
                let reject = session.action_with(ActionsId(0), &[Value::str("bad")], |_, _| {
                    Err(CoreFault::InvalidPhase)
                });
                assert!(reject.is_err());
                assert_eq!(session.reader().epoch(), reader.epoch());
                assert_eq!(session.reader().node_at(1), reader.node_at(1));
                assert!(session.take_revision().is_none());
            }
        }
    }
}

/// A colour edit on one leaf evaluates its sole reader, restyles that leaf, and
/// publishes one row. Repeated takes and acknowledgement add no measurement or walk.
#[test]
fn one_computed_colour_edit_is_bounded_across_publication_attempts() {
    for n in [8, 64] {
        let mut src = String::from("component App\n");
        for i in 0..n {
            src.push_str(&format!("  state s{i} = \"#112233\"\n"));
        }
        src.push_str("  action change\n    s0 = \"red\"\n  view\n    view\n");
        for i in 0..n {
            src.push_str(&format!("      text \"cell\" color=s{i}\n"));
        }
        let plan = compile(&src);
        for seed in [false, true] {
            let mut session = crate::boot(&plan, 1, Default::default()).unwrap();
            let first = session.take_revision().unwrap();
            session.acknowledge(first.epoch).unwrap();
            let held = session.reader();
            let state = session.state.as_mut().unwrap();
            if seed {
                for (i, binding) in state.graph.bindings.iter().enumerate() {
                    if matches!(binding.target, Destination::Style(..)) {
                        state.graph.readers[0].insert(i);
                    }
                }
            }
            let evals = state.evaluations;
            let rows = session.core().counters().settlement_row_visits;
            let start = std::time::Instant::now();
            session.action(ActionsId(0), &[]).unwrap();
            let delta = session.take_revision().unwrap();
            let records = delta.delta.records().count();
            assert!(session.take_revision().is_none());
            session.acknowledge(delta.epoch).unwrap();
            assert!(session.take_revision().is_none());
            let elapsed = start.elapsed();
            let after = session.core().layout_counters();
            let work = (
                session.state.as_ref().unwrap().evaluations - evals,
                after.restyle_visits,
                session.core().counters().settlement_row_visits - rows,
                after.nodes_measured,
                after.child_visits,
                records,
            );
            assert_eq!(held.node_at(1).unwrap().layout.unwrap().color, 0x112233ff);
            assert_eq!(
                session.reader().node_at(1).unwrap().layout.unwrap().color,
                0xff0000ff
            );
            assert_eq!(records, 1);
            println!(
                "{n} leaves seed={seed} (evaluations, restyles, settled, measured, children, records) {work:?} in {elapsed:?}"
            );
            #[cfg(debug_assertions)]
            assert_eq!(work == (1, 1, 1, 0, 0, 1), !seed);
        }
    }
}

struct Counting;
thread_local! {
    static ALLOCATIONS: std::cell::Cell<Option<(usize, usize)>> = const { std::cell::Cell::new(None) };
}
fn counted(bytes: usize) {
    let _ = ALLOCATIONS.try_with(|c| c.set(c.get().map(|(n, sum)| (n + 1, sum + bytes))));
}
// SAFETY: every call forwards to the system allocator unchanged.
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        counted(layout.size());
        std::alloc::System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        std::alloc::System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, size: usize) -> *mut u8 {
        counted(size);
        std::alloc::System.realloc(ptr, layout, size)
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

pub(crate) fn allocations(f: impl FnOnce()) -> usize {
    allocation_work(f).0
}

pub(crate) fn allocation_work(f: impl FnOnce()) -> (usize, usize) {
    ALLOCATIONS.with(|c| c.set(Some((0, 0))));
    f();
    ALLOCATIONS.with(|c| c.replace(None)).unwrap()
}

thread_local! {
    static INSTALL_ALLOCATIONS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

pub(super) fn count_install(install: impl FnOnce()) {
    INSTALL_ALLOCATIONS.with(|probe| {
        if let Some(total) = probe.get() {
            probe.set(Some(total + allocations(install)));
        } else {
            install();
        }
    });
}

#[test]
#[cfg(target_pointer_width = "64")]
fn the_window_payload_keeps_the_region_and_prepared_sizes() {
    use std::mem::size_of;
    // Shape checks, interval lookup and lowering finish at mount. The hostless
    // list flag fits beside the other mounted flags.
    // `Prepared` boxes optional host commands and timer updates behind an 8-byte pointer.
    let (region, prepared) = if cfg!(debug_assertions) {
        (320, 328)
    } else {
        (304, 312)
    };
    assert_eq!(size_of::<MountedRegion>(), region);
    assert_eq!(size_of::<Prepared>(), prepared);
}

/// Installing a committed turn moves prepared records and allocates nothing;
/// the seed inserts a subscription after the commit, as the earlier install did.
#[test]
fn install_after_commit_allocates_nothing() {
    let plan = compile(
        "component App\n  state pick = true\n  state a = \"left\"\n  state b = \"right\"\n  action right\n    pick = false\n  view\n    text pick ? a : b\n",
    );
    let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
    for seed in [false, true] {
        let state = s.state.as_mut().unwrap();
        let mut candidate = Candidate::default();
        candidate.changes.insert(0, Value::Bool(false));
        candidate.subscribe(&state.graph, 0, BTreeSet::from([0, 2]));
        let prepared = Prepared {
            work: None,
            candidate,
            runs: 1,
            region_reads: None,
            names: s.mounted.names.clone(),
            lines: vec!["router push refused: seeded".into()],
            effects: None,
        };
        s.journal.reserve(1);
        let journal = &mut s.journal;
        let n = allocations(|| {
            install::<true, { u32::MAX }>(state, &mut s.mounted, journal, prepared);
            if seed {
                state.graph.readers[3].insert(7);
            }
        });
        assert_eq!(n == 0, !seed, "{n} allocations");
    }
    for keyed in [false, true] {
        let body = r#"if shown
  list virtualized=true estimated-item-height=24 height=96 width=120 testId=name
    for i in range(32) key=i
      view height=24 testId=`item-${i}`
"#;
        let mut source = "component App\n  state shown = false\n  state name = \"list\"\n  action show\n    shown = true\n  action rename\n    name = \"renamed\"\n  view\n    column position=\"relative\"\n".to_owned();
        if keyed {
            source.push_str(
                "      for group in [1] key=group\n        column position=\"relative\"\n",
            );
        }
        let indent = if keyed { "          " } else { "      " };
        for line in body.lines() {
            source.push_str(&format!("{indent}{line}\n"));
        }
        source.push_str(&format!(
            "{indent}else\n{indent}  button press=show aria-label=\"Show\" testId=\"show\" height=24\n"
        ));
        let p = compile(&source);
        let mut s = crate::boot(&p, 1, Constraints::new(120 * 64, 250 * 64)).unwrap();
        assert!(s.target("list").is_none());
        let show = s.target("show").unwrap();
        INSTALL_ALLOCATIONS.with(|probe| probe.set(Some(0)));
        s.dispatch(show, EventKind::Press, None).unwrap();
        assert_eq!(
            INSTALL_ALLOCATIONS.with(|probe| probe.replace(None)),
            Some(0),
            "keyed={keyed}"
        );
        let port = s.target("list").unwrap();
        assert!(s.target("show").is_none());
        assert_eq!(s.window_position(port), Some((0., 672.)));
        assert!(s.target("item-0").is_some());
        assert!(s.target("item-31").is_none());
        s.action(ActionsId(1), &[]).unwrap();
        assert_eq!(s.target("renamed"), Some(port));
    }
    let p = compile(
        r#"component App
  state keys = [0, 1]
  action retire
    keys = [0]
  view
    main navigationKey="none" navigationBack="back" position="relative"
      row role="tablist"
        button height=24 role="tab" aria-controls="panel" press=retire aria-label="Panel"
      for key in keys key=key
        column position="relative"
          button height=24 aria-label="Retire" testId=`key-${key}` press=retire
          if key == 0
            column position="static" role="tabpanel" id="panel"
              view navigationKey="none" height=12
            list virtualized=true estimated-item-height=24 height=96 width=120 testId="window"
              for i in range(32) key=i
                view height=24
"#,
    );
    let links = crate::Links {
        regions: Some(crate::tab_regions_with::<0>()),
        columns: Some(&crate::TAB_COLUMNS),
        ..crate::DYNAMIC
    };
    let mut s =
        crate::boot_selected(&p, 1, Constraints::new(120 * 64, 250 * 64), "/", 0., links).unwrap();
    let keep = s.target("key-0").unwrap();
    let retire = s.target("key-1").unwrap();
    let window = s.target("window").unwrap();
    INSTALL_ALLOCATIONS.with(|probe| probe.set(Some(0)));
    let result = s.dispatch(retire, EventKind::Press, None);
    let count = INSTALL_ALLOCATIONS.with(|probe| probe.replace(None));
    result.unwrap();
    assert_eq!(s.target("key-0"), Some(keep));
    assert!(s.target("key-1").is_none());
    assert_eq!(s.target("window"), Some(window));
    assert_eq!(count, Some(0), "retiring a keyed tab fact");
}

/// After each guard switch the binding reads exactly the taken branch, and
/// a write to the other branch runs nothing; the seed keeps the old
/// subscription, so the stale read runs the binding again.
#[test]
fn a_guard_switch_moves_the_read_set_and_its_subscription() {
    let p = compile(
        "component App\n  state pick = true\n  state a = \"left\"\n  state b = \"right\"\n  action right\n    pick = false\n  action editLeft\n    a = \"new left\"\n  action editRight\n    b = \"new right\"\n  view\n    text (pick ? a : b)\n",
    );
    for seed in [false, true] {
        let mut s = crate::boot(&p, 1, Default::default()).unwrap();
        let reads = |s: &Session| {
            let state = s.state.as_ref().unwrap();
            let readers: Vec<_> = (0..3).map(|i| state.graph.readers[i].contains(0)).collect();
            let read: Vec<_> = state.graph.bindings[0].reads.iter().copied().collect();
            (read, readers, state.evaluations)
        };
        assert_eq!(reads(&s).0, [0, 1]);
        assert_eq!(reads(&s).1, [true, true, false]);
        s.action(ActionsId(0), &[]).unwrap();
        if seed {
            s.state.as_mut().unwrap().graph.readers[1].insert(0);
        } else {
            assert_eq!(reads(&s).0, [0, 2]);
            assert_eq!(reads(&s).1, [true, false, true]);
        }
        s.action(ActionsId(1), &[]).unwrap();
        if cfg!(debug_assertions) {
            assert_eq!(
                reads(&s).2 == 1,
                !seed,
                "a write to the untaken branch runs nothing"
            );
        }
        s.action(ActionsId(2), &[]).unwrap();
        assert_eq!(s.reader().node_at(0).unwrap().text, "new right");
    }
}

impl Session {
    pub(super) fn action_with(
        &mut self,
        id: ActionsId,
        params: &[Value],
        before_settlement: impl FnOnce(&mut Turn<'_>, &State) -> Result<(), CoreFault>,
    ) -> Result<(), ActionError> {
        self.invoke(id, params, Context::default(), before_settlement)
            .map(drop)
    }
}

pub(crate) fn abort_action(session: &mut Session, id: ActionsId) -> ActionError {
    session
        .action_with(id, &[], |_, _| Err(CoreFault::BudgetExceeded))
        .unwrap_err()
}

/// Kept rows, their text and everything the session retains, equal a cold boot of the same
/// list after every edit of a walk through moves, inserts, removals, repeated keys and an
/// empty list, and a refused edit leaves them, and the next edit, as a cold boot has them.
#[test]
fn kept_rows_equal_a_cold_boot_after_every_edit() {
    let lists: [&[&str]; 8] = [
        &["a", "b", "c", "d", "e"],
        &["e", "a", "b", "c", "d"],
        &["e", "b", "c", "d", "a", "x"],
        &["b", "b", "c", "y", "a"],
        &["a", "b", "c", "b", "b"],
        &[],
        &["c", "a"],
        &["d", "c", "b", "a", "e", "f"],
    ];
    let quoted = |l: &[&str]| {
        let items: Vec<String> = l.iter().map(|s| format!("\"{s}\"")).collect();
        format!("[{}]", items.join(", "))
    };
    let source = |initial: &[&str]| {
        let mut s = format!("component App\n  state rows = {}\n", quoted(initial));
        for (i, l) in lists.iter().enumerate() {
            s += &format!("  action set{i}\n    rows = {}\n", quoted(l));
        }
        s + "  view\n    view\n      for item in rows key=item\n        text `${item}!` testId=\"row\"\n"
    };
    let shown = |s: &Session| {
        let scene = s.reader();
        let order = scene.child_order(scene.node_at(0).unwrap().id);
        (0..order.len())
            .map(|i| {
                scene
                    .get(order.get(i).unwrap())
                    .unwrap()
                    .text
                    .try_string()
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    let plan = compile(&source(lists[0]));
    let mut live = crate::boot(&plan, 1, Default::default()).unwrap();
    assert!(live
        .state
        .as_ref()
        .unwrap()
        .region
        .as_ref()
        .unwrap()
        .rows
        .is_some());
    let walk = [1, 2, 3, 4, 5, 6, 0, 7, 3, 1, 4, 2, 6, 7, 0, 5, 4, 1];
    for (step, &to) in walk.iter().enumerate() {
        if step % 3 == 2 {
            let before = shown(&live);
            let refused = live.action_with(ActionsId(((to + 1) % 8) as u32), &[], |_, _| {
                Err(CoreFault::BudgetExceeded)
            });
            assert!(refused.is_err());
            assert_eq!(shown(&live), before, "a refused edit at step {step}");
        }
        live.action(ActionsId(to as u32), &[]).unwrap();
        let cold_plan = compile(&source(lists[to]));
        let cold = crate::boot(&cold_plan, 2, Default::default()).unwrap();
        let expected: Vec<String> = lists[to].iter().map(|s| format!("{s}!")).collect();
        assert_eq!(shown(&live), expected, "step {step}");
        assert_eq!(shown(&live), shown(&cold), "step {step}");
        #[cfg(debug_assertions)]
        assert_eq!(live.retained(), cold.retained(), "step {step}");
    }
}

/// A repeated key keeps its number while the keys before it stand, and at the first key
/// that differs the keys before it are counted, each by its own text, a repeat among them
/// as its first: after every edit of a walk over lists that begin with a repeated key, the
/// kept rows and everything the session retains equal a cold boot's. A count that takes a
/// numbered identity for a key of its own numbers the third of a key as its second.
#[test]
fn a_repeated_key_is_numbered_from_the_keys_before_it() {
    let lists: [&[&str]; 6] = [
        &["a", "a", "b", "c"],
        &["a", "a", "b", "d"],
        &["a", "a", "a", "d"],
        &["a", "a", "a", "a"],
        &["a", "b", "a", "a"],
        &["a", "a", "b", "a", "b", "b"],
    ];
    let quoted = |l: &[&str]| {
        let items: Vec<String> = l.iter().map(|s| format!("\"{s}\"")).collect();
        format!("[{}]", items.join(", "))
    };
    let source = |initial: &[&str]| {
        let mut s = format!("component App\n  state rows = {}\n", quoted(initial));
        for (i, l) in lists.iter().enumerate() {
            s += &format!("  action set{i}\n    rows = {}\n", quoted(l));
        }
        s + "  view\n    view\n      for item in rows key=item\n        text `${item}!` testId=\"row\"\n"
    };
    let plan = compile(&source(lists[0]));
    let mut live = crate::boot(&plan, 1, Default::default()).unwrap();
    for (step, &to) in [1, 2, 3, 4, 5, 2, 0, 3, 1, 5, 4, 2].iter().enumerate() {
        live.action(ActionsId(to as u32), &[]).unwrap();
        let cold_plan = compile(&source(lists[to]));
        let cold = crate::boot(&cold_plan, 2, Default::default()).unwrap();
        #[cfg(debug_assertions)]
        assert_eq!(live.retained(), cold.retained(), "step {step}");
        assert_eq!(
            live.reader().len(),
            cold.reader().len(),
            "step {step} to list {to}"
        );
    }
}

/// Rows kept inside each occurrence of an outer region, which read the outer item, and
/// everything the session retains, equal a cold boot after every edit of the rows, of the
/// groups and after refused edits.
#[test]
fn nested_kept_rows_equal_a_cold_boot_after_every_edit() {
    let lists: [&[&str]; 5] = [
        &["a", "b", "c"],
        &["c", "a", "b", "d"],
        &["b", "b"],
        &[],
        &["d", "a"],
    ];
    let groups: [&[&str]; 2] = [&["g1", "g2"], &["g2", "g3", "g1"]];
    let quoted = |l: &[&str]| {
        let items: Vec<String> = l.iter().map(|s| format!("\"{s}\"")).collect();
        format!("[{}]", items.join(", "))
    };
    let source = |rows: &[&str], group: &[&str]| {
        let mut s = format!(
            "component App\n  state rows = {}\n  state groups = {}\n",
            quoted(rows),
            quoted(group)
        );
        for (i, l) in lists.iter().enumerate() {
            s += &format!("  action set{i}\n    rows = {}\n", quoted(l));
        }
        for (i, g) in groups.iter().enumerate() {
            s += &format!("  action group{i}\n    groups = {}\n", quoted(g));
        }
        s + "  view\n    view\n      for g in groups key=g\n        view\n          for item in rows key=item\n            text `${g}:${item}`\n"
    };
    let shown = |s: &Session| {
        let scene = s.reader();
        let outer = scene.child_order(scene.node_at(0).unwrap().id);
        let mut out = vec![];
        for i in 0..outer.len() {
            let inner = scene.child_order(outer.get(i).unwrap());
            for j in 0..inner.len() {
                let node = scene.get(inner.get(j).unwrap()).unwrap();
                out.push(node.text.try_string().unwrap());
            }
            out.push("|".into());
        }
        out
    };
    let plan = compile(&source(lists[0], groups[0]));
    let mut live = crate::boot(&plan, 1, Default::default()).unwrap();
    let kept = |s: &Session| {
        let region = s.state.as_ref().unwrap().region.as_ref().unwrap();
        let kept = region.rows.as_ref().unwrap().1.as_ref();
        kept.downcast_ref::<rows::Rows>().unwrap().nested_placed()
    };
    assert_eq!(kept(&live), 2, "each group keeps its rows");
    let (mut rows, mut group) = (0, 0);
    let walk = [1, 2, 6, 3, 4, 5, 0, 1, 6, 2, 4];
    for (step, &edit) in walk.iter().enumerate() {
        if step % 3 == 1 {
            let before = shown(&live);
            let refused =
                live.action_with(ActionsId(0), &[], |_, _| Err(CoreFault::BudgetExceeded));
            assert!(refused.is_err());
            assert_eq!(shown(&live), before, "a refused edit at step {step}");
        }
        live.action(ActionsId(edit as u32), &[]).unwrap();
        if edit < lists.len() {
            rows = edit;
        } else {
            group = edit - lists.len();
        }
        let cold_plan = compile(&source(lists[rows], groups[group]));
        let cold = crate::boot(&cold_plan, 2, Default::default()).unwrap();
        assert_eq!(shown(&live), shown(&cold), "step {step}");
        #[cfg(debug_assertions)]
        assert_eq!(live.retained(), cold.retained(), "step {step}");
        assert_eq!(kept(&live), groups[group].len(), "step {step}");
    }
}

/// A turn that grows one row and shrinks a later one by the same bytes, with the region's
/// charge at its limit, fits: every superseded charge is deducted before the candidate
/// total is checked, and the charge equals a cold boot's. The seed that checks each
/// replacement as it is rendered refuses the same turn.
#[test]
fn a_grow_and_a_shrink_at_the_regions_limit_fit() {
    let source = |initial: &str| {
        format!(
            "component App\n  state step = \"{initial}\"\n  action flip\n    step = step == \"0\" ? \"1\" : \"0\"\n  view\n    view\n      for k in [\"a\", \"b\"] key=k\n        text (step == \"0\" ? (k == \"a\" ? \"x\" : \"yyyyyyyy\") : (k == \"a\" ? \"xxxxxxxx\" : \"y\"))\n"
        )
    };
    fn rows<'s>(s: &'s mut Session) -> &'s mut rows::Rows {
        let region = s.state.as_mut().unwrap().region.as_mut().unwrap();
        rows::kept(region.rows.as_mut().unwrap().1.as_mut())
    }
    let plan = compile(&source("0"));
    for seed in [false, true] {
        let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
        let (bytes, limit) = rows(&mut s).charge_and_limit();
        *limit = bytes;
        if seed {
            rows(&mut s).seed_eager();
        }
        let flipped = s.action(ActionsId(0), &[]);
        assert_eq!(flipped.is_ok(), !seed, "seeded {seed}: {flipped:?}");
        if !seed {
            let cold_plan = compile(&source("1"));
            let mut cold = crate::boot(&cold_plan, 2, Default::default()).unwrap();
            assert_eq!(rows(&mut s).charge_and_limit().0, bytes);
            assert_eq!(rows(&mut cold).charge_and_limit().0, bytes);
        }
    }
}

#[test]
fn list_free_rows_keep_owned_slots_out_of_cell_subscriptions() {
    let p = compile(
        r#"component App
  state label = "root"
  view
    column
      for i in [1, 2] key=i
        Row(i=i, label=label)

component Row
  props
    i: number
    label: string
  state local = "before"
  action change
    local = "after"
  view
    button press=change aria-label="Change" testId=`change-${i}`
      text label + local testId=`text-${i}`
"#,
    );
    let links = crate::Links {
        property_mask: crate::DYNAMIC.property_mask & !crate::WINDOWS,
        ..crate::DYNAMIC
    };
    let mut s = crate::boot_selected(&p, 1, Default::default(), "/", 0., links).unwrap();
    let owned: BTreeSet<_> = p
        .slots
        .iter()
        .enumerate()
        .filter_map(|(i, slot)| slot.owner.is_some().then_some(i))
        .collect();
    assert!(!owned.is_empty());
    let state = s.state.as_ref().unwrap();
    let (link, kept) = state.region.as_ref().unwrap().rows.as_ref().unwrap();
    assert!(!(link.fns.reads_any)(kept.as_ref(), &owned));
    assert!((link.fns.reads_any)(kept.as_ref(), &BTreeSet::from([0])));
    let change = s.target("change-1").unwrap();
    s.dispatch(change, EventKind::Press, None).unwrap();
    assert_eq!(
        s.reader().get(s.target("text-1").unwrap()).unwrap().text,
        "rootafter"
    );
    assert_eq!(
        s.reader().get(s.target("text-2").unwrap()).unwrap().text,
        "rootbefore"
    );
}

#[test]
fn replacing_a_keyed_tab_fact_installs_without_allocating() {
    let p = compile(
        r#"component App
  state keys = range(11)
  action replace
    keys = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11]
  view
    main navigationKey="none" navigationBack="back" position="relative"
      row role="tablist"
        button height=24 role="tab" aria-controls="panel" aria-label="Panel" press=replace testId="replace"
      for key in keys key=key
        column position="relative"
          button height=24 role="tab" aria-controls="panel" aria-label="Key" testId=`key-${key}`
          if key == 0
            column position="static" role="tabpanel" id="panel"
              view navigationKey="none" height=12
"#,
    );
    let links = crate::Links {
        regions: Some(crate::tab_regions_without_windows::<0>()),
        columns: Some(&crate::TAB_COLUMNS),
        ..crate::DYNAMIC
    };
    let mut s = crate::boot_selected(&p, 1, Default::default(), "/", 0., links).unwrap();
    let kept = s.target("key-9").unwrap();
    assert!(s.target("key-10").is_some());
    let replace = s.target("replace").unwrap();
    INSTALL_ALLOCATIONS.with(|probe| probe.set(Some(0)));
    let result = s.dispatch(replace, EventKind::Press, None);
    let count = INSTALL_ALLOCATIONS.with(|probe| probe.replace(None));
    result.unwrap();
    assert_eq!(s.target("key-9"), Some(kept));
    assert!(s.target("key-10").is_none());
    assert!(s.target("key-11").is_some());
    assert_eq!(count, Some(0));
}

#[test]
fn revealing_press_sites_at_a_retained_tab_address_installs_without_allocating() {
    let p = compile(
        r#"component App:
  state shown = false
  state label = "old"
  action toggle:
    shown = !shown
  action hit:
    label = "pressed"
  view:
    main navigationKey="none" navigationBack="back" position="relative":
      row role="tablist":
        button height=24
          role="tab"
          aria-controls="panel"
          aria-label="Panel"
          press=toggle
          testId="toggle"
      for i in [1] key=i:
        column position="relative" testId="occurrence":
          column position="static" role="tabpanel" id="panel" testId="panel":
            column navigationKey="none":
              text label testId="label"
              button height=12 aria-label="Existing" press=hit testId="existing"
              if shown:
                for j in range(32) key=j:
                  button height=12 aria-label="Hit" press=hit testId=`hit-${j}`
"#,
    );
    let links = crate::Links {
        regions: Some(crate::tab_regions_without_windows::<0>()),
        columns: Some(&crate::TAB_COLUMNS),
        ..crate::DYNAMIC
    };
    let mut s = crate::boot_selected(&p, 1, Default::default(), "/", 0., links).unwrap();
    let occurrence = s.target("occurrence").unwrap();
    let panel = s.target("panel").unwrap();
    let toggle = s.target("toggle").unwrap();
    let existing = s.target("existing").unwrap();
    assert!(s.target("hit-31").is_none());
    INSTALL_ALLOCATIONS.with(|probe| probe.set(Some(0)));
    let result = s.dispatch(toggle, EventKind::Press, None);
    let count = INSTALL_ALLOCATIONS.with(|probe| probe.replace(None));
    result.unwrap();
    assert_eq!(count, Some(0));
    assert_eq!(s.target("occurrence"), Some(occurrence));
    assert_eq!(s.target("panel"), Some(panel));
    assert_eq!(s.target("existing"), Some(existing));
    for i in 0..32 {
        assert!(s.target(&format!("hit-{i}")).is_some());
    }
    let hit = s.target("hit-31").unwrap();
    s.dispatch(hit, EventKind::Press, None).unwrap();
    assert_eq!(
        s.reader().get(s.target("label").unwrap()).unwrap().text,
        "pressed"
    );
}

/// Revealing 32 press sites in a mounted window row installs the window's grown
/// instances, prepared before the commit, without allocating.
#[test]
fn revealing_press_sites_in_a_window_row_installs_without_allocating() {
    let p = compile(
        r#"component App:
  state shown = false
  state label = "old"
  action toggle:
    shown = !shown
  action hit:
    label = "pressed"
  view:
    column position="relative":
      button height=24 aria-label="Toggle" press=toggle testId="toggle"
      text label testId="label"
      for g in [1] key=g:
        list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="window":
          for i in range(4) key=i:
            column:
              button height=12 aria-label="Existing" press=hit testId=`existing-${i}`
              if shown && i == 0:
                for j in range(32) key=j:
                  button height=1 aria-label="Hit" press=hit testId=`hit-${j}`
"#,
    );
    let mut s = crate::boot(&p, 1, Default::default()).unwrap();
    let toggle = s.target("toggle").unwrap();
    let existing = s.target("existing-0").unwrap();
    assert!(s.target("hit-31").is_none());
    INSTALL_ALLOCATIONS.with(|probe| probe.set(Some(0)));
    let result = s.dispatch(toggle, EventKind::Press, None);
    let count = INSTALL_ALLOCATIONS.with(|probe| probe.replace(None));
    result.unwrap();
    assert_eq!(count, Some(0));
    assert_eq!(s.target("existing-0"), Some(existing));
    let hit = s.target("hit-31").unwrap();
    s.dispatch(hit, EventKind::Press, None).unwrap();
    assert_eq!(
        s.reader().get(s.target("label").unwrap()).unwrap().text,
        "pressed"
    );
}

/// Keyed regions nested more than one level deep are kept at every depth: a change read
/// only by one leaf renders only that leaf occurrence, a local write inside a depth-2 leaf
/// renders only that leaf, and edits at every depth (and refused edits) equal a cold boot.
#[test]
fn deeply_nested_kept_rows_render_only_changed_leaves_and_equal_a_cold_boot() {
    let groups: [&[&str]; 2] = [&["g1", "g2"], &["g2", "g3", "g1"]];
    let sections: [&[&str]; 3] = [&["s1", "s2"], &["s2", "s3", "s1"], &[]];
    let leaves: [&[&str]; 3] = [&["a", "b", "c"], &["c", "a", "d"], &["b"]];
    let quoted = |l: &[&str]| {
        let items: Vec<String> = l.iter().map(|s| format!("\"{s}\"")).collect();
        format!("[{}]", items.join(", "))
    };
    let source = |g: &[&str], sec: &[&str], lv: &[&str], tag: &str| {
        let mut s = format!(
            "component App\n  state groups = {}\n  state sections = {}\n  state leaves = {}\n  state tag = \"{}\"\n",
            quoted(g),
            quoted(sec),
            quoted(lv),
            tag
        );
        for (i, l) in groups.iter().enumerate() {
            s += &format!("  action setG{i}\n    groups = {}\n", quoted(l));
        }
        for (i, l) in sections.iter().enumerate() {
            s += &format!("  action setS{i}\n    sections = {}\n", quoted(l));
        }
        for (i, l) in leaves.iter().enumerate() {
            s += &format!("  action setL{i}\n    leaves = {}\n", quoted(l));
        }
        s += "  action bumpTag\n    tag = \"t2\"\n";
        s + "  view\n    view\n      for g in groups key=g\n        view\n          for s in sections key=s\n            view\n              for item in leaves key=item\n                text (g == \"g1\" && s == \"s1\" && item == \"a\" ? `${g}:${s}:${item}:${tag}` : `${g}:${s}:${item}`)\n"
    };
    let shown = |s: &Session| {
        let scene = s.reader();
        let outer = scene.child_order(scene.node_at(0).unwrap().id);
        let mut out = vec![];
        for i in 0..outer.len() {
            let mid = scene.child_order(outer.get(i).unwrap());
            for j in 0..mid.len() {
                let inner = scene.child_order(mid.get(j).unwrap());
                for k in 0..inner.len() {
                    let node = scene.get(inner.get(k).unwrap()).unwrap();
                    out.push(node.text.try_string().unwrap());
                }
                out.push("/".into());
            }
            out.push("|".into());
        }
        out
    };
    let kept = |s: &Session| {
        let region = s.state.as_ref().unwrap().region.as_ref().unwrap();
        let kept = region.rows.as_ref().unwrap().1.as_ref();
        kept.downcast_ref::<rows::Rows>().unwrap().nested_placed()
    };
    let plan = compile(&source(groups[0], sections[0], leaves[0], "t1"));
    let mut live = crate::boot(&plan, 1, Default::default()).unwrap();
    // 2 outer groups -> 2 level-1 nested regions + 2 * 2 level-2 nested regions = 6.
    assert_eq!(kept(&live), 6, "every depth-1 and depth-2 region is placed");

    // Changing `tag` is read only by (g1, s1, a): exactly 1 leaf node renders.
    let before_evals = live.state.as_ref().unwrap().evaluations;
    live.action(ActionsId(8), &[]).unwrap();
    assert_eq!(
        live.state.as_ref().unwrap().evaluations - before_evals,
        1,
        "only the single depth-2 leaf reading tag must render"
    );
    let cold_tag = compile(&source(groups[0], sections[0], leaves[0], "t2"));
    let cold = crate::boot(&cold_tag, 2, Default::default()).unwrap();
    assert_eq!(shown(&live), shown(&cold));
    #[cfg(debug_assertions)]
    assert_eq!(live.retained(), cold.retained());

    // Walk edits across all 3 levels + refused edits.
    let (mut gi, mut si, mut li) = (0, 0, 0);
    // Actions: 0..2 groups, 2..5 sections, 5..8 leaves
    let walk = [6, 3, 1, 7, 4, 2, 5, 0, 6];
    for (step, &action) in walk.iter().enumerate() {
        if step % 3 == 1 {
            let before = shown(&live);
            let refused = live.action_with(ActionsId(action as u32), &[], |_, _| {
                Err(CoreFault::BudgetExceeded)
            });
            assert!(refused.is_err());
            assert_eq!(shown(&live), before, "refused edit at step {step}");
        }
        live.action(ActionsId(action as u32), &[]).unwrap();
        if action < 2 {
            gi = action;
        } else if action < 5 {
            si = action - 2;
        } else {
            li = action - 5;
        }
        let cold_plan = compile(&source(groups[gi], sections[si], leaves[li], "t2"));
        let cold = crate::boot(&cold_plan, 2, Default::default()).unwrap();
        assert_eq!(shown(&live), shown(&cold), "step {step}");
        #[cfg(debug_assertions)]
        assert_eq!(live.retained(), cold.retained(), "step {step}");
        let expected_placed = groups[gi].len() + groups[gi].len() * sections[si].len();
        assert_eq!(kept(&live), expected_placed, "step {step}");
    }

    // Local state inside a depth-2 leaf occurrence updates only that leaf.
    let local_source = r#"component App
  state groups = ["g1", "g2"]
  state sections = ["s1", "s2"]
  state leaves = ["a", "b", "c"]
  view
    view
      for g in groups key=g
        view
          for s in sections key=s
            view
              for item in leaves key=item
                Leaf(label=`${g}:${s}:${item}`, id=`btn-${g}-${s}-${item}`)

component Leaf
  props
    label: string
    id: string
  state clicks = 0
  action bump
    clicks = clicks + 1
  view
    button testId=id press=bump
      text `${label}:${clicks}`
"#;
    let lp = compile(local_source);
    let mut ls = crate::boot(&lp, 3, Default::default()).unwrap();
    assert_eq!(kept(&ls), 6);
    let target = ls.target("btn-g2-s2-b").unwrap();
    let before_evals = ls.state.as_ref().unwrap().evaluations;
    ls.dispatch(target, EventKind::Press, None).unwrap();
    // Button + its Text child = 2 nodes rendered (only the one clicked leaf occurrence).
    assert_eq!(ls.state.as_ref().unwrap().evaluations - before_evals, 2);
    let child = ls.reader().child_order(target).get(0).unwrap();
    assert_eq!(
        ls.reader().get(child).unwrap().text.try_string().unwrap(),
        "g2:s2:b:1"
    );
}

/// Installing a keyed rows turn moves what was staged and allocates nothing: a handler
/// revealed in a row, rows appended past the room the order has and into it, rows cut from
/// the end, and the order reversed. The seed stages the readers and the order again inside
/// install, after the commit, and the probe counts what that allocates.
#[test]
fn keyed_rows_install_without_allocating() {
    let p = compile(
        r#"component App
  state items = [1, 2, 3]
  state open = 0
  action reveal
    open = 2
  action grow
    items = [1, 2, 3, 4, 5, 6, 7]
  action more
    items = [1, 2, 3, 4, 5, 6, 7, 8]
  action most
    items = [1, 2, 3, 4, 5, 6, 7, 8, 9]
  action cut
    items = [1, 2, 3, 4]
  action flip
    items = [4, 3, 2, 1]
  view
    column
      for item in items key=item
        column
          text `${item}`
          if open == item
            button height=24 aria-label="Reveal" press=reveal testId=`press-${item}`
"#,
    );
    for seed in [false, true] {
        let mut s = crate::boot(&p, 1, Default::default()).unwrap();
        if seed {
            let region = s.state.as_mut().unwrap().region.as_mut().unwrap();
            rows::kept(region.rows.as_mut().unwrap().1.as_mut()).seed_stage_late();
        }
        let mut counts = Vec::new();
        for action in 0..6 {
            INSTALL_ALLOCATIONS.with(|probe| probe.set(Some(0)));
            s.action(ActionsId(action), &[]).unwrap();
            counts.push(
                INSTALL_ALLOCATIONS
                    .with(|probe| probe.replace(None))
                    .unwrap(),
            );
        }
        assert!(s.target("press-2").is_some());
        let shown = |s: &Session| {
            let scene = s.reader();
            let column = scene.node_at(0).unwrap().id;
            let order = scene.child_order(column);
            (0..order.len())
                .map(|i| {
                    let row = scene.child_order(order.get(i).unwrap());
                    let text = scene.get(row.get(0).unwrap()).unwrap().text;
                    text.try_string().unwrap()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(&s), ["4", "3", "2", "1"]);
        eprintln!("seed={seed}: install allocations {counts:?}");
        assert_eq!(counts.iter().all(|&n| n == 0), !seed, "{counts:?}");
    }
}

/// Cost law: a press that reveals a handler in one of n window-free tab occurrences stages
/// the instances by copying at most 8·(log2 n + 2) index nodes, at 1,250 and at 10,000
/// occurrences, and renders one occurrence. The seed stages by copying every index node,
/// as an index that is not persistent does, and the same check refuses it.
#[test]
fn revealing_one_tab_occurrences_handler_copies_only_its_paths() {
    let source = |n: usize| {
        format!(
            r#"component App
  view
    main navigationKey="none" navigationBack="back" position="relative" width=240 height=480
      row role="tablist"
        button height=24 role="tab" aria-controls="panel" aria-label="P"
      column position="relative"
        for i in range({n}) key=i
          Row(i=i)

component Row
  props
    i: number
  state open = false
  action show
    open = true
  view
    column height=1
      button height=1 aria-label="Show" press=show testId=`show-${{i}}`
      if open
        button height=1 aria-label="Shown" press=show testId=`shown-${{i}}`
      if i == 0
        column position="static" role="tabpanel" id="panel" height=12
          view navigationKey="none" height=12
"#
        )
    };
    let links = crate::Links {
        regions: Some(crate::TAB_REGIONS),
        columns: Some(&crate::TAB_COLUMNS),
        ..crate::DYNAMIC
    };
    for seed in [false, true] {
        let mut refused = 0;
        for n in [1_250usize, 10_000] {
            let p = compile(&source(n));
            let space = Constraints::new(240 * 64, 480 * 64);
            let mut s = crate::boot_selected(&p, 1, space, "/", 0., links).unwrap();
            fn region(s: &mut Session) -> &mut MountedRegion {
                s.state.as_mut().unwrap().region.as_mut().unwrap()
            }
            if seed {
                crate::tabs::kept_rows(region(&mut s).rows.as_mut().unwrap().1.as_mut())
                    .seed_copy_live();
            }
            let before = region(&mut s).live.clone();
            let work = s.core().table_work().read();
            assert_eq!(s.keeps_rows(), Some(true));
            let show = s.target(&format!("show-{}", n / 2)).unwrap();
            s.dispatch(show, EventKind::Press, None).unwrap();
            assert!(s.target(&format!("shown-{}", n / 2)).is_some());
            let copied = region(&mut s).live.copied_from(&before);
            let rendered = s.core().table_work().read().rows_rendered - work.rows_rendered;
            let log = (usize::BITS - n.leading_zeros()) as usize;
            let bound = 8 * (log + 2);
            eprintln!("{n} occurrences seed={seed}: {copied} index nodes copied (bound {bound}), {rendered} rows rendered");
            if copied > bound {
                refused += 1;
            }
            if cfg!(debug_assertions) {
                assert_eq!(rendered, 1, "{n}");
            }
        }
        assert_eq!(refused, if seed { 2 } else { 0 }, "seed={seed}");
    }
}

#[test]
fn retained_leaf_keeps_slots_and_updates_the_selected_reader() {
    for seed in [false, true] {
        let mut source = String::from(
            r##"component App:
  state swapped = false
  state a = 13
  state b = 23
  action flip():
    swapped = !swapped
  action inc():
    b = b + 11
  action reset():
    b = 23
  view:
    column(width=160, height=160, position="relative"):
      for i in [1, 2, 3] key=i:
        box(position="absolute", left=(swapped ? b + i : a + i), top=2, width=i, height=i, border-radius=(i / 2), background-color="#217783")"##,
        );
        if seed {
            source.push_str(":\n          box(width=1, height=1)");
        }
        let plan = compile(&source);
        let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
        let slot = s.reader().node_at(1).unwrap().id;
        let initial = s.core().computed_style(slot).unwrap().clone();
        let before = s.core().table_work().read();
        for (action, x) in [(0, 24.), (1, 35.), (2, 24.), (0, 14.)] {
            s.action(ActionsId(action), &[]).unwrap();
            assert_eq!(slot, s.reader().node_at(1).unwrap().id);
            let left = s.row_fields(slot).iter().find(|(field, _)| {
                matches!(
                    field,
                    Field::Style(exact_core::style_ir::StylePropId::LEFT, _)
                )
            });
            assert_eq!(left.unwrap().1, Some(Value::Number(x)));
            assert_eq!(initial == *s.core().computed_style(slot).unwrap(), x == 14.);
        }
        assert_eq!(initial, *s.core().computed_style(slot).unwrap());
        if cfg!(debug_assertions) {
            let work = s.core().table_work().read();
            assert_eq!(work.rows_rendered > before.rows_rendered, seed);
            if !seed {
                assert_eq!(work.bindings_run - before.bindings_run, 12);
            }
        }
    }
}

#[test]
fn repeated_evaluation_reuses_capacity_only() {
    use exact_core_eval::{op, Scratch, Step, Trap};

    let plan = compile("component App:\n  state label = \"x\"\n  action edit():\n    label = \"y\"\n  view:\n    text label\n");
    let session = crate::boot(&plan, 1, Default::default()).unwrap();
    let changes = BTreeMap::new();
    let mut scope = Image::<true>::new(session.state.as_ref().unwrap(), &changes);
    let step = |run, pc| Step {
        run,
        pc,
        operand: 0,
    };
    // A successful return can leave both a local and an unused operand.
    let body = [
        step(op::number, 0),
        step(op::bind, 9),
        step(op::local, 10),
        step(op::number, 13),
        step(op::finish, 22),
    ];
    let mut buffers = Scratch::default();
    for seed in [false, true] {
        buffers.run(&body, &plan, &mut scope).unwrap();
        let count = allocations(|| {
            if seed {
                buffers = Scratch::default();
            }
            let value = buffers.run(&body, &plan, &mut scope).unwrap();
            assert_eq!(value, Value::Number(0.));
        });
        assert_eq!(count == 0, !seed, "{count} allocations");
        assert_eq!(
            buffers.run(&body[4..], &plan, &mut scope).unwrap(),
            Value::Unit
        );
        buffers.run(&body, &plan, &mut scope).unwrap();
        assert!(matches!(
            buffers.run(&body[2..], &plan, &mut scope),
            Err(Trap::BadScope { pc: 10, .. })
        ));
        assert!(matches!(
            buffers.run(&body[..4], &plan, &mut scope),
            Err(Trap::NoResult)
        ));
        assert!(matches!(
            buffers.run(&[step(op::pop, 7)], &plan, &mut scope),
            Err(Trap::StackUnderflow { pc: 7 })
        ));
        assert_eq!(
            buffers.run(&body[4..], &plan, &mut scope).unwrap(),
            Value::Unit
        );
    }
}
