//! The Apple worker owns Core, the loader and each transport exchange (LLP 1250.001 D2/D3).
//! Only ticket identities cross to main. Main reads the published frame without waiting on Core.
use exact_apple_session::{
    core_engine, core_styled_engine, CoreEngine, Measure, PlatformMeasure, PlatformStyledMeasure,
    SessionLoader, StyledMeasure, BODY_CEILING,
};
use exact_engine_api::*;
use exact_engine_worker::{Mailbox, Notification, Worker};
use exact_loader::{faults::Faults, Exchange, Loaded};
use exact_scene::{Revision, Target};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::c_void;
use std::ptr;
use std::slice;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};

type FixturesRx = Arc<(AtomicBool, Mutex<Option<Vec<u8>>>)>;

fn take_faults(rx: &FixturesRx) -> Option<Faults> {
    if !rx.0.load(Ordering::Acquire) {
        return None;
    }
    let bytes = {
        let mut g = rx.1.lock().unwrap();
        rx.0.store(false, Ordering::Release);
        g.take()?
    };
    let text = core::str::from_utf8(&bytes).ok()?;
    Faults::new(exact_apple_session::parse_fixture_rows(text).ok()?).ok()
}

fn trim_deque<T>(q: &mut VecDeque<T>) {
    if q.is_empty() && q.capacity() > 32 {
        q.shrink_to(8);
    }
}

fn pop_trimmed<T>(q: &Mutex<VecDeque<T>>) -> Option<T> {
    let mut g = q.lock().unwrap();
    let item = g.pop_front();
    trim_deque(&mut g);
    item
}

const WORKER_QUEUE_CAPACITY: usize = 64;

/// `Send + 'static` capability token crossing between the worker thread and main transport host.
#[derive(Clone, Debug)]
struct WorkerCapability {
    ticket: Ticket,
    info: CapabilityInfo,
    #[cfg(exact_mac_calls)]
    app_call: Option<<CoreEngine as Engine>::Capability>,
    #[cfg(exact_mac_modules)]
    module: Option<modules::Answer>,
}

use commands::HostWake;

/// Metadata published atomically alongside each revision so main never blocks on the worker.
#[derive(Default)]
struct PublishedMeta {
    #[cfg(exact_wakelock)]
    wakelock: Option<exact_apple_session::WakeRecord>,
    #[cfg(any(test, feature = "worker-haptics"))]
    haptics: Vec<u8>,
    #[cfg(feature = "clipboard-writer")]
    clipboard: Vec<String>,
    #[cfg(not(exact_host_appkit))]
    quiet: BTreeMap<u32, (f64, f64)>,
    #[cfg(any(exact_host_appkit, test))]
    appkit: mac::Projection,
    #[cfg(not(exact_host_appkit))]
    shown_identity: Option<ShownIdentity>,
    armed_deadline: Option<ArmedDeadline>,
    kept_bytes: Option<Vec<u8>>,
    url: String,
    error: Option<String>,
    closed: bool,
    wake: Option<Arc<HostWake>>,
    ready_cond: bool,
    publish_seq: u64,
}

/// Shared clock state between the main thread and worker thread.
/// Keeps the worker on one monotonic epoch before and after `exact_worker_live_clock`
/// so switching to `hostNow()` never produces an epoch jump.
struct SharedClock {
    now_fn: Option<unsafe extern "C" fn() -> f64>,
    boot: std::time::Instant,
    host_origin: Option<f64>,
    last_ms: f64,
}

impl SharedClock {
    fn new() -> Self {
        Self {
            now_fn: None,
            boot: std::time::Instant::now(),
            host_origin: None,
            last_ms: 0.0,
        }
    }

    fn set_host(&mut self, now: unsafe extern "C" fn() -> f64) -> Result<(), &'static str> {
        let host_now = exact_apple_session::validate_live_clock_sample(unsafe { now() })?;
        self.now_fn = Some(now);
        // Align host uptime samples back to the worker's boot epoch so deadlines,
        // wakes, and launch wall time share one monotonic origin even before open.
        if self.host_origin.is_none() {
            let local_now = (self.boot.elapsed().as_secs_f64() * 1000.0).max(self.last_ms);
            self.host_origin = Some(host_now - local_now);
        }
        Ok(())
    }

    fn sample(&mut self) -> f64 {
        let raw = if let Some(f) = self.now_fn {
            let host = unsafe { f() };
            match self.host_origin {
                Some(origin) => host - origin,
                None => host,
            }
        } else {
            self.boot.elapsed().as_secs_f64() * 1000.0
        };
        let value = if raw.is_finite() {
            raw.max(self.last_ms)
        } else {
            self.last_ms
        };
        self.last_ms = value;
        value
    }

    fn project_deadline(&self, deadline: exact_engine_api::Deadline, host_now: f64) -> (f64, f64) {
        crate::entries::project_deadline(deadline, host_now, self.host_origin.unwrap_or(0.0))
    }

    fn to_engine_ms(&self, host_ms: f64) -> f64 {
        match self.host_origin {
            Some(origin) => host_ms - origin,
            None => host_ms,
        }
    }
}

// Each queued clock marker consumes exactly one payload, even if a later
// deadline arrives before the worker reaches an earlier image measurement.
enum WorkerSignal {
    #[cfg(exact_button_metrics)]
    Buttons(exact_apple_session::button_metrics::Snapshot),
    Deadline(ArmedDeadline, f64),
    #[cfg(exact_wall_clock)]
    WallClock,
    #[cfg(all(exact_host_appkit, exact_native))]
    Shortcut(Target, ShownIdentity, u64),
    #[cfg(exact_canvas_images)]
    ImageSizes(Vec<exact_apple_session::ImageSize>),
    #[cfg(exact_mac_reader)]
    ReaderSize(mac::ReaderSize),
}

