//! LLP 1208 D5 Bars 1 and 5: the pinned 15-fixture SDK matrix on `IbexEngine` in the
//! hardened profile, each answer and every request compared with node's, and 20-call
//! stateless bursts compared with fresh evaluation.
//!
//! The blocking tests run a stand-in package through the same replay platform, turn host
//! and checks, with the seeds each check refuses. The pinned bundles are built outside the
//! tree (`js/ibex/sdk-matrix/`); with `S2_BUNDLES` naming them,
//!
//! ```sh
//! S2_BUNDLES=<dir> cargo test --locked --release -p exact-js-ibex --test sdk_matrix_15 -- --ignored --nocapture
//! ```
//!
//! runs all fifteen and compares each with `js/ibex/sdk-matrix-ledger.toml`. Set
//! `EXACT_IBEX_WRITE_SDK_LEDGER=1` to record a deliberate change to that ledger.
#[path = "sdk_matrix/burst.rs"]
mod burst;
#[path = "sdk_matrix/ledger.rs"]
mod ledger;
#[path = "sdk_matrix/replay.rs"]
mod replay;
#[path = "sdk_matrix/turn_host.rs"]
mod turn_host;

use exact_js_api::EngineConfig;
use replay::{Fixture, ReplayHost};
use serde_json::Value as Json;
use std::cell::RefCell;
use std::rc::Rc;

/// A package that uses each platform unit the replay host gives: fetch with a header, a
/// socket that opens, sends and closes, a timer that fires and one cancelled, the bell
/// fixture's silence, `Math.random`, and module and global state a leak would show.
const STAND_IN: &str = r#"
import { silence } from "@fixture/bell";
let calls = 0;
export function tally() {
  calls += 1;
  globalThis.standInMarker = (globalThis.standInMarker ?? 0) + 1;
  return { calls, marker: globalThis.standInMarker };
}
export async function pull(tag) {
  const seen = tally();
  const response = await fetch(`https://fixture.invalid/pull?tag=${tag}`, { headers: { "X-Tag": tag } });
  return { n: Number(await response.text()), type: response.headers.get("content-type"), ...seen, r: Math.floor(Math.random() * 1000) };
}
export function subscribe() {
  return new Promise(resolve => {
    const socket = new WebSocket("https://fixture.invalid/sync");
    const idle = setTimeout(() => {}, 60000);
    setTimeout(() => socket.send("ping"), 5);
    socket.onmessage = event => { clearTimeout(idle); socket.close(); resolve(event.data); };
  });
}
export const quiet = async () => ({ done: await silence({ tag: "t1" }) === undefined });
"#;

const STAND_IN_OPERATION: &str =
    r#"return [await sdk.pull("t1"), await sdk.subscribe(), await sdk.quiet()];"#;

/// `r` is the first draw of the zero-seeded stream, `floor(0.5634451882632473 * 1000)`.
const STAND_IN_ANSWER: &str =
    r#"[{"n":7,"type":"text/plain","calls":1,"marker":1,"r":563},"pong",{"done":true}]"#;

/// What node's recording host writes for the stand-in operation, line by line.
const STAND_IN_TRACE: &str = r#"{"op":"fetch","method":"GET","url":"https://fixture.invalid/pull?tag=t1","headers":[["x-tag","t1"]],"body":null,"reply":{"status":200,"headers":[["content-type","text/plain"]],"body":"7"}}
{"op":"socket.open","socket":1,"url":"wss://fixture.invalid/sync","reply":{}}
{"op":"timer.schedule","id":1,"delay":60000,"reply":{"fire":false}}
{"op":"timer.schedule","id":2,"delay":5,"reply":{"fire":true}}
{"op":"socket.send","socket":1,"text":"ping","reply":{"messages":["pong"]}}
{"op":"timer.cancel","id":1}
{"op":"socket.close","socket":1,"code":1005,"reason":""}
{"op":"silence","request":{"tag":"t1"},"reply":{}}"#;

