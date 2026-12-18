//! Pair C `RealmTemplate` bursts, ordinary `[[Get]]` seam parity, detached buffers,
//! and containment tests for `exact-js-ibex` (`LLP 1208` D2, D3, D5).

use exact_engine_api::{Call, Reply};
use exact_js_api::{
    BytecodeFormat, CallSignature, EngineConfig, JsEngine, RuntimeFault, StatelessDispatcher,
    StatelessGrants,
};
use exact_js_ibex::{IbexEngine, IbexRuntime};
use exact_js_ibex_compile::compile_module;
use exact_js_value::Shape;
use exact_plan::Value;
use std::collections::BTreeMap;

#[test]
fn pair_c_realm_template_20_call_burst_has_zero_cross_call_leakage() {
    let module = compile_module(
        "counter.ts",
        r#"
        let calls = 0;
        const scratch: number[] = [];
        export function bump(x: number): { value: number; uuid: string; frozen: boolean } {
            calls += 1;
            scratch.push(x);
            console.log("bump", x, calls);
            return {
                value: x * 10 + calls + scratch.length,
                uuid: crypto.randomUUID(),
                frozen: Object.isFrozen(Object.prototype),
            };
        }
        "#,
    )
    .expect("compiles TS to .ibc")
    .with_grants(StatelessGrants::CRYPTO_RANDOM);
    assert_eq!(module.format, BytecodeFormat::Ibex);

    let sig = CallSignature {
        args: vec![Shape::Number],
        result: Some(Shape::record(vec![
            ("value".into(), Shape::Number),
            ("uuid".into(), Shape::String),
            ("frozen".into(), Shape::Bool),
        ])),
    };

    let cfg = EngineConfig {
        agent_seed: Some(0x5eed_cafe),
        ..EngineConfig::default()
    };
    let mut engine = IbexEngine::new(cfg.clone()).unwrap();
    let mut seen_uuids = Vec::new();
    for i in 0..20u32 {
        let out = engine
            .call_stateless(&module, "bump", &[Value::Number(i as f64)], Some(&sig))
            .expect("call succeeds");
        assert!(
            engine.last_used_template(),
            "expected Pair C template reset"
        );
        assert_eq!(out.entropy_draws, 1);
        assert_eq!(out.console_lines, vec![format!("[log] bump {i} 1")]);
        let Value::Record(fields) = Value::from_bytes(&out.value_bytes).unwrap() else {
            panic!("expected record");
        };
        assert_eq!(fields[0], Value::Number((i as f64) * 10.0 + 2.0));
        let uuid = fields[1].as_str().unwrap().to_owned();
        assert_eq!(uuid.len(), 36);
        assert!(!seen_uuids.contains(&uuid), "UUID stream must advance");
        seen_uuids.push(uuid);
        assert_eq!(fields[2], Value::Bool(true));
    }
    assert_eq!(engine.template_resets(), 20);
    assert_eq!(engine.fresh_fallbacks(), 0);

    // Determinism check: a second engine with the same agent_seed produces identical UUIDs.
    let mut replay = IbexEngine::new(cfg).unwrap();
    for (i, expected_uuid) in seen_uuids.iter().enumerate() {
        let out = replay
            .call_stateless(&module, "bump", &[Value::Number(i as f64)], Some(&sig))
            .unwrap();
        let Value::Record(fields) = Value::from_bytes(&out.value_bytes).unwrap() else {
            panic!("expected record");
        };
        assert_eq!(fields[1].as_str().unwrap(), expected_uuid.as_str());
    }
}

#[test]
fn init_time_host_cap_invocation_falls_back_cleanly_to_fresh_eval() {
    let module = compile_module(
        "init_cap.ts",
        r#"
        const bootId = crypto.randomUUID();
        console.warn("boot", bootId.length);
        export function getBootId(): string {
            return bootId;
        }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CRYPTO_RANDOM);
    let sig = CallSignature {
        args: vec![],
        result: Some(Shape::String),
    };
    let mut engine = IbexEngine::new(EngineConfig {
        agent_seed: Some(7),
        ..EngineConfig::default()
    })
    .unwrap();
    let out1 = engine
        .call_stateless(&module, "getBootId", &[], Some(&sig))
        .unwrap();
    assert!(!engine.last_used_template());
    assert_eq!(out1.entropy_draws, 1);
    assert_eq!(out1.console_lines, vec!["[warn] boot 36".to_string()]);
    let out2 = engine
        .call_stateless(&module, "getBootId", &[], Some(&sig))
        .unwrap();
    assert!(!engine.last_used_template());
    assert_ne!(out1.value_bytes, out2.value_bytes);
    assert_eq!(engine.template_resets(), 0);
    assert_eq!(engine.fresh_fallbacks(), 2);
}

