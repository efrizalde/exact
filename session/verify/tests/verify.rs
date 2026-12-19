//! Acceptance for the hostless `exact verify` (LLP 1172.025 A8; LLP 1172.024 V4, V13): a
//! receipt states every fact once, each claim's evidence is no stronger than its walk, and a
//! false claim's counterexample is replayed by a fresh session to the walk's state. Each
//! check is a function; a `seeded_` test runs it on a seeded piece and must see it refuse.
use exact_engine_api::Engine;
use exact_session_verify::api::{
    CoverageOutcome, Evidence, ExecutionOutcome, Fact, Merge, Outcome, Receipt, Walked,
};
use exact_session_verify::{verify, Answers, Options, Seed};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn tree() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/apps").join(name)
}

fn receipt(app: &Path, options: &Options) -> Receipt {
    verify(app, options, exact_session::built_carrier(), None).expect("verify answers")
}

fn seeded(seed: Seed) -> Options {
    Options { seed: Some(seed), ..Options::default() }
}

fn walk(r: &Receipt, fact: Fact) -> Result<&Walked, String> {
    let evidence = match r.claim(fact).outcome() {
        Outcome::Held { evidence } | Outcome::False { evidence, .. } => evidence,
        Outcome::Unknown { obligation } => {
            return Err(format!("{fact:?} is unknown: {obligation}"))
        }
    };
    match evidence {
        Evidence::Exhaustive(w) | Evidence::Tested(w) => Ok(w),
        other => Err(format!("{fact:?} rests on {}", other.kind())),
    }
}

/// A claim's verdict, and its counterexample's inputs and checkpoint when it has one.
fn said(r: &Receipt, fact: Fact) -> (String, Vec<String>, String) {
    let claim = serde_json::to_value(r.claim(fact)).unwrap();
    let c = &claim["counterexample"];
    let inputs = c["inputs"]
        .as_array()
        .map_or(vec![], |i| i.iter().map(|s| s.as_str().unwrap().to_string()).collect());
    let checkpoint = c["checkpoint"].as_str().unwrap_or_default().to_string();
    (claim["verdict"].as_str().unwrap().to_string(), inputs, checkpoint)
}

/// Every fact once, in V4's order, with hostless scope.
fn states_every_fact(r: &Receipt) -> Result<(), String> {
    let facts: Vec<Fact> = r.claims().iter().map(|c| c.fact()).collect();
    if facts != Fact::ALL {
        return Err(format!("the receipt states {facts:?}"));
    }
    let scope = serde_json::to_value(r).unwrap()["scope"].clone();
    match r.verdict().contains("(hostless)") && scope == "hostless" {
        true => Ok(()),
        false => Err(format!("the receipt does not say hostless: {} ({scope})", r.verdict())),
    }
}

/// A walk that visited its whole budget was cut, and says tested, never exhaustive.
fn cut_walk_says_tested(r: &Receipt, budget: u64) -> Result<(), String> {
    {
        let fact = Fact::Controls;
        let kind = match r.claim(fact).outcome() {
            Outcome::Held { evidence } | Outcome::False { evidence, .. } => evidence.kind(),
            Outcome::Unknown { .. } => "unknown",
        };
        let w = walk(r, fact)?;
        if w.states != budget || kind != "tested" || w.cut == 0 {
            return Err(format!(
                "{fact:?}: {kind} after {} of {budget} states, {} cut",
                w.states, w.cut
            ));
        }
    }
    Ok(())
}

/// The fact is false with this counterexample, replayed by a fresh session.
fn false_and_replayed(r: &Receipt, fact: Fact, inputs: &[&str]) -> Result<String, String> {
    let (verdict, said, checkpoint) = said(r, fact);
    let line = r.claim(fact).to_string();
    match verdict == "false" && said == inputs && line.contains("replayed by a fresh session") {
        true => Ok(checkpoint),
        false => Err(format!("{fact:?} says: {line}")),
    }
}

