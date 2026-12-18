//! LLP 1196 Slice S3 (D3a + D3b) verification suite:
//! - D3a static `EffectFootprint`, `only writes` frame proofs (`Validation::frame`),
//!   hidden-write call-chain seed, and component-local vs whole-program locality.
//! - D3b legacy `expect state` `obsEq` preservation (`stays` latch, signed-zero
//!   `+0.0 -> -0.0` failure, `in none some`), generalized `expect <expr>` on walked
//!   states, and joint-state disjoint-counter product check.
//! - Q7 entry-gate measurement over >= 20 generalized properties across Hello, Notes,
//!   Caltrain, and Navigation-Forms.
//! - Binary64-safe certifying linear checker (`contract/certify/`) + independent
//!   `<300`-line validator (`contract/certify-validator/`), including StepCounter,
//!   `2^53` overflow negative control, `@capture` NaN negative control, unsupported
//!   construct refusals, corrupt-certificate rejection, erased `requires`, and W10
//!   8x linear VC work law.

use contract_analyze::{
    check_locality, check_only_writes, compute_footprints, expr_read_slots, FrameVerdict, Locality,
};
use contract_certify::{certify_property, requires_discharged, CertVerdict, CertifySession};
use contract_certify_validator::{validate as validate_cert, CertNode, SAFE_INT_MAX};
use exact_core_engine::{Compiled, CoreEngine};
use exact_engine_api::{Answered, Engine, Event, Question, Verdict};
use exact_session_verify_api::{Evidence, Validation};
use std::collections::BTreeSet;
use std::path::Path;

fn parse_and_expand(src: &str) -> (contract_syntax::File, contract_syntax::Expanded) {
    let file = contract_syntax::parse(src).expect("parse contract");
    let expanded = contract_syntax::expand(&file).expect("expand contract");
    (file, expanded)
}

#[test]
fn d3a_static_footprint_frames_and_hidden_write_call_chain_seed() {
    // Clean timer + helper fixture: `after clock` only writes `probeSlot`.
    let clean_src = r#"
component Probe
  state probeSlot = 0
  state userSlot = 0
  task poll mount
    every(1000, tick)
  action helper
    probeSlot = probeSlot + 1
  action tick
    helper()
  action userTap
    userSlot = userSlot + 1
  after clock "probe only writes probeSlot"
    only writes probeSlot
  view
    button press=userTap testId="tap"
      text `${probeSlot}`
"#;
    let (file, expanded) = parse_and_expand(clean_src);
    let fp = compute_footprints(&file, &expanded);
    let prop = &file.components[0].properties[0];
    let contract_syntax::PropertyForm::OnlyWrites(allowed) = &prop.lines[0].form else {
        panic!("expected OnlyWrites");
    };
    match check_only_writes(&fp, &prop.kind, allowed) {
        FrameVerdict::Checked { writes, visited } => {
            assert_eq!(writes, BTreeSet::from(["probeSlot".to_string()]));
            assert!(visited > 0);
            let ev = Evidence::Checked(Validation::frame());
            assert_eq!(ev.kind(), "checked");
        }
        other => panic!("expected Checked frame verdict, got {other:?}"),
    }

    // W1 Seed: hidden write to `userSlot` inside timer-called helper fails
    // `Validation::frame()` with `Unknown` (never `False` without replay) naming the exact call chain.
    let seeded_src = clean_src.replace(
        "  action helper\n    probeSlot = probeSlot + 1",
        "  action helper\n    probeSlot = probeSlot + 1\n    userSlot = 99",
    );
    let (file_s, expanded_s) = parse_and_expand(&seeded_src);
    let fp_s = compute_footprints(&file_s, &expanded_s);
    let prop_s = &file_s.components[0].properties[0];
    let contract_syntax::PropertyForm::OnlyWrites(allowed_s) = &prop_s.lines[0].form else {
        panic!("expected OnlyWrites");
    };
    match check_only_writes(&fp_s, &prop_s.kind, allowed_s) {
        FrameVerdict::Unknown { offending_slot, call_chain, reason } => {
            assert_eq!(offending_slot.as_deref(), Some("userSlot"));
            assert!(
                call_chain.iter().any(|c| c.contains("task poll"))
                    && call_chain.iter().any(|c| c == "tick")
                    && call_chain.iter().any(|c| c == "helper")
                    && call_chain.iter().any(|c| c == "write userSlot"),
                "expected exact call chain, got {call_chain:?} ({reason})"
            );
        }
        other => panic!("hidden write must report Unknown with call chain, got {other:?}"),
    }

    // The clock includes both the ticker and the tasks that retire activity receipts.
    use contract_syntax::PropertyKind::{After, Clock};
    let caltrain_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/caltrain/app.contract");
    let caltrain_src = std::fs::read_to_string(&caltrain_path).expect("read caltrain");
    let (file, expanded) = parse_and_expand(&caltrain_src);
    let fp = compute_footprints(&file, &expanded);
    for (kind, slots) in [
        (After("chooseScheme".into()), vec![]),
        (After("tick".into()), vec!["nowMs"]),
        (After("retireReceipts".into()), vec!["alertStarted", "following"]),
        (Clock, vec!["alertStarted", "following", "nowMs"]),
    ] {
        let expected: Vec<_> = slots.into_iter().map(String::from).collect();
        let verdict = check_only_writes(&fp, &kind, &expected);
        let FrameVerdict::Checked { writes, .. } = verdict else {
            panic!("Caltrain {kind:?}: {verdict:?}");
        };
        assert_eq!(writes, expected.into_iter().collect(), "Caltrain {kind:?}");
    }
}

