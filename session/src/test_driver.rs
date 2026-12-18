//! Run an authored hostless test against an isolated session.
use crate::api::{Answer, Op, Range, Recorded};
use crate::client::Client;
use crate::startup::AppPlan;
use crate::test_faults::Faults;
use crate::{Carrying, Hosts, Started};
use contract_syntax::{LayoutOperand, StateComparison, Step, TapForm, TestDecl};
use exact_engine_api::{
    Answered, Event, Question, Reply, TestClock, Verdict, Viewport, DEFAULT_VIEWPORT,
};
use exact_origin_state::time::WallTime;
use exact_plan::{Plan, SlotsId, Value};
use exact_plan_observe::{decode, encode, PERSIST_LIMIT};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub use crate::origin::observed::start_observed_module_collection;
pub use crate::startup::SuitePlan;
pub use crate::test_faults::{Failure, Hit};

mod unarranged;

/// The source records kept by the hostless test session.
#[derive(Clone, Copy)]
pub enum CompileMode {
    Development,
    Authored,
    Verification,
}

impl CompileMode {
    pub(crate) fn compiled(self, app: &Path) -> Result<exact_core_engine::Compiled, String> {
        self.compiled_with_refusal(app, |error| error.to_string())
    }

    pub(crate) fn compiled_with_refusal(
        self,
        app: &Path,
        refuse: impl FnOnce(contract::CompileError) -> String,
    ) -> Result<exact_core_engine::Compiled, String> {
        use exact_core_engine::Compiled;
        let entry = entry(app);
        match self {
            Self::Development | Self::Authored => Compiled::with_refusal(&entry, refuse),
            Self::Verification => Compiled::verification_with_refusal(&entry, refuse),
        }
    }

    /// Start a source-backed engine with this mode's development records.
    pub fn engine(self, app: &Path) -> Result<exact_core_engine::CoreEngine, String> {
        self.start(&self.compiled(app)?, crate::identity(app))
    }

    pub(crate) fn start(
        self,
        app: &exact_core_engine::Compiled,
        session: u64,
    ) -> Result<exact_core_engine::CoreEngine, String> {
        if matches!(self, Self::Authored) {
            exact_core_engine::CoreEngine::compiled_for_test(app, session, false)
        } else {
            exact_core_engine::CoreEngine::compiled(app, session)
        }
    }
}

/// The Contract file a session for `app` compiles: the app directory's
/// `app.contract`, or the component file `exact test` runs standalone (LLP
/// 1191 S4b), which the session is given in place of a directory.
pub(crate) fn entry(app: &Path) -> std::path::PathBuf {
    match app.is_file() {
        true => app.to_path_buf(),
        false => app.join("app.contract"),
    }
}

/// A component `root` tested standalone has no app directory, so no data
/// module to answer the app's own sources: one that asks any is refused.
pub(crate) fn standalone(root: &str, engine: &exact_core_engine::CoreEngine) -> Result<(), String> {
    let asked = engine.own_app_sources();
    if asked.is_empty() {
        return Ok(());
    }
    let asked = asked.iter().map(|s| format!("`{s}`")).collect::<Vec<_>>();
    Err(format!(
        "`{root}` asks {}, which only an app's data module answers, and a component tested standalone has no app: give each source a `url`, or test `{root}` through the app's tests",
        asked.join(", ")
    ))
}

/// An app and the build shared by its isolated sessions.
#[derive(Clone, Copy)]
pub struct TestApp<'a> {
    pub path: &'a Path,
    pub fixtures: &'a Path,
    pub carrying: &'a Carrying,
    pub suite: Option<&'a SuitePlan<'a>>,
}

impl<'a> TestApp<'a> {
    pub fn new(path: &'a Path, carrying: &'a Carrying) -> Self {
        Self {
            path,
            fixtures: if path.is_file() {
                path.parent().unwrap_or(path)
            } else {
                path
            },
            carrying,
            suite: None,
        }
    }

    pub fn start_replay(self, dir: &Path, mode: CompileMode) -> Result<Started, String> {
        let options = (Hosts::default(), self.suite, None, None, mode);
        crate::start_chosen(
            dir,
            self.path,
            options,
            self.carrying.clone(),
            crate::app_calls,
        )
    }

    pub fn run<T>(
        self,
        test: &TestDecl,
        mode: CompileMode,
        read: impl FnOnce(&mut Client, TestResult) -> Result<T, String>,
    ) -> Result<(T, Vec<String>), String> {
        if let Some(reason) = host_requirement(test) {
            return Err(reason);
        }
        run_case(
            (self.path, self.fixtures),
            self.carrying.clone(),
            test,
            mode,
            self.suite,
            read,
        )
    }

    /// Keep the input record across reloads, including replies served by fixtures.
    pub fn authored(self, test: &TestDecl) -> Result<(TestResult, Vec<String>), String> {
        self.run(test, CompileMode::Authored, |client, mut result| {
            result.turns.extend(recorded(client)?);
            result.checkpoint = Some(client.checkpoint());
            Ok(result)
        })
    }
}

pub fn start_replay(
    dir: &Path,
    app: &Path,
    carrying: Carrying,
    mode: CompileMode,
) -> Result<Started, String> {
    TestApp::new(app, &carrying).start_replay(dir, mode)
}

