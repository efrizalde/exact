//! The development session on an app whose plan has one origin collection (LLP 1172.026.006
//! §9). The partition's writer runs on its own thread, `exact.partition`, over the data
//! directory the session's caller gives, else `<app>/.exact/data`; the engine is
//! `Collecting` at the writer's epoch. The session's one thread posts what each turn
//! releases and, at each wake, delivers every answer the writer queued.
//!
//! An app is an origin app when its ordinary compile refuses it only for want of the
//! collection port (`lower-collection-port`) and the session's compile, which carries the
//! port, returns a collection plan. A served collection's app runs the same way: its
//! catalog names the source, the engine asks it when the app opens, and the writer
//! commits each reply's rows; the request still out when the session ends is cancelled.
//!
//! Limits of this slice:
//! - The end waits ten seconds. An edit taken and not saved by its end (unanswered,
//!   unconfirmed, refused while it ran, or refused before it with its rollback still owed
//!   when it began) is counted in the close's `Unsaved` answer.
//! - The count can over-state: an edit the writer had taken and not answered by the end
//!   may still be finished by the writer's join, and saved. So may one whose commit stood
//!   when a store failure after it made the writer answer `Reconcile`, and one whose commit
//!   report was queued after the end's last receive timed out and before it counted. An
//!   edit refused before the end whose row a later add's turn took off the screen is
//!   counted while its named status is still owed.
//! - The end waits for a window read it posted, which is not an edit, as for an edit: a
//!   read unanswered holds the close for the whole wait with nothing to count.
//! - The writer's join has no timeout: a store call that never returns withholds the
//!   close's reply past the end's wait.
//! - A draw that fails ends the process (`panic = "abort"`): a `Draws::Live` that can refuse is the runner's.
//! - The launch wait cannot end a store call that never returns.
//! - Each start leaks its catalog (a few hundred bytes), because `Start`'s schema is `'static`.

use super::*;
use exact_collection_api::Descriptor;
use exact_collection_door::{CollectionReply, CollectionWork, Collections};
use exact_engine_api::{
    Acknowledgement, Answered, Calls, CapabilityInfo, Question, Refusal, Revision, Ticket, Turn,
    Viewport, Work,
};
use exact_engine_origin::{Collecting, CollectionCapability, CollectionLinks, Draws, Origin};
use exact_engine_origin_development::{application_style_trace, compiled_with_application};
use exact_origin_start::{Launched, Progress, StartRefused, Started, Why};
use exact_partition_writer::{NotPosted, Posted, ProjectedOrigin, Worker};
use exact_plan::collection::CollectionPlan;
use exact_store_api::Refusal as ByteRefusal;
use exact_store_file_host::{collection_partition, NativeDirectory};

pub(crate) mod observed;

/// What a remake of an origin session, and every journal replay on one, answers.
pub(crate) const NO_REMAKE: &str =
    "an app with an origin collection does not reload in place yet; restart the session";

/// How long the start waits for each of the writer's reports: a bound that only ends a
/// hung start.
const LAUNCH: Duration = Duration::from_secs(120);

/// How long the session's end waits for the writer to answer what was posted.
pub(crate) const END: Duration = Duration::from_secs(10);

/// Where an origin session's work goes: the partition's writer, or a test's wrapper of it.
pub(crate) trait Door {
    fn post(
        &self,
        work: Posted<CollectionCapability>,
    ) -> Result<(), Box<NotPosted<CollectionCapability>>>;
    fn pumped(&self);
    /// The writer's orderly close, after the end: its store closes on its own thread, so
    /// the next launch does no recovery ([`Worker::close`]).
    fn close(&self) -> Result<usize, exact_partition_writer::Refused>;
    /// Optional observation on the owning thread after the writer and its follow-ups drain.
    #[inline(always)]
    fn observe_end(&self, _read: impl FnOnce() -> Result<usize, String>) {}
    /// The writer's answers, and the session's wake for them, for a check's door that
    /// answers a post itself.
    #[cfg(test)]
    fn answers(
        &self,
        _: mpsc::Sender<exact_partition_writer::Report<CollectionCapability>>,
        _: Box<dyn Fn() + Send>,
    ) {
    }
    /// How long the session's end waits: [`END`], or a check's shorter wait.
    #[cfg(test)]
    fn wait(&self) -> Duration {
        END
    }
    /// The partition's catalog for `plan` under `app_id`: the engine's one builder. A
    /// test's door may build another as a seed.
    fn schema(plan: &CollectionPlan, app_id: &str) -> Result<Descriptor<'static>, String>
    where
        Self: Sized,
    {
        exact_engine_origin::descriptor(plan, app_id)
    }
}