#[test]
fn seam_ordinary_get_invokes_getters_proxies_and_refuses_non_finite() {
    let module = compile_module(
        "seam.ts",
        r#"
        export function getterRecord(): { a: number; b: string } {
            const obj: any = {};
            let count = 0;
            Object.defineProperty(obj, "a", { get() { count += 1; return 40 + count; }, enumerable: true });
            Object.defineProperty(obj, "b", { get() { return "seen-" + count; }, enumerable: true });
            return obj;
        }
        export function proxyRecord(): { a: number; b: string } {
            return new Proxy({ a: 1, b: "raw" }, {
                get(target, prop) {
                    if (prop === "a") return 99;
                    if (prop === "b") return "from-proxy";
                    return (target as any)[prop];
                },
                ownKeys() {
                    while (true) {}
                }
            });
        }
        export function throwingGetter(): { a: number; b: string } {
            return {
                get a() { throw new Error("boom-getter"); },
                b: "ok",
            };
        }
        export function nanNumber(): number {
            return NaN;
        }
        "#,
    )
    .unwrap();

    let rec_sig = CallSignature {
        args: vec![],
        result: Some(Shape::record(vec![
            ("a".into(), Shape::Number),
            ("b".into(), Shape::String),
        ])),
    };
    let num_sig = CallSignature {
        args: vec![],
        result: Some(Shape::Number),
    };

    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();

    let g = engine
        .call_stateless(&module, "getterRecord", &[], Some(&rec_sig))
        .unwrap();
    assert_eq!(
        Value::from_bytes(&g.value_bytes).unwrap(),
        Value::record(vec![Value::Number(41.0), Value::str("seen-1")])
    );

    // Proxy ownKeys() trap must NEVER be called while reading declared fields.
    let p = engine
        .call_stateless(&module, "proxyRecord", &[], Some(&rec_sig))
        .unwrap();
    assert_eq!(
        Value::from_bytes(&p.value_bytes).unwrap(),
        Value::record(vec![Value::Number(99.0), Value::str("from-proxy")])
    );

    let err = engine
        .call_stateless(&module, "throwingGetter", &[], Some(&rec_sig))
        .unwrap_err();
    assert!(
        matches!(err, RuntimeFault::RuntimeError { detail, .. } if detail.contains("boom-getter"))
    );
    assert!(!engine.is_retired());

    let err = engine
        .call_stateless(&module, "nanNumber", &[], Some(&num_sig))
        .unwrap_err();
    assert!(
        matches!(err, RuntimeFault::RuntimeError { detail, .. } if detail.contains("non-finite"))
    );
}

#[test]
fn detached_buffer_scope_detaches_retained_view_on_return() {
    let module = compile_module(
        "detach.ts",
        r#"
        let leaked: Uint8Array | null = null;
        export function take(buf: ArrayBuffer): number {
            leaked = new Uint8Array(buf);
            return leaked[0] + leaked[1] + leaked.byteLength;
        }
        export function inspectAfter(): number {
            return leaked ? leaked.byteLength : -1;
        }
        "#,
    )
    .unwrap();

    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let v = engine
        .call_with_detached_buffer(&module, "take", None, &[10, 20, 30])
        .unwrap();
    assert_eq!(v, Value::Number(33.0));

    let after = engine
        .call_with_detached_buffer(&module, "take", Some("inspectAfter"), &[10, 20, 30])
        .unwrap();
    assert_eq!(after, Value::Number(0.0));
}

#[test]
fn containment_oom_timeout_retirement_and_stateless_dispatcher_replacement() {
    let module = compile_module(
        "hazards.ts",
        r#"
        export function spin(): number { while (true) {} }
        export function oomArrayBuffer(): number {
            const kept: Uint8Array[] = [];
            while (true) kept.push(new Uint8Array(1024 * 1024));
        }
        export function ok(n: number): number { return n * 2 + 1; }
        export async function digestLen(): Promise<number> {
            const bytes = new Uint8Array([1, 2, 3, 4]);
            const digest = await crypto.subtle.digest("SHA-256", bytes);
            return digest.byteLength;
        }
        export function pending(): Promise<number> {
            return new Promise(() => {});
        }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CRYPTO_RANDOM);

    let tight = EngineConfig {
        memory_limit_bytes: 8 * 1024 * 1024,
        runaway_timeout_ms: 80,
        ..EngineConfig::default()
    };

    let mut sigs = BTreeMap::new();
    sigs.insert(
        "spin".into(),
        CallSignature {
            args: vec![],
            result: Some(Shape::Number),
        },
    );
    sigs.insert(
        "oomArrayBuffer".into(),
        CallSignature {
            args: vec![],
            result: Some(Shape::Number),
        },
    );
    sigs.insert(
        "ok".into(),
        CallSignature {
            args: vec![Shape::Number],
            result: Some(Shape::Number),
        },
    );
    sigs.insert(
        "digestLen".into(),
        CallSignature {
            args: vec![],
            result: Some(Shape::Number),
        },
    );
    sigs.insert(
        "pending".into(),
        CallSignature {
            args: vec![],
            result: Some(Shape::Number),
        },
    );

    // 1. Runaway timeout retires VM (live_vm_count == 0) and dispatcher replaces cleanly.
    let mut dispatcher = StatelessDispatcher::new(
        tight.clone(),
        |cfg| IbexEngine::new(cfg.clone()),
        module.clone(),
        sigs.clone(),
    )
    .unwrap();

    let Reply::Called(Err(fail)) = dispatcher.answer(&Call {
        capability: (),
        target: "spin".into(),
        source: "spin".into(),
        args: Value::list(vec![]).to_bytes(),
    }) else {
        panic!("expected timeout failure");
    };
    assert!(fail.message.starts_with("[js:timeout]"), "{}", fail.message);
    assert_eq!(dispatcher.live_vm_count(), 0, "0 retained dead VMs");

    // Next call replaces the retired VM automatically and succeeds via call_stateless_bytes!
    let Reply::Called(Ok(bytes)) = dispatcher.answer(&Call {
        capability: (),
        target: "ok".into(),
        source: "ok".into(),
        args: Value::list(vec![Value::Number(21.0)]).to_bytes(),
    }) else {
        panic!("expected recovery after replacement");
    };
    assert_eq!(Value::from_bytes(&bytes).unwrap(), Value::Number(43.0));
    assert_eq!(dispatcher.replacements(), 1);

    // 2. External Uint8Array OOM retires VM cleanly with `[js:oom]` (generous timeout so OOM wins).
    let oom_cfg = EngineConfig {
        memory_limit_bytes: 8 * 1024 * 1024,
        runaway_timeout_ms: 5_000,
        ..EngineConfig::default()
    };
    let mut oom_dispatcher = StatelessDispatcher::new(
        oom_cfg,
        |cfg| IbexEngine::new(cfg.clone()),
        module.clone(),
        sigs.clone(),
    )
    .unwrap();
    let Reply::Called(Err(fail)) = oom_dispatcher.answer(&Call {
        capability: (),
        target: "oomArrayBuffer".into(),
        source: "oomArrayBuffer".into(),
        args: Value::list(vec![]).to_bytes(),
    }) else {
        panic!("expected OOM failure");
    };
    assert!(
        fail.message.starts_with("[js:oom]"),
        "expected [js:oom], got: {}",
        fail.message
    );
    assert_eq!(oom_dispatcher.live_vm_count(), 0);

    // 3. Host carrier external ArrayBuffer OOM cap test.
    let mut oom_eng = IbexEngine::new(tight.clone()).unwrap();
    let err = oom_eng
        .test_carrier_buffer_oom(32, 1024 * 1024)
        .unwrap_err();
    assert!(matches!(err, RuntimeFault::MemoryLimitExceeded { .. }));
    assert!(oom_eng.is_retired());
    assert_eq!(oom_eng.live_vm_count(), 0);

    // 4. Async crypto.subtle.digest resolves cleanly via microtask drain; unsettled Promise refused.
    let mut rt = IbexRuntime::from_bytecode("hazards", module.bytes.to_vec(), sigs, tight).unwrap();
    assert_eq!(rt.call("digestLen", &[]).unwrap(), Value::Number(32.0));
    let pending_err = rt.call("pending", &[]).unwrap_err();
    assert!(
        pending_err.to_string().contains("[js:unsettled-microtask]"),
        "{pending_err}"
    );
}

