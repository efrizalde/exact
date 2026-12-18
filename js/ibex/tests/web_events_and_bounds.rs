//! Trust-boundary, reply-encoder containment, prototype-chain hole lookup,
//! fuel-vs-deadline policy, and top-level/fresh-eval OOM tests for `exact-js-ibex`.

use exact_js_api::{CallSignature, EngineConfig, JsEngine, RuntimeFault};
use exact_js_ibex::IbexEngine;
use exact_js_ibex_compile::compile_module;
use exact_js_value::Shape;
use exact_plan::Value;
use std::time::{Duration, Instant};

#[test]
fn seeded_web_events_refuse_frozen_intrinsic_mutation_and_dispatch() {
    let module = compile_module(
        "web_events_hardening.ts",
        r#"
        export function probeFrozenProtos(): {
            dispatchThrew: boolean;
            objProtoTargetUndef: boolean;
            abortThrew: boolean;
            objProtoAbortedUndef: boolean;
            objProtoReasonUndef: boolean;
            addOnProtoThrew: boolean;
            frozenEventThrew: boolean;
            etProtoFrozen: boolean;
            acProtoFrozen: boolean;
            normalDispatch: string;
        } {
            let dispatchThrew = false;
            try {
                EventTarget.prototype.dispatchEvent.call(new EventTarget(), Object.prototype as any);
            } catch (e: any) {
                dispatchThrew = e instanceof TypeError;
            }
            const objProtoTargetUndef = (Object.prototype as any).target === undefined;

            let abortThrew = false;
            try {
                AbortController.prototype.abort.call({ signal: Object.prototype } as any, "x");
            } catch (e: any) {
                abortThrew = e instanceof TypeError;
            }
            const objProtoAbortedUndef = (Object.prototype as any).aborted === undefined;
            const objProtoReasonUndef = (Object.prototype as any).reason === undefined;

            let addOnProtoThrew = false;
            try {
                EventTarget.prototype.addEventListener.call(Object.prototype as any, "x", () => {});
            } catch (e: any) {
                addOnProtoThrew = e instanceof TypeError;
            }

            let frozenEventThrew = false;
            try {
                const ev = Object.freeze(new Event("frozen"));
                new EventTarget().dispatchEvent(ev);
            } catch (e: any) {
                frozenEventThrew = e instanceof TypeError;
            }

            const et = new EventTarget();
            const seen: string[] = [];
            et.addEventListener("ping", (ev: any) => {
                seen.push(ev.type + ":" + (ev.target === et));
            }, { once: true });
            et.dispatchEvent(new Event("ping"));
            et.dispatchEvent(new Event("ping"));

            const ac = new AbortController();
            ac.signal.addEventListener("abort", (ev: any) => {
                seen.push(ev.type + ":" + ac.signal.aborted + ":" + ac.signal.reason);
            });
            ac.abort("done");

            return {
                dispatchThrew,
                objProtoTargetUndef,
                abortThrew,
                objProtoAbortedUndef,
                objProtoReasonUndef,
                addOnProtoThrew,
                frozenEventThrew,
                etProtoFrozen: Object.isFrozen(EventTarget.prototype),
                acProtoFrozen: Object.isFrozen(AbortController.prototype),
                normalDispatch: seen.join("|"),
            };
        }
        "#,
    )
    .unwrap();

    let sig = CallSignature {
        args: vec![],
        result: Some(Shape::record(vec![
            ("dispatchThrew".into(), Shape::Bool),
            ("objProtoTargetUndef".into(), Shape::Bool),
            ("abortThrew".into(), Shape::Bool),
            ("objProtoAbortedUndef".into(), Shape::Bool),
            ("objProtoReasonUndef".into(), Shape::Bool),
            ("addOnProtoThrew".into(), Shape::Bool),
            ("frozenEventThrew".into(), Shape::Bool),
            ("etProtoFrozen".into(), Shape::Bool),
            ("acProtoFrozen".into(), Shape::Bool),
            ("normalDispatch".into(), Shape::String),
        ])),
    };

    let mut engine = IbexEngine::new(EngineConfig {
        freeze_intrinsics: true,
        ..EngineConfig::default()
    })
    .unwrap();

    // Run twice to cover both first template capture and Pair C template reset.
    for _ in 0..2 {
        let out = engine
            .call_stateless(&module, "probeFrozenProtos", &[], Some(&sig))
            .expect("probeFrozenProtos succeeds");
        assert!(engine.last_used_template());
        let Value::Record(fields) = Value::from_bytes(&out.value_bytes).unwrap() else {
            panic!("expected record");
        };
        assert_eq!(
            fields[0],
            Value::Bool(true),
            "dispatchEvent must throw TypeError"
        );
        assert_eq!(
            fields[1],
            Value::Bool(true),
            "Object.prototype.target must remain undefined"
        );
        assert_eq!(fields[2], Value::Bool(true), "abort must throw TypeError");
        assert_eq!(
            fields[3],
            Value::Bool(true),
            "Object.prototype.aborted must remain undefined"
        );
        assert_eq!(
            fields[4],
            Value::Bool(true),
            "Object.prototype.reason must remain undefined"
        );
        assert_eq!(
            fields[5],
            Value::Bool(true),
            "addEventListener on Object.prototype must throw TypeError"
        );
        assert_eq!(
            fields[6],
            Value::Bool(true),
            "dispatchEvent on frozen Event must throw TypeError"
        );
        assert_eq!(
            fields[7],
            Value::Bool(true),
            "EventTarget.prototype must be frozen"
        );
        assert_eq!(
            fields[8],
            Value::Bool(true),
            "AbortController.prototype must be frozen"
        );
        assert_eq!(fields[9].as_str().unwrap(), "ping:true|abort:true:done");
    }
}