impl Door for Worker<CollectionCapability> {
    fn post(
        &self,
        work: Posted<CollectionCapability>,
    ) -> Result<(), Box<NotPosted<CollectionCapability>>> {
        Worker::post(self, work).map_err(Box::new)
    }
    fn pumped(&self) {
        Worker::pumped(self)
    }
    fn close(&self) -> Result<usize, exact_partition_writer::Refused> {
        Worker::close(self)
    }
}

/// The session's door as the start's.
pub(crate) struct Posts<D>(D);

impl<D: Door> exact_origin_start::Door<CollectionCapability> for Posts<D> {
    fn post(
        &self,
        work: Posted<CollectionCapability>,
    ) -> Result<(), Box<NotPosted<CollectionCapability>>> {
        Door::post(&self.0, work)
    }
    fn pumped(&self) {
        Door::pumped(&self.0)
    }
    fn close(&self) -> Result<usize, exact_partition_writer::Refused> {
        Door::close(&self.0)
    }
}

impl<D: exact_origin_start::AsyncClose> exact_origin_start::AsyncClose for Posts<D> {
    fn detach_on_drop(&mut self) {
        self.0.detach_on_drop();
    }

    fn worker_ended(&self) -> bool {
        self.0.worker_ended()
    }

    fn begin_close(
        &mut self,
        closed: impl FnOnce(Result<usize, exact_partition_writer::Refused>) + Send + 'static,
    ) {
        self.0.begin_close(closed);
    }
}

/// The origin engine as the start drives it; it reads as the engine itself.
pub(crate) struct Opened(Collecting);

impl std::ops::Deref for Opened {
    type Target = Collecting;
    fn deref(&self) -> &Collecting {
        &self.0
    }
}

impl std::ops::DerefMut for Opened {
    fn deref_mut(&mut self) -> &mut Collecting {
        &mut self.0
    }
}

impl exact_origin_start::Collection for Opened {
    type Capability = CollectionCapability;
    fn opening(&mut self) -> Option<CollectionWork<CollectionCapability>> {
        self.0.opening()
    }
    fn take_collection_work(&mut self) -> Vec<CollectionWork<CollectionCapability>> {
        Collections::take_collection_work(&mut self.0)
    }
    fn deliver_collection(
        &mut self,
        capability: &CollectionCapability,
        reply: CollectionReply,
    ) -> Verdict {
        Collections::deliver_collection(&mut self.0, capability, reply)
    }
    fn close_served(&mut self) {
        self.0.close_served()
    }
    fn unsaved(&self) -> usize {
        self.0.unsaved()
    }
    fn unconfirmed(&self) -> usize {
        self.0.unconfirmed()
    }
    fn rollbacks_owed(&self) -> usize {
        self.0.rollbacks_owed()
    }
    fn unstored_replies(&self) -> usize {
        self.0.unstored_replies()
    }
    fn unshown_refusals(&self) -> usize {
        self.0.unshown_refusals()
    }
    /// The development session starts any admitted plan, a paged one on the paged writer.
    fn paged_worker<D, F>(
        launch: exact_partition_writer::Start<F>,
        reply: impl Fn(Report) -> Result<(), Report> + Send + Sync + 'static,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Option<Result<Worker<CollectionCapability>, exact_partition_writer::Refused>>
    where
        D: exact_store_api::StoreDirectory,
        F: FnOnce() -> D + Send + 'static,
    {
        Some(Worker::start_paged(launch, reply, wake))
    }
}

/// What the partition's worker reports to the session.
type Report = exact_partition_writer::Report<CollectionCapability>;

pub(super) struct PreparedCollection {
    compiled: contract::CompiledCollection,
    authored: bool,
    app_id: String,
    path: PathBuf,
    default_path: bool,
}

impl PreparedCollection {
    pub(super) fn compile(app: &Path, data: Option<PathBuf>) -> Result<Self, String> {
        Self::compile_in(app, data, CompileMode::Development)
    }

    pub(super) fn compile_in(
        app: &Path,
        data: Option<PathBuf>,
        mode: CompileMode,
    ) -> Result<Self, String> {
        let entry = app.join("app.contract");
        let compiled = match mode {
            CompileMode::Development | CompileMode::Authored => {
                contract::compile_path_collection_mapped(&entry).map_err(|why| why.to_string())?
            }
            CompileMode::Verification => {
                let ported = contract::PortCompiled::captured(
                    &entry,
                    contract_lower::CaptureSites::Verification,
                )
                .map_err(|why| why.to_string())?;
                let contract::PortCompiled::Collection(compiled) = ported else {
                    return Err("the app declares no origin collection; reopen it".into());
                };
                compiled
            }
        };
        let mut prepared = Self::validate(app, compiled, data)?;
        prepared.authored = matches!(mode, CompileMode::Authored);
        Ok(prepared)
    }

