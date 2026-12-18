use super::*;
use api::{Fact, Outcome};
use std::fs;

#[test]
fn seeded_failed_termination_recompile_preserves_other_facts() {
    let app = std::env::temp_dir().join(format!("exact-verify-recompile-{}", std::process::id()));
    fs::create_dir_all(&app).unwrap();
    let path = app.join("app.contract");
    let source = include_str!("../tests/apps/termination-over-bound/app.contract");
    fs::write(&path, source).unwrap();
    let (plan, map) = contract::compile_path_for_verification(&path).unwrap();
    let compiled = Compiled::mapped(plan, &map, &app).unwrap();
    let suite = SuitePlan::verification(compiled.plan(), map, None, None);
    let run = || {
        walked(
            &app,
            &compiled,
            &Options { depth: 0, ..Options::default() },
            exact_session::built_carrier(),
            None,
            &suite,
        )
    };
    let control = run().unwrap();
    let cases = [
        ("invalid source", source.replace("state size = 257", "state size =")),
        ("changed plan", source.replace("state size = 257", "state size = 258")),
    ];
    let results = cases.map(|(seed, updated)| {
        assert_ne!(updated, source);
        fs::write(&path, &updated).unwrap();
        (seed, run())
    });
    fs::remove_dir_all(&app).unwrap();

    let mut failures = Vec::new();
    for (seed, result) in results {
        match result {
            Ok(receipt) => {
                let claim = receipt.claim(Fact::Termination);
                let Outcome::Unknown { obligation } = claim.outcome() else {
                    panic!("{seed}: {claim}");
                };
                assert!(
                    obligation.contains("main entry `app`")
                        && obligation.contains("app.contract")
                        && obligation.contains("Cannot place termination warnings"),
                    "{seed}: {claim}"
                );
                let claim = serde_json::to_value(claim).unwrap();
                let detail = claim["detail"].as_str().unwrap();
                assert!(
                    detail.contains("1 main") && detail.contains("actions 1/1"),
                    "{seed}: {claim}"
                );
                for fact in Fact::ALL.iter().copied().filter(|&f| f != Fact::Termination) {
                    let claim = |receipt: &Receipt| {
                        let mut claim = serde_json::to_value(receipt.claim(fact)).unwrap();
                        if let Some(elapsed) = claim.pointer_mut("/evidence/walk/elapsed_ms") {
                            *elapsed = serde_json::Value::Null;
                        }
                        claim
                    };
                    assert_eq!(claim(&receipt), claim(&control), "{seed}: {fact}");
                }
            }
            Err(error) => failures.push(format!("{seed}: {error:?}")),
        }
    }
    assert!(failures.is_empty(), "verify failed without a receipt: {failures:?}");
}