fn admit_signal<T>(
    pending: &mut VecDeque<T>,
    payload: T,
    post: impl FnOnce() -> Result<u64, Verdict>,
) -> Result<u64, Verdict> {
    pending.push_back(payload);
    let result = post();
    if result.is_err() {
        pending.pop_back();
    }
    result
}

/// Worker-owned `Engine` wrapper around `SessionLoader<CoreEngine>`.
struct WorkerCore {
    loaded: SessionLoader<CoreEngine>,
    meta: Arc<(Mutex<PublishedMeta>, Condvar)>,
    fixtures_rx: FixturesRx,
    clock: Arc<Mutex<SharedClock>>,
    pending_signals: Arc<Mutex<VecDeque<WorkerSignal>>>,
    pending_shown: Arc<Mutex<VecDeque<ShownIdentity>>>,
    pending_kept_seed: Arc<Mutex<Option<Vec<u8>>>>,
    #[cfg(all(exact_host_appkit, exact_native))]
    requests: mac::WindowRequests,
    #[cfg(any(exact_host_appkit, test))]
    recovery: mac::Recovery,
    #[cfg(any(exact_host_appkit, test))]
    deadline_changed: bool,
    #[cfg(exact_mac_modules)]
    modules: modules::Publisher,
    live_scroll_nodes: BTreeSet<u32>,
    live_exchanges: BTreeMap<Ticket, Exchange>,
}

impl WorkerCore {
    fn new_input(&mut self) {
        #[cfg(any(exact_host_appkit, test))]
        self.recovery.resume();
    }

    #[cfg(not(exact_host_appkit))]
    fn refresh_quiet(&self, quiet: &mut BTreeMap<u32, (f64, f64)>) {
        if self.live_scroll_nodes.is_empty() {
            quiet.clear();
            return;
        }
        quiet.retain(|node, _| self.live_scroll_nodes.contains(node));
        for &node in &self.live_scroll_nodes {
            match self.loaded.engine.scroll_quiet_interval(node) {
                Some(iv) => {
                    quiet.insert(node, iv);
                }
                None => {
                    quiet.remove(&node);
                }
            }
        }
    }

    #[cfg(any(exact_host_appkit, test))]
    fn quiet_intervals(&self) -> BTreeMap<u32, (f64, f64)> {
        let mut quiet = BTreeMap::new();
        for &node in &self.live_scroll_nodes {
            if let Some(iv) = self.loaded.engine.scroll_quiet_interval(node) {
                quiet.insert(node, iv);
            }
        }
        quiet
    }

    pub(super) fn refresh_meta(&mut self) {
        #[cfg(not(exact_host_appkit))]
        let shown = self.loaded.engine.shown_identity();
        let armed = self.loaded.engine.armed_deadline();
        let kept = self.loaded.take_kept();
        let url = self.loaded.url();
        let mut m = self.meta.0.lock().unwrap();
        // Earlier turns may still report a timer already in the worker queue.
        let armed = armed.filter(|a| {
            !self.pending_signals.lock().unwrap().iter().any(|signal| {
                matches!(signal, WorkerSignal::Deadline(b, _) if a.construction == b.construction && a.owner == b.owner)
            })
        });
        #[cfg(not(exact_host_appkit))]
        {
            m.shown_identity = Some(shown);
            self.refresh_quiet(&mut m.quiet);
        }
        #[cfg(any(exact_host_appkit, test))]
        {
            // A receipt may release a timer without publishing another scene.
            // Advancing the clock alone leaves the existing host wake valid.
            let key =
                |a: ArmedDeadline| (a.construction, a.owner, a.time.at_ms, a.time.tolerance_ms);
            self.deadline_changed |= m.armed_deadline.map(key) != armed.map(key);
        }
        m.armed_deadline = armed;
        m.url = url;
        if let Some(bytes) = kept {
            m.kept_bytes = Some(bytes);
            // A kept answer can change without producing a scene revision.
            #[cfg(exact_host_appkit)]
            if let Some(wake) = m.wake.clone() {
                drop(m);
                wake.call();
            }
        }
    }

    fn advance_loader_clock(&mut self) {
        let now = self.clock.lock().unwrap().sample();
        if now.is_finite() && now >= 0.0 {
            self.loaded.set_now(now as u64);
        }
    }

    fn apply_pending_fixtures(&mut self) {
        if let Some(faults) = take_faults(&self.fixtures_rx) {
            self.loaded.faults = faults;
            let now = self.loaded.now();
            self.loaded.settle(now);
        }
    }

    fn post_event(&mut self, event: Event) -> Verdict {
        self.new_input();
        self.apply_pending_fixtures();
        self.advance_loader_clock();
        match event {
            Event::Clock { by_ms: None } => match pop_trimmed(&self.pending_signals) {
                #[cfg(all(exact_host_appkit, exact_native))]
                Some(WorkerSignal::Shortcut(target, shown, request)) => {
                    self.requests.shortcut = Some(request);
                    self.loaded.engine.post_shown(
                        shown,
                        target.revision,
                        target.generation,
                        Event::Press { node: target.node },
                    )
                }
                #[cfg(exact_button_metrics)]
                Some(WorkerSignal::Buttons(snapshot)) => snapshot.install(&mut self.loaded.engine),
                #[cfg(exact_wall_clock)]
                Some(WorkerSignal::WallClock) => match self.loaded.engine.refresh_wall_clock() {
                    Ok(()) => Verdict::Accepted,
                    Err(_) => Verdict::CommitRefused,
                },
                Some(WorkerSignal::Deadline(arm, now_ms)) => {
                    self.loaded.engine.post_deadline(arm, now_ms)
                }
                #[cfg(exact_canvas_images)]
                Some(WorkerSignal::ImageSizes(sizes)) => self.loaded.engine.image_sizes(&sizes),
                #[cfg(exact_mac_reader)]
                Some(WorkerSignal::ReaderSize(size)) => size.apply(&mut self.loaded.engine),
                None => Verdict::Dropped,
            },
            Event::Shown {
                revision,
                generation,
                input,
            } => {
                let Some(identity) = pop_trimmed(&self.pending_shown) else {
                    return Verdict::WrongSession;
                };
                #[cfg(exact_mac_reader)]
                if !self.reader_event_current(&input) {
                    return Verdict::Dropped;
                }
                return self
                    .loaded
                    .engine
                    .post_shown(identity, revision, generation, *input);
            }
            other => self.loaded.post(other),
        }
    }