    pub(super) fn validate(
        app: &Path,
        compiled: contract::CompiledCollection,
        data: Option<PathBuf>,
    ) -> Result<Self, String> {
        let app_id = checked_app_id(app, &compiled)?.to_owned();
        let default_path = data.is_none();
        let path = data.unwrap_or_else(|| app.join(".exact/data"));
        let cannot_open = |reason: &str| {
            format!(
                "the collection `{}` cannot open {}: {reason}",
                compiled.plan.declaration().name,
                path.display()
            )
        };
        if !path.is_absolute() {
            let (name, path) = (compiled.plan.declaration().name.clone(), path.clone());
            let why = Why::Relative;
            return Err(rendered(app, &app_id, StartRefused { name, path, why }));
        }
        match path.metadata() {
            Ok(metadata) if metadata.is_file() => {
                return Err(cannot_open("the data path is a file. Provide a directory."));
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(cannot_open(
                    "the data path is not a directory. Provide a directory.",
                ));
            }
            Ok(_) => {}
            // A symbolic link to nothing, the path or a missing ancestor, would be followed
            // by the directory's creation.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if let Some(link) = dangling_link(&path).map_err(|e| cannot_open(&e))? {
                    return Err(cannot_open(&match link == path {
                        true => "the data path is a symbolic link to nothing".into(),
                        false => format!("{} is a symbolic link to nothing", link.display()),
                    }) + ". Provide a directory.");
                }
            }
            Err(error) => return Err(cannot_open(&error.to_string())),
        }
        Ok(Self {
            compiled,
            authored: false,
            app_id,
            path,
            default_path,
        })
    }

    fn has_app_sources(&self) -> bool {
        exact_core_plan::has_app_sources(self.compiled.plan.plan())
    }
}

/// The symbolic link to nothing among `path`, which does not resolve, and its ancestors up
/// to the first that exists. A trailing separator or `.` would have the lookup follow the
/// final link, so the path is read by its components, which drop both and keep `..`.
fn dangling_link(path: &Path) -> Result<Option<PathBuf>, String> {
    for at in path.components().collect::<PathBuf>().ancestors() {
        match at.symlink_metadata() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
            Ok(entry) if entry.is_symlink() && !at.exists() => return Ok(Some(at.into())),
            Ok(_) => return Ok(None),
        }
    }
    Ok(None)
}

pub(super) type PrepareLink =
    fn(&Path, Option<PathBuf>, CompileMode) -> Result<PreparedCollection, String>;

pub(super) type ProcessLink = fn(Begun, Ready, &Path, PreparedCollection, Carrying);

pub(super) fn start(
    begun: Begun,
    ready: Ready,
    app: &Path,
    prepared: PreparedCollection,
    process: Carrying,
) {
    let open = || {
        if prepared.has_app_sources() {
            let starts = process(app)?;
            let carrier = carried::Hostless::new(Ok(starts), CarrierStarts::default());
            start_carried(
                begun,
                &ready,
                app,
                prepared,
                carrier,
                std::convert::identity,
            )
        } else {
            start_declared(begun, &ready, app, prepared)
        }
    };
    if let Err(why) = open() {
        let _ = ready.send(Err(why));
    }
}

/// [`start`], the writer behind `door`.
#[cfg(test)]
pub(crate) fn start_with<D: Door>(
    begun: Begun,
    ready: Ready,
    app: &Path,
    data: Option<PathBuf>,
    door: impl FnOnce(Worker<CollectionCapability>) -> D,
) {
    match launch_in(
        &begun.inbox,
        begun.tell.clone(),
        app,
        data,
        begun.compile_mode,
        || begun.prepare_dir(),
        door,
    ) {
        Ok(engine) => {
            let _ = ready.send(Ok(()));
            begun.run(engine, Box::new(|| Err(NO_REMAKE.into())), None)
        }
        Err(why) => drop(ready.send(Err(why))),
    }
}

fn start_declared(
    begun: Begun,
    ready: &Ready,
    app: &Path,
    prepared: PreparedCollection,
) -> Result<(), String> {
    let engine = launch_prepared(
        &begun.inbox,
        begun.tell.clone(),
        app,
        prepared,
        || begun.prepare_dir(),
        std::convert::identity,
    )?;
    let _ = ready.send(Ok(()));
    begun.run(engine, Box::new(|| Err(NO_REMAKE.into())), None);
    Ok(())
}

/// The collection host's link when the app has a TypeScript implementation.
pub(super) type ModuleLink =
    fn(Begun, &Ready, &Path, PreparedCollection, carried::ModuleFactory) -> Result<(), String>;

pub(super) fn start_module(
    begun: Begun,
    ready: &Ready,
    app: &Path,
    prepared: PreparedCollection,
    module: carried::ModuleFactory,
) -> Result<(), String> {
    if !prepared.has_app_sources() {
        drop(module);
        return start_declared(begun, ready, app, prepared);
    }
    start_module_carried(begun, ready, app, prepared, module, std::convert::identity)
}