pub fn parse(app: &Path, source: &str, mode: CompileMode) -> Result<Vec<TestDecl>, String> {
    let tests = contract::tests(source).map_err(|error| error.to_string())?;
    let sources = std::cell::LazyCell::new(|| mode.engine(app).map(|e| e.own_app_sources()));
    for step in tests.iter().flat_map(|test| &test.steps) {
        let Step::FailCall { source, span, .. } = step else {
            continue;
        };
        let declared = sources.as_ref().map_err(Clone::clone)?;
        if !declared.contains(source) {
            let allowed = match declared.as_slice() {
                [] => "none".into(),
                names => names.join(", "),
            };
            return Err(format!(
                "{span}: fail call names undeclared app source {source:?}; declared app sources: {allowed}"
            ));
        }
    }
    Ok(tests)
}

type Request = (String, String, Vec<u8>);

#[derive(Debug, Default)]
pub struct TestResult {
    pub assertions: Vec<String>,
    pub failures: Vec<String>,
    pub hits: Vec<Hit>,
    pub carrier_asks: usize,
    /// Preserve exact request bytes for replay, including non-UTF-8 bodies.
    pub request_mismatches: Vec<(u32, Vec<Request>)>,
    pub turns: Vec<Recorded>,
    pub checkpoint: Option<String>,
}

/// A hostless replay cannot substitute a press for a hit test or a transfer.
pub fn host_requirement(test: &TestDecl) -> Option<String> {
    if !test.hosts.is_empty() {
        return Some(format!("requires a host from {}", test.hosts.join(", ")));
    }
    for step in &test.steps {
        let input = match step {
            Step::Tap { form, .. } | Step::TapRefusal { form, .. } => match form {
                TapForm::PressAt(..) => "a press at a point",
                TapForm::DragEnter(_) => "drag entry",
                TapForm::Drop { .. } => "a drop",
                _ => continue,
            },
            Step::Key { .. } if !is_enter(step) => "keyboard input beyond a single Enter",
            Step::Drag { .. } => "a drag",
            _ => continue,
        };
        return Some(format!(
            "line {} requires a host for {input}",
            step.span().line
        ));
    }
    None
}

pub fn run<T>(
    app: &Path,
    carrying: Carrying,
    test: &TestDecl,
    mode: CompileMode,
    read: impl FnOnce(&mut Client, TestResult) -> Result<T, String>,
) -> Result<(T, Vec<String>), String> {
    TestApp::new(app, &carrying).run(test, mode, read)
}

// One store per authored test. A fresh engine reads it before dependent initializers run.
#[derive(Default)]
pub(super) struct Settings(Mutex<std::collections::HashMap<String, String>>);

impl exact_core_plan::RootSettings for Settings {
    fn load(&self, plan: &Plan, id: SlotsId) -> Option<Value> {
        let row = plan.slot(id);
        let values = self.0.lock().unwrap();
        decode(plan, row.ty, values.get(plan.str(row.name))?.as_bytes())
    }

    fn save(&self, plan: &Plan, id: SlotsId, value: &Value) {
        let mut text = String::new();
        encode(value, &mut text);
        if text.len() <= PERSIST_LIMIT {
            let name = plan.str(plan.slot(id).name).to_owned();
            self.0.lock().unwrap().insert(name, text);
        }
    }
}

#[derive(Clone)]
pub(super) struct Case {
    pub(super) faults: Faults,
    pub(super) settings: Option<Arc<Settings>>,
    pub(super) clock: Option<(WallTime, String)>,
}

impl Case {
    pub(super) fn prepare(mut self, app: &AppPlan, launch: &[Step]) -> Result<Self, String> {
        for step in launch {
            let Step::Stored { name, value, span } = step else {
                continue;
            };
            let at = format!("{span}: stored {name}");
            let AppPlan::Ordinary(plan, _) = app else {
                return Err(format!("{at} is unsupported for collection apps"));
            };
            let row = plan
                .slots
                .iter()
                .find(|s| s.persist && s.owner.is_none() && plan.str(s.name) == name)
                .ok_or_else(|| format!("{at} needs a root state declared with `persist`"))?;
            if value.len() > PERSIST_LIMIT {
                return Err(format!("{at} exceeds {PERSIST_LIMIT} bytes"));
            }
            let Some(decoded) = decode(plan, row.ty, value.as_bytes()) else {
                let ty = plan.str(plan.type_(row.ty).name);
                return Err(format!("{at} needs a value of type {ty}"));
            };
            if !decoded.conforms(plan, row.ty) {
                let why = exact_plan::mismatch(plan, &decoded, row.ty);
                return Err(format!("{at}: {why}"));
            }
            let store = self.settings.get_or_insert_default();
            store.0.lock().unwrap().insert(name.clone(), value.clone());
        }
        Ok(self)
    }
}

fn launch_time(launch: &[Step]) -> Result<Option<(WallTime, String)>, String> {
    use chrono::{DateTime, NaiveDate, NaiveTime, Offset, Utc};
    let (mut epoch, mut zone) = (None, None);
    for step in launch {
        match step {
            Step::Epoch { value, .. } => epoch = Some(value.as_str()),
            Step::TimeZone { zone: name, .. } => zone = Some(name.as_str()),
            _ => {}
        }
    }
    if epoch.is_none() && zone.is_none() {
        return Ok(None);
    }
    let value = epoch.unwrap_or("0");
    let instant = match value {
        "now" => Some(DateTime::<Utc>::from(std::time::SystemTime::now())),
        _ if value.contains('T') => value.parse().ok(),
        _ if value.contains('-') => value
            .parse::<NaiveDate>()
            .ok()
            .map(|d| d.and_time(NaiveTime::MIN).and_utc()),
        _ => value.parse().ok().and_then(DateTime::from_timestamp_millis),
    }
    .filter(|t| t.timestamp_millis() >= 0)
    .ok_or_else(|| format!("invalid test epoch {value:?}"))?;
    let name = zone.unwrap_or("UTC");
    let tz = name
        .parse::<chrono_tz::Tz>()
        .map_err(|_| format!("unknown time zone {name:?}"))?;
    let offset = instant.with_timezone(&tz).offset().fix().local_minus_utc();
    let time = WallTime {
        epoch_at_zero: instant.timestamp_millis() as f64,
        utc_offset: f64::from(offset) / 60.0,
    };
    Ok(Some((time, name.into())))
}

