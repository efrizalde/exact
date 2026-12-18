//! Select the app's carrier when a session needs a new engine.
use super::*;
use exact_core_engine::Compiled;
use origin::PreparedCollection;

/// The session for the app directory `app`, keeping its state under `dir`, as
/// `exact-session` starts it, or the one already there. Its engine issues app calls only
/// when the app's plan has an app source, and only then is `carrying` asked for the carrier
/// that answers them (LLP 1172.005 E20), before the session answers: building it is long.
pub fn start_app(
    dir: &Path,
    app: &Path,
    hosts: Hosts,
    carrying: Carrying,
) -> Result<Started, String> {
    start_app_verifying(dir, app, hosts, carrying, None)
}

/// [`start_app`] with a data directory, absolute, for an app whose plan has an origin
/// collection: the partition's writer keeps its rows there while the session runs. With
/// none, they are kept in `<app>/.exact/data`, as [`start_app`] keeps them; an app with no
/// origin collection reads neither and creates nothing there.
pub fn start_app_with_data(
    dir: &Path,
    app: &Path,
    hosts: Hosts,
    carrying: Carrying,
    data: Option<PathBuf>,
) -> Result<Started, String> {
    let options = (hosts, None, None, data, CompileMode::Development);
    start_chosen(dir, app, options, carrying, app_calls)
}

/// [`start_app`], serving `verify` with `verifier`.
pub fn start_app_verifying(
    dir: &Path,
    app: &Path,
    hosts: Hosts,
    carrying: impl Into<AppCarriers>,
    verifier: Option<Verifier>,
) -> Result<Started, String> {
    begin_prepared(Some(app), dir, hosts, move |app| {
        let app = app.expect("app session");
        let carriers = carrying.into();
        let start = (carriers.select_startup)(app)?;
        let plan = prepare(app, None, CompileMode::Development, &carriers)?;
        Ok(move |begun, ready| start(begun, ready, verifier, carriers, plan))
    })
}

pub(super) enum AppPlan {
    Ordinary(exact_plan::Plan, contract::SourceMap),
    Collection(PreparedCollection),
}

fn prepare(
    app: &Path,
    data: Option<PathBuf>,
    mode: CompileMode,
    carriers: &AppCarriers,
) -> Result<AppPlan, String> {
    let entry = crate::test_driver::entry(app);
    let compiled = match mode {
        CompileMode::Development | CompileMode::Authored => contract::compile_path_mapped(&entry),
        CompileMode::Verification => contract::compile_path_for_verification(&entry),
    };
    match compiled {
        Ok((plan, map)) => Ok(AppPlan::Ordinary(plan, map)),
        Err(error) if error.id == "lower-collection-port" => {
            let compile = carriers
                .prepare_collection
                .ok_or(carried::COLLECTION_LINK)?;
            Ok(AppPlan::Collection(compile(app, data, mode)?))
        }
        Err(error) => Err(error.to_string()),
    }
}

pub(super) fn start_process_app(
    begun: Begun,
    ready: Ready,
    verifier: Option<Verifier>,
    carriers: AppCarriers,
    plan: AppPlan,
) {
    start_process(
        begun,
        ready,
        verifier,
        None,
        CompileMode::Development,
        carriers,
        plan,
        SuiteModule::default(),
        app_calls,
    );
}

pub(super) fn app_calls(plain: &CoreEngine, _: &Path) -> bool {
    !plain.own_app_sources().is_empty()
}

/// [`start_app`], building the calling engine where [`calls`] says.
pub(super) fn start_chosen(
    dir: &Path,
    app: &Path,
    (hosts, suite, case, data, mode): Chosen<'_>,
    carrying: Carrying,
    calls: fn(&CoreEngine, &Path) -> bool,
) -> Result<Started, String> {
    begin_prepared(Some(app), dir, hosts, move |app| {
        let carriers = carrying.into();
        let shared = suite.and_then(|s| s.plan.as_ref());
        let plan = match shared.and_then(std::cell::OnceCell::get) {
            Some((plan, map)) => AppPlan::Ordinary(plan.clone(), map.clone()),
            None => {
                let plan = prepare(app.expect("app session"), data, mode, &carriers)?;
                if let (Some(cell), AppPlan::Ordinary(plan, map)) = (shared, &plan) {
                    cell.set((plan.clone(), map.clone())).ok();
                }
                plan
            }
        };
        let case = case
            .map(|(case, lines)| case.prepare(&plan, lines))
            .transpose()?;
        let module = suite.map(|s| s.module.clone()).unwrap_or_default();
        Ok(move |begun, ready| {
            start_process(
                begun, ready, None, case, mode, carriers, plan, module, calls,
            )
        })
    })
}

