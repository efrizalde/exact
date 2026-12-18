//! A stateless burst (LLP 1208 D5 Bar 5) and the hardened profile's own check.
//!
//! Cost law of a burst of `N` calls of one fixture on one engine: one module evaluation and
//! one template capture (an eligible module) or `N` fresh evaluations (an ineligible one),
//! `N` template resets or none, the same pumps on every call, the same fuel on calls `2..N`
//! and no more on call 1 (so a warm cache that only the first call fills is refused), the
//! same charged bytes
//! on calls `2..N`, and each call's answer, host effects, console lines and entropy draws
//! equal to a fresh evaluation's.
use super::replay::{self, Fixture, ReplayHost, Run};
use exact_js_api::{CompiledModule, EngineConfig};
use exact_js_ibex::{IbexEngine, TurnCall};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// What a burst measured.
#[derive(Clone, Debug)]
pub struct Burst {
    pub calls: usize,
    pub template_eligible: bool,
    pub template_captures: u64,
    pub template_resets: u64,
    pub fresh_fallbacks: u64,
    pub fuel: u64,
    pub charged_bytes: usize,
    pub median: Duration,
    pub max: Duration,
    pub fresh_median: Duration,
}

/// Every way `runs` (one carrier's burst) differs from `fresh` (one fresh evaluation per
/// call) or from its own call 2's cost.
pub fn check_calls(fixture: &Fixture, runs: &[Run], fresh: &[Run]) -> Vec<String> {
    let mut failures = Vec::new();
    let steady = runs.get(1).unwrap_or(&runs[0]);
    for (index, run) in runs.iter().enumerate() {
        let call = index + 1;
        if let Err(why) = run.passes(fixture) {
            failures.push(format!("call {call}: {why}"));
        }
        if run.effects() != fresh[index].effects() {
            failures.push(format!(
                "call {call}: {:?} differs from a fresh evaluation's {:?}",
                run.effects(),
                fresh[index].effects()
            ));
        }
        // A first call can spend less fuel. Spending more would hide a cache
        // whose first call does work skipped by later calls.
        let fuel_differs = if index == 0 {
            run.fuel > steady.fuel
        } else {
            run.fuel != steady.fuel
        };
        if fuel_differs || run.pumps != steady.pumps {
            failures.push(format!(
                "call {call}: fuel and pumps {:?} differ from call 2's {:?}",
                (run.fuel, run.pumps),
                (steady.fuel, steady.pumps)
            ));
        }
        // The first call's VM is a new shell, so its heap is not yet the steady one.
        if index > 0 && run.charged_bytes != steady.charged_bytes {
            failures.push(format!(
                "call {call}: charged bytes {} differ from call 2's {}",
                run.charged_bytes, steady.charged_bytes
            ));
        }
    }
    failures
}

/// Check `runs` (one engine's burst) against `fresh` (one fresh evaluation per call) and
/// the engine's counters. Every failure is listed.
pub fn check(
    fixture: &Fixture,
    runs: &[Run],
    fresh: &[Run],
    engine: &IbexEngine,
) -> Result<Burst, String> {
    let mut failures = check_calls(fixture, runs, fresh);
    let steady = runs.get(1).unwrap_or(&runs[0]);
    let n = runs.len() as u64;
    let eligible = engine.template_captures() == 1;
    let counters = (
        engine.template_captures(),
        engine.template_resets(),
        engine.fresh_fallbacks(),
    );
    let expected = if eligible { (1, n, 0) } else { (0, 0, n) };
    if counters != expected {
        failures.push(format!(
            "captures, resets and fresh evaluations {counters:?} are not {expected:?}"
        ));
    }
    if runs.iter().any(|run| run.used_template != eligible) {
        failures.push("a call left the burst's evaluation path".into());
    }
    if fresh.iter().any(|run| run.used_template) {
        failures.push("a fresh reference call used a template".into());
    }
    if exact_js_api::JsEngine::live_vm_count(engine) > 1 {
        failures.push("more than one VM is live after the burst".into());
    }
    if !failures.is_empty() {
        return Err(failures.join("\n"));
    }
    Ok(Burst {
        calls: runs.len(),
        template_eligible: eligible,
        template_captures: counters.0,
        template_resets: counters.1,
        fresh_fallbacks: counters.2,
        fuel: steady.fuel,
        charged_bytes: steady.charged_bytes,
        median: median(runs),
        max: runs.iter().map(|run| run.wall).max().unwrap_or_default(),
        fresh_median: median(fresh),
    })
}

fn median(runs: &[Run]) -> Duration {
    let mut walls: Vec<_> = runs.iter().map(|run| run.wall).collect();
    walls.sort();
    walls.get(walls.len() / 2).copied().unwrap_or_default()
}

