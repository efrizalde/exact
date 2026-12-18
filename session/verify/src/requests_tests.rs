use super::*;
use crate::{child::Journal, replay, urls::Projection, Options};
use exact_core_engine::{Compiled, CoreEngine};
use exact_engine_api::Reply;
use std::time::Instant;

fn failure_law(seed: Option<Seed>) -> Result<(), String> {
    let mut errors = vec![];
    for requests in [1, 8] {
        let dir = replay::Dir(replay::fresh()?);
        let app = dir.0.join("app.contract");
        let mut text = String::from("type Item = {\n  title: string,\n}\n\nsource load(id: string) -> Item:\n  url \"https://fixture.example/{id}\"\n\ncomponent Requests:\n");
        for n in 0..requests {
            text += &format!("  resource item{n} = load(\"{n}\") as shape Item else empty()\n");
        }
        text += "  view:\n    column:\n";
        for n in 0..requests {
            text += &format!("      text `${{failed(item{n})}}`\n");
        }
        std::fs::write(&app, text).map_err(|e| e.to_string())?;
        let compiled = Compiled::new(&app)?;
        let plan = compiled.plan();
        let projection = Projection::new(plan)?;
        let journal = Journal::default();
        let context = walk::Context::new("", &journal, &projection, plan);
        let opts = Options { depth: 0, budget: 1, seed, ..Options::default() };
        let make = || CoreEngine::compiled(&compiled, crate::SESSION);
        let start = Instant::now();
        let walk = walk::walk(&make, &mut World::new(None), &["/".into()], &context, &opts)?;
        let w = &walk.requests;
        let actual = (w.requests, w.forks, w.replayed_inputs, w.outcomes);
        let bound = 5 * requests;
        let expected = (requests, bound, bound, bound);
        println!(
            "HTTP releases, forks, replayed inputs and deliveries {actual:?}, {:?} elapsed",
            start.elapsed()
        );
        if actual != expected || !w.candidates.is_empty() || w.gap.is_some() {
            errors.push(format!("expected {expected:?}, counted {actual:?}"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

#[test]
fn failure_work_is_bounded_by_releases_and_the_length_of_their_paths() {
    failure_law(None).unwrap();
}

#[test]
fn seeded_extra_failure_is_refused_at_both_sizes() {
    assert_eq!(
        failure_law(Some(Seed::RequestExtraFailure)).unwrap_err(),
        "expected (1, 5, 5, 5), counted (1, 6, 6, 6); expected (8, 40, 40, 40), counted (8, 48, 48, 48)"
    );
}

// For N independent calls from one open: 3N probe forks, 3N opens and 3N
// injected deliveries. The first batch is held, so there are no carrier
// deliveries in these replays, irrespective of the size of that batch.
fn app_failure_law(seed: Option<Seed>, dependent: bool) -> Result<(), String> {
    let mut errors = vec![];
    for calls in [1, 8] {
        let dir = replay::Dir(replay::fresh()?);
        let app = dir.0.join("app.contract");
        let mut text = String::from("type Item = {\n  title: string,\n}\n\ncomponent Calls:\n");
        for n in 0..calls {
            if dependent {
                text += &format!("  resource first{n} = load(\"{n}\") as shape Item else empty(title=\"Pending\")\n");
                text += &format!(
                    "  resource item{n} = load(first{n}.title) as shape Item else empty()\n"
                );
            } else {
                text += &format!("  resource item{n} = load(\"{n}\") as shape Item else empty()\n");
            }
        }
        text += "  view:\n    column:\n";
        for n in 0..calls {
            if dependent {
                text += &format!("      text `${{failed(first{n})}}`\n");
            }
            text += &format!("      text `${{failed(item{n})}}`\n");
        }
        std::fs::write(&app, text).map_err(|e| e.to_string())?;
        let compiled = Compiled::new(&app)?;
        let plan = compiled.plan();
        let projection = Projection::new(plan)?;
        let journal = Journal::default();
        let ctx = walk::Context::new("", &journal, &projection, plan);
        let opts = Options { depth: 0, budget: 1, seed, ..Options::default() };
        let make = || CoreEngine::compiled(&compiled, crate::SESSION);
        let answer = |_: &str, _: &[u8]| {
            Reply::Called(Ok(
                exact_plan::Value::record(vec![exact_plan::Value::from("Loaded")]).to_bytes()
            ))
        };
        let start = Instant::now();
        let walked =
            walk::walk(&make, &mut World::new(Some(Box::new(answer))), &["/".into()], &ctx, &opts)?;
        let checks = &walked.requests;
        let claim = checks.claim(
            &walked,
            &|_, _| Err("the passing fixture needs no replay".into()),
            TestApp::new(&dir.0, &exact_session::built_carrier()),
            &ctx,
            true,
        );
        // Each dependent pair releases two calls on open and one after the first answer.
        // Reaching that final release in a probe processes the initial batch of 2N replies.
        let (releases, carrier) =
            if dependent { (3 * calls, 6 * calls * calls) } else { (calls, 0) };
        let bound = 3 * releases;
        let expected = format!(
            "{bound} app-call failure outcomes delivered for {releases} live app-call releases"
        );
        let actual = (checks.app.work, checks.app.outcomes);
        let counts = ((bound, bound, carrier), bound);
        println!(
            "{releases} releases: {actual:?} (forks, opens, carrier deliveries; failures), {:?}",
            start.elapsed()
        );
        if claim.verdict() != "held" || !claim.to_string().contains(&expected) || actual != counts {
            errors.push(format!("expected {counts:?}; counted {actual:?}; {claim}"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

#[test]
fn app_call_failure_work_is_bounded_by_releases() {
    app_failure_law(None, false).unwrap();
    app_failure_law(None, true).unwrap();
}

#[test]
fn seeded_an_extra_app_call_failure_is_refused() {
    let why = app_failure_law(Some(Seed::CallExtraFailure), false).unwrap_err();
    assert!(why.contains("expected ((3, 3, 0), 3); counted ((4, 4, 0), 4)"), "{why}");
    assert!(why.contains("expected ((24, 24, 0), 24); counted ((32, 32, 0), 32)"), "{why}");
    println!("{why}");
}

#[test]
fn seeded_skipping_live_calls_cancelled_by_later_replies_is_refused() {
    let why = app_failure_law(Some(Seed::CallSkipsLaterCancelled), true).unwrap_err();
    assert!(why.contains("expected ((9, 9, 6), 9); counted ((6, 6, 6), 6)"), "{why}");
    assert!(why.contains("expected ((72, 72, 384), 72); counted ((48, 48, 384), 48)"), "{why}");
    println!("{why}");
}

// At most one prefix replay per admitted failure candidate, followed by
// at most one fresh test replay if that prefix reaches the expected state.
fn witness_work(seed: Option<Seed>) -> Result<(), String> {
    let mut errors = vec![];
    for releases in [1, 8] {
        let dir = replay::Dir(replay::fresh()?);
        let app = dir.0.join("app.contract");
        let mut text = String::from("type Item = {\n  title: string,\n}\n\nsource load(id: string) -> Item:\n  url \"https://fixture.example/{id}\"\n\ncomponent Requests:\n");
        for n in 0..releases {
            text += &format!("  resource item{n} = load(\"{n}\") as shape Item else empty()\n");
        }
        text += "  view:\n    column:\n";
        for n in 0..releases {
            text += &format!(
                "      if item{n}.title == \"Loaded\":\n        if failed(item{n}):\n          text \"Failed\" testId=\"failure{n}\"\n"
            );
        }
        std::fs::write(&app, text).map_err(|e| e.to_string())?;
        let compiled = Compiled::new(&app)?;
        let plan = compiled.plan();
        let projection = Projection::new(plan)?;
        let journal = Journal::default();
        let ctx = walk::Context::new("", &journal, &projection, plan);
        let options = Options { depth: 0, budget: 1, seed, ..Options::default() };
        let make = || CoreEngine::compiled(&compiled, crate::SESSION);
        let timer = Instant::now();
        let walked = walk::walk(&make, &mut World::new(None), &["/".into()], &ctx, &options)?;
        let checks = &walked.requests;
        let attempts = std::cell::Cell::new(0);
        let prefix = |_: &[walk::Input], _: bool| {
            attempts.set(attempts.get() + 1);
            Err("the fixture refuses the prefix replay".into())
        };
        let claim = checks.claim(
            &walked,
            &prefix,
            TestApp::new(&dir.0, &exact_session::built_carrier()),
            &ctx,
            false,
        );
        let actual = (checks.outcomes, checks.candidates.len() as u64, attempts.get());
        let expected = (5 * releases, 5 * releases, 5 * releases);
        println!(
            "{releases} releases: {actual:?} (deliveries, candidates, prefix replays), {:?}",
            timer.elapsed()
        );
        if actual != expected
            || claim.verdict() != "unknown"
            || !claim.to_string().contains("fixture refuses the prefix replay")
        {
            errors.push(format!("expected {expected:?}; counted {actual:?}; {claim}"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

#[test]
fn failure_witness_work_is_bounded_by_candidates() {
    witness_work(None).unwrap();
}

#[test]
fn seeded_a_second_replay_of_the_same_failure_witness_is_refused() {
    let why = witness_work(Some(Seed::RequestExtraWitness)).unwrap_err();
    assert!(why.contains("expected (5, 5, 5); counted (5, 5, 10)"), "{why}");
    assert!(why.contains("expected (40, 40, 40); counted (40, 40, 80)"), "{why}");
    println!("{why}");
}

#[test]
fn a_spent_commit_refusal_completes_the_http_probes() {
    let dir = replay::Dir(replay::fresh().unwrap());
    let app = dir.0.join("app.contract");
    std::fs::write(&app, include_str!("../../tests/refused-reply.contract")).unwrap();
    let compiled = Compiled::new(&app).unwrap();
    let plan = compiled.plan();
    let projection = Projection::new(plan).unwrap();
    let journal = Journal::default();
    let ctx = walk::Context::new("", &journal, &projection, plan);
    let options = Options { depth: 1, budget: 1, ..Options::default() };
    let make = || CoreEngine::compiled(&compiled, crate::SESSION);
    let walked = walk::walk(&make, &mut World::new(None), &["/".into()], &ctx, &options).unwrap();
    let results = walked.results.claim(
        &walked.walked,
        TestApp::new(&dir.0, &exact_session::built_carrier()),
        &ctx,
        false,
    );
    assert_eq!(
        (walked.requests.outcomes, walked.requests.gap.is_none(), results.verdict()),
        (5, true, "held"),
        "failure gap {:?}; result probe {results}",
        walked.requests.gap
    );
}

#[test]
fn a_spent_commit_refusal_completes_the_app_call_probes() {
    let dir = replay::Dir(replay::fresh().unwrap());
    let app = dir.0.join("app.contract");
    let source = include_str!("../../tests/refused-reply.contract");
    let fetch = "source load() -> Item:\n  url \"https://fixture.example/item\"\n\n";
    assert_eq!(source.matches(fetch).count(), 1);
    let source = source.replacen(fetch, "", 1);
    std::fs::write(&app, source).unwrap();
    let compiled = Compiled::new(&app).unwrap();
    let plan = compiled.plan();
    let projection = Projection::new(plan).unwrap();
    let journal = Journal::default();
    let ctx = walk::Context::new("", &journal, &projection, plan);
    let options = Options { depth: 1, budget: 1, ..Options::default() };
    let make = || CoreEngine::compiled(&compiled, crate::SESSION);
    let answer = |_: &str, _: &[u8]| {
        Reply::Called(Ok(
            exact_plan::Value::record(vec![exact_plan::Value::from("Loaded")]).to_bytes()
        ))
    };
    let walked =
        walk::walk(&make, &mut World::new(Some(Box::new(answer))), &["/".into()], &ctx, &options)
            .unwrap();
    let requests = &walked.requests.app;
    let results = &walked.results.app;
    assert_eq!(
        (requests.outcomes, requests.gap.is_none(), results.gap.is_none()),
        (3, true, true),
        "failure gap {:?}; ordering gap {:?}",
        requests.gap,
        results.gap
    );
    assert!(results.coverage().starts_with("1 app-call schedules, 1 late, 1 duplicate"));
    assert!(results.violation.is_none(), "{:?}", results.violation);
}

#[test]
fn a_tail_failure_guard_names_its_witness() {
    use crate::failure_view::{witness, Target};
    let source = r#"component App:
  resource feed = read(cursor)
    pages cursor: string
    next page => some(page)
    limit 3
    as shape string
  view:
    column:
      if pendingMore(feed):
        text "Loading" testId="waiting"
      if failedMore(feed):
        text "Try again" testId="tail"
"#;
    let plan = contract::compile(source).unwrap();
    let head = Target::of(&plan, "feed").unwrap();
    let tail = Target::Tail(0);
    assert_eq!(witness(&plan, head), None);
    assert_eq!(witness(&plan, tail).as_deref(), Some("tail"));
    let head_only = source.replace("failedMore", "failed").replace("tail", "head");
    let plan = contract::compile(&head_only).unwrap();
    assert_eq!(witness(&plan, head).as_deref(), Some("head"));
    assert_eq!(witness(&plan, tail), None);
}

#[test]
fn a_shared_failure_view_reads_the_callers_guard_and_names_its_own_id() {
    let dir = replay::Dir(replay::fresh().unwrap());
    let app = dir.0.join("app.contract");
    std::fs::write(
        &app,
        r#"type Item = {
  title: string,
}
source load(id: string) -> Item:
  url "https://fixture.example/{id}"
component App:
  resource item = load("a") as shape Item else empty()
  view:
    column:
      Badge(id="normal")
      if failed(item):
        column:
          Badge(id="failure")
component Badge:
  props:
    id: string
  view:
    text id testId=id
"#,
    )
    .unwrap();
    let compiled = Compiled::new(&app).unwrap();
    let plan = compiled.plan();
    assert_eq!(plan.component_uses.len(), 2);
    let target = crate::failure_view::Target::of(plan, "item").unwrap();
    let mut engine = CoreEngine::compiled(&compiled, crate::SESSION).unwrap();
    engine.open("/").unwrap();
    let schema = crate::key::Schema::of(plan);
    let work = engine.take_work().pop().unwrap();
    assert!(!crate::failure_view::failure_read(&mut engine, target, schema).unwrap());
    assert_eq!(
        engine.deliver(
            &work.capability,
            Reply::Failed {
                kind: exact_engine_api::FailureKind::Network,
                message: "fixture offline".into()
            }
        ),
        exact_engine_api::Verdict::Accepted
    );
    assert!(crate::failure_view::failure_read(&mut engine, target, schema).unwrap());
    assert_eq!(crate::failure_view::witness(plan, target).as_deref(), Some("failure"));
}

#[test]
fn a_shared_failure_view_resolves_its_guard_through_the_call_argument() {
    let dir = replay::Dir(replay::fresh().unwrap());
    let app = dir.0.join("app.contract");
    let source = r#"type Item = {
  title: string,
}
source load(id: string) -> Item:
  url "https://fixture.example/{id}"
component App:
  resource item = load("a") as shape Item else empty()
  view:
    column:
      Badge(id="normal", show=true)
      Badge(id="failure", show=failed(item))
component Badge:
  props:
    id: string
    show: bool
  view:
    column:
      GUARD
"#;
    for guard in [
        "if show:\n        text id testId=id",
        concat!(
            "match some(show):\n",
            "        case some(flag):\n",
            "          if flag:\n",
            "            text id testId=id\n",
            "        case none:\n",
            "          text \"No flag\"",
        ),
    ] {
        std::fs::write(&app, source.replace("GUARD", guard)).unwrap();
        let compiled = Compiled::new(&app).unwrap();
        let plan = compiled.plan();
        assert_eq!(plan.component_uses.len(), 2);
        let target = crate::failure_view::Target::of(plan, "item").unwrap();
        let mut engine = CoreEngine::compiled(&compiled, crate::SESSION).unwrap();
        engine.open("/").unwrap();
        let schema = crate::key::Schema::of(plan);
        let work = engine.take_work().pop().unwrap();
        assert!(!crate::failure_view::failure_read(&mut engine, target, schema).unwrap());
        assert_eq!(
            engine.deliver(
                &work.capability,
                Reply::Failed {
                    kind: exact_engine_api::FailureKind::Network,
                    message: "fixture offline".into()
                }
            ),
            exact_engine_api::Verdict::Accepted
        );
        assert!(crate::failure_view::failure_read(&mut engine, target, schema).unwrap());
        assert_eq!(
            crate::failure_view::witness(plan, target).as_deref(),
            Some("failure"),
            "{guard}"
        );
    }
}

#[test]
fn complete_failure_reproduction_and_program_expansion_omit_caller_records() {
    use exact_session::api::{Answer, Op};
    use exact_session::client::Client;
    use exact_session::test_driver::CompileMode;

    for count in [50, 400] {
        let dir = replay::Dir(replay::fresh().unwrap());
        let entry = dir.0.join("app.contract");
        let mut source = String::from(
            r#"type Item = {
  title: string,
}
source load() -> Item:
  url "https://fixture.example/"
component App:
  resource item = load() as shape Item else empty()
  view:
    column:
      if item.title == "Loaded":
        if failed(item):
          text "Failed" testId="failure"
"#,
        );
        for id in 0..count {
            source += &format!("      Badge(id=\"badge-{id}\")\n");
        }
        source += "component Badge:\n  props:\n    id: string\n  view:\n    text id testId=id\n";
        std::fs::write(&entry, source).unwrap();
        let start = Instant::now();
        let (_, expanded) = crate::verification_program(&dir.0).unwrap();
        let (_, development) = contract::load_program(&entry).unwrap();
        assert_eq!(expanded.instances.len(), count + 1);
        assert_eq!(expanded.root, development.root);
        for (verified, authored) in expanded.instances.iter().zip(development.instances.iter()) {
            assert_eq!(verified.component, authored.component);
            assert_eq!(verified.parent, authored.parent);
        }
        assert_eq!(development.instances.iter().filter(|i| i.span.is_some()).count(), count);
        let expanded_callers = expanded.instances.iter().filter(|i| i.span.is_some()).count();
        assert_eq!(expanded_callers, 0, "verification program expansions omit caller spans");

        let compiled = Compiled::for_verification(&entry).unwrap();
        let plan = compiled.plan();
        assert_eq!(plan.component_uses.len(), count);
        let projection = Projection::new(plan).unwrap();
        let journal = Journal::default();
        let context = walk::Context::new("", &journal, &projection, plan);
        let options = Options { depth: 0, budget: 1, ..Options::default() };
        let make = || CoreEngine::compiled(&compiled, crate::SESSION);
        let walked =
            walk::walk(&make, &mut World::new(None), &["/".into()], &context, &options).unwrap();
        assert_eq!(walked.requests.candidates.len(), 5);
        let candidate = &walked.requests.candidates[0];
        let counts = std::cell::RefCell::new(Vec::new());
        let read = |client: &Client| {
            let mut callers = 0;
            let mut declaration = None;
            for id in 0..count {
                let Answer::PublishedSite(Ok((file, site, _))) = client
                    .call(Op::PublishedSite(format!("badge-{id}")))
                    .map_err(|error| error.message)?
                else {
                    return Err(format!("badge-{id} has no declaration"));
                };
                assert_eq!(file, "app.contract");
                assert_eq!(*declaration.get_or_insert(site.source.clone()), site.source);
                callers += usize::from(site.instance.is_some());
            }
            counts.borrow_mut().push(callers);
            Ok(())
        };
        let carrier = exact_session::built_carrier();
        let app = TestApp::new(&dir.0, &carrier);
        for (seeded, expected) in [(false, [0, 0]), (true, [count, 0])] {
            counts.borrow_mut().clear();
            let base = |path: &[walk::Input], panics| {
                if seeded {
                    replay::replay_observed(
                        app,
                        (path, panics),
                        ("", &journal),
                        (None, CompileMode::Development),
                        read,
                    )
                } else {
                    replay::replay(app, (path, panics), ("", &journal), None, read)
                }
            };
            let replayed =
                candidate.reproduce_observed(&base, app, &context, candidate.kind, read).unwrap();
            assert!(serde_json::to_value(replayed).unwrap()["test_contract"]
                .as_str()
                .unwrap()
                .contains("expect tree has"));
            let actual = counts.borrow();
            assert_eq!(actual.as_slice(), expected);
            let accepted = expanded_callers + actual.iter().sum::<usize>() == 0;
            assert_eq!(accepted, !seeded);
            println!("{count} uses: {expanded_callers} expansion, {} base and {} witness caller records in {:?}",
                actual[0], actual[1], start.elapsed());
        }
    }
}

#[test]
fn verify_refuses_an_origin_collection_app_naming_the_tests_that_reach_its_writer() {
    let dir = replay::Dir(replay::fresh().unwrap());
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/origin-notes");
    for name in ["app.contract", "app.json"] {
        std::fs::copy(fixture.join(name), dir.0.join(name)).unwrap();
    }
    let refused = crate::verify(&dir.0, &Options::default(), exact_session::built_carrier(), None);
    let Err(crate::Refusal::NoApp(message)) = refused else {
        panic!("an origin collection app is refused before the walk");
    };
    assert!(message.contains("lower-collection-port"), "{message}");
    assert!(message.contains("exact test"), "{message}");
    assert!(!dir.0.join(".exact/data").exists());
}
