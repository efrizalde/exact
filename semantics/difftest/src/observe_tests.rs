use crate::{compile, observe, oracle::Oracle, script};

#[test]
fn state_paths_deliver_nested_fields_and_indices() {
    let scripts = script::scripted(
        "paths",
        include_str!("../../corpus/records/observation-paths.contract"),
        None,
    )
    .unwrap();
    assert_eq!(scripts.len(), 2);
    for s in &scripts {
        assert!(s.delivery.stopped.is_none(), "{:?}", s.delivery.stopped);
        crate::expectations(s).unwrap();
    }
    assert_eq!(scripts[1].delivery.until_met, 6);
}

#[test]
fn missing_and_invalid_state_paths_never_match_none() {
    let source = include_str!("../../corpus/records/observation-paths.contract");
    let s = script::scripted("paths", source, None).unwrap().remove(0);
    let plan = compile(&s.case).unwrap();
    let (lines, _) = observe::run(plan.clone(), Oracle::for_case(&plan, &s.case), &[]);
    assert_eq!(
        crate::state_path::value(&plan, &lines, "gateway.matrix.0.1"),
        Some(observe::number(2.0).as_str())
    );
    assert_eq!(
        crate::state_path::value(&plan, &lines, "gateway.rows.1.absent"),
        Some(observe::number(9.0).as_str())
    );
    assert!(crate::state_path::value(&plan, &lines, "remote.state").is_some());
    for path in [
        "unknown",
        "unknown.state",
        "gateway.missing",
        "gateway.rows.2.state",
        "gateway.rows.999999999999999999999999999999999999999",
        "gateway.rows.-1",
        "gateway.rows.+0",
        "gateway.rows.01",
        "gateway.rows.length",
        "gateway.matrix.0.9",
        "gateway.phase.state.field",
        "gateway.phase.absent.field",
        "saved.state",
        "gateway.",
        "gateway..phase",
        "",
        ".gateway",
    ] {
        assert_eq!(
            crate::state_path::value(&plan, &lines, path),
            None,
            "{path}"
        );
        let mut missing = s.clone();
        missing.items = vec![script::Item::Expect(
            script::Expect::State(
                path.into(),
                contract_syntax::StateComparison::Equal,
                vec!["none".into()],
            ),
            Default::default(),
        )];
        assert!(
            crate::expectations_on(&missing, &plan, &lines).is_err(),
            "{path}"
        );
    }
    for path in [
        "gateway.missing",
        "gateway.rows.2.state",
        "gateway.phase.absent.field",
        "saved.state",
    ] {
        let source = format!("{source}\ntest \"missing wait\"\n  clock until state {path} == null within 10\n  tap \"start\"\n");
        let s = script::scripted("missing wait", &source, None)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(s.case.events, [script::Event::Land], "{path}");
        assert_eq!(s.delivery.taken, 0, "{path}");
        let (_, kind, why) = s.delivery.stopped.unwrap();
        assert_eq!(kind, "clock until (not met)", "{path}");
        assert!(why.contains("<not printed>"), "{why}");
    }
    let absent = lines
        .iter()
        .filter(|l| !l.starts_with("slot gateway "))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        crate::state_path::value(&plan, &absent, "gateway.phase.state"),
        None
    );
}

#[test]
#[ignore = "async lane: needs Lean (semantics/README.md)"]
fn state_paths_match_on_runner_and_lean_observations() {
    let scripts = script::scripted(
        "paths",
        include_str!("../../corpus/records/observation-paths.contract"),
        None,
    )
    .unwrap();
    crate::leanrun::build().unwrap();
    let cases = scripts.iter().map(|s| s.case.clone()).collect();
    let outcomes = crate::check(cases, 2, "state-paths").unwrap();
    for (s, outcome) in scripts.iter().zip(outcomes) {
        assert!(matches!(outcome.verdict, crate::Verdict::Agree));
        let plan = compile(&s.case).unwrap();
        let (runner, lean) = outcome.observations.unwrap();
        for lines in [runner, lean] {
            crate::expectations_on(s, &plan, &lines).unwrap();
            let last = crate::chunks(&lines).last().copied().unwrap();
            assert_eq!(
                crate::state_path::value(&plan, last, "held.phase.state"),
                Some(
                    observe::quote(if s.delivery.until_met == 0 {
                        "idle"
                    } else {
                        "ready"
                    })
                    .as_str()
                )
            );
        }
    }
}