/// Run `calls` calls of `module` on one hardened engine, and one call of `fresh_module` (the
/// same graph with a clock read at its top level) on its own engine per call, each with a
/// fresh replay host of `trace()`, then check them.
pub fn run(
    fixture: &Fixture,
    module: &CompiledModule,
    fresh_module: &CompiledModule,
    calls: usize,
    trace: &dyn Fn() -> Vec<serde_json::Value>,
) -> Result<Burst, String> {
    let mut engine = replay::hardened_engine();
    let runs: Vec<Run> = (0..calls)
        .map(|_| replay::run(&mut engine, module, fixture, trace()))
        .collect();
    let fresh: Vec<Run> = (0..calls)
        .map(|_| {
            let mut engine = replay::hardened_engine();
            replay::run(&mut engine, fresh_module, fixture, trace())
        })
        .collect();
    check(fixture, &runs, &fresh, &engine)
}

/// The probe the hardened check runs: it lists each way the realm is not the hardened
/// profile's. Strings must be refused by the profile itself, not because no compiler is
/// linked.
pub const PROBE: &str = r#"
export function probe() {
    const holes = [];
    const refused = (name, run, reason) => {
        try { run(); holes.push(name); }
        catch (error) { if (!String(error.message).includes(reason)) holes.push(name + ": " + error.message); }
    };
    refused("eval", () => (0, eval)("1"), "capability-lockdown mode");
    refused("Function", () => Function("return 1"), "capability-safe mode");
    refused("constructor", () => (function () {}).constructor("return 1"), "capability-safe mode");
    if (!Object.isFrozen(Array.prototype)) holes.push("Array.prototype");
    if (!Object.isFrozen(Object.prototype)) holes.push("Object.prototype");
    if (Date.now() !== 0) holes.push("clock");
    return holes.join(",");
}
"#;

/// Refuses a profile that lets the probe evaluate strings, mutate intrinsics or read a clock
/// other than the Unix epoch, on a turn-host engine called through its turn host: on the
/// call that captures a template, the call that resets from it, and a fresh evaluation (a
/// top level that reads the clock).
pub fn check_hardened(config: EngineConfig) -> Result<(), String> {
    let mut holes = Vec::new();
    for (top_level, paths) in [
        ("", ["capture", "reset"]),
        ("const openedAt = Date.now();", ["fresh", "fresh"]),
    ] {
        let source = format!("{top_level}\n{PROBE}");
        let module =
            exact_js_ibex_compile::compile_module_graph("probe.mjs", &[("probe.mjs", &source)])
                .map_err(|fault| fault.to_string())?
                .with_grants(exact_js_api::StatelessGrants::CLOCK);
        let mut engine = IbexEngine::new(config.clone())
            .map_err(|fault| fault.to_string())?
            .with_fixed_now_ms(0)
            .with_turn_host();
        for path in paths {
            let turn = TurnCall {
                host: Rc::new(RefCell::new(ReplayHost::new(Vec::new()))),
                pump: replay::PUMP.into(),
                entropy_seed: Some(0),
            };
            let outcome = engine
                .call_with_turn_host(&module, "probe", &[], None, &turn)
                .map_err(|fault| format!("{path}: {fault}"))?;
            if engine.last_used_template() != (path != "fresh") {
                return Err(format!("{path}: the call took the other evaluation path"));
            }
            let found = exact_plan::Value::from_bytes(&outcome.value_bytes)
                .map_err(|error| format!("{error:?}"))?
                .text()
                .to_string();
            if !found.is_empty() {
                holes.push(format!("{path}: {found}"));
            }
        }
    }
    if holes.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the hardened profile lets through: {}",
            holes.join("; ")
        ))
    }
}

/// A double of a carrier that keeps one realm for all its calls: `entry` (whose top level
/// sets `globalThis.retainedCall`) is evaluated once on one VM and each call runs
/// `retainedCall()` there, each read as a [`Run`] with the fuel it spent.
pub fn retained_vm_runs(module: &CompiledModule, calls: usize) -> Vec<Run> {
    use ibex_vm::{Vm, VmConfig};
    let mut vm = Vm::new(VmConfig {
        fuel_budget: 50_000_000,
        ..VmConfig::default()
    })
    .expect("a VM opens");
    vm.run_module(module.bytes.clone())
        .expect("the module evaluates");
    vm.drain_microtasks().expect("its top level settles");
    (0..calls)
        .map(|_| {
            let before = vm.fuel_spent();
            let started = Instant::now();
            let value = vm.call_global("retainedCall", &[]).expect("the call runs");
            let ptr = value
                .as_ptr()
                .filter(|_| value.is_string())
                .expect("the call answers text");
            let answer = unsafe { ibex_vm::string::heap_string_to_rust(&vm.heap, ptr) };
            Run {
                answer: Ok(answer),
                host: Ok(()),
                replies_match: true,
                console: Vec::new(),
                entropy_draws: 0,
                pumps: 0,
                fuel: vm.fuel_spent() - before,
                charged_bytes: vm.heap.charged_bytes(),
                used_template: true,
                wall: started.elapsed(),
            }
        })
        .collect()
}