#[test]
fn hello_holds_every_fact() {
    let r = receipt(&tree().join("apps/hello"), &Options::default());
    states_every_fact(&r).unwrap();
    assert_eq!(r.verdict(), "verified (hostless): 7 held, 0 false, 0 unknown");
    assert_eq!(walk(&r, Fact::Controls).unwrap().states, 1);
}

#[test]
fn notes_reaches_each_route_and_names_each_control() {
    let r = receipt(&tree().join("apps/notes"), &Options::default());
    states_every_fact(&r).unwrap();
    assert_eq!(r.execution(), ExecutionOutcome::ZeroDefects);
    assert_eq!(r.coverage(), CoverageOutcome::Incomplete);
    assert!(!r.exit_ok());
    assert_eq!(r.verdict(), "incomplete (hostless): 10 held, 0 false, 1 unknown");
    let line = r.claim(Fact::Reachability).to_string();
    for route in [
        "notes by `open /`",
        "note by `open /notes/1`",
        "notfound by `open /no-declared-route/x/x`",
    ] {
        assert!(line.contains(route), "{line}");
    }
    let w = walk(&r, Fact::Controls).unwrap();
    assert_eq!((w.merge, w.cut, Evidence::of(w.clone()).kind()), (Merge::Key, 0, "tested"));
}

fn image_routes_are_read(r: &Receipt) -> Result<(), String> {
    let controls = r.claim(Fact::Controls);
    let routes = r.claim(Fact::Reachability);
    let reached = routes.to_string();
    if controls.verdict() != "held"
        || routes.verdict() != "held"
        || !reached.contains("details by `open /details`")
        || walk(r, Fact::Controls)?.states <= 2
    {
        return Err(format!("{controls}\n{routes}"));
    }
    Ok(())
}

#[test]
fn the_scene_walk_reads_an_image_beside_a_named_control_on_two_routes() {
    let r = receipt(&fixture("image-routes"), &Options::default());
    let [names] = r.properties() else { panic!("{r}") };
    assert_eq!(names.verdict(), "held", "{r}");
    image_routes_are_read(&r).unwrap();
    println!("{r}");
}

/// A list whose edge action removes it: the walk scrolls it to its end, which hides it, and no
/// input panics the engine. The scroll reaches a state; it is not refused.
#[test]
fn a_list_whose_edge_action_removes_it_is_walked_without_a_panic() {
    let r = receipt(&fixture("edge"), &Options::default());
    states_every_fact(&r).unwrap();
    let line = r.claim(Fact::NoRuntimeError).to_string();
    assert!(line.contains("held, tested") && !line.contains("were refused by name"), "{line}");
    assert_eq!(
        walk(&r, Fact::NoRuntimeError).unwrap().states,
        2,
        "the list, then hidden by its end"
    );
}

/// The routes fixture names each control, as the compiler requires of a name it can see,
/// so the walk holds the fact; and one of its presses pushes a URL the location table
/// refuses, a turn the engine refuses by name: no input the walk tries panics the engine.
fn routed(options: &Options) -> Receipt {
    let r = receipt(&tree().join("apps/web-fixture/routes"), options);
    states_every_fact(&r).unwrap();
    let controls = r.claim(Fact::Controls).to_string();
    assert_eq!(r.claim(Fact::Controls).verdict(), "held", "{controls}");
    assert!(
        controls.contains("the compiler refuses a control with no name it can see"),
        "{controls}"
    );
    let line = r.claim(Fact::NoRuntimeError).to_string();
    let held = [
        "held, tested",
        "no input the walk tried panicked the engine",
        "were refused by name, first `open /items/1; press node 28`",
        "the location table refuses `/items/b?unread=1` (route `item`)",
    ];
    assert!(held.iter().all(|h| line.contains(h)), "{line}");
    assert_eq!(r.claim(Fact::Reachability).verdict(), "held");
    r
}

