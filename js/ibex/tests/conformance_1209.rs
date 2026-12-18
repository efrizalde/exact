use exact_js_api::{EngineConfig, ExecutionMode, JsEngine, RuntimeFault, StatelessGrants};
use exact_js_ibex::{ActorState, IbexActorRuntime, IbexEngine};
use exact_js_ibex_compile::compile_module;
use exact_plan::Value;

#[test]
fn ibex3_enforces_typeof_process_undefined_and_disables_eval_and_function() {
    let module = compile_module(
        "confinement.js",
        r#"
export function checkConfinement() {
    const processAbsent = typeof process === "undefined";
    let evalBlocked = false;
    try { eval("1 + 1"); } catch (_e) { evalBlocked = true; }
    let fnBlocked = false;
    try { new Function("return 1")(); } catch (_e) { fnBlocked = true; }
    let fetchAbsent = typeof fetch === "undefined";
    let xhrAbsent = typeof XMLHttpRequest === "undefined";
    let idbAbsent = typeof indexedDB === "undefined";
    return processAbsent && evalBlocked && fnBlocked && fetchAbsent && xhrAbsent && idbAbsent;
}
"#,
    )
    .expect("compile confinement module");

    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let outcome = engine
        .call_stateless(&module, "checkConfinement", &[], None)
        .expect("call checkConfinement");
    assert_eq!(
        Value::from_bytes(&outcome.value_bytes).unwrap(),
        Value::Bool(true)
    );
}

#[test]
fn ibex3_beta_sdk_pkce_sha256_and_validation_run_deterministically() {
    let module = compile_module(
        "beta_sdk.js",
        r#"
export async function pkceAndValidate(input) {
    if (typeof input !== "string" || input.length < 3) {
        return "invalid";
    }
    const bytes = new Uint8Array(input.length);
    for (let i = 0; i < input.length; i++) bytes[i] = input.charCodeAt(i);
    const digest = await crypto.subtle.digest("SHA-256", bytes);
    const view = new Uint8Array(digest);
    const uuid = crypto.randomUUID();
    return view.length === 32 && uuid.length === 36 ? uuid : "bad";
}
"#,
    )
    .expect("compile beta sdk module")
    .with_grants(StatelessGrants::CRYPTO_RANDOM);

    let cfg = EngineConfig {
        agent_seed: Some(0x1209_0001),
        ..EngineConfig::default()
    };
    let mut e1 = IbexEngine::new(cfg.clone()).unwrap();
    let mut e2 = IbexEngine::new(cfg).unwrap();
    let o1 = e1
        .call_stateless(
            &module,
            "pkceAndValidate",
            &[Value::str("notes-verifier")],
            None,
        )
        .unwrap();
    let o2 = e2
        .call_stateless(
            &module,
            "pkceAndValidate",
            &[Value::str("notes-verifier")],
            None,
        )
        .unwrap();
    assert_eq!(
        o1.value_bytes, o2.value_bytes,
        "seeded verify runs must be deterministic"
    );
    assert_eq!(o1.entropy_draws, 1);
}

#[test]
fn seeded_actor_runtime_fences_epoch_grants_timers_build_taint_and_shutdown() {
    let module = compile_module(
        "actor.js",
        r#"
export function readRand() { return Math.random(); }
export function readClock() { return Date.now(); }
export function echo(x) { return x; }
"#,
    )
    .unwrap()
    .with_grants(StatelessGrants::BOTH);

    // BuildBake refuses both sources of nondeterminism (LLP 1209.001 D1).
    let mut baker = IbexActorRuntime::new(
        EngineConfig {
            agent_seed: Some(7),
            ..EngineConfig::default()
        },
        1,
        ExecutionMode::BuildBake,
        [],
    )
    .unwrap();
    assert!(matches!(
        baker.call_turn(1, &module, "readRand", &[], None),
        Err(RuntimeFault::ForbiddenGlobal { .. })
    ));
    assert!(matches!(
        baker.call_turn(1, &module, "readClock", &[], None),
        Err(RuntimeFault::ForbiddenGlobal { .. })
    ));
    assert!(baker
        .call_turn(1, &module, "echo", &[Value::Number(42.0)], None)
        .is_ok());

    // StatefulActor enforces origin grants, epoch fencing, deterministic timers, and D4 shutdown.
    let mut actor = IbexActorRuntime::new(
        EngineConfig {
            agent_seed: Some(99),
            ..EngineConfig::default()
        },
        5,
        ExecutionMode::StatefulActor,
        ["https://api.notes.example".into()],
    )
    .unwrap();
    assert!(actor
        .check_origin_grant("https://api.notes.example/v1/notes")
        .is_ok());
    assert!(actor
        .check_origin_grant("https://api.notes.example:443/v1/notes")
        .is_ok());
    assert!(actor
        .check_origin_grant("HTTPS://API.NOTES.EXAMPLE/v1/notes")
        .is_ok());
    assert!(matches!(
        actor.check_origin_grant("https://api.notes.example:8443/v1/notes"),
        Err(RuntimeFault::ForbiddenGlobal { .. })
    ));
    assert!(matches!(
        actor.check_origin_grant("https://evil.example/steal"),
        Err(RuntimeFault::ForbiddenGlobal { .. })
    ));

    // Allowed origins themselves are normalized on construction (uppercase + default port).
    let norm_actor = IbexActorRuntime::new(
        EngineConfig::default(),
        6,
        ExecutionMode::StatefulActor,
        ["HTTPS://API.NOTES.EXAMPLE:443".into()],
    )
    .unwrap();
    assert!(norm_actor
        .check_origin_grant("https://api.notes.example/v1")
        .is_ok());
    assert!(matches!(
        actor.call_turn(4, &module, "echo", &[Value::Number(1.0)], None),
        Err(RuntimeFault::EngineRetired { .. })
    ));

    let t1 = actor.schedule_timer(50, None, "refresh").unwrap();
    let t2 = actor.schedule_timer(25, Some(25), "heartbeat").unwrap();
    let due1 = actor.advance_clock_ms(30);
    assert_eq!(due1.len(), 1);
    assert_eq!(due1[0].id, t2);
    assert!(actor.cancel_timer(t1));
    let due2 = actor.advance_clock_ms(30);
    assert_eq!(due2.len(), 1);
    assert_eq!(due2[0].id, t2);

    let cancelled = actor.begin_shutdown();
    assert_eq!(cancelled, 1);
    assert_eq!(actor.state(), ActorState::Closed);
    assert_eq!(actor.live_vm_count(), 0);
    assert!(matches!(
        actor.call_turn(5, &module, "echo", &[Value::Number(1.0)], None),
        Err(RuntimeFault::EngineRetired { .. })
    ));
}

