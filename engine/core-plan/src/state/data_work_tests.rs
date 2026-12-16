use super::*;
use exact_core_data::Failure;

fn members(source: &str) -> Session {
    let plan = contract::compile(source).unwrap();
    let size = Constraints::new(20480, 40960);
    let mut session = boot_selected(&plan, 7, size, "/", 0., crate::DYNAMIC).unwrap();
    let first = session.take_revision().unwrap();
    session.acknowledge(first.epoch).unwrap();
    session
}

/// One indexed admission and at most the changed value's reader. No settled
/// value change means zero binding runs and zero publications.
#[test]
fn landing_one_source_visits_its_value_reader_only() {
    for n in [8, 64] {
        for http in [false, true] {
            let mut source = String::new();
            if http {
                for i in 0..n {
                    source.push_str(&format!(
                        "source read{i}() as shape number\n  url \"https://source.example/{i}\"\n"
                    ));
                }
            }
            source.push_str("component App\n");
            for i in 0..n {
                source.push_str(&format!(
                    "  resource answer{i} = read{i}() as shape number\n"
                ));
            }
            source.push_str("  view\n    column\n");
            for i in 0..n {
                source.push_str(&format!("      text answer{i}.toString()\n"));
            }
            let p = contract::compile(&source).unwrap();
            let mut links = crate::DYNAMIC;
            links.fetches = http.then_some(exact_core_fetch::FETCHES);
            for (answer, expected) in [(7., 1), (0., 0)] {
                for seed in [false, true] {
                    let mut s =
                        boot_selected(&p, 7, Constraints::new(20_480, 40_960), "/", 0., links)
                            .unwrap();
                    let first = s.take_revision().unwrap();
                    s.acknowledge(first.epoch).unwrap();
                    let (cap, value) = if http {
                        let work = s.take_http();
                        assert_eq!(work.len(), n);
                        let cap = work[0].capability;
                        let bytes = if answer == 0. { b"0" } else { b"7" };
                        (cap, s.decode_http(cap, bytes).expect("decoded number"))
                    } else {
                        let calls = s.take_calls();
                        assert_eq!(calls.len(), n);
                        (calls[0].capability, Value::Number(answer))
                    };
                    let count = s.state.as_ref().unwrap().evaluations;
                    let reads = s.core.door().admission_record_reads();
                    if seed {
                        // Subscribe every value reader to the one pending flag.
                        // Its settlement then evaluates unrelated values, even
                        // when the delivered value equals its stand-in.
                        let state = s.state.as_mut().unwrap();
                        let pending =
                            exact_core_data::cell(&p, 0, exact_core_eval::ResourcePart::Pending);
                        let text: Vec<_> = state
                            .graph
                            .bindings
                            .iter()
                            .enumerate()
                            .filter_map(|(index, binding)| {
                                matches!(binding.target, Destination::Property(_, Field::Text, _))
                                    .then_some(index)
                            })
                            .collect();
                        assert_eq!(text.len(), n);
                        for index in text {
                            state.graph.readers[pending].insert(index);
                        }
                    }
                    let start = std::time::Instant::now();
                    s.settle_work(cap, Some(value)).unwrap();
                    let publication = s.take_revision();
                    let elapsed = start.elapsed();
                    let runs = s.state.as_ref().unwrap().evaluations - count;
                    let admissions = s.core.door().admission_record_reads() - reads;
                    assert_eq!(publication.is_some(), answer != 0.);
                    assert_eq!(s.resource_value(0), Some(&Value::Number(answer)));
                    for i in 1..n {
                        assert_eq!(s.resource_value(i), Some(&Value::Number(0.)));
                    }
                    assert_eq!(admissions, 1);
                    println!(
                        "{n} resources, http={http}, answer={answer}, seed={seed}: {admissions} indexed admission, {runs} binding runs, publication={}, {elapsed:?}",
                        publication.is_some()
                    );
                    let bound = |runs| (runs == expected).then_some(()).ok_or((runs, expected));
                    assert_eq!(bound(runs), if seed { Err((n, expected)) } else { Ok(()) });
                }
            }
        }
    }
}