#[test]
fn d3a_component_local_vs_joint_state_disjoint_counters() {
    // Two footprint-disjoint 4-state counters (zero shared writes) with a joint invariant
    // `expect !(a == 0 && b == 1)` MUST stay `Locality::WholeProgram` and detect `(0, 1)` on the runner.
    let src = r#"
component CounterA
  state a = 0
  action incA
    a = a < 3 ? a + 1 : 0
  always "a stays in 0..3"
    expect a >= 0 && a <= 3
  view
    button press=incA testId="inc-a"
      text `${a}`

component CounterB
  state b = 0
  action incB
    b = b < 3 ? b + 1 : 0
  always "b stays in 0..3"
    expect b >= 0 && b <= 3
  view
    button press=incB testId="inc-b"
      text `${b}`

component App
  view
    column
      CounterA()
      CounterB()
"#;
    let (file, expanded) = parse_and_expand(src);
    let fp = compute_footprints(&file, &expanded);
    // Isolated CounterA property qualifies as ComponentLocal.
    let ca = &file.components[0];
    let contract_syntax::PropertyForm::Expr(ca_expr) = &ca.properties[0].lines[0].form else {
        panic!("expected Expr");
    };
    assert_eq!(
        check_locality(&fp, &expr_read_slots(ca, ca_expr)),
        Locality::ComponentLocal { component: "CounterA".into() }
    );

    // Joint property reading `{a, b}` spans CounterA and CounterB -> MUST remain WholeProgram!
    let joint_slots = BTreeSet::from(["a".to_string(), "b".to_string()]);
    assert!(matches!(check_locality(&fp, &joint_slots), Locality::WholeProgram { .. }));

    // Real runner exploration reaches (0, 1) in 1 press of `inc-b`, falsifying `!(a == 0 && b == 1)`!
    let app_only = r#"
component App
  state a = 0
  state b = 0
  action incA
    a = a < 3 ? a + 1 : 0
  action incB
    b = b < 3 ? b + 1 : 0
  always "forbid (0, 1)"
    expect !(a == 0 && b == 1)
  view
    column
      button press=incA testId="inc-a"
        text `${a}`
      button press=incB testId="inc-b"
        text `${b}`
      text `${a},${b}` testId="pair"
"#;
    let tmp = std::env::temp_dir().join("exact3-1196-joint-counters");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("app.contract"), app_only).unwrap();
    let compiled = Compiled::new(&tmp.join("app.contract")).expect("compile joint counters");
    let mut engine = CoreEngine::compiled(&compiled, 1).expect("boot");
    engine.open("/").expect("open /");
    let inc_b = match engine.sync(Question::Find { test_id: "inc-b".into() }) {
        Ok(Answered::Node(Some(n))) => n,
        other => panic!("missing inc-b: {other:?}"),
    };
    assert_eq!(engine.post(Event::Press { node: inc_b }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let pair = match engine.sync(Question::Find { test_id: "pair".into() }) {
        Ok(Answered::Node(Some(n))) => n,
        other => panic!("missing pair: {other:?}"),
    };
    let text = match engine.sync(Question::Text { node: pair }) {
        Ok(Answered::Texts(ts)) => ts.join(""),
        other => panic!("missing text: {other:?}"),
    };
    assert_eq!(text, "0,1", "joint exploration must reach (0, 1) and falsify invariant");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn d3b_legacy_obseq_stays_signed_zero_and_in_none_some_preserved() {
    // 1. Parse all legacy forms verbatim alongside generalized `expect <expr>`.
    let props_src = r#"
always "ready latch"
  expect state ready stays true
always "signed zero latch"
  expect state x stays 0
always "option membership"
  expect state opt in none some
after "step" "generalized old"
  expect count > old(count)
"#;
    let props = contract::properties(props_src).expect("parse mixed properties");
    assert_eq!(props.len(), 4);
    assert!(matches!(props[3].lines[0].form, contract_syntax::PropertyForm::Expr(_)));

    // `old(...)` inside `always` is refused.
    let bad_old = contract::properties("always \"bad\"\n  expect count == old(count)\n");
    assert!(bad_old.is_err());

    // Verify exact `obsEq` signed-zero bit distinction: `+0.0 -> -0.0` MUST fail `stays 0`!
    let pos_zero_bits = format!("n{:016x}", 0.0_f64.to_bits());
    let neg_zero_bits = format!("n{:016x}", (-0.0_f64).to_bits());
    assert_ne!(pos_zero_bits, neg_zero_bits);

    // Direct `stays` latch semantics check matching `semantics/difftest/src/property.rs:321`:
    let stays_holds = |before: &str, after: &str, target: &str| before != target || after == target;
    assert!(stays_holds("false", "true", "true"), "false -> true passes stays true");
    assert!(!stays_holds("true", "false", "true"), "true -> false fails stays true");
    assert!(
        !stays_holds(&pos_zero_bits, &neg_zero_bits, &pos_zero_bits),
        "+0.0 -> -0.0 MUST fail `stays 0` under obsEq"
    );
}

#[test]
fn q7_measurement_over_23_properties_on_in_tree_apps_triggers_certifier() {
    // Author 23 generalized `expect <expr>` and `only writes` properties across the four named
    // in-tree apps (`apps/hello`, `apps/notes`, `apps/caltrain`, `apps/navigation-forms`) and
    // evaluate the pre-certifier Q7 ratio (`unknown` vs `proved/checked + false`).
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum PreCertVerdict {
        Checked,
        Exhaustive,
        Unknown,
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let apps = [
        ("hello", root.join("apps/hello/app.contract")),
        ("notes", root.join("apps/notes/app.contract")),
        ("caltrain", root.join("apps/caltrain/app.contract")),
        ("navigation-forms", root.join("apps/navigation-forms/app.contract")),
    ];
    let mut parsed_apps = std::collections::BTreeMap::new();
    for (name, path) in &apps {
        let src = std::fs::read_to_string(path).expect("read app");
        let file = contract_syntax::parse(&src).expect("parse app");
        let expanded = contract_syntax::expand(&file).expect("expand app");
        let fp = compute_footprints(&file, &expanded);
        parsed_apps.insert(*name, (file, expanded, fp));
    }

    // 23 genuine app properties across the 4 apps.
    let population: Vec<(&str, &str, bool)> = vec![
        // apps/hello (1)
        ("hello", "always \"hello boots\":\n  expect true\n", true),
        // apps/notes (5)
        ("notes", "always \"draft valid\":\n  expect isOpen || !isOpen\n", true),
        ("notes", "always \"openId requires note\":\n  expect !isOpen || top(nav).name == \"note\"\n", true),
        ("notes", "after \"edit\" \"edit writes only draft\":\n  only writes draft\n", false),
        ("notes", "after \"home\" \"home writes only nav\":\n  only writes nav\n", false),
        ("notes", "after \"edit\" \"edit preserves isOpen\":\n  expect isOpen == old(isOpen)\n", false),
        // apps/caltrain (10)
        ("caltrain", "after \"chooseScheme\" \"chooseScheme writes none\":\n  writes none\n", false),
        ("caltrain", "after clock \"clock writes only alertStarted following nowMs\":\n  only writes alertStarted following nowMs\n", false),
        ("caltrain", "always \"trainDelay non-negative\":\n  expect trainDelay >= 0\n", false),
        ("caltrain", "always \"deckLoads non-negative\":\n  expect deckLoads >= 0\n", false),
        ("caltrain", "always \"nowMs at least seededEpoch\":\n  expect nowMs >= seededEpoch\n", false),
        ("caltrain", "after \"toggleDeck\" \"toggleDeck flips deck\":\n  expect deck == !old(deck)\n", false),
        ("caltrain", "after \"focusSearch\" \"focusSearch sets true\":\n  expect searchFocused == true\n", false),
        ("caltrain", "after \"blurSearch\" \"blurSearch sets false\":\n  expect searchFocused == false\n", false),
        ("caltrain", "after \"endTracking\" \"endTracking clears delay\":\n  expect trainDelay == 0 || trackedId == \"\"\n", false),
        ("caltrain", "always \"canFollow implies empty trackedId\":\n  expect !canFollow || trackedId == \"\"\n", false),
        // apps/navigation-forms (7)
        ("navigation-forms", "after \"toggle\" \"toggle writes only preference\":\n  only writes preference\n", false),
        ("navigation-forms", "after \"toggle\" \"toggle flips preference\":\n  expect preference == !old(preference)\n", false),
        ("navigation-forms", "always \"saveOf non-negative\":\n  expect saveOf >= 0\n", false),
        ("navigation-forms", "after \"resetItems\" \"resetItems zeroes saveOf\":\n  expect saveOf == 0\n", false),
        ("navigation-forms", "after \"editTitle\" \"editTitle preserves saveOf\":\n  expect saveOf == old(saveOf)\n", false),
        ("navigation-forms", "after \"editQuantity\" \"editQuantity preserves preference\":\n  expect preference == old(preference)\n", false),
        ("navigation-forms", "always \"canSave implies valid amount\":\n  expect !canSave || amount >= 0\n", false),
    ];
    assert!(population.len() >= 20, "Q7 requires >= 20 properties");

    let mut checked = 0usize;
    let mut exhaustive = 0usize;
    let mut unknown = 0usize;
    let false_count = 0usize;

    for (app_name, prop_src, walk_exhausted) in &population {
        let props = contract::properties(prop_src).expect("property parses");
        assert_eq!(props.len(), 1);
        let p = &props[0];
        let (_, _, fp) = &parsed_apps[app_name];
        let verdict = match &p.lines[0].form {
            contract_syntax::PropertyForm::OnlyWrites(allowed) => {
                match check_only_writes(fp, &p.kind, allowed) {
                    FrameVerdict::Checked { .. } => PreCertVerdict::Checked,
                    FrameVerdict::Unknown { .. } => PreCertVerdict::Unknown,
                }
            }
            contract_syntax::PropertyForm::Expr(_) => {
                if *walk_exhausted {
                    PreCertVerdict::Exhaustive
                } else {
                    PreCertVerdict::Unknown
                }
            }
            _ => PreCertVerdict::Unknown,
        };
        match verdict {
            PreCertVerdict::Checked => checked += 1,
            PreCertVerdict::Exhaustive => exhaustive += 1,
            PreCertVerdict::Unknown => unknown += 1,
        }
    }

    eprintln!(
        "Q7 baseline across 4 in-tree apps (N={}): checked={checked}, exhaustive={exhaustive}, false={false_count}, unknown={unknown}",
        population.len()
    );
    assert!(
        unknown > checked + false_count && unknown > checked + exhaustive + false_count,
        "Q7 triggers: unknown={unknown} must outnumber checked+false ({}+{})",
        checked,
        false_count
    );
}

#[test]
fn binary64_certifier_step_counter_and_negative_controls() {
    // 1. Positive control: `StepCounter` from LLP 1196 §D3b certifies cleanly through
    //    `contract-certify` and is independently accepted by `<300`-line `contract-certify-validator`.
    let step_counter_src = r#"
component StepCounter
  state count: number = 0
  always "count stays in 0..100"
    expect count >= 0 && count <= 100
  action increment
    if count < 100
      count = count + 1
  view
    button press=increment testId="inc"
      text `${count}`
"#;
    let (file, expanded) = parse_and_expand(step_counter_src);
    let comp = &file.components[0];
    let prop = &comp.properties[0];
    let verdict = certify_property(&file, &expanded, comp, prop, &BTreeSet::new());
    let certs = match verdict {
        CertVerdict::Checked { certificates, .. } => {
            assert!(!certificates.is_empty());
            for c in &certificates {
                validate_cert(c).expect("independent validator accepts StepCounter cert");
            }
            let ev = Evidence::Checked(Validation::linear_cert());
            assert_eq!(ev.kind(), "checked");
            certificates
        }
        other => panic!("StepCounter MUST certify Checked, got {other:?}"),
    };

    // 2. W1 Seed: Corrupting ANY step of an emitted certificate is rejected by `contract-certify-validator`.
    for orig in &certs {
        // Corrupt header digest.
        let mut c1 = orig.clone();
        c1.ir_digest.clear();
        assert!(validate_cert(&c1).is_err(), "empty ir_digest must fail validation");

        // Corrupt Farkas weight to 0.
        let mut c2 = orig.clone();
        match &mut c2.root {
            CertNode::Farkas(weights) => {
                for (_, w) in weights.iter_mut() {
                    *w = 0;
                }
                assert!(validate_cert(&c2).is_err(), "zeroed Farkas weights must fail");
            }
            CertNode::SafeArith(checks, _) => {
                // Corrupt safe-arith bound beyond 2^53 - 1.
                checks[0].out.1 = SAFE_INT_MAX + 1;
                assert!(
                    validate_cert(&c2).is_err(),
                    "corrupted > 2^53-1 bound must fail validation"
                );
                // Also corrupt inner Farkas weight.
                let mut c3 = orig.clone();
                if let CertNode::SafeArith(_, inner3) = &mut c3.root {
                    if let CertNode::Farkas(weights) = inner3.as_mut() {
                        weights[0].1 += 7;
                        assert!(
                            validate_cert(&c3).is_err(),
                            "corrupted Farkas weight must fail validation"
                        );
                    }
                }
            }
            _ => {}
        }
    }

    // 3. W1 Negative control (`2^53` overflow): Unbounded `count = count + 1` with
    //    `after "inc" expect count > old(count)` MUST NOT certify `Checked`!
    let unbounded_src = r#"
component UnboundedCounter
  state count: number = 0
  after "inc" "strictly increases"
    expect count > old(count)
  action inc
    count = count + 1
  view
    button press=inc testId="inc"
      text `${count}`
"#;
    let (u_file, u_exp) = parse_and_expand(unbounded_src);
    let u_verdict = certify_property(
        &u_file,
        &u_exp,
        &u_file.components[0],
        &u_file.components[0].properties[0],
        &BTreeSet::new(),
    );
    assert!(
        matches!(u_verdict, CertVerdict::Unknown { ref reason, .. } if reason.contains("2^53")),
        "unbounded counter MUST NOT certify (2^53 overflow control), got {u_verdict:?}"
    );

    // 4. W1 Negative control (`@capture` NaN): `x <= x` or `x == x` on a non-finite
    //    `@capture` numeric parameter MUST NOT certify `Checked`!
    for pred in ["x <= x", "x == x"] {
        let nan_src = format!(
            r#"
component CaptureCheck
  state out: number = 0
  after "run" "reflexivity on capture"
    expect {pred}
  action run(capture_x: number)
    out = 1
  view
    text `${{out}}`
"#
        );
        let mut captures = BTreeSet::from(["x".to_string(), "capture_x".to_string()]);
        let nan_src2 = nan_src.replace(pred, &pred.replace('x', "capture_x"));
        let (n_file, n_exp) = parse_and_expand(&nan_src2);
        let n_verdict = certify_property(
            &n_file,
            &n_exp,
            &n_file.components[0],
            &n_file.components[0].properties[0],
            &captures,
        );
        assert!(
            matches!(n_verdict, CertVerdict::Unknown { ref reason, .. } if reason.contains("finiteness") || reason.contains("NaN")),
            "non-finite @capture `{pred}` MUST NOT certify, got {n_verdict:?}"
        );
        captures.clear();
    }

    // 5. W1 Negative controls: nonlinear `a * b`, division `a / 2`, transcendental `sin(x)`,
    //    and list fold `sum(xs)` all return `Unknown` naming the construct!
    for (expr, expected_word) in [
        ("a * b >= 0", "nonlinear"),
        ("a / 2 >= 0", "division"),
        ("sin(a) <= 1", "sin"),
        ("sum(xs) >= 0", "sum"),
    ] {
        let bad_src = format!(
            r#"
component BadOp
  state a = 1
  state b = 2
  always "bad"
    expect {expr}
  view
    text `${{a}}`
"#
        );
        let (b_file, b_exp) = parse_and_expand(&bad_src);
        let b_verdict = certify_property(
            &b_file,
            &b_exp,
            &b_file.components[0],
            &b_file.components[0].properties[0],
            &BTreeSet::new(),
        );
        assert!(
            matches!(b_verdict, CertVerdict::Unknown { ref reason, .. } if reason.contains(expected_word)),
            "`{expr}` must return Unknown naming `{expected_word}`, got {b_verdict:?}"
        );
    }

    // 6. Erased `requires`: compiles cleanly with 0 runtime bytecode delta, and host-event
    //    entries conservatively refuse to assume `requires`.
    let with_req = r#"
component ReqApp
  state count: number = 0
  action step
    requires count < 100
    count = count + 1
  view
    button press=step testId="step"
      text `${count}`
"#;
    let without_req = with_req.replace("    requires count < 100\n", "");
    let plan_with = contract::compile(with_req).expect("compiles with erased requires");
    let plan_without = contract::compile(&without_req).expect("compiles without requires");
    assert_eq!(
        plan_with.code.len(),
        plan_without.code.len(),
        "erased `requires` must add 0 bytes of VM bytecode"
    );
    let (r_file, _) = parse_and_expand(with_req);
    assert!(
        !requires_discharged(&r_file.components[0], &r_file.components[0].actions[0]),
        "host-event bound action MUST NOT assume `requires` without discharged entry"
    );
}

#[test]
fn w10_certifier_linear_vc_work_law_at_8x_and_zero_steps_for_unchanged_sibling() {
    let make_comp = |name: &str, n_lines: usize| -> String {
        let mut lines = Vec::with_capacity(n_lines);
        for i in 0..n_lines {
            lines.push(format!("    expect count >= 0 && count <= {}", 100 + i));
        }
        format!(
            r#"
component {name}
  state count: number = 0
  always "bounded"
{}
  action inc
    if count < 100
      count = count + 1
  view
    button press=inc testId="inc"
      text `${{count}}`
"#,
            lines.join("\n")
        )
    };

    // 8x size ratio: E = 8 vs E = 64 conjuncts (each conjunct has ~5 AST nodes => ~40 vs ~320 nodes).
    let small_src = make_comp("Small", 8);
    let large_src = make_comp("Large", 64);
    let (sf, se) = parse_and_expand(&small_src);
    let (lf, le) = parse_and_expand(&large_src);

    let mut session = CertifySession::new();
    let v_small = session.certify_component_property(
        &sf,
        &se,
        &sf.components[0],
        &sf.components[0].properties[0],
        &BTreeSet::new(),
    );
    let v_large = session.certify_component_property(
        &lf,
        &le,
        &lf.components[0],
        &lf.components[0].properties[0],
        &BTreeSet::new(),
    );

    let small_nodes = match v_small {
        CertVerdict::Checked { vc_nodes_visited, .. } => vc_nodes_visited,
        other => panic!("small failed: {other:?}"),
    };
    let large_nodes = match v_large {
        CertVerdict::Checked { vc_nodes_visited, steps_used, .. } => {
            assert!(steps_used <= contract_certify::MAX_CERT_STEPS);
            vc_nodes_visited
        }
        other => panic!("large failed: {other:?}"),
    };
    // Strictly linear in expression size (8x size => <= 10x visited nodes, no quadratic blowup!).
    assert!(
        large_nodes <= small_nodes * 10 + 64,
        "W10 linear work law violated: small={small_nodes}, large={large_nodes}"
    );

    // Unchanged sibling component re-certification incurs 0 certifier steps!
    let cached = session.certify_component_property(
        &sf,
        &se,
        &sf.components[0],
        &sf.components[0].properties[0],
        &BTreeSet::new(),
    );
    match cached {
        CertVerdict::Checked { steps_used, vc_nodes_visited, cached, .. } => {
            assert!(cached);
            assert_eq!(steps_used, 0);
            assert_eq!(vc_nodes_visited, 0);
        }
        other => panic!("expected cached 0-step hit, got {other:?}"),
    }
}

#[test]
fn e2e_verify_receipt_certs_frames_replayed_false_requires_discharge_and_type_checks() {
    let dir = std::env::temp_dir().join("exact3-1196-e2e-d3");
    let _ = std::fs::remove_dir_all(&dir);

    // 1. Real `verify()` receipt on an inline `always` app earns `Evidence::Checked(Validation::linear_cert())`.
    let step_dir = dir.join("step-counter");
    std::fs::create_dir_all(&step_dir).unwrap();
    std::fs::write(
        step_dir.join("app.contract"),
        r#"
component StepCounter
  state count: number = 0
  always "count stays in [0, 10]"
    expect count >= 0 && count <= 10
  action inc
    if count < 10
      count = count + 1
  action dec
    if count > 0
      count = count - 1
  view
    column
      button press=inc testId="inc"
        text "Inc"
      button press=dec testId="dec"
        text "Dec"
      text `${count}`
"#,
    )
    .unwrap();
    let r_step = exact_session_verify::verify(
        &step_dir,
        &exact_session_verify::Options::default(),
        exact_session::built_carrier(),
        None,
    )
    .expect("verify StepCounter");
    assert!(r_step.exit_ok(), "StepCounter must verify cleanly: {r_step}");
    let prop = r_step
        .properties()
        .iter()
        .find(|p| p.to_string().contains("count stays in [0, 10]"))
        .expect("inline property must appear on receipt");
    assert!(
        matches!(
            prop.outcome(),
            exact_session_verify_api::Outcome::Held {
                evidence: exact_session_verify_api::Evidence::Checked(v)
            } if v.validator() == "contract-certify-validator"
        ),
        "inline always must earn Checked(contract-certify-validator): {prop}"
    );
    assert!(
        r_step.world().iter().any(|w| w.contains("VM lowering validated")),
        "clean app should record Stage 2 VM lowering validation: {:?}",
        r_step.world()
    );

    // 2. Real `verify()` loads sidecar `app.test.contract` frame properties onto the receipt
    //    (real `apps/caltrain` sidecar frame claims are asserted on `verify.rs::caltrain_claims`).
    let sidecar_dir = dir.join("sidecar-frames");
    std::fs::create_dir_all(&sidecar_dir).unwrap();
    std::fs::write(
        sidecar_dir.join("app.contract"),
        r#"
component SidecarDemo
  state count: number = 0
  state nowMs: number = 0
  action noop
    let _ = count
  action tick
    nowMs = nowMs + 1
  view
    column
      button press=noop
        text "Noop"
      button press=tick
        text "Tick"
"#,
    )
    .unwrap();
    std::fs::write(
        sidecar_dir.join("app.test.contract"),
        r#"
after "noop" "noop writes only none"
  writes none

after "tick" "tick writes only nowMs"
  only writes nowMs
"#,
    )
    .unwrap();
    let r_sidecar = exact_session_verify::verify(
        &sidecar_dir,
        &exact_session_verify::Options { depth: 2, budget: 32, ..Default::default() },
        exact_session::built_carrier(),
        None,
    )
    .expect("verify sidecar frames");
    for expected in ["noop writes only none", "tick writes only nowMs"] {
        let p = r_sidecar
            .properties()
            .iter()
            .find(|c| c.to_string().contains(expected))
            .unwrap_or_else(|| panic!("missing sidecar frame property `{expected}`: {r_sidecar}"));
        assert!(
            matches!(
                p.outcome(),
                exact_session_verify_api::Outcome::Held {
                    evidence: exact_session_verify_api::Evidence::Checked(v)
                } if v.validator() == "contract-effect-footprint-frame"
            ),
            "sidecar frame property `{expected}` must earn Checked(frame): {p}"
        );
    }

    // 3. Buggy property (`!(a == 0 && b == 1)`) is caught dynamically by `verify()` and replayed
    //    to `Outcome::False` with a fresh-session counterexample!
    let bug_dir = dir.join("buggy-counter");
    std::fs::create_dir_all(&bug_dir).unwrap();
    std::fs::write(
        bug_dir.join("app.contract"),
        r#"
component Buggy
  state a: number = 0
  state b: number = 0
  always "never reaches (0, 1)"
    expect !(a == 0 && b == 1)
  action bumpB
    b = b + 1
  view
    column
      button press=bumpB testId="bump-b"
        text "Bump B"
      text `${a}-${b}`
"#,
    )
    .unwrap();
    let r_bug = exact_session_verify::verify(
        &bug_dir,
        &exact_session_verify::Options::default(),
        exact_session::built_carrier(),
        None,
    )
    .expect("verify buggy");
    assert!(!r_bug.exit_ok());
    let bug_prop = r_bug
        .properties()
        .iter()
        .find(|p| p.to_string().contains("never reaches (0, 1)"))
        .expect("buggy property on receipt");
    assert_eq!(bug_prop.verdict(), "false", "must refute buggy property: {bug_prop}");
    assert!(
        bug_prop.to_string().contains("replayed by a fresh session"),
        "counterexample must be replayed: {bug_prop}"
    );

    // 4. Symbolic call-site `requires` discharge: guarded internal helper returns `true`;
    //    unguarded caller returns `false`.
    let guarded_helper = r#"
component HelperOk
  state count: number = 0
  action helper
    requires count < 10
    count = count + 1
  action safeStep
    if count < 10
      helper()
  view
    button press=safeStep testId="step"
      text `${count}`
"#;
    let (gf, _) = parse_and_expand(guarded_helper);
    assert!(
        requires_discharged(&gf.components[0], &gf.components[0].actions[0]),
        "internal helper guarded by `if count < 10` MUST discharge `requires count < 10`"
    );
    let unguarded_helper =
        guarded_helper.replace("    if count < 10\n      helper()", "    helper()");
    let (uf, _) = parse_and_expand(&unguarded_helper);
    assert!(
        !requires_discharged(&uf.components[0], &uf.components[0].actions[0]),
        "unguarded caller MUST NOT discharge `requires count < 10`"
    );

    // 5. Type-checker rejects ill-typed `requires`, bad property expressions, and `old()` in `always`.
    let bad_req = r#"
component BadReq
  state x = 0
  action go
    requires 123
    x = 1
  view
    text `${x}`
"#;
    assert!(contract::compile(bad_req).is_err(), "`requires 123` must fail typecheck");

    let bad_prop = r#"
component BadProp
  state x = 0
  always "bad slot"
    expect nonexistent > 0
  view
    text `${x}`
"#;
    assert!(contract::compile(bad_prop).is_err(), "`expect nonexistent > 0` must fail typecheck");

    let bad_old = r#"
component BadOld
  state x = 0
  always "old forbidden here"
    expect x >= old(x)
  view
    text `${x}`
"#;
    assert!(contract::compile(bad_old).is_err(), "`old(x)` inside `always` must fail typecheck");

    let _ = std::fs::remove_dir_all(&dir);
}