fn start_module_carried<D: Door>(
    begun: Begun,
    ready: &Ready,
    app: &Path,
    prepared: PreparedCollection,
    module: carried::ModuleFactory,
    door: impl FnOnce(Worker<CollectionCapability>) -> D,
) -> Result<(), String> {
    let carrier = carried::module_carrier(app, prepared.compiled.plan.plan().encode(), module)?;
    start_carried(begun, ready, app, prepared, carrier, door)
}

fn start_carried<D: Door>(
    begun: Begun,
    ready: &Ready,
    app: &Path,
    prepared: PreparedCollection,
    carrier: carried::Hostless,
    door: impl FnOnce(Worker<CollectionCapability>) -> D,
) -> Result<(), String> {
    let engine = launch_prepared(
        &begun.inbox,
        begun.tell.clone(),
        app,
        prepared,
        || begun.prepare_dir(),
        door,
    )?;
    // The writer's startup owns the inbox until it has opened the engine.
    carried::arm_session(&carrier, begun.tell.clone());
    let _ = ready.send(Ok(()));
    begun.run(engine, Box::new(|| Err(NO_REMAKE.into())), Some(carrier));
    Ok(())
}

/// The engine of an origin session: the started collection, which it dereferences to (the
/// engine, the door its work is posted to and the answers the writer queued), and the end's
/// wait. The engine drops first, then the door: a writer is dropped only together with the
/// engine whose capabilities it holds.
pub(crate) struct Collected<D: Door = Worker<CollectionCapability>> {
    started: Started<Opened, Posts<D>>,
    /// How long the end waits for the writer: [`END`]; a check's door may shorten it.
    wait: Duration,
}

impl<D: Door> std::ops::Deref for Collected<D> {
    type Target = Started<Opened, Posts<D>>;
    fn deref(&self) -> &Self::Target {
        &self.started
    }
}

impl<D: Door> std::ops::DerefMut for Collected<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.started
    }
}

/// Start the writer and wait, on the session's inbox, for its launch. The session's loop
/// runs only once it has an engine, and the start's caller waits for the launch's outcome,
/// so the launch is awaited here with a bound; nothing else reaches the inbox before the
/// start answers.
#[cfg(test)]
pub(crate) fn launch<D: Door>(
    inbox: &mpsc::Receiver<Msg>,
    tell: mpsc::Sender<Msg>,
    app: &Path,
    data: Option<PathBuf>,
    prepare_session: impl FnOnce() -> Result<(), String>,
    door: impl FnOnce(Worker<CollectionCapability>) -> D,
) -> Result<Collected<D>, String> {
    let mode = CompileMode::Development;
    launch_in(inbox, tell, app, data, mode, prepare_session, door)
}

#[cfg(test)]
fn launch_in<D: Door>(
    inbox: &mpsc::Receiver<Msg>,
    tell: mpsc::Sender<Msg>,
    app: &Path,
    data: Option<PathBuf>,
    mode: CompileMode,
    prepare_session: impl FnOnce() -> Result<(), String>,
    door: impl FnOnce(Worker<CollectionCapability>) -> D,
) -> Result<Collected<D>, String> {
    let prepared = PreparedCollection::compile_in(app, data, mode)?;
    launch_prepared(inbox, tell, app, prepared, prepare_session, door)
}

pub(super) fn collection_directory(app_id: &str, name: &str) -> impl FnOnce() -> NativeDirectory {
    let partition = collection_partition(app_id, name);
    move || NativeDirectory::new(partition, Default::default())
}

/// The identity the compile read. The authored manifest must still state it.
fn checked_app_id<'a>(
    app: &Path,
    compiled: &'a contract::CompiledCollection,
) -> Result<&'a str, String> {
    let name = &compiled.plan.declaration().name;
    let app_id = &compiled.plan.plan().app_id;
    match authored_id(app)? {
        Some(id) if id == *app_id => Ok(app_id),
        Some(id) if !app_id.is_empty() => {
            let generated = app.join(".shells/app.json");
            let read = match generated.is_file() {
                true => generated,
                false => app.join("app.json"),
            };
            Err(format!(
                "the collection `{name}` is kept under the app's id, and app.json states \
                 `{id}` where the compile read `{app_id}` from `{}`: make both state one id",
                read.display()
            ))
        }
        _ => Err(format!(
            "the collection `{name}` is kept under the app's id; state `id` in app.json"
        )),
    }
}

