//! Native logic module (`rust.module`) for the Windows preview host.
//!
//! Fork slices (koko-windows-host): load the app's logic cdylib
//! (e.g. `koko-logic.dll`) through the versioned `exact-logic-abi`
//! seam, run the metadata/bind/activate handshake, and answer the
//! engine's app-source calls from it on a worker thread. Staged
//! host work (`Answer::Later`) runs through the carrier: daemon
//! HTTP, storage files, and one two-way socket stream whose
//! frames keep folding into the module after the resource's first
//! value commits. Resource targets thread through from the plan
//! so the module can bind its socket to the owning resource;
//! mutation calls may send on the open socket. A topic the
//! module announces (`native.changed`) re-asks the resources
//! watching it, so daemon events refresh the UI live.
use crate::carrier::{read_socket, write_socket, Carrier, SocketConn, SocketRead, SOCKET_IDLE};
use display::{Answer, Calls};
use exact_data_seam::{
    Answer as SeamAnswer, Message, Outcome, Request, Socket, SocketCall, Store, Target, Value,
};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// One loaded module session speaking bounded byte requests.
pub trait RawModule {
    fn dispatch(&mut self, input: &[u8]) -> Result<Vec<u8>, String>;
}

/// Where a call's first value goes: the engine's answer, once.
type Sink = Box<dyn FnOnce(Result<Value, String>) + Send>;

/// The one live socket stream, in whichever phase it is.
struct Stream {
    source: String,
    /// Encoded argument bytes (`Value` is not `Send`).
    args: Vec<u8>,
    resource: usize,
    failures: u32,
    sink: Option<Sink>,
    phase: Phase,
}

enum Phase {
    Open {
        conn: Box<SocketConn>,
        protocol: String,
        ticket: u64,
        last_frame: Instant,
        /// A staged close already written; its parse is pending.
        ended: Option<Outcome>,
    },
    /// The module asked to retry; run `request` at `at`.
    Waiting { request: Request, at: Instant },
}

/// A module session after the metadata/bind/activate handshake.
pub struct ModuleSession<M: RawModule> {
    raw: M,
    store: Store,
    carrier: Carrier,
    resources: HashMap<String, usize>,
    /// Sources watching each topic, learned from their answers.
    watchers: HashMap<String, Vec<String>>,
    /// Where an announce sends the sources to re-ask.
    on_refresh: Option<Box<dyn Fn(Vec<String>) + Send>>,
    stream: Option<Stream>,
    next_ticket: u64,
    pub app_id: String,
}

impl<M: RawModule> ModuleSession<M> {
    pub fn open(mut raw: M, plan: &[u8]) -> Result<Self, String> {
        let (app_id, grants) =
            exact_logic_abi::metadata_reply(&raw.dispatch(&exact_logic_abi::metadata_request())?)?;
        let bind = exact_logic_abi::bind_request(plan)?;
        exact_logic_abi::unit_reply(&raw.dispatch(&bind)?)?;
        exact_logic_abi::unit_reply(&raw.dispatch(&exact_logic_abi::activate_request())?)?;
        // Resource index by source name: the target a resource's
        // answer and parse carry, so a socket binds to its owner.
        let mut resources = HashMap::new();
        if let Ok(decoded) = exact_plan::Plan::decode(plan) {
            for (index, resource) in decoded.resources.iter().enumerate() {
                resources
                    .entry(decoded.str(resource.source).to_string())
                    .or_insert(index);
            }
        }
        Ok(Self {
            raw,
            store: Store::new(&grants, []),
            carrier: Carrier::new(&app_id, &grants),
            resources,
            watchers: HashMap::new(),
            on_refresh: None,
            stream: None,
            next_ticket: 1,
            app_id,
        })
    }

    fn target(&self, source: &str) -> Option<Target> {
        self.resources.get(source).map(|&i| Target::Resource(i))
    }