fn units() -> Vec<String> {
    [
        "Console",
        "Fetch",
        "Url",
        "TextEncoding",
        "Timers",
        "WebSocket",
    ]
    .map(String::from)
    .to_vec()
}

fn stand_in_trace() -> Vec<Json> {
    STAND_IN_TRACE
        .lines()
        .map(|line| serde_json::from_str(line).expect("a stand-in trace line parses"))
        .collect()
}

fn stand_in(operation: &str, answer: &str) -> Fixture {
    let replies = stand_in_trace()
        .into_iter()
        .filter_map(|line| {
            let reply = line.get("reply")?.as_object()?.clone();
            let mut given = serde_json::Map::new();
            given.insert("op".into(), line["op"].clone());
            given.extend(reply);
            Some(Json::Object(given).to_string())
        })
        .collect();
    Fixture {
        name: "stand-in".into(),
        sha256: String::new(),
        answer: answer.into(),
        operation: operation.into(),
        host_replies: replies,
    }
}

fn tally_fixture(operation: &str) -> Fixture {
    Fixture {
        name: "tally".into(),
        sha256: String::new(),
        answer: r#"{"calls":1,"marker":1}"#.into(),
        operation: operation.into(),
        host_replies: Vec::new(),
    }
}

fn run_stand_in(fixture: &Fixture, trace: Vec<Json>) -> replay::Run {
    let module =
        replay::compile(STAND_IN, &fixture.operation, &units(), "").expect("the stand-in compiles");
    let mut engine = replay::hardened_engine();
    let host = Rc::new(RefCell::new(ReplayHost::new(trace)));
    replay::run_with_host(&mut engine, &module, fixture, host)
}

#[test]
fn stand_in_replays_every_platform_unit_through_the_turn_host() {
    let fixture = stand_in(STAND_IN_OPERATION, STAND_IN_ANSWER);
    let run = run_stand_in(&fixture, stand_in_trace());
    assert_eq!(run.passes(&fixture), Ok(()), "{run:?}");
    // One pump per completion, in the order they were queued, until the answer settles:
    // the fetch response, the socket's open, the fired timer, the message, the close event
    // and silence's answer.
    assert_eq!(run.pumps, 6, "{run:?}");
    assert_eq!(run.entropy_draws, 1, "{run:?}");
}

