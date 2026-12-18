//! The session's carrier (LLP 1172.005 E20) starts on the first call and restarts on the
//! first call after the session hears its end. Replies go back through the delivery door.
use exact_engine_api::{Call, CallFailure, CallFailureKind, CapabilityInfo, Reply, Ticket};
use exact_engine_carrier::{Answered, Asked, Carrier, Heard};
use exact_session_host::HostWake;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// What starts an app's carrier: given the app's directory, a command for each start, or why
/// none can start (no data crate, or one that does not build). Called once per session, and
/// only for an app whose plan has an app source; building is long work, done then.
pub type Carrying = Arc<dyn Fn(&Path) -> Result<Starts, String> + Send + Sync>;
/// A fresh command for each start of a carrier.
pub type Starts = Box<dyn Fn() -> Command + Send>;

/// The carrier `exact-session` runs: the app's data crate, built by
/// [`exact_engine_carrier::built`].
pub fn built() -> Carrying {
    Arc::new(|app| {
        let exe = exact_engine_carrier::built(app)?;
        Ok(Box::new(move || Command::new(&exe)))
    })
}

/// The app-source carriers a session host links. A host that serves only ordinary
/// plans can link a module factory without the collection engine that uses one.
pub struct AppCarriers {
    pub(crate) process: Carrying,
    pub(crate) build: Option<crate::cli::AppBuilder>,
    pub(crate) select_startup: fn(&Path) -> Result<AppStartup, String>,
    pub(crate) origin: Option<crate::origin::ProcessLink>,
    pub(crate) prepare_collection: Option<crate::origin::PrepareLink>,
    pub(crate) module: Option<ModuleFactory>,
    collection: Option<crate::origin::ModuleLink>,
}

pub(crate) type AppStartup =
    fn(crate::Begun, crate::Ready, Option<crate::Verifier>, AppCarriers, crate::startup::AppPlan);

impl From<Carrying> for AppCarriers {
    fn from(process: Carrying) -> Self {
        Self {
            process,
            build: None,
            select_startup: |_| Ok(crate::startup::start_process_app),
            origin: Some(crate::origin::start),
            prepare_collection: Some(crate::origin::PreparedCollection::compile_in),
            module: None,
            collection: None,
        }
    }
}

impl<F> From<Arc<F>> for AppCarriers
where
    F: Fn(&Path) -> Result<Starts, String> + Send + Sync + 'static,
{
    fn from(process: Arc<F>) -> Self {
        let process: Carrying = process;
        Self::from(process)
    }
}

impl AppCarriers {
    /// Let a CLI session build imported scripts and fixed Rust queries.
    pub fn with_builder(process: Carrying, build: crate::cli::AppBuilder) -> Self {
        Self {
            build: Some(build),
            ..Self::from(process)
        }
    }

    /// A process carrier for a Rust data crate and a module factory for app.ts.
    pub fn with_module<F, M>(process: Carrying, module: F) -> Self
    where
        F: FnOnce(&Path, Vec<u8>, ModuleNotice) -> Result<M, String> + Send + 'static,
        M: FnMut(Asked) + Send + 'static,
    {
        let module = Box::new(move |app: &Path, plan, hear| {
            module(app, plan, hear).map(|ask| Box::new(ask) as ModuleAsk)
        });
        Self {
            process,
            build: None,
            select_startup,
            origin: None,
            prepare_collection: None,
            module: Some(module),
            collection: None,
        }
    }

    /// Link the writer-backed engine for a development host serving collection plans.
    pub fn with_collection_module(mut self) -> Self {
        self.origin = Some(crate::origin::start);
        self.prepare_collection = Some(crate::origin::PreparedCollection::compile_in);
        self.collection = Some(crate::origin::start_module);
        self
    }
}

pub(crate) type ModuleFactory =
    Box<dyn FnOnce(&Path, Vec<u8>, ModuleNotice) -> Result<ModuleAsk, String> + Send>;
type ModuleAsk = Box<dyn FnMut(Asked) + Send>;

/// Development observation of successful starts by a session's carrier launcher.
#[derive(Clone, Default)]
pub struct CarrierStarts {
    #[cfg(debug_assertions)]
    count: Option<Arc<std::sync::atomic::AtomicUsize>>,
}

#[cfg(debug_assertions)]
impl CarrierStarts {
    pub fn counting() -> Self {
        Self {
            count: Some(Arc::default()),
        }
    }

    pub fn count(&self) -> usize {
        self.count
            .as_ref()
            .expect("observe starts with CarrierStarts::counting")
            .load(std::sync::atomic::Ordering::Relaxed)
    }
}