/// Pump the writer until it answers, then join it when the session is dropped.
pub(crate) fn launch_prepared<D: Door>(
    inbox: &mpsc::Receiver<Msg>,
    tell: mpsc::Sender<Msg>,
    app: &Path,
    prepared: PreparedCollection,
    prepare_session: impl FnOnce() -> Result<(), String>,
    door: impl FnOnce(Worker<CollectionCapability>) -> D,
) -> Result<Collected<D>, String> {
    let PreparedCollection {
        compiled,
        authored,
        app_id,
        path,
        default_path,
    } = prepared;
    let name = compiled.plan.declaration().name.clone();
    let cannot_open = |reason: &str| {
        format!(
            "the collection `{name}` cannot open {}: {reason}",
            path.display()
        )
    };
    let root = app.join(".exact");
    if default_path
        || crate::canonical_destination(&path)
            .is_ok_and(|path| crate::under_session_root(app, &path))
    {
        NativeDirectory::new(0, Default::default())
            .prepare_parent(&root.join(".gitignore"))
            .map_err(|error| cannot_open(&error.to_string()))?;
        crate::ignore_session_root(&root).map_err(|error| cannot_open(&error.to_string()))?;
    }
    prepare_session()?;
    #[cfg(test)]
    let told = tell.clone();
    let wake = move || {
        let _ = tell.send(Msg::Collected);
    };
    let envelope = compiled.envelope.clone();
    let identity = identity(app);
    let collection = CollectionLinks::for_admitted_plan(&compiled.plan);
    let open = move |launched: Launched, selection| {
        let origin = Origin {
            app_id: launched.app_id,
            epoch: launched.epoch,
            draws: Draws::Live(Box::new(draw)),
        };
        compiled_with_application(&compiled, identity, origin, selection, authored).map(Opened)
    };
    let refused = |why| rendered(app, &app_id, why);
    let directory = collection_directory(&app_id, &name);
    let order_entries = move |_: &exact_plan::collection::Declaration| {
        let writer = if collection.has_projected_order() {
            ProjectedOrigin::LINKS
        } else {
            None
        };
        exact_origin_start::ProductLinks { collection, writer }
    };
    // The development reader: a paged envelope keeps its paging in the plan.
    let starting = exact_origin_start::start_reading(
        exact_engine_origin::development_plan,
        order_entries,
        &envelope,
        path.clone(),
        directory,
        D::schema,
        LAUNCH,
        wake,
        open,
    );
    let mut starting = starting.map_err(refused)?.joining();
    let started = loop {
        let left = starting
            .deadline()
            .saturating_duration_since(Instant::now());
        match inbox.recv_timeout(left) {
            Ok(Msg::Collected) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(_) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(format!("the collection `{name}`'s writer did not launch"))
            }
        }
        starting = match starting.pump() {
            Progress::Waiting(starting) => starting,
            Progress::Ready(started) => break started,
            Progress::Refused(why) => return Err(refused(why)),
        };
    };
    let started = started.with_door(|writer| Posts(door(writer.into_worker())));
    let mut engine = Collected { started, wait: END };
    #[cfg(test)]
    {
        engine.wait = engine.door().0.wait();
        let wake = Box::new(move || drop(told.send(Msg::Collected)));
        engine.door().0.answers(engine.answers(), wake);
    }
    engine.post_released();
    Ok(engine)
}

/// The session's sentence for a refused start of the app at `app`, whose id is `app_id`,
/// with its remedy: the manifests that state the id are named here, not in the start.
pub(crate) fn rendered(app: &Path, app_id: &str, refused: StartRefused) -> String {
    let name = &refused.name;
    let path = refused.path.display();
    match refused.why {
        Why::Store(why) => {
            let reason = match why {
                why @ exact_partition_writer::Refused::Partition(
                    exact_collection_door::OriginRefusal::ProductLinks { .. },
                ) => return why.to_string(),
                exact_partition_writer::Refused::Store(ByteRefusal::DifferentStoreKind {
                    found,
                }) => format!(
                    "the directory holds {found}. This build keeps collections in Exact's store. \
                     Move or remove the directory to start with no development rows."
                ),
                exact_partition_writer::Refused::Store(ByteRefusal::DifferentPartition) => {
                    format!(
                        "its rows were written under another app id or collection name than \
                         `{app_id}` / `{name}`. To open them, restore the id and name they were \
                         written under. To start with no development rows, move the directory \
                         aside."
                    )
                }
                exact_partition_writer::Refused::Store(ByteRefusal::Busy) => "another session \
                     holds the directory open. End that session before opening it here."
                    .to_owned(),
                why => why.to_string(),
            };
            format!("the collection `{name}` cannot open {path}: {reason}")
        }
        Why::Catalog(why) | Why::Engine(why) | Why::Envelope(why) => why,
        Why::AccountDirectory => format!(
            "the collection `{name}` cannot open {path}: select a host with an account-capable directory"
        ),
        Why::AccountSource(source) => format!(
            "the collection `{name}` uses `{source}`. Declare `partition account keep-sealed` and select a host with account support."
        ),
        Why::NoAppId => {
            format!("the collection `{name}` is kept under the app's id; state `id` in app.json")
        }
        Why::Silent => format!("the collection `{name}`'s writer did not launch"),
        Why::AccountKey => refused.message(),
        Why::Relative => format!(
            "the collection `{name}` cannot open {path}: the path is not absolute; give an \
             absolute data directory"
        ),
        Why::Descriptor => format!(
            "the collection `{name}` was written by another declaration of its shape; \
             this build has no migration yet; its rows are in `{path}`: restore that \
             declaration, or move or delete them to start with none"
        ),
        Why::OtherApp { app: stored, name } => {
            // Each file that states the app's id: the authored one, and the generated one
            // the compile reads in its place when it is there.
            let generated = app.join(".shells/app.json");
            let mut files = format!("`{}`", app.join("app.json").display());
            if generated.is_file() {
                files += &format!(" and `{}`", generated.display());
            }
            format!(
                "the rows in `{path}` are the collection `{name}` of the app with id `{stored}`, \
                 and this app's id is `{app_id}`: to open them, state `{stored}` as `app.id` \
                 in {files}"
            )
        }
    }
}