#[test]
fn trace_names_due_work_and_handlers_whose_arguments_refused() {
    let scripts = script::scripted(
        "trace",
        include_str!("../../corpus/trace/tasks.contract"),
        None,
    )
    .unwrap();
    let traces: Vec<Vec<String>> = scripts
        .iter()
        .map(|s| {
            let plan = compile(&s.case).unwrap();
            let oracle = Oracle::for_case(&plan, &s.case);
            let (lines, _) = observe::run(plan, oracle, &s.case.events);
            lines
                .into_iter()
                .filter(|l| l.starts_with("ran ") || l.starts_with("outcome "))
                .collect()
        })
        .collect();
    assert_eq!(
        traces[0],
        [
            "outcome ok",
            "outcome refused",
            "ran task refuse refused",
            "outcome ok",
            "outcome refused",
            "ran task refuse refused",
            "ran handler add ok",
            "outcome ok",
        ]
    );
    assert_eq!(
        traces[1],
        [
            "outcome ok",
            "outcome refused",
            "ran task refuse refused",
            "outcome refused",
            "ran task refuse refused",
            "outcome ok",
            "ran task add ok",
            "ran task add ok",
        ]
    );
    assert_eq!(
        traces[2],
        [
            "outcome ok",
            "outcome refused",
            "outcome refused",
            "ran handler take refused",
            "outcome ok"
        ]
    );
}

#[test]
fn queued_commits_name_the_mutation_and_then_names_the_action() {
    let scripts = script::scripted(
        "trace",
        include_str!("../../corpus/trace/queue.contract"),
        None,
    )
    .unwrap();
    let s = &scripts[0];
    let plan = compile(&s.case).unwrap();
    let oracle = Oracle::for_case(&plan, &s.case);
    let (lines, _) = observe::run(plan, oracle, &s.case.events);
    let ran: Vec<_> = lines
        .iter()
        .filter(|l| l.starts_with("ran "))
        .map(String::as_str)
        .collect();
    assert_eq!(
        ran,
        [
            "ran handler save ok",
            "ran then landed ok",
            "ran queue saved ok",
            "ran then landed ok"
        ]
    );
}

#[test]
fn land_has_no_timer_commit_and_an_unmodeled_receipt_is_marked() {
    let source = include_str!("../../corpus/properties/land.contract");
    let mut s = script::scripted("land", source, None).unwrap().remove(0);
    s.case.events = vec![
        script::Event::Clock(1.0),
        script::Event::Land,
        script::Event::Land,
        script::Event::Tap("one".into()),
        script::Event::InputLand,
    ];
    let plan = compile(&s.case).unwrap();
    let (lines, _) = observe::run(
        plan.clone(),
        Oracle::for_case(&plan, &s.case),
        &s.case.events,
    );
    let steps = crate::chunks(&lines);
    assert!(steps[2].contains(&"ran then landed ok".into()));
    assert!(!steps[2].iter().any(|l| l.starts_with("ran task")));
    assert!(!steps[3].iter().any(|l| l.starts_with("ran ")));
    assert!(steps[4].contains(&"ran task tick ok".into()));
    let properties = contract::properties("after \"one\" \"isolated\"\n  writes none\n").unwrap();
    let report = crate::property::evaluate(&properties, &lines);
    assert_eq!(report.counts[0][0].counted, 1);
    assert_eq!(report.counts[0][0].checked, 0);

    let source = "component App\n  view\n    time datetime=0 format=\"timer\" testId=\"time\"\n\ntest \"tick\"\n  clock +1000\n";
    let s = script::scripted("time", source, None).unwrap().remove(0);
    let plan = compile(&s.case).unwrap();
    let (lines, _) = observe::run(
        plan.clone(),
        Oracle::for_case(&plan, &s.case),
        &s.case.events,
    );
    assert!(crate::chunks(&lines)[1].contains(&observe::OMITTED_COMMIT.into()));
    assert!(!lines.iter().any(|l| l.starts_with("ran ")));
}