    fn record_scroll_nodes_from(live: &mut BTreeSet<u32>, rev: &Revision) -> bool {
        let mut changed = rev.header.whole != 0;
        if changed {
            live.clear();
        }
        // A replacement can reuse the removed node number in this revision.
        for rem in &rev.removals {
            if rem.table == exact_scene::Table::Node as u32 {
                changed |= live.remove(&(rem.key as u32));
            }
        }
        for n in &rev.nodes {
            if n.flags & exact_scene::flag::SCROLLS != 0 {
                changed |= live.insert(n.node);
            } else {
                changed |= live.remove(&n.node);
            }
        }
        changed
    }
}

impl Engine for WorkerCore {
    type Capability = WorkerCapability;

    fn info(c: &Self::Capability) -> CapabilityInfo {
        c.info.clone()
    }

    fn post(&mut self, event: Event) -> Verdict {
        #[cfg(exact_mac_modules)]
        let gesture = modules::gesture(&event);
        let v = self.post_event(event);
        #[cfg(exact_mac_modules)]
        self.modules.posted(gesture, v);
        v
    }

    fn post_worker(&mut self, event: Event, _arrival: Option<Arrival>) -> Result<Verdict, Event> {
        #[cfg(all(exact_host_appkit, exact_native))]
        return Ok(self.post_window_input(event));
        #[cfg(not(all(exact_host_appkit, exact_native)))]
        Ok(self.post(event))
    }

    fn run(&mut self) -> Verdict {
        self.apply_pending_fixtures();
        self.advance_loader_clock();
        let v = self.loaded.run();
        #[cfg(exact_mac_modules)]
        self.modules.committed(v);
        #[cfg(all(exact_host_appkit, exact_native))]
        self.finish_window_input(v);
        let now = self.loaded.now();
        self.loaded.settle(now);
        self.loaded.forget_turns(self.loaded.next_turn_index());
        v
    }

    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        self.apply_pending_fixtures();
        self.loaded.sync(question)
    }

    fn deliver(&mut self, capability: &Self::Capability, reply: Reply) -> Verdict {
        self.new_input();
        self.advance_loader_clock();
        #[cfg(exact_mac_modules)]
        if let Some(answer) = capability.module {
            return self.deliver_module(answer, reply);
        }
        #[cfg(exact_mac_calls)]
        if let Some(ticket) = &capability.app_call {
            let verdict = self.loaded.engine.deliver(ticket, reply);
            let now = self.loaded.now();
            self.loaded.settle(now);
            self.loaded.forget_turns(self.loaded.next_turn_index());
            return verdict;
        }
        let Some(exchange) = self.live_exchanges.remove(&capability.ticket) else {
            return Verdict::Dropped;
        };
        let v = self.loaded.deliver(&exchange, reply);
        self.loaded.settle(self.loaded.now());
        v
    }

    fn resize(&mut self, viewport: Viewport) -> Verdict {
        self.new_input();
        self.apply_pending_fixtures();
        self.advance_loader_clock();
        let v = self.loaded.resize(viewport);
        #[cfg(all(exact_host_appkit, exact_native))]
        self.requests.geometry(v);
        self.loaded.settle(self.loaded.now());
        v
    }

    fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        #[cfg(all(exact_host_appkit, exact_native))]
        let v = self.acknowledge_window(a);
        #[cfg(not(all(exact_host_appkit, exact_native)))]
        let v = self.loaded.acknowledge(a);
        v
    }

    fn refuse(&mut self, a: Acknowledgement) -> Verdict {
        let v = self.loaded.refuse(a);
        #[cfg(any(exact_host_appkit, test))]
        self.recovery.refused(v);
        v
    }

    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        self.new_input();
        self.apply_pending_fixtures();
        self.advance_loader_clock();
        let kept_seed = self.pending_kept_seed.lock().unwrap().take();
        let res = match kept_seed {
            Some(bytes) => self.loaded.open_kept(url, &bytes),
            None => self.loaded.open(url),
        };
        if res.is_ok() {
            let now = self.loaded.now();
            self.loaded.settle(now);
            self.loaded.forget_turns(self.loaded.next_turn_index());
        }
        res
    }

    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        #[cfg(all(exact_host_appkit, exact_core_product))]
        self.loaded.engine.sync_auth_fence();
        #[cfg(any(exact_host_appkit, test))]
        if matches!(self.recovery, mac::Recovery::Waiting) {
            return Ok(None);
        }
        #[cfg(exact_host_appkit)]
        self.loaded
            .engine
            .prepare_list_viewports()
            .map_err(|v| format!("initial list measurement: {v:?}"))?;
        let rev = self.loaded.take_revision()?;
        if let Some(ref r) = rev {
            let _scrolls_changed = Self::record_scroll_nodes_from(&mut self.live_scroll_nodes, r);
            #[cfg(any(exact_host_appkit, test))]
            self.prepare_frame(r, _scrolls_changed);
        }
        #[cfg(all(exact_host_appkit, exact_native))]
        self.finish_window_projection(rev.is_some());
        Ok(rev)
    }

    fn take_work(&mut self) -> Vec<Work<Self::Capability>> {
        self.apply_pending_fixtures();
        self.advance_loader_clock();
        #[cfg(all(exact_mac_calls, not(exact_mac_modules)))]
        self.publish_calls();
        let pending = self.loaded.take_work();
        if pending.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(pending.len());
        for work in pending {
            let info = work.capability.info();
            let ticket = info.ticket;
            self.live_exchanges.insert(ticket, work.capability);
            out.push(Work {
                capability: WorkerCapability {
                    ticket,
                    info,
                    #[cfg(exact_mac_calls)]
                    app_call: None,
                    #[cfg(exact_mac_modules)]
                    module: None,
                },
                target: work.target,
                method: work.method,
                url: work.url,
                headers: work.headers,
                body: work.body,
                forced: work.forced,
                cacheable: work.cacheable,
            });
        }
        out
    }

    fn take_cancelled(&mut self) -> Vec<Ticket> {
        let cancelled = self.loaded.take_cancelled();
        for t in &cancelled {
            self.live_exchanges.remove(t);
        }
        cancelled
    }

    fn url(&self) -> String {
        self.loaded.url()
    }

    fn turns(&self, from: u64) -> Vec<Turn> {
        self.loaded.turns(from)
    }

    fn forget_turns(&mut self, before: u64) {
        self.loaded.forget_turns(before);
    }

    fn next_turn_index(&self) -> u64 {
        self.loaded.next_turn_index()
    }
}

