//! The turn host's own contract on `IbexEngine`: a queued microtask's throw fails the call,
//! a pump that never stops ends in `TurnTimeout`, a host its caller holds is refused without
//! a panic, the engine holds no host once a call returns, and the call's entropy is the
//! session's unless the call names a seed.
use exact_js_api::{CompiledModule, EngineConfig, JsEngine, RuntimeFault};
use exact_js_ibex::{IbexEngine, TurnCall, TurnHost};
use std::cell::RefCell;
use std::rc::Rc;

/// Answers every request with `op:text`, or refuses one whose op is `refuse`.
struct Echo;

impl TurnHost for Echo {
    fn request(&mut self, op: &str, text: &str) -> Result<String, String> {
        if op == "refuse" {
            return Err("refused by the host".into());
        }
        Ok(format!("{op}:{text}"))
    }
}

fn module(source: &str) -> CompiledModule {
    exact_js_ibex_compile::compile_module_graph("m.mjs", &[("m.mjs", source)])
        .expect("the module compiles")
}

fn config(runaway_timeout_ms: u64) -> EngineConfig {
    EngineConfig {
        runaway_timeout_ms,
        ..super::replay::hardened_config()
    }
}

fn engine(config: EngineConfig) -> IbexEngine {
    IbexEngine::new(config)
        .expect("the engine opens")
        .with_fixed_now_ms(0)
        .with_turn_host()
}

fn turn(seed: Option<u64>) -> TurnCall {
    TurnCall {
        host: Rc::new(RefCell::new(Echo)),
        pump: "pump".into(),
        entropy_seed: seed,
    }
}

fn number(outcome: &exact_js_api::CallOutcome) -> String {
    exact_plan::Value::from_bytes(&outcome.value_bytes)
        .expect("the reply decodes")
        .text()
        .to_string()
}

/// An export that returns a value while a microtask it queued throws fails the call, as a
/// call without a turn host does.
#[test]
fn a_queued_microtask_that_throws_fails_the_call() {
    let module = module(
        "export function run() { queueMicrotask(() => { throw new Error(\"queued boom\"); }); return 1; }",
    );
    let fault = engine(config(0))
        .call_with_turn_host(&module, "run", &[], None, &turn(Some(0)))
        .expect_err("the queued throw fails the call");
    assert!(
        matches!(&fault, RuntimeFault::RuntimeError { detail, .. } if detail.contains("queued boom")),
        "{fault:?}"
    );
    let plain = engine(config(0))
        .call_stateless(&module, "run", &[], None)
        .expect_err("a call without a turn host fails alike");
    assert_eq!(fault, plain);
}

/// A pump that is a bound native function returns `true` forever and runs no bytecode; the
/// turn still ends in `TurnTimeout`, by fuel with no deadline and by the deadline with one.
#[test]
fn a_pump_that_never_stops_ends_in_turn_timeout() {
    let module = module(
        "export const pump = Boolean.bind(null, 1);\n\
         export async function run() { await new Promise(() => {}); }",
    );
    let mut by_fuel = engine(config(0));
    let fault = by_fuel
        .call_with_turn_host(&module, "run", &[], None, &turn(Some(0)))
        .expect_err("fuel ends the pumps");
    assert_eq!(fault, RuntimeFault::TurnTimeout { timeout_ms: 0 });
    let bound = 50_000_000 / exact_js_ibex::PUMP_FUEL;
    assert!(
        by_fuel.last_pumps() < bound && by_fuel.last_pumps() > bound / 2,
        "{} pumps",
        by_fuel.last_pumps()
    );
    let mut by_deadline = engine(config(50));
    let fault = by_deadline
        .call_with_turn_host(&module, "run", &[], None, &turn(Some(0)))
        .expect_err("the deadline ends the pumps");
    assert_eq!(fault, RuntimeFault::TurnTimeout { timeout_ms: 50 });
    assert!(by_deadline.last_pumps() > 0);
}

/// A request made while the caller holds the host's borrow throws a `TypeError` the guest
/// sees, and the call fails with it; nothing panics, and the engine answers the next call.
#[test]
fn a_host_its_caller_holds_is_refused_without_a_panic() {
    let module = module("export function run() { return __exact_turn_host(\"op\", \"text\"); }");
    let mut engine = engine(config(0));
    let host = Rc::new(RefCell::new(Echo));
    let call = TurnCall {
        host: host.clone(),
        pump: "pump".into(),
        entropy_seed: Some(0),
    };
    let held = host.borrow_mut();
    let fault = engine
        .call_with_turn_host(&module, "run", &[], None, &call)
        .expect_err("a held host is refused");
    assert!(
        fault.to_string().contains("borrowed by its caller"),
        "{fault}"
    );
    drop(held);
    let outcome = engine
        .call_with_turn_host(&module, "run", &[], None, &call)
        .expect("a released host answers");
    assert_eq!(number(&outcome), "op:text");
}

/// Once a call returns, by an answer or a fault, the engine holds no reference to its host,
/// on the call that captures a template and on the calls that reset from it.
#[test]
fn the_engine_releases_the_host_when_a_call_returns() {
    let module = module(
        "export function run() { return __exact_turn_host(\"op\", \"text\"); }\n\
         export function refused() { return __exact_turn_host(\"refuse\", \"\"); }",
    );
    let mut engine = engine(config(0));
    for call in 1..=3 {
        let turn = turn(Some(0));
        let outcome = engine.call_with_turn_host(&module, "run", &[], None, &turn);
        assert_eq!(number(&outcome.expect("the call answers")), "op:text");
        assert!(engine.last_used_template(), "call {call} kept the template");
        assert_eq!(Rc::strong_count(&turn.host), 1, "call {call}");
        let fault = engine
            .call_with_turn_host(&module, "refused", &[], None, &turn)
            .expect_err("the host's refusal fails the call");
        assert!(fault.to_string().contains("refused by the host"), "{fault}");
        assert_eq!(Rc::strong_count(&turn.host), 1, "call {call}, refused");
    }
    let fault = JsEngine::call_stateless(&mut engine, &module, "run", &[], None)
        .expect_err("a later call without a turn host reaches none");
    assert!(fault.to_string().contains("no turn host"), "{fault}");
}

/// Without a seed a call draws the engine's session stream, which goes on from call to
/// call as a call without a turn host's does; with a seed each call draws the same values.
#[test]
fn a_call_draws_the_session_stream_unless_it_names_a_seed() {
    let module = module("export function run() { return String(Math.random()); }")
        .with_grants(exact_js_api::StatelessGrants::CRYPTO_RANDOM);
    let seeded = EngineConfig {
        agent_seed: Some(7),
        ..config(0)
    };
    let mut engine = engine(seeded.clone());
    let session: Vec<String> = (0..2)
        .map(|_| {
            number(
                &engine
                    .call_with_turn_host(&module, "run", &[], None, &turn(None))
                    .unwrap(),
            )
        })
        .collect();
    assert_ne!(session[0], session[1]);
    let mut plain = IbexEngine::new(seeded).unwrap().with_fixed_now_ms(0);
    let stateless: Vec<String> = (0..2)
        .map(|_| number(&plain.call_stateless(&module, "run", &[], None).unwrap()))
        .collect();
    assert_eq!(session, stateless);

    let replayed: Vec<String> = (0..2)
        .map(|_| {
            number(
                &engine
                    .call_with_turn_host(&module, "run", &[], None, &turn(Some(0)))
                    .unwrap(),
            )
        })
        .collect();
    assert_eq!(replayed, ["0.5634451882632473", "0.5634451882632473"]);
}