#[allow(clippy::too_many_arguments)]
fn start_process(
    mut begun: Begun,
    ready: Ready,
    verifier: Option<Verifier>,
    case: Option<test_driver::Case>,
    mode: CompileMode,
    carriers: AppCarriers,
    plan: AppPlan,
    module: SuiteModule,
    calls: fn(&CoreEngine, &Path) -> bool,
) {
    let app = begun.app.clone().expect("app session");
    drop(carriers.module);
    begun.verifier = verifier;
    begun.test_faults = case.as_ref().map(|test| test.faults.clone());
    begun.compile_mode = mode;
    let clock = case.as_ref().and_then(|test| test.clock.as_ref());
    let (plan, map) = match plan {
        AppPlan::Ordinary(plan, map) => (plan, map),
        AppPlan::Collection(prepared) => {
            if let Some(start) = carriers.origin {
                let boot = || start(begun, ready, &app, prepared, carriers.process);
                if let Some((time, zone)) = clock {
                    use exact_origin_state::time::{launching_with, Launch, Place};
                    let launch = Launch {
                        time: Some(*time),
                        place: Some(Place {
                            time_zone: zone.clone(),
                            ..Place::default()
                        }),
                        ..Launch::NONE
                    };
                    return launching_with(launch, boot);
                }
                return boot();
            }
            return ready
                .send(Err(carried::COLLECTION_LINK.into()))
                .unwrap_or(());
        }
    };
    let compiled = match Compiled::mapped(plan, &map, app.clone()) {
        Ok(compiled) => compiled,
        Err(e) => return ready.send(Err(e)).unwrap_or(()),
    };
    let session = identity(&app);
    let mut engine = match mode.start(&compiled, session) {
        Ok(engine) => engine,
        Err(e) => return ready.send(Err(e)).unwrap_or(()),
    };
    if let Some((time, zone)) = clock {
        engine.update_host_facts(|facts| {
            facts.epoch_at_zero = time.epoch_at_zero;
            facts.utc_offset = time.utc_offset;
            facts.time_zone.clone_from(zone);
        });
    }
    if let Some(store) = case.and_then(|test| test.settings) {
        engine.set_root_settings(store);
    }
    if let Err(why) = begun.prepare_dir() {
        return drop(ready.send(Err(why)));
    }
    let carried = if !calls(&engine, &app) {
        None
    } else if module.selected(&app) {
        match carried::inline_ibex_carrier(&app, compiled.plan(), &map, module, begun.tell.clone())
        {
            Ok(carrier) => Some(carrier),
            Err(why) => return drop(ready.send(Err(why))),
        }
    } else {
        Some(carry((carriers.process)(&app), begun.tell.clone()))
    };
    drop(map);
    drop(compiled);
    let _ = ready.send(Ok(()));
    begun.run(engine, Box::new(move || mode.engine(&app)), carried)
}

/// One test file shares only its ordinary compilation. Collections prepare their
/// own storage and validate its location on each launch.
pub(super) struct SuitePlan {
    plan: Option<std::cell::OnceCell<(exact_plan::Plan, contract::SourceMap)>>,
    module: SuiteModule,
}

impl SuitePlan {
    pub(super) fn new(shared: bool, build: Option<crate::cli::AppBuilder>) -> Self {
        Self {
            plan: shared.then(Default::default),
            module: SuiteModule {
                build,
                cache: shared.then(Default::default),
            },
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct SuiteModule {
    pub build: Option<crate::cli::AppBuilder>,
    pub cache: Option<std::sync::Arc<std::sync::OnceLock<Result<Vec<u8>, String>>>>,
}

impl SuiteModule {
    fn selected(&self, app: &Path) -> bool {
        // The suite keeps its first compilation, including a build diagnostic, across edits.
        self.cache.as_ref().is_some_and(|cell| cell.get().is_some())
            || (app.join("app.ts").is_file() && !app.join("data/Cargo.toml").is_file())
    }
}

type Chosen<'a> = (
    Hosts,
    Option<&'a SuitePlan>,
    Option<(test_driver::Case, &'a [contract_syntax::Step])>,
    Option<PathBuf>,
    CompileMode,
);