#[test]
fn array_hole_reads_walk_prototype_chain_without_interning() {
    let module = compile_module(
        "hole_proto.ts",
        r#"
        export function setProtoDenseArray(): number[] {
            const proto: number[] = [];
            proto[0] = 42;
            const a: number[] = [];
            a.length = 1;
            Object.setPrototypeOf(a, proto);
            return a;
        }
        export function arrayProtoSlot(): number[] {
            (Array.prototype as any)[3] = 9;
            return [1, 2, 3, , 5] as any;
        }
        export function proxyProtoHole(): number[] {
            const proto = new Proxy({}, {
                get(_target, prop) {
                    if (prop === "1") return 77;
                    return undefined;
                }
            });
            const a: any[] = [10, , 30];
            Object.setPrototypeOf(a, proto);
            return a;
        }
        "#,
    )
    .unwrap();

    let sig = CallSignature {
        args: vec![],
        result: Some(Shape::list(Shape::Number)),
    };

    let mut engine = IbexEngine::new(EngineConfig {
        freeze_intrinsics: false,
        ..EngineConfig::default()
    })
    .unwrap();

    let out1 = engine
        .call_stateless(&module, "setProtoDenseArray", &[], Some(&sig))
        .unwrap();
    assert_eq!(
        Value::from_bytes(&out1.value_bytes).unwrap(),
        Value::list(vec![Value::Number(42.0)])
    );

    let out2 = engine
        .call_stateless(&module, "arrayProtoSlot", &[], Some(&sig))
        .unwrap();
    assert_eq!(
        Value::from_bytes(&out2.value_bytes).unwrap(),
        Value::list(vec![
            Value::Number(1.0),
            Value::Number(2.0),
            Value::Number(3.0),
            Value::Number(9.0),
            Value::Number(5.0),
        ])
    );

    let out3 = engine
        .call_stateless(&module, "proxyProtoHole", &[], Some(&sig))
        .unwrap();
    assert_eq!(
        Value::from_bytes(&out3.value_bytes).unwrap(),
        Value::list(vec![
            Value::Number(10.0),
            Value::Number(77.0),
            Value::Number(30.0),
        ])
    );
}

/// A configured deadline governs the turn: it ends at the deadline, not earlier. The fuel
/// backstop of a zero-timeout turn is checked in the unit tests, where its budget is lowered.
#[test]
fn configured_deadline_uses_the_wall_clock() {
    let module = compile_module(
        "deadline.ts",
        r#"
        export function spin(): number {
            let x = 0;
            while (true) {
                x += 1;
            }
        }
        "#,
    )
    .unwrap();
    let mut timed_eng = IbexEngine::new(EngineConfig {
        runaway_timeout_ms: 20,
        ..EngineConfig::default()
    })
    .unwrap();
    let start = Instant::now();
    let err = timed_eng
        .call_stateless(&module, "spin", &[], None)
        .unwrap_err();
    let elapsed = start.elapsed();
    assert!(
        matches!(err, RuntimeFault::TurnTimeout { timeout_ms: 20 }),
        "expected TurnTimeout(20), got {err:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(20),
        "the 20 ms deadline must not fire early (took {elapsed:?})"
    );
    assert!(timed_eng.is_retired());
    assert_eq!(timed_eng.live_vm_count(), 0);
}

#[test]
fn top_level_init_and_fresh_eval_oom_report_memory_limit_exceeded_and_retire() {
    // 1. Top-level init OOM (during template capture probe).
    let init_oom_mod = compile_module(
        "init_oom.ts",
        r#"
        const kept: Uint8Array[] = [];
        while (true) {
            kept.push(new Uint8Array(1 << 20));
        }
        export function ok(): number { return 1; }
        "#,
    )
    .unwrap();
    let mut init_eng = IbexEngine::new(EngineConfig {
        memory_limit_bytes: 8 * 1024 * 1024,
        ..EngineConfig::default()
    })
    .unwrap();
    let err = init_eng
        .call_stateless(&init_oom_mod, "ok", &[], None)
        .unwrap_err();
    assert!(
        matches!(
            err,
            RuntimeFault::MemoryLimitExceeded {
                limit_bytes
            } if limit_bytes == 8 * 1024 * 1024
        ),
        "expected MemoryLimitExceeded on top-level init OOM, got {err:?}"
    );
    assert!(init_eng.is_retired());
    assert_eq!(init_eng.live_vm_count(), 0);

    // 2. Fresh-eval OOM (prelude cap invoked first -> caches FreshEval -> fresh eval OOMs).
    let fresh_oom_mod = compile_module(
        "fresh_oom.ts",
        r#"
        console.log("trigger-fresh-eval");
        const kept: Uint8Array[] = [];
        while (true) {
            kept.push(new Uint8Array(1 << 20));
        }
        export function ok(): number { return 1; }
        "#,
    )
    .unwrap();
    let mut fresh_eng = IbexEngine::new(EngineConfig {
        memory_limit_bytes: 8 * 1024 * 1024,
        ..EngineConfig::default()
    })
    .unwrap();
    let err = fresh_eng
        .call_stateless(&fresh_oom_mod, "ok", &[], None)
        .unwrap_err();
    assert!(
        matches!(
            err,
            RuntimeFault::MemoryLimitExceeded {
                limit_bytes
            } if limit_bytes == 8 * 1024 * 1024
        ),
        "expected MemoryLimitExceeded on fresh-eval OOM, got {err:?}"
    );
    assert!(fresh_eng.is_retired());
    assert_eq!(fresh_eng.live_vm_count(), 0);
}

