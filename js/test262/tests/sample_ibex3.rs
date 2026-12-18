#![forbid(unsafe_code)]
//! The checked-in sample run over the vendored `ibex3` VM (LLP 1208 Bar 2),
//! compared with `tests/sample/ledger-ibex3.txt`, so the engine's reading on
//! the pinned sample is gated without the checkout. Each seed is an engine or
//! a judge that is wrong in one way, and the comparison refuses it.
use exact_js_test262::cli::execute_one;
use exact_js_test262::ibex3::{Ibex3, Realm, Unit};
use exact_js_test262::meta::Meta;
use exact_js_test262::run::{judge, verdict, End, Judge, Run, Runs, State, HARNESS_LOADED};
use exact_js_test262::suite::{self, Dir};
use exact_js_test262::totals::Totals;
use exact_js_test262::vm_api::Thrown;
use exact_js_test262::{Engine, Failure, Limits, Profile, Program, Refused};
use std::path::Path;
use std::sync::OnceLock;

const SAMPLED: usize = 482;
const LEDGER: &str = include_str!("sample/ledger-ibex3.txt");
/// The sample's passing files on the ledger (`passed` plus `passed-strict`);
/// a run that passes fewer is refused before the ledger is read.
const PASSING: usize = 336;
/// The sample's failed files on the ledger.
const FAILED: usize = 51;

fn runs_of<E: Engine>(engine: &E) -> Vec<(String, Runs)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sample");
    let tests = suite::tests_in(&dir).expect("the sample directory");
    assert_eq!(tests.len(), SAMPLED, "the sample's size follows its rule");
    let files = Dir(dir);
    tests
        .into_iter()
        .map(|path| {
            let runs = execute_one(engine, &files, &path);
            (path, runs)
        })
        .collect()
}

/// Every run of every sample test over `Ibex3`, made once for every judge.
fn sample_runs() -> &'static [(String, Runs)] {
    static RUNS: OnceLock<Vec<(String, Runs)>> = OnceLock::new();
    RUNS.get_or_init(|| runs_of(&Ibex3))
}

fn totals(runs: &[(String, Runs)], judge: Judge) -> Totals {
    let mut totals = Totals::default();
    for (path, runs) in runs {
        totals.add(path, &verdict(runs.clone(), judge));
    }
    assert_eq!(
        totals.counted(),
        SAMPLED,
        "every test ends in exactly one state"
    );
    totals
}

fn passing(t: &Totals) -> usize {
    t.dirs.values().map(|c| c[0] + c[1]).sum()
}

#[test]
fn ibex3_sample_states_match_the_sample_ledger() {
    let totals = totals(sample_runs(), judge);
    assert_eq!(
        passing(&totals),
        PASSING,
        "passing files on the sample; the run's ledger:\n{}",
        totals.ledger("ibex3")
    );
    let diffs = totals.compare(LEDGER);
    assert!(
        diffs.is_empty(),
        "the sample differs from tests/sample/ledger-ibex3.txt:\n{}\n\nThe run's ledger:\n{}",
        diffs.join("\n"),
        totals.ledger("ibex3")
    );
}

/// The sample's own rule for each kind of test holds over `ibex3`: module
/// tests pass, parse-negative and runtime-negative tests pass by their
/// type, and no test traps or times out.
#[test]
fn ibex3_sample_passes_each_kind_of_test() {
    let mut by_kind = [0usize; 4];
    for (path, runs) in sample_runs() {
        let state = verdict(runs.clone(), judge);
        assert!(
            !matches!(state, State::Trapped(_) | State::TimedOut),
            "{path}: {state:?}"
        );
        let Ok(made) = runs else { continue };
        if !state.passed() {
            continue;
        }
        let kind = match (&made.meta.negative, made.meta.flag("module")) {
            (Some(n), _) => match n.phase {
                exact_js_test262::Phase::Parse => 0,
                exact_js_test262::Phase::Resolution => 1,
                exact_js_test262::Phase::Runtime => 2,
            },
            (None, true) => 3,
            (None, false) => continue,
        };
        by_kind[kind] += 1;
    }
    // Parse-negative, resolution-negative, runtime-negative, positive module.
    assert_eq!(by_kind, [40, 24, 32, 2], "passing tests by kind");
}