pub(crate) type Delivery<C> = (C, Reply);
type ModuleNotice = Arc<dyn Fn(Heard) + Send + Sync>;

enum Running {
    Process(Carrier),
    Module(ModuleAsk),
}

#[inline(never)]
fn post(running: &mut Running, asked: Asked) {
    match running {
        Running::Process(process) => drop(process.ask(&asked)),
        Running::Module(ask) => ask(asked),
    }
}

pub(crate) struct Carried<C> {
    starts: Result<Starts, String>,
    running: Option<Running>,
    #[cfg(debug_assertions)]
    starts_seen: CarrierStarts,
    generation: u64,
    sent: BTreeMap<u64, (C, String)>,
    write_failure: Option<String>,
    inbox: Arc<Inbox>,
    #[cfg(test)]
    work: tests::Work,
}

pub(crate) fn failed(source: &str, why: &str) -> Reply {
    let kind = CallFailureKind::Unavailable;
    let message = format!("{source}: {why}");
    Reply::Called(Err(CallFailure::new(kind, message)))
}

impl<C> Carried<C> {
    pub fn new(starts: Result<Starts, String>, starts_seen: CarrierStarts) -> Self {
        #[cfg(not(debug_assertions))]
        let _ = starts_seen;
        Self {
            starts,
            running: None,
            #[cfg(debug_assertions)]
            starts_seen,
            generation: 0,
            sent: BTreeMap::new(),
            write_failure: None,
            inbox: Arc::default(),
            #[cfg(test)]
            work: tests::Work::default(),
        }
    }

    pub fn ask(
        &mut self,
        key: u64,
        capability: C,
        source: String,
        args: Vec<u8>,
    ) -> Vec<Delivery<C>> {
        #[cfg(test)]
        self.work.lookup(&self.sent);
        if self.sent.contains_key(&key) {
            return vec![];
        }
        if let Err(why) = self.started() {
            return vec![(capability, failed(&source, &why))];
        }
        self.sent.insert(key, (capability, source.clone()));
        self.inbox.lock().slots.insert(key, None);
        #[cfg(test)]
        self.work.change_and_send();
        let asked = Asked { key, source, args };
        post(self.running.as_mut().expect("started"), asked);
        vec![]
    }

    fn heard(&mut self, heard: Heard) -> Vec<Delivery<C>> {
        let Some(running) = self.running.as_mut() else {
            return vec![];
        };
        match heard {
            Heard::Answered(a) => self
                .remove(a.key)
                .map_or_else(Vec::new, |(capability, _)| vec![(capability, a.reply)]),
            Heard::WriteFailed(why) => {
                self.write_failure = Some(why);
                if let Running::Process(process) = running {
                    process.interrupt();
                }
                vec![]
            }
            Heard::Ended(why) => {
                let why = self.write_failure.take().unwrap_or(why);
                self.ended(why)
            }
        }
    }

    fn remove(&mut self, key: u64) -> Option<(C, String)> {
        #[cfg(test)]
        self.work.remove();
        self.sent.remove(&key)
    }

    fn started(&mut self) -> Result<(), String> {
        if self.running.is_some() {
            return Ok(());
        }
        let starts = self.starts.as_ref().map_err(String::clone)?;
        self.generation += 1;
        let generation = self.generation;
        self.inbox.lock().reset(generation);
        let inbox = self.inbox.clone();
        self.running = Some(Running::Process(Carrier::start(starts(), move |heard| {
            inbox.put(generation, heard);
        })?));
        #[cfg(debug_assertions)]
        if let Some(count) = &self.starts_seen.count {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        #[cfg(test)]
        self.work.start();
        Ok(())
    }

    fn ended(&mut self, why: String) -> Vec<Delivery<C>> {
        self.inbox.lock().reset(0);
        let why = match self.running.take() {
            Some(Running::Process(process)) => {
                let status = process.end();
                format!("the carrier ended ({why}; {status}); the next call starts another")
            }
            _ => why,
        };
        #[cfg(test)]
        self.work.visit(self.sent.len());
        std::mem::take(&mut self.sent)
            .into_values()
            .map(|(capability, source)| (capability, failed(&source, &why)))
            .collect()
    }
    pub fn set_wake(&self, tell: Option<HostWake>) {
        let mut wake = self.inbox.lock();
        wake.armed = false;
        wake.posted = false;
        wake.tell = tell;
    }

    pub fn begin_pump(&self, notified: bool) {
        let mut wake = self.inbox.lock();
        wake.armed = false;
        if notified {
            wake.posted = false;
        }
    }

    pub fn arm(&self, ready: bool) {
        let tell = {
            let mut wake = self.inbox.lock();
            wake.armed = true;
            wake.post(ready)
        };
        if let Some(tell) = tell {
            tell();
        }
    }

    pub fn receive(&mut self, within: Duration) -> Vec<Delivery<C>> {
        let started = Instant::now();
        while let Some(notice) = self.inbox.next(within.saturating_sub(started.elapsed())) {
            let replies = self.heard(notice);
            if !replies.is_empty() || started.elapsed() >= within {
                return replies;
            }
        }
        vec![]
    }
}

#[derive(Default)]
struct Inbox {
    wake: Mutex<Wake>,
    available: Condvar,
}

#[derive(Default)]
struct Wake {
    tell: Option<HostWake>,
    generation: u64,
    serial: u64,
    slots: BTreeMap<Ticket, Option<u64>>,
    notices: BTreeMap<u64, Heard>,
    ended: bool,
    armed: bool,
    posted: bool,
    #[cfg(test)]
    admit_unmatched: bool,
}

impl Wake {
    fn reset(&mut self, generation: u64) {
        self.generation = generation;
        self.serial = 0;
        self.ended = false;
        self.slots.clear();
        self.notices.clear();
    }

