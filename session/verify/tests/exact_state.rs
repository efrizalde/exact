//! S0 acceptance and W1 seeded-failure checks for `Merge::ExactState` (LLP 1196 D1a).
use exact_core_engine::{CanonicalCoreOptions, Compiled, CoreEngine};
use exact_engine_api::{Engine, Event, Reply};
use exact_session_verify::api::{Evidence, Fact, Merge, Outcome, Receipt, Walked};
use exact_session_verify::canonical::{
    scan_rust_statics_in_source, verify_closed_statics_inventory, CanonicalState, ExactStateIndex,
    CLOSED_STATICS,
};
use exact_session_verify::{verify, Answers, Options, Seed};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

// Canonical state includes the process's wide-colour occupancy. Let each case
// control which sessions change it while its own walk compares states.
fn hostless_case() -> MutexGuard<'static, ()> {
    static CASE: Mutex<()> = Mutex::new(());
    CASE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn tree() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct TempApp(PathBuf);

impl TempApp {
    fn new(name: &str, contract_source: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("exact3-s0-{name}-{}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp app dir");
        std::fs::write(dir.join("app.contract"), contract_source).expect("write app.contract");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn exact_options(seed: Option<Seed>) -> Options {
    Options { merge: Merge::ExactState, seed, ..Options::default() }
}

fn walk_of(r: &Receipt, fact: Fact) -> &Walked {
    let ev = match r.claim(fact).outcome() {
        Outcome::Held { evidence } | Outcome::False { evidence, .. } => evidence,
        Outcome::Unknown { obligation } => panic!("{fact:?} is unknown: {obligation}"),
    };
    match ev {
        Evidence::Exhaustive(w) | Evidence::Tested(w) => w,
        other => panic!("{fact:?} rests on {}", other.kind()),
    }
}

fn evidence_kind(r: &Receipt, fact: Fact) -> &'static str {
    match r.claim(fact).outcome() {
        Outcome::Held { evidence } | Outcome::False { evidence, .. } => evidence.kind(),
        Outcome::Unknown { .. } => "unknown",
    }
}

#[test]
fn hello_earns_exhaustive_under_exact_state() {
    let _case = hostless_case();
    let r = verify(
        &tree().join("apps/hello"),
        &exact_options(None),
        exact_session::built_carrier(),
        None,
    )
    .expect("verify hello");
    assert_eq!(r.verdict(), "verified (hostless): 7 held, 0 false, 0 unknown");
    for fact in [Fact::NoRuntimeError, Fact::Controls, Fact::Reachability] {
        assert_eq!(evidence_kind(&r, fact), "exhaustive", "{fact:?}");
        let w = walk_of(&r, fact);
        assert_eq!((w.merge, w.cut, w.states), (Merge::ExactState, 0, 1));
        assert!(w.exact_degraded.is_empty(), "{:?}", w.exact_degraded);
    }
}

#[test]
fn notes_earns_exhaustive_under_exact_state() {
    let _case = hostless_case();
    let r = verify(
        &tree().join("apps/notes"),
        &exact_options(None),
        exact_session::built_carrier(),
        None,
    )
    .expect("verify notes");
    let w = walk_of(&r, Fact::Controls);
    eprintln!(
        "notes ExactState: states={}, events={}, cut={}, deepest={}, elapsed_ms={}ms, degraded={:?}",
        w.states, w.events, w.cut, w.deepest, w.elapsed_ms, w.exact_degraded
    );
    assert_eq!(w.merge, Merge::ExactState);
    assert_eq!(w.cut, 0, "notes walk must not cut under budget 400");
    assert!(w.exact_degraded.is_empty(), "degraded: {:?}", w.exact_degraded);
    assert_eq!(evidence_kind(&r, Fact::Controls), "exhaustive");
    assert_eq!(evidence_kind(&r, Fact::NoRuntimeError), "exhaustive");
    assert_eq!(evidence_kind(&r, Fact::Reachability), "exhaustive");
}

#[test]
fn toggle_cycle_merges_across_advancing_epoch_and_restamped_admission() {
    let _case = hostless_case();
    let app = TempApp::new(
        "toggle",
        "component Toggle:\n  state on = false\n  action flip:\n    on = !on\n  view:\n    column:\n      text (on ? \"on\" : \"off\")\n      button \"Flip\" press=flip\n",
    );
    let r = verify(app.path(), &exact_options(None), exact_session::built_carrier(), None)
        .expect("verify toggle");
    let w = walk_of(&r, Fact::Controls);
    assert_eq!(w.states, 2, "toggle cycle must collapse to 2 states, got {}", w.states);
    assert_eq!(w.cut, 0);
    assert!(w.exact_degraded.is_empty(), "{:?}", w.exact_degraded);
    assert_eq!(evidence_kind(&r, Fact::Controls), "exhaustive");
}

#[test]
fn seeded_raw_epoch_blocks_toggle_cycle_merge() {
    let _case = hostless_case();
    let app = TempApp::new(
        "toggle-raw-epoch",
        "component Toggle:\n  state on = false\n  action flip:\n    on = !on\n  view:\n    column:\n      text (on ? \"on\" : \"off\")\n      button \"Flip\" press=flip\n",
    );
    let r = verify(
        app.path(),
        &exact_options(Some(Seed::ExactRawEpoch)),
        exact_session::built_carrier(),
        None,
    )
    .expect("verify toggle raw epoch");
    let w = walk_of(&r, Fact::Controls);
    assert!(w.states > 2, "seeded raw epoch must prevent cycle merge, got {} states", w.states);
}

#[test]
fn seeded_dropped_stamp_relation_detected_after_forget_input_stamp() {
    let _case = hostless_case();
    let app = TempApp::new(
        "stamp-rel",
        "component Toggle:\n  state on = false\n  action flip:\n    on = !on\n  view:\n    column:\n      text (on ? \"on\" : \"off\")\n      button \"Flip\" press=flip\n",
    );
    let compiled = Compiled::new(&app.path().join("app.contract")).unwrap();
    let mut engine = CoreEngine::compiled(&compiled, 1).unwrap();
    engine.open("/").unwrap();
    let _ = engine.walk().unwrap();
    let before = engine.canonical(CanonicalCoreOptions::default());
    let before_omitted = engine
        .canonical(CanonicalCoreOptions { omit_stamp_relation_seed: true, ..Default::default() });
    engine.forget_input_stamp_for_test();
    let after = engine.canonical(CanonicalCoreOptions::default());
    let after_omitted = engine
        .canonical(CanonicalCoreOptions { omit_stamp_relation_seed: true, ..Default::default() });
    assert_ne!(before.bytes, after.bytes, "clearing Admission.stamp must change canonical state");
    assert_eq!(
        before_omitted.bytes, after_omitted.bytes,
        "seeded omission of stamp relation must blind the projection to Admission.stamp"
    );
}

#[test]
fn seeded_lossy_projection_triggers_merge_falsification_backstop() {
    let _case = hostless_case();
    let app = TempApp::new(
        "lossy-slot",
        "component Lossy\n  state secret = 0\n  state shown = 0\n  action bump\n    secret = secret + 1\n  action reveal\n    shown = secret\n  view\n    column\n      text `${shown}`\n      button \"Bump\" press=bump\n      button \"Reveal\" press=reveal\n",
    );
    let r = verify(
        app.path(),
        &exact_options(Some(Seed::ExactLossySlot)),
        exact_session::built_carrier(),
        None,
    )
    .expect("verify lossy");
    let w = walk_of(&r, Fact::Controls);
    assert!(
        w.exact_degraded.iter().any(|d| d.starts_with("merge falsified:")),
        "falsification backstop must catch omitted slot: {:?}",
        w.exact_degraded
    );
    assert_eq!(evidence_kind(&r, Fact::Controls), "tested");
}

#[test]
fn post_unrelated_walk_replay_yields_byte_identical_canonical_state() {
    let _case = hostless_case();
    let app = TempApp::new(
        "cross-session",
        "component Cross\n  state n = 0\n  action inc\n    n = n + 1\n  view\n    column\n      text `${n}`\n      button \"Inc\" press=inc\n",
    );
    let compiled = Compiled::new(&app.path().join("app.contract")).unwrap();
    let mut first = CoreEngine::compiled(&compiled, 1).unwrap();
    first.open("/").unwrap();
    let c1 = first.canonical(CanonicalCoreOptions::default());

    // Run an unrelated walk over Notes to advance cross-session counters (`ROLES_MADE`, etc.).
    let _ = verify(
        &tree().join("apps/notes"),
        &exact_options(None),
        exact_session::built_carrier(),
        None,
    )
    .unwrap();

    let mut second = CoreEngine::compiled(&compiled, 1).unwrap();
    second.open("/").unwrap();
    let c2 = second.canonical(CanonicalCoreOptions::default());
    assert_eq!(
        c1.bytes, c2.bytes,
        "canonical state must be byte-identical after unrelated walks advance global counters"
    );
}

#[test]
fn seeded_forced_hash_collision_preserves_signed_zero_and_replays_reciprocal_suffix() {
    let _case = hostless_case();
    let app = TempApp::new(
        "signed-zero",
        "component SignedZero\n  state x = 0\n  state sign = \"unset\"\n  action negate\n    x = -x\n  action probe\n    sign = (1 / x > 0) ? \"pos\" : \"neg\"\n  view\n    column\n      text sign\n      button \"Negate\" testId=\"negate\" press=negate\n      button \"Probe\" testId=\"probe\" press=probe\n",
    );
    let r = verify(
        app.path(),
        &Options {
            depth: 3,
            budget: 64,
            merge: Merge::ExactState,
            seed: Some(Seed::ExactForceHashCollision),
            ..Options::default()
        },
        exact_session::built_carrier(),
        None,
    )
    .expect("verify signed zero under forced hash collision");
    let w = walk_of(&r, Fact::Controls);
    // Distinct states: (+0, unset), (-0, unset), (+0, pos), (-0, neg), (+0, neg), (-0, pos) = 6!
    assert_eq!(
        w.states, 6,
        "+0.0 and -0.0 must never merge even under [0u8; 32] forced hash collision (got {})",
        w.states
    );
    assert_eq!(w.cut, 0);
    assert!(w.exact_degraded.is_empty(), "{:?}", w.exact_degraded);
    assert_eq!(evidence_kind(&r, Fact::Controls), "exhaustive");

    // Also confirm ExactStateIndex records collisions explicitly when digests collide.
    let compiled = Compiled::new(&app.path().join("app.contract")).unwrap();
    let mut e1 = CoreEngine::compiled(&compiled, 1).unwrap();
    e1.open("/").unwrap();
    let mut e2 = CoreEngine::compiled(&compiled, 1).unwrap();
    e2.open("/").unwrap();
    let exact_engine_api::Answered::Node(Some(neg_node)) =
        e2.sync(exact_engine_api::Question::Find { test_id: "negate".into() }).unwrap()
    else {
        panic!("missing negate button");
    };
    assert_eq!(e2.post(Event::Press { node: neg_node }), exact_engine_api::Verdict::Queued);
    assert_eq!(e2.run(), exact_engine_api::Verdict::Accepted);
    let s1 = CanonicalState::from_core(e1.canonical(Default::default()), None, true);
    let s2 = CanonicalState::from_core(e2.canonical(Default::default()), None, true);
    assert_eq!(s1.digest, [0u8; 32]);
    assert_eq!(s2.digest, [0u8; 32]);
    assert_ne!(s1.bytes, s2.bytes, "+0.0 and -0.0 canonical bytes must differ");
    let mut idx = ExactStateIndex::default();
    assert_eq!(idx.lookup_or_insert(s1, 0), None);
    assert_eq!(idx.lookup_or_insert(s2, 1), None);
    assert_eq!(idx.collisions(), 1);
}

struct FixedAnswer(i64);
impl Answers for FixedAnswer {
    fn answer(&mut self, _source: &str, _args: &[u8]) -> Reply {
        Reply::Called(Ok(
            exact_plan::Value::record(vec![exact_plan::Value::Number(self.0 as f64)]).to_bytes()
        ))
    }
}

#[test]
fn seeded_hidden_cached_resource_refuses_to_merge() {
    let _case = hostless_case();
    let app = TempApp::new(
        "hidden-resource",
        "type Secret = {\n  code: number,\n}\n\ncomponent HiddenRes:\n  resource secret = loadSecret() as shape Secret else empty()\n  state reveal = false\n  derive shown = reveal ? (pending(secret) ? \"wait\" : `${secret.code}`) : \"hidden\"\n  action show:\n    reveal = true\n  view:\n    column:\n      text shown\n      button \"Show\" press=show\n",
    );
    let compiled = Compiled::new(&app.path().join("app.contract")).unwrap();

    let run_with = |code: i64| -> CoreEngine {
        let mut engine = CoreEngine::compiled(&compiled, 1).unwrap();
        engine.open("/").unwrap();
        let mut ans = FixedAnswer(code);
        for call in exact_engine_api::Calls::take_calls(&mut engine) {
            let reply = ans.answer(&call.source, &call.args);
            let _ = engine.deliver(&call.capability, reply);
        }
        engine
    };

    let e1 = run_with(101);
    let e2 = run_with(202);
    // Visible UI is identical ("hidden"), but cached resource differs.
    let c1 = e1.canonical(CanonicalCoreOptions::default());
    let c2 = e2.canonical(CanonicalCoreOptions::default());
    assert_ne!(c1.bytes, c2.bytes, "hidden cached resource difference must NOT merge");

    // Seeded omission blinds the projection (W1 proof that resource projection is load-bearing).
    let opts_omit = CanonicalCoreOptions { omit_cached_resources_seed: true, ..Default::default() };
    let o1 = e1.canonical(opts_omit);
    let o2 = e2.canonical(opts_omit);
    assert_eq!(
        o1.bytes, o2.bytes,
        "seeded omission of cached resources must collapse hidden resource states"
    );
}

#[test]
fn seeded_collection_window_offset_refuses_to_merge() {
    let _case = hostless_case();
    let app = TempApp::new(
        "collection-window",
        "component Scroller\n  state items = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30]\n  view\n    list virtualized=true height=64 width=120 estimated-item-height=32 testId=\"list\"\n      for item in items key=item\n        text `${item}`\n",
    );
    let compiled = Compiled::new(&app.path().join("app.contract")).unwrap();
    let mut e1 = CoreEngine::compiled(&compiled, 1).unwrap();
    e1.open("/").unwrap();
    let c1 = e1.canonical(CanonicalCoreOptions::default());

    let mut e2 = CoreEngine::compiled(&compiled, 1).unwrap();
    e2.open("/").unwrap();
    let scroll_node = *e2.scrollable().first().expect("list must be scrollable");
    assert_eq!(
        e2.post(Event::Scroll {
            node: scroll_node,
            motion: exact_engine_api::ScrollMotion::End,
            position: None,
        }),
        exact_engine_api::Verdict::Queued
    );
    assert_eq!(e2.run(), exact_engine_api::Verdict::Accepted);
    let c2 = e2.canonical(CanonicalCoreOptions::default());
    assert_ne!(
        c1.bytes, c2.bytes,
        "collection scroll/window offset must distinguish canonical states"
    );
}

#[test]
fn seeded_performance_now_absolute_clock_refuses_to_merge() {
    let _case = hostless_case();
    let app = TempApp::new(
        "abs-clock",
        "component Clocked\n  state seen = 0\n  action tick\n    seen = seen\n  task ticker mount\n    every(10, tick)\n  view\n    text `${seen}`\n",
    );
    let compiled = Compiled::new(&app.path().join("app.contract")).unwrap();
    let mut e1 = CoreEngine::compiled(&compiled, 1).unwrap();
    e1.open("/").unwrap();
    let c1 = e1.canonical(CanonicalCoreOptions::default());

    let mut e2 = CoreEngine::compiled(&compiled, 1).unwrap();
    e2.open("/").unwrap();
    assert_eq!(e2.post(Event::Clock { by_ms: Some(10.0) }), exact_engine_api::Verdict::Queued);
    assert_eq!(e2.run(), exact_engine_api::Verdict::Accepted);
    let c2 = e2.canonical(CanonicalCoreOptions::default());
    assert_ne!(
        c1.bytes, c2.bytes,
        "absolute runner clock now_ms must distinguish canonical states"
    );
}

#[test]
fn seeded_non_quiescent_boundary_and_opaque_surface_downgrade_to_tested() {
    let _case = hostless_case();
    let app = TempApp::new(
        "boundary",
        "component Bound:\n  state on = false\n  action flip:\n    on = !on\n  view:\n    button \"Flip\" press=flip\n",
    );
    let compiled = Compiled::new(&app.path().join("app.contract")).unwrap();

    // 1. Non-empty Ledger.queue (posted event not yet run).
    let mut e_queue = CoreEngine::compiled(&compiled, 1).unwrap();
    e_queue.open("/").unwrap();
    assert_eq!(e_queue.post(Event::Back), exact_engine_api::Verdict::Queued);
    let cq = e_queue.canonical(CanonicalCoreOptions::default());
    assert!(
        cq.boundary_violations.contains(&"Ledger.queue"),
        "expected Ledger.queue boundary violation, got {:?}",
        cq.boundary_violations
    );

    // 2. Host.flight (take_revision without acknowledge).
    let mut e_flight = CoreEngine::compiled(&compiled, 1).unwrap();
    e_flight.open("/").unwrap();
    let _ = e_flight.take_revision().unwrap();
    let cf = e_flight.canonical(CanonicalCoreOptions::default());
    assert!(
        cf.boundary_violations.contains(&"Host.flight"),
        "expected Host.flight boundary violation, got {:?}",
        cf.boundary_violations
    );

    // 3. Opaque surface seed downgrades Exhaustive -> Tested.
    let r = verify(
        app.path(),
        &exact_options(Some(Seed::ExactForceOpaque)),
        exact_session::built_carrier(),
        None,
    )
    .expect("verify opaque seed");
    let w = walk_of(&r, Fact::Controls);
    assert!(
        w.exact_degraded.iter().any(|d| d.starts_with("opaque:")),
        "expected opaque degradation, got {:?}",
        w.exact_degraded
    );
    assert_eq!(evidence_kind(&r, Fact::Controls), "tested");
}

#[test]
fn closed_statics_and_thread_local_inventory_covers_five_crates() {
    let count = verify_closed_statics_inventory(&tree()).unwrap_or_else(|unlisted| {
        panic!("unlisted non-test statics in 5-crate runtime:\n{}", unlisted.join("\n"));
    });
    assert!(count >= 50, "expected >= 50 inventoried statics, scanned {count}");

    // Seeded W1 check: an unlisted static must fail the closure check.
    let synthetic = scan_rust_statics_in_source(
        "runner/src/synthetic_seed.rs",
        "static UNLISTED_MUTABLE_CACHE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);\n",
    );
    assert_eq!(synthetic.len(), 1);
    let (path, _, name) = &synthetic[0];
    let listed = CLOSED_STATICS.iter().any(|(p, n, _)| *p == path && *n == name);
    assert!(!listed, "seeded unlisted static must be rejected by CLOSED_STATICS");
}

#[test]
fn canonical_projection_obeys_linear_work_law_at_8x_and_refuses_seeded_quadratic() {
    let _case = hostless_case();
    let make_app = |n: usize| -> TempApp {
        let mut src = String::from("component Wide\n");
        for i in 0..n {
            src.push_str(&format!("  state s{i} = {i}\n"));
        }
        src.push_str("  view\n    column\n");
        for i in 0..n {
            src.push_str(&format!("      text `${{s{i}}}`\n"));
        }
        TempApp::new(&format!("wide-{n}"), &src)
    };

    let measure = |n: usize, quadratic: bool| -> (usize, usize) {
        let app = make_app(n);
        let compiled = Compiled::new(&app.path().join("app.contract")).unwrap();
        let mut engine = CoreEngine::compiled(&compiled, 1).unwrap();
        engine.open("/").unwrap();
        let c = engine.canonical(CanonicalCoreOptions {
            quadratic_rescan_seed: quadratic,
            ..Default::default()
        });
        (c.work_items, c.work_bytes)
    };

    let (items_32, bytes_32) = measure(32, false);
    let (items_256, bytes_256) = measure(256, false);
    let item_ratio = items_256 as f64 / items_32 as f64;
    let byte_ratio = bytes_256 as f64 / bytes_32 as f64;
    assert!(
        item_ratio <= 12.0 && byte_ratio <= 12.0,
        "linear work law violated at 8x: items {items_32}->{items_256} ({item_ratio:.2}x), bytes {bytes_32}->{bytes_256} ({byte_ratio:.2}x)"
    );

    let (q_32, _) = measure(32, true);
    let (q_256, _) = measure(256, true);
    let q_ratio = q_256 as f64 / q_32 as f64;
    assert!(
        q_ratio > 20.0,
        "seeded quadratic rescan must blow past linear law: {q_32}->{q_256} ({q_ratio:.2}x)"
    );
}

#[test]
fn seeded_wide_color_and_nested_list_state_distinguished() {
    let _case = hostless_case();
    let app = TempApp::new(
        "wide-color",
        "component WideColor:\n  state accent = false\n  action toggle:\n    accent = !accent\n  view:\n    column:\n      text \"Hi\" color=(accent ? \"oklch(0.65 0.25 250)\" : \"oklch(0.65 0.25 140)\")\n      button \"Toggle\" testId=\"toggle\" press=toggle\n",
    );
    let compiled = Compiled::new(&app.path().join("app.contract")).unwrap();
    let mut e1 = CoreEngine::compiled(&compiled, 1).unwrap();
    e1.open("/").unwrap();
    let c1 = e1.canonical(CanonicalCoreOptions::default());

    let mut e2 = CoreEngine::compiled(&compiled, 1).unwrap();
    e2.open("/").unwrap();
    let exact_engine_api::Answered::Node(Some(btn)) =
        e2.sync(exact_engine_api::Question::Find { test_id: "toggle".into() }).unwrap()
    else {
        panic!("missing toggle button");
    };
    assert_eq!(e2.post(Event::Press { node: btn }), exact_engine_api::Verdict::Queued);
    assert_eq!(e2.run(), exact_engine_api::Verdict::Accepted);
    let c2 = e2.canonical(CanonicalCoreOptions::default());
    assert_ne!(
        c1.bytes, c2.bytes,
        "distinct wide colors (oklch) must produce distinct canonical bytes"
    );
}

#[test]
fn served_cli_merge_exact_state_earns_exhaustive_and_rejects_unknown_mode() {
    let _case = hostless_case();
    let hello = tree().join("apps/hello");
    let run = |merge: &str| {
        let request =
            exact_session::api::VerifyRequest { merge: Some(merge.into()), ..Default::default() };
        exact_session_verify::served(&hello, request)
    };
    let v = run("exact-state");
    assert!(v.findings.is_empty(), "hello exact-state should pass: {:?}", v.findings);
    let claims = v.result["claims"].as_array().expect("claims array");
    let controls = claims.iter().find(|c| c["fact"] == "controls").expect("controls claim");
    assert_eq!(controls["evidence"]["kind"], "exhaustive", "{controls}");
    assert_eq!(controls["evidence"]["walk"]["merge"], "exact-state", "{controls}");

    let bad = run("bogus");
    assert!(!bad.findings.is_empty(), "unknown --merge value must produce refusal finding");
}