/// Main-thread handle to an off-main `CoreEngine` session (`LLP 1250.001`).
pub struct WorkerSession {
    worker: Option<Worker<WorkerCore>>,
    meta: Arc<(Mutex<PublishedMeta>, Condvar)>,
    fixtures_rx: FixturesRx,
    clock: Arc<Mutex<SharedClock>>,
    pending_signals: Arc<Mutex<VecDeque<WorkerSignal>>>,
    pending_shown: Arc<Mutex<VecDeque<ShownIdentity>>>,
    pending_kept_seed: Arc<Mutex<Option<Vec<u8>>>>,
    drained: exact_engine_worker::Published<WorkerCapability>,
    output: String,
    error: String,
    work_queue: VecDeque<Work<WorkerCapability>>,
    cancelled_queue: VecDeque<Ticket>,
    pending_replies: VecDeque<(WorkerCapability, Reply)>,
    wait_next_take_ms: u64,
    #[cfg(any(exact_host_appkit, test))]
    edits: BTreeMap<u32, (u32, u64)>,
    last_scroll_offset: BTreeMap<u32, f64>,
    viewport_height: f64,
}

impl WorkerSession {
    fn queue_signal(&self, signal: WorkerSignal) -> Result<u64, Verdict> {
        let worker = self.worker.as_ref().ok_or(Verdict::Ended)?;
        let mut pending = self.pending_signals.lock().unwrap();
        admit_signal(&mut pending, signal, || {
            worker.post_reserving_slot(Event::Clock { by_ms: None })
        })
    }

    fn empty(error: String, viewport_height: f64) -> Self {
        Self {
            worker: None,
            meta: Arc::new((Mutex::new(PublishedMeta::default()), Condvar::new())),
            fixtures_rx: Arc::new((AtomicBool::new(false), Mutex::new(None))),
            clock: Arc::new(Mutex::new(SharedClock::new())),
            pending_signals: Arc::new(Mutex::new(VecDeque::new())),
            pending_shown: Arc::new(Mutex::new(VecDeque::new())),
            pending_kept_seed: Arc::new(Mutex::new(None)),
            drained: Default::default(),
            output: String::new(),
            error,
            work_queue: VecDeque::new(),
            cancelled_queue: VecDeque::new(),
            pending_replies: VecDeque::new(),
            wait_next_take_ms: 0,
            #[cfg(any(exact_host_appkit, test))]
            edits: BTreeMap::new(),
            last_scroll_offset: BTreeMap::new(),
            viewport_height,
        }
    }

    fn failed(error: String) -> Self {
        Self::empty(error, 844.0)
    }