    fn post(&mut self, ready: bool) -> Option<HostWake> {
        if self.armed && !self.posted && (ready || !self.notices.is_empty()) {
            let tell = self.tell.clone()?;
            self.posted = true;
            return Some(tell);
        }
        None
    }

    fn admit(&mut self, heard: &Heard) -> bool {
        match heard {
            Heard::Answered(answer) => {
                #[cfg(test)]
                if self.admit_unmatched {
                    return true;
                }
                let Some(slot @ None) = self.slots.get_mut(&answer.key) else {
                    return false;
                };
                *slot = Some(self.serial);
            }
            Heard::Ended(_) => self.ended = true,
            Heard::WriteFailed(_) => {}
        }
        true
    }
}

impl Inbox {
    fn lock(&self) -> std::sync::MutexGuard<'_, Wake> {
        self.wake.lock().expect("carrier wake")
    }

    fn put(&self, generation: u64, heard: Heard) {
        let tell = {
            let mut wake = self.lock();
            if generation != wake.generation || wake.ended || !wake.admit(&heard) {
                return;
            }
            let serial = wake.serial;
            wake.serial += 1;
            wake.notices.insert(serial, heard);
            self.available.notify_one();
            wake.post(false)
        };
        if let Some(tell) = tell {
            tell();
        }
    }

    fn next(&self, within: Duration) -> Option<Heard> {
        let mut wake = self.lock();
        if !within.is_zero() && wake.notices.is_empty() {
            wake = self
                .available
                .wait_timeout_while(wake, within, |wake| wake.notices.is_empty())
                .expect("carrier wake")
                .0;
        }
        let (_, heard) = wake.notices.pop_first()?;
        if let Heard::Answered(answer) = &heard {
            wake.slots.remove(&answer.key);
        }
        Some(heard)
    }

    fn cancel(&self, key: Ticket) {
        let mut wake = self.lock();
        if let Some(Some(serial)) = wake.slots.remove(&key) {
            wake.notices.remove(&serial);
        }
    }
}

/// A resident host's carrier channel. Each call uses its engine ticket within one open
/// generation. Replies retain their own capability and enter only through the host's door.
pub struct CarrierChannel {
    carried: Carried<CapabilityInfo>,
    owned: bool,
}

impl CarrierChannel {
    /// The starter runs on the first ask and on the first ask after observed process loss.
    pub fn new(starts: Starts) -> Self {
        Self::with_starts(starts, CarrierStarts::default())
    }

    /// Prepare a channel whose launcher reports starts to the owning session.
    pub fn with_starts(starts: Starts, starts_seen: CarrierStarts) -> Self {
        Self {
            carried: Carried::new(Ok(starts), starts_seen),
            owned: false,
        }
    }

    /// A mailbox that can wake the owner when a notice arrives outside a record.
    pub fn waking(starts: Starts, starts_seen: CarrierStarts) -> Self {
        Self::with_starts(starts, starts_seen)
    }

    pub fn set_wake(&mut self, tell: Option<HostWake>) {
        self.carried.set_wake(tell);
        self.owned = true;
    }

    pub fn session_owned(&self) -> bool {
        self.owned
    }

