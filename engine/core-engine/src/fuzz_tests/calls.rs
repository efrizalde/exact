//! The list plan whose rows are computed through standard calls, and the defect its
//! state oracle guards: a call that is not a function of its arguments.
//!
//! Every text of a row is a body of calls over the row's item and its press count, so a
//! reply that changes a title, a press and a move each evaluate calls again, and a fresh
//! session evaluates them once for the same committed state.
use super::*;
use std::cell::Cell;

/// The Rows plan's row text and label, through calls that build strings, read lengths,
/// round, format and take a sine.
pub(super) const EDITS: [(&str, &str); 1] = [(
    "      text `${item.title} ${count}`\n",
    "      text `${item.title.toUpperCase()} ${formatDecimal(count * 50, 2)} ${floor(count / 2)}` aria-label=`${item.title.split(\" \").join(\"-\")} ${round(sin(item.id) * 100)} ${item.title.toLowerCase().length}`\n",
)];

/// The seeded defect: `floor` answers as `ceil` on every third evaluation.
pub(super) const IMPURE: &str = "impure-call";

thread_local! {
    static EVALUATIONS: Cell<u64> = const { Cell::new(0) };
}

fn impure(
    f: &mut exact_core_eval::Frame<'_>,
    step: &exact_core_eval::Step,
) -> Result<(), exact_core_eval::Trap> {
    let n = EVALUATIONS.get();
    EVALUATIONS.set(n + 1);
    if n % 3 == 2 {
        exact_core_eval::calls::ceil(f, step)
    } else {
        exact_core_eval::calls::floor(f, step)
    }
}

/// The dynamic lowering with every `floor` step replaced by the impure one.
fn seeded(bytes: &[u8]) -> Result<Vec<exact_core_eval::Step>, String> {
    let mut steps = exact_core_eval::lower(bytes)?;
    let floor = exact_plan::Stdlib::ALL
        .iter()
        .position(|f| *f == exact_plan::Stdlib::Floor)
        .unwrap() as u64;
    let mut r = exact_plan::bytes::Reader::new(bytes);
    for step in &mut steps {
        let (op, args) = exact_core_eval::instruction(&mut r).map_err(|e| format!("{e:?}"))?;
        if op == exact_plan::Opcode::Call && args[0] == floor {
            step.run = impure;
        }
    }
    Ok(steps)
}

/// A host for the plan; under the impure defect its engine lowers bodies with it, as a
/// defect in the evaluator is in every session.
pub(super) fn host(plan: &Plan, defect: Option<&'static str>) -> Host {
    let mut host = Host::new(plan);
    if defect == Some(IMPURE) {
        let viewport = Viewport {
            width: 320.,
            height: 640.,
            font: 16.,
        };
        let mut links = exact_core_link::DYNAMIC;
        links.body.lower = seeded;
        let inputs = crate::failure_tests::test_host(viewport);
        host.engine = CoreEngine::selected(plan, 7, inputs, links).unwrap();
    }
    host
}

/// The state oracle refuses a call whose answer depends on how often it has run: the live
/// session and the fresh one evaluate the same committed state a different number of times.
#[test]
fn the_state_oracle_refuses_an_impure_call() {
    let config = Config {
        oracles: ["state"].into_iter().collect(),
        defect: Some(IMPURE),
    };
    let (report, stats, _) = campaign(&[Variant::Calls], 3, 200, 7, &config, false);
    println!("SEED {IMPURE} caught by state: {}", !report.is_empty());
    assert!(stats.states > 0, "no state was compared");
    assert!(!report.is_empty(), "an impure call passes the state oracle");
    let sound = Config {
        oracles: ["state"].into_iter().collect(),
        defect: None,
    };
    let (report, ..) = campaign(&[Variant::Calls], 3, 200, 7, &sound, false);
    assert!(report.is_empty(), "{}", report.join("\n"));
}
