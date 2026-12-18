//! The hostless `exact verify` (LLP 1172.025 A8, step 8): a bounded walk over the inputs a
//! session already takes, and a receipt whose every claim states its evidence (LLP 1172.024
//! V4, V13). The walk opens the app's declared routes from launch and, in each state it
//! reaches, presses each control that takes a press, scrolls each list and scroll view to its
//! end and goes Back, each a fresh engine replayed from launch. It checks runtime errors,
//! controls, reachability and cold URL round trips. A fresh session replays a false claim's
//! counterexample before the claim is reported.
#![forbid(unsafe_code)]
mod authored;
mod call_failures;
mod call_ordering;
#[doc(hidden)]
pub mod canonical;
mod child;
mod facts;
mod failure_replay;
mod failure_view;
mod key;
mod properties;
mod replay;
mod requests;
mod results;
pub mod scene_checks;
mod seed;
mod served;
pub mod symmetry;
#[cfg(test)]
mod termination_tests;
mod urls;
mod walk;
mod world;

pub use exact_session_verify_api as api;
pub use served::{receipt, served, with_builder, SEED};
pub use world::{Answers, Process};

use api::{Claim, Counterexample, Evidence, Merge, Outcome, Receipt};
use exact_core_engine::{Compiled, CoreEngine};
use exact_session::test_driver::{SuitePlan, TestApp};
use exact_session::Carrying;
use facts::{Route, PARAMETER, UNMATCHED};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use world::World;

/// The walk's bound and how it counts states.
#[derive(Clone, Debug)]
pub struct Options {
    /// Inputs after an open, at most.
    pub depth: u32,
    /// States visited, at most.
    pub budget: u64,
    pub merge: Merge,
    /// The engine each fork builds.
    pub built: Built,
    /// The CLI supplies the development bundler for app.ts imports.
    pub build: Option<exact_session::cli::AppBuilder>,
    /// Simulate remote image failures only in the authored tests.
    pub offline_images: bool,
    /// When true, Stage 2 VM lowering validation fails closed (`Outcome::Unknown`) on any body
    /// outside the validated fragment (`LLP 1196` D5a). Real mismatches always fail closed.
    pub strict_lowering: bool,
    /// Qualified E12 protocol doubles for native module packages (`package_id -> (version, binding)`).
    pub modeled_protocols: BTreeMap<String, (String, exact_module_door::Binding)>,
    /// A seeded failure, for the checks that must refuse it; none outside them.
    #[doc(hidden)]
    pub seed: Option<Seed>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            depth: DEPTH,
            budget: BUDGET,
            merge: Merge::Key,
            built: Built::Development,
            build: None,
            offline_images: false,
            strict_lowering: false,
            modeled_protocols: BTreeMap::new(),
            seed: None,
        }
    }
}

/// The engine the walk forks.
#[derive(Clone, Copy, Debug)]
pub enum Built {
    /// The session's: compiled once, with its source map and the development router.
    Development,
    /// From the delivered plan by `build`, the constructor a host uses with the links its
    /// registry selects, so that a walk sees what that host does.
    Host(fn(&[u8], u64) -> Result<CoreEngine, String>),
}

/// The blocking verify's bound: what fits in seconds on the four apps.
pub const DEPTH: u32 = 6;
pub const BUDGET: u64 = 400;