    /// A record waits on the mailbox itself. An owner notice also consumes its posted signal.
    pub fn begin_pump(&mut self, notified: bool) {
        self.carried.begin_pump(notified);
    }

    /// Rearm after leaving the pump. The lock covers the race with a notice sent just
    /// before the pump ended. Ready replies already in the owner may also need a turn.
    pub fn arm(&mut self, ready: bool) {
        self.carried.arm(ready);
    }

    /// Send one typed call and return any immediate failures for separate delivery.
    pub fn ask(&mut self, call: Call<CapabilityInfo>) -> Vec<(CapabilityInfo, Reply)> {
        self.carried.ask(
            call.capability.ticket,
            call.capability,
            call.source,
            call.args,
        )
    }

    /// Forget a cancelled ticket and discard any queued answer for it.
    pub fn cancel(&mut self, ticket: Ticket) {
        self.carried.inbox.cancel(ticket);
        self.carried.remove(ticket);
    }

    /// Whether a call is waiting for the carrier to answer it.
    pub fn is_pending(&self) -> bool {
        !self.carried.sent.is_empty()
    }

    /// Wait up to `within` for typed replies or the process's failures. Each notice
    /// examines only its own ticket, except process loss, which fails each pending ticket once.
    pub fn receive(&mut self, within: Duration) -> Vec<(CapabilityInfo, Reply)> {
        self.carried.receive(within)
    }

    /// Retire the carrier and discard pending work. The next start advances the generation.
    pub fn retire(&mut self) {
        self.carried.inbox.lock().reset(0);
        self.carried.running = None;
        self.carried.write_failure = None;
        #[cfg(test)]
        self.carried.work.visit(self.carried.sent.len());
        self.carried.sent.clear();
    }

    /// Open a hostless session with a caller-provided TypeScript carrier.
    /// With no app.ts the process launcher opens the app.
    pub fn start_app_with<F, M>(
        dir: &Path,
        app: &Path,
        hosts: crate::Hosts,
        module: F,
    ) -> Result<crate::Started, String>
    where
        F: FnOnce(&Path, Vec<u8>, ModuleNotice) -> Result<M, String> + Send + 'static,
        M: FnMut(Asked) + Send + 'static,
    {
        let carriers = AppCarriers::with_module(built(), module).with_collection_module();
        crate::start_app_verifying(dir, app, hosts, carriers, None)
    }
}

pub(super) const COLLECTION_LINK: &str =
    "An origin collection requires the collection host. Open it with the collection host entry point.";

fn select_startup(app: &Path) -> Result<AppStartup, String> {
    let exists = |name| {
        app.join(name)
            .try_exists()
            .map_err(|why| format!("{name}: {why}"))
    };
    if !exists("app.ts")? {
        return Ok(crate::startup::start_process_app);
    }
    if exists("data/Cargo.toml")? {
        return Err(
            "Both app.ts and data/Cargo.toml exist. Keep one app source implementation.".into(),
        );
    }
    Ok(start_module)
}

fn start_module(
    mut begun: crate::Begun,
    ready: crate::Ready,
    verifier: Option<crate::Verifier>,
    mut carriers: AppCarriers,
    plan: crate::startup::AppPlan,
) {
    use crate::startup::AppPlan;
    use exact_core_engine::{Compiled, CoreEngine};

    begun.verifier = verifier;
    let app = begun.app.clone().expect("app session");
    let start = || -> Result<(), String> {
        let module = carriers
            .module
            .take()
            .ok_or("Register an app.ts module carrier.")?;
        match plan {
            AppPlan::Ordinary(plan, map) => {
                let compiled = Compiled::mapped(plan, &map, app.clone())?;
                drop(map);
                begun.prepare_dir()?;
                let session = crate::identity(&app);
                let engine = CoreEngine::compiled(&compiled, session)?;
                if exact_core_plan::has_app_sources(compiled.plan()) {
                    let carried = module_carrier(&app, compiled.plan().encode(), module)?;
                    arm_session(&carried, begun.tell.clone());
                    let _ = ready.send(Ok(()));
                    begun.run(
                        engine,
                        Box::new(move || crate::calling(&app)),
                        Some(carried),
                    );
                } else {
                    let _ = ready.send(Ok(()));
                    begun.run(engine, Box::new(move || crate::core_engine(&app)), None);
                }
            }
            AppPlan::Collection(prepared) => {
                carriers.collection.ok_or(COLLECTION_LINK)?(begun, &ready, &app, prepared, module)?;
            }
        }
        Ok(())
    };
    if let Err(why) = start() {
        let _ = ready.send(Err(why));
    }
}