#[test]
fn seeded_stateless_calls_require_the_matching_grant() {
    // Compile below admission so every refusal must come from the runtime.
    let module = compile_module(
        "doors.js",
        r#"
        const now = Date.now;
        const uuid = crypto.randomUUID;
        export function pure() { return new Date(Date.UTC(1970,0,1)).getTime() + Date.parse("1970-01-01"); }
        export function clock() { return now(); }
        export function date() { return Date(); }
        export function construct() { return new Date().getTime(); }
        export function internal() { return __ibex_now_ms(); }
        export function random() { return Math.random(); }
        export function id() { return uuid(); }
        export function bytes() { return crypto.getRandomValues(new Uint8Array(1))[0]; }
        export async function digest() {
            return (await crypto.subtle.digest("SHA-256", new Uint8Array(1))).byteLength;
        }
    "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default())
        .unwrap()
        .with_fixed_now_ms(123);
    for grants in [
        StatelessGrants::CLOCK,
        StatelessGrants::CRYPTO_RANDOM,
        StatelessGrants::default(),
    ] {
        let app = module.clone().with_grants(grants);
        let pure = engine.call_stateless(&app, "pure", &[], None).unwrap();
        assert_eq!(
            Value::from_bytes(&pure.value_bytes).unwrap(),
            Value::Number(0.0)
        );
        assert_eq!((pure.clock_reads, pure.entropy_draws), (0, 0));
        for (name, clock) in [
            ("clock", true),
            ("date", true),
            ("construct", true),
            ("internal", true),
            ("random", false),
            ("id", false),
            ("bytes", false),
            ("digest", false),
        ] {
            let result = engine.call_stateless(&app, name, &[], None);
            let allowed = if clock {
                grants.clock
            } else {
                grants.crypto_random
            };
            if allowed {
                let out = result.unwrap();
                assert_eq!(out.clock_reads, u64::from(clock), "{name}");
                assert_eq!(
                    out.entropy_draws,
                    u64::from(!clock && name != "digest"),
                    "{name}"
                );
            } else {
                let err = result.expect_err(name);
                let grant = if clock { "clock" } else { "crypto.random" };
                assert!(err.to_string().contains(grant), "{name}: {err}");
            }
            assert!(engine.last_used_template());
        }
    }
}

#[test]
fn seeded_denial_precedes_initialization_effects_and_preserves_entropy() {
    let config = EngineConfig {
        agent_seed: Some(7),
        grant_limit: Some(StatelessGrants::CLOCK),
        ..Default::default()
    };
    let mut limited = IbexEngine::new(config.clone())
        .unwrap()
        .with_fixed_now_ms(12);
    let app = compile_module(
        "init.js",
        r#"
        const start = Date.now();
        const buf = new Uint8Array([42]);
        let refused = 0;
        try { crypto.getRandomValues(buf); } catch { refused++; }
        try { crypto.randomUUID(); } catch { refused++; }
        try { Math.random(); } catch { refused++; }
        export function run() { return start === Date.now() && refused === 3 && buf[0] === 42; }
    "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::BOTH);
    let mut no_clock = IbexEngine::new(EngineConfig {
        grant_limit: Some(StatelessGrants::CRYPTO_RANDOM),
        ..config.clone()
    })
    .unwrap();
    let err = no_clock
        .verify_callable_exports(&app, &["run".into()])
        .unwrap_err();
    assert!(err.to_string().contains("clock"), "{err}");
    let out = limited.call_stateless(&app, "run", &[], None).unwrap();
    assert!(!limited.last_used_template());
    assert_eq!(
        Value::from_bytes(&out.value_bytes).unwrap(),
        Value::Bool(true)
    );
    assert_eq!((out.clock_reads, out.entropy_draws), (2, 0));

    let mut engine = IbexEngine::new(EngineConfig {
        grant_limit: None,
        ..config
    })
    .unwrap();
    let mut control = IbexEngine::new(engine.config().clone()).unwrap();
    let module = compile_module(
        "uuid.js",
        "export function run() { return crypto.randomUUID(); }",
    )
    .unwrap();
    assert!(engine.call_stateless(&module, "run", &[], None).is_err());
    let granted = module.with_grants(StatelessGrants::CRYPTO_RANDOM);
    assert_eq!(
        engine.call_stateless(&granted, "run", &[], None).unwrap(),
        control.call_stateless(&granted, "run", &[], None).unwrap()
    );
}