#[test]
fn curried_refusal_traces_the_action_and_names_its_arguments() {
    let s = script::scripted(
        "trace",
        include_str!("../../corpus/trace/tasks.contract"),
        None,
    )
    .unwrap()
    .remove(2);
    let plan = compile(&s.case).unwrap();
    let (lines, _) = observe::run(
        plan.clone(),
        Oracle::for_case(&plan, &s.case),
        &s.case.events,
    );
    assert!(lines
        .iter()
        .any(|l| l.contains("HandlerArguments { action: \"take\"")));
    assert!(lines.iter().any(|l| l == "ran handler take refused"));
    assert!(lines.iter().any(|l| l.contains("arguments refused")));
}

#[test]
fn typing_uses_the_inputs_handler_before_falling_back_to_change() {
    let source = r#"component App
  state note = ""
  action edit(value)
    note = value
  view
    column
      input testId="input" value=note input=edit aria-label="Note"
      input testId="change" value=note change=edit aria-label="Note"
test "type in both fields"
  type "input" "first"
  expect state note == "first"
  type "change" "second"
  expect state note == "second"
"#;
    let s = script::scripted("input", source, None).unwrap().remove(0);
    let plan = compile(&s.case).unwrap();
    let (lines, _) = observe::run(
        plan.clone(),
        Oracle::for_case(&plan, &s.case),
        &s.case.events,
    );
    crate::expectations_on(&s, &plan, &lines).unwrap();
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.as_str() == "ran handler edit ok")
            .count(),
        2
    );
}

#[test]
fn host_facts_are_the_runners_own_sources_never_a_gated_resources() {
    let sources = |file: &str, text: &str| {
        let scripts = script::scripted(file, text, None).unwrap();
        let plan = compile(&scripts[0].case).unwrap();
        let oracle = Oracle::for_case(&plan, &scripts[0].case);
        let (_, oracle) = observe::run(plan, oracle, &scripts[0].case.events);
        let oracle = oracle.unwrap();
        let mut names: Vec<String> = oracle
            .host_sources()
            .into_iter()
            .map(str::to_string)
            .collect();
        names.sort();
        names.dedup();
        names
    };
    // Closed at boot, these resources ask the oracle once their `when` opens.
    assert!(sources("gate", include_str!("../../corpus/resources/gate.contract")).is_empty());
    assert_eq!(
        sources(
            "device-facts",
            include_str!("../../corpus/components/device-facts.contract")
        ),
        ["exactPage", "exactViewport"]
    );
}

/// A native module's read is answered by the runner from the module's
/// substitute: its boot answer is a host fact, the oracle's text names
/// the module's source, and a step that re-asks the app's own source beside
/// it leaves the module's answer where it was.
#[test]
fn a_module_read_is_a_host_fact_and_its_source_a_module() {
    let path = crate::leanrun::project().join("corpus/resources/module.contract");
    let source = std::fs::read_to_string(&path).unwrap();
    let s = script::scripted("module", &source, Some(&path))
        .unwrap()
        .remove(0);
    let plan = compile(&s.case).unwrap();
    let (lines, oracle) = observe::run(
        plan.clone(),
        Oracle::for_case(&plan, &s.case),
        &s.case.events,
    );
    crate::expectations_on(&s, &plan, &lines).unwrap();
    let oracle = oracle.unwrap();
    assert_eq!(oracle.host_sources(), ["geolocationStatus"]);
    let text = oracle.text();
    assert!(text.contains("module \"geolocationStatus\"\n"), "{text}");
    assert!(text.contains("fact \"status\" "), "{text}");
    // The app's own source is the oracle's, asked once per argument.
    assert_eq!(text.matches("answer \"here\"").count(), 2, "{text}");
    assert!(
        !lines.iter().any(|l| l.starts_with(observe::MODULE_MOVED)),
        "{lines:#?}"
    );
}

/// What the runner does itself is outside the semantics: a declared
/// source's request (LLP 1162.001), which the oracle's text names so the
/// semantics calls it unsupported, and a live time's text (LLP 1126 D6),
/// which the observation leaves out.
#[test]
fn a_declared_source_and_a_live_time_are_the_runners_own() {
    let source = r#"type Now = {
  t: number,
}