#[test]
fn the_routed_fixture_names_each_control() {
    routed(&Options { depth: 2, ..Options::default() });
}

/// The same at the blocking verify's own bound, which takes seconds in a debug build.
#[test]
#[ignore = "hourly: the default bound's walk"]
fn hourly_the_routed_fixture_at_the_default_bound() {
    let r = routed(&Options::default());
    assert_eq!(walk(&r, Fact::Controls).unwrap().states, 293);
}

/// Caltrain's root scenes offer controls and routes once their app calls have answers.
#[test]
fn caltrain_reaches_home_through_its_answers() {
    let mut adapter = exact_engine_carrier::Adapter(caltrain_data::Caltrain);
    let answers: Box<dyn Answers> = Box::new(move |s: &str, a: &[u8]| adapter.answer(s, a));
    let app = tree().join("apps/caltrain");
    let options = Options { depth: 0, ..Options::default() };
    let r = verify(&app, &options, exact_session::built_carrier(), Some(answers)).unwrap();
    caltrain_claims(&r);
}

fn caltrain_claims(r: &Receipt) {
    println!("{r}");
    states_every_fact(r).unwrap();
    assert!(r.to_string().contains("app call answers ("), "{r}");
    let reachability = r.claim(Fact::Reachability).to_string();
    for url in ["/", "/stations", "/web-deck", "/no-declared-route/x"] {
        assert!(reachability.contains(&format!("`open {url}`")), "{reachability}");
    }
    assert_eq!(r.claim(Fact::Reachability).verdict(), "held", "{reachability}");
    let controls = r.claim(Fact::Controls).to_string();
    assert_eq!(r.claim(Fact::Controls).verdict(), "held", "{controls}");
    assert!(controls.contains("34 controls across 4 states"), "{controls}");
    let requests = r.claim(Fact::Requests).to_string();
    assert!(requests.contains("needs a replayable failure-presentation test"), "{requests}");
    assert!(requests.contains("no active failure presentation"), "{requests}");
    assert!(!r.to_string().contains("unread scene"), "{r}");
    assert!(!r.to_string().contains("vm-lowering: unknown"), "{r}");
    for expected in
        ["chooseScheme writes only none", "the clock writes only alertStarted following nowMs"]
    {
        let p = r
            .properties()
            .iter()
            .find(|c| c.to_string().contains(expected))
            .unwrap_or_else(|| panic!("missing caltrain frame property `{expected}`: {r}"));
        assert!(
            matches!(
                p.outcome(),
                Outcome::Held { evidence: Evidence::Checked(v) }
                    if v.validator() == "contract-effect-footprint-frame"
            ),
            "caltrain frame property `{expected}` must earn Checked(frame): {p}"
        );
    }
}

/// A copy of Caltrain, whose `data` is the tree's data crate: building its carrier writes
/// under the app's directory, which must not be the tree's.
fn caltrain_copy(to: &Path) {
    let from = tree().join("apps/caltrain");
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(&from).unwrap().flatten() {
        let (name, path) = (entry.file_name(), entry.path());
        match name.to_str() {
            Some(".exact" | "target") => {}
            Some("data") => {
                std::os::unix::fs::symlink(path.canonicalize().unwrap(), to.join(name)).unwrap()
            }
            _ if path.is_dir() => caltrain_copy_dir(&path, &to.join(name)),
            _ => drop(std::fs::copy(&path, to.join(name)).unwrap()),
        }
    }
}

fn caltrain_copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (path, to) = (entry.path(), to.join(entry.file_name()));
        match path.is_dir() {
            true => caltrain_copy_dir(&path, &to),
            false => drop(std::fs::copy(&path, &to).unwrap()),
        }
    }
}