    fn start(
        construct: impl FnOnce(Mailbox<WorkerCapability>) -> Result<CoreEngine, String> + Send + 'static,
        open_at_creation: bool,
        viewport_height: f64,
    ) -> Self {
        let mut session = Self::empty(String::new(), viewport_height);
        let meta_construct = session.meta.clone();
        let fixtures_construct = session.fixtures_rx.clone();
        let clock_construct = session.clock.clone();
        let clock_core = session.clock.clone();
        let signals_construct = session.pending_signals.clone();
        let shown_construct = session.pending_shown.clone();
        let kept_construct = session.pending_kept_seed.clone();
        let meta_wake = session.meta.clone();

        let started = Worker::start_with_host(
            WORKER_QUEUE_CAPACITY,
            move |mailbox| {
                // Run the dedicated engine thread at QOS_CLASS_USER_INTERACTIVE (0x21)
                // on Apple silicon so scroll layout executes on P-cores immediately.
                #[cfg(any(target_os = "ios", target_os = "macos"))]
                unsafe {
                    extern "C" {
                        fn pthread_set_qos_class_self_np(qos: u32, rel_prio: i32) -> i32;
                    }
                    let _ = pthread_set_qos_class_self_np(0x21, 0);
                }
                let engine = construct(mailbox);
                #[cfg(all(exact_host_appkit, exact_native))]
                let engine = engine.and_then(|e| mac::install_inputs(e, &meta_construct));
                let engine = match engine {
                    Ok(mut e) => {
                        let _ = e
                            .live_clock(Box::new(move || clock_construct.lock().unwrap().sample()));
                        e
                    }
                    Err(err) => {
                        let mut m = meta_construct.0.lock().unwrap();
                        m.error = Some(err);
                        m.ready_cond = true;
                        meta_construct.1.notify_all();
                        panic!("worker core construction failed");
                    }
                };
                let mut loaded: SessionLoader<CoreEngine> =
                    Loaded::with_turn_count(engine, Faults::default(), BODY_CEILING, |e| {
                        e.next_turn_index() as usize
                    });
                if let Some(faults) = take_faults(&fixtures_construct) {
                    loaded.faults = faults;
                }
                if open_at_creation {
                    let _ = loaded.open("/");
                    loaded.settle(0);
                    loaded.forget_turns(loaded.next_turn_index());
                }
                let mut core = WorkerCore {
                    loaded,
                    meta: meta_construct.clone(),
                    fixtures_rx: fixtures_construct,
                    clock: clock_core,
                    pending_signals: signals_construct,
                    pending_shown: shown_construct,
                    pending_kept_seed: kept_construct,
                    #[cfg(all(exact_host_appkit, exact_native))]
                    requests: mac::WindowRequests::default(),
                    #[cfg(any(exact_host_appkit, test))]
                    recovery: mac::Recovery::Ready,
                    #[cfg(any(exact_host_appkit, test))]
                    deadline_changed: false,
                    #[cfg(exact_mac_modules)]
                    modules: modules::Publisher::default(),
                    live_scroll_nodes: BTreeSet::new(),
                    live_exchanges: BTreeMap::new(),
                };
                core.refresh_meta();
                {
                    let mut m = meta_construct.0.lock().unwrap();
                    m.ready_cond = true;
                    meta_construct.1.notify_all();
                }
                core
            },
            move || {
                let wake = {
                    let mut m = meta_wake.0.lock().unwrap();
                    m.publish_seq = m.publish_seq.wrapping_add(1);
                    meta_wake.1.notify_all();
                    if m.closed {
                        None
                    } else {
                        m.wake.clone()
                    }
                };
                if let Some(w) = wake {
                    w.call();
                }
            },
            #[cfg(exact_host_appkit)]
            Some(mac::apply_window),
            #[cfg(not(exact_host_appkit))]
            None,
            WorkerCore::publish_host_commands,
        );

        match started {
            Ok(worker) => {
                session.worker = Some(worker);
                session
            }
            Err(e) => Self::failed(format!("start Apple worker thread: {e}")),
        }
    }

    fn set_wake(
        &mut self,
        ctx: *mut c_void,
        wake_fn: Option<unsafe extern "C" fn(*mut c_void)>,
        drop_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    ) {
        let host_wake = Arc::new(HostWake {
            ctx: ctx as usize,
            wake: wake_fn,
            drop_fn,
        });
        let (old_wake, trigger_wake) = {
            let mut m = self.meta.0.lock().unwrap();
            let old = m.wake.replace(host_wake.clone());
            let trigger = (m.ready_cond && !m.closed).then_some(host_wake);
            (old, trigger)
        };
        drop(old_wake);
        if let Some(w) = trigger_wake {
            w.call();
        }
    }