#[test]
fn seeded_event_target_listener_storage_is_unforgeable_and_hidden() {
    let module = compile_module(
        "event_target_unforgeable.ts",
        r#"
        export function probeUnforgeable(): {
            namesBefore: number;
            symsBefore: number;
            ownKeysBefore: number;
            namesAfterAdd: number;
            symsAfterAdd: number;
            firedCount: number;
            plainObjThrows: boolean;
        } {
            const et = new EventTarget();
            const namesBefore = Object.getOwnPropertyNames(et).length;
            const symsBefore = Object.getOwnPropertySymbols(et).length;
            const ownKeysBefore = Reflect.ownKeys(et).length;

            let firedCount = 0;
            et.addEventListener("x", () => {
                firedCount += 1;
            });
            const namesAfterAdd = Object.getOwnPropertyNames(et).length;
            const symsAfterAdd = Object.getOwnPropertySymbols(et).length;

            // Attempt to forge or poison listener storage via the legacy hidden string key.
            (et as any)["\u0000#et_listeners"] = { length: 0xFFFFFFFF };
            et.dispatchEvent(new Event("x"));

            let plainObjThrows = false;
            try {
                EventTarget.prototype.dispatchEvent.call({} as any, new Event("x"));
            } catch (e: any) {
                plainObjThrows = e instanceof TypeError;
            }

            return {
                namesBefore,
                symsBefore,
                ownKeysBefore,
                namesAfterAdd,
                symsAfterAdd,
                firedCount,
                plainObjThrows,
            };
        }
        "#,
    )
    .unwrap();

    let sig = CallSignature {
        args: vec![],
        result: Some(Shape::record(vec![
            ("namesBefore".into(), Shape::Number),
            ("symsBefore".into(), Shape::Number),
            ("ownKeysBefore".into(), Shape::Number),
            ("namesAfterAdd".into(), Shape::Number),
            ("symsAfterAdd".into(), Shape::Number),
            ("firedCount".into(), Shape::Number),
            ("plainObjThrows".into(), Shape::Bool),
        ])),
    };

    let mut engine = IbexEngine::new(EngineConfig {
        freeze_intrinsics: true,
        runaway_timeout_ms: 500,
        ..EngineConfig::default()
    })
    .unwrap();

    for _ in 0..2 {
        let start = Instant::now();
        let out = engine
            .call_stateless(&module, "probeUnforgeable", &[], Some(&sig))
            .expect("probeUnforgeable must succeed without stalling");
        assert!(
            start.elapsed() < Duration::from_millis(500),
            "forged \\0#et_listeners must not stall dispatchEvent"
        );
        assert!(engine.last_used_template());
        let Value::Record(fields) = Value::from_bytes(&out.value_bytes).unwrap() else {
            panic!("expected record");
        };
        assert_eq!(
            fields[0],
            Value::Number(0.0),
            "getOwnPropertyNames must expose 0 slots"
        );
        assert_eq!(
            fields[1],
            Value::Number(0.0),
            "getOwnPropertySymbols must expose 0 slots"
        );
        assert_eq!(
            fields[2],
            Value::Number(0.0),
            "Reflect.ownKeys must expose 0 slots"
        );
        assert_eq!(
            fields[3],
            Value::Number(0.0),
            "adding listener must expose 0 string keys"
        );
        assert_eq!(
            fields[4],
            Value::Number(0.0),
            "adding listener must expose 0 symbol keys"
        );
        assert_eq!(
            fields[5],
            Value::Number(1.0),
            "forging \\0#et_listeners must not disrupt dispatch"
        );
        assert_eq!(
            fields[6],
            Value::Bool(true),
            "dispatchEvent on plain object must throw TypeError"
        );
    }
}