    /// One dispatch into the module: an answer (`outcome` none)
    /// or a parse of host work. Staged socket operations are
    /// written before returning.
    fn dispatch(
        &mut self,
        source: &str,
        args: &[Value],
        outcome: Option<&Outcome>,
        socket_call: SocketCall,
    ) -> Result<SeamAnswer, String> {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64() * 1000.0);
        self.store.set_clock_ms(now_ms);
        let open = match &self.stream {
            Some(Stream {
                resource,
                phase: Phase::Open { ticket, .. },
                ..
            }) => vec![(*resource, *ticket)],
            _ => Vec::new(),
        };
        self.store.set_socket_open(open);
        self.store.set_socket_buffered(Vec::new());
        self.store.set_socket_call(socket_call);
        let request =
            exact_logic_abi::call_request(self.target(source), &self.store, source, args, outcome)?;
        let reply = self.raw.dispatch(&request)?;
        let answer = exact_logic_abi::call_reply(&reply, &mut self.store)
            .map_err(|error| format!("{source}: {error}"));
        // A mapper call that passed the socket bounds fails its
        // frame, whatever it answered.
        let answer = match (answer, self.store.socket_overload().map(str::to_string)) {
            (Ok(_), Some(why)) => Err(format!("{source}: {why}")),
            (answer, _) => answer,
        };
        self.store.set_socket_call(SocketCall::None);
        self.drain_socket_ops();
        self.note_topics(source);
        answer
    }

    /// Where an announce sends the sources to re-ask.
    pub fn set_on_refresh(&mut self, on_refresh: Box<dyn Fn(Vec<String>) + Send>) {
        self.on_refresh = Some(on_refresh);
    }

    /// Record what this call watched; if it announced a topic,
    /// send its watchers to be re-asked. The dispatching source
    /// and the stream's owner never re-ask themselves: a re-ask
    /// of the stream would restart the socket.
    fn note_topics(&mut self, source: &str) {
        for topic in self.store.take_topics() {
            let watchers = self.watchers.entry(topic).or_default();
            if !watchers.iter().any(|w| w == source) {
                watchers.push(source.to_string());
            }
        }
        let announced = self.store.take_announced();
        if announced.is_empty() {
            return;
        }
        let stream_source = self.stream.as_ref().map(|stream| stream.source.as_str());
        let mut refresh: Vec<String> = Vec::new();
        for topic in &announced {
            for watcher in self.watchers.get(topic).into_iter().flatten() {
                if watcher != source
                    && Some(watcher.as_str()) != stream_source
                    && !refresh.contains(watcher)
                {
                    refresh.push(watcher.clone());
                }
            }
        }
        if !refresh.is_empty() {
            if let Some(on_refresh) = &self.on_refresh {
                on_refresh(refresh);
            }
        }
    }

    /// Write what the last call staged on the open socket. A
    /// staged close ends the stream: its parse runs on the next
    /// pump, where the module's retry (if any) takes over.
    fn drain_socket_ops(&mut self) {
        for (resource, op) in self.store.take_sockets() {
            let Some(Stream {
                resource: own,
                phase: Phase::Open { conn, ended, .. },
                ..
            }) = &mut self.stream
            else {
                eprintln!("exact-windows: socket op for resource {resource} with no open socket");
                continue;
            };
            if *own != resource {
                eprintln!("exact-windows: socket op for resource {resource}, open is {own}");
                continue;
            }
            match write_socket(conn, &op) {
                Ok(true) => {
                    *ended = Some(Outcome::Closed {
                        code: 1000,
                        reason: String::new(),
                        was_clean: true,
                    });
                }
                Ok(false) => {}
                Err(error) => eprintln!("exact-windows: {error}"),
            }
        }
    }

    /// Answer one app-source call. The sink receives the first
    /// value the chain commits; a socket stream keeps folding
    /// frames into the module through [`ModuleSession::pump`]
    /// after that. A re-ask of the stream's source supersedes
    /// the live stream, as a resource refresh does in the runner.
    pub fn call(&mut self, source: &str, args: &[Value], sink: Sink) {
        if self
            .stream
            .as_ref()
            .is_some_and(|stream| stream.source == source)
        {
            if let Some(mut old) = self.stream.take() {
                if let Some(old_sink) = old.sink.take() {
                    old_sink(Err(format!("{source} superseded by a re-ask")));
                }
            }
        }
        let socket_call = if self.resources.contains_key(source) {
            SocketCall::None
        } else {
            SocketCall::Mutation
        };
        match self.dispatch(source, args, None, socket_call) {
            Ok(answer) => self.drive(source, args, answer, Some(sink), 0),
            Err(error) => sink(Err(error)),
        }
    }

    /// Follow a Later chain: execute, parse, repeat, until a
    /// value commits, a socket stream opens, or a retry waits.
    fn drive(
        &mut self,
        source: &str,
        args: &[Value],
        mut answer: SeamAnswer,
        mut sink: Option<Sink>,
        failures: u32,
    ) {
        for _ in 0..4096 {
            match answer {
                SeamAnswer::Now(value) => {
                    if let Some(sink) = sink.take() {
                        sink(Ok(value));
                    }
                    return;
                }
                SeamAnswer::Later(request) if request.socket && request.stream => {
                    match self.open_stream(source, args, &request, sink.take(), failures) {
                        Ok((next, returned)) => {
                            answer = next;
                            sink = returned;
                        }
                        Err(()) => return,
                    }
                }
                SeamAnswer::Later(request) => {
                    let outcome = self.carrier.execute(&request);
                    match self.dispatch(source, args, Some(&outcome), SocketCall::None) {
                        Ok(next) => answer = next,
                        Err(error) => {
                            if let Some(sink) = sink.take() {
                                sink(Err(error));
                            }
                            return;
                        }
                    }
                }
            }
        }
        if let Some(sink) = sink.take() {
            sink(Err(format!("{source}: host-work chain did not settle")));
        }
    }

    /// Connect a staged socket, parse its `open`, and keep it as
    /// the live stream. A refused connect parses as the failure
    /// outcome, so the module's retry answer drives what is next.
    fn open_stream(
        &mut self,
        source: &str,
        args: &[Value],
        request: &Request,
        sink: Option<Sink>,
        failures: u32,
    ) -> Result<(SeamAnswer, Option<Sink>), ()> {
        let Some(&resource) = self.resources.get(source) else {
            if let Some(sink) = sink {
                sink(Err(format!(
                    "{source}: a socket stream needs a resource to own it"
                )));
            }
            return Err(());
        };
        match self.carrier.connect_socket(request) {
            Ok((conn, protocol)) => {
                let ticket = self.next_ticket;
                self.next_ticket += 1;
                self.stream = Some(Stream {
                    source: source.to_string(),
                    args: encode_args(args),
                    resource,
                    failures: 0,
                    sink: None,
                    phase: Phase::Open {
                        conn: Box::new(conn),
                        protocol: protocol.clone(),
                        ticket,
                        last_frame: Instant::now(),
                        ended: None,
                    },
                });
                let open = Outcome::Message(Message {
                    event: "open".into(),
                    id: String::new(),
                    data: String::new(),
                    coalesced: 0,
                    protocol: protocol.into(),
                    binary: None,
                });
                let mapper = SocketCall::Mapper(Socket::new(resource, ticket));
                match self.dispatch(source, args, Some(&open), mapper) {
                    Ok(answer) => Ok((answer, sink)),
                    Err(error) => {
                        self.stream = None;
                        if let Some(sink) = sink {
                            sink(Err(error));
                        }
                        Err(())
                    }
                }
            }
            Err(outcome) => {
                // No socket yet: parse the failure with no stream
                // open; a Later answer is the module's retry.
                self.stream = None;
                let answer = self.dispatch(source, args, Some(&outcome), SocketCall::None);
                match answer {
                    Ok(SeamAnswer::Later(retry)) => {
                        self.stream = Some(Stream {
                            source: source.to_string(),
                            args: encode_args(args),
                            resource,
                            failures: failures + 1,
                            sink,
                            phase: Phase::Waiting {
                                request: retry,
                                at: Instant::now() + backoff(failures + 1),
                            },
                        });
                        Err(())
                    }
                    Ok(SeamAnswer::Now(value)) => {
                        if let Some(sink) = sink {
                            sink(Ok(value));
                        }
                        Err(())
                    }
                    Err(error) => {
                        if let Some(sink) = sink {
                            sink(Err(error));
                        }
                        Err(())
                    }
                }
            }
        }
    }

    /// Advance the live stream: one frame, an ended parse, or a
    /// due retry. Called between engine calls on the worker.
    pub fn pump(&mut self) {
        let Some(stream) = &self.stream else { return };
        match &stream.phase {
            Phase::Waiting { at, .. } if *at > Instant::now() => return,
            Phase::Waiting { .. } => {
                let Some(mut stream) = self.stream.take() else {
                    return;
                };
                let Phase::Waiting { request, .. } = stream.phase else {
                    return;
                };
                let sink = stream.sink.take();
                self.drive(
                    &stream.source.clone(),
                    &decode_args(&stream.args),
                    SeamAnswer::Later(request),
                    sink,
                    stream.failures,
                );
            }
            Phase::Open {
                ended, last_frame, ..
            } => {
                if ended.is_none() && last_frame.elapsed() < SOCKET_IDLE {
                    self.pump_frame();
                } else if ended.is_some() {
                    self.pump_ended();
                } else {
                    // Silent past the host idle deadline: end it
                    // and let the module's retry reopen.
                    if let Some(Stream {
                        phase: Phase::Open { ended, .. },
                        ..
                    }) = &mut self.stream
                    {
                        *ended = Some(Outcome::Failed {
                            kind: exact_data_seam::FailureKind::Timeout,
                            message: "socket idle past the host deadline".into(),
                        });
                    }
                    self.pump_ended();
                }
            }
        }
    }

    fn pump_frame(&mut self) {
        let read = {
            let Some(Stream {
                source,
                args,
                resource,
                phase:
                    Phase::Open {
                        conn,
                        protocol,
                        ticket,
                        ..
                    },
                ..
            }) = &mut self.stream
            else {
                return;
            };
            let meta = (source.clone(), decode_args(args), *resource, *ticket);
            (meta, read_socket(conn, protocol))
        };
        let ((source, args, resource, ticket), read) = read;
        match read {
            SocketRead::Idle => {}
            SocketRead::Frame(outcome) => {
                if let Some(Stream {
                    phase: Phase::Open { last_frame, .. },
                    ..
                }) = &mut self.stream
                {
                    *last_frame = Instant::now();
                }
                let mapper = SocketCall::Mapper(Socket::new(resource, ticket));
                match self.dispatch(&source, &args, Some(&outcome), mapper) {
                    // A frame's value folds into module state; a
                    // topic it announces re-asks its watchers.
                    Ok(SeamAnswer::Now(_)) => {}
                    Ok(answer) => self.drive(&source, &args, answer, None, 0),
                    Err(error) => eprintln!("exact-windows: {source} frame parse: {error}"),
                }
            }
            SocketRead::Ended(outcome) => {
                if let Some(Stream {
                    phase: Phase::Open { ended, .. },
                    ..
                }) = &mut self.stream
                {
                    *ended = Some(outcome);
                }
                self.pump_ended();
            }
        }
    }

    fn pump_ended(&mut self) {
        let Some(mut stream) = self.stream.take() else {
            return;
        };
        let Phase::Open { ended, .. } = &mut stream.phase else {
            self.stream = Some(stream);
            return;
        };
        let Some(outcome) = ended.take() else {
            self.stream = Some(stream);
            return;
        };
        let (source, args, resource, failures) = (
            stream.source.clone(),
            decode_args(&stream.args),
            stream.resource,
            stream.failures,
        );
        let sink = stream.sink.take();
        match self.dispatch(&source, &args, Some(&outcome), SocketCall::None) {
            Ok(SeamAnswer::Later(retry)) => {
                self.stream = Some(Stream {
                    source,
                    args: encode_args(&args),
                    resource,
                    failures: failures + 1,
                    sink,
                    phase: Phase::Waiting {
                        request: retry,
                        at: Instant::now() + backoff(failures + 1),
                    },
                });
            }
            Ok(SeamAnswer::Now(value)) => {
                if let Some(sink) = sink {
                    sink(Ok(value));
                }
            }
            Err(error) => {
                if let Some(sink) = sink {
                    sink(Err(error));
                } else {
                    eprintln!("exact-windows: {source} end parse: {error}");
                }
            }
        }
    }
}