source current(city: string) -> Now:
  url "https://example.test/now?city={city}"

component App:
  resource now = current("Berlin") as shape Now
  view:
    time datetime=0 format="timer" testId="time"

test "tick":
  clock +1000
"#;
    let s = script::scripted("own", source, None).unwrap().remove(0);
    let plan = compile(&s.case).unwrap();
    let (lines, oracle) = observe::run(
        plan.clone(),
        Oracle::for_case(&plan, &s.case),
        &s.case.events,
    );
    let text = oracle.unwrap().text();
    assert!(text.contains("fetch \"current\"\n"), "{text}");
    assert!(!text.contains("answer \"current\""), "{text}");
    assert!(lines.contains(&"view \"time\" -".to_string()), "{lines:#?}");
}

#[test]
fn scripted_state_bounds_and_membership_check_the_runner_observation() {
    let source = r#"component App
  state n = -2
  state word = "ready"
  view
    text "Bounds"
test "bounds"
  expect state n >= -2
  expect state n <= 2
  expect state n in 0 -2 2
  expect state word in "idle" "ready"
"#;
    let s = script::scripted("bounds", source, None).unwrap().remove(0);
    assert!(s.delivery.stopped.is_none());
    let plan = compile(&s.case).unwrap();
    let (lines, _) = observe::run(
        plan.clone(),
        Oracle::for_case(&plan, &s.case),
        &s.case.events,
    );
    crate::expectations_on(&s, &plan, &lines).unwrap();
    let wrong = script::scripted("bounds", &source.replace("n >= -2", "n >= -1"), None)
        .unwrap()
        .remove(0);
    assert!(crate::expectations_on(&wrong, &plan, &lines)
        .unwrap_err()
        .contains("does not hold"));
}

/// A module read held at boot (its permission still prompt) shows its
/// placeholder, which is no answer: no host fact, so the semantics leaves the
/// read out.
#[test]
fn an_unanswered_module_read_is_no_fact() {
    let path = crate::leanrun::project().join("corpus/resources/module-unanswered.contract");
    let source = std::fs::read_to_string(&path).unwrap();
    let s = script::scripted("unanswered", &source, Some(&path))
        .unwrap()
        .remove(0);
    let plan = compile(&s.case).unwrap();
    let (lines, oracle) = observe::run(
        plan.clone(),
        Oracle::for_case(&plan, &s.case),
        &s.case.events,
    );
    crate::expectations_on(&s, &plan, &lines).unwrap();
    let oracle = oracle.unwrap();
    assert!(oracle.host_sources().is_empty());
    let text = oracle.text();
    assert!(!text.contains("fact \"position\""), "{text}");
    assert!(text.contains("module \"watchPosition\"\n"), "{text}");
}

/// A polled substitute (an accelerometer's samples) moves its read on a clock
/// advance, a commit the trace leaves out: the step carries both notes, and
/// the semantics' observation, which holds the boot answer, differs there.
/// That difference is outside the semantics, not a divergence.
#[test]
fn a_polled_module_answer_that_moves_is_outside() {
    let path = crate::leanrun::project().join("corpus/resources/module.contract");
    let source = "use accelerometer, Accelerometer from \"@fixture/motion\"\n\ncomponent App\n  resource motion = accelerometer() as shape Accelerometer else empty()\n  view\n    text `${motion.sequence}` testId=\"motion\"\n\ntest \"polls\"\n  clock +3000\n";
    let s = script::scripted("polled", source, Some(&path))
        .unwrap()
        .remove(0);
    let plan = compile(&s.case).unwrap();
    let mut oracle = Oracle::for_case(&plan, &s.case);
    oracle.grants = "device.motion".into();
    let (rust, oracle) = observe::run(plan, oracle, &s.case.events);
    assert_eq!(oracle.unwrap().host_sources(), ["accelerometer"]);
    let steps = crate::chunks(&rust);
    let moved = steps[1];
    assert!(
        moved.contains(&observe::OMITTED_COMMIT.to_string()),
        "{rust:#?}"
    );
    assert!(
        moved.iter().any(|l| l.starts_with(observe::MODULE_MOVED)),
        "{rust:#?}"
    );
    // What the semantics prints: the boot answer through the advance.
    let held: Vec<&String> = steps[0]
        .iter()
        .filter(|l| l.starts_with("resource ") || l.starts_with("view "))
        .collect();
    let mut lean: Vec<String> = steps[0].to_vec();
    lean.extend(["== clock +3000".to_string(), "outcome ok".to_string()]);
    lean.extend(held.into_iter().cloned());
    assert_ne!(
        lean[4..],
        moved
            .iter()
            .filter(|l| !l.starts_with('#'))
            .cloned()
            .collect::<Vec<_>>()[..]
    );
    assert!(
        matches!(crate::compare(rust, lean), crate::Verdict::Unsupported(why) if why.starts_with(observe::MODULE_MOVED))
    );
}