/// How a seeded engine is wrong.
#[derive(Clone, Copy)]
enum Seed {
    /// A thrown value is reported without its constructor's name.
    LosesErrorClass,
    /// Compiling any test below `built-ins/Array/` panics.
    PanicsOnArray,
    /// A module's evaluation is not read once its jobs drain.
    IgnoresEvaluation,
    /// The intrinsics are left unlocked.
    Unlocked,
    /// The profile does not name the calls the realm refuses and the
    /// realm's report of one entered is not read, so a test that calls
    /// `eval` or `Function` is counted.
    CountsRefusedCalls,
}

struct Seeded(Seed);

impl Engine for Seeded {
    type Realm = Realm;
    type Unit = Unit;
    fn name(&self) -> &'static str {
        "ibex3"
    }
    fn profile(&self) -> Profile {
        match self.0 {
            Seed::CountsRefusedCalls => Profile {
                refused_calls: &[],
                ..Ibex3.profile()
            },
            _ => Ibex3.profile(),
        }
    }
    fn compile(&self, program: &Program<'_>) -> Result<Unit, Refused> {
        if matches!(self.0, Seed::PanicsOnArray)
            && program.path.starts_with("test/built-ins/Array/")
        {
            panic!("seeded crash in {}", program.path);
        }
        let mut unit = Ibex3.compile(program)?;
        match self.0 {
            Seed::IgnoresEvaluation => unit.module = false,
            Seed::Unlocked => unit.lockdown = false,
            Seed::LosesErrorClass | Seed::PanicsOnArray | Seed::CountsRefusedCalls => {}
        }
        Ok(unit)
    }
    fn instantiate(&self, unit: Unit, limits: Limits) -> Result<Realm, Failure> {
        Ibex3.instantiate(unit, limits)
    }
    fn thrown(&self, thrown: &Thrown, realm: Option<&mut Realm>) -> (Option<String>, String) {
        let (name, message) = Ibex3.thrown(thrown, realm);
        match self.0 {
            Seed::LosesErrorClass => (None, message),
            _ => (name, message),
        }
    }
}

fn refused_seed(seed: Seed, what: &str) -> Totals {
    let seeded = totals(&runs_of(&Seeded(seed)), judge);
    let diffs = seeded.compare(LEDGER);
    assert!(
        !diffs.is_empty(),
        "the seeded engine ({what}) left the sample's totals unchanged"
    );
    seeded
}

#[test]
fn seeded_engine_that_loses_the_error_class_is_refused() {
    let seeded = refused_seed(Seed::LosesErrorClass, "loses the error class");
    assert!(
        passing(&seeded) < PASSING,
        "runtime-negative tests no longer pass: {} against {PASSING}",
        passing(&seeded)
    );
}

#[test]
fn seeded_engine_that_crashes_is_refused() {
    let seeded = refused_seed(Seed::PanicsOnArray, "panics on Array tests");
    let trapped: usize = seeded.dirs.values().map(|c| c[4]).sum();
    assert_eq!(trapped, 24, "each Array test traps");
}

#[test]
fn seeded_realm_that_ignores_module_evaluation_is_refused() {
    let seeded = refused_seed(Seed::IgnoresEvaluation, "ignores module evaluation");
    assert!(
        passing(&seeded) < PASSING,
        "modules rejected after an await no longer pass: {} against {PASSING}",
        passing(&seeded)
    );
}

#[test]
fn seeded_unlocked_realm_is_refused() {
    let seeded = refused_seed(Seed::Unlocked, "leaves the intrinsics unlocked");
    assert!(
        passing(&seeded) > PASSING,
        "tests that extend the intrinsics pass: {} against {PASSING}",
        passing(&seeded)
    );
}

/// The counted tests that fail on the realm's own refusal of `eval` or
/// `Function`, by the text the VM throws.
fn failed_on_refused_calls(runs: &[(String, Runs)]) -> Vec<String> {
    let refusals = ["eval() is disabled", "Function constructor is disabled"];
    runs.iter()
        .filter(|(_, runs)| {
            matches!(verdict(runs.clone(), judge), State::Failed(why)
                if refusals.iter().any(|r| why.contains(r)))
        })
        .map(|(path, _)| path.clone())
        .collect()
}

