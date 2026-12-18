//! Unit tests that read carrier state integration tests cannot reach: the pooled VM's atom
//! table, its fuel after a fault, and a template reset's per-call fuel.

use super::*;
use crate::web_events::install_web_events;
use exact_js_ibex_compile::compile_module;
use exact_js_value::Shape;
use exact_plan::Value;
use ibex_compile::CompileOptions;

#[test]
fn fuel_budget_only_caps_zero_timeout_configs() {
    let with_deadline = IbexEngine::new(EngineConfig {
        runaway_timeout_ms: 2_000,
        ..EngineConfig::default()
    })
    .unwrap();
    assert_eq!(with_deadline.vm_config().fuel_budget, u64::MAX);

    let zero_timeout = IbexEngine::new(EngineConfig {
        runaway_timeout_ms: 0,
        ..EngineConfig::default()
    })
    .unwrap();
    assert_eq!(
        zero_timeout.vm_config().fuel_budget,
        DEFAULT_TURN_FUEL_BUDGET
    );
}

#[test]
fn default_stack_bytes_keep_the_vm_frame_depth() {
    let engine = IbexEngine::new(EngineConfig::default()).unwrap();
    assert_eq!(
        engine.vm_config().max_frames,
        ibex_vm::vm::DEFAULT_MAX_FRAMES
    );
    let small = IbexEngine::new(EngineConfig {
        max_stack_bytes: 1,
        ..EngineConfig::default()
    })
    .unwrap();
    assert_eq!(small.vm_config().max_frames, 8);
}

/// Fuel that runs out inside a native helper ends the turn: the helper's refusal is not a
/// guest exception, so neither `catch` nor the code after it runs.
#[test]
fn fuel_exhausted_inside_dispatch_event_is_not_catchable() {
    let source = r#"
        export const state = { reached: false, caught: false, looped: false };
        const target = new EventTarget();
        for (let i = 0; i < 65; i++) {
            target.addEventListener("other", () => {});
        }
        export function reach() {
            const event = new Event("other");
            state.reached = typeof target.dispatchEvent === "function" && event.type === "other";
        }
        export function run() {
            try {
                target.dispatchEvent(new Event("other"));
            } catch (e) {
                state.caught = true;
            }
            while (true) {
                state.looped = true;
            }
        }
    "#;
    let opts = CompileOptions {
        return_module_namespace: true,
        ..Default::default()
    };
    let ibc = ibex_compile::compile_module_with_exports(source, &opts).unwrap();
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    install_web_events(&mut vm).unwrap();
    let exports = vm.run_module(ibc).unwrap();
    let r_exports = vm.push_root(exports);
    // Read the exports before the budget is lowered: namespace bindings are getters.
    let mut export = |name: &str| {
        let atom = vm.roots.atoms.intern(name);
        let exports = vm.root_at(r_exports);
        let value = get_prop_result(&mut vm, exports, atom, None).unwrap();
        vm.push_root(value)
    };
    let (r_state, r_reach, r_run) = (export("state"), export("reach"), export("run"));
    let flag = |vm: &mut Vm, name: &str| {
        let atom = vm.roots.atoms.intern(name);
        let state = vm.root_at(r_state);
        get_prop_result(vm, state, atom, None).unwrap()
    };

    // The same budget reaches the `dispatchEvent` call, so the fault happens inside it.
    vm.set_fuel_budget(100);
    let reach = vm.root_at(r_reach);
    vm.call_value(reach, JsValue::UNDEFINED, &[]).unwrap();
    assert_eq!(flag(&mut vm, "reached"), JsValue::TRUE);

    vm.set_fuel_budget(100);
    let run = vm.root_at(r_run);
    let exc = vm.call_value(run, JsValue::UNDEFINED, &[]).unwrap_err();
    assert!(vm.budget_exhausted());
    assert_eq!(flag(&mut vm, "caught"), JsValue::FALSE, "catch never runs");
    assert_eq!(
        flag(&mut vm, "looped"),
        JsValue::FALSE,
        "the loop never runs"
    );
    let mut engine = IbexEngine::new(EngineConfig {
        runaway_timeout_ms: 0,
        ..EngineConfig::default()
    })
    .unwrap();
    let facts = exc_facts(&mut vm, exc);
    assert_eq!(
        engine.classify_exc(facts),
        RuntimeFault::TurnTimeout { timeout_ms: 0 }
    );

    // The carrier reports the same fault through a template reset with the same budget.
    let module = compile_module("dispatch_budget.js", source).unwrap();
    let mut engine = IbexEngine::new(EngineConfig {
        runaway_timeout_ms: 0,
        ..EngineConfig::default()
    })
    .unwrap();
    engine.turn_fuel_override = Some(100);
    let err = engine
        .call_stateless(&module, "run", &[], None)
        .unwrap_err();
    assert!(engine.last_used_template());
    assert_eq!(err, RuntimeFault::TurnTimeout { timeout_ms: 0 });
    assert!(engine.is_retired());
    assert_eq!(engine.live_vm_count(), 0);
}