fn runner_target(runner: &observe::CoreRunner, test_id: &str) -> exact_core::SlotId {
    runner.target(test_id).unwrap()
}

const REKEYING_TASK: &str = r#"component App
  state n = 0
  action bump
    n = n + 1
  action go
    n = 0
  task spin key=n
    change(bump)
  view
    button "Go" press=go testId="go"
"#;

#[test]
fn the_runner_dispatches_a_press_after_the_due_fire_limit() {
    use exact_plan::EventKind;
    use exact_plan_analysis::TIMER_FIRE_LIMIT;

    let refused = contract::compile(REKEYING_TASK).unwrap_err();
    assert!(refused
        .to_string()
        .contains("can change its own gate or key"));
    let mut plan = contract::compile(&REKEYING_TASK.replace(
        "  task spin key=n\n    change(bump)",
        "  task spin key=0\n    change(bump)\n  task reader key=n\n    change(noop)\n  action noop\n    let unused = 0",
    )).unwrap();
    plan.timers[0].key = plan.timers[1].key;
    plan.timers.truncate(1);
    let oracle = Oracle::new(&plan, 0);
    let mut runner = observe::boot(plan, oracle).unwrap();
    let view = runner_target(&runner, "go");
    let mut step = runner.dispatch_at(view, EventKind::Press, None, 0.0);
    let mut commits = step.receipts;
    for _ in 0..TIMER_FIRE_LIMIT {
        if !step.needs_apply {
            break;
        }
        step = runner.advance_timed(0.0);
        commits += step.receipts;
    }
    assert!(
        !step.needs_apply
            && matches!(
                step.error,
                Some(observe::ObserveError::TimerFireLimit { .. })
            )
            && runner.slot("n") == Some(&exact_plan::Value::Number(0.0)),
        "press still held or limit not reported after {commits} receipts: {:?}, n={:?}",
        step.error,
        runner.slot("n")
    );
}

const DUE_RECEIPTS: &str = r#"component App
  state count = 0
  state ready = false
  state seen = true
  state onTime = false
  action bump
    count = count + 1
  action refuse
    count = count / 0
  action finish
    ready = true
  action go
    seen = ready
    onTime = performanceNow() == 4097
  task ticks mount
    every(1, bump)
  task first mount
    after(1, refuse)
  task second mount
    after(4095, refuse)
  task final mount
    after(4097, finish)
  view
    button "Go" press=go testId="go"
"#;