/// Each seeded failure the checks refuse (LLP 1177.010 W1).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    /// A walk cut by its budget reports no cut.
    CutClaimsWhole,
    /// A counterexample drops its last input, so it does not replay.
    Misplaced,
    /// The receipt is built without one fact's claim.
    OmitsFact,
    /// The not-found route is opened at a URL of one segment, which a pattern can match.
    ShortUnmatched,
    /// The engine panics where the location table refuses a pushed URL, in the walk and in
    /// the session that replays it.
    RestoresPanic,
    /// Uses the live URL projection as its own cold control.
    UrlUsesLive,
    /// Reports a hidden failure as presented.
    RequestSkipsPresentation,
    /// Skips calls cancelled by a reply after their release.
    CallSkipsLaterCancelled,
    /// Lets the first missing failure hide a replayable one.
    RequestStopsAtFirstFailure,
    /// Writes a different failure word into the test.
    RequestWrongFailureWord,
    /// A duplicate uses another release's live capability.
    ResultRedirectsDuplicate,
    /// Skips render binding bodies in the termination analysis.
    TerminationOmitsRender,
    /// Compiles the auxiliary entry without its warning locations.
    TerminationUnmappedEntry,
    /// Drops one compiler warning from the termination obligation.
    TerminationDropsWarning,
    /// Drops the refusal of an unread scene before reporting claims.
    SceneSkipsUnread,
    /// Skips the engine's next due timer.
    TimerSkipsDeadline,
    /// Includes raw monotonic `Kernel.epoch` in canonical state (blocks cycle merging).
    ExactRawEpoch,
    /// Omits stamp validity relations (`Admission.stamp`, `Receipts.stamp`).
    ExactOmitStampRelation,
    /// Omits the first root slot from canonical state (caught by falsification backstop).
    ExactLossySlot,
    /// Omits cached resource values from canonical state.
    ExactOmitCachedResources,
    /// Pins the 256-bit canonical digest to `[0u8; 32]` to verify exact byte equality.
    ExactForceHashCollision,
    /// Marks an opaque surface in canonical state (downgrades `Exhaustive` to `Tested`).
    ExactForceOpaque,
    /// Adds a quadratic slot rescan (caught by 8x linear work law).
    ExactQuadraticRescan,
    /// Forces merge-falsification replay checks on every merge.
    ExactForceFalsificationSample,
    #[cfg(test)]
    TimerExtraInput,
    #[cfg(test)]
    ResultExtraArrival,
    #[cfg(test)]
    ResultRedirectsRetiredCall,
    #[cfg(test)]
    RequestExtraFailure,
    #[cfg(test)]
    RequestExtraWitness,
    #[cfg(test)]
    CallExtraFailure,
    #[cfg(test)]
    UrlExtraOpen,
}

/// Why no receipt was made.
#[derive(Debug)]
pub enum Refusal {
    /// The app's source does not compile.
    NoApp(String),
    /// An operation reached by the walk needs a provider outside its world.
    Unanswered(String),
    /// The walk or the receipt failed.
    Failed(String),
}

impl From<String> for Refusal {
    fn from(error: String) -> Self {
        Self::Failed(error)
    }
}

/// Verify the app using supplied answers, its TypeScript module or its data crate.
/// Fresh sessions replay counterexamples against the same build.
pub fn verify(
    app: &Path,
    options: &Options,
    carrying: Carrying,
    answers: Option<Box<dyn Answers>>,
) -> Result<Receipt, Refusal> {
    let (plan, map) = contract::compile_path_for_verification(&app.join("app.contract")).map_err(|error| {
        if error.id == "lower-collection-port" {
            Refusal::NoApp(format!("{error}: `exact verify` walks only apps without an origin collection; run this app's tests with `exact test`, whose sessions start its writer"))
        } else {
            Refusal::NoApp(error.to_string())
        }
    })?;
    let compiled = Compiled::mapped(
        plan,
        &map,
        app.canonicalize().map_err(|e| Refusal::NoApp(e.to_string()))?,
    )
    .map_err(Refusal::NoApp)?;
    let host = match options.built {
        Built::Host(build) => Some(build),
        Built::Development => None,
    };
    let suite = SuitePlan::verification(compiled.plan(), map, options.build, host)
        .with_offline_images(options.offline_images);
    walked(app, &compiled, options, carrying, answers, &suite)
}

/// The capability identity of the walk's engines: none of them meets another session's work.
const SESSION: u64 = 1;