fn encode_args(args: &[Value]) -> Vec<u8> {
    let mut writer = exact_plan::bytes::Writer::default();
    Value::list(args.to_vec()).encode(&mut writer);
    writer.into_vec()
}

fn decode_args(bytes: &[u8]) -> Vec<Value> {
    Value::from_bytes(bytes)
        .ok()
        .and_then(|value| match value {
            Value::List(items) => Some(items.iter().cloned().collect::<Vec<Value>>()),
            _ => None,
        })
        .unwrap_or_default()
}

/// Reconnect pacing the carrier owns (the seam drops a module's
/// due time): 500ms doubling to a 15s ceiling, as the app's own
/// backoff intends.
fn backoff(failures: u32) -> Duration {
    let shift = failures.saturating_sub(1).min(5);
    Duration::from_millis((500u64 << shift).min(15_000))
}

struct Job {
    source: String,
    /// Arguments as encoded plan bytes: `Value` holds an `Rc`
    /// and cannot cross to the worker thread itself.
    args: Vec<u8>,
    answer: Answer,
}

/// The engine's app functions, answered by the loaded module on
/// its worker thread when one is configured and refused by name
/// when none is. Answers arrive asynchronously; the host wake
/// posts the tick that delivers them.
pub struct ModuleCalls {
    jobs: Option<mpsc::Sender<Job>>,
    app_id: Option<String>,
    /// Sources an announce asked to re-ask, until the next settle.
    refresh: Arc<Mutex<Vec<String>>>,
    /// Test seams for the host commands: where `copyText` writes
    /// and what the file picker returns, instead of the system
    /// clipboard and dialog.
    clipboard_sink: Option<Arc<Mutex<Vec<String>>>>,
    picker: Option<Arc<dyn Fn(&str, bool) -> Option<Vec<String>> + Send + Sync>>,
}