pub(super) fn reloads(test: &TestDecl) -> bool {
    test.steps.iter().any(|s| matches!(s, Step::Reload { .. }))
}

fn recorded(client: &Client) -> Result<Vec<Recorded>, String> {
    match call(client, Op::Record(Range::Since(None)))? {
        Answer::Record(record) => Ok(record),
        _ => Err("the session did not return the test record".into()),
    }
}

pub(crate) fn run_case<T>(
    roots: (&Path, &Path),
    carrying: Carrying,
    test: &TestDecl,
    mode: CompileMode,
    suite: Option<&crate::startup::SuitePlan>,
    read: impl FnOnce(&mut Client, TestResult) -> Result<T, String>,
) -> Result<(T, Vec<String>), String> {
    let lines @ (initial, _) = Step::split_launch(&test.steps);
    let (app, _) = roots;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let case = Case {
        faults: Faults::watching(&test.steps),
        settings: reloads(test).then(Arc::default),
        clock: launch_time(initial)?,
    };
    let mut warnings = Vec::new();
    let mut close = |handle: crate::Handle| -> Result<(), String> {
        let ended = crate::close(dir.path()).map_err(|refusal| refusal.message)?;
        handle.join();
        warnings.extend(crate::after_close(Ok(()), Ok(ended))?.1);
        Ok(())
    };
    let mut handle = None;
    let mut launch = |setup: &[Step]| {
        if let Some(previous) = handle.take() {
            close(previous)?;
        }
        let opening = Some((case.clone(), setup));
        let options = (Hosts::default(), suite, opening, None, mode);
        let started =
            crate::start_chosen(dir.path(), app, options, carrying.clone(), crate::app_calls)?;
        let Started::New(session) = started else {
            return Err("a session already answered at a fresh test directory".into());
        };
        match Client::connect(dir.path()) {
            Ok(client) => {
                handle = Some(session);
                Ok(client)
            }
            Err(error) => {
                close(session)?;
                Err(error.to_string())
            }
        }
    };
    let mut client = launch(initial)?;
    let faults = &case.faults;
    let mut result = TestResult::default();
    let restart = || launch(&[]);
    let steps = run_lines(&mut client, lines, faults, roots, &mut result, restart);
    let Some(handle) = handle else {
        return Err(steps.expect_err("only a failed reload leaves no live session"));
    };
    let result = read(&mut client, report(faults, result, steps.err()));
    let closed = close(handle);
    let value = result?;
    closed?;
    Ok((value, warnings))
}

fn authored_test_ids(app: &Path) -> Vec<String> {
    let Ok(sources) = crate::authored::Sources::read(app) else {
        return Vec::new();
    };
    let mut ids = std::collections::BTreeSet::new();
    for (_, _, text) in sources.contracts() {
        let Some(parsed) = text.and_then(|text| contract_syntax::parse(text).ok()) else {
            continue;
        };
        for (_, attr) in crate::authored::test_ids(&parsed) {
            if let contract_syntax::Expr::Str(s, _) = &attr.value {
                ids.insert(s.clone());
            }
        }
    }
    ids.into_iter().collect()
}

fn did_you_mean(target: &str, known: &[String]) -> String {
    if let Some(id) = known
        .iter()
        .find(|id| *id != target && id.eq_ignore_ascii_case(target))
    {
        return format!(" (did you mean {id:?}?)");
    }
    let lower = target.to_ascii_lowercase();
    let limit = (target.chars().count() / 3).max(2);
    known
        .iter()
        .filter_map(|id| {
            let d = contract_syntax::edit_distance(&lower, &id.to_ascii_lowercase());
            (d <= limit).then_some((d, id))
        })
        .min_by_key(|(d, _)| *d)
        .map(|(_, id)| format!(" (did you mean {id:?}?)"))
        .unwrap_or_default()
}

fn report(faults: &Faults, result: TestResult, refused: Option<String>) -> TestResult {
    let mut table = faults.lock();
    let mut failures = table.unmet();
    failures.append(&mut table.errors);
    failures.extend(refused);
    TestResult {
        failures,
        hits: std::mem::take(&mut table.hits),
        carrier_asks: table.carrier_asks,
        ..result
    }
}
fn take_work_requests(
    client: &mut Client,
    faults: &Faults,
    observed_hits: &mut usize,
) -> Result<Vec<Request>, String> {
    let Answer::Work(work) = call(client, Op::TakeWork)? else {
        return Err("the session did not return its released work".into());
    };
    let mut issued: Vec<_> = work
        .into_iter()
        .map(|w| (w.method, w.url, w.body))
        .collect();
    // Injected HTTP requests have already left the session's pending-work queue.
    let table = faults.lock();
    for Hit { work, reply } in &table.hits[*observed_hits..] {
        if matches!(reply, Reply::Response { .. } | Reply::Failed { .. }) {
            issued.push((work.method.clone(), work.url.clone(), work.body.clone()));
        }
    }
    *observed_hits = table.hits.len();
    Ok(issued)
}