#[test]
fn seeded_math_random_uses_session_crypto_and_counts_entropy() {
    let module = compile_module(
        "rng.ts",
        r#"
        export function sample(): number {
            return Math.random();
        }
        "#,
    )
    .expect("compile rng")
    .with_grants(StatelessGrants::CRYPTO_RANDOM);
    let sig = CallSignature {
        args: vec![],
        result: Some(Shape::Number),
    };

    // 1. Seeded sessions advance across Pair C template resets and replay deterministically.
    let seeded_cfg = EngineConfig {
        agent_seed: Some(0x1208_2026),
        ..EngineConfig::default()
    };
    let mut eng_a = IbexEngine::new(seeded_cfg.clone()).unwrap();
    let mut eng_b = IbexEngine::new(seeded_cfg).unwrap();
    let mut eng_diff = IbexEngine::new(EngineConfig {
        agent_seed: Some(0x9999_1208),
        ..EngineConfig::default()
    })
    .unwrap();

    let mut draws_a = Vec::new();
    for _ in 0..4 {
        let out_a = eng_a
            .call_stateless(&module, "sample", &[], Some(&sig))
            .unwrap();
        let out_b = eng_b
            .call_stateless(&module, "sample", &[], Some(&sig))
            .unwrap();
        let out_d = eng_diff
            .call_stateless(&module, "sample", &[], Some(&sig))
            .unwrap();
        assert!(eng_a.last_used_template());
        assert_eq!(
            out_a.entropy_draws, 1,
            "Math.random() must increment entropy_draws"
        );
        assert_eq!(
            out_a.value_bytes, out_b.value_bytes,
            "same agent_seed must replay identically"
        );
        assert_ne!(
            out_a.value_bytes, out_d.value_bytes,
            "different seeds must diverge"
        );
        let Value::Number(v) = Value::from_bytes(&out_a.value_bytes).unwrap() else {
            panic!("expected number");
        };
        assert!((0.0..1.0).contains(&v));
        draws_a.push(v);
    }
    assert_ne!(
        draws_a[0], draws_a[1],
        "Math.random() must advance across template resets"
    );

    // 2. Unseeded sessions draw distinct values from OS entropy (never frozen constants).
    let mut unseeded_1 = IbexEngine::new(EngineConfig::default()).unwrap();
    let mut unseeded_2 = IbexEngine::new(EngineConfig::default()).unwrap();
    let r1 = unseeded_1
        .call_stateless(&module, "sample", &[], Some(&sig))
        .unwrap();
    let r2 = unseeded_2
        .call_stateless(&module, "sample", &[], Some(&sig))
        .unwrap();
    assert_eq!(r1.entropy_draws, 1);
    assert_eq!(r2.entropy_draws, 1);
    assert_ne!(
        r1.value_bytes, r2.value_bytes,
        "unseeded sessions must not repeat constant RNG"
    );

    // 3. Top-level Math.random() during init disqualifies template caching cleanly.
    let init_rng_mod = compile_module(
        "init_rng.ts",
        r#"
        const token = Math.random();
        export function getToken(): number { return token; }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CRYPTO_RANDOM);
    let mut init_eng = IbexEngine::new(EngineConfig {
        agent_seed: Some(42),
        ..EngineConfig::default()
    })
    .unwrap();
    let t1 = init_eng
        .call_stateless(&init_rng_mod, "getToken", &[], Some(&sig))
        .unwrap();
    let t2 = init_eng
        .call_stateless(&init_rng_mod, "getToken", &[], Some(&sig))
        .unwrap();
    assert!(
        !init_eng.last_used_template(),
        "init-time Math.random() must fall back to fresh eval"
    );
    assert_eq!(t1.entropy_draws, 1);
    assert_eq!(t2.entropy_draws, 1);
    assert_ne!(t1.value_bytes, t2.value_bytes);
}