/// The hourly leg: the same through the carrier `exact-session` builds from the data crate,
/// on a copy of Caltrain.
#[test]
#[ignore = "hourly: builds Caltrain's carrier"]
fn hourly_caltrain_through_its_built_carrier() {
    let copy = std::env::temp_dir().join(format!("exact-verify-caltrain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&copy);
    caltrain_copy(&copy);
    let r = receipt(&copy, &Options { depth: 0, ..Options::default() });
    let _ = std::fs::remove_dir_all(&copy);
    caltrain_claims(&r);
}

/// A control whose name empties in a reachable state is false; the fresh session replays
/// its counterexample, and a session given the same commands stands at the same checkpoint.
#[test]
fn seeded_a_control_whose_name_empties_is_false_and_replays() {
    let app = fixture("unnamed");
    let r = receipt(&app, &Options::default());
    states_every_fact(&r).unwrap();
    let checkpoint = false_and_replayed(&r, Fact::Controls, &["open /", "press clear"]).unwrap();
    let dir = std::env::temp_dir().join(format!("exact-verify-test-{}", std::process::id()));
    let started =
        exact_session::start_app(&dir, &app, Default::default(), exact_session::built_carrier());
    let exact_session::Started::New(handle) = started.unwrap() else { panic!("a fresh session") };
    let mut client = exact_session::client::Client::connect(&dir).unwrap();
    client.open("/").unwrap();
    let find = exact_engine_api::Question::Find { test_id: "clear".into() };
    let Ok(exact_engine_api::Answered::Node(Some(node))) = client.sync(find) else {
        panic!("clear")
    };
    client.call(exact_session::api::Op::Input(exact_engine_api::Event::Press { node })).unwrap();
    let again = client.checkpoint();
    exact_session::close(&dir).unwrap();
    handle.join();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(again, checkpoint);
}

/// The not-found route is opened where no pattern matches; opened at `/no-declared-route`,
/// a one-segment pattern takes it, nothing reaches the route, and the claim is false naming
/// it, with that open as its replayed counterexample.
#[test]
fn seeded_a_declared_route_nothing_reaches_is_false_naming_it() {
    let app = fixture("catchall");
    let held = receipt(&app, &Options::default());
    assert_eq!(held.claim(Fact::Reachability).verdict(), "held", "{held}");
    let r = receipt(&app, &seeded(Seed::ShortUnmatched));
    false_and_replayed(&r, Fact::Reachability, &["open /no-declared-route"]).unwrap();
    let line = r.claim(Fact::Reachability).to_string();
    assert!(
        line.contains("within the bound: notfound; `/no-declared-route` opens page instead"),
        "{line}"
    );
}

/// A walk that merges nothing and is not cut is exhaustive within its depth; cut by its
/// budget, it is tested, and a walk that hides its cut is refused.
#[test]
fn seeded_a_cut_walk_says_tested() {
    let notes = tree().join("apps/notes");
    let whole = Options { merge: Merge::Path, depth: 2, ..Options::default() };
    let r = receipt(&notes, &whole);
    let w = walk(&r, Fact::Controls).unwrap();
    assert_eq!((w.cut, Evidence::of(w.clone()).kind()), (0, "exhaustive"), "{r}");
    let cut = Options { budget: 2, ..whole };
    cut_walk_says_tested(&receipt(&notes, &cut), 2).unwrap();
    let hidden = Options { seed: Some(Seed::CutClaimsWhole), ..cut };
    assert!(cut_walk_says_tested(&receipt(&notes, &hidden), 2).is_err());
}

/// The engine's panic on a refused URL, restored, makes no-runtime-error false: a fresh
/// session replays the inputs before it to the walk's state, and the last ends that session.
#[test]
fn seeded_a_restored_panic_is_false_and_replays() {
    let app = tree().join("apps/web-fixture/routes");
    let options = Options { depth: 2, ..seeded(Seed::RestoresPanic) };
    let r = receipt(&app, &options);
    false_and_replayed(&r, Fact::NoRuntimeError, &["open /items/1", "press node 28"]).unwrap();
    let line = r.claim(Fact::NoRuntimeError).to_string();
    assert!(line.contains("the engine panicked on 5 input sequences, first on `open /items/1; press node 28`: router URL is refused"), "{line}");
}

/// A counterexample that does not replay leaves the claim unknown, naming why.
#[test]
fn seeded_a_counterexample_that_does_not_replay_is_refused() {
    let r = receipt(&fixture("unnamed"), &seeded(Seed::Misplaced));
    assert!(false_and_replayed(&r, Fact::Controls, &["open /", "press clear"]).is_err());
    let line = r.claim(Fact::Controls).to_string();
    assert!(line.contains("unknown; needs a counterexample that replays (the counterexample `open /` does not replay"), "{line}");
}

/// A receipt without one fact's claim is refused, not printed.
#[test]
fn seeded_an_omitted_fact_is_refused() {
    let app = tree().join("apps/hello");
    let refused = verify(&app, &seeded(Seed::OmitsFact), exact_session::built_carrier(), None);
    let Err(exact_session_verify::Refusal::Failed(why)) = refused else {
        panic!("a receipt missing a fact")
    };
    assert!(why.contains("0 claims of `single-results`"), "{why}");
}

#[test]
fn the_receipt_serializes_each_claim_with_its_evidence() {
    let r = receipt(&fixture("unnamed"), &Options::default());
    let json: Value = serde_json::to_value(&r).unwrap();
    assert_eq!(json["scope"], "hostless");
    let controls = &json["claims"][4];
    assert_eq!(
        (controls["fact"].as_str(), controls["verdict"].as_str()),
        (Some("controls"), Some("false"))
    );
    assert_eq!(controls["evidence"]["kind"], "tested");
    assert_eq!(json["claims"][0]["verdict"], "held");
    let termination = &json["claims"][1];
    assert_eq!(termination["fact"], "termination");
    assert_eq!(termination["verdict"], "held");
    assert_eq!(termination["evidence"]["kind"], "checked");
    assert_eq!(termination["evidence"]["walk"]["validator"], "contract-termination");
}

fn refuses_unread_scene(r: &Receipt) -> Result<(), String> {
    let mut failed = vec![];
    for fact in [Fact::Controls, Fact::Reachability, Fact::Requests] {
        let claim = serde_json::to_value(r.claim(fact)).unwrap();
        let named = claim["assumes"].as_array().unwrap().iter().any(|why| {
            why.as_str().is_some_and(|s| s.contains("unsupported colour for background-color"))
        });
        if claim["verdict"] != "unknown" || !named {
            failed.push(format!(
                "{fact} {} without the unread wide-gamut colour record: {claim}",
                claim["verdict"]
            ));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("\n"))
    }
}

#[test]
fn an_unread_scene_keeps_its_claims_unknown_even_when_both_routes_were_seen() {
    let r = receipt(&fixture("unread-scene"), &Options::default());
    assert!(walk(&r, Fact::NoRuntimeError).unwrap().states > 2);
    refuses_unread_scene(&r).unwrap();
}

#[test]
fn seeded_skipping_the_unread_scene_is_refused_by_the_same_check() {
    let r = receipt(&fixture("unread-scene"), &seeded(Seed::SceneSkipsUnread));
    let rejected = refuses_unread_scene(&r).unwrap_err();
    for fact in [Fact::Controls, Fact::Reachability, Fact::Requests] {
        assert!(rejected.contains(&format!("{fact} \"held\"")), "{rejected}");
    }
    println!("seed refused: the unread wide-gamut colour record was hidden and three claims reported held");
}

#[test]
fn termination_checks_the_widget_choice_and_activity_state_admitted_by_the_manifest() {
    let cases = [
        (
            include_str!("../../../contract/cli/tests/fixtures/termination/widget.txt"),
            include_str!("../../../contract/cli/tests/fixtures/termination/widget.json"),
            "widget",
            "snapshot_configuration",
        ),
        (
            include_str!("../../../contract/cli/tests/fixtures/termination/activity.txt"),
            r#"{"app":{"id":"example.bounds","name":"Bounds"},
                "live_activities":[{"kind":"bounds","component":"Activity",
                "state":"State","preview":{"items":[1,2]},"push":true}]}"#,
            "activity",
            "snapshot_state",
        ),
    ];
    let mut failures = Vec::new();
    for (source, manifest, kind, input) in cases {
        let app = std::env::temp_dir().join(format!("exact-verify-{kind}-{}", std::process::id()));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("app.contract"), source).unwrap();
        std::fs::write(app.join("app.json"), manifest).unwrap();
        let observed = receipt(&app, &Options::default());
        let capped = match kind {
            "widget" => source
                .replace("range(65535)", "range(min(65535, 1))")
                .replace("mode.split", "mode.slice(0, 1).split"),
            "activity" => source.replace("items.join", "items.slice(0, 1).join"),
            _ => unreachable!(),
        };
        assert_ne!(source, capped);
        std::fs::write(app.join("app.contract"), capped).unwrap();
        let repaired = receipt(&app, &Options::default());
        std::fs::remove_dir_all(&app).unwrap();
        let claim = serde_json::to_value(observed.claim(Fact::Termination)).unwrap();
        let fixed = serde_json::to_value(repaired.claim(Fact::Termination)).unwrap();
        assert_eq!(fixed["verdict"], "held", "{kind}: {fixed}");
        let detail = fixed["detail"].as_str().unwrap();
        assert!(detail.contains("1 main") && detail.contains(&format!("1 {kind}")), "{detail}");
        println!("{kind}: {claim}");
        let obligation = claim["obligation"].as_str().unwrap_or("");
        if claim["verdict"] != "unknown"
            || !obligation.contains(&format!("{kind} `bounds`"))
            || !obligation.contains(input)
            || !obligation.contains("app.contract:")
        {
            failures.push(format!("{kind}: {claim}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn termination_requires_independent_render_body_coverage() {
    let app = fixture("termination-within-bound");
    let normal = receipt(&app, &Options::default());
    let omitted = receipt(&app, &seeded(Seed::TerminationOmitsRender));
    let normal = serde_json::to_value(normal.claim(Fact::Termination)).unwrap();
    let omitted = serde_json::to_value(omitted.claim(Fact::Termination)).unwrap();
    assert_eq!(normal["verdict"], "held", "{normal}");
    assert_eq!(omitted["verdict"], "unknown", "{omitted}");
    let obligation = omitted["obligation"].as_str().unwrap();
    for part in [
        "main entry `app`",
        "app.contract",
        "render bindings (0 of 12 visited)",
        "This is a fault in the analysis, not in the app.",
        "Report this coverage mismatch",
    ] {
        assert!(obligation.contains(part), "missing {part:?}: {omitted}");
    }
    println!("{omitted}");
}

#[test]
fn seeded_unmapped_entry_keeps_termination_open() {
    let app =
        std::env::temp_dir().join(format!("exact-verify-unmapped-entry-{}", std::process::id()));
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("app.contract"),
        include_str!("../../../contract/cli/tests/fixtures/termination/widget.txt"),
    )
    .unwrap();
    std::fs::write(
        app.join("app.json"),
        include_str!("../../../contract/cli/tests/fixtures/termination/widget.json"),
    )
    .unwrap();
    let observed = receipt(&app, &seeded(Seed::TerminationUnmappedEntry));
    std::fs::remove_dir_all(&app).unwrap();
    let claim = observed.claim(Fact::Termination);
    let Outcome::Unknown { obligation } = claim.outcome() else {
        panic!("expected unknown for unmapped widget, got {claim}");
    };
    assert!(obligation.contains("widget `bounds`") && obligation.contains("source map"), "{claim}");
    states_every_fact(&observed).unwrap();
}