#[test]
fn a_request_unlike_the_trace_or_a_line_never_requested_is_refused() {
    let fixture = stand_in(STAND_IN_OPERATION, STAND_IN_ANSWER);
    let mut wrong_url = stand_in_trace();
    wrong_url[0]["url"] = Json::String("https://fixture.invalid/pull?tag=t2".into());
    let run = run_stand_in(&fixture, wrong_url);
    let refused = run
        .passes(&fixture)
        .expect_err("a different URL is refused");
    assert!(
        refused.starts_with(r#"TypeError: trace line 1: field `url`: node sent "https://fixture.invalid/pull?tag=t2", this run sent "https://fixture.invalid/pull?tag=t1""#),
        "{refused}"
    );

    let mut longer = stand_in_trace();
    longer.push(serde_json::json!({"op": "timer.cancel", "id": 2}));
    let run = run_stand_in(&fixture, longer);
    let refused = run
        .passes(&fixture)
        .expect_err("an unrequested line is refused");
    assert!(refused.contains("never requested"), "{refused}");
}

/// Seed (b): an operation that answers `{"n":3}` where the matrix says `{"n":2}`.
#[test]
fn a_mutated_answer_is_refused() {
    let fixture = Fixture {
        name: "parse".into(),
        sha256: String::new(),
        answer: r#"{"n":2}"#.into(),
        operation: "return { n: 3 };".into(),
        host_replies: Vec::new(),
    };
    let module = replay::compile(STAND_IN, &fixture.operation, &units(), "").unwrap();
    let mut engine = replay::hardened_engine();
    let host = Rc::new(RefCell::new(ReplayHost::new(Vec::new())));
    let run = replay::run_with_host(&mut engine, &module, &fixture, host);
    assert_eq!(
        run.passes(&fixture),
        Err(r#"answer {"n":3} is not {"n":2}"#.into())
    );
}

/// Seed (a): a bundle that is missing, or has one byte changed, fails the matrix run before
/// any row is measured, compared or written.
#[test]
fn a_missing_or_tampered_bundle_fails_the_run() {
    use sha2::Digest;
    let digest: String = sha2::Sha256::digest(STAND_IN.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let fixture = Fixture {
        sha256: digest,
        ..stand_in(STAND_IN_OPERATION, STAND_IN_ANSWER)
    };
    struct TempBundles(std::path::PathBuf);
    impl Drop for TempBundles {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut seq = 0u64;
    let bundles = loop {
        let candidate = std::env::temp_dir().join(format!(
            "sdk-matrix-bundles-{}-{stamp}-{seq}",
            std::process::id()
        ));
        match std::fs::create_dir(&candidate) {
            Ok(()) => break TempBundles(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => seq += 1,
            Err(err) => panic!("create exclusive temp dir {}: {err}", candidate.display()),
        }
    };
    let missing = ledger::measure(std::slice::from_ref(&fixture), &bundles.0)
        .expect_err("a missing bundle fails the run");
    assert!(missing.contains("stand-in.mjs"), "{missing}");
    let mut tampered = STAND_IN.as_bytes().to_vec();
    tampered[10] ^= 1;
    std::fs::write(bundles.0.join("stand-in.mjs"), &tampered).unwrap();
    let refused = ledger::measure(std::slice::from_ref(&fixture), &bundles.0)
        .expect_err("tampering fails the run");
    assert!(refused.contains("is not the matrix's"), "{refused}");
    std::fs::write(bundles.0.join("stand-in.mjs"), STAND_IN).unwrap();
    assert_eq!(
        ledger::load_bundle(&fixture, &bundles.0),
        Ok(STAND_IN.into())
    );
}

/// Seed (d): a profile that evaluates strings, or leaves intrinsics mutable, is refused.
#[test]
fn the_hardened_profile_refuses_eval_and_mutable_intrinsics() {
    assert_eq!(burst::check_hardened(replay::hardened_config()), Ok(()));
    let with_eval = EngineConfig {
        disable_eval: false,
        ..replay::hardened_config()
    };
    let refused = burst::check_hardened(with_eval).expect_err("eval is refused");
    assert!(
        refused.contains("eval: eval() requires linking")
            && !refused.contains("Function")
            && !refused.contains("constructor"),
        "{refused}"
    );
    let unfrozen = EngineConfig {
        freeze_intrinsics: false,
        ..replay::hardened_config()
    };
    let refused = burst::check_hardened(unfrozen).expect_err("mutable intrinsics are refused");
    assert!(refused.contains("Array.prototype"), "{refused}");
}

/// A 20-call burst of the stand-in matches fresh evaluation call for call, and of the
/// module-state probe at two sizes eightfold apart spends the same per-call cost.
#[test]
fn a_burst_of_twenty_matches_fresh_evaluation() {
    let fixture = stand_in(STAND_IN_OPERATION, STAND_IN_ANSWER);
    let module = replay::compile(STAND_IN, &fixture.operation, &units(), "").unwrap();
    let fresh = replay::compile(STAND_IN, &fixture.operation, &units(), replay::FRESH).unwrap();
    let measured =
        burst::run(&fixture, &module, &fresh, 20, &stand_in_trace).expect("the burst holds");
    assert!(measured.template_eligible, "{measured:?}");
    assert_eq!(
        (measured.template_resets, measured.fresh_fallbacks),
        (20, 0)
    );

    let tally = tally_fixture("return sdk.tally();");
    let module = replay::compile(STAND_IN, &tally.operation, &units(), "").unwrap();
    let fresh = replay::compile(STAND_IN, &tally.operation, &units(), replay::FRESH).unwrap();
    let small = burst::run(&tally, &module, &fresh, 4, &Vec::new).expect("4 calls hold");
    let large = burst::run(&tally, &module, &fresh, 32, &Vec::new).expect("32 calls hold");
    assert_eq!(
        (small.fuel, small.charged_bytes),
        (large.fuel, large.charged_bytes)
    );
    assert_eq!((large.template_captures, large.template_resets), (1, 32));
}

/// The entry of a [`burst::retained_vm_runs`] double running `operation` over `bundle`.
fn retained_module(bundle: &str, operation: &str) -> exact_js_api::CompiledModule {
    let entry = format!(
        "import * as sdk from \"./bundle.mjs\";\n\
         globalThis.retainedCall = () => JSON.stringify((() => {{ {operation} }})());\n"
    );
    exact_js_ibex_compile::compile_module_graph(
        "retained.mjs",
        &[
            ("retained.mjs", entry.as_str()),
            ("./bundle.mjs", bundle),
            ("@fixture/bell", "export const silence = () => undefined;"),
        ],
    )
    .expect("the retained double compiles")
}

fn fresh_runs(bundle: &str, fixture: &Fixture, calls: usize) -> Vec<replay::Run> {
    let fresh = replay::compile(bundle, &fixture.operation, &units(), replay::FRESH).unwrap();
    (0..calls)
        .map(|_| replay::run(&mut replay::hardened_engine(), &fresh, fixture, Vec::new()))
        .collect()
}

/// Seed (c): a carrier that keeps one VM across 20 calls of the same module and operation
/// is refused at call 2, where module and global state first show; the engine's own burst
/// of the same operation passes.
#[test]
fn a_retained_vm_is_refused_at_its_second_call() {
    let tally = tally_fixture("return sdk.tally();");
    let fresh = fresh_runs(STAND_IN, &tally, 20);
    let retained = burst::retained_vm_runs(&retained_module(STAND_IN, &tally.operation), 20);
    let failures = burst::check_calls(&tally, &retained, &fresh);
    assert!(
        failures[0].starts_with(r#"call 2: answer {"calls":2,"marker":2}"#),
        "{failures:?}"
    );
    assert!(failures
        .iter()
        .all(|failure| !failure.starts_with("call 1:")));
    let module = replay::compile(STAND_IN, &tally.operation, &units(), "").unwrap();
    let mut engine = replay::hardened_engine();
    let honest: Vec<_> = (0..20)
        .map(|_| replay::run(&mut engine, &module, &tally, Vec::new()))
        .collect();
    assert!(burst::check(&tally, &honest, &fresh, &engine).is_ok());
}

/// A module that fills a cache on its first call only, so a retained VM answers every call
/// alike and fresh evaluation agrees, but calls `2..N` spend less fuel than call 1.
const WARM: &str = r#"
let memo = null;
export function warm() {
  if (memo === null) { let sum = 0; for (let i = 0; i < 4096; i++) sum += i; memo = sum; }
  return { calls: 1, marker: 1 };
}
"#;

/// Seed (c), by cost alone: a retained VM whose only difference is a warm cache after call
/// 1 is refused by call 1's fuel, which a check of calls `2..N` alone would accept.
#[test]
fn a_warm_cache_that_only_the_first_call_fills_is_refused() {
    let warm = tally_fixture("return sdk.warm();");
    let fresh = fresh_runs(WARM, &warm, 20);
    let retained = burst::retained_vm_runs(&retained_module(WARM, &warm.operation), 20);
    // The retained heap also grows from call to call, which the check refuses as well.
    let failures: Vec<_> = burst::check_calls(&warm, &retained, &fresh)
        .into_iter()
        .filter(|failure| !failure.contains("charged bytes"))
        .collect();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].starts_with("call 1: fuel and pumps"),
        "{failures:?}"
    );
    assert!(retained[0].fuel > retained[1].fuel);
    let module = replay::compile(WARM, &warm.operation, &units(), "").unwrap();
    let fresh_module = replay::compile(WARM, &warm.operation, &units(), replay::FRESH).unwrap();
    burst::run(&warm, &module, &fresh_module, 20, &Vec::new).expect("the engine's burst holds");
}

/// Seed (c): the host's trace position carried over from one call to the next is refused.
#[test]
fn a_host_shared_across_a_burst_is_refused() {
    let fixture = stand_in(STAND_IN_OPERATION, STAND_IN_ANSWER);
    let module = replay::compile(STAND_IN, &fixture.operation, &units(), "").unwrap();
    let mut engine = replay::hardened_engine();
    let shared = Rc::new(RefCell::new(ReplayHost::new(stand_in_trace())));
    let runs: Vec<_> = (0..2)
        .map(|_| replay::run_with_host(&mut engine, &module, &fixture, shared.clone()))
        .collect();
    let fresh_module =
        replay::compile(STAND_IN, &fixture.operation, &units(), replay::FRESH).unwrap();
    let fresh: Vec<_> = (0..2)
        .map(|_| {
            replay::run(
                &mut replay::hardened_engine(),
                &fresh_module,
                &fixture,
                stand_in_trace(),
            )
        })
        .collect();
    let refused =
        burst::check(&fixture, &runs, &fresh, &engine).expect_err("a shared host is refused");
    assert!(
        refused.contains("call 2: TypeError: request past the trace's end"),
        "{refused}"
    );
}

/// A call made without a turn host, or on an engine opened without one, is refused.
#[test]
fn the_turn_host_is_present_only_when_asked_for() {
    let tally = tally_fixture("return typeof __exact_turn_host;");
    let module = replay::compile(STAND_IN, &tally.operation, &units(), "").unwrap();
    let mut plain = exact_js_ibex::IbexEngine::new(replay::hardened_config()).unwrap();
    let outcome =
        exact_js_api::JsEngine::call_stateless(&mut plain, &module, replay::RUN, &[], None)
            .expect("a call without a turn host runs");
    let text = exact_plan::Value::from_bytes(&outcome.value_bytes).unwrap();
    assert_eq!(text.text(), r#""undefined""#);
    let host = Rc::new(RefCell::new(ReplayHost::new(Vec::new())));
    let turn = exact_js_ibex::TurnCall {
        host,
        pump: replay::PUMP.into(),
        entropy_seed: Some(0),
    };
    let refused = plain.call_with_turn_host(&module, replay::RUN, &[], None, &turn);
    assert!(refused.is_err());

    let fetching = tally_fixture(r#"await fetch("https://fixture.invalid/"); return 1;"#);
    let module = replay::compile(STAND_IN, &fetching.operation, &units(), "").unwrap();
    let mut engine = replay::hardened_engine();
    let fault =
        exact_js_api::JsEngine::call_stateless(&mut engine, &module, replay::RUN, &[], None)
            .expect_err("a request without a turn host throws");
    assert!(fault.to_string().contains("no turn host"), "{fault}");
}

/// A pending call on a module that exports no pump fails with the export's name.
#[test]
fn a_pending_call_without_a_pump_export_names_it() {
    let module = exact_js_ibex_compile::compile_module_graph(
        "m.mjs",
        &[(
            "m.mjs",
            "export async function run() { await new Promise(() => {}); }",
        )],
    )
    .unwrap();
    let host = Rc::new(RefCell::new(ReplayHost::new(Vec::new())));
    let turn = exact_js_ibex::TurnCall {
        host,
        pump: "pump".into(),
        entropy_seed: Some(0),
    };
    let fault = replay::hardened_engine()
        .call_with_turn_host(&module, "run", &[], None, &turn)
        .expect_err("a missing pump is refused");
    assert!(
        fault.to_string().contains("no pump function `pump`"),
        "{fault}"
    );
}

/// A call whose only completion the host never fires ends unsettled after one empty pump.
#[test]
fn a_call_left_pending_by_its_host_is_refused_as_unsettled() {
    let fixture = tally_fixture("await new Promise(resolve => setTimeout(resolve, 10)); return 1;");
    let module = replay::compile(STAND_IN, &fixture.operation, &units(), "").unwrap();
    let trace = vec![serde_json::json!(
        {"op": "timer.schedule", "id": 1, "delay": 10, "reply": {"fire": false}}
    )];
    let mut engine = replay::hardened_engine();
    let run = replay::run(&mut engine, &module, &fixture, trace);
    let fault = run.answer.expect_err("a pending call is refused");
    assert!(fault.contains("unsettled Promise"), "{fault}");
    assert_eq!((run.host, run.pumps), (Ok(()), 1));
}

/// With the `Intl` capabilities installed as well, the turn host's slot is bound beside
/// them on every template reset, and each call still matches the stand-in's trace.
#[cfg(feature = "intl")]
#[test]
fn the_turn_host_binds_beside_the_intl_capabilities() {
    use exact_js_intl_pack::{pack_base, PackFilter};
    let blob = pack_base(&PackFilter {
        locales: Some(&["en-US"]),
        calendars: Some(&["gregory"]),
    })
    .expect("pack en-US");
    let operation =
        format!("const n = new Intl.NumberFormat(\"en-US\").format(1234); {STAND_IN_OPERATION}");
    let fixture = stand_in(&operation, STAND_IN_ANSWER);
    let module = replay::compile(STAND_IN, &fixture.operation, &units(), "").unwrap();
    let mut engine = exact_js_ibex::IbexEngine::new(replay::hardened_config())
        .unwrap()
        .with_fixed_now_ms(0)
        .with_intl_postcard(&blob)
        .unwrap()
        .with_turn_host();
    for _ in 0..3 {
        let run = replay::run(&mut engine, &module, &fixture, stand_in_trace());
        assert_eq!((run.passes(&fixture), run.used_template), (Ok(()), true));
    }
}

#[test]
#[ignore = "needs S2_BUNDLES: the pinned bundles built by js/ibex/sdk-matrix/bundle.mjs"]
fn pinned_sdk_matrix_on_ibex3() {
    ledger::run_matrix();
}

/// The checked-in ledger holds fourteen passes. `protobuf` alone stops, by design: its
/// encoder generates code with the `Function` constructor, which the hardened profile refuses.
#[test]
fn the_ledger_holds_fourteen_passes_and_protobuf_refused_by_design() {
    let recorded = ledger::recorded();
    let names: Vec<&str> = recorded
        .fixture
        .iter()
        .map(|row| row.name.as_str())
        .collect();
    let matrix = replay::matrix();
    let pinned: Vec<&str> = matrix.bundle.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, pinned);
    assert_eq!(
        recorded.fixture.len(),
        15,
        "expected 15 pinned SDK fixtures"
    );
    let passed = recorded
        .fixture
        .iter()
        .filter(|row| row.status == "pass")
        .count();
    assert_eq!(passed, 14, "expected 14 passing SDK fixtures");
    let stopped: Vec<(&str, &str, &str)> = recorded
        .fixture
        .iter()
        .filter(|row| row.status != "pass")
        .map(|row| (row.name.as_str(), row.status.as_str(), row.stop.as_str()))
        .collect();
    assert_eq!(stopped.len(), 1, "{stopped:#?}");
    assert_eq!((stopped[0].0, stopped[0].1), ("protobuf", "stop"));
    assert!(
        stopped[0].2.starts_with(
            "run: TypeError: Function constructor is disabled in capability-safe mode"
        ),
        "{stopped:#?}"
    );
    for name in ["effect", "rpc"] {
        let row = recorded
            .fixture
            .iter()
            .find(|row| row.name == name)
            .unwrap();
        assert_eq!(
            (row.status.as_str(), row.burst_calls),
            ("pass", 20),
            "{name}"
        );
    }
}

/// Seed: a run that regresses `effect` to its previous compile stop, or changes `rpc`'s fuel
/// by one, or loses the last fixture, is refused by the ledger comparison, naming each.
#[test]
fn a_regressed_run_is_refused_by_the_ledger() {
    let recorded = ledger::recorded();
    assert_eq!(
        ledger::differences(&recorded, &recorded),
        Vec::<String>::new()
    );
    let mut regressed = recorded.clone();
    for row in &mut regressed.fixture {
        match row.name.as_str() {
            "effect" => {
                row.status = "stop".into();
                row.stop = "compile: invalid bytecode: ibex-compile failed for fixture.mjs: \
                            missing captured binding"
                    .into();
                row.fuel = 0;
                row.burst_calls = 0;
            }
            "rpc" => row.fuel += 1,
            _ => {}
        }
    }
    let lost = regressed.fixture.pop().unwrap();
    let named: Vec<String> = ledger::differences(&recorded, &regressed)
        .iter()
        .map(|line| line.split(':').next().unwrap().to_owned())
        .collect();
    assert_eq!(named, ["effect", "rpc", lost.name.as_str()]);
}

/// The pinned ibex3 compiles and runs class field initializers that capture a binding from
/// outside the function holding the class: an arrow, a nested function, and a static block
/// of a class nested in a field. The previous pin refused each (`missing captured binding`),
/// which stopped the effect and rpc fixtures at compile time.
#[test]
fn pinned_ibex_compile_runs_class_field_captures() {
    let source = r#"const g = 1;
export function m() {
  const C = class {
    a = () => g;
    b = function () { return g + 10; };
    c = class { static s; static { this.s = g + 100; } };
  };
  const o = new C();
  return o.a() + o.b() + o.c.s;
}
"#;
    let module = exact_js_ibex_compile::compile_module_graph("m.mjs", &[("m.mjs", source)])
        .expect("the pinned compiler compiles the captures");
    let mut engine = exact_js_ibex::IbexEngine::new(replay::hardened_config()).unwrap();
    let outcome = exact_js_api::JsEngine::call_stateless(&mut engine, &module, "m", &[], None)
        .expect("the captures run");
    assert_eq!(
        exact_plan::Value::from_bytes(&outcome.value_bytes).unwrap(),
        exact_plan::Value::Number(113.0)
    );
}

/// The pinned ibex3's `URL` keeps `href` when `protocol` is set, so the replay platform
/// swaps a socket URL's scheme in its text. A pin that updates `href` fails this test.
#[test]
fn pinned_ibex_url_keeps_href_when_its_protocol_is_set() {
    let fixture = tally_fixture(
        r#"const url = new URL("https://fixture.invalid/sync"); url.protocol = "wss:"; return url.href;"#,
    );
    let module = replay::compile(STAND_IN, &fixture.operation, &units(), "").unwrap();
    let run = replay::run(
        &mut replay::hardened_engine(),
        &module,
        &fixture,
        Vec::new(),
    );
    assert_eq!(run.answer, Ok(r#""https://fixture.invalid/sync""#.into()));
}

/// A request whose package sends `signal` when the realm has `AbortController`, as urql's
/// fetch exchange does, against a trace node recorded without one.
const SIGNAL_OPERATION: &str = r#"const init = {};
if (typeof AbortController !== "undefined") init.signal = new AbortController().signal;
const response = await fetch("https://fixture.invalid/abort", init);
return Number(await response.text());"#;

const SIGNAL_TRACE: &str = r#"{"op":"fetch","method":"GET","url":"https://fixture.invalid/abort","headers":[],"body":null,"reply":{"status":200,"headers":[],"body":"7"}}"#;

fn run_signal(engine: &mut exact_js_ibex::IbexEngine) -> Result<(), String> {
    let trace: Vec<Json> = vec![serde_json::from_str(SIGNAL_TRACE).unwrap()];
    let fixture = Fixture {
        name: "signal".into(),
        sha256: String::new(),
        answer: "7".into(),
        operation: SIGNAL_OPERATION.into(),
        host_replies: vec![r#"{"op":"fetch","status":200,"headers":[],"body":"7"}"#.into()],
    };
    let module = replay::compile(STAND_IN, &fixture.operation, &units(), "").unwrap();
    replay::run(engine, &module, &fixture, trace).passes(&fixture)
}

/// The replay realm has none of the web-event globals node's recording context lacks, so a
/// package that sends a signal only when `AbortController` exists sends what node sent.
/// Seed: the same call on an engine that keeps them (the default realm, where they are locked
/// down and cannot be deleted) is refused at the request's `signal` field.
#[test]
fn the_replay_realm_lacks_the_web_events_node_recorded_without() {
    let fixture = tally_fixture(
        r#"return ["AbortController", "AbortSignal", "EventTarget", "Event", "DOMException"]
             .map(name => `${name} ${typeof globalThis[name]}`);"#,
    );
    // On a template reset and on fresh evaluation (a top level that reads the clock) alike.
    for (top_level, template) in [("", true), (replay::FRESH, false)] {
        let module = replay::compile(STAND_IN, &fixture.operation, &units(), top_level).unwrap();
        let run = replay::run(
            &mut replay::hardened_engine(),
            &module,
            &fixture,
            Vec::new(),
        );
        assert_eq!(run.used_template, template);
        assert_eq!(
            run.answer,
            Ok(r#"["AbortController undefined","AbortSignal undefined","EventTarget undefined","Event undefined","DOMException undefined"]"#.into())
        );
    }
    assert_eq!(run_signal(&mut replay::hardened_engine()), Ok(()));

    let mut with_events = exact_js_ibex::IbexEngine::new(replay::hardened_config())
        .unwrap()
        .with_fixed_now_ms(0)
        .with_turn_host();
    let refused = run_signal(&mut with_events).expect_err("a signal node never sent is refused");
    assert!(
        refused.contains(r#"field `signal`: node sent absent, this run sent "pending""#),
        "{refused}"
    );
    let held = tally_fixture(
        r#"return ["AbortController", "AbortSignal", "EventTarget"].map(name => {
             const held = Object.getOwnPropertyDescriptor(globalThis, name);
             try { delete globalThis[name]; return `${name} deleted`; }
             catch (error) { return `${name} ${held.configurable} ${held.writable} ${error.name}`; }
           });"#,
    );
    let module = replay::compile(STAND_IN, &held.operation, &units(), "").unwrap();
    let run = replay::run(&mut with_events, &module, &held, Vec::new());
    assert_eq!(
        run.answer,
        Ok(r#"["AbortController false false TypeError","AbortSignal false false TypeError","EventTarget false false TypeError"]"#.into())
    );
}

/// A template reset charges the same fuel for the first pumped call as for later ones.
#[test]
fn pumped_calls_spend_equal_fuel_from_the_first_call() {
    let fixture = tally_fixture("return await sdk.quiet();");
    let module = replay::compile(STAND_IN, &fixture.operation, &units(), "").unwrap();
    let mut engine = replay::hardened_engine();
    let fuel: Vec<u64> = (0..3)
        .map(|_| {
            replay::run(
                &mut engine,
                &module,
                &fixture,
                stand_in_trace()[7..].to_vec(),
            )
            .fuel
        })
        .collect();
    assert!(
        fuel[0] > exact_js_ibex::PUMP_FUEL && fuel[0] == fuel[1] && fuel[1] == fuel[2],
        "expected call 1 == call 2 == call 3 above PUMP_FUEL: {fuel:?}"
    );
}