/// The `app.id` the app's authored `app.json` states, if it states one. A generated
/// `.shells/app.json`, which the compile reads in its place, does not count.
fn authored_id(app: &Path) -> Result<Option<String>, String> {
    let path = app.join("app.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let id = json.pointer("/app/id").and_then(serde_json::Value::as_str);
    Ok(id.filter(|id| !id.is_empty()).map(str::to_owned))
}

/// 16 bytes from the platform's secure source. The draw has no way to refuse, so a failure
/// ends the session's thread with the reason, before the add is made.
fn draw() -> [u8; 16] {
    let mut bytes = [0; 16];
    if let Err(why) = getrandom::fill(&mut bytes) {
        panic!("the platform's secure source refused a key's 16 bytes: {why}");
    }
    bytes
}

/// `op`, or why an engine that cannot be rebuilt ([`Carries::fixed`]) refuses it: each
/// operation that would rebuild the engine or write the app's sources, whether the session
/// or a host would apply it, is answered with why before any compile, host, source write
/// or journal write. A host's records that change only that host are admitted.
pub(crate) fn admitted<E: Carries>(engine: &E, op: Op) -> Result<Op, api::Refused> {
    match engine.fixed().filter(|_| writes(&op)) {
        Some(why) => Err(api::Refused::new(api::Code::EditRefused, why)),
        None => Ok(op),
    }
}

/// [`admitted`] for an edit the web paint ingress took: each writes the app's sources.
pub(crate) fn edit_admitted<E: Carries>(engine: &E) -> Result<(), api::Refused> {
    match engine.fixed() {
        Some(why) => Err(api::Refused::new(api::Code::EditRefused, why)),
        None => Ok(()),
    }
}

/// Whether `op` rebuilds the engine or writes the app's sources: a style or token edit,
/// the session's or a host's, a host's undo of one, a board edit, a reopen.
fn writes(op: &Op) -> bool {
    use exact_session_host::Record;
    use exact_studio::api::Op as Board;
    match op {
        Op::SetStyle { .. }
        | Op::EditStyle { .. }
        | Op::EditToken { .. }
        | Op::EditHostToken { .. }
        | Op::UndoHost { .. }
        | Op::Sync(Question::SetToken { .. })
        | Op::Studio {
            op: Board::Edit { .. },
            ..
        }
        | Op::Reopen(_) => true,
        Op::Host { record, .. } => matches!(
            serde_json::from_value(record.clone()),
            Ok(Record::SetToken { .. } | Record::SetStyle { .. })
        ),
        _ => false,
    }
}

impl<D: Door> Collected<D> {
    /// The session's end, once: the started collection's, waiting up to the door's wait,
    /// as the close's answer.
    fn close(&mut self) -> api::Ended {
        let wait = self.wait;
        #[cfg(test)]
        let unshown = self.started.engine.unshown_refusals();
        #[allow(unused_mut)]
        let mut ended = self.started.end(wait);
        self.started.door().0.observe_end(|| {
            if self.started.outstanding == 0
                && ended.unsaved == 0
                && ended.unstored_replies == 0
                && ended.store_close.is_none()
            {
                Ok(self.engine.counts().publications)
            } else {
                Err("the collection writer did not drain and close".into())
            }
        });
        // The seed: the end counts no replace the writer refused while it ran.
        #[cfg(test)]
        if std::env::var_os(super::origin_tests::closed::REFUSAL_UNCOUNTED).is_some() {
            ended.unstored_replies = self.started.engine.unstored_replies() + unshown;
        }
        // The seed: the end counts no reply it dropped.
        #[cfg(test)]
        if std::env::var_os(super::origin_tests::closed::UNCOUNTED).is_some() {
            ended.unstored_replies = 0;
        }
        // The seed: the end drops the store's refusal of its close.
        #[cfg(test)]
        if std::env::var_os(super::origin_tests::closed::CLOSE_DROPPED).is_some() {
            ended.store_close = None;
        }
        api::Ended {
            unsaved: ended.unsaved,
            refused: ended.refused,
            unconfirmed: ended.unconfirmed,
            within_ms: ended.waited.as_millis() as u64,
            unstored_replies: ended.unstored_replies,
            store_close: ended.store_close.map(|why| why.to_string()),
        }
    }

    #[cfg(test)]
    pub(crate) fn collecting(&self) -> &Collecting {
        &self.started.engine
    }
}

/// An engine the session's loop did not end (a check's own, or one dropped by unwinding)
/// ends here; after [`Carries::end`] nothing is left to wait for.
impl<D: Door> Drop for Collected<D> {
    fn drop(&mut self) {
        self.close();
    }
}

impl<D: Door> Engine for Collected<D> {
    /// The inner engine's capabilities, and a served collection's request's.
    type Capability = exact_engine_origin::Capability;
    fn info(capability: &Self::Capability) -> CapabilityInfo {
        <Collecting as Engine>::info(capability)
    }
    fn post(&mut self, event: Event) -> Verdict {
        self.engine.post(event)
    }
    fn run(&mut self) -> Verdict {
        let verdict = self.engine.run();
        self.post_released();
        verdict
    }
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        let answered = self.engine.sync(question);
        self.post_released();
        answered
    }
    fn deliver(
        &mut self,
        capability: &Self::Capability,
        reply: exact_engine_api::Reply,
    ) -> Verdict {
        let verdict = self.engine.deliver(capability, reply);
        self.post_released();
        verdict
    }
    fn take_work(&mut self) -> Vec<Work<Self::Capability>> {
        self.engine.take_work()
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        self.engine.take_cancelled()
    }
    fn resize(&mut self, viewport: Viewport) -> Verdict {
        let verdict = self.engine.resize(viewport);
        self.post_released();
        verdict
    }
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        self.engine.acknowledge(shown)
    }
    fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
        self.engine.refuse(shown)
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        self.engine.take_revision()
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        let opened = self.engine.open(url);
        self.post_released();
        opened
    }
    fn url(&self) -> String {
        self.engine.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.engine.turns(from)
    }
    fn next_turn_index(&self) -> u64 {
        self.engine.next_turn_index()
    }
    fn forget_turns(&mut self, before: u64) {
        self.engine.forget_turns(before)
    }
}