#[test]
fn seeded_hostile_wire_counts_refused_without_retiring_vm_and_count_crossings() {
    let module = compile_module(
        "echo.ts",
        r#"export function echo(x: any): number { return Array.isArray(x) ? x.length : 0; }"#,
    )
    .unwrap();
    let mut sigs = BTreeMap::new();
    sigs.insert(
        "echo".into(),
        CallSignature {
            args: vec![Shape::list(Shape::Number)],
            result: Some(Shape::Number),
        },
    );

    // 1. Direct engine calls with hostile list counts return BadArguments and do NOT retire VM.
    let mut engine = IbexEngine::new(EngineConfig {
        memory_limit_bytes: 8 * 1024 * 1024,
        ..EngineConfig::default()
    })
    .unwrap();
    for hostile in [
        &[0x06u8, 0x00, 0x00, 0x00, 0x01][..],
        &[0x06u8, 0x01, 0x00, 0x00, 0x00, 0x06, 0xff, 0xff, 0xff, 0xff][..],
    ] {
        let err = engine
            .call_stateless_bytes(&module, "echo", hostile, sigs.get("echo"))
            .expect_err("hostile count must be refused");
        assert!(
            matches!(err, RuntimeFault::BadArguments { .. }),
            "expected BadArguments, got {err:?}"
        );
        assert!(!engine.is_retired(), "BadArguments must not retire the VM");
    }

    // Engine remains healthy after hostile inputs.
    let ok = engine
        .call_stateless(
            &module,
            "echo",
            &[Value::list(vec![Value::Number(1.0), Value::Number(2.0)])],
            sigs.get("echo"),
        )
        .expect("engine stays healthy");
    assert_eq!(
        Value::from_bytes(&ok.value_bytes).unwrap(),
        Value::Number(2.0)
    );

    // 2. StatelessDispatcher records engine_crossings == 0 for every BadArguments refusal: a
    // non-list frame is refused before the engine is called, and a hostile list count is
    // refused by the engine's frame validation before any VM runs.
    let mut dispatcher = StatelessDispatcher::new(
        EngineConfig::default(),
        |cfg| IbexEngine::new(cfg.clone()),
        module,
        sigs,
    )
    .unwrap();
    let _ = dispatcher.answer(&Call {
        capability: (),
        target: "echo".into(),
        source: "echo".into(),
        args: vec![0x00],
    });
    assert_eq!(dispatcher.records()[0].engine_crossings, 0);

    let _ = dispatcher.answer(&Call {
        capability: (),
        target: "echo".into(),
        source: "echo".into(),
        args: vec![0x06, 0x01, 0x00, 0x00, 0x00, 0x06, 0xff, 0xff, 0xff, 0xff],
    });
    assert_eq!(dispatcher.records()[1].engine_crossings, 0);
    assert!(!dispatcher.records()[1].vm_retired);
    assert_eq!(dispatcher.live_vm_count(), 0);
}

#[test]
fn top_level_date_now_and_microtask_or_throwing_random_fall_back_to_fresh_eval() {
    // (a) Top-level Date.now() with live system clock falls back to FreshEval and advances.
    let clock_mod = compile_module(
        "top_clock.ts",
        r#"
        const t0 = Date.now();
        export function get(): number { return t0; }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CLOCK);
    let mut clock_eng = IbexEngine::new(EngineConfig::default()).unwrap();
    let r1 = clock_eng
        .call_stateless(&clock_mod, "get", &[], None)
        .unwrap();
    assert!(!clock_eng.last_used_template());
    std::thread::sleep(std::time::Duration::from_millis(5));
    let r2 = clock_eng
        .call_stateless(&clock_mod, "get", &[], None)
        .unwrap();
    assert!(!clock_eng.last_used_template());
    let t1 = Value::from_bytes(&r1.value_bytes)
        .unwrap()
        .as_number()
        .unwrap();
    let t2 = Value::from_bytes(&r2.value_bytes)
        .unwrap()
        .as_number()
        .unwrap();
    assert!(
        t2 > t1,
        "expected fresh system clock across calls: {t1} vs {t2}"
    );

    // (b) Post-microtask Math.random() falls back to FreshEval with live entropy draws.
    let micro_mod = compile_module(
        "micro_rng.ts",
        r#"
        let token = 0;
        queueMicrotask(() => { token = Math.random(); });
        export function get(): number { return token; }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CRYPTO_RANDOM);
    let mut micro_eng = IbexEngine::new(EngineConfig {
        agent_seed: Some(12345),
        ..EngineConfig::default()
    })
    .unwrap();
    let m1 = micro_eng
        .call_stateless(&micro_mod, "get", &[], None)
        .unwrap();
    let m2 = micro_eng
        .call_stateless(&micro_mod, "get", &[], None)
        .unwrap();
    assert!(!micro_eng.last_used_template());
    assert!(m1.entropy_draws > 0 && m2.entropy_draws > 0);
    assert_ne!(m1.value_bytes, m2.value_bytes);

    // (c) Top-level Math.random() that throws on probe value 0 falls back cleanly and succeeds.
    let throw_mod = compile_module(
        "throw_rng.ts",
        r#"
        const t = Math.random();
        if (!(t > 0)) throw new Error("zero");
        export function get(): number { return t; }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CRYPTO_RANDOM);
    let mut throw_eng = IbexEngine::new(EngineConfig {
        agent_seed: Some(98765),
        ..EngineConfig::default()
    })
    .unwrap();
    let th1 = throw_eng
        .call_stateless(&throw_mod, "get", &[], None)
        .unwrap();
    let th2 = throw_eng
        .call_stateless(&throw_mod, "get", &[], None)
        .unwrap();
    assert!(!throw_eng.last_used_template());
    assert!(th1.entropy_draws > 0 && th2.entropy_draws > 0);
    let v1 = Value::from_bytes(&th1.value_bytes)
        .unwrap()
        .as_number()
        .unwrap();
    let v2 = Value::from_bytes(&th2.value_bytes)
        .unwrap()
        .as_number()
        .unwrap();
    assert!(v1 > 0.0 && v2 > 0.0 && v1 != v2);
}