    /// Wait up to `timeout_ms` for the worker to publish a revision (bounded non-deadlocking
    /// synchronous fast-path for discontinuous teleports/jumps so landing completes in < 12 ms).
    fn take_waiting_ms(&mut self, timeout_ms: u64) -> Option<Revision> {
        if let Some(rev) = self.drain_mailbox() {
            return Some(rev);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        let mut seen_seq = self.meta.0.lock().unwrap().publish_seq;
        loop {
            if let Some(rev) = self.drain_mailbox() {
                return Some(rev);
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                break;
            }
            let m = self.meta.0.lock().unwrap();
            if m.closed {
                break;
            }
            if m.publish_seq != seen_seq {
                seen_seq = m.publish_seq;
                drop(m);
                continue;
            }
            let (guard, res) = self.meta.1.wait_timeout(m, deadline - now).unwrap();
            seen_seq = guard.publish_seq;
            drop(guard);
            if res.timed_out() {
                break;
            }
        }
        self.drain_mailbox()
    }

    fn drain_mailbox(&mut self) -> Option<Revision> {
        let Some(ref worker) = self.worker else {
            return None;
        };
        #[cfg(all(exact_host_appkit, exact_native))]
        {
            // A command may arrive after AppKit drained its updates. Its wake
            // must deliver it before a later frame can replace the target.
            let meta = self.meta.0.lock().unwrap();
            if !meta.appkit.updates.is_empty() {
                return None;
            }
            worker.drain_into(&mut self.drained);
        }
        #[cfg(not(all(exact_host_appkit, exact_native)))]
        worker.drain_into(&mut self.drained);
        let work = std::mem::take(&mut self.drained.work);
        let cancelled = std::mem::take(&mut self.drained.cancelled);
        self.receive_requests(work, cancelled);
        // Retry after rearming the mailbox so a concurrent drain cannot lose the wake.
        self.retry_replies();
        for n in self.drained.notifications.drain(..) {
            match n {
                Notification::Verdict { verdict, .. } => match verdict {
                    Verdict::Accepted
                    | Verdict::Queued
                    | Verdict::Idle
                    | Verdict::Dropped
                    | Verdict::StaleGeneration
                    | Verdict::OwnerGone => {}
                    // A newer edit may supersede a pending app reply.
                    #[cfg(any(exact_mac_calls, exact_mac_modules))]
                    Verdict::Cancelled => {}
                    v => {
                        self.error = format!("worker turn {v:?}");
                    }
                },
                Notification::Opened { result: Err(r), .. } => {
                    self.error = format!("open refused: {r:?}");
                }
                Notification::Stopped { panicked: true, .. } => {
                    if let Some(err) = self.meta.0.lock().unwrap().error.take() {
                        self.error = err;
                    }
                }
                _ => {}
            }
        }
        let through = self.drained.revision_through;
        match std::mem::replace(&mut self.drained.revision, Ok(None)) {
            Ok(rev) => {
                if let Some(ref r) = rev {
                    if !self.last_scroll_offset.is_empty() {
                        if r.header.whole != 0 {
                            self.last_scroll_offset.retain(|&n, _| {
                                r.nodes.iter().any(|row| {
                                    row.node == n && row.flags & exact_scene::flag::SCROLLS != 0
                                })
                            });
                        } else {
                            for rem in &r.removals {
                                if rem.table == exact_scene::Table::Node as u32 {
                                    self.last_scroll_offset.remove(&(rem.key as u32));
                                }
                            }
                        }
                    }
                    #[cfg(any(exact_host_appkit, test))]
                    {
                        self.edits.retain(|_, (_, sequence)| *sequence > through);
                        self.meta.0.lock().unwrap().appkit.take();
                    }
                }
                let _ = through;
                rev
            }
            Err(err) => {
                self.error = err;
                None
            }
        }
    }
}

impl Drop for WorkerSession {
    fn drop(&mut self) {
        let old_wake = {
            let mut m = self.meta.0.lock().unwrap();
            m.closed = true;
            self.meta.1.notify_all();
            m.wake.take()
        };
        // Dropping the handle signals stop. The AppKit worker owns every
        // callback context, so the window never needs to wait for the join.
        #[cfg(not(exact_host_appkit))]
        if let Some(worker) = self.worker.take() {
            worker.stop_and_join();
        }
        drop(old_wake);
    }
}

#[path = "worker_text.rs"]
mod worker_text;
use worker_text::ContextStyledMeasure;
pub use worker_text::{WorkerCtxCreate, WorkerCtxDrop, WorkerPlainMeasure, WorkerStyledMeasure};

/// # Safety
/// Transient bytes are copied before spawning the worker thread. `create_ctx`/`measure`/`drop_ctx`
/// execute exclusively on the worker thread (zero global state, `P12`).
#[no_mangle]
pub unsafe extern "C" fn exact_worker_create_styled_ctx_inputs(
    bytes: *const u8,
    len: usize,
    id: u64,
    width: f32,
    height: f32,
    font: f32,
    create_ctx: WorkerCtxCreate,
    drop_ctx: WorkerCtxDrop,
    measure: WorkerStyledMeasure,
    links: *mut c_void,
) -> *mut c_void {
    start_styled(
        bytes,
        len,
        id,
        exact_apple_session::host_viewport(width, height, font),
        links,
        move || {
            Box::new(ContextStyledMeasure {
                ctx: create_ctx(),
                measure,
                drop_fn: drop_ctx,
            })
        },
    )
}

fn failed_worker(msg: &str) -> *mut c_void {
    Box::into_raw(Box::new(WorkerSession::failed(msg.into()))).cast()
}

unsafe fn start_styled(
    bytes: *const u8,
    len: usize,
    id: u64,
    viewport: Viewport,
    links: *mut c_void,
    platform: impl FnOnce() -> Box<dyn StyledPlatform> + Send + 'static,
) -> *mut c_void {
    if bytes.is_null() || len == 0 {
        return failed_worker("empty plan; embed a compiled plan");
    }
    let plan_bytes = exact_apple_session::BootBytes::from(slice::from_raw_parts(bytes, len));
    let session = WorkerSession::start(
        move |_| core_styled_engine(&plan_bytes, id, platform(), viewport),
        links.is_null(),
        f64::from(viewport.height).max(200.0),
    );
    Box::into_raw(Box::new(session)).cast()
}

// SAFETY: Measure is a function pointer passed from Swift that uses pure
// thread-safe CoreText off-main (LLP 1250.001 D1).
struct SendMeasure(Measure);
unsafe impl Send for SendMeasure {}

/// # Safety
/// Transient plans are copied before the worker starts. `measure` must be thread-safe.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_create_inputs(
    bytes: *const u8,
    len: usize,
    id: u64,
    width: f32,
    height: f32,
    font: f32,
    measure: Option<Measure>,
    links: *mut c_void,
) -> *mut c_void {
    if bytes.is_null() || len == 0 {
        return failed_worker("empty plan; embed a compiled plan");
    }
    let Some(measure) = measure else {
        return failed_worker("missing text measurer; supply the platform callback");
    };
    let plan_bytes = exact_apple_session::BootBytes::from(slice::from_raw_parts(bytes, len));
    let viewport = exact_apple_session::host_viewport(width, height, font);
    let m = SendMeasure(measure);
    let session = WorkerSession::start(
        move |_| core_engine(&plan_bytes, id, Box::new(PlatformMeasure(m.0)), viewport),
        links.is_null(),
        f64::from(height).max(200.0),
    );
    Box::into_raw(Box::new(session)).cast()
}

/// # Safety
/// Transient plans are copied before the worker starts. `measure` must be thread-safe.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_create_styled_inputs(
    bytes: *const u8,
    len: usize,
    id: u64,
    width: f32,
    height: f32,
    font: f32,
    measure: StyledMeasure,
    links: *mut c_void,
) -> *mut c_void {
    start_styled(
        bytes,
        len,
        id,
        exact_apple_session::host_viewport(width, height, font),
        links,
        move || Box::new(PlatformStyledMeasure(measure)),
    )
}