/// A send, its answer and an explicit assignment wake only the readers of one mutation.
#[test]
fn mutation_turns_visit_only_the_edited_mutation() {
    for n in [10, 100] {
        let mut source = String::from("component App\n");
        for i in 0..n {
            source.push_str(&format!("  mutation m{i} as shape number\n"));
        }
        source.push_str("  action ask\n    send m0 = read(7)\n  action clear\n    m0 = none\n  view\n    column\n");
        for i in 0..n {
            source.push_str(&format!("      text `${{pending(m{i})}} ${{match m{i} {{ case some(v) => v, case none => 0 }}}}`\n"));
        }
        let plan = contract::compile(&source).unwrap();
        for seed in [false, true] {
            let mut s =
                boot_selected(&plan, 1, Default::default(), "/", 0., crate::DYNAMIC).unwrap();
            if seed {
                let state = s.state.as_mut().unwrap();
                let pending = data::mutation_cell(state.mutation_start, 0, false);
                for (i, binding) in state.graph.bindings.iter().enumerate() {
                    if matches!(binding.target, Destination::Property(_, Field::Text, _)) {
                        state.graph.readers[pending].insert(i);
                    }
                }
            }
            let runs = |s: &Session| s.state.as_ref().unwrap().evaluations;
            let start = runs(&s);
            s.action(ActionsId(0), &[]).unwrap();
            let ask = runs(&s);
            let [work] = s.take_calls().try_into().ok().expect("one sent call");
            let before = s.core.door().admission_record_reads();
            s.settle_work(work.capability, Some(Value::Number(42.)))
                .unwrap();
            let reply = runs(&s);
            let admissions = s.core.door().admission_record_reads() - before;
            s.action(ActionsId(1), &[]).unwrap();
            let counts = [ask - start, reply - ask, runs(&s) - reply];
            assert_eq!(admissions, 1);
            assert_eq!(counts, if seed { [n, n, 1] } else { [1, 1, 1] });
            println!(
                "{n} mutations, seed={seed}: {counts:?} evaluations and {admissions} admission"
            );
        }
    }
}

#[test]
fn member_deliveries_wake_only_readers_of_changed_family_outputs() {
    for size in [8, 10_000] {
        let source = format!(
            r#"component App
  state keys = range({size})
  resource answers = read(id) for id in keys as shape number
  action narrow
    keys = [1, 1]
  action refill
    keys = [2, 1, 0, 2]
  action reload
    refresh answers
  view
    column
      text (match failure(answers) {{ case some(f) => f.message, case none => "" }}) height=24
      text pending(answers).toString() height=24
"#
        );
        let mut session = members(&source);
        let work = session.take_calls();
        assert_eq!(work.len(), size);
        for (index, answer, expected_runs) in [
            (size / 2, Ok(Value::Number(7.)), 0),
            (size / 2 + 1, Err(Failure::new("offline", "lost", "")), 1),
            (size / 2 + 2, Err(Failure::new("timeout", "late", "")), 0),
        ] {
            let reads = session.core.door().admission_record_reads();
            let runs = session.state.as_ref().unwrap().evaluations;
            session
                .deliver_answer_at(work[index].capability, answer, None)
                .unwrap();
            let admissions = session.core.door().admission_record_reads() - reads;
            let runs = session.state.as_ref().unwrap().evaluations - runs;
            assert_eq!((admissions, runs), (1, expected_runs));
            let publication = session.take_revision();
            assert_eq!(publication.is_some(), expected_runs != 0);
            if let Some(frame) = publication {
                session.acknowledge(frame.epoch).unwrap();
            }
            println!("{size} members, row {index}, {admissions} ticket read, {runs} binding runs");
        }
        session.action(ActionsId(0), &[]).unwrap();
        assert_eq!(session.take_cancelled().len(), size - 4);
        assert!(session.take_calls().is_empty());
        session.action(ActionsId(1), &[]).unwrap();
        assert_eq!(session.take_calls().len(), 2);
        session.action(ActionsId(2), &[]).unwrap();
        let expected = [2., 1., 0.].map(|id| Value::list(vec![Value::Number(id)]).to_bytes());
        let calls = session.take_calls();
        assert!(calls.iter().map(|c| &c.call.args).eq(&expected));
    }
}