/// Abort state lives in host slots behind prototype getters, so own properties written on a
/// signal or controller neither block, undo, nor break `abort()` and `throwIfAborted()`.
#[test]
fn abort_state_ignores_own_property_tampering() {
    let module = compile_module(
        "abort_tampering.js",
        r#"
        function thrown(f) {
            try {
                f();
                return "none";
            } catch (e) {
                return e instanceof Error ? e.name + ":" + e.message : String(e);
            }
        }
        export function run() {
            const out = [];

            // 1. A shadowing `aborted` does not suppress the abort.
            const a = new AbortController();
            let events = 0;
            a.signal.addEventListener("abort", () => { events += 1; });
            out.push(thrown(() => { a.signal.aborted = true; }));
            Object.defineProperty(a.signal, "aborted", { value: true });
            a.abort("x");
            const getAborted = Object.getOwnPropertyDescriptor(AbortSignal.prototype, "aborted").get;
            const getReason = Object.getOwnPropertyDescriptor(AbortSignal.prototype, "reason").get;
            out.push(getAborted.call(a.signal) + ":" + getReason.call(a.signal) + ":" + events);
            out.push(thrown(() => a.signal.throwIfAborted()));

            // 2. A shadowing `aborted = false` does not undo it.
            const b = new AbortController();
            b.abort("y");
            Object.defineProperty(b.signal, "aborted", { value: false });
            out.push(thrown(() => b.signal.throwIfAborted()));

            // 3. A non-writable own `reason` does not make abort throw.
            const c = new AbortController();
            Object.defineProperty(c.signal, "reason", { value: 1, writable: false });
            out.push(thrown(() => c.abort()));
            const reason = getReason.call(c.signal);
            out.push(getAborted.call(c.signal) + ":" + reason.name + ":" + (reason instanceof DOMException));

            // 4. Replacing a controller's own `signal` does not redirect abort.
            const d = new AbortController();
            const original = d.signal;
            Object.defineProperty(d, "signal", { value: new AbortController().signal });
            d.abort("z");
            out.push(original.aborted + ":" + original.reason + ":" + d.signal.aborted);

            // 5. Getters and methods refuse receivers of another kind.
            out.push(thrown(() => getAborted.call({})));
            out.push(thrown(() => getReason.call(new EventTarget())));
            out.push(thrown(() => AbortController.prototype.abort.call(original)));
            out.push(thrown(() => AbortSignal.prototype.throwIfAborted.call(d)));
            const fresh = new AbortController();
            out.push(Reflect.ownKeys(fresh.signal).length + ":" + Reflect.ownKeys(fresh).length);

            // 6. Lockdown freezes intrinsic getters, including inherited ones.
            const typedArrayProto = Object.getPrototypeOf(Uint8Array.prototype);
            const getLength = Object.getOwnPropertyDescriptor(typedArrayProto, "length").get;
            const getSignal = Object.getOwnPropertyDescriptor(AbortController.prototype, "signal").get;
            out.push([getAborted, getLength, getSignal].map((f) => Object.isFrozen(f)).join(","));
            return out.join("|");
        }
        "#,
    )
    .unwrap();
    for freeze_intrinsics in [false, true] {
        let mut engine = IbexEngine::new(EngineConfig {
            freeze_intrinsics,
            ..EngineConfig::default()
        })
        .unwrap();
        let out = engine.call_stateless(&module, "run", &[], None).unwrap();
        let value = Value::from_bytes(&out.value_bytes).unwrap();
        let frozen = [freeze_intrinsics; 3].map(|f| f.to_string()).join(",");
        assert_eq!(
            value.as_str().unwrap(),
            [
                "TypeError:Cannot set property aborted of #<AbortSignal> which has only a getter",
                "true:x:1",
                "x",
                "y",
                "none",
                "true:AbortError:true",
                "true:z:false",
                "TypeError:receiver is not an AbortSignal",
                "TypeError:receiver is not an AbortSignal",
                "TypeError:receiver is not an AbortController",
                "TypeError:receiver is not an AbortSignal",
                "0:0",
                &frozen,
            ]
            .join("|"),
            "freeze_intrinsics = {freeze_intrinsics}"
        );
    }
}