#[test]
fn dispatcher_refuses_non_list_before_replacing_retired_engine() {
    let module = compile_module(
        "bad_args_check.ts",
        r#"
        export function blow(): number {
            const kept: Uint8Array[] = [];
            while (true) kept.push(new Uint8Array(1024 * 1024));
        }
        export function echo(x: number[]): number { return x.length; }
        "#,
    )
    .unwrap();
    let cfg = EngineConfig {
        memory_limit_bytes: 8 * 1024 * 1024,
        runaway_timeout_ms: 5_000,
        ..EngineConfig::default()
    };
    let mut dispatcher = StatelessDispatcher::new(
        cfg.clone(),
        |c| IbexEngine::new(c.clone()),
        module.clone(),
        BTreeMap::new(),
    )
    .unwrap();

    // First retire the engine via OOM.
    let _ = dispatcher.answer(&Call {
        capability: (),
        target: "blow".into(),
        source: "blow".into(),
        args: Value::list(vec![]).to_bytes(),
    });
    assert!(dispatcher.records()[0].vm_retired);
    assert_eq!(dispatcher.replacements(), 0);
    assert_eq!(dispatcher.live_vm_count(), 0);

    // The dispatcher rejects a non-list frame before replacing the retired engine.
    let reply = dispatcher.answer(&Call {
        capability: (),
        target: "echo".into(),
        source: "echo".into(),
        args: Value::Unit.to_bytes(),
    });
    assert!(matches!(reply, exact_engine_api::Reply::Called(Err(_))));
    assert!(matches!(
        dispatcher.records()[1].fault,
        Some(RuntimeFault::BadArguments { .. })
    ));
    assert_eq!(dispatcher.records()[1].engine_crossings, 0);
    assert_eq!(dispatcher.replacements(), 0);
    assert_eq!(dispatcher.live_vm_count(), 0);

    // A truncated list must leave the engine available for valid input.
    let mut engine = IbexEngine::new(cfg).unwrap();
    let truncated = [6, 8, 0, 0, 0];
    let err = engine
        .call_stateless_bytes(&module, "echo", &truncated, None)
        .unwrap_err();
    assert!(
        matches!(err, RuntimeFault::BadArguments { .. }),
        "expected BadArguments, got {err:?}"
    );
    assert!(!engine.is_retired());
}

#[test]
fn detached_buffer_oom_retires_vm_and_drops_live_vm_on_template_and_fresh_paths() {
    let tmpl_mod = compile_module(
        "detach_oom_tmpl.ts",
        r#"export function inspect(buf: ArrayBuffer): number { return buf.byteLength; }"#,
    )
    .unwrap();
    let fresh_mod = compile_module(
        "detach_oom_fresh.ts",
        r#"
        const seed = Math.random();
        export function inspect(buf: ArrayBuffer): number { return buf.byteLength + seed; }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CRYPTO_RANDOM);
    let cfg = EngineConfig {
        memory_limit_bytes: 4 * 1024 * 1024,
        ..EngineConfig::default()
    };
    let big = vec![0u8; 8 * 1024 * 1024];

    for (label, module) in [("template", &tmpl_mod), ("fresh", &fresh_mod)] {
        let mut engine = IbexEngine::new(cfg.clone()).unwrap();
        let err = engine
            .call_with_detached_buffer(module, "inspect", None, &big)
            .unwrap_err();
        assert!(
            matches!(err, RuntimeFault::MemoryLimitExceeded { .. }),
            "{label}: expected MemoryLimitExceeded, got {err:?}"
        );
        assert!(
            engine.is_retired(),
            "{label}: engine must be retired on OOM"
        );
        assert_eq!(
            engine.live_vm_count(),
            0,
            "{label}: dead VM must be dropped immediately"
        );
    }
}

#[test]
fn seeded_pair_c_burst_refuses_cross_call_state_leakage() {
    let module = compile_module(
        "leak_check.ts",
        r#"
        let leaked = 0;
        export function bump(): number {
            leaked += 1;
            return leaked;
        }
        "#,
    )
    .unwrap();
    let sig = CallSignature {
        args: vec![],
        result: Some(Shape::Number),
    };
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    for _ in 0..5 {
        let out = engine
            .call_stateless(&module, "bump", &[], Some(&sig))
            .unwrap();
        assert!(engine.last_used_template());
        assert_eq!(
            Value::from_bytes(&out.value_bytes).unwrap(),
            Value::Number(1.0)
        );
    }
}