/// Journal replay rebuilds an engine, which an origin session refuses ([`NO_REMAKE`]): its
/// replay entries are reached only past that refusal, and refuse.
impl<D: Door> Carries for Collected<D> {
    fn take_calls(&mut self) -> Vec<Call<Self::Capability>> {
        self.engine.take_calls()
    }
    fn dispatch_type(&mut self, test_id: &str, text: String) -> Result<Option<bool>, Verdict> {
        let typed = self.engine.type_from_host(test_id, text);
        self.post_released();
        typed
    }
    fn replay_event(&mut self, _: Event, _: Option<Arrival>, _: bool) -> Verdict {
        Verdict::AppRefused
    }
    fn replay_clock_step(&mut self, _: &exact_engine_api::ClockFiring) -> Verdict {
        Verdict::AppRefused
    }
    fn finish_journal_replay(&mut self) -> bool {
        false
    }
    /// An ordinary request the app released (an HTTP source's), answered: recorded at
    /// admission as an ordinary session records it, then what it released is posted.
    fn deliver_recorded(
        &mut self,
        capability: &Self::Capability,
        reply: exact_engine_api::Reply,
        admitted: impl FnOnce(&exact_engine_api::Reply),
    ) -> Result<Verdict, Verdict> {
        let delivered = self.engine.deliver_recorded(capability, reply, admitted);
        self.post_released();
        delivered
    }
    fn collected(&mut self) {
        self.pump();
    }
    fn fixed(&self) -> Option<&'static str> {
        Some(NO_REMAKE)
    }
    fn end(&mut self) -> api::Ended {
        // The seed: the reply is built before the end runs, which the engine's drop runs.
        #[cfg(test)]
        if std::env::var_os(super::origin_tests::closed::REPLY_FIRST).is_some() {
            return api::Ended::default();
        }
        self.close()
    }
}