/// The walk over engines built from the app compiled once: a fork is an open and a replay.
fn walked(
    app: &Path,
    compiled: &Compiled,
    options: &Options,
    carrying: Carrying,
    answers: Option<Box<dyn Answers>>,
    suite: &SuitePlan,
) -> Result<Receipt, Refusal> {
    let tests = authored::read(app).map_err(Refusal::NoApp)?;
    let plan = compiled.plan();
    let termination = if options.seed == Some(Seed::TerminationOmitsRender) {
        contract::check_app_termination_omitting_bindings(plan, app)
    } else if options.seed == Some(Seed::TerminationUnmappedEntry) {
        contract::check_app_termination_without_entry_maps(plan, app)
    } else {
        contract::check_app_termination(plan, app)
    };
    let router = plan.router.map(|s| plan.str(plan.slot(s).name).to_string());
    let router = router.unwrap_or_default();
    // A URL with more segments than any pattern, so that no pattern matches it.
    let segments = |r: &exact_plan::RoutesRow| {
        plan.str(r.pattern).split('/').filter(|s| !s.is_empty()).count()
    };
    let longest = plan.routes.iter().map(segments);
    let mut unmatched = UNMATCHED.to_string() + &"/x".repeat(longest.max().unwrap_or(0));
    if options.seed == Some(Seed::ShortUnmatched) {
        unmatched = UNMATCHED.into();
    }
    let routes: Vec<Route> = (plan.routes.iter().zip(1..))
        .map(|(r, number)| {
            let pattern = plan.str(r.pattern);
            let segments = pattern.split('/').map(|s| match s.starts_with(':') {
                true => PARAMETER,
                false => s,
            });
            let url = segments.collect::<Vec<_>>().join("/");
            let url = if r.notfound { unmatched.clone() } else { url };
            let name = plan.str(r.name).to_string();
            Route { name, url, number }
        })
        .collect();
    let mut roots = vec!["/".to_string()];
    roots.extend(routes.iter().map(|r| r.url.clone()));
    let roots = roots.iter().enumerate().filter(|(i, u)| !roots[..*i].contains(u));
    let roots: Vec<String> = roots.map(|(_, u)| u.clone()).collect();
    let url_projection = urls::Projection::new(plan)?;
    let calls = exact_core_plan::has_app_sources(plan);
    if calls && matches!(options.built, Built::Host(_)) {
        return Err(Refusal::Failed("a host's build of an engine with app calls is not walked: walk it as the session builds it".into()));
    }
    let journal = child::Journal::from_env()?;
    let supplied = answers.is_some();
    let mut world = match (calls, answers) {
        (false, _) => World::new(None),
        (true, Some(answers)) => World::new(Some(answers)),
        (true, None) => match suite.module_worker(app).map_err(Refusal::NoApp)? {
            Some(worker) => World::new(Some(Box::new(move |source: &str, args: &[u8]| {
                worker.call(source.to_owned(), args.to_vec())
            }))),
            None => World::new(Some(Box::new(Process::start(carrying(app)?())?))),
        },
    };
    let program = verification_program(app);
    let sym_ctx = program.as_ref().map(|(file, _)| {
        let has_collection = plan.sources.iter().any(|s| {
            let n = plan.str(s.name);
            n.contains("collection") || n.contains("Collection")
        });
        let report = symmetry::analyze_file(file, !calls, has_collection);
        let id_slots = collect_id_slots(file);
        walk::SymmetryContext { report, id_slots }
    });
    let mut context = walk::Context::new(&router, &journal, &url_projection, plan);
    if let Some(sym) = sym_ctx {
        context = context.with_symmetry(sym);
    }
    let walk = match (calls, options.seed, options.built) {
        (_, _, Built::Host(build)) => {
            let bytes = plan.encode();
            let make = || build(&bytes, SESSION);
            walk::walk(&make, &mut world, &roots, &context, options)
        }
        (false, Some(Seed::RestoresPanic), _) => {
            let make = || CoreEngine::compiled(compiled, SESSION).map(seed::Panics);
            walk::walk(&make, &mut world, &roots, &context, options)
        }
        _ => {
            let make = || CoreEngine::compiled(compiled, SESSION);
            walk::walk(&make, &mut world, &roots, &context, options)
        }
    }
    .map_err(|error| match world.unanswered {
        Some(source) => Refusal::Unanswered(source),
        None => Refusal::Failed(error),
    })?;
    let sessions = TestApp { suite: Some(suite), ..TestApp::new(app, &carrying) };
    let replay = |path: &[walk::Input], panics| {
        replay::replay(sessions, (path, panics), (&router, &journal), options.seed, |_| Ok(()))
    };
    let urls = walk.urls.claim(&walk.walked, &replay, sessions, plan);
    let requests = walk.requests.claim(&walk, &replay, sessions, &context, calls);
    let single_results = walk.results.claim(&walk.walked, sessions, &context, calls);
    let mut claims =
        facts::claims(&walk, &routes, &replay, options, [urls, requests, single_results]);
    claims.push(facts::termination(termination, app, options.seed));
    let mut props: Vec<Claim<String>> =
        tests.iter().map(|t| authored::check(t, sessions, supplied && calls, &journal)).collect();
    let sidecar_props = properties::read_sidecar(app)?;
    let engine = match options.built {
        Built::Development => "the session's own engine, with no host, at a 390 x 844 viewport, text measured monospace",
        Built::Host(_) => "a host's engine, built from the delivered plan with the links its registry selects, at a 390 x 844 viewport, text measured by the host's platform",
    };
    let mut world = vec![
        engine.to_string(),
        "HTTP is withheld in the main walk; separate worlds inject failures and late, duplicate and newer-first HTTP replies".into(),
        if plan.timers.is_empty() {
            "time does not move".into()
        } else {
            "the walk may take the next engine deadline when the plan declares timers".into()
        },
        scene_checks::HOSTLESS_SCENE_SCOPE.into(),
    ];
    if calls {
        world.push("each app call is answered by the app's carrier once per source and arguments, and that answer is kept".into());
        world.push("the app-call failure world withholds carrier replies from the selected release batch onward and delivers one protocol failure".into());
        world.push("the app-call ordering world holds selected calls for late, duplicate and newer-first delivery and tries one same-identity root pair across an engine restore".into());
    }
    if let Some(scope) = &walk.orbit_scope {
        world.push(scope.clone());
    }

    // D3a/D3b properties, D5a Stage 2 VM lowering validation, and D5b quiet-scroll advisories.
    if let Some((file, expanded)) = &program {
        props.extend(properties::check_all(file, expanded, &sidecar_props, &walk, &replay));
        let lowering = contract_validate::validate_plan(file, expanded, plan);
        let mismatches = lowering.mismatches();
        if !mismatches.is_empty() {
            props.push(Claim::authored(
                "vm-lowering".into(),
                Outcome::Unknown { obligation: mismatches.join("; ") },
                "VM lowering validation detected a semantic mismatch between Contract IR and plan bytecode"
                    .into(),
            ));
        } else {
            match lowering.require_all_validated() {
                Ok(()) => {
                    world.push("VM lowering validated (contract-validate-vm-lowering)".into())
                }
                Err(issues) if options.strict_lowering => {
                    props.push(Claim::authored(
                        "vm-lowering".into(),
                        Outcome::Unknown { obligation: issues.join("; ") },
                        "strict VM lowering validation requires every body in the validated fragment"
                            .into(),
                    ));
                }
                Err(issues) => {
                    world.push(format!(
                        "VM lowering partially validated ({} body/bodies outside Stage 2 fragment)",
                        issues.len()
                    ));
                }
            }
        }
        let scroll_advisories = scene_checks::check_quiet_scroll_advisory(file, expanded);
        if !scroll_advisories.is_empty() {
            let quiet = scroll_advisories.iter().filter(|a| !a.has_scroll_reader).count();
            world.push(format!(
                "quiet-scroll app-authoring advisory: {quiet}/{} scroll container(s) have zero engine scroll readers",
                scroll_advisories.len()
            ));
        }
    }

    // D4 Protocol coverage & conditional protocol receipt assumptions.
    let mut reached_packages: BTreeSet<String> =
        plan.modules.iter().map(|m| plan.str(m.package).to_string()).collect();
    if let Some((file, _)) = &program {
        for m in &file.modules {
            reached_packages.insert(m.package.clone());
        }
    }
    if !reached_packages.is_empty() || !options.modeled_protocols.is_empty() {
        let mut pkgs = reached_packages;
        pkgs.extend(options.modeled_protocols.keys().cloned());
        let cov =
            exact_module_doubles::ProtocolCoverage::evaluate(&pkgs, &options.modeled_protocols);
        world.extend(cov.receipt_lines());
        if !cov.coverage_complete {
            props.push(Claim::authored(
                "protocol-coverage".into(),
                Outcome::Unknown {
                    obligation: format!(
                        "provide qualified E12 L0/L1 doubles for unmodeled native package(s): {}",
                        cov.unmodeled_packages.join(", ")
                    ),
                },
                "reached native module package(s) lack E12 doubles".into(),
            ));
        }
    }

    // D5b Hostless pointer-reachability check over every reached state's scene snapshot.
    if let Some((state, occ)) = walk.states.iter().find_map(|s| s.occluded.first().map(|o| (s, o)))
    {
        let counterexample =
            Counterexample { inputs: state.path.iter().map(walk::Input::to_string).collect() };
        let detail = format!(
            "control node {} at {} is occluded in hostless hit-test (bounds {:?}, hits {:?})",
            occ.node, state.observed.url, occ.bounds, occ.hits_observed
        );
        let scope = [scene_checks::HOSTLESS_SCENE_SCOPE.to_string()];
        let claim = match replay(&state.path, false).and_then(|r| {
            counterexample.replayed(state.observed.key, r.key, r.checkpoint, r.inputs)
        }) {
            Ok(replayed) => Claim::authored(
                "pointer-reachability".into(),
                Outcome::False {
                    evidence: Evidence::of(walk.walked.clone()),
                    counterexample: replayed,
                },
                detail,
            )
            .assuming(&scope),
            Err(why) => Claim::authored(
                "pointer-reachability".into(),
                Outcome::Unknown { obligation: format!("a counterexample that replays ({why})") },
                detail,
            ),
        };
        props.push(claim);
    }

    let name = app.canonicalize().map_err(|e| e.to_string())?;
    let name = name.file_name().map(|n| n.to_string_lossy().to_string());
    Receipt::with_properties(name.unwrap_or_default(), world, claims, props)
        .map_err(Refusal::Failed)
}

fn verification_program(app: &Path) -> Option<(contract_syntax::File, contract_syntax::Expanded)> {
    let program = contract::load_program_for_verification(&app.join("app.contract")).ok()?;
    debug_assert!(program.1.instances.iter().all(|instance| instance.span.is_none()));
    Some(program)
}

fn collect_id_slots(file: &contract_syntax::File) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for c in &file.components {
        for s in &c.states {
            if let contract_syntax::Expr::Typed(_, ty, _) = &s.expr {
                if let Some(entity) = extract_id_entity(ty) {
                    out.insert(s.name.clone(), entity);
                }
            }
        }
    }
    out
}

fn extract_id_entity(ty: &contract_syntax::TypeExpr) -> Option<String> {
    match ty {
        contract_syntax::TypeExpr::Id(entity, _, _) => Some(entity.clone()),
        contract_syntax::TypeExpr::Option(inner, _) => extract_id_entity(inner),
        _ => None,
    }
}