#[test]
#[ignore = "needs Lean (semantics/README.md)"]
fn a_held_press_counts_due_receipts_across_refusals() {
    use exact_plan::{EventKind, Value};
    use exact_plan_analysis::TIMER_FIRE_LIMIT;

    let plan = contract::compile(DUE_RECEIPTS).unwrap();
    let oracle = Oracle::new(&plan, 0);
    let mut runner = observe::boot(plan, oracle).unwrap();
    let view = runner_target(&runner, "go");
    let (step, trace) =
        runner.trace_commits(|r| r.dispatch_at(view, EventKind::Press, None, 4097.0));
    assert!(
        matches!(step.error, Some(observe::ObserveError::TimerFireLimit { limit }) if limit == TIMER_FIRE_LIMIT)
            && !step.needs_apply,
        "{step:?}"
    );
    assert_eq!(step.receipts, TIMER_FIRE_LIMIT + 1);
    assert_eq!(runner.slot("count"), Some(&Value::Number(4096.0)));
    assert_eq!(runner.slot("seen"), Some(&Value::Bool(false)));
    assert_eq!(runner.slot("onTime"), Some(&Value::Bool(true)));
    assert_eq!(runner.timer_due_ms(), Some(4097.0));
    let trace: Vec<_> = trace
        .iter()
        .filter(|line| line.starts_with("ran "))
        .collect();
    assert_eq!(trace[0], "ran task bump ok");
    assert_eq!(trace[1], "ran task refuse refused");
    assert!(trace[2..TIMER_FIRE_LIMIT]
        .iter()
        .all(|line| *line == "ran task bump ok"));
    assert_eq!(trace[TIMER_FIRE_LIMIT], "ran task refuse refused");
    assert_eq!(trace[TIMER_FIRE_LIMIT + 1], "ran task bump ok");
    assert_eq!(trace[TIMER_FIRE_LIMIT + 2], "ran handler go ok");

    crate::leanrun::build().unwrap();
    let program = contract::lean::lean(DUE_RECEIPTS, "app").unwrap();
    let module = format!(
        r#"import Contract.Observe
open Contract
{program}
def main : IO Unit := do
  let (c, _) := boot app {{}}
  let c := {{ c with now := 4097 }}
  let (stepped, trace) := Observe.dispatchAtTrace app {{}} c "go" "press" none
  let plain := Observe.dispatchAt app {{}} c "go" "press" none
  for line in Observe.lines app "press" stepped.1 stepped.2 0 trace do IO.println line
  IO.println (Observe.outcome plain.2)
  IO.println ("plain seen " ++ Observe.value ((lookup "seen" plain.1.slots).getD .unit))
"#
    );
    let lines =
        crate::leanrun::run_module_uncached(&module, &crate::work_dir(), "held-press-receipts")
            .unwrap();
    let lean_trace: Vec<_> = lines
        .iter()
        .filter(|line| line.starts_with("ran "))
        .collect();
    assert_eq!(lean_trace.len(), trace.len());
    assert_eq!(lean_trace, trace);
    assert!(lines.iter().any(|line| line == "slot seen false"));
    assert!(lines.iter().any(|line| line == "slot onTime true"));
    assert!(lines
        .iter()
        .any(|line| line == "# refused: too many timer fires"));
    assert_eq!(
        lines
            .iter()
            .filter(|line| *line == "outcome refused")
            .count(),
        2
    );
    assert_eq!(lines.last().map(String::as_str), Some("plain seen false"));
}

const REARMING_REPLIES: &str = r#"component App
  state seen = false
  mutation first as shape bool then again
  mutation second as shape bool then back
  action start
    send first = reply(true)
  action again
    send second = reply(true)
  action back
    send first = reply(true)
  action go
    seen = true
  task start key=0
    change(start)
  view
    button "Go" press=go testId="go"
"#;