/// A test that calls `eval` or `Function` is outside Bar 2's denominator:
/// none of the sample's counted tests fails on the realm refusing one.
#[test]
fn no_counted_sample_test_fails_on_a_refused_call() {
    let failed = failed_on_refused_calls(sample_runs());
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn seeded_profile_that_counts_refused_calls_is_refused() {
    let runs = runs_of(&Seeded(Seed::CountsRefusedCalls));
    let failed = failed_on_refused_calls(&runs);
    // Five fail on the refusal itself; three catch it and fail on the
    // error they expected from the code they evaluate.
    assert_eq!(failed.len(), 5, "{failed:#?}");
    let seeded = totals(&runs, judge);
    assert!(
        !seeded.compare(LEDGER).is_empty(),
        "the seeded profile left the sample's totals unchanged"
    );
    let failed_total: usize = seeded.dirs.values().map(|c| c[2]).sum();
    assert_eq!(
        failed_total,
        FAILED + 8,
        "each test that calls one is counted"
    );
}

/// The sample files refused because a fixture they reach through another
/// fixture is not checked in. Eight fixtures, imported by six checked-in
/// ones, await re-extraction from the pinned commit (`test262-ibex3 sample
/// OUT` follows fixtures through fixtures); no suite checkout is available
/// offline, so the sample has not been drawn again. When it is, this list
/// is empty.
const AWAITING_FIXTURES: [&str; 10] = [
    "test/language/module-code/ambiguous-export-bindings/error-export-from-named-as.js",
    "test/language/module-code/ambiguous-export-bindings/error-export-from-named.js",
    "test/language/module-code/ambiguous-export-bindings/error-import-named-as.js",
    "test/language/module-code/ambiguous-export-bindings/error-import-named.js",
    "test/language/module-code/instn-iee-err-dflt-thru-star-as.js",
    "test/language/module-code/instn-iee-err-dflt-thru-star.js",
    "test/language/module-code/instn-named-err-dflt-thru-star-as.js",
    "test/language/module-code/instn-named-err-dflt-thru-star-dflt.js",
    "test/language/module-code/instn-resolve-order-depth.js",
    "test/language/module-code/instn-star-err-not-found.js",
];

/// Every sample file refused for a missing fixture is one named above, and
/// each named one still is: a fixture lost from the sample, or one
/// re-extracted, fails until the list says so.
#[test]
fn only_the_named_files_await_a_missing_fixture() {
    let missing: Vec<&str> = sample_runs()
        .iter()
        .filter(|(_, runs)| {
            matches!(verdict(runs.clone(), judge), State::Refused(code, why)
                if code == "ibex3.resolve" && why.starts_with("no fixture"))
        })
        .map(|(path, _)| path.as_str())
        .collect();
    assert_eq!(missing, AWAITING_FIXTURES);
}

/// A runner that accepts a negative test's error of any type.
fn any_negative_type(meta: &Meta, run: &Run) -> State {
    match (&meta.negative, &run.end) {
        (Some(_), End::Threw { .. }) | (Some(_), End::Refused(Refused::Error { .. })) => {
            State::Passed
        }
        _ => judge(meta, run),
    }
}

#[test]
fn seeded_judge_that_accepts_any_negative_type_is_refused() {
    let seeded = totals(sample_runs(), any_negative_type);
    assert!(
        !seeded.compare(LEDGER).is_empty(),
        "the seeded judge left the sample's totals unchanged"
    );
    assert!(passing(&seeded) > PASSING, "the seed passes more tests");
}

/// The realm's report of a refused builtin entered, read on the sample: the
/// one run that enters one is a harness building its subclasses with
/// `new Function` while it loads, before the test runs, so the test stays
/// judged by how it ended and is counted.
#[test]
fn the_realm_reports_the_one_refused_builtin_a_sample_harness_enters() {
    let mut reported = Vec::new();
    for (path, runs) in sample_runs() {
        let Ok(made) = runs else { continue };
        for run in &made.runs {
            let Some(called) = run.called else { continue };
            let printed = run.printed.as_deref().unwrap_or_default();
            let loaded = printed[..called.printed].contains(HARNESS_LOADED);
            reported.push((path.as_str(), called.name, loaded));
            assert!(
                matches!(verdict(runs.clone(), judge), State::Failed(_)),
                "{path}"
            );
        }
    }
    assert_eq!(
        reported,
        [(
            "test/built-ins/TypedArray/prototype/join/resizable-buffer.js",
            "Function",
            false
        )]
    );
}