fn format_requests(issued: &[Request]) -> String {
    if issued.is_empty() {
        return "no HTTP requests".into();
    }
    issued
        .iter()
        .map(|(method, url, body)| {
            format!("{method} {url} {}", String::from_utf8_lossy(body))
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn checks_requests(steps: &[Step]) -> bool {
    steps.iter().any(|step| {
        matches!(
            step,
            Step::ExpectRequest { .. } | Step::ExpectNoRequests { .. } | Step::ExpectFetch { .. }
        )
    })
}

fn run_lines(
    client: &mut Client,
    (launch, steps): (&[Step], &[Step]),
    faults: &Faults,
    (app, fixtures): (&Path, &Path),
    result: &mut TestResult,
    mut restart: impl FnMut() -> Result<Client, String>,
) -> Result<(), String> {
    let assertions = &mut result.assertions;
    let mut location = "/";
    let mut environment = std::collections::BTreeMap::new();
    let mut viewport = DEFAULT_VIEWPORT;
    let mut edges = None;
    for step in launch {
        match step {
            Step::At { location: at, .. } => location = at,
            Step::BeforeData { .. }
            | Step::Stored { .. }
            | Step::Epoch { .. }
            | Step::TimeZone { .. } => {}
            Step::Size { width, height, .. } => viewport = size(*width, *height),
            Step::Prefer { name, value, .. } if name == "safe-area" => edges = Some(insets(value)?),
            Step::Prefer { name, .. } => {
                environment.insert(name, step);
            }
            _ if faults.lock().arm(step) => {}
            _ => {
                return Err(format!(
                    "the hostless test cannot launch with {}",
                    step.kind()
                ))
            }
        }
    }
    let launch = |client: &Client,
                  viewport,
                  edges: Option<[f32; 4]>,
                  settings: &std::collections::BTreeMap<&String, &Step>| {
        if viewport != DEFAULT_VIEWPORT || edges.is_some() {
            resize(client, viewport, edges)?;
        }
        for step in settings.values() {
            configure(client, step)?;
        }
        open(client, location)
    };
    launch(client, viewport, edges, &environment)?;
    let mut rotation = usize::from(viewport.width > viewport.height);
    let has_request_assertions = checks_requests(steps);
    let mut observed_hits = 0;
    let known_ids = std::cell::LazyCell::new(|| authored_test_ids(app));
    let mut watch = unarranged::Unarranged::default();
    for step in steps {
        if faults.lock().arm(step) {
            continue;
        }
        let mut take_requests =
            |client: &mut Client| take_work_requests(client, faults, &mut observed_hits);
        match step {
            Step::Reload { .. } => {
                if faults.lock().watch_failures {
                    watch.observe(client, faults)?;
                }
                result.turns.extend(recorded(client)?);
                *client = restart()?;
                observed_hits = faults.lock().hits.len();
                watch.reload(observed_hits);
                launch(client, viewport, edges, &environment)?;
            }
            Step::Prefer { name, value, .. } if name == "safe-area" => {
                let next = insets(value)?;
                if next != edges.unwrap_or_default() {
                    edges = Some(next);
                    resize(client, viewport, edges)?;
                    settle(client)?;
                }
            }
            Step::Rotate { orientation, .. } => {
                let next = match orientation.as_str() {
                    "portrait" => 0,
                    "landscapeLeft" => 1,
                    "portraitUpsideDown" => 2,
                    "landscapeRight" => 3,
                    _ => return Err(format!("unsupported orientation {orientation}")),
                };
                let before = (viewport, edges);
                if let Some(edges) = &mut edges {
                    edges.rotate_left((next + 4 - rotation) % 4);
                }
                rotation = next;
                // A window resize can change the aspect ratio without turning the edges.
                if (viewport.width > viewport.height) != (next % 2 == 1) {
                    std::mem::swap(&mut viewport.width, &mut viewport.height);
                }
                if before != (viewport, edges) {
                    resize(client, viewport, edges)?;
                    settle(client)?;
                }
            }
            Step::Resize { width, height, .. } => {
                viewport = size(*width, *height);
                resize(client, viewport, edges)?;
            }
            Step::Prefer { name, .. } => {
                run_step(client, step)?;
                environment.insert(name, step);
            }
            Step::ExpectTree {
                target, present, ..
            } => {
                let node = find(client, target)?;
                if *present != node.is_some() {
                    let verb = if *present { "have" } else { "omit" };
                    assertions.push(format!("expected tree to {verb} {target:?}"));
                }
            }
            Step::ExpectName { target, value, .. } => {
                match call(client, Op::TestName(target.clone()))? {
                    Answer::TestName(Ok(name)) if name == *value => {}
                    Answer::TestName(Ok(name)) => assertions.push(format!(
                        "expected name {target:?} to be {value:?}, got {name:?}"
                    )),
                    Answer::TestName(Err(why)) => assertions.push(why),
                    _ => return Err(format!("could not read the name of {target:?}")),
                }
            }
            Step::ExpectFocused { target, .. } => {
                match call(client, Op::TestFocus(target.clone()))? {
                    Answer::TestFocus(Ok(true)) => {}
                    Answer::TestFocus(Ok(false)) => {
                        assertions.push(format!("expected {target:?} to be focused"))
                    }
                    Answer::TestFocus(Err(why)) => assertions.push(why),
                    _ => return Err(format!("could not read focus for {target:?}")),
                }
            }
            Step::ExpectDrag {
                target,
                kind,
                present,
                value,
                name,
                ..
            } => {
                let Answer::DragOffer(read) = call(client, Op::DragOffer(target.clone()))? else {
                    return Err(format!("could not read the drag offer for {target:?}"));
                };
                let offer = read?;
                let matches = offer.iter().any(|entry| {
                    let (format, data, file) = match entry {
                        crate::api::DragFormat::Value(k, v) => (k, Some(v), None),
                        crate::api::DragFormat::File(k, n) => (k, None, Some(n)),
                    };
                    kind.as_ref().is_none_or(|k| k == format)
                        && value.as_ref().is_none_or(|v| Some(v) == data)
                        && name.as_ref().is_none_or(|n| Some(n) == file)
                });
                if matches != *present {
                    let want = if *present { "offer" } else { "omit" };
                    let format = kind.as_deref().unwrap_or("all formats");
                    let detail = match (value, name) {
                        (Some(v), _) => format!(" with value {v:?}"),
                        (_, Some(n)) => format!(" named {n:?}"),
                        _ => String::new(),
                    };
                    assertions.push(format!(
                        "expected drag source {target:?} to {want} {format}{detail}"
                    ));
                }
            }
            Step::ExpectDisabled {
                target, disabled, ..
            } => {
                let question = Question::Disabled {
                    test_id: target.clone(),
                };
                let Answer::Answered(Answered::Disabled(actual)) =
                    call(client, Op::Sync(question))?
                else {
                    return Err(format!("could not read the disabled state of {target:?}"));
                };
                let actual = actual.ok_or_else(|| format!("no node has test ID {target:?}"))?;
                if actual != *disabled {
                    let expected = if *disabled { "disabled" } else { "enabled" };
                    assertions.push(format!("expected {expected} {target:?}"));
                }
            }
            Step::ExpectState {
                name,
                comparison,
                value,
                ..
            } => {
                let request = crate::test_value::request(name, *comparison, value)?;
                let Answer::TestMatches(result) = call(client, request)? else {
                    return Err("the session did not return a state assertion".into());
                };
                if let Err(why) = result {
                    assertions.push(format!("state {name}: {why}"));
                }
            }
            Step::ExpectLayout {
                target,
                dimension,
                comparison,
                value,
                tolerance,
                ..
            } => {
                let mut measures = vec![(target.clone(), dimension.clone())];
                if let LayoutOperand::BoxMeasure {
                    target, dimension, ..
                } = value
                {
                    measures.push((target.clone(), dimension.clone()));
                }
                let Answer::Layout(read) = call(client, Op::Layout(measures))? else {
                    return Err("the session did not return layout measurements".into());
                };
                let observed = match read {
                    Ok(values) => values,
                    Err(reason) => {
                        assertions.push(reason);
                        continue;
                    }
                };
                let (actual, expected) = match (observed.as_slice(), value) {
                    ([actual], LayoutOperand::Points(wanted)) => (*actual, *wanted),
                    ([actual, other], LayoutOperand::BoxMeasure { offset, .. }) => {
                        // Compare the measured gap to the offset so a small offset is not
                        // lost when added to a large viewport coordinate.
                        (*actual - *other, offset.unwrap_or(0.))
                    }
                    _ => return Err("the session returned an incomplete layout measurement".into()),
                };
                let within = tolerance.unwrap_or(0.);
                let (holds, sign) = match comparison {
                    StateComparison::Equal => (
                        expected >= actual - within && expected <= actual + within,
                        "==",
                    ),
                    StateComparison::AtLeast => (actual + within >= expected, ">="),
                    StateComparison::AtMost => (actual - within <= expected, "<="),
                    StateComparison::In => {
                        return Err("layout requires a numeric comparison".into())
                    }
                };
                if !holds {
                    let left = match value {
                        LayoutOperand::Points(_) => format!("{target:?} {dimension}"),
                        LayoutOperand::BoxMeasure {
                            target: other,
                            dimension: measure,
                            ..
                        } => format!("the gap from {other:?} {measure} to {target:?} {dimension}"),
                    };
                    assertions.push(format!("expected {left} {sign} {expected} within {within} points, measured {actual}"));
                }
            }
            Step::ExpectText { target, value, .. } => {
                let Some(node) = find(client, target)? else {
                    let hint = did_you_mean(target, &known_ids);
                    assertions.push(format!(
                        "expected text {target:?} to be {value:?}, but no node has testId {target:?}{hint}"
                    ));
                    continue;
                };
                let actual = read_text(client, node, target)?;
                if actual != *value {
                    assertions.push(format!(
                        "expected text {target:?} to be {value:?}, got Some({actual:?})"
                    ));
                }
            }
            Step::ExpectWakelock { held, .. } => {
                // The session's committed wake result, the one a UIKit host applies
                // (LLP 1172.008.001 D2), not whether a platform granted it.
                let state = match call(client, Op::Sync(Question::Wakelock))? {
                    Answer::Answered(Answered::Wakelock(state)) => state,
                    _ => return Err("the session did not answer its wake result".into()),
                };
                if state.held != *held {
                    let (want, got) = match held {
                        true => ("held", "released"),
                        false => ("released", "held"),
                    };
                    assertions.push(format!(
                        "expected wakelock {want}, the session has it {got}"
                    ));
                }
            }
            Step::ExpectRefusal { target, .. } => {
                watch.observe(client, faults)?;
                if !watch.refused.remove(target) {
                    assertions.push(format!("expected a new refused send for {target:?}"));
                }
            }
            Step::ExpectNoFailures { .. } => {
                watch.observe(client, faults)?;
                watch.report(assertions);
            }
            Step::ExpectFetch {
                prefix,
                method,
                times,
                ..
            } => {
                let actual = faults.lock().releases(prefix, method);
                if actual != u64::from(*times) {
                    let filter = method
                        .as_ref()
                        .map(|m| format!(" method {m}"))
                        .unwrap_or_default();
                    assertions.push(format!(
                        "fetch {prefix:?}{filter} expected {times}, got {actual}"
                    ));
                }
            }
            Step::ExpectNoRequests { .. } => {
                let issued = take_requests(client)?;
                if !issued.is_empty() {
                    assertions.push(format!(
                        "expected no HTTP requests, released {}",
                        format_requests(&issued)
                    ));
                    result.request_mismatches.push((step.span().line, issued));
                }
            }
            Step::ExpectRequest {
                method, url, body, ..
            } => {
                let expected = crate::request_json::parse_expected(body.as_deref())?;
                let issued = take_requests(client)?;
                if !crate::request_json::matches_request(method, url, expected.as_ref(), &issued)? {
                    let wanted = match body {
                        Some(b) => format!("exactly one {method} {url} {b}"),
                        None => format!("exactly one {method} {url}"),
                    };
                    let body_hint = match (body, issued.as_slice()) {
                        (None, [(m, u, b)]) if m == method && u == url && !b.is_empty() => {
                            " (request carried a JSON body; include the expected body after the URL)"
                        }
                        _ => "",
                    };
                    assertions.push(format!(
                        "expected {wanted}, released {}{body_hint}",
                        format_requests(&issued)
                    ));
                    result.request_mismatches.push((step.span().line, issued));
                }
            }
            _ => {
                let target = match step {
                    Step::Pick { target, .. }
                    | Step::Tap { target, .. }
                    | Step::TapRefusal { target, .. }
                    | Step::Clipboard { target, .. }
                    | Step::Key { target, .. }
                    | Step::Type { target, .. }
                    | Step::TypeRefusal { target, .. } => Some(target.as_str()),
                    _ => None,
                };
                if has_request_assertions && (target.is_some() || matches!(step, Step::Back { .. }))
                {
                    let _ = take_requests(client)?;
                }
                if let Err(err) = drive(client, step, Some(fixtures)) {
                    if let Some(t) = target.filter(|_| err.contains("found no ")) {
                        return Err(format!("{err}{}", did_you_mean(t, &known_ids)));
                    }
                    return Err(err);
                }
            }
        }
    }
    Ok(())
}

fn call(client: &Client, op: Op) -> Result<Answer, String> {
    client.call(op).map_err(|refusal| refusal.message)
}

fn read_text(client: &Client, node: u32, target: &str) -> Result<String, String> {
    match call(client, Op::Sync(Question::Text { node }))? {
        Answer::Answered(Answered::Texts(parts)) => Ok(parts.concat()),
        _ => Err(format!("could not read text for {target:?}")),
    }
}

fn find(client: &Client, target: &str) -> Result<Option<u32>, String> {
    let question = Question::Find {
        test_id: target.into(),
    };
    match call(client, Op::Sync(question))? {
        Answer::Answered(Answered::Node(node)) => Ok(node),
        _ => Err(format!("could not read the test witness {target:?}")),
    }
}

/// The control a press names by its accessible name, where no node has that test ID: the
/// one pressable control so named. With several, the press would have to choose among them.
fn named(client: &Client, target: &str) -> Result<u32, String> {
    let Answer::Named(read) = call(client, Op::Named(target.into()))? else {
        return Err(format!("could not read the controls named {target:?}"));
    };
    match read?.as_slice() {
        [] => Err(format!("the Contract test found no control {target:?}")),
        [node] => Ok(*node),
        several => Err(format!(
            "the Contract test found {} controls named {target:?}; give the one to press a testId",
            several.len()
        )),
    }
}

fn open(client: &Client, location: &str) -> Result<(), String> {
    match call(client, Op::Open(location.into()))? {
        Answer::Opened(Ok(_)) => settle(client),
        Answer::Opened(Err(why)) => Err(format!(
            "the Contract test could not open {location}: {}",
            why.refusal().detail
        )),
        _ => Err(format!("the Contract test could not open {location}")),
    }
}

fn size(width: f64, height: f64) -> Viewport {
    Viewport {
        width: width as f32,
        height: height as f32,
        ..DEFAULT_VIEWPORT
    }
}

fn insets(value: &str) -> Result<[f32; 4], String> {
    let mut parts = value.split_whitespace();
    let mut edges = [0.; 4];
    let why =
        "prefer safe-area needs four finite nonnegative insets in top, right, bottom, left order";
    for edge in &mut edges {
        *edge = parts
            .next()
            .and_then(|n| n.parse::<f32>().ok())
            .filter(|n| n.is_finite() && *n >= 0.)
            .ok_or(why)?;
    }
    if parts.next().is_some() {
        return Err(why.into());
    }
    Ok(edges)
}

fn resize(client: &Client, viewport: Viewport, edges: Option<[f32; 4]>) -> Result<(), String> {
    match call(client, Op::TestViewport(viewport, edges))? {
        Answer::Verdict(Verdict::Accepted) => Ok(()),
        _ => Err(format!(
            "the session refused the {} by {} viewport",
            viewport.width, viewport.height
        )),
    }
}

fn configure(client: &Client, step: &Step) -> Result<(), String> {
    let Step::Prefer { name, value, span } = step else {
        unreachable!()
    };
    let op = Op::TestPreference {
        name: name.clone(),
        value: value.clone(),
    };
    let line = span.line;
    match call(client, op)? {
        Answer::Verdict(Verdict::Accepted | Verdict::Idle) => Ok(()),
        Answer::Verdict(Verdict::AppRefused) => Err(format!(
            "line {line}: unsupported test preference `prefer {name} {value}`"
        )),
        other => Err(format!(
            "line {line}: `prefer {name} {value}` returned {other:?}"
        )),
    }
}

/// Only a complete Enter can stand for a field submission without a keyboard host.
fn is_enter(step: &Step) -> bool {
    matches!(step, Step::Key { key, phase: None, duration: None, .. } if key == "Enter")
}

pub(crate) fn photo<'a>(root: &Path, path: &'a str) -> Option<(&'a str, &'static str, u64)> {
    if path.contains([':', '\\', '\0']) || path.split('/').any(|s| matches!(s, "" | "." | "..")) {
        return None;
    }
    let file = root.join(path).canonicalize().ok()?;
    if !file.starts_with(root) {
        return None;
    }
    let meta = file.metadata().ok()?;
    let name = Path::new(path).file_name()?.to_str()?;
    let ext = Path::new(name).extension()?.to_str()?;
    let mime = match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        _ => return None,
    };
    (meta.is_file() && meta.len() > 0).then_some((name, mime, meta.len()))
}

/// The steps shared by the authored test runner and the verifier's replays.
pub fn run_step(client: &Client, step: &Step) -> Result<(), String> {
    drive(client, step, None)
}

fn drive(client: &Client, step: &Step, fixtures: Option<&Path>) -> Result<(), String> {
    let require = |target: &str, kind: &str| {
        find(client, target)?.ok_or_else(|| format!("the Contract test found no {kind} {target:?}"))
    };
    let event = match step {
        Step::Pick { target, paths, .. } => {
            let node = require(target, "file input")?;
            let root = fixtures.ok_or("pick needs a test file")?;
            let root = root.canonicalize().map_err(|err| err.to_string())?;
            let batch = step.span().line;
            let mut rows = Vec::new();
            for (i, path) in paths.iter().enumerate() {
                let (name, mime, size) = photo(&root, path).ok_or_else(|| {
                    format!("invalid fixture {path:?}, choose a nonempty JPEG or PNG under the test directory")
                })?;
                rows.push(format!(
                    "app:/tmp/picked/{batch}/{i}\0{name}\0{mime}\0{size}"
                ));
            }
            let wire = (!rows.is_empty()).then(|| rows.join("\0"));
            Event::Pick { node, wire }
        }
        Step::At { location, .. } => return open(client, location),
        Step::KeyboardHeight { points, .. } => Event::KeyboardHeight {
            points: points.map(|n| n as f32),
        },
        Step::Resize { width, height, .. } => return resize(client, size(*width, *height), None),
        Step::Prefer { .. } => {
            configure(client, step)?;
            return settle(client);
        }
        Step::Tap {
            form,
            target,
            modifiers,
            ..
        }
        | Step::TapRefusal {
            form,
            target,
            modifiers,
            ..
        } if modifiers.is_empty() && matches!(form, TapForm::Contextmenu | TapForm::Press) => {
            if *form == TapForm::Contextmenu {
                let node = require(target, "context target")?;
                Event::ContextMenu { node }
            } else {
                let node = match find(client, target)? {
                    Some(node) => node,
                    None => named(client, target)?,
                };
                Event::Press { node }
            }
        }
        Step::Clipboard {
            target, edit, text, ..
        } if edit == "paste" => Event::Paste {
            node: require(target, "field")?,
            text: text.clone(),
        },
        Step::Key { target, .. } if is_enter(step) => Event::Enter {
            node: require(target, "field")?,
        },
        Step::Type {
            target,
            text,
            append,
            ..
        }
        | Step::TypeRefusal {
            target,
            text,
            append,
            ..
        } => {
            let node = require(target, "field")?;
            let text = if *append {
                let current = read_text(client, node, target)?;
                format!("{current}{text}")
            } else {
                text.clone()
            };
            Event::Text { node, text }
        }
        Step::Back { .. } => Event::Back,
        Step::Clock { arg, .. } if arg == "data" => return settle(client),
        Step::Clock { arg, .. } if arg == "settle" => return clock_settle(client),
        Step::Clock { arg, .. } if arg.starts_with("until ") => {
            return clock_until(client, arg);
        }
        Step::Clock { arg, .. } if arg == "held" || arg.starts_with("held ") => {
            return Err("the hostless test cannot wait for held requests with `clock held`".into());
        }
        Step::Clock { arg, .. } if !arg.starts_with('+') => {
            return Err(format!("the hostless test cannot seek to `clock {arg}`. Advance by an interval with `clock +N`."));
        }
        Step::Clock { arg, .. } => {
            let (ms, real) =
                interval(arg).ok_or("the test needs a finite nonnegative clock advance")?;
            if real {
                pass_real(client, ms)?;
            } else {
                advance(client, TestClock::Advance(ms))?;
            }
            return settle(client);
        }
        Step::BeforeData { .. } => return Ok(()),
        _ => return Err(format!("the hostless test cannot run {}", step.kind())),
    };
    let answer = call(client, Op::Input(event))?;
    match (step, answer) {
        (Step::TapRefusal { .. } | Step::TypeRefusal { .. }, verdict) => {
            let kind = if matches!(step, Step::TapRefusal { .. }) { "Tap" } else { "Type" };
            match verdict {
                Answer::Verdict(Verdict::CommitRefused | Verdict::Dropped) => settle(client),
                Answer::Verdict(Verdict::Accepted) => Err(format!(
                    "the Contract test expected {kind} to be refused, but it was accepted"
                )),
                other => Err(format!("the Contract test expected {kind} to be refused, got {other:?}")),
            }
        }
        (_, Answer::Verdict(Verdict::Accepted)) => settle(client),
        (Step::Key { target, .. }, Answer::Verdict(Verdict::Dropped)) => Err(format!(
            "Enter was refused for {target:?}. Use a visible, enabled input with a submit handler and no keydown handler."
        )),
        (Step::Pick { target, .. }, Answer::Verdict(Verdict::Dropped)) => Err(format!(
            "pick {target:?} needs a visible, enabled file input"
        )),
        (Step::Pick { target, paths, .. }, Answer::Verdict(Verdict::AppRefused)) if paths.len() > 1 =>
            Err(format!("picking several files on {target:?} requires multiple=true")),
        _ => Err(format!("the Contract test's {} was refused", step.kind())),
    }
}

fn advance(client: &Client, mut step: TestClock) -> Result<(), String> {
    loop {
        let Answer::TestClock(result) = call(client, Op::TestClock(step))? else {
            return Err("the session did not answer the clock advance".into());
        };
        let Some(next) = result? else { return Ok(()) };
        settle(client)?;
        step = next;
    }
}

fn clock_settle(client: &Client) -> Result<(), String> {
    let mut rounds = 0;
    loop {
        settle(client)?;
        let Answer::TestDeadline(next) = call(client, Op::TestDeadline)? else {
            return Err("the session did not return its next deadline".into());
        };
        let Some(next) = next?.filter(|d| d.at_ms <= d.now_ms + 1.) else {
            return Ok(());
        };
        if rounds == 16 {
            return Err(format!(
                "After {rounds} rounds of `clock settle`, work is still due within 1 ms. Use `clock +N` to advance explicitly."
            ));
        }
        let by_ms = (next.at_ms - next.now_ms).max(0.);
        advance(client, TestClock::Advance(by_ms))?;
        rounds += 1;
    }
}

/// The parser writes the scalar as JSON. It can itself contain ` == ` or ` within `.
fn clock_until(client: &Client, arg: &str) -> Result<(), String> {
    use crate::api::{TestValue, Until};

    let (path, rest) = arg
        .strip_prefix("until state ")
        .and_then(|s| s.split_once(" == "))
        .ok_or("`clock until` takes `state <path> == <literal> within <ms>`")?;
    let (literal, bound) = rest
        .rsplit_once(" within ")
        .ok_or("missing `within <ms>`")?;
    let within_ms = bound
        .parse::<u64>()
        .ok()
        .filter(|ms| (1..=3_600_000).contains(ms))
        .ok_or("`within` takes positive whole milliseconds up to an hour")?;
    let expected = match serde_json::from_str(literal) {
        Ok(serde_json::Value::Null) => TestValue::None,
        Ok(serde_json::Value::Bool(b)) => TestValue::Bool(b),
        Ok(serde_json::Value::String(s)) => TestValue::Text(s),
        Ok(serde_json::Value::Number(n)) => {
            TestValue::Number(n.as_f64().ok_or("expected a finite number")?)
        }
        _ => return Err("`clock until state` needs a scalar literal".into()),
    };

    // The session checks on admission, on committed turns and at the wall-clock bound.
    // Posting a clock event here would fire app timers while the test waits.
    let until = Until::TestState {
        path: path.into(),
        expected,
    };
    let wait = Op::Wait {
        until,
        within_ms,
        host: None,
    };
    match call(client, wait) {
        Ok(Answer::Held(_)) => Ok(()),
        Ok(_) => Err("the session did not answer the state wait".into()),
        Err(why) => Err(format!("clock {arg}: {why}")),
    }
}

/// The interval of a `clock +N` or `clock +N real` argument, spelled as the parser writes
/// it, and whether real time passes with it.
fn interval(arg: &str) -> Option<(f64, bool)> {
    let number = arg.strip_prefix('+')?;
    let (number, real) = (number.strip_suffix(" real")).map_or((number, false), |n| (n, true));
    let ms = number.parse::<f64>().ok()?;
    // The leading `+` is the only sign: `parse` alone would take a second.
    (!number.starts_with(['+', '-']) && ms.is_finite() && ms >= 0.).then_some((ms, real))
}

/// How far the clock moves at a time while real time passes with it.
const REAL_SLICE_MS: f64 = 50.;

/// `clock +N real`: `ms` of real time pass with the clock moving beside it, so a timer fires
/// about when a wall clock would fire it and work on real time, such as an app module's
/// reply, lands during the rest of the wait. The clock moves by the same slices on every
/// machine, which sum to `ms`, so the journal replays as `clock +N` steps; only the wait
/// before each slice depends on the machine.
fn pass_real(client: &Client, ms: f64) -> Result<(), String> {
    let longest = crate::api::LONGEST_WAIT_MS;
    if ms > longest as f64 {
        return Err(format!(
            "the test's real wait of {ms} ms is over {longest} ms"
        ));
    }
    let started = std::time::Instant::now();
    let mut passed = 0.;
    loop {
        let slice = REAL_SLICE_MS.min(ms - passed);
        let due = (passed + slice) / 1000. - started.elapsed().as_secs_f64();
        // A slice already due has no wait, and a negative interval is no duration.
        if let Ok(wait) = std::time::Duration::try_from_secs_f64(due) {
            std::thread::sleep(wait);
        }
        advance(client, TestClock::RealSlice(slice))?;
        passed += slice;
        if passed >= ms {
            return Ok(());
        }
    }
}

pub fn settle(client: &Client) -> Result<(), String> {
    loop {
        let Answer::Calls(calls) = call(client, Op::Calls)? else {
            return Err("the session did not list its calls".into());
        };
        let Some(call) = calls.iter().find(|c| c.settled == "outstanding") else {
            return Ok(());
        };
        client
            .call(Op::Wait {
                until: crate::api::Until::Settled(call.ticket),
                within_ms: 30_000,
                host: None,
            })
            .map_err(|refusal| refusal.message)?;
    }
}

#[cfg(test)]
#[path = "test_driver_tests.rs"]
mod tests;