/// A member's changed value reaches just its positions in a directly indexed display.
/// A computed copy of the complete list is matched item by item: an item that is the one
/// kept at its index, under a key that reads nothing else, keeps its key, so only the
/// changed item's key runs.
#[test]
fn one_member_reply_renders_only_its_indexed_row() {
    for size in [8, 10_000] {
        for seed in [false, true] {
            let subject = if seed {
                "answers.slice(0, answers.length)"
            } else {
                "answers"
            };
            let source = format!(
                "component App\n  state keys = range({size})\n  resource answers = read(id) for id in keys as shape number\n  view\n    column\n      for answer, i in {subject} key=i\n        text answer.toString() height=24\n"
            );
            let mut session = members(&source);
            let work = session.take_calls();
            assert_eq!(work.len(), size);
            for (index, answer, changed) in [
                (size / 2, Ok(Value::Number(7.)), true),
                (
                    size / 2 + 1,
                    Err(Failure::new("offline", "lost", "")),
                    false,
                ),
            ] {
                let before = session.core.table_work().read();
                session
                    .deliver_answer_at(work[index].capability, answer, None)
                    .unwrap();
                let after = session.core.table_work().read();
                let rows = after.rows_rendered - before.rows_rendered;
                let keys = after.keys_compared - before.keys_compared;
                let edits = after.rows_reconciled - before.rows_reconciled;
                println!(
                    "{size} members, computed={seed}, changed={changed}: {rows} rendered, {edits} reconciled, {keys} keys"
                );
                assert_eq!((rows, edits), (u64::from(changed), u64::from(changed)));
                assert_eq!(keys, u64::from(changed && seed));
                let publication = session.take_revision();
                assert_eq!(publication.is_some(), changed);
                if let Some(frame) = publication {
                    session.acknowledge(frame.epoch).unwrap();
                }
            }
        }
    }
}

#[test]
fn a_forward_slot_alias_keeps_its_cell_when_member_joins_depend_on_it() {
    let source = r#"source read(id: string) as shape string
  url "https://items.example/{id}"
component App
  state ids = ["p"]
  derive listed = copied
  derive copied = ids
  resource a = read(x) for x in SUBJECT as shape string
  SECOND
  view
    text a.join(",")
"#;
    for (subject, second, tracks) in [
        ("listed", "", false),
        (
            "ids",
            "resource b = read(x) for x in ids as shape string",
            false,
        ),
        (
            "listed",
            "resource b = read(x) for x in ids as shape string",
            true,
        ),
    ] {
        let p = contract::compile(&source.replace("SUBJECT", subject).replace("SECOND", second))
            .unwrap();
        let s = boot_selected(
            &p,
            7,
            Default::default(),
            "/",
            0.,
            crate::Links {
                fetches: Some(exact_core_fetch::FETCHES),
                ..crate::DYNAMIC
            },
        )
        .unwrap();
        let state = s.state.as_ref().unwrap();
        assert!(state.derives[1].unwrap().alias.is_some());
        assert_eq!(state.order_members, tracks);
        assert_eq!(
            (0..)
                .map_while(|i| data::root_reads(&state.graph, None, i))
                .any(|root| root.after_alias),
            tracks
        );
    }
}

#[test]
fn request_context_reasks_without_changing_resource_identity() {
    let plan = contract::compile(
        "component App:\n  state key = 1\n  state rev = 0\n  resource item = read(key) with rev as shape number\n  action reload:\n    rev = rev + 1\n  action next:\n    key = key + 1\n  view:\n    text (current(item) ? item.toString() : \"stale\")\n",
    )
    .unwrap();
    let mut session = crate::tests::boot(&plan, 7, Constraints::new(20480, 40960)).unwrap();
    let mut ask = |action: Option<&str>, key, rev, current_before, answer: Option<Value>| {
        if let Some(name) = action {
            let index = plan
                .actions
                .iter()
                .position(|a| plan.str(a.name) == name)
                .unwrap();
            session.action(ActionsId(index as u32), &[]).unwrap();
        }
        assert_eq!(session.is_resource_current(0), current_before);
        let [work] = session.take_calls().try_into().ok().expect("one request");
        assert_eq!(
            Value::from_bytes(&work.call.args).unwrap(),
            Value::list(vec![Value::Number(key), Value::Number(rev)])
        );
        session.settle_work(work.capability, answer).unwrap();
        assert!(session.is_resource_current(0));
        while let Some(revision) = session.take_revision() {
            session.acknowledge(revision.epoch).unwrap();
        }
    };
    ask(None, 1., 0., false, Some(Value::Number(7.)));
    ask(Some("reload"), 1., 1., true, Some(Value::Number(8.)));
    ask(Some("reload"), 1., 2., true, None);
    ask(Some("next"), 2., 2., false, Some(Value::Number(9.)));
}