pub(crate) fn module_carrier(
    app: &Path,
    plan: Vec<u8>,
    module: ModuleFactory,
) -> Result<Hostless, String> {
    let (mut carried, hear) = module_inbox();
    carried.running = Some(Running::Module(module(app, plan, hear)?));
    Ok(carried)
}

fn module_inbox() -> (Hostless, ModuleNotice) {
    let carried = Hostless::new(
        Err("The module closed. Reopen the session.".into()),
        CarrierStarts::default(),
    );
    let inbox = carried.inbox.clone();
    (carried, Arc::new(move |heard| inbox.put(0, heard)))
}

pub(crate) fn arm_session(carrier: &Hostless, tell: std::sync::mpsc::Sender<crate::Msg>) {
    carrier.set_wake(Some(Arc::new(move || {
        let _ = tell.send(crate::Msg::Carried);
    })));
    carrier.arm(false);
}

#[derive(Clone)]
pub(super) enum Module {
    Process,
    TypeScript(Vec<u8>),
    Fixed(Arc<crate::cli::RustAnswers>),
}

fn compile_module(
    app: &Path,
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    build: Option<crate::cli::AppBuilder>,
) -> Result<Module, String> {
    use exact_js_ibex_compile::{compile_app_entry, AppEntry};

    if let Some(build) = build {
        if let Some(answers) = (build.rust)(app, plan)? {
            return Ok(Module::Fixed(Arc::new(answers)));
        }
    }
    if !app.join("app.ts").is_file() || app.join("data/Cargo.toml").is_file() {
        return Ok(Module::Process);
    }
    let source =
        std::fs::read_to_string(app.join("app.ts")).map_err(|e| format!("read app.ts: {e}"))?;
    let bytes = match compile_app_entry(&source).map_err(|e| format!("compile app.ts: {e}"))? {
        AppEntry::Standalone(bytes) => bytes,
        AppEntry::NeedsBundle(import) => {
            let build = build.ok_or_else(|| format!("compile app.ts importing {import:?}: run exact test with the TypeScript build tools"))?;
            let declarations = map
                .publication_declarations(plan, true, false)?
                .ok_or("missing TypeScript declarations for app.ts")?;
            let expected =
                exact_core_plan::app_sources(declarations.widget_sources.as_ref().unwrap_or(plan));
            (build.typescript)(app, &declarations.text, &expected)
                .map_err(|e| format!("compile app.ts importing {import:?}: {e}"))?
        }
    };
    Ok(Module::TypeScript(bytes))
}

pub type ModuleWorker = Box<dyn Fn(String, Vec<u8>) -> Reply + Send>;

impl crate::startup::SuiteBuild {
    /// Share the build or its diagnostic across cases, with fresh script globals per engine.
    pub(super) fn worker(
        &self,
        app: &Path,
        plan: &exact_plan::Plan,
        map: &contract::SourceMap,
    ) -> Result<Option<ModuleWorker>, String> {
        let compile = || compile_module(app, plan, map, self.bundle);
        let module = match &self.cache {
            Some(cell) => cell.get_or_init(compile).clone()?,
            None => compile()?,
        };
        Ok(match module {
            Module::Process => None,
            Module::Fixed(answers) => Some(Box::new(move |source, args| {
                let key = (source, args);
                match answers.get(&key) {
                    Some(bytes) => Reply::Called(Ok(bytes.clone())),
                    None => failed(&key.0, "Missing Rust answer for these arguments"),
                }
            })),
            Module::TypeScript(bytes) => {
                let worker = exact_js_ibex::IbexCarrierWorker::start(
                    plan.encode(),
                    bytes,
                    exact_js_api::EngineConfig::default(),
                    "exact-test-ibex",
                )?;
                Some(Box::new(move |source, args| worker.call(source, args)))
            }
        })
    }
}

pub(super) fn inline_carrier(
    worker: ModuleWorker,
    tell: std::sync::mpsc::Sender<crate::Msg>,
) -> Hostless {
    let (mut carried, hear) = module_inbox();
    let ask = move |Asked { key, source, args }| {
        let reply = worker(source, args);
        hear(Heard::Answered(Answered { key, reply }));
    };
    carried.running = Some(Running::Module(Box::new(ask)));
    arm_session(&carried, tell);
    carried
}

pub(crate) type Hostless = Carried<(u64, Ticket)>;

#[cfg(test)]
#[path = "carried_tests.rs"]
mod tests;