/// A listener's exception neither stops later listeners nor reaches the dispatcher's caller.
#[test]
fn throwing_listener_does_not_stop_the_remaining_listeners() {
    let module = compile_module(
        "throwing_listener.js",
        r#"
        export function run() {
            const ac = new AbortController();
            let cleaned = false;
            ac.signal.addEventListener("abort", () => { throw new Error("a"); });
            ac.signal.addEventListener("abort", () => { cleaned = true; });
            let threw = false;
            try {
                ac.abort();
            } catch (e) {
                threw = true;
            }
            const target = new EventTarget();
            const seen = [];
            target.addEventListener("tick", () => { seen.push(1); throw new TypeError("b"); });
            target.addEventListener("tick", () => { seen.push(2); });
            const dispatched = target.dispatchEvent(new Event("tick"));
            return cleaned + ":" + threw + ":" + ac.signal.aborted + ":" + seen.join(",") + ":" + dispatched;
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine.call_stateless(&module, "run", &[], None).unwrap();
    let value = Value::from_bytes(&out.value_bytes).unwrap();
    assert_eq!(value.as_str().unwrap(), "true:false:true:1,2:true");
}

#[test]
fn init_fallback_triggers_on_wrapped_placeholder_capability_error() {
    let module = compile_module(
        "wrapped_cap_init.ts",
        r#"
        try {
            console.info("boot");
        } catch {
            throw new Error("logging unavailable");
        }
        export function ok(): number {
            return 42;
        }
        "#,
    )
    .unwrap();

    let sig = CallSignature {
        args: vec![],
        result: Some(Shape::Number),
    };
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    for expected_fallbacks in 1..=2u64 {
        let out = engine
            .call_stateless(&module, "ok", &[], Some(&sig))
            .expect("wrapped placeholder cap error must fall back to fresh eval and succeed");
        assert_eq!(
            Value::from_bytes(&out.value_bytes).unwrap(),
            Value::Number(42.0)
        );
        assert!(!engine.last_used_template());
        assert_eq!(engine.fresh_fallbacks(), expected_fallbacks);
        assert!(
            out.console_lines.iter().any(|l| l == "[info] boot"),
            "fresh eval must run console.info(\"boot\"), got {:?}",
            out.console_lines
        );
    }
}

#[test]
fn listener_removed_and_added_during_dispatch_waits_for_next_event() {
    let module = compile_module(
        "listener_order.js",
        r#"
        export function run() {
            const target = new EventTarget();
            const calls = [];
            const later = () => calls.push("later");
            target.addEventListener("change", () => {
                calls.push("first");
                target.removeEventListener("change", later);
                target.addEventListener("change", later);
            }, { once: true });
            target.addEventListener("change", later);
            target.addEventListener("change", () => calls.push("remaining"));
            target.dispatchEvent(new Event("change"));
            const first = calls.join(",");
            calls.length = 0;
            target.dispatchEvent(new Event("change"));
            return first + ";" + calls.join(",");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine.call_stateless(&module, "run", &[], None).unwrap();
    let value = Value::from_bytes(&out.value_bytes).unwrap();
    assert_eq!(value.as_str().unwrap(), "first,remaining;remaining,later");
}

#[test]
fn abort_from_an_abort_listener_dispatches_once_with_the_first_reason() {
    let module = compile_module(
        "nested_abort.js",
        r#"
        export function run() {
            const controller = new AbortController();
            const signal = controller.signal;
            const seen = [];
            signal.addEventListener("abort", () => {
                controller.abort("inner");
                seen.push(signal.aborted + ":" + signal.reason);
            });
            controller.abort("outer");
            controller.abort("later");
            return signal.aborted + ":" + signal.reason + ";" + seen.join(",");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine.call_stateless(&module, "run", &[], None).unwrap();
    let value = Value::from_bytes(&out.value_bytes).unwrap();
    assert_eq!(value.as_str().unwrap(), "true:outer;true:outer");
}

#[test]
fn boxed_string_exotic_indices_agree_at_utf16_boundaries() {
    let module = compile_module(
        "string_indices.js",
        r#"
        export function run() {
            const s = new String("a".repeat(298) + "🙂");
            const d = Object.getOwnPropertyDescriptor(s, "299");
            const before = Reflect.ownKeys(s);
            function read(value) { return value[299]; }
            const short = new String("a");
            const shortValue = read(short);
            const longValue = read(s);
            const presence = [299 in s, 300 in s, Object.hasOwn(s, 299),
                              s.propertyIsEnumerable(299), Object.keys(s).length === 300];
            const inherited = Object.create(s);
            const setInherited = Reflect.set(inherited, "299", "b");
            const setOwn = Reflect.set(s, "299", "b");
            const deleted = Reflect.deleteProperty(s, "299");
            const redefined = Reflect.defineProperty(s, "299", {value: "b"});
            const confirmed = Reflect.defineProperty(s, "299", {value: d?.value});
            s[301] = "z";
            const keys = Reflect.ownKeys(s);
            return [shortValue === undefined, longValue?.charCodeAt(0) === 56898,
                    presence.join(",") === "true,false,true,true,true",
                    d?.value.charCodeAt(0) === 56898, d?.enumerable, !d?.configurable, !d?.writable,
                    !setInherited, !setOwn, !deleted, !redefined, confirmed,
                    before.length === 301, keys[299] === "299", keys[300] === "301", keys[301] === "length",
                    Array.prototype.indexOf.call(s, d?.value) === 299,
                    Array.prototype.every.call(s, (_, i) => i <= 299),
                    Array.prototype.some.call({__proto__: s, length: 300}, (_, i) => i === 299)
                   ].every(x => x === true);
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig {
        freeze_intrinsics: false,
        ..EngineConfig::default()
    })
    .unwrap();
    let out = engine.call_stateless(&module, "run", &[], None).unwrap();
    assert_eq!(
        Value::from_bytes(&out.value_bytes).unwrap(),
        Value::Bool(true)
    );
}

#[test]
fn generic_array_methods_stop_at_typed_array_numeric_indices() {
    let module = compile_module(
        "typed_array_inheritance.js",
        r#"
        export function run() {
            function check(view, count) {
                const receiver = Object.create(view);
                Object.defineProperty(receiver, "length", { value: 6 });
                let visited = 0;
                const every = Array.prototype.every.call(receiver, (_, i) => {
                    visited++;
                    return i < count;
                });
                return every && visited === count &&
                    !Array.prototype.some.call(receiver, (_, i) => i >= count) &&
                    Array.prototype.indexOf.call(receiver, 77) === -1 &&
                    Array.prototype.includes.call(receiver, 77) === false &&
                    Array.prototype.find.call(receiver, x => x === 77) === undefined;
            }
            const dense = new Uint8Array([1, 2]);
            Object.setPrototypeOf(dense, [,,,,,77]);
            const densePrototype = check(dense, 2);
            Uint8Array.prototype[5] = 77;
            const view = new Uint8Array([1, 2]);
            Object.defineProperty(view, "length", { value: 6 });
            const live = check(view, 2) && !Array.prototype.includes.call(view, 77);
            const buffer = view.buffer;
            buffer.transfer();
            return densePrototype && live && buffer.byteLength === 0 && check(view, 0) &&
                Array.prototype.indexOf.call(view, 77) === -1;
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig {
        freeze_intrinsics: false,
        ..EngineConfig::default()
    })
    .unwrap();
    let out = engine.call_stateless(&module, "run", &[], None).unwrap();
    assert_eq!(
        Value::from_bytes(&out.value_bytes).unwrap(),
        Value::Bool(true)
    );
}

#[test]
fn reply_array_reads_a_dense_inherited_value_beyond_fast_walk() {
    let module = compile_module(
        "deep_inherited_reply.js",
        r#"
        export function run() {
            let prototype = [42];
            for (let i = 0; i < 1025; i++) prototype = Object.create(prototype);
            const output = new Array(1);
            Object.setPrototypeOf(output, prototype);
            return output;
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine.call_stateless(&module, "run", &[], None).unwrap();
    assert_eq!(
        Value::from_bytes(&out.value_bytes).unwrap(),
        Value::list(vec![Value::Number(42.0)])
    );
}

/// `URLSearchParams` and `Headers` keep their pairs in host records. A typed array in place of
/// a pair, a forged object or another class's instance in place of the receiver, and a pair of
/// the wrong length each throw `TypeError`; a sparse sequence of 2^31 - 1 items throws at its
/// first hole without reserving memory for the rest; and a frozen instance still records its
/// pairs while it keeps no own property.
#[test]
fn seeded_url_search_params_and_headers_keep_pairs_in_host_records() {
    let module = compile_module(
        "pair_records.js",
        r#"
        function refusal(f) {
            try { f(); return "none"; } catch (e) { return e instanceof TypeError ? "TypeError" : String(e); }
        }
        export function refusals() {
            const view = new Uint8Array(new ArrayBuffer(1024), 1, 10);
            const forged = { "\0#usp_pairs": view, "\0#hdr_pairs": view };
            const params = new URLSearchParams("x=1");
            const headers = new Headers({ A: " 1 " });
            return [
                refusal(() => new URLSearchParams([view])),
                refusal(() => new Headers([view])),
                refusal(() => new URLSearchParams(new Array(0x7fffffff))),
                refusal(() => new Headers(new Array(0x7fffffff))),
                refusal(() => new URLSearchParams([["only"]])),
                refusal(() => URLSearchParams.prototype.append.call(forged, "k", "v")),
                refusal(() => Headers.prototype.get.call(forged, "k")),
                refusal(() => URLSearchParams.prototype.toString.call(headers)),
                refusal(() => Headers.prototype.get.call(params, "x")),
                refusal(() => EventTarget.prototype.addEventListener.call(params, "x", () => {})),
                refusal(() => URLSearchParams.prototype.toString.call(new EventTarget())),
            ].join(" ");
        }
        export function frozen() {
            const params = Object.freeze(new URLSearchParams("a=1"));
            params.append("b", "2");
            const headers = Object.freeze(new Headers([["A", " 1 "]]));
            headers.set("b", "2");
            return [
                params.toString(),
                params.size,
                Object.getOwnPropertyNames(params).length,
                Object.isFrozen(params),
                headers.get("a") + "," + headers.get("b"),
                Object.getOwnPropertyNames(headers).length,
                new URLSearchParams(params).toString(),
                new Headers(headers).get("b"),
                new URLSearchParams({ p: 1, q: "two" }).toString(),
                new URL("https://h.test/p?k=v").searchParams.get("k"),
                (() => { const u = new URLSearchParams("q=1"); u.extra = 5; return u.extra + u.get("q"); })(),
            ].join(" ");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let mut text = |export: &str| {
        let out = engine.call_stateless(&module, export, &[], None);
        let out = out.unwrap_or_else(|e| panic!("{export}: {e:?}"));
        let value = Value::from_bytes(&out.value_bytes).unwrap();
        value.as_str().map(str::to_owned).unwrap_or_default()
    };
    assert_eq!(text("refusals"), ["TypeError"; 11].join(" "));
    assert_eq!(
        text("frozen"),
        "a=1&b=2 2 0 true 1,2 0 a=1&b=2 2 p=1&q=two v 51"
    );
}

/// A spread of more arguments than one call takes throws `RangeError` before any argument is
/// read: `apply` with a sparse array of 2^31 - 1 items, `Reflect.apply` and `Reflect.construct`
/// with an array-like of length 10^12, and `apply` one past 262,144. Under the bound the
/// arguments arrive.
#[test]
fn seeded_apply_refuses_more_arguments_than_one_call_takes() {
    let module = compile_module(
        "apply_bound.js",
        r#"
        function refusal(f) {
            try { f(); return "none"; } catch (e) { return e instanceof RangeError ? "RangeError" : String(e); }
        }
        export function spreads() {
            const count = (...a) => a.length;
            return [
                refusal(() => (() => {}).apply(null, new Array(0x7fffffff))),
                refusal(() => Reflect.apply(() => {}, null, { length: 1e12 })),
                refusal(() => Reflect.construct(Object, { length: 1e12 })),
                refusal(() => count.apply(null, { length: 262145 })),
                count.apply(null, new Array(1000)),
                count.apply(null, { length: 3 }),
                Reflect.apply(count, null, [1, 2, 3, 4]),
                Reflect.construct(Array, [1, 2]).length,
            ].join(" ");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine
        .call_stateless(&module, "spreads", &[], None)
        .unwrap();
    let value = Value::from_bytes(&out.value_bytes).unwrap();
    assert_eq!(
        value.as_str(),
        Some("RangeError RangeError RangeError RangeError 1000 3 4 2")
    );
}

/// A typed array or a `String` object as a pair init is a sequence whose items are never
/// pairs: refused, or empty, before any index is named. A 4 Mi-element view is refused at once.
#[test]
fn seeded_indexed_objects_as_pair_inits_are_refused_before_any_index_is_named() {
    let module = compile_module(
        "indexed_inits.js",
        r#"
        function refusal(f) {
            try { f(); return "none"; } catch (e) { return e.constructor.name; }
        }
        export function indexed() {
            const view = new Uint8Array(1 << 22);
            return [
                refusal(() => new Headers(view)),
                refusal(() => new URLSearchParams(view)),
                refusal(() => new Headers(new String("ab"))),
                new Headers(new Uint8Array(0)).has("0"),
                new URLSearchParams(new String("")).size,
                new URLSearchParams({ a: 1, b: "2" }).toString(),
                new Headers({ A: " 1 " }).get("a"),
            ].join(" ");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine
        .call_stateless(&module, "indexed", &[], None)
        .unwrap();
    let value = Value::from_bytes(&out.value_bytes).unwrap();
    assert_eq!(
        value.as_str(),
        Some("TypeError TypeError TypeError false 0 a=1&b=2 1")
    );
}

/// A proxy as a pair init is judged by the object its chain of proxies forwards to, before any
/// trap runs or any key is named: a 10^6-element typed array or a `String` object behind one or
/// two proxies is refused with `TypeError` as it is unwrapped, an empty one adds nothing, and an
/// `Array` with more elements than a record holds is refused with `RangeError`.
#[test]
fn seeded_a_proxied_pair_init_is_judged_by_its_target_before_any_key_is_named() {
    let module = compile_module(
        "proxied_inits.js",
        r#"
        function refusal(f) {
            try { f(); return "none"; } catch (e) { return e.constructor.name; }
        }
        export function proxied() {
            let traps = 0;
            const counting = {
                ownKeys(t) { traps++; return Reflect.ownKeys(t); },
                get(t, k) { traps++; return Reflect.get(t, k); },
            };
            const view = new Uint8Array(1_000_000);
            return [
                refusal(() => new Headers(new Proxy(view, {}))),
                refusal(() => new URLSearchParams(new Proxy(new Proxy(view, {}), counting))),
                refusal(() => new Headers(new Proxy(new String("ab"), counting))),
                refusal(() => new Headers(new Proxy(new Array(65537).fill(["a", "b"]), counting))),
                traps,
                new Headers(new Proxy(new Uint8Array(0), counting)).has("0"),
                new URLSearchParams(new Proxy({ a: 1 }, {})).toString(),
            ].join(" ");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine
        .call_stateless(&module, "proxied", &[], None)
        .unwrap();
    let value = Value::from_bytes(&out.value_bytes).unwrap();
    assert_eq!(
        value.as_str(),
        Some("TypeError TypeError TypeError RangeError 0 false a=1")
    );
}

/// A pair record holds at most 65,536 pairs, which bounds each method's work and keeps every
/// index of its `Array` below the one the VM stores as a property, which a dense read misses.
/// At the limit the last pair reads back; one more, appended or in an init, is refused with
/// `RangeError`, and a refused append leaves the record as it was.
#[test]
fn seeded_a_pair_record_stops_at_its_limit() {
    let module = compile_module(
        "pair_limit.js",
        r#"
        function refusal(f) {
            try { f(); return "none"; } catch (e) { return e.constructor.name; }
        }
        export function boundary() {
            const params = new URLSearchParams("k=v&".repeat(65535) + "last=end");
            const before = [params.size, params.get("last")];
            const appended = refusal(() => params.append("x", "y"));
            return [
                ...before,
                appended,
                params.size,
                params.get("last"),
                refusal(() => new URLSearchParams("k=v&".repeat(65537))),
                refusal(() => new Headers(new Array(65537).fill(["a", "b"]))),
                new Headers(new Array(65536).fill(["a", "b"])).get("a").length,
            ].join(" ");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine
        .call_stateless(&module, "boundary", &[], None)
        .unwrap();
    let value = Value::from_bytes(&out.value_bytes).unwrap();
    assert_eq!(
        value.as_str(),
        Some("65536 end RangeError 65536 end RangeError RangeError 196606")
    );
}

/// An array that holds itself, directly or through another array, joins its cycle as the
/// empty string through `join`, `toString`, `toLocaleString`, `String`, a template and a
/// default `sort`'s keys, instead of recursing until the native stack overflows. A join that
/// throws part way leaves no receiver marked as being joined. Joins nest 512 deep; one deeper
/// throws `RangeError`. An element without a callable `toLocaleString` throws `TypeError`.
#[test]
fn seeded_a_cyclic_array_joins_its_cycle_as_empty() {
    let module = compile_module(
        "cyclic_join.js",
        r#"
        function refusal(f) {
            try { f(); return "none"; } catch (e) { return e.constructor.name; }
        }
        export function cyclic() {
            const a = [1];
            a.push(a, 2);
            const b = [];
            const c = [b, "c"];
            b.push(c, "b");
            const sorted = [a, 1].sort();
            const t = [1, { toString() { throw new TypeError("t"); } }];
            const thrown = refusal(() => [t, a].join());
            t[1] = t;
            let deep = [1];
            for (let i = 0; i < 511; i++) deep = [deep];
            return [
                a.join(),
                a.join("-"),
                String(a),
                `${a}`,
                sorted[0] === 1 && sorted[1] === a,
                b.join(),
                thrown,
                t.join(),
                deep.join(),
                refusal(() => [deep].join()),
                a.toLocaleString(),
                refusal(() => [deep].toLocaleString()),
                refusal(() => [Object.create(null)].toLocaleString()),
            ].join(" ");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine.call_stateless(&module, "cyclic", &[], None).unwrap();
    let value = Value::from_bytes(&out.value_bytes).unwrap();
    assert_eq!(
        value.as_str(),
        Some("1,,2 1--2 1,,2 1,,2 true ,c,b TypeError 1, 1 RangeError 1,,2 RangeError TypeError")
    );
}

/// A join entered again while it reads its receiver's `length`, before it has marked the
/// receiver as being joined (an object whose `length` is itself and whose `valueOf` is `join`
/// or `toLocaleString`), counts toward the 512 joins that may nest, and past them throws
/// `RangeError` instead of overflowing the native stack. Each refused join leaves the count as
/// it was: a join after them joins.
#[test]
fn seeded_a_join_entered_again_through_its_length_is_refused() {
    let module = compile_module(
        "reentered_join.js",
        r#"
        function refusal(f) {
            try { f(); return "none"; } catch (e) { return e.constructor.name; }
        }
        export function reentered() {
            const through = (method) => {
                const o = { valueOf: method };
                o.length = o;
                return o;
            };
            const { join, toLocaleString } = Array.prototype;
            return [
                refusal(() => toLocaleString.call(through(toLocaleString))),
                refusal(() => join.call(through(join))),
                refusal(() => join.call(through(toLocaleString))),
                [1, [2, [3]]].join(),
            ].join(" ");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine
        .call_stateless(&module, "reentered", &[], None)
        .unwrap();
    let value = Value::from_bytes(&out.value_bytes).unwrap();
    assert_eq!(
        value.as_str(),
        Some("RangeError RangeError RangeError 1,2,3")
    );
}

/// An `ownKeys` trap on a pair init that names more keys than a record holds is refused with
/// `RangeError` once its result's length is read, before any key is read, interned or looked
/// up, however many it names: the result's element reads and the init's descriptor traps are
/// counted at 65,537 and at eight times as many keys, and stay 0. The same holds when the
/// init's trap names no keys and its target, itself a proxy, names too many: the target's keys
/// are read under the same limit to check the trap against them. At the limit the keys are
/// read: 65,536 copies of one name are refused as duplicates at the second.
#[test]
fn seeded_a_proxy_naming_more_keys_than_a_record_holds_is_refused_before_any_is_read() {
    let module = compile_module(
        "proxied_keys.js",
        r#"
        function refusal(f) {
            try { f(); return "none"; } catch (e) { return e.constructor.name; }
        }
        export function named() {
            let reads = 0;
            let described = 0;
            const keys = (n, distinct) => new Proxy({}, {
                get(t, k) {
                    if (k === "length") return n;
                    reads++;
                    return distinct ? "k" + String(k) : "k";
                },
            });
            const init = (n, distinct = true) => new Proxy({}, {
                ownKeys() { return keys(n, distinct); },
                getOwnPropertyDescriptor() { described++; return undefined; },
            });
            const behind = (n) => new Proxy(init(n), { ownKeys() { return []; } });
            const out = [];
            for (const n of [65537, 8 * 65537]) {
                out.push(refusal(() => new Headers(init(n))));
                out.push(refusal(() => new URLSearchParams(init(n))));
                out.push(reads, described);
                out.push(refusal(() => new Headers(behind(n))));
                out.push(refusal(() => new URLSearchParams(behind(n))));
                out.push(reads, described);
            }
            out.push(refusal(() => new Headers(init(65536, false))), reads, described);
            return out.join(" ");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine.call_stateless(&module, "named", &[], None).unwrap();
    let value = Value::from_bytes(&out.value_bytes).unwrap();
    assert_eq!(
        value.as_str(),
        Some(concat!(
            "RangeError RangeError 0 0 RangeError RangeError 0 0 ",
            "RangeError RangeError 0 0 RangeError RangeError 0 0 TypeError 2 0"
        ))
    );
}

/// A pair init behind a chain of at most 1,024 proxies is read through it; one behind more is
/// refused with `RangeError` before any trap runs, at 1,025 links and at eight times as many.
#[test]
fn seeded_a_pair_init_behind_more_proxies_than_it_follows_is_refused() {
    let module = compile_module(
        "proxy_chain.js",
        r#"
        function refusal(f) {
            try { f(); return "none"; } catch (e) { return e.constructor.name; }
        }
        export function chained() {
            let traps = 0;
            const counting = {
                ownKeys(t) { traps++; return Reflect.ownKeys(t); },
                get(t, k) { traps++; return Reflect.get(t, k); },
            };
            const chain = (links) => {
                let p = { a: "1" };
                for (let i = 1; i < links; i++) p = new Proxy(p, {});
                return new Proxy(p, counting);
            };
            const atLimit = new Headers(chain(1024)).get("a");
            const counted = traps;
            traps = 0;
            return [
                atLimit,
                counted > 0,
                refusal(() => new Headers(chain(1025))),
                refusal(() => new URLSearchParams(chain(8 * 1025))),
                traps,
            ].join(" ");
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine
        .call_stateless(&module, "chained", &[], None)
        .unwrap();
    let value = Value::from_bytes(&out.value_bytes).unwrap();
    assert_eq!(value.as_str(), Some("1 true RangeError RangeError 0"));
}

#[test]
fn btoa_encodes_binary_strings_and_refuses_non_bytes() {
    let module = compile_module(
        "base64.ts",
        r#"
        export function encode(): string {
            let invalid = "", missing = "";
            try { btoa("\u0100"); } catch (e) { invalid = e.name; }
            try { btoa(); } catch (e) { missing = e.name; }
            return [btoa(""), btoa("abc"), btoa("\xff"), btoa("\0a"),
                btoa(123), invalid, missing].join("|");
        }
    "#,
    )
    .unwrap();
    let sig = CallSignature {
        args: vec![],
        result: Some(Shape::String),
    };
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    for _ in 0..2 {
        let out = engine
            .call_stateless(&module, "encode", &[], Some(&sig))
            .unwrap();
        assert_eq!(
            Value::from_bytes(&out.value_bytes)
                .unwrap()
                .as_str()
                .unwrap(),
            "|YWJj|/w==|AGE=|MTIz|InvalidCharacterError|TypeError"
        );
    }
}