// Lean dispatches before prepare after 4,097 refusals, so the press sees false.
// The held-allowance change's parent also dispatched early, after 4,096 attempts.
#[test]
#[ignore = "awaited: Lean runs the work still due after the refusal batch before the press"]
fn a_press_waits_for_due_work_after_a_batch_of_refusals() {
    use exact_plan::{EventKind, Value};

    let source = r#"component App
  state count = 0
  state ready = false
  state seen = false
  state hits = 0
  action refuse
    count = count / 0
  action prepare
    ready = true
  action go
    seen = ready
    hits = hits + 1
  task first mount
    every(1, refuse)
  task second mount
    after(4097, prepare)
  view
    button "Go" press=go testId="go"
"#;
    let plan = contract::compile(source).unwrap();
    let oracle = Oracle::new(&plan, 0);
    let mut runner = observe::boot(plan, oracle).unwrap();
    let view = runner_target(&runner, "go");
    let (first, trace) =
        runner.trace_commits(|r| r.dispatch_at(view, EventKind::Press, None, 4097.));
    assert!(
        first.error.is_some()
            && !matches!(
                first.error,
                Some(observe::ObserveError::TimerFireLimit { .. })
            )
    );
    assert_eq!(first.receipts, 0);
    let refused = trace
        .iter()
        .filter(|line| line.starts_with("ran "))
        .collect::<Vec<_>>();
    assert_eq!(refused.len(), 4097);
    assert!(refused
        .iter()
        .all(|line| line.as_str() == "ran task refuse refused"));
    assert_eq!(runner.slot("ready"), Some(&Value::Bool(false)));
    assert_eq!(runner.slot("hits"), Some(&Value::Number(0.)));
    assert_eq!(runner.timer_due_ms(), Some(4097.));
    let (last, trace) = runner.trace_commits(|r| r.advance_timed(4097.));
    assert!(last.error.is_none(), "{last:?}");
    assert_eq!(last.receipts, 2);
    let ran = trace
        .iter()
        .filter(|line| line.starts_with("ran "))
        .map(String::as_str)
        .collect::<Vec<_>>();
    assert_eq!(ran, ["ran task prepare ok", "ran handler go ok"]);
    assert_eq!(runner.slot("ready"), Some(&Value::Bool(true)));
    assert_eq!(runner.slot("seen"), Some(&Value::Bool(true)));
    assert_eq!(runner.slot("hits"), Some(&Value::Number(1.)));

    crate::leanrun::build_targets(&["Contract.Observe"]).unwrap();
    let program = contract::lean::lean(source, "app").unwrap();
    let module = format!(
        r#"import Contract.Observe
open Contract
set_option maxRecDepth 100000
set_option maxHeartbeats 0
{program}
def main : IO Unit := do
  let (c, _) := boot app {{}}
  let ((stepped, _), trace) := Observe.dispatchAtTrace app {{}} {{ c with now := 4097 }} "go" "press" none
  let refused := trace.filter (fun r => r.kind == "task" && r.action == "refuse" && !r.committed)
  IO.println s!"refused {{refused.length}}"
  for r in trace.filter Observe.Ran.committed do IO.println r.line
  IO.println ("seen " ++ Observe.value ((lookup "seen" stepped.slots).getD .unit))
"#
    );
    let lines =
        crate::leanrun::run_module_uncached(&module, &crate::work_dir(), "press-after-refusals")
            .unwrap();
    assert_eq!(
        lines,
        [
            format!("refused {}", refused.len()).as_str(),
            ran[0],
            ran[1],
            "seen true"
        ],
        "Lean must run the same due work before dispatching the press"
    );
}

#[test]
fn the_runner_releases_a_press_behind_rearming_replies() {
    use exact_plan::EventKind;
    use exact_plan_analysis::TIMER_FIRE_LIMIT;

    let plan = contract::compile(REARMING_REPLIES).unwrap();
    let oracle = Oracle::new(&plan, 0);
    let mut runner = observe::boot(plan, oracle).unwrap();
    let view = runner_target(&runner, "go");
    let first = runner.dispatch_at(view, EventKind::Press, None, 0.0);
    assert!(first.needs_apply && first.error.is_none(), "{first:?}");
    let last = runner.advance_timed(0.0);
    assert!(
        matches!(
            last.error,
            Some(observe::ObserveError::TimerFireLimit { .. })
        ),
        "{last:?}"
    );
    assert_eq!(last.receipts, TIMER_FIRE_LIMIT);
    assert_eq!(runner.slot("seen"), Some(&exact_plan::Value::Bool(true)));
}

#[test]
fn a_resumed_press_leaves_its_new_continuation_for_landing() {
    let plan = contract::compile(
        r#"component App
  state done = false
  mutation result as shape bool then landed
  action noop
    done = done
  action go
    send result = save(true)
  action landed
    done = true
  task start key=0
    change(noop)
  view
    button "Go" press=go testId="go"
"#,
    )
    .unwrap();
    let oracle = Oracle::new(&plan, 0);
    let (mut driver, _) = observe::Driver::new(plan, oracle);
    let press = driver.step(&script::Event::Tap("go".into()));
    assert!(press.iter().any(|line| line == "ran handler go ok"));
    assert!(
        press.iter().any(|line| line == "slot done false"),
        "{press:?}"
    );
    let land = driver.step(&script::Event::Land);
    assert!(land.iter().any(|line| line == "slot done true"), "{land:?}");
}