impl ModuleCalls {
    pub fn none() -> Self {
        Self {
            jobs: None,
            app_id: None,
            refresh: Arc::default(),
            clipboard_sink: None,
            picker: None,
        }
    }

    /// Load `path`, bind it to `plan`, and start its worker. A
    /// configured module that fails to load is an error, never a
    /// silent degradation. `wake` posts the tick that settles a
    /// queued announce refresh.
    pub fn load(
        path: &Path,
        plan: &[u8],
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, String> {
        let raw = DllModule::load(path)?;
        let session = ModuleSession::open(raw, plan)
            .map_err(|e| format!("native module {}: {e}", path.display()))?;
        eprintln!(
            "exact-windows: native module {} loaded ({})",
            path.display(),
            session.app_id
        );
        Self::start(session, wake)
    }

    /// Start the worker for an opened session. Split from `load`
    /// so tests drive the same call path with an in-process module.
    pub fn start<M: RawModule + Send + 'static>(
        mut session: ModuleSession<M>,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, String> {
        let refresh: Arc<Mutex<Vec<String>>> = Arc::default();
        let queued = refresh.clone();
        session.set_on_refresh(Box::new(move |sources| {
            let mut queue = queued.lock().unwrap_or_else(|e| e.into_inner());
            for source in sources {
                if !queue.contains(&source) {
                    queue.push(source);
                }
            }
            drop(queue);
            if let Some(wake) = &wake {
                wake();
            }
        }));
        let app_id = session.app_id.clone();
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("exact-windows-module".into())
            .spawn(move || {
                let mut session = session;
                loop {
                    match rx.recv_timeout(Duration::from_millis(20)) {
                        Ok(job) => {
                            let answer = job.answer;
                            let args = decode_args(&job.args);
                            session.call(
                                &job.source,
                                &args,
                                Box::new(move |result| answer.give(result)),
                            );
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => session.pump(),
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .map_err(|e| format!("native module worker: {e}"))?;
        Ok(Self {
            jobs: Some(tx),
            app_id: Some(app_id),
            refresh,
            clipboard_sink: None,
            picker: None,
        })
    }

    /// `EXACT_WINDOWS_MODULE=<dll>` selects the module, else a
    /// `koko_logic.dll` beside the executable. Neither means no
    /// module.
    pub fn from_env(plan: &[u8]) -> Result<Self, String> {
        match crate::configured_module() {
            Some(path) => Self::load(&path, plan, None),
            None => Ok(Self::none()),
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.jobs.is_some()
    }

    pub fn app_id(&self) -> Option<&str> {
        self.app_id.as_deref()
    }

    /// Capture `copyText` writes instead of the system clipboard.
    pub fn with_clipboard_sink(mut self, sink: Arc<Mutex<Vec<String>>>) -> Self {
        self.clipboard_sink = Some(sink);
        self
    }

    /// Answer the file picker from `picker` instead of the dialog.
    pub fn with_picker(
        mut self,
        picker: Arc<dyn Fn(&str, bool) -> Option<Vec<String>> + Send + Sync>,
    ) -> Self {
        self.picker = Some(picker);
        self
    }
}

impl Calls for ModuleCalls {
    fn call(&mut self, source: &str, arguments: &[Value], answer: Answer) {
        match &self.jobs {
            Some(jobs) => {
                let job = Job {
                    source: source.to_string(),
                    args: encode_args(arguments),
                    answer,
                };
                if let Err(mpsc::SendError(job)) = jobs.send(job) {
                    job.answer.give(Err("native module worker stopped".into()));
                }
            }
            None => answer.give(Err(format!(
                "no function answers `{source}`; give the host the app's calls \
                 (set EXACT_WINDOWS_MODULE to the logic dll)"
            ))),
        }
    }

    fn write_text(&self, text: &str) {
        if let Some(sink) = &self.clipboard_sink {
            sink.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(text.to_string());
            return;
        }
        #[cfg(windows)]
        crate::win32::set_clipboard_text(text);
    }

    fn open_file_picker(&mut self, id: &str, multiple: bool) -> Option<Vec<String>> {
        if let Some(picker) = &self.picker {
            return picker(id, multiple);
        }
        #[cfg(windows)]
        return crate::win32::open_file_picker(multiple);
        #[cfg(not(windows))]
        None
    }

    fn take_refresh(&mut self) -> Option<Vec<String>> {
        let queued = std::mem::take(&mut *self.refresh.lock().unwrap_or_else(|e| e.into_inner()));
        (!queued.is_empty()).then_some(queued)
    }
}

/// The cdylib end of the seam: `exact_logic_*` exports resolved at
/// load, ABI checked before any session is created.
pub struct DllModule {
    #[cfg(windows)]
    inner: windows::Loaded,
    #[cfg(not(windows))]
    _private: (),
}

impl DllModule {
    pub fn load(path: &Path) -> Result<Self, String> {
        #[cfg(windows)]
        {
            Ok(Self {
                inner: windows::Loaded::load(path)?,
            })
        }
        #[cfg(not(windows))]
        {
            Err(format!(
                "native modules load on Windows only; cannot load {} here",
                path.display()
            ))
        }
    }
}

impl RawModule for DllModule {
    fn dispatch(&mut self, input: &[u8]) -> Result<Vec<u8>, String> {
        #[cfg(windows)]
        {
            self.inner.dispatch(input)
        }
        #[cfg(not(windows))]
        {
            let _ = input;
            Err("native module is not loaded".into())
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    type AbiFn = unsafe extern "C" fn() -> u32;
    type CreateFn = unsafe extern "C" fn() -> usize;
    type DestroyFn = unsafe extern "C" fn(usize);
    type AllocFn = unsafe extern "C" fn(u32) -> usize;
    type DeallocFn = unsafe extern "C" fn(usize, u32);
    type CallFn = unsafe extern "C" fn(usize, usize, u32) -> u32;
    type OutputFn = unsafe extern "C" fn(usize) -> usize;
    type OutputLenFn = unsafe extern "C" fn(usize) -> u32;

    pub struct Loaded {
        module: HMODULE,
        session: usize,
        destroy: DestroyFn,
        alloc: AllocFn,
        dealloc: DeallocFn,
        call: CallFn,
        output: OutputFn,
        output_len: OutputLenFn,
    }

    // The session is only touched through &mut self on the engine
    // thread; the handle itself is process-wide.
    unsafe impl Send for Loaded {}

    impl Loaded {
        pub fn load(path: &Path) -> Result<Self, String> {
            let wide: Vec<u16> = OsStr::new(path)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            // SAFETY: wide is NUL-terminated; the returned handle is
            // owned here and freed in Drop after the session ends.
            let module = unsafe { LoadLibraryW(wide.as_ptr()) };
            if module.is_null() {
                return Err(format!(
                    "cannot load native module {}: {}",
                    path.display(),
                    std::io::Error::last_os_error()
                ));
            }
            let loaded = Self::resolve(module).inspect_err(|_| {
                // SAFETY: module came from LoadLibraryW above and no
                // session was created from it yet.
                unsafe { FreeLibrary(module) };
            })?;
            Ok(loaded)
        }

        fn resolve(module: HMODULE) -> Result<Self, String> {
            // SAFETY: each name is a NUL-terminated export the logic
            // ABI macro emits with exactly these signatures; a null
            // result is refused before any transmute is called.
            unsafe {
                let symbol = |name: &[u8]| -> Result<usize, String> {
                    match GetProcAddress(module, name.as_ptr()) {
                        Some(proc) => Ok(proc as usize),
                        None => Err(format!(
                            "native module lacks export {}",
                            String::from_utf8_lossy(&name[..name.len() - 1])
                        )),
                    }
                };
                let abi: AbiFn = std::mem::transmute(symbol(b"exact_logic_abi\0")?);
                if abi() != exact_logic_abi::ABI {
                    return Err(format!(
                        "native module ABI {} differs from host ABI {}",
                        abi(),
                        exact_logic_abi::ABI
                    ));
                }
                let create: CreateFn = std::mem::transmute(symbol(b"exact_logic_create\0")?);
                let session = create();
                if session == 0 {
                    return Err("native module session creation failed".into());
                }
                Ok(Self {
                    module,
                    session,
                    destroy: std::mem::transmute(symbol(b"exact_logic_destroy\0")?),
                    alloc: std::mem::transmute(symbol(b"exact_logic_alloc\0")?),
                    dealloc: std::mem::transmute(symbol(b"exact_logic_dealloc\0")?),
                    call: std::mem::transmute(symbol(b"exact_logic_call\0")?),
                    output: std::mem::transmute(symbol(b"exact_logic_output\0")?),
                    output_len: std::mem::transmute(symbol(b"exact_logic_output_len\0")?),
                })
            }
        }

        pub fn dispatch(&mut self, input: &[u8]) -> Result<Vec<u8>, String> {
            let len = u32::try_from(input.len())
                .map_err(|_| "native module request too large".to_string())?;
            // SAFETY: alloc/dealloc are the module's own pair; the
            // input buffer is freed with its exact length on every
            // path, and the output is copied before the next call.
            unsafe {
                let ptr = (self.alloc)(len);
                if ptr == 0 {
                    return Err("native module refused the request buffer".into());
                }
                std::ptr::copy_nonoverlapping(input.as_ptr(), ptr as *mut u8, input.len());
                let failed = (self.call)(self.session, ptr, len);
                (self.dealloc)(ptr, len);
                if failed != 0 {
                    return Err("native module dispatch failed".into());
                }
                let out_len = (self.output_len)(self.session) as usize;
                if out_len > exact_logic_abi::MAX_MESSAGE {
                    return Err("native module reply too large".into());
                }
                let out = (self.output)(self.session) as *const u8;
                if out.is_null() && out_len != 0 {
                    return Err("native module reply is missing".into());
                }
                Ok(std::slice::from_raw_parts(out, out_len).to_vec())
            }
        }
    }

    impl Drop for Loaded {
        fn drop(&mut self) {
            // SAFETY: session and module are owned here; the session
            // ends before its code is unloaded.
            unsafe {
                (self.destroy)(self.session);
                FreeLibrary(self.module);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_data_seam::{DataError, DataSource, SocketOp};
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};

    /// In-process stand-in for the cdylib: the same Session the
    /// export macro wraps, so the handshake, call path and staged
    /// host work tested here are the ones the DLL runs.
    struct Fixture(exact_logic_abi::Session<FixtureData>);

    #[derive(Default)]
    struct FixtureData {
        socket_resource: Option<usize>,
        frames: Arc<Mutex<Vec<String>>>,
        native: exact_data_seam::Native,
        rows_asks: Arc<Mutex<usize>>,
    }

    impl DataSource for FixtureData {
        fn app_id(&self) -> &str {
            "test.fixture"
        }
        fn native(&self) -> Option<exact_data_seam::Native> {
            Some(self.native.clone())
        }
        fn grants(&self) -> &str {
            "net.fetch http:\nnet.websocket ws:"
        }
        fn query(&mut self, source: &str, _args: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer_for(
            &mut self,
            target: Target,
            store: &mut Store,
            source: &str,
            args: &[Value],
        ) -> Result<SeamAnswer, DataError> {
            if source == "link" {
                if let Target::Resource(resource) = target {
                    self.socket_resource = Some(resource);
                }
            }
            self.answer(store, source, args)
        }
        fn parse_for(
            &mut self,
            target: Target,
            store: &mut Store,
            source: &str,
            args: &[Value],
            outcome: Outcome,
        ) -> Result<SeamAnswer, DataError> {
            if source == "link" {
                if let Target::Resource(resource) = target {
                    self.socket_resource = Some(resource);
                }
            }
            self.parse(store, source, args, outcome)
        }
        fn answer(
            &mut self,
            store: &mut Store,
            source: &str,
            args: &[Value],
        ) -> Result<SeamAnswer, DataError> {
            let arg = |i: usize| {
                args.get(i)
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_string()
            };
            match source {
                "greeting" => Ok(SeamAnswer::Now(Value::from("hello"))),
                "echo" => Ok(SeamAnswer::Now(
                    args.first().cloned().unwrap_or(Value::Unit),
                )),
                "stored" => Ok(SeamAnswer::Later(Request::storage(
                    br#"{"version":1,"op":"fs.atomicWriteFile","args":{"path":"app:/data/note.txt","text":"kept"}}"#
                        .to_vec(),
                ))),
                "fetched" => Ok(SeamAnswer::Later(Request::get(&arg(0)))),
                // An attachment upload: the body is the staged app
                // file, read host-side, under its own deadline.
                "upload" => Ok(SeamAnswer::Later(
                    Request::post_json(&arg(0), "")
                        .header("x-koko-filename", "a.bin")
                        .body_from("app:/data/attachments/a.bin")
                        .timeout(
                            args.get(1)
                                .and_then(|value| value.as_number())
                                .map_or(120_000, |ms| ms as u32),
                        ),
                )),
                "link" => Ok(SeamAnswer::Later(Request::socket(&arg(0)))),
                "rows" => {
                    store.observe_topic("daemon");
                    *self.rows_asks.lock().unwrap() += 1;
                    let word = self
                        .frames
                        .lock()
                        .unwrap()
                        .last()
                        .cloned()
                        .unwrap_or_else(|| "none".into());
                    Ok(SeamAnswer::Now(Value::record(vec![Value::str(&word)])))
                }
                "sendIt" => {
                    if let Some(resource) = self.socket_resource {
                        store.stage_socket(resource, SocketOp::Text("hello".into()));
                    }
                    Ok(SeamAnswer::Now(Value::from("sent")))
                }
                _ => Err(DataError::UnknownSource(source.into())),
            }
        }
        fn parse(
            &mut self,
            store: &mut Store,
            source: &str,
            _args: &[Value],
            outcome: Outcome,
        ) -> Result<SeamAnswer, DataError> {
            match (source, outcome) {
                ("stored", Outcome::Storage(bytes)) => Ok(SeamAnswer::Now(Value::from(format!(
                    "stored:{}",
                    String::from_utf8_lossy(&bytes)
                )))),
                ("upload", Outcome::Response(response)) => {
                    Ok(SeamAnswer::Now(Value::from(format!(
                        "{}:{}",
                        response.status,
                        String::from_utf8_lossy(&response.body)
                    ))))
                }
                ("upload", Outcome::Failed { kind, message }) => Ok(SeamAnswer::Now(Value::from(
                    format!("failed:{kind:?}:{message}"),
                ))),
                ("fetched", Outcome::Response(response)) => {
                    Ok(SeamAnswer::Now(Value::from(format!(
                        "{}:{}",
                        response.status,
                        String::from_utf8_lossy(&response.body)
                    ))))
                }
                ("link", Outcome::Message(message)) if message.event == "open" => {
                    if let Some(resource) = self.socket_resource {
                        store.stage_socket(resource, SocketOp::Text("ping".into()));
                    }
                    Ok(SeamAnswer::Now(Value::from("open")))
                }
                ("link", Outcome::Message(message)) => {
                    self.frames.lock().unwrap().push(message.data.clone());
                    self.native.changed("daemon");
                    Ok(SeamAnswer::Now(Value::from(message.data)))
                }
                ("link", Outcome::Closed { .. } | Outcome::Failed { .. }) => {
                    Ok(SeamAnswer::Now(Value::from("ended")))
                }
                _ => Err(DataError::Unavailable("unexpected outcome".into())),
            }
        }
    }

    impl RawModule for Fixture {
        fn dispatch(&mut self, input: &[u8]) -> Result<Vec<u8>, String> {
            self.0.dispatch(input)?;
            Ok(self.0.output().to_vec())
        }
    }

    fn plan_bytes() -> Vec<u8> {
        // Bind decodes the plan, so the fixture binds a real one
        // whose resources name the fixture's sources.
        contract::compile(
            "type Reply = { ok: bool }\n\
             component App\n\
             \x20 resource link = link() as shape Reply\n\
             \x20 resource stored = stored() as shape Reply\n\
             \x20 resource fetched = fetched() as shape Reply\n\
             \x20 resource upload = upload() as shape Reply\n\
             \x20 view\n\
             \x20   column\n\
             \x20     text \"fixture\"\n",
        )
        .unwrap()
        .encode()
    }

    fn session(frames: Arc<Mutex<Vec<String>>>) -> ModuleSession<Fixture> {
        let data = FixtureData {
            frames,
            ..Default::default()
        };
        let raw = Fixture(exact_logic_abi::Session::new(data));
        ModuleSession::open(raw, &plan_bytes()).unwrap()
    }

    fn call(
        session: &mut ModuleSession<Fixture>,
        source: &str,
        args: &[Value],
    ) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        session.call(
            source,
            args,
            Box::new(move |result| {
                // Value is not Send; cross as encoded bytes.
                let encoded = result.map(|value| {
                    let mut writer = exact_plan::bytes::Writer::default();
                    value.encode(&mut writer);
                    writer.into_vec()
                });
                let _ = tx.send(encoded);
            }),
        );
        rx.recv_timeout(Duration::from_secs(10))
            .expect("call answered")
            .map(|bytes| Value::from_bytes(&bytes).unwrap())
    }

    #[test]
    fn handshake_and_call_answer_from_the_module() {
        let mut session = session(Arc::default());
        assert_eq!(session.app_id, "test.fixture");
        assert_eq!(
            call(&mut session, "greeting", &[]).unwrap(),
            Value::from("hello")
        );
        assert_eq!(
            call(&mut session, "echo", &[Value::Number(41.0)]).unwrap(),
            Value::Number(41.0)
        );
        let unknown = call(&mut session, "nope", &[]).unwrap_err();
        assert!(unknown.contains("nope"), "{unknown}");
    }

    #[test]
    fn later_storage_and_http_round_trip() {
        let dir =
            std::env::temp_dir().join(format!("exact-windows-carrier-{}", std::process::id()));
        // SAFETY: only this test reads the carrier data dir.
        unsafe { std::env::set_var("EXACT_WINDOWS_DATA_DIR", &dir) };
        let mut session = session(Arc::default());
        let stored = call(&mut session, "stored", &[]).unwrap();
        assert_eq!(stored, Value::from("stored:{\"ok\":true}"));
        assert_eq!(
            std::fs::read_to_string(dir.join("data/note.txt")).unwrap(),
            "kept"
        );

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\ndaemon-ok")
                .unwrap();
        });
        let fetched = call(
            &mut session,
            "fetched",
            &[Value::from(format!("http://{addr}/session"))],
        )
        .unwrap();
        assert_eq!(fetched, Value::from("200:daemon-ok"));
        server.join().unwrap();
    }

    /// An attachment upload round-trips: the module stages a
    /// `body_from` request with its 120 s deadline, the carrier
    /// reads the staged app file host-side and posts its bytes,
    /// and the daemon's reply folds back through parse. A missing
    /// file and a deadline the server outlasts fail by name,
    /// never as an empty upload.
    #[test]
    fn later_upload_posts_the_staged_file_body() {
        let dir =
            std::env::temp_dir().join(format!("exact-windows-carrier-{}", std::process::id()));
        // SAFETY: the same directory the storage test names, so
        // parallel tests agree on where app:/ storage lives.
        unsafe { std::env::set_var("EXACT_WINDOWS_DATA_DIR", &dir) };
        let staged = dir.join("data/attachments/a.bin");
        std::fs::create_dir_all(staged.parent().unwrap()).unwrap();
        std::fs::write(&staged, b"attachment-bytes\x00\xff").unwrap();
        let mut session = session(Arc::default());

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let server_seen = seen.clone();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let read = stream.read(&mut chunk).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&request).to_lowercase();
                if let Some(head) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if request.len() >= head + 4 + length {
                        break;
                    }
                }
            }
            *server_seen.lock().unwrap() = request;
            stream
                .write_all(
                    b"HTTP/1.1 201 Created\r\ncontent-length: 16\r\n\r\n{\"id\":\"asset-1\"}",
                )
                .unwrap();
        });
        let uploaded = call(
            &mut session,
            "upload",
            &[Value::from(format!("http://{addr}/assets"))],
        )
        .unwrap();
        assert_eq!(uploaded, Value::from("201:{\"id\":\"asset-1\"}"));
        server.join().unwrap();
        let request = seen.lock().unwrap().clone();
        let text = String::from_utf8_lossy(&request);
        assert!(text.starts_with("POST /assets"), "{text}");
        assert!(text.contains("x-koko-filename: a.bin"), "{text}");
        assert!(
            request.ends_with(b"attachment-bytes\x00\xff"),
            "the staged file is the body: {text}"
        );

        // The deadline crosses too: a server slower than it ends
        // the exchange as a timeout instead of hanging the upload.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request);
            std::thread::sleep(Duration::from_secs(2));
            let _ = stream.write_all(b"HTTP/1.1 201 Created\r\ncontent-length: 2\r\n\r\nok");
        });
        let timed_out = call(
            &mut session,
            "upload",
            &[
                Value::from(format!("http://{addr}/assets")),
                Value::Number(200.0),
            ],
        )
        .unwrap();
        let message = timed_out.as_str().unwrap_or_default();
        assert!(message.starts_with("failed:Timeout:"), "{message}");
        server.join().unwrap();

        // A staged file that is gone fails by name before any
        // request is sent.
        std::fs::remove_file(&staged).unwrap();
        let missing = call(
            &mut session,
            "upload",
            &[Value::from(format!("http://{addr}/assets"))],
        )
        .unwrap();
        let message = missing.as_str().unwrap_or_default();
        assert!(message.starts_with("failed:NotFound:"), "{message}");
        assert!(message.contains("app:/data/attachments/a.bin"), "{message}");
    }

    #[test]
    fn later_socket_stream_folds_frames_and_sends() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let server_seen = seen.clone();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            for _ in 0..2 {
                match socket.read().unwrap() {
                    tungstenite::Message::Text(text) => {
                        server_seen.lock().unwrap().push(text.to_string());
                        if text == "ping" {
                            socket
                                .send(tungstenite::Message::Text("pong".into()))
                                .unwrap();
                        }
                    }
                    _ => {}
                }
            }
            let _ = socket.close(None);
        });
        let frames = Arc::new(Mutex::new(Vec::new()));
        let mut session = session(frames.clone());
        let opened = call(
            &mut session,
            "link",
            &[Value::from(format!("ws://{addr}/ws"))],
        )
        .unwrap();
        assert_eq!(opened, Value::from("open"));
        // The open parse staged "ping"; the reply folds on pump.
        for _ in 0..100 {
            session.pump();
            if !frames.lock().unwrap().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(frames.lock().unwrap().as_slice(), ["pong"]);
        // A mutation stages a frame on the open socket.
        assert_eq!(
            call(&mut session, "sendIt", &[]).unwrap(),
            Value::from("sent")
        );
        server.join().unwrap();
        assert_eq!(seen.lock().unwrap().as_slice(), ["ping", "hello"]);
    }
    /// The engine end of the announce: a socket frame folds, the
    /// module announces the topic its rows watch, and the next
    /// settle re-asks them with no input turn in between.
    #[test]
    fn a_socket_frame_announce_refreshes_watching_resources_live() {
        struct FixtureCalls {
            session: Arc<Mutex<ModuleSession<Fixture>>>,
            refresh: Arc<Mutex<Vec<String>>>,
        }
        impl Calls for FixtureCalls {
            fn call(&mut self, source: &str, args: &[Value], answer: Answer) {
                self.session.lock().unwrap().call(
                    source,
                    args,
                    Box::new(move |result| answer.give(result)),
                );
            }
            fn take_refresh(&mut self) -> Option<Vec<String>> {
                let queued = std::mem::take(&mut *self.refresh.lock().unwrap());
                (!queued.is_empty()).then_some(queued)
            }
        }

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            // The open parse stages "ping"; answer it, then hold
            // the socket open until the test drops it.
            loop {
                match socket.read() {
                    Ok(tungstenite::Message::Text(text)) if text == "ping" => {
                        socket
                            .send(tungstenite::Message::Text("pong".into()))
                            .unwrap();
                    }
                    Ok(tungstenite::Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });

        let plan = contract::compile(&format!(
            "type Reply = {{ ok: bool }}\n\
             type Word = {{ word: string }}\n\
             component App:\n\
             \x20 resource link = link(\"ws://{addr}/ws\") as shape Reply\n\
             \x20 resource rows = rows() as shape Word\n\
             \x20 view:\n\
             \x20   column:\n\
             \x20     text (pending(rows) ? \"waiting\" : rows.word) testId=\"rows\"\n\
             \x20     text (pending(link) ? \"waiting\" : \"linked\") testId=\"link\"\n"
        ))
        .unwrap();
        let frames = Arc::new(Mutex::new(Vec::new()));
        let rows_asks = Arc::new(Mutex::new(0usize));
        let data = FixtureData {
            frames: frames.clone(),
            rows_asks: rows_asks.clone(),
            ..Default::default()
        };
        let mut session =
            ModuleSession::open(Fixture(exact_logic_abi::Session::new(data)), &plan.encode())
                .unwrap();
        let refresh: Arc<Mutex<Vec<String>>> = Arc::default();
        let queued = refresh.clone();
        session.set_on_refresh(Box::new(move |sources| {
            queued.lock().unwrap().extend(sources);
        }));
        let session = Arc::new(Mutex::new(session));
        let calls = FixtureCalls {
            session: session.clone(),
            refresh: refresh.clone(),
        };
        let mut host = display::Host::boot(plan, "/", calls, (), (320, 240)).unwrap();
        host.frame().unwrap();
        assert_eq!(host.text("rows").as_deref(), Some("none"));
        assert_eq!(*rows_asks.lock().unwrap(), 1);

        // The daemon frame arrives and folds on pump; nothing is
        // pressed, typed or otherwise interacted with.
        for _ in 0..100 {
            session.lock().unwrap().pump();
            if !frames.lock().unwrap().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(frames.lock().unwrap().as_slice(), ["pong"]);
        assert_eq!(refresh.lock().unwrap().as_slice(), ["rows"]);

        host.settle().unwrap();
        host.frame().unwrap();
        assert_eq!(host.text("rows").as_deref(), Some("pong"));
        assert_eq!(*rows_asks.lock().unwrap(), 2);
        drop(host);
        drop(session);
        let _ = server.join();
    }
}