#[test]
fn seeded_oom_fault_retires_vm_and_refuses_reuse() {
    let module = compile_module(
        "oom_seed.ts",
        r#"
        export function blow(): number {
            const kept: Uint8Array[] = [];
            while (true) kept.push(new Uint8Array(1024 * 1024));
        }
        export function ok(): number { return 1; }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig {
        memory_limit_bytes: 8 * 1024 * 1024,
        runaway_timeout_ms: 5_000,
        ..EngineConfig::default()
    })
    .unwrap();
    let err = engine
        .call_stateless(&module, "blow", &[], None)
        .unwrap_err();
    assert!(
        matches!(err, RuntimeFault::MemoryLimitExceeded { .. }),
        "got {err:?}"
    );
    assert!(engine.is_retired());
    assert_eq!(engine.live_vm_count(), 0);
    let reuse = engine.call_stateless(&module, "ok", &[], None).unwrap_err();
    assert!(
        matches!(reuse, RuntimeFault::EngineRetired { .. }),
        "got {reuse:?}"
    );
}

#[test]
fn prelude_web_event_globals_work_across_template_resets() {
    let module = compile_module(
        "web_events.ts",
        r#"
        export function check(): string {
            const ac = new AbortController();
            if (ac.signal.aborted !== false) return "initial-aborted";
            let fired = 0;
            let gotType = "";
            ac.signal.addEventListener("abort", (ev: any) => {
                fired += 1;
                gotType = ev.type;
            }, { once: true });
            ac.abort("stop-now");
            ac.abort("ignored-second");
            if (ac.signal.aborted !== true) return "not-aborted";
            if (ac.signal.reason !== "stop-now") return "bad-reason";
            if (fired !== 1 || gotType !== "abort") return "bad-fire:" + fired + ":" + gotType;

            let threw = "";
            try {
                ac.signal.throwIfAborted();
            } catch (e) {
                threw = String(e);
            }
            if (threw !== "stop-now") return "bad-throw:" + threw;

            const pre = AbortSignal.abort();
            if (!pre.aborted) return "static-not-aborted";
            if (!(pre.reason instanceof DOMException) || !(pre.reason instanceof Error)) {
                return "bad-dom-exc";
            }
            if (pre.reason.name !== "AbortError") return "bad-abort-name:" + pre.reason.name;

            const et = new EventTarget();
            let count = 0;
            const onPing = () => { count += 1; };
            et.addEventListener("ping", onPing);
            et.dispatchEvent(new Event("ping"));
            et.removeEventListener("ping", onPing);
            et.dispatchEvent(new Event("ping"));
            if (count !== 1) return "bad-et-count:" + count;

            return "ok";
        }
        "#,
    )
    .unwrap();
    let sig = CallSignature {
        args: vec![],
        result: Some(Shape::String),
    };
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    for _ in 0..3 {
        let out = engine
            .call_stateless(&module, "check", &[], Some(&sig))
            .unwrap();
        assert!(engine.last_used_template());
        assert_eq!(
            Value::from_bytes(&out.value_bytes).unwrap(),
            Value::from("ok")
        );
    }
}

#[test]
fn set_fixed_now_ms_invalidates_template_and_probes_fixed_clock_init() {
    let init_clock_mod = compile_module(
        "fixed_clock_init.ts",
        r#"
        const t0 = Date.now();
        export function age(): number { return Date.now() - t0; }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CLOCK);
    let mut engine = IbexEngine::new(EngineConfig::default())
        .unwrap()
        .with_fixed_now_ms(1_000);
    let out1 = engine
        .call_stateless(&init_clock_mod, "age", &[], None)
        .unwrap();
    assert!(!engine.last_used_template());
    assert_eq!(
        Value::from_bytes(&out1.value_bytes).unwrap(),
        Value::Number(0.0)
    );

    engine.set_fixed_now_ms(Some(61_000));
    let out2 = engine
        .call_stateless(&init_clock_mod, "age", &[], None)
        .unwrap();
    assert_eq!(
        Value::from_bytes(&out2.value_bytes).unwrap(),
        Value::Number(0.0)
    );

    engine.set_fixed_now_ms(None);
    let out3 = engine
        .call_stateless(&init_clock_mod, "age", &[], None)
        .unwrap();
    match Value::from_bytes(&out3.value_bytes).unwrap() {
        Value::Number(age) => assert!((0.0..5_000.0).contains(&age), "stale t0: {age}"),
        other => panic!("expected number, got {other:?}"),
    }

    // Pure module reading Date.now() only inside export must also observe set_fixed_now_ms updates.
    let pure_mod = compile_module(
        "pure_clock.ts",
        "export function now(): number { return Date.now(); }",
    )
    .unwrap()
    .with_grants(StatelessGrants::CLOCK);
    let mut eng2 = IbexEngine::new(EngineConfig::default())
        .unwrap()
        .with_fixed_now_ms(1_000);
    let r1 = eng2.call_stateless(&pure_mod, "now", &[], None).unwrap();
    assert!(eng2.last_used_template());
    assert_eq!(
        Value::from_bytes(&r1.value_bytes).unwrap(),
        Value::Number(1_000.0)
    );
    eng2.set_fixed_now_ms(Some(61_000));
    let r2 = eng2.call_stateless(&pure_mod, "now", &[], None).unwrap();
    assert_eq!(
        Value::from_bytes(&r2.value_bytes).unwrap(),
        Value::Number(61_000.0)
    );
}