#[test]
fn a_reply_cycle_reports_its_limit_and_dispatches_the_press() {
    use exact_plan_analysis::TIMER_FIRE_LIMIT;

    let plan = contract::compile(REARMING_REPLIES).unwrap();
    let oracle = Oracle::new(&plan, 0);
    let (mut driver, _) = observe::Driver::new(plan, oracle);
    let step = driver.step(&script::Event::Tap("go".into()));
    assert!(step.iter().any(|line| line == "outcome refused"));
    assert!(step.iter().any(|line| line.starts_with("# TimerFireLimit")));
    assert_eq!(
        step.iter()
            .filter(|line| line.starts_with("ran then "))
            .count(),
        TIMER_FIRE_LIMIT - 1,
    );
    assert!(step.iter().any(|line| line == "ran handler go ok"));
    assert!(step.iter().any(|line| line == "slot seen true"));
    assert!(driver.live());
}

#[test]
#[ignore = "needs Lean (semantics/README.md)"]
fn a_removed_site_stays_dead_even_when_recreated_before_the_press() {
    let source = r#"component App
  state shown = true
  state hits = 0
  action hide
    shown = false
  action show
    shown = true
  action press
    hits = hits + 1
  task first mount
    after(1, hide)
  task second mount
    after(2, show)
  view
    column
      if shown
        button "Tap" press=press testId="old"
"#;
    let plan = contract::compile(source).unwrap();
    let oracle = Oracle::new(&plan, 0);
    let mut runner = observe::boot(plan, oracle).unwrap();
    let view = runner_target(&runner, "old");
    let stepped = runner.dispatch_at(view, exact_plan::EventKind::Press, None, 2.0);
    assert!(
        matches!(stepped.error, Some(observe::ObserveError::UnknownView(id)) if id == view.slot)
    );
    assert_ne!(runner_target(&runner, "old"), view);
    assert_eq!(runner.slot("hits"), Some(&exact_plan::Value::Number(0.0)));

    crate::leanrun::build_targets(&["Contract.CompSem"]).unwrap();
    let flat = contract::lean::lean(source, "flat").unwrap();
    let component = contract::lean::lean_components(source, "componentApp").unwrap();
    let module = format!(
        r#"import Contract.CompSem
open Contract
{flat}
{component}
def main : IO Unit := do
  let (c, _) := boot flat {{}}
  let (c, out) := Observe.dispatchAt flat {{}} {{ c with now := 2 }} "old" "press" none
  IO.println (Observe.outcome out)
  IO.println ("hits " ++ Observe.value ((lookup "hits" c.slots).getD .unit))
  let (c, _) := CompSem.cboot componentApp {{}}
  let (c, out) := CompSem.cdispatchAt componentApp {{}} {{ c with now := 2 }} "old" "press" none
  IO.println (Observe.outcome out)
  IO.println ("hits " ++ Observe.value ((lookup "hits" c.slots).getD .unit))
"#
    );
    let lines =
        crate::leanrun::run_module_uncached(&module, &crate::work_dir(), "held-press-remount")
            .unwrap();
    let announcements: Vec<_> = lines.iter().filter(|line| !line.starts_with('#')).collect();
    assert_eq!(
        announcements,
        [
            "outcome refused",
            "hits n0000000000000000",
            "outcome refused",
            "hits n0000000000000000"
        ]
    );
}

#[test]
fn state_literals_match_the_observed_list_and_option_shape() {
    let source = r#"component App:
  state ids = ["a", "b"]
  state count: number? = some(-2)
  state plain = -2
  view:
    text "Test"
test "values":
  expect state ids == ["a", "b"]
  expect state count in none some(-2)
  expect state count in some(1) -2
  expect state count >= -2
  expect state count == -2
"#;
    for (expect, passes) in [
        ("", true),
        ("  expect state plain == some(-2)\n", false),
        ("  expect state ids == [\"b\", \"a\"]\n", false),
        ("  expect state count == some(2)\n", false),
    ] {
        let app = format!("{source}{expect}");
        let test = script::scripted("literals", &app, None).unwrap().remove(0);
        assert!(
            test.delivery.stopped.is_none(),
            "{:?}",
            test.delivery.stopped
        );
        assert_eq!(crate::expectations(&test).is_ok(), passes, "{expect}");
    }
}