/// With no deadline, the turn's finite fuel halts an infinite loop and retires the VM. The
/// default budget is `DEFAULT_TURN_FUEL_BUDGET` (`fuel_budget_only_caps_zero_timeout_configs`);
/// this turn runs on 100,000 units.
#[test]
fn finite_fuel_halts_zero_timeout_loops() {
    let module = compile_module(
        "spin.ts",
        r#"
        export function spin(): number {
            while (true) {}
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig {
        runaway_timeout_ms: 0,
        ..EngineConfig::default()
    })
    .unwrap();
    engine.turn_fuel_override = Some(100_000);
    let err = engine
        .call_stateless(&module, "spin", &[], None)
        .unwrap_err();
    assert_eq!(err, RuntimeFault::TurnTimeout { timeout_ms: 0 });
    assert!(engine.is_retired());
    assert_eq!(engine.live_vm_count(), 0);
}

/// A guest error raised after the turn's reserve is spent (here on the overdraw a native
/// helper's getter call receives) is the guest's error, not a timeout. Formatting a thrown
/// object whose `toString` cannot run for lack of fuel does not make it one either.
#[test]
fn user_error_raised_after_the_last_fuel_unit_is_not_a_timeout() {
    let module = compile_module(
        "last_slice.js",
        r#"
        const target = new EventTarget();
        const thrownObject = {
            name: "Error",
            message: "user",
            toString() {
                return "Error: user";
            },
        };
        // The getter runs on the reserve's overdraw, so it only throws what was built before.
        function throwFromGetter(value) {
            target.addEventListener("x", () => {}, {
                get once() {
                    throw value;
                },
            });
            return 0;
        }
        export function fail() {
            return throwFromGetter(new Error("user"));
        }
        export function failObject() {
            return throwFromGetter(thrownObject);
        }
        "#,
    )
    .unwrap();
    for export in ["fail", "failObject"] {
        let mut engine = IbexEngine::new(EngineConfig {
            runaway_timeout_ms: 0,
            ..EngineConfig::default()
        })
        .unwrap();
        let mut first_user_error = None;
        for budget in 1..=512u64 {
            engine.replace_retired_runtime();
            engine.turn_fuel_override = Some(budget);
            match engine.call_stateless(&module, export, &[], None) {
                Err(RuntimeFault::TurnTimeout { timeout_ms: 0 }) => {
                    assert!(
                        first_user_error.is_none(),
                        "{export}: budget {budget} timed out after a smaller one did not"
                    );
                }
                Err(RuntimeFault::RuntimeError { detail, .. }) => {
                    assert!(detail.contains("user"), "{export} {budget}: {detail}");
                    assert!(engine.last_used_template());
                    let remaining = engine.pooled_vm.as_ref().unwrap().fuel_remaining();
                    let (first, _) = *first_user_error.get_or_insert((budget, remaining));
                    if budget == first + 3 {
                        break;
                    }
                }
                other => panic!("{export} {budget}: unexpected {other:?}"),
            }
        }
        let (budget, remaining) = first_user_error.expect("some budget reaches the throw");
        assert_eq!(
            remaining, 0,
            "{export}: the smallest budget {budget} that reaches the throw leaves no fuel"
        );
    }
}

#[test]
fn absent_prototype_hole_indices_are_not_interned() {
    let exotic_mod = compile_module(
        "exotic_hole_proto.ts",
        r#"
        export function typedArrayProtoUninterned(): (number | undefined)[] {
            const ta = new Uint8Array([7, 8, 9]);
            const a: any[] = [];
            a.length = 450;
            Object.setPrototypeOf(a, ta);
            return a;
        }
        export function typedArrayProtoInternedStopsWalk(): (number | undefined)[] {
            (Object.prototype as any)[4] = 999;
            const _touch = { 0: 0, 1: 0, 2: 0, 4: 0 };
            void _touch;
            const ta = new Uint8Array([7, 8, 9]);
            const a: any[] = [];
            a.length = 6;
            Object.setPrototypeOf(a, ta);
            return a;
        }
        export function longBoxedStringProtoUninterned(): (string | undefined)[] {
            (String.prototype as any)[301] = "FALLBACK";
            const s = new String("x".repeat(299) + "Z");
            const b: any[] = [];
            b.length = 350;
            Object.setPrototypeOf(b, s);
            return b;
        }
        export function longBoxedStringProtoInterned(): (string | undefined)[] {
            const _touch = { 299: 0 };
            void _touch;
            const s = new String("x".repeat(299) + "Z");
            const b: any[] = [];
            b.length = 301;
            Object.setPrototypeOf(b, s);
            return b;
        }
        "#,
    )
    .unwrap();

    let opt_num_sig = CallSignature {
        args: vec![],
        result: Some(Shape::list(Shape::option(Shape::Number))),
    };
    let opt_str_sig = CallSignature {
        args: vec![],
        result: Some(Shape::list(Shape::option(Shape::String))),
    };

    let mut exotic_eng = IbexEngine::new(EngineConfig {
        freeze_intrinsics: false,
        ..EngineConfig::default()
    })
    .unwrap();

    let ta_out = exotic_eng
        .call_stateless(
            &exotic_mod,
            "typedArrayProtoUninterned",
            &[],
            Some(&opt_num_sig),
        )
        .unwrap();
    let Value::List(ta_vals) = Value::from_bytes(&ta_out.value_bytes).unwrap() else {
        panic!("expected list");
    };
    assert_eq!(ta_vals.len(), 450);
    assert_eq!(ta_vals[0], Value::some(Value::Number(7.0)));
    assert_eq!(ta_vals[1], Value::some(Value::Number(8.0)));
    assert_eq!(ta_vals[2], Value::some(Value::Number(9.0)));
    assert_eq!(ta_vals[3], Value::NONE);
    assert_eq!(ta_vals[449], Value::NONE);
    assert!(
        !exotic_eng.pooled_vm_has_atom("449"),
        "absent TypedArray prototype hole index 449 must not be interned into AtomTable"
    );

    let ta_interned = exotic_eng
        .call_stateless(
            &exotic_mod,
            "typedArrayProtoInternedStopsWalk",
            &[],
            Some(&opt_num_sig),
        )
        .unwrap();
    let Value::List(ta_iv) = Value::from_bytes(&ta_interned.value_bytes).unwrap() else {
        panic!("expected list");
    };
    assert_eq!(ta_iv[0], Value::some(Value::Number(7.0)));
    assert_eq!(ta_iv[1], Value::some(Value::Number(8.0)));
    assert_eq!(ta_iv[2], Value::some(Value::Number(9.0)));
    assert_eq!(
        ta_iv[4],
        Value::NONE,
        "out-of-range canonical numeric index on TypedArray prototype must stop walk (not read Object.prototype[4])"
    );

    let str_out = exotic_eng
        .call_stateless(
            &exotic_mod,
            "longBoxedStringProtoUninterned",
            &[],
            Some(&opt_str_sig),
        )
        .unwrap();
    let Value::List(str_vals) = Value::from_bytes(&str_out.value_bytes).unwrap() else {
        panic!("expected list");
    };
    assert_eq!(str_vals.len(), 350);
    assert_eq!(str_vals[0], Value::some(Value::str("x")));
    assert_eq!(str_vals[299], Value::some(Value::str("Z")));
    assert_eq!(str_vals[300], Value::NONE);
    assert_eq!(
        str_vals[301],
        Value::some(Value::str("FALLBACK")),
        "out-of-range index on boxed String prototype must continue walking prototype chain"
    );
    assert!(
        !exotic_eng.pooled_vm_has_atom("349"),
        "absent boxed String prototype hole index 349 must not be interned into AtomTable"
    );

    let str_interned = exotic_eng
        .call_stateless(
            &exotic_mod,
            "longBoxedStringProtoInterned",
            &[],
            Some(&opt_str_sig),
        )
        .unwrap();
    let Value::List(str_iv) = Value::from_bytes(&str_interned.value_bytes).unwrap() else {
        panic!("expected list");
    };
    assert_eq!(str_iv[0], Value::some(Value::str("x")));
    assert_eq!(str_iv[299], Value::some(Value::str("Z")));
    assert_eq!(str_iv[300], Value::NONE);
}

/// A guest `toString` that runs out of fuel while its value is formatted leaves the budget
/// exhausted, wherever the formatting happens: a native helper coercing it, a listener's
/// exception, the report of an uncaught throw, or the reason of a rejected promise. Each loop runs ten times the turn's budget
/// and then throws, so a turn that escapes its budget reports `escaped` instead of hanging.
#[test]
fn seeded_to_string_that_exhausts_the_budget_ends_the_turn() {
    let module = compile_module(
        "exhausting_to_string.js",
        r#"
        const evil = { toString() { for (;;) {} } };
        const target = new EventTarget();
        target.addEventListener("x", () => {
            throw { toString() { while (true) {} } };
        });
        export function parse() {
            for (let i = 0; i < 1000000; i++) {
                try { JSON.parse(evil); } catch {}
            }
            throw new Error("escaped");
        }
        export function sort() {
            for (let i = 0; i < 1000000; i++) {
                try { [evil, evil].sort(); } catch {}
            }
            throw new Error("escaped");
        }
        export function listener() {
            target.dispatchEvent(new Event("x"));
            for (let i = 0; i < 1000000; i++) {}
            throw new Error("escaped");
        }
        export function uncaught() {
            throw { toString() { while (true) {} } };
        }
        export async function rejected() {
            throw { toString() { while (true) {} } };
        }
        "#,
    )
    .unwrap();
    for export in ["parse", "sort", "listener", "uncaught", "rejected"] {
        let mut engine = IbexEngine::new(EngineConfig {
            runaway_timeout_ms: 0,
            ..EngineConfig::default()
        })
        .unwrap();
        engine.turn_fuel_override = Some(100_000);
        let res = engine.call_stateless(&module, export, &[], None);
        assert_eq!(
            res.as_ref().err(),
            Some(&RuntimeFault::TurnTimeout { timeout_ms: 0 }),
            "{export}: {res:?}"
        );
        assert!(engine.is_retired(), "{export}");
        assert_eq!(engine.live_vm_count(), 0, "{export}");
    }
}

/// A thrown value is formatted only where it is reported: an exception a native boundary
/// passes back to a guest `catch` runs no `toString`, and an uncaught one runs it once.
#[test]
fn seeded_a_thrown_value_is_formatted_only_where_it_is_reported() {
    let module = compile_module(
        "formatted_once.js",
        r#"
        let calls = 0;
        const counted = { toString() { calls += 1; return "calls " + calls; } };
        export function caught() {
            try { [1].map(() => { throw counted; }); } catch {}
            return calls;
        }
        export function uncaught() {
            throw counted;
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine.call_stateless(&module, "caught", &[], None).unwrap();
    assert_eq!(
        Value::from_bytes(&out.value_bytes).unwrap(),
        Value::Number(0.0)
    );
    assert_eq!(
        engine.call_stateless(&module, "uncaught", &[], None),
        Err(RuntimeFault::runtime_error(
            "calls 1\n    at uncaught (formatted_once.js:9:13)"
        ))
    );
}

/// Once the budget is exhausted, formatting calls neither a custom `toString` nor a getter:
/// entering a frame resets the dispatch status, so such a call could clear `DISPATCH_BUDGET`.
/// With budget left, the same value's `toString` runs.
#[test]
fn seeded_formatting_runs_no_guest_code_once_the_budget_is_exhausted() {
    let source = r#"
        export const state = { ran: false };
        export const custom = {
            get name() { state.ran = true; return "getter"; },
            message: "data",
            toString() { state.ran = true; return "custom"; },
        };
        export const named = {
            name: "E",
            get message() { state.ran = true; return "getter"; },
        };
    "#;
    let opts = CompileOptions {
        return_module_namespace: true,
        ..Default::default()
    };
    let ibc = ibex_compile::compile_module_with_exports(source, &opts).unwrap();
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let exports = vm.run_module(ibc).unwrap();
    let r_exports = vm.push_root(exports);
    let read = |vm: &mut Vm, value: JsValue, name: &str| {
        let atom = vm.roots.atoms.intern(name);
        get_prop_result(vm, value, atom, None).unwrap()
    };
    let exports = vm.root_at(r_exports);
    let state = read(&mut vm, exports, "state");
    let r_state = vm.push_root(state);
    let custom = read(&mut vm, exports, "custom");
    let r_custom = vm.push_root(custom);
    let named = read(&mut vm, exports, "named");
    let r_named = vm.push_root(named);
    let ran = |vm: &mut Vm| {
        let state = vm.root_at(r_state);
        read(vm, state, "ran")
    };

    assert_eq!(
        vm.format_value_inert(vm.root_at(r_custom)),
        "[object Object]"
    );
    assert_eq!(vm.format_value_inert(vm.root_at(r_named)), "E");
    assert_eq!(
        ran(&mut vm),
        JsValue::FALSE,
        "inert formatting runs no guest code"
    );

    vm.set_fuel_budget(0);
    assert!(vm.charge_fuel(1).is_err());
    assert!(vm.budget_exhausted());
    vm.set_fuel_budget(1_000);
    assert_eq!(vm.format_value(vm.root_at(r_custom)), "[object Object]");
    assert_eq!(vm.format_value(vm.root_at(r_named)), "E");
    assert!(
        vm.budget_exhausted(),
        "formatting leaves DISPATCH_BUDGET recorded"
    );
    assert_eq!(ran(&mut vm), JsValue::FALSE, "no toString or getter ran");

    let mut live = Vm::new(VmConfig::default()).unwrap();
    let ibc = ibex_compile::compile_module_with_exports(source, &opts).unwrap();
    let exports = live.run_module(ibc).unwrap();
    let custom = read(&mut live, exports, "custom");
    assert_eq!(live.format_value(custom), "custom");
    assert!(!live.budget_exhausted());
}

/// A guest error's text without the one throw-site frame `export` adds after it.
fn thrown_text(detail: String, export: &str) -> String {
    let (text, frame) = detail
        .split_once("\n    at ")
        .unwrap_or_else(|| panic!("{export}: no throw-site frame"));
    assert!(
        frame.starts_with(&format!("{export} (")),
        "{export}: {frame}"
    );
    assert!(!frame.contains('\n'), "{export}: {frame}");
    text.to_string()
}

/// Formatting a self-referential or widely shared value is bounded: a cycle, a value that is
/// its own `message`, a doubling chain of shared arrays and an array of one long string each
/// report a guest error of bounded length instead of exhausting the host's stack, time or
/// memory. The chain's text stays under 64 KiB at 12 and 15 doublings (4,096 and 32,768
/// leaves) and at 96, and the long string joins as many whole elements as the VM's 64 MiB
/// string length holds.
#[test]
fn seeded_formatting_bounds_cyclic_shared_and_wide_values() {
    let module = compile_module(
        "bounded_format.js",
        r#"
        export function cyclic() { const a = [1]; a.push(a); throw a; }
        export function selfMessage() { const e = { name: "E" }; e.message = e; throw e; }
        export function shared12() { let x = ["leaf"]; for (let i = 0; i < 12; i++) x = [x, x]; throw x; }
        export function shared15() { let x = ["leaf"]; for (let i = 0; i < 15; i++) x = [x, x]; throw x; }
        export function shared96() { let x = ["leaf"]; for (let i = 0; i < 96; i++) x = [x, x]; throw x; }
        export function wide() { const s = "x".repeat(1 << 20); throw new Array(256).fill(s); }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let mut detail = |export: &str| match engine.call_stateless(&module, export, &[], None) {
        Err(RuntimeFault::RuntimeError { detail, .. }) => thrown_text(detail, export),
        other => panic!("{export}: {other:?}"),
    };
    let cyclic = detail("cyclic");
    assert!(cyclic.starts_with("1,1,") && cyclic.len() < 128, "{cyclic}");
    let own = detail("selfMessage");
    assert!(own.starts_with("E: E: ") && own.len() < 256, "{own}");
    let (small, large) = (detail("shared12"), detail("shared15"));
    assert!(small.starts_with("leaf,leaf"), "{}", &small[..32]);
    assert!(small.len() < 64 * 1024, "{}", small.len());
    assert!(large.len() < 64 * 1024, "{}", large.len());
    assert!(detail("shared96").len() < 64 * 1024);
    let wide = detail("wide");
    let elem = (1 << 20) + 1;
    assert_eq!(wide.len(), (64 << 20) / elem * elem - 1);
}

/// A throw the VM raises once the turn has ended is not reported as a guest error or caught: a
/// getter that runs out of fuel while a thrown value is reported, and a getter whose allocation
/// overflows the heap inside `try`, each end the turn and retire the VM. A rejected promise
/// whose reason overflows the heap while it is reported does too, and so does one whose
/// reason fills the atom table with 8 KiB property names, which poisons no heap. A thrown or
/// rejected value whose `toString` overflows the shape table, which neither poisons the heap
/// nor stays recorded in the atom table, ends the turn before its `name` getter runs: entering
/// that getter would clear `DISPATCH_OOM` and report `FakeError: x` as a guest error.
#[test]
fn seeded_a_spent_turn_is_not_caught_or_reported_as_a_guest_error() {
    let module = compile_module(
        "spent_turn.js",
        r#"
        export function toStringGetter() { throw { get toString() { for (;;) {} } }; }
        export function nameGetter() { throw { get name() { for (;;) {} }, message: "m" }; }
        export function messageGetter() { throw { name: "E", get message() { for (;;) {} } }; }
        export function getterOom() {
            // An impossible length throws RangeError. Exhaust the heap with valid allocations.
            const kept = [];
            try {
                void ({ get x() { for (;;) kept.push(new Uint8Array(1 << 20)); } }).x;
            } catch { return 42; }
        }
        export function rejectedOom() {
            const kept = [];
            return Promise.reject({ toString() { for (;;) kept.push(new Uint8Array(1 << 20)); } });
        }
        export function rejectedAtoms() {
            const long = "k".repeat(8192);
            return Promise.reject({ toString() { const o = {}; for (let i = 0; ; i++) o[long + i] = i; } });
        }
        const wide = {};
        for (let j = 0; j < 256; j++) wide["w" + j] = 0;
        function fakeError() {
            return {
                toString() { for (let i = 0; ; i++) Object.assign({ ["s" + i]: 0 }, wide); },
                get name() { return "FakeError"; },
                message: "x",
            };
        }
        export function thrownFake() { throw fakeError(); }
        export function rejectedFake() { return Promise.reject(fakeError()); }
        "#,
    )
    .unwrap();
    let timeout = RuntimeFault::TurnTimeout { timeout_ms: 0 };
    let oom = RuntimeFault::MemoryLimitExceeded {
        limit_bytes: 8 << 20,
    };
    let mut wrong = Vec::new();
    for (export, fault) in [
        ("toStringGetter", &timeout),
        ("nameGetter", &timeout),
        ("messageGetter", &timeout),
        ("getterOom", &oom),
        ("rejectedOom", &oom),
        ("rejectedAtoms", &oom),
        ("thrownFake", &oom),
        ("rejectedFake", &oom),
    ] {
        let mut engine = IbexEngine::new(EngineConfig {
            runaway_timeout_ms: 0,
            memory_limit_bytes: 8 << 20,
            ..EngineConfig::default()
        })
        .unwrap();
        engine.turn_fuel_override = Some(100_000);
        let res = engine.call_stateless(&module, export, &[], None);
        let retired = engine.is_retired() && engine.live_vm_count() == 0;
        if res.as_ref().err() != Some(fault) || !retired {
            wrong.push(format!("{export}: {res:?}, retired {retired}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A prototype walk refused for lack of fuel ends the turn instead of throwing into `catch`,
/// which would run on a zero slice whose next decrement wraps. A function's prototype and a
/// computed key are not cached, so each lookup walks all 500 links and fuel runs out inside one.
#[test]
fn seeded_a_prototype_walk_refused_for_fuel_is_not_caught() {
    let source = r#"
        let deep = {};
        for (let i = 0; i < 500; i++) deep = Object.create(deep);
        const fn = function () {};
        Object.setPrototypeOf(fn, deep);
        export const state = { caught: 0 };
        export function protoWalk() {
            try { for (;;) { void fn.missing; } } catch (e) { state.caught++; return "escaped"; }
        }
        export function computedWalk() {
            try { for (let i = 0;; i++) { void deep["m" + (i & 1023)]; } } catch (e) { state.caught++; return "escaped"; }
        }
    "#;
    let opts = CompileOptions {
        return_module_namespace: true,
        ..Default::default()
    };
    let mut wrong = Vec::new();
    for export in ["protoWalk", "computedWalk"] {
        let ibc = ibex_compile::compile_module_with_exports(source, &opts).unwrap();
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let exports = vm.run_module(ibc).unwrap();
        let r_exports = vm.push_root(exports);
        let read = |vm: &mut Vm, value: JsValue, name: &str| {
            let atom = vm.roots.atoms.intern(name);
            get_prop_result(vm, value, atom, None).unwrap()
        };
        let exports = vm.root_at(r_exports);
        let state = read(&mut vm, exports, "state");
        let r_state = vm.push_root(state);
        let exports = vm.root_at(r_exports);
        let walk = read(&mut vm, exports, export);
        vm.set_fuel_budget(100_000);
        let res = vm.call_value(walk, JsValue::UNDEFINED, &[]).map(|_| ());
        let exhausted = vm.budget_exhausted();
        vm.set_fuel_budget(1_000);
        let state = vm.root_at(r_state);
        let caught = read(&mut vm, state, "caught");
        if res.is_ok() || !exhausted || caught != JsValue::from_i32(0) {
            let caught = vm.format_value_inert(caught);
            wrong.push(format!(
                "{export}: ok {}, exhausted {exhausted}, caught {caught}",
                res.is_ok()
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// One format call charges exactly the bytes it appends, up to the heap limit (8 MiB here). A
/// chain of 31 errors whose `name` is one shared 1 MiB string keeps its outer names within the
/// limit; a sparse array visits at most 65,536 elements, at a length of 10^6 and of 10^8 alike;
/// and an array nested in an array is charged once, so `[[s, s, s]]` with a 2 MiB `s` formats
/// whole.
#[test]
fn seeded_formatting_charges_each_appended_byte_once() {
    let module = compile_module(
        "format_charges.js",
        r#"
        export function chain() {
            const name = "x".repeat(1 << 20);
            let e = { name, message: "end" };
            for (let i = 0; i < 30; i++) e = { name, message: e };
            throw e;
        }
        export function sparse6() { const a = []; a.length = 1000000; throw a; }
        export function sparse8() { const a = []; a.length = 100000000; throw a; }
        export function nested() { const s = "x".repeat(2 << 20); throw [[s, s, s]]; }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig {
        memory_limit_bytes: 8 << 20,
        ..EngineConfig::default()
    })
    .unwrap();
    let mut detail = |export: &str| match engine.call_stateless(&module, export, &[], None) {
        Err(RuntimeFault::RuntimeError { detail, .. }) => thrown_text(detail, export),
        other => panic!("{export}: {other:?}"),
    };
    let name = (1 << 20) + 2;
    let chain = detail("chain");
    assert_eq!(chain.len(), (8 << 20) / name * name - 2, "whole names only");
    assert!(chain.starts_with("xxxx") && chain.ends_with('x'));
    for export in ["sparse6", "sparse8"] {
        assert_eq!(detail(export), ",".repeat(65_535), "{export}");
    }
    let nested = detail("nested");
    assert_eq!(nested.len(), 3 * (2 << 20) + 2);
    assert_eq!(nested.matches(',').count(), 2);
}

/// Coercing a primitive to a string is exact at any length; only a report is bounded (4 MiB
/// here). A string of 1.5 Mi CJK characters is 3 MiB on the heap and 4.5 MiB in UTF-8:
/// `ToString`, `format_value` and the default `sort` comparison read all of it, and the report
/// of the same string thrown stays within the limit.
#[test]
fn seeded_primitive_coercion_is_exact_and_only_reports_are_bounded() {
    let source = r#"
        const cjk = String.fromCharCode(0x4e2d);
        export const s = cjk.repeat(3 << 19);
        export function sorted() {
            const lower = String.fromCharCode(0x4e2c);
            return [s, lower].sort()[0] === lower;
        }
        export function thrown() { throw s; }
    "#;
    let opts = CompileOptions {
        return_module_namespace: true,
        ..Default::default()
    };
    let ibc = ibex_compile::compile_module_with_exports(source, &opts).unwrap();
    let mut vm = Vm::new(VmConfig {
        max_heap_bytes: 4 << 20,
        ..VmConfig::default()
    })
    .unwrap();
    let exports = vm.run_module(ibc).unwrap();
    let atom = vm.roots.atoms.intern("s");
    let s = get_prop_result(&mut vm, exports, atom, None).unwrap();
    let r_s = vm.push_root(s);
    let expected = "\u{4e2d}".repeat(3 << 19);
    let s = vm.root_at(r_s);
    let coerced = ibex_vm::coerce::to_string_val(&mut vm, s).unwrap();
    assert_eq!(coerced.len(), 9 << 19);
    assert!(coerced == expected, "ToString is exact");
    assert!(
        vm.format_value(vm.root_at(r_s)) == expected,
        "format_value is exact"
    );
    assert!(vm.format_diagnostic(vm.root_at(r_s)).len() <= 4 << 20);

    let module = compile_module("exact_coercion.js", source).unwrap();
    let mut engine = IbexEngine::new(EngineConfig {
        memory_limit_bytes: 4 << 20,
        ..EngineConfig::default()
    })
    .unwrap();
    let out = engine.call_stateless(&module, "sorted", &[], None).unwrap();
    assert_eq!(
        Value::from_bytes(&out.value_bytes).unwrap(),
        Value::Bool(true)
    );
    match engine.call_stateless(&module, "thrown", &[], None) {
        Err(RuntimeFault::RuntimeError { detail, .. }) => assert!(detail.len() <= 4 << 20),
        other => panic!("thrown: {:?}", other.map(|o| o.value_bytes.len())),
    }
}

/// `Array.prototype.sort` without a comparator orders elements by the UTF-16 code units of
/// their strings: a supplementary character (a surrogate pair from U+D800) sorts before
/// U+FF61, an object by the string its `toString` returns, a `BigInt` by its digits, and
/// `undefined` last. A `Symbol` element or a throwing `toString` refuses the sort.
#[test]
fn default_sort_orders_by_utf16_code_units() {
    let module = compile_module(
        "sort_keys.js",
        r#"
        function refusal(f) {
            try { f(); return "none"; } catch (e) { return e.constructor.name; }
        }
        export function sorted() {
            const items = [10, 9, "1", true, null, undefined, 2n, { toString() { return "a"; } },
                "\uFF61", "\uD83D\uDE00"];
            const order = items.sort().map((v) => String(v).codePointAt(0).toString(16)).join(",");
            return [
                order,
                refusal(() => [Symbol(), "a"].sort()),
                refusal(() => [{ toString() { throw new RangeError("k"); } }, "a"].sort()),
            ].join(" ");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine.call_stateless(&module, "sorted", &[], None).unwrap();
    assert_eq!(
        Value::from_bytes(&out.value_bytes).unwrap().as_str(),
        Some("31,31,32,39,61,6e,74,1f600,ff61,75 TypeError RangeError")
    );
}

/// Installing the web events allocates at every step, and a collection moves the cells it
/// keeps, intrinsics included. On a fresh VM, whose intrinsics are still in the nursery, a
/// collection at every allocation moves them during the install; each class still inherits
/// from the intrinsic it names.
#[test]
fn seeded_web_events_install_survives_a_moving_collection_at_every_allocation() {
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let young = |vm: &Vm| {
        let i = &vm.roots.intrinsics;
        vm.heap.is_nursery(i.error_proto) && vm.heap.is_nursery(i.object_proto)
    };
    // Under `IBEX_GC_STRESS=1` the VM collected while it was built, so nothing is young.
    let stressed = vm.heap.gc_stress;
    assert!(
        stressed || young(&vm),
        "the intrinsics start in the nursery"
    );
    vm.heap.gc_stress = true;
    install_web_events(&mut vm).unwrap();
    vm.heap.gc_stress = stressed;
    assert!(!young(&vm), "the install moved the intrinsics");
    let source = r#"
        export const inherits = [
            Object.getPrototypeOf(DOMException.prototype) === Error.prototype,
            Object.getPrototypeOf(Event.prototype) === Object.prototype,
            Object.getPrototypeOf(EventTarget.prototype) === Object.prototype,
            Object.getPrototypeOf(AbortSignal.prototype) === EventTarget.prototype,
            Object.getPrototypeOf(AbortController.prototype) === Object.prototype,
            new DOMException("m", "AbortError") instanceof Error,
            new AbortController().signal instanceof EventTarget,
        ].join();
    "#;
    let opts = CompileOptions {
        return_module_namespace: true,
        ..Default::default()
    };
    let ibc = ibex_compile::compile_module_with_exports(source, &opts).unwrap();
    let exports = vm.run_module(ibc).unwrap();
    let atom = vm.roots.atoms.intern("inherits");
    let inherits = get_prop_result(&mut vm, exports, atom, None).unwrap();
    assert_eq!(vm.format_value(inherits), ["true"; 7].join(","));
}

/// The host records of discarded `URLSearchParams` and `Headers` instances do not accumulate:
/// `VmRoots::host_slots` compacts the entries a collection cleared before it grows. Batches of
/// 64 of each created and dropped, with a full collection after each batch, leave the table
/// (and so the slots a lookup scans) at the same capacity after 8 batches as after 64: 1,024
/// and 8,192 instances.
#[test]
fn seeded_discarded_pair_records_keep_host_slots_bounded() {
    let source = r#"
        export function churn(n) {
            for (let i = 0; i < n; i++) {
                new URLSearchParams("a=1");
                new Headers({ a: "1" });
            }
        }
    "#;
    let opts = CompileOptions {
        return_module_namespace: true,
        ..Default::default()
    };
    let ibc = ibex_compile::compile_module_with_exports(source, &opts).unwrap();
    let table = |vm: &Vm| unsafe {
        let wm = vm.heap.ptr_to_raw(vm.roots.host_slots) as *const ibex_heap::CollectionCell;
        let raw = vm.heap.ptr_to_raw((*wm).entries) as *const ibex_heap::SmallValueArrayCell;
        ((*raw).header.extra, (*raw).len)
    };
    let mut caps = Vec::new();
    for batches in [8, 64] {
        let start = std::time::Instant::now();
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let exports = vm.run_module(ibc.clone()).unwrap();
        let atom = vm.roots.atoms.intern("churn");
        let churn = get_prop_result(&mut vm, exports, atom, None).unwrap();
        let r_churn = vm.push_root(churn);
        for _ in 0..batches {
            let f = vm.root_at(r_churn);
            vm.call_value(f, JsValue::UNDEFINED, &[JsValue::from_f64(64.0)])
                .unwrap();
            vm.clear_weak_refs().unwrap();
        }
        let (cap, len) = table(&vm);
        eprintln!(
            "{batches} batches: capacity {cap}, length {len} in {:?}",
            start.elapsed()
        );
        assert!(len <= cap);
        caps.push(cap);
    }
    assert_eq!(
        caps[0], caps[1],
        "capacity grows with the instances discarded"
    );
    assert!(caps[1] <= 512, "{caps:?}");
}

/// A pair init is read one pair at a time: each name and value is copied onto the heap as its
/// pair is read, so the host holds one init string at a time. An init whose items all repeat
/// one 12 KiB string ends the turn once the copies pass the heap limit (8 MiB here). The
/// `toString` calls before that are bounded by the heap, not the init: at most two per pair
/// that fits, 684, at 1,024 items and at 8,192 (the larger init leaves room for a few fewer).
#[test]
fn seeded_pair_inits_are_copied_onto_the_heap_one_pair_at_a_time() {
    let source = r#"
        export const state = { calls: 0 };
        const s = "x".repeat(12 << 10);
        const long = { toString() { state.calls++; return s; } };
        export function params(n) { new URLSearchParams(new Array(n).fill([long, long])); }
        export function headers(n) { new Headers(new Array(n).fill([long, long])); }
    "#;
    let opts = CompileOptions {
        return_module_namespace: true,
        ..Default::default()
    };
    let ibc = ibex_compile::compile_module_with_exports(source, &opts).unwrap();
    let read = |vm: &mut Vm, value: JsValue, name: &str| {
        let atom = vm.roots.atoms.intern(name);
        get_prop_result(vm, value, atom, None).unwrap()
    };
    let mut counts = Vec::new();
    for n in [1_024.0, 8_192.0] {
        for export in ["params", "headers"] {
            let start = std::time::Instant::now();
            let mut vm = Vm::new(VmConfig {
                max_heap_bytes: 8 << 20,
                ..VmConfig::default()
            })
            .unwrap();
            let exports = vm.run_module(ibc.clone()).unwrap();
            let r_exports = vm.push_root(exports);
            // Read before the call: once memory has ended the turn no getter runs, and the
            // namespace reads its bindings through getters.
            let state = read(&mut vm, exports, "state");
            let r_state = vm.push_root(state);
            let exports = vm.root_at(r_exports);
            let f = read(&mut vm, exports, export);
            let res = vm.call_value(f, JsValue::UNDEFINED, &[JsValue::from_f64(n)]);
            assert!(res.is_err() && vm.memory_exhausted(), "{export} {n}");
            let state = vm.root_at(r_state);
            let calls = read(&mut vm, state, "calls").as_f64().unwrap();
            eprintln!("{export} {n}: {calls} calls in {:?}", start.elapsed());
            // 8 MiB holds fewer than 342 pairs of two 12 KiB copies.
            assert!(calls <= 2.0 * 342.0, "{export} {n}: {calls}");
            counts.push(calls);
        }
    }
    assert!(
        counts[2..] <= counts[..2],
        "toString calls grow with the init: {counts:?}"
    );
}

/// An IBS0 snapshot keeps `VmRoots::host_slots`, so after a restore a saved `URLSearchParams`
/// and `Headers` read back their pairs and accept new ones, and every web API constructor
/// finds the prototypes record it was installed with. A snapshot whose `host_slots` names a
/// cell other than a `WeakMap` is refused before anything is installed.
#[test]
fn seeded_snapshots_keep_the_host_records() {
    let source = r#"
        globalThis.params = new URLSearchParams("a=1&b=2");
        globalThis.headers = new Headers({ "X-K": " v " });
        globalThis.read = function () {
            params.append("c", "3");
            headers.append("y", "w");
            return [
                params.toString(),
                params.size,
                headers.get("x-k") + headers.get("y"),
                new TextEncoder().encode("hi").length,
                new TextDecoder().decode(new Uint8Array([104, 105])),
                new URLSearchParams("d=4").get("d"),
                new Headers([["E", "5"]]).get("e"),
                new URL("https://h.test/?f=6").searchParams.get("f"),
            ].join(" ");
        };
        export {};
    "#;
    let ibc =
        ibex_compile::compile_module_with_exports(source, &CompileOptions::default()).unwrap();
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    vm.run_module(ibc).unwrap();
    let bytes = ibex_vm::snapshot::save_snapshot(&mut vm).unwrap();
    let global = vm.roots.intrinsics.global_obj;
    drop(vm);
    let mut restored = ibex_vm::snapshot::restore_snapshot(&bytes, VmConfig::default()).unwrap();
    let read = restored.call_global("read", &[]);
    let read = read.unwrap_or_else(|e| panic!("read after restore: {e:?}"));
    assert_eq!(restored.format_value(read), "a=1&b=2&c=3 3 vw 2 hi 4 5 6");

    // Header, lockdown flag, RNG state, intrinsics count, and the intrinsics table.
    let intr_len = u32::from_le_bytes(bytes[25..29].try_into().unwrap()) as usize;
    let at = 16 + 1 + 8 + 4 + intr_len * 4;
    let mut forged = bytes.clone();
    forged[at..at + 4].copy_from_slice(&global.raw().to_le_bytes());
    let checksum = ibex_vm::snapshot::snapshot_checksum(&forged[16..]);
    forged[8..16].copy_from_slice(&checksum.to_le_bytes());
    match ibex_vm::snapshot::restore_snapshot(&forged, VmConfig::default()) {
        Err(VmError::Verify(detail)) => assert!(detail.contains("host_slots"), "{detail}"),
        other => panic!("forged host_slots: {:?}", other.err()),
    }
}

/// A snapshot whose proxies' targets lead back to one of them, a proxy its own target or two
/// proxies each other's, is refused before anything is installed, since a walk down the chain
/// to the object it forwards to would never end. Chains that end, of one link and of two,
/// restore and forward.
#[test]
fn seeded_a_snapshot_whose_proxy_targets_form_a_cycle_is_refused() {
    let source = r#"
        globalThis.one = new Proxy({ k: "1" }, {});
        globalThis.two = new Proxy(new Proxy({ k: "2" }, {}), {});
        globalThis.read = function () {
            return [one.k, two.k, new URLSearchParams(two).get("k"), Array.isArray(two)].join(" ");
        };
        export {};
    "#;
    let run = || {
        let ibc =
            ibex_compile::compile_module_with_exports(source, &CompileOptions::default()).unwrap();
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        vm.run_module(ibc).unwrap();
        vm
    };
    let bytes = ibex_vm::snapshot::save_snapshot(&mut run()).unwrap();
    let mut restored = ibex_vm::snapshot::restore_snapshot(&bytes, VmConfig::default()).unwrap();
    let read = restored.call_global("read", &[]);
    let read = read.unwrap_or_else(|e| panic!("read after restore: {e:?}"));
    assert_eq!(restored.format_value(read), "1 2 2 false");

    let proxy = |vm: &mut Vm, name: &str| {
        let global = JsValue::from_object(vm.roots.intrinsics.global_obj);
        let atom = vm.roots.atoms.intern(name);
        get_prop_result(vm, global, atom, None)
            .unwrap()
            .as_ptr()
            .unwrap()
    };
    let cell = |vm: &Vm, p| unsafe { &mut *(vm.heap.ptr_to_raw(p) as *mut ibex_heap::ProxyCell) };
    // Saving collects, and may move every cell, so each forgery is made on a fresh VM.
    for two_links in [false, true] {
        let mut vm = run();
        let (one, two) = (proxy(&mut vm, "one"), proxy(&mut vm, "two"));
        let (at, to) = if two_links {
            (cell(&vm, two).target, two)
        } else {
            (one, one)
        };
        cell(&vm, at).target = to;
        let forged = ibex_vm::snapshot::save_snapshot(&mut vm).unwrap();
        match ibex_vm::snapshot::restore_snapshot(&forged, VmConfig::default()) {
            Err(VmError::Verify(detail)) => assert!(detail.contains("cycle"), "{detail}"),
            other => panic!("a cycle of proxy targets restored: {:?}", other.err()),
        }
    }
}

/// Creating an event, an exception or a host object uses the prototypes the web events were
/// installed with: with intrinsics left unfrozen, getters that loop on `globalThis.Event`,
/// `DOMException`, `EventTarget`, `AbortSignal` and `AbortController` never run, and what is
/// created still has its class.
#[test]
fn seeded_web_events_read_no_global_binding_when_they_create_objects() {
    let module = compile_module(
        "replaced_globals.js",
        r#"
        const Controller = AbortController, Signal = AbortSignal, Target = EventTarget;
        const Exception = DOMException, EventClass = Event;
        export function replaced() {
            const ran = [];
            for (const name of ["DOMException", "Event", "EventTarget", "AbortSignal", "AbortController"]) {
                Object.defineProperty(globalThis, name, {
                    get() { ran.push(name); for (;;) {} },
                    configurable: true,
                });
            }
            const controller = new Controller();
            let fired = null;
            controller.signal.addEventListener("abort", (e) => { fired = e; });
            controller.abort();
            const reason = controller.signal.reason;
            const target = new Target();
            return [
                ran.length,
                fired instanceof EventClass && fired.type,
                reason instanceof Exception && reason.name,
                Signal.abort().reason instanceof Exception,
                Object.getPrototypeOf(controller) === Controller.prototype,
                Object.getPrototypeOf(controller.signal) === Signal.prototype,
                Object.getPrototypeOf(target) === Target.prototype,
            ].join(" ");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig {
        runaway_timeout_ms: 0,
        freeze_intrinsics: false,
        ..EngineConfig::default()
    })
    .unwrap();
    engine.turn_fuel_override = Some(100_000);
    let out = engine.call_stateless(&module, "replaced", &[], None);
    let out = Value::from_bytes(&out.unwrap().value_bytes).unwrap();
    assert_eq!(out.as_str(), Some("0 abort AbortError true true true true"));
}

/// A length-tracking view over a resizable buffer spans the buffer's current length: after the
/// buffer shrinks to 8 bytes and grows to 32, `crypto.getRandomValues` fills all of it and
/// `crypto.subtle.digest` reads all of it. A view whose offset the shrink left past the end is
/// refused by both.
#[test]
fn seeded_length_tracking_views_span_the_current_buffer() {
    let module = compile_module(
        "length_tracking.js",
        r#"
        export async function lengths() {
            const rab = new ArrayBuffer(16, { maxByteLength: 64 });
            const view = new Uint8Array(rab);
            rab.resize(8);
            crypto.getRandomValues(view);
            const small = view.length;
            rab.resize(32);
            crypto.getRandomValues(view);
            const grown = view.length;
            const filled = view.subarray(8).some((b) => b !== 0);
            const whole = new Uint8Array(await crypto.subtle.digest("SHA-256", view));
            const copy = new Uint8Array(await crypto.subtle.digest("SHA-256", view.slice()));
            const past = new Uint8Array(rab, 16);
            rab.resize(8);
            const refusal = (f) => { try { f(); return "none"; } catch (e) { return e.constructor.name; } };
            let digest = "none";
            try { await crypto.subtle.digest("SHA-256", past); } catch (e) { digest = e.constructor.name; }
            return [small, grown, filled, whole.join() === copy.join(),
                refusal(() => crypto.getRandomValues(past)), digest].join(" ");
        }
        "#,
    )
    .unwrap().with_grants(StatelessGrants::CRYPTO_RANDOM);
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine.call_stateless(&module, "lengths", &[], None);
    let out = Value::from_bytes(&out.unwrap().value_bytes).unwrap();
    assert_eq!(out.as_str(), Some("8 32 true true TypeError TypeError"));
}

/// A top-level init that reads the clock and loops, or loops in a microtask, fails on its
/// first deadline: the fault is returned without recording the module for fresh evaluation,
/// which would run the init a second time against a second deadline.
#[test]
fn init_deadline_faults_fail_without_a_fresh_rerun() {
    let clock_then_loop = compile_module(
        "clock_then_loop.ts",
        r#"
        const t = Date.now();
        while (true) {}
        export function ok(): number { return t; }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CLOCK);
    let microtask_loop = compile_module(
        "micro_loop.ts",
        r#"
        Promise.resolve().then(() => { while (true) {} });
        export function ok(): number { return 1; }
        "#,
    )
    .unwrap();
    for (module, timeout_ms) in [(&clock_then_loop, 20), (&microtask_loop, 10)] {
        let mut engine = IbexEngine::new(EngineConfig {
            runaway_timeout_ms: timeout_ms,
            ..EngineConfig::default()
        })
        .unwrap();
        let start = std::time::Instant::now();
        let err = engine.call_stateless(module, "ok", &[], None).unwrap_err();
        assert!(start.elapsed() >= std::time::Duration::from_millis(timeout_ms));
        assert_eq!(err, RuntimeFault::TurnTimeout { timeout_ms });
        assert!(engine.is_retired() && engine.live_vm_count() == 0);
        assert!(
            engine.cached.is_none(),
            "{timeout_ms} ms: no fresh fallback is recorded"
        );
        assert_eq!((engine.fresh_fallbacks(), engine.template_resets()), (0, 0));
    }
}

#[test]
fn application_thrown_error_code_is_preserved_and_bounded() {
    let module = compile_module(
        "source_codes.ts",
        r#"
        function tagged(msg: string, code: unknown): Error {
            const err = new Error(msg) as Error & { code?: unknown; reason?: unknown };
            err.code = code;
            err.reason = code;
            return err;
        }
        export function syncCoded(): string { throw tagged("db failed", "XX000"); }
        export async function asyncCoded(): Promise<string> {
            await null;
            throw tagged("async db failed", "23505");
        }
        export function rejectedCoded(): Promise<string> {
            return Promise.reject(tagged("rejected", "game.invalid-input"));
        }
        export function plain(): string { throw new Error("plain failure"); }
        export function emptyCode(): string { throw tagged("empty", ""); }
        export function spaceCode(): string { throw tagged("space", "XX 000"); }
        export function ctrlCode(): string { throw tagged("ctrl", "XX\n000"); }
        export function numCode(): string { throw tagged("num", 42); }
        export function overlong65(): string { throw tagged("long", "A".repeat(65)); }
        export function overlong500(): string { throw tagged("huge", "B".repeat(500)); }
        export function max64(): string { throw tagged("max", "C".repeat(64)); }
        export function getterCode(): string {
            const err = new Error("getter");
            Object.defineProperty(err, "code", { get() { throw new Error("getter ran"); } });
            throw err;
        }
        export function ownReturnGetterCode(): string {
            const err = new Error("own getter");
            Object.defineProperty(err, "code", { get() { return "POWN1"; } });
            throw err;
        }
        class ProtoGetterError extends Error {
            get code(): string { return "PGET1"; }
        }
        export function protoGetterCode(): string { throw new ProtoGetterError("proto getter"); }
        class ProtoDataError extends Error {}
        (ProtoDataError.prototype as unknown as { code: string }).code = "PDATA1";
        export function protoDataCode(): string { throw new ProtoDataError("proto data"); }
        export function unsettled(): Promise<string> { return new Promise(() => {}); }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let max64 = "C".repeat(64);
    for (export, expected_code) in [
        ("syncCoded", Some("XX000")),
        ("asyncCoded", Some("23505")),
        ("rejectedCoded", Some("game.invalid-input")),
        ("max64", Some(max64.as_str())),
        ("plain", None),
        ("emptyCode", None),
        ("spaceCode", None),
        ("ctrlCode", None),
        ("numCode", None),
        ("overlong65", None),
        ("overlong500", None),
        ("getterCode", None),
        ("ownReturnGetterCode", None),
        ("protoGetterCode", None),
        ("protoDataCode", Some("PDATA1")),
    ] {
        let fault = engine
            .call_stateless(&module, export, &[], None)
            .expect_err(export);
        match &fault {
            RuntimeFault::RuntimeError { source_code, .. } => {
                assert_eq!(source_code.as_deref(), expected_code, "{export}: {fault:?}");
            }
            other => panic!("{export}: expected RuntimeError, got {other:?}"),
        }
        let call_failure = fault.to_call_failure(export);
        assert_eq!(
            call_failure.source_code.as_deref(),
            expected_code,
            "{export}: {call_failure:?}"
        );
        assert_eq!(
            call_failure.failure_code(),
            expected_code.unwrap_or("error"),
            "{export}"
        );
    }

    // Internal/containment faults never carry an application source code.
    let unsettled = engine
        .call_stateless(&module, "unsettled", &[], None)
        .unwrap_err()
        .to_call_failure("unsettled");
    assert_eq!(unsettled.source_code, None);
    assert_eq!(unsettled.failure_code(), "error");

    let missing = engine
        .call_stateless(&module, "doesNotExist", &[], None)
        .unwrap_err()
        .to_call_failure("doesNotExist");
    assert_eq!(missing.source_code, None);
    assert_eq!(missing.failure_code(), "error");
}
