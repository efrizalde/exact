use super::*;
use exact_core::scene_delta::columns::{Kind, Value as Held};

fn compile(source: &str) -> Plan {
    Plan::decode(&contract::compile(source).unwrap().encode()).unwrap()
}

/// A bound integer column given a fraction refuses its own write and nothing else:
/// the column is unset, the journal says so by the property's name, the label the
/// same action writes is held, and a whole number is held again.
#[test]
fn a_fraction_unsets_an_integer_column_and_the_turn_stands() {
    let plan = compile(
            "component App\n  state n = 3\n  state label = \"old\"\n  action change\n    n = 3.5\n    label = \"new\"\n  action back\n    n = 4\n  view\n    view\n      text label testId=\"label\"\n      text \"row\" tabindex=n testId=\"row\"\n",
        );
    let missing = crate::admit(&plan).unwrap().missing;
    assert!(missing.is_empty(), "{missing:?}");
    let mut session = crate::boot(&plan, 1, Default::default()).unwrap();
    let shown = |session: &Session| {
        let reader = session.reader();
        let nodes: Vec<_> = (0..reader.len())
            .filter_map(|i| reader.node_at(i))
            .collect();
        let label = nodes.iter().find(|n| n.text == "old" || n.text == "new");
        let row = nodes.iter().find(|n| n.text == "row").unwrap();
        let held = row.properties.carried().map(|set| set.rows().to_vec());
        (label.unwrap().text.try_string().unwrap(), held)
    };
    let ordinal = crate::catalog::PROPS.iter().find(|row| row.1 == "tabIndex");
    let ordinal = ordinal.unwrap().0;
    let column = |n| Some(vec![(ordinal, Held::Int(n))]);
    assert_eq!(shown(&session), ("old".into(), column(3)));
    session.action(ActionsId(0), &[]).unwrap();
    assert_eq!(shown(&session), ("new".into(), None));
    let line = "invalid tabIndex value; unset";
    assert!(session.journal().iter().any(|l| l == line));
    session.action(ActionsId(1), &[]).unwrap();
    assert_eq!(shown(&session), ("new".into(), column(4)));
}

/// A keyed row and a region's arm journal the invalid write too: `tabindex` bound to
/// 3 and then given 3.5 is unset in each, the turn commits, and the journal has one
/// line for the turn's refused write.
#[test]
fn a_repeated_row_and_an_arm_journal_an_invalid_column_value() {
    let keyed = "      for row in rows key=row\n        text row tabindex=n\n";
    let arm = "      if on\n        text \"row\" tabindex=n\n";
    for (shape, name) in [(keyed, "keyed row"), (arm, "arm")] {
        let source = format!(
                "component App\n  state n = 3\n  state on = true\n  state rows = [\"a\"]\n  state label = \"old\"\n  action change\n    n = 3.5\n    label = \"new\"\n  view\n    view\n      text label\n{shape}"
            );
        let plan = compile(&source);
        let missing = crate::admit(&plan).unwrap().missing;
        assert!(missing.is_empty(), "{name}: {missing:?}");
        let mut session = crate::boot(&plan, 1, Default::default()).unwrap();
        let line = "invalid tabIndex value; unset";
        let lines = |session: &Session| session.journal().iter().filter(|l| *l == line).count();
        let texts = |session: &Session| {
            let reader = session.reader();
            let nodes = (0..reader.len()).filter_map(|i| reader.node_at(i));
            let held: Vec<_> = nodes
                .map(|n| {
                    (
                        n.text.try_string().unwrap(),
                        n.properties.carried().is_some(),
                    )
                })
                .collect();
            held
        };
        assert_eq!(lines(&session), 0, "{name}");
        assert!(
            texts(&session).iter().any(|(_, carried)| *carried),
            "{name}"
        );
        session.action(ActionsId(0), &[]).unwrap();
        assert!(texts(&session).contains(&("new".into(), false)), "{name}");
        assert!(
            texts(&session).iter().all(|(_, carried)| !carried),
            "{name}"
        );
        assert_eq!(lines(&session), 1, "{name}: one line for the refused write");
    }
}

/// One of `size` nodes carries a column bound to the cell an action writes; the rest
/// carry the same column bound to a cell it leaves. The turn runs one binding, visits
/// one row and publishes one record, at either size; a turn that restages every
/// column at its value is refused by the visits.
#[test]
fn a_bound_column_runs_only_when_a_cell_it_read_changed() {
    for size in [8, 64] {
        let mut source = "component App\n  state shortcut = \"before\"\n  state quiet = \"held\"\n  action change(v: string)\n    shortcut = v\n  view\n    view\n".to_owned();
        for i in 0..size {
            let read = if i == 0 { "shortcut" } else { "quiet" };
            source.push_str(&format!(
                "      text \"row\" aria-keyshortcuts={read} testId=\"n{i}\"\n"
            ));
        }
        let plan = compile(&source);
        let missing = crate::admit(&plan).unwrap().missing;
        assert!(missing.is_empty(), "{missing:?}");
        for seed in [false, true] {
            let mut session = crate::boot(&plan, 1, Default::default()).unwrap();
            let base = session.take_revision().unwrap();
            session.acknowledge(base.epoch).unwrap();
            let held = session.reader();
            let before = session.core().counters();
            let work = session.core().table_work().read();
            session
                .action_with(ActionsId(0), &[Value::str("after")], |turn, state| {
                    if seed {
                        for binding in &state.graph.bindings {
                            if let Destination::Property(node, Field::Column(column, kind), _) =
                                binding.target
                            {
                                let value = if binding.reads.contains(&0) {
                                    "after"
                                } else {
                                    "held"
                                };
                                let value = exact_core::scene_delta::Operand::Text(value);
                                let store = crate::COLUMNS.store;
                                turn.set_column(store, node, column, kind, Some(value))?;
                            }
                        }
                    }
                    Ok(())
                })
                .unwrap();
            let visits =
                session.core().counters().settlement_row_visits - before.settlement_row_visits;
            let runs = session.core().table_work().read().bindings_run - work.bindings_run;
            let delta = session.take_revision().unwrap();
            assert_eq!(delta.delta.records().count(), 1, "one node changed");
            if cfg!(debug_assertions) {
                assert_eq!(runs, 1, "{size} columns");
                assert_eq!(visits == 1, !seed, "{visits} visits");
            }
            // A reader taken before the turn still holds the earlier value.
            let column = |reader: &exact_core::scene_delta::ReaderProjection| {
                let node = reader.node_at(1).unwrap();
                let set = node.properties.carried().unwrap();
                match set.rows() {
                    [(_, Held::Str(text))] => text.try_string().unwrap(),
                    other => panic!("{other:?}"),
                }
            };
            assert_eq!(column(&held), "before");
            assert_eq!(column(&session.reader()), "after");
            let bytes = delta.delta.encode().unwrap();
            assert_ne!(bytes[0] & 0x80, 0);
            assert!(bytes.ends_with(b"after"));
            assert!(matches!(
                crate::carried_kind(crate::vocab::PropId::AccessibilityKeyShortcuts as u16),
                Some(Kind::Str)
            ));
            // A refused turn leaves the column and publishes nothing.
            session.acknowledge(delta.epoch).unwrap();
            let reader = session.reader();
            let reject = session.action_with(ActionsId(0), &[Value::str("bad")], |_, _| {
                Err(CoreFault::InvalidPhase)
            });
            assert!(reject.is_err());
            assert_eq!(session.reader().node_at(1), reader.node_at(1));
            assert!(session.take_revision().is_none());
        }
    }
}