/// # Safety
/// Install a host wake callback called from the worker thread when a revision or work lands.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_set_wake(
    raw: *mut c_void,
    ctx: *mut c_void,
    wake_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    drop_fn: Option<unsafe extern "C" fn(*mut c_void)>,
) {
    if raw.is_null() {
        return;
    }
    (*raw.cast::<WorkerSession>()).set_wake(ctx, wake_fn, drop_fn);
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_take(raw: *mut c_void) -> *mut c_void {
    let s = &mut *raw.cast::<WorkerSession>();
    let wait_ms = core::mem::take(&mut s.wait_next_take_ms);
    let rev = if wait_ms > 0 {
        s.take_waiting_ms(wait_ms)
    } else {
        s.drain_mailbox()
    };
    rev.map_or(ptr::null_mut(), |r| Box::into_raw(Box::new(r)).cast())
}

fn settle_receipt(
    s: &mut WorkerSession,
    label: &str,
    send: impl FnOnce(&Worker<WorkerCore>) -> Result<u64, Verdict>,
) -> bool {
    let Some(ref worker) = s.worker else {
        return false;
    };
    match send(worker) {
        Ok(_) => true,
        Err(v) => {
            s.error = format!("worker {label} {v:?}");
            false
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_acknowledge(
    raw: *mut c_void,
    ack: *const Acknowledgement,
) -> bool {
    settle_receipt(&mut *raw.cast::<WorkerSession>(), "acknowledge", |w| {
        w.acknowledge(*ack)
    })
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_refuse(
    raw: *mut c_void,
    ack: *const Acknowledgement,
) -> bool {
    settle_receipt(&mut *raw.cast::<WorkerSession>(), "refuse", |w| {
        w.refuse(*ack)
    })
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_scrolled(
    raw: *mut c_void,
    session: u64,
    publication_generation: u32,
    target: *const Target,
    offset: f64,
    maximum: f64,
    completed: bool,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    let Some(ref worker) = s.worker else {
        return false;
    };
    if !offset.is_finite() || !maximum.is_finite() || maximum < 0. {
        s.error = "invalid worker scroll offset or range".into();
        return false;
    }
    let t = *target;
    let (record, value) = scroll_observation(
        session,
        publication_generation,
        t,
        offset,
        maximum,
        completed,
    );
    let event = Event::Observed { record, value };
    let result = if cfg!(exact_host_appkit) && !completed {
        worker.post_scroll_or_wake(event)
    } else {
        worker.post_scroll_coalesced(event)
    };
    match result {
        Ok(_) if cfg!(exact_host_appkit) => true,
        Ok(_) => {
            if !s.last_scroll_offset.contains_key(&t.node) && s.last_scroll_offset.len() >= 32 {
                s.last_scroll_offset.pop_first();
            }
            let prev = s.last_scroll_offset.insert(t.node, offset);
            if prev.is_some_and(|p| (offset - p).abs() > s.viewport_height * 3.0) {
                // Allow the next take to wait for rows at a distant destination.
                s.wait_next_take_ms = 24;
            }
            true
        }
        Err(Verdict::QueueFull) if !completed => !cfg!(exact_host_appkit),
        Err(v) => {
            s.error = format!("worker scroll {v:?}");
            false
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_scroll_quiet(
    raw: *mut c_void,
    node: u32,
    min: *mut f64,
    max: *mut f64,
) -> bool {
    let s = &*raw.cast::<WorkerSession>();
    let m = s.meta.0.lock().unwrap();
    #[cfg(exact_host_appkit)]
    let interval = m
        .appkit
        .visible
        .as_ref()
        .and_then(|frame| frame.quiet().get(&node));
    #[cfg(not(exact_host_appkit))]
    let interval = m.quiet.get(&node);
    let Some(&(lo, hi)) = interval else {
        return false;
    };
    *min = lo;
    *max = hi;
    true
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_scroll_interactive(_raw: *mut c_void, _active: bool) {
    // The worker detects jumps from the accepted samples in exact_worker_scrolled.
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_take_renewed(
    _raw: *mut c_void,
    _context: *mut c_void,
    _emit: extern "C" fn(*mut c_void, u32),
) {
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_fixtures(
    raw: *mut c_void,
    bytes: *const u8,
    len: usize,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    if bytes.is_null() || len == 0 {
        return false;
    }
    let data = slice::from_raw_parts(bytes, len).to_vec();
    *s.fixtures_rx.1.lock().unwrap() = Some(data);
    s.fixtures_rx.0.store(true, Ordering::Release);
    // Queue a non-blocking open("/") so the worker applies fixtures and settles all
    // resource fetches on the worker thread, then wakes main once the populated scene lands.
    if let Some(ref worker) = s.worker {
        let _ = worker.open("/");
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_open(raw: *mut c_void, url: *const u8, len: usize) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    let Some(ref worker) = s.worker else {
        return false;
    };
    let slice = if url.is_null() || len == 0 {
        b"/"
    } else {
        slice::from_raw_parts(url, len)
    };
    let Ok(u) = core::str::from_utf8(slice) else {
        return false;
    };
    let stripped = exact_apple_session::strip_app_scheme(u);
    worker.open(stripped).is_ok()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_resize(
    raw: *mut c_void,
    width: f32,
    height: f32,
    font: f32,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    s.viewport_height = f64::from(height).max(200.0);
    let Some(ref worker) = s.worker else {
        return false;
    };
    worker
        .resize(exact_apple_session::host_viewport(width, height, font))
        .is_ok()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_run(_raw: *mut c_void) -> bool {
    true
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_run_shown(_raw: *mut c_void, ran: *mut bool) -> bool {
    if !ran.is_null() {
        *ran = false;
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_shown_identity(raw: *mut c_void) -> *mut ShownIdentity {
    let s = &*raw.cast::<WorkerSession>();
    s.shown()
        .map_or(ptr::null_mut(), |id| Box::into_raw(Box::new(id)))
}

#[cfg(all(exact_native, exact_geometry_observers, any(exact_host_appkit, test)))]
fn geometry_observation(input: &Event) -> bool {
    matches!(
        input,
        Event::Native {
            kind: exact_scene::NativeEvent::Resize | exact_scene::NativeEvent::Intersect,
            ..
        }
    )
}

impl WorkerSession {
    fn shown(&self) -> Option<ShownIdentity> {
        let m = self.meta.0.lock().unwrap();
        #[cfg(exact_host_appkit)]
        {
            m.appkit.visible.as_ref().and_then(|frame| frame.shown)
        }
        #[cfg(not(exact_host_appkit))]
        {
            m.shown_identity
        }
    }

    unsafe fn queue_input(
        &mut self,
        target: Target,
        identity: ShownIdentity,
        input: Event,
        queued: *mut bool,
    ) -> bool {
        if let Some(q) = queued.as_mut() {
            *q = false
        }
        let Some(worker) = &self.worker else {
            return false;
        };
        #[cfg(any(exact_host_appkit, test))]
        let editing = matches!(input, Event::Text { .. });
        #[cfg(all(exact_native, exact_geometry_observers, any(exact_host_appkit, test)))]
        let geometry = geometry_observation(&input);
        let event = Event::Shown {
            revision: target.revision,
            generation: target.generation,
            input: Box::new(input),
        };
        let mut identities = self.pending_shown.lock().unwrap();
        identities.push_back(identity);
        let post = || {
            #[cfg(all(exact_native, exact_geometry_observers, any(exact_host_appkit, test)))]
            if geometry {
                return worker.post_before_revision(event).map(|seq| (seq, false));
            }
            worker.post_pointer_coalesced(event)
        };
        match post() {
            Ok((_sequence, replaced)) => {
                if replaced {
                    // The replaced move's identity is the one before this.
                    let replaced = identities.len() - 2;
                    identities.remove(replaced);
                }
                #[cfg(any(exact_host_appkit, test))]
                if editing {
                    self.edits
                        .insert(target.node, (target.generation, _sequence));
                }
                if let Some(q) = queued.as_mut() {
                    *q = true
                }
                true
            }
            // The observer keeps the unposted reading and reports it on a later pass.
            #[cfg(all(exact_native, exact_geometry_observers, any(exact_host_appkit, test)))]
            Err(Verdict::QueueFull | Verdict::Dropped) if geometry => {
                identities.pop_back();
                false
            }
            Err(v) => {
                identities.pop_back();
                self.error = format!("worker input {v:?}");
                false
            }
        }
    }

    unsafe fn post_input(
        &mut self,
        t: Target,
        identity: *const ShownIdentity,
        input: Event,
        queued: *mut bool,
    ) -> bool {
        if let Some(q) = queued.as_mut() {
            *q = false
        }
        let shown = if !identity.is_null() {
            *identity
        } else if let Some(id) = self.shown() {
            id
        } else {
            self.error = "missing shown identity; query shown_identity first".into();
            return false;
        };
        self.queue_input(t, shown, input, queued)
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_press(
    raw: *mut c_void,
    target: *const Target,
    identity: *const ShownIdentity,
    queued: *mut bool,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    s.post_input(
        *target,
        identity,
        Event::Press {
            node: (*target).node,
        },
        queued,
    )
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_text(
    raw: *mut c_void,
    target: *const Target,
    identity: *const ShownIdentity,
    bytes: *const u8,
    len: usize,
    queued: *mut bool,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    if !queued.is_null() {
        *queued = false;
    }
    let Ok(text) = exact_apple_session::captured_session::read(bytes, len) else {
        return false;
    };
    s.post_input(
        *target,
        identity,
        Event::Text {
            node: (*target).node,
            text: text.into(),
        },
        queued,
    )
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_back(raw: *mut c_void) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    s.worker
        .as_ref()
        .is_some_and(|w| w.post_reserving_slot(Event::Back).is_ok())
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_dismiss_modal(
    raw: *mut c_void,
    modal_root_visit: u64,
    _count: u32,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    s.worker.as_ref().is_some_and(|w| {
        w.post_reserving_slot(Event::DismissModal { modal_root_visit })
            .is_ok()
    })
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_error(raw: *mut c_void, len: *mut usize) -> *const u8 {
    let s = &mut *raw.cast::<WorkerSession>();
    s.output = core::mem::take(&mut s.error);
    *len = s.output.len();
    s.output.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_url(raw: *mut c_void, len: *mut usize) -> *const u8 {
    let s = &mut *raw.cast::<WorkerSession>();
    s.output.clear();
    s.output.push_str(&s.meta.0.lock().unwrap().url);
    if s.output.capacity() > 512 && s.output.len() < 128 {
        s.output.shrink_to(128);
    }
    *len = s.output.len();
    s.output.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_free(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<WorkerSession>()));
    }
}

/// # Safety
/// The session handle is exclusive. The immutable snapshot transfers even on queue refusal.
#[cfg(exact_button_metrics)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_button_metrics(
    raw: *mut c_void,
    generation: u64,
    context: *mut c_void,
    measure: exact_apple_session::button_metrics::Measure,
    symbol: Option<exact_apple_session::button_metrics::Symbol>,
    release: unsafe extern "C" fn(*mut c_void),
) -> bool {
    let snapshot = exact_apple_session::button_metrics::Snapshot::take(
        generation, context, measure, symbol, release,
    );
    (*raw.cast::<WorkerSession>())
        .queue_signal(WorkerSignal::Buttons(snapshot))
        .is_ok()
}

#[path = "worker_commands.rs"]
mod commands;
#[cfg(any(test, feature = "worker-haptics"))]
#[path = "worker_haptics.rs"]
mod haptics;
#[cfg(exact_mac_modules)]
#[path = "worker_modules.rs"]
mod modules;
#[cfg(any(test, feature = "worker-haptics"))]
pub use haptics::exact_worker_take_haptics;

#[cfg(any(exact_host_appkit, test))]
#[path = "worker_mac.rs"]
mod mac;
#[cfg(any(exact_host_appkit, test))]
pub use mac::*;

#[path = "worker_carrier.rs"]
mod carrier_ffi;
pub use carrier_ffi::*;

#[cfg(all(test, not(feature = "shown-archive"), not(exact_core_product)))]
#[path = "worker_tests.rs"]
mod worker_tests;