impl<D: Door> Resolved for Collected<D> {
    fn state(&self, paths: &[String]) -> Result<Vec<String>, String> {
        self.engine.engine().state(paths)
    }
    fn state_schema(&self) -> Result<String, String> {
        self.engine.engine().state_schema()
    }
    fn test_value(&self, path: &str) -> Result<api::TestValue, String> {
        self.engine.engine().test_value(path)
    }
    fn test_matches(&self, path: &str, comparison: &api::TestComparison) -> Result<(), String> {
        self.engine.engine().test_matches(path, comparison)
    }
    fn test_failure(&self, work: &state::Seen) -> Result<Option<api::TestFailure>, String> {
        self.engine.engine().test_failure(work)
    }
    fn screen(&self) -> Result<Vec<String>, String> {
        self.engine.engine().screen()
    }
    fn test_focus(&self) -> Result<Option<u32>, String> {
        Ok(self.engine.engine().authored_focus())
    }
    fn drag_offer(&self, node: u32) -> Result<Vec<exact_core_engine::Offered>, String> {
        self.engine.engine().offered(node)
    }
    fn named(&self, name: &str) -> Result<Vec<u32>, String> {
        self.engine.engine().named_controls(name)
    }
    fn resolved(&self) -> Result<Option<Tables>, String> {
        self.engine.engine().walk()
    }
    fn scroll_offsets(&self) -> Vec<(u32, [f64; 2])> {
        self.engine.engine().scroll_offsets()
    }
    fn style_trace(
        &mut self,
        node: u32,
        property: &str,
    ) -> Result<exact_style_api::StyleTrace, String> {
        let trace = application_style_trace(&mut self.engine, node, property);
        self.post_released();
        trace
    }
}

impl<D: Door> Provenance for Collected<D> {
    fn detail(&self, turn: u64) -> Option<exact_core_engine::Detail> {
        self.engine.engine().detail(turn).cloned()
    }
    fn declared(&self, kind: exact_core_engine::Declaration, name: &str) -> Option<String> {
        self.engine
            .engine()
            .declared(kind, name)
            .map(|p| p.to_string())
    }
    fn place(&self, source: exact_engine_api::Source) -> Option<String> {
        self.engine
            .engine()
            .source_place(source)
            .map(|p| p.to_string())
    }
    fn mounted(&self, sites: &[u64]) -> Vec<exact_engine_api::Mounted> {
        self.engine.engine().mounted(sites)
    }
    fn mounted_at(
        &self,
        at: &exact_session_host::SourcePosition,
    ) -> Option<exact_session_host::Located> {
        crate::provenance::mounted_at(self.engine.engine(), at)
    }
    fn enclosing_callers(&self, use_id: u32) -> Option<Vec<exact_session_host::selection::Place>> {
        crate::provenance::enclosing_callers(self.engine.engine(), use_id)
    }
    fn development_locations(&self) -> Option<crate::DevelopmentLocations<'_>> {
        self.engine.engine().development_locations()
    }
    fn plain_mounts(&self) -> Option<Vec<(u64, Vec<String>)>> {
        self.engine.engine().plain_mounts()
    }
    fn scene(&self) -> Vec<exact_engine_api::Mounted> {
        self.engine.engine().scene()
    }
    fn selection_scene(&self) -> Vec<exact_core_engine::SelectionMount> {
        self.engine.engine().selection_scene()
    }
    fn located(&mut self, kind: u8, id: u64) -> Option<String> {
        let place = self.engine.located(kind, id);
        self.post_released();
        place.map(|p| p.to_string())
    }
    fn excluded(&self, test_id: &str) -> Option<Vec<exact_core_engine::Exclusion>> {
        self.engine.engine().excluded(test_id)
    }
}

#[cfg(test)]
mod account_launch_tests {
    use super::*;

    #[test]
    fn launch_admits_flat_and_projected_account_envelopes_before_refusing_the_directory() {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/tests/fixtures/account");
        let source = std::fs::read_to_string(fixture.join("app.contract")).unwrap();
        let manifest = std::fs::read(fixture.join("app.json")).unwrap();
        assert_eq!(source.matches("order (id)").count(), 1);
        for (order, projected) in [("order (id)", false), ("order (title desc)", true)] {
            let temp = tempfile::tempdir().unwrap();
            let app = temp.path().canonicalize().unwrap();
            let entry = app.join("app.contract");
            std::fs::write(&entry, source.replace("order (id)", order)).unwrap();
            std::fs::write(app.join("app.json"), &manifest).unwrap();
            let compiled = contract::compile_path_collection_mapped(&entry).unwrap();
            assert_eq!(
                compiled.plan.declaration().projected_order().is_some(),
                projected
            );
            for (data, parent) in [
                (Some(app.join("stores/notes")), app.join("stores")),
                (None, app.join(".exact/data")),
            ] {
                let (send, receive) = mpsc::channel();
                let reason = launch(&receive, send, &app, data, || Ok(()), |writer| writer)
                    .err()
                    .expect("an installation directory must refuse the account");
                assert!(reason.contains("account-capable directory"), "{reason}");
                assert!(!parent.exists());
            }
        }
    }
}