#[test]
fn init_rng_probe_is_nonzero() {
    // Rejection-sampling loop over Math.random() at top level finishes cleanly.
    let rng_mod = compile_module(
        "rng_loop.ts",
        r#"
        let u = 0;
        while (u === 0) { u = Math.random(); }
        export function val(): number { return u; }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CRYPTO_RANDOM);
    let mut rng_eng = IbexEngine::new(EngineConfig {
        agent_seed: Some(99),
        runaway_timeout_ms: 1_000,
        ..EngineConfig::default()
    })
    .unwrap();
    let out = rng_eng.call_stateless(&rng_mod, "val", &[], None).unwrap();
    match Value::from_bytes(&out.value_bytes).unwrap() {
        Value::Number(n) => assert!(n > 0.0 && n < 1.0, "unexpected sample {n}"),
        other => panic!("expected number, got {other:?}"),
    }
}

/// A sparse reply keeps its present elements and reads its holes as absent. An element at
/// index 1,000,000 or above, which the VM keeps in the array's properties, is read by the
/// reply reader (`wire::reply_tests`).
#[test]
fn sparse_reply_preserves_present_elements_and_holes() {
    let module = compile_module(
        "sparse_arr.ts",
        r#"
        export function sparse(): any[] {
            const a: any[] = [];
            a[0] = 7;
            a[65535] = 42;
            return a;
        }
        export function withGetter(): number[] {
            const a = [1, 2];
            Object.defineProperty(a, "0", { get() { return 99; } });
            return a;
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig {
        runaway_timeout_ms: 0,
        ..EngineConfig::default()
    })
    .unwrap();
    let sig = CallSignature {
        args: vec![],
        result: Some(Shape::list(Shape::option(Shape::Number))),
    };
    let out = engine
        .call_stateless(&module, "sparse", &[], Some(&sig))
        .unwrap();
    let val = Value::from_bytes(&out.value_bytes).unwrap();
    let Value::List(items) = val else {
        panic!("expected List, got {val:?}");
    };
    assert_eq!(items.len(), 65_536);
    assert_eq!(items[0], Value::some(Value::Number(7.0)));
    assert_eq!(items[32_768], Value::Option(None));
    assert_eq!(items[65_535], Value::some(Value::Number(42.0)));

    let g_sig = CallSignature {
        args: vec![],
        result: Some(Shape::list(Shape::Number)),
    };
    let g_out = engine
        .call_stateless(&module, "withGetter", &[], Some(&g_sig))
        .unwrap();
    assert_eq!(
        Value::from_bytes(&g_out.value_bytes).unwrap(),
        Value::list(vec![Value::Number(99.0), Value::Number(2.0)])
    );
}

#[test]
fn global_print_is_removed_and_cannot_bypass_console_cap() {
    let tmpl_mod = compile_module(
        "no_print_tmpl.ts",
        r#"
        export function kind(): string { return typeof (globalThis as any).print; }
        export function callPrint(): number { (globalThis as any).print("leak"); return 1; }
        "#,
    )
    .unwrap();
    let fresh_mod = compile_module(
        "no_print_fresh.ts",
        r#"
        const _ = Math.random();
        export function kind(): string { return typeof (globalThis as any).print; }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CRYPTO_RANDOM);
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = engine.call_stateless(&tmpl_mod, "kind", &[], None).unwrap();
    assert_eq!(
        Value::from_bytes(&out.value_bytes).unwrap(),
        Value::from("undefined")
    );
    let err = engine
        .call_stateless(&tmpl_mod, "callPrint", &[], None)
        .unwrap_err();
    assert!(
        matches!(err, RuntimeFault::RuntimeError { .. }),
        "expected RuntimeError calling removed print, got {err:?}"
    );
    let fresh_out = engine
        .call_stateless(&fresh_mod, "kind", &[], None)
        .unwrap();
    assert_eq!(
        Value::from_bytes(&fresh_out.value_bytes).unwrap(),
        Value::from("undefined")
    );
}

#[test]
fn max_stack_bytes_caps_recursion_and_the_default_keeps_4096_frames() {
    let module = compile_module(
        "stack.ts",
        r#"
        function rec(n: number): number {
            return n === 0 ? 0 : 1 + rec(n - 1);
        }
        export function deep(): number {
            return rec(100);
        }
        export function deeper(): number {
            return rec(3000);
        }
        "#,
    )
    .unwrap();
    // 1. EngineConfig.max_stack_bytes caps VM call-frame depth so max_stack_bytes: 1 refuses depth 100.
    let mut stack_eng = IbexEngine::new(EngineConfig {
        max_stack_bytes: 1,
        ..EngineConfig::default()
    })
    .unwrap();
    let err = stack_eng
        .call_stateless(&module, "deep", &[], None)
        .unwrap_err();
    assert!(
        matches!(err, RuntimeFault::RuntimeError { ref detail, .. } if detail.contains("Maximum call stack")),
        "expected stack overflow error, got {err:?}"
    );

    // 2. The default 1 MiB stack keeps the VM's 4,096-frame depth: 3,000 frames succeed.
    let mut default_eng = IbexEngine::new(EngineConfig::default()).unwrap();
    let out = default_eng
        .call_stateless(&module, "deeper", &[], None)
        .expect("3,000-deep recursion fits the default stack");
    assert_eq!(
        Value::from_bytes(&out.value_bytes).unwrap(),
        Value::Number(3000.0)
    );
}

#[test]
fn compiler_cancels_when_dependency_resolver_sets_flag() {
    use ibex_compile::{
        compile_with_resolver, CompileOptions, ModuleFormat, ModuleResolver, ResolveError,
        ResolveRequest, ResolvedModule,
    };
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    struct Resolver {
        cancel: Arc<AtomicBool>,
        reads: usize,
        stop_at_dependency: bool,
    }

    impl ModuleResolver for Resolver {
        fn resolve(&mut self, req: ResolveRequest<'_>) -> Result<ResolvedModule, ResolveError> {
            self.reads += 1;
            let source = if req.importer_id.is_none() {
                "export { value } from './value.js';"
            } else {
                assert_eq!(req.specifier, "./value.js");
                assert!(!self.cancel.load(Ordering::Acquire));
                self.cancel
                    .store(self.stop_at_dependency, Ordering::Release);
                "export const value = 42;"
            };
            Ok(ResolvedModule {
                id: req.specifier.into(),
                source: source.into(),
                format: ModuleFormat::Esm,
                package_id: "test".into(),
                side_effects: true,
                inject_globals: Vec::new(),
            })
        }
    }

    for stop_at_dependency in [false, true] {
        let cancel = Arc::new(AtomicBool::new(false));
        let opts = CompileOptions {
            cancel: Some(cancel.clone()),
            ..CompileOptions::default()
        };
        let mut resolver = Resolver {
            cancel,
            reads: 0,
            stop_at_dependency,
        };
        let result = compile_with_resolver("entry.js", &mut resolver, &opts);
        assert_eq!(resolver.reads, 2);
        if stop_at_dependency {
            assert_eq!(result.unwrap_err().to_string(), "compilation cancelled");
        } else {
            exact_js_ibex::verify_ibc_bytes(&result.unwrap()).unwrap();
        }
    }
}

#[test]
fn seeded_math_random_uses_session_crypto_and_disqualifies_top_level_template() {
    // 1. Exported Math.random() draws from SessionCrypto (deterministic under agent_seed)
    //    and increments CallOutcome.entropy_draws across Pair C template resets.
    let module = compile_module(
        "rng.ts",
        r#"
        export function sample(): number {
            return Math.random() + Math.random();
        }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CRYPTO_RANDOM);

    let cfg_a = EngineConfig {
        agent_seed: Some(0x5eed_cafe_1234),
        ..EngineConfig::default()
    };
    let cfg_b = EngineConfig {
        agent_seed: Some(0x5eed_cafe_9999),
        ..EngineConfig::default()
    };
    let mut eng1 = IbexEngine::new(cfg_a.clone()).unwrap();
    let mut eng2 = IbexEngine::new(cfg_a).unwrap();
    let mut eng3 = IbexEngine::new(cfg_b).unwrap();

    let mut seq1 = Vec::new();
    let mut seq2 = Vec::new();
    let mut seq3 = Vec::new();
    for _ in 0..4 {
        let o1 = eng1.call_stateless(&module, "sample", &[], None).unwrap();
        let o2 = eng2.call_stateless(&module, "sample", &[], None).unwrap();
        let o3 = eng3.call_stateless(&module, "sample", &[], None).unwrap();
        assert!(eng1.last_used_template());
        assert_eq!(o1.entropy_draws, 2);
        assert_eq!(o2.entropy_draws, 2);
        seq1.push(Value::from_bytes(&o1.value_bytes).unwrap());
        seq2.push(Value::from_bytes(&o2.value_bytes).unwrap());
        seq3.push(Value::from_bytes(&o3.value_bytes).unwrap());
    }
    assert_eq!(
        seq1, seq2,
        "identical agent_seed must reproduce Math.random()"
    );
    assert_ne!(seq1, seq3, "distinct agent_seed must diverge");
    assert_ne!(
        seq1[0], seq1[1],
        "subsequent calls must advance SessionCrypto"
    );

    // 2. Top-level Math.random() during module init disqualifies RealmTemplate caching
    //    so each stateless call evaluates fresh with a live SessionCrypto draw.
    let top_mod = compile_module(
        "top_rng.ts",
        r#"
        const boot = Math.random();
        export function readBoot(): number { return boot; }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::CRYPTO_RANDOM);
    let mut top_eng = IbexEngine::new(EngineConfig {
        agent_seed: Some(42),
        ..EngineConfig::default()
    })
    .unwrap();
    let first = top_eng
        .call_stateless(&top_mod, "readBoot", &[], None)
        .unwrap();
    assert!(!top_eng.last_used_template());
    assert_eq!(top_eng.fresh_fallbacks(), 1);
    assert_eq!(first.entropy_draws, 1);
    let second = top_eng
        .call_stateless(&top_mod, "readBoot", &[], None)
        .unwrap();
    assert!(!top_eng.last_used_template());
    assert_eq!(top_eng.fresh_fallbacks(), 2);
    assert_eq!(second.entropy_draws, 1);
    assert_ne!(
        Value::from_bytes(&first.value_bytes).unwrap(),
        Value::from_bytes(&second.value_bytes).unwrap(),
        "top-level Math.random() must not freeze one constant across stateless calls"
    );
}
