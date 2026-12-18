//! Dedicated serial TypeScript worker thread, single-flight coalescer (`Clean` / `InFlight` /
//! `InFlightDirty`), mutation-first queue, and non-blocking Unix wake self-pipe
//! (`ibex3` LLP 0016.001 §3.1–§3.3).

use crate::reload::{
    FailureOrigin, KernelMetricsRegistry, ReloadDiagnostic, ReloadResult, ReloadStatus,
    WorkerReloadEvent, cancel_staging_timers, clear_hot_reload_api, commit_staging_timers,
    dispatch_reload_status, dispose_hot_gen, install_hot_reload_api, run_on_commit_for_gen,
    set_hot_reload_staging, set_hot_reload_visible_generation, settle_reload_request,
};
use crate::serve_js::{
    clear_serve_tui_api, dispose_serve_for_gen, drain_serve_events, install_serve_tui_api,
    set_serve_reload_state,
};
use crate::surface_js::{
    clear_surface_tui_api, dispatch_capabilities_changed, dispatch_surfaces_changed,
    dispatch_surfaces_presented, dispose_surface_listeners_for_gen, install_surface_tui_api,
    set_surface_reload_state,
};
use crate::wake::WakePipe;
use crate::wire::{decode_call_args_to_js, encode_js_result_to_plan_bytes, source_signature};
use exact_core_engine::Capability;
use exact_engine_api::{Call, CallFailure, CallFailureKind, Reply, Ticket};
use exact_plan::{Plan, TypesId};
use exact_terminal::{
    CallHandler, Host, HttpHandler, PresentAck, SurfaceGeometry, SurfaceStore, TerminalCapabilities,
};
use ibex_standalone::cli_host::{
    CliHostHandle, EmbeddedHostConfig, attach_restored_cli_host_embedded, event_loop::HostEvent,
    install_cli_host_embedded, set_embedded_vfs, snapshot_natives,
};
use ibex_standalone::vfs::EmbeddedVfs;
use ibex_value::Value as JsValue;
use ibex_vm::abi::{DISPATCH_OK, IbexAotFn};
use ibex_vm::aot_rt::fnv1a64;
use ibex_vm::host::HostRoot;
use ibex_vm::object::get_prop_by_atom;
use ibex_vm::promise::is_promise;
use ibex_vm::{RunOutcome, Vm, VmConfig, alloc_external_native_fn, register_named_external_native};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::IsTerminal;
use std::os::fd::RawFd;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const OP_PROMISE_RESOLVE: u16 = 1;
const OP_PROMISE_REJECT: u16 = 2;

/// Compiled-in AOT native function table for module 0 (`LLP 1211.004` D4).
#[derive(Clone, Copy)]
pub struct AotBootSpec {
    pub expected_hash: u64,
    pub abi_version: u32,
    pub fns: &'static [Option<IbexAotFn>],
}

/// Launch configuration for [`TsWorkerBridge`].
pub struct WorkerConfig {
    pub plan: Plan,
    pub ibc_bytes: Vec<u8>,
    pub is_snapshot: bool,
    pub vfs: EmbeddedVfs,
    pub argv: Vec<String>,
    pub web_fetch: bool,
    pub lockdown: bool,
    /// When `true`, allow `ibex-standalone` to read piped fd 0 (e.g. `cmd | my-tui`).
    pub allow_piped_stdin: bool,
    /// When `true`, enables `tui.hot` live reload hooks (always `false` in shipping builds).
    pub hot_reload_enabled: bool,
    /// Optional compiled-in AOT function table bound to module 0 at boot (shadowed by VM
    /// bytecode on live reload and restored natively on rollback to gen 0, `LLP 1211.004` D4).
    pub aot: Option<AotBootSpec>,
}

enum WorkerCmd {
    Call {
        call: Call<Capability>,
        is_mutation: bool,
    },
    CapabilitiesChanged(TerminalCapabilities),
    SurfacesChanged(Vec<(String, SurfaceGeometry)>),
    SurfacesPresented(Vec<(String, PresentAck)>),
    StageReload {
        generation: u64,
        effective_plan: Plan,
        ibc_bytes: Vec<u8>,
    },
    CommitReload {
        generation: u64,
        effective_plan: Plan,
    },
    AbortReload {
        generation: u64,
    },
    UpdateReloadStatus(ReloadStatus),
    ReloadSettled {
        req_id: u64,
        result: ReloadResult,
    },
    Shutdown,
}

struct SettledReply {
    cap: Capability,
    source: String,
    reply: Reply,
    #[allow(dead_code)]
    origin: Option<FailureOrigin>,
}

#[derive(Default)]
struct CoalescerState {
    dirty_sources: HashSet<String>,
    dirty_all: bool,
    trailing_sources: HashSet<String>,
    trailing_all: bool,
    in_flight_by_source: HashMap<String, usize>,
    ticket_to_source: HashMap<Ticket, String>,
}

struct PendingPromise {
    cap: Capability,
    source: String,
    ret_ty: TypesId,
}

struct PromiseContext {
    plan: Plan,
    reply_tx: Sender<SettledReply>,
    pending_replies: Arc<AtomicUsize>,
    structural_failures: Arc<Mutex<Vec<ReloadDiagnostic>>>,
    wake: Arc<WakePipe>,
    next_id: u64,
    pending: HashMap<u64, PendingPromise>,
}

thread_local! {
    static PROMISE_CTX: RefCell<Option<PromiseContext>> = const { RefCell::new(None) };
}

fn dispatch_promise_hook(
    vm: &mut Vm,
    _this: JsValue,
    args: &[JsValue],
    op: u16,
) -> Result<JsValue, JsValue> {
    let id = args.first().and_then(|v| v.as_f64()).unwrap_or(0.0) as u64;
    let payload = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    PROMISE_CTX.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(ctx) = borrow.as_mut() else {
            return;
        };
        let Some(pending) = ctx.pending.remove(&id) else {
            return;
        };
        let (reply, origin) = match op {
            OP_PROMISE_RESOLVE => {
                match encode_js_result_to_plan_bytes(vm, &ctx.plan, payload, pending.ret_ty) {
                    Ok(bytes) => (Reply::Called(Ok(bytes)), None),
                    Err(e) => {
                        let msg = format!("encode async `{}` reply: {e}", pending.source);
                        ctx.structural_failures
                            .lock()
                            .unwrap()
                            .push(ReloadDiagnostic::simple("wire-encode", msg.clone()));
                        (
                            Reply::Called(Err(CallFailure::new(CallFailureKind::Unavailable, msg))),
                            Some(FailureOrigin::Structural),
                        )
                    }
                }
            }
            OP_PROMISE_REJECT => {
                let report = vm.inspect_thrown(payload);
                let code = (!report.cap_denied_branded)
                    .then_some(report.code)
                    .flatten();
                (
                    Reply::Called(Err(CallFailure::with_source_code(
                        CallFailureKind::Unavailable,
                        format!(
                            "`{}` rejected: {}",
                            pending.source,
                            vm.format_value(payload)
                        ),
                        code,
                    ))),
                    Some(FailureOrigin::AsyncRejected),
                )
            }
            _ => return,
        };
        if ctx
            .reply_tx
            .send(SettledReply {
                cap: pending.cap,
                source: pending.source,
                reply,
                origin,
            })
            .is_ok()
        {
            ctx.pending_replies.fetch_add(1, Ordering::AcqRel);
        }
        ctx.wake.signal();
    });
    Ok(JsValue::UNDEFINED)
}

/// Async `CallHandler` bridging `exact-terminal` (`CoreEngine`) to a dedicated serial
/// `ibex-standalone` worker thread (`LLP 0016.001`).
pub struct TsWorkerBridge {
    cmd_tx: Sender<WorkerCmd>,
    event_wake_tx: Sender<HostEvent>,
    reply_rx: Receiver<SettledReply>,
    reload_ev_rx: Receiver<WorkerReloadEvent>,
    pending_replies: Arc<AtomicUsize>,
    structural_failures: Arc<Mutex<Vec<ReloadDiagnostic>>>,
    wake: Arc<WakePipe>,
    coalescer: Arc<Mutex<CoalescerState>>,
    surfaces: Arc<SurfaceStore>,
    kernel_metrics: Arc<KernelMetricsRegistry>,
    mutation_sources: HashSet<String>,
    valid_resource_sources: Arc<Mutex<HashSet<String>>>,
    quit_flag: Arc<AtomicBool>,
    exit_code: Arc<AtomicI32>,
    captured_logs: Arc<Mutex<Vec<(bool, String)>>>,
    worker: Option<JoinHandle<()>>,
}

fn plan_source_sets(plan: &Plan) -> (HashSet<String>, HashSet<String>) {
    let valid_resources: HashSet<String> = plan
        .resources
        .iter()
        .map(|row| plan.str(row.source).to_string())
        .filter(|s| !exact_plan::runner_owned_source(s))
        .collect();
    let mutations: HashSet<String> = plan
        .sources
        .iter()
        .map(|row| plan.str(row.name).to_string())
        .filter(|s| !exact_plan::runner_owned_source(s) && !valid_resources.contains(s))
        .collect();
    (valid_resources, mutations)
}

impl TsWorkerBridge {
    pub fn spawn(cfg: WorkerConfig) -> Result<Self, String> {
        Self::spawn_with_policy(cfg, Arc::default())
    }

    /// The launcher supplies the worker's grants before either boot path runs guest code.
    pub fn spawn_with_policy(
        cfg: WorkerConfig,
        policy: Arc<ibex_standalone::capabilities::Policy>,
    ) -> Result<Self, String> {
        let wake = Arc::new(WakePipe::new().map_err(|e| format!("create wake pipe: {e}"))?);
        let coalescer = Arc::new(Mutex::new(CoalescerState::default()));
        let surfaces = Arc::new(SurfaceStore::new());
        let kernel_metrics = Arc::new(KernelMetricsRegistry::default());
        let pending_replies = Arc::new(AtomicUsize::new(0));
        let structural_failures = Arc::new(Mutex::new(Vec::new()));
        let quit_flag = Arc::new(AtomicBool::new(false));
        let exit_code = Arc::new(AtomicI32::new(0));
        let captured_logs: Arc<Mutex<Vec<(bool, String)>>> = Arc::new(Mutex::new(Vec::new()));

        let (valid_res_set, mutation_sources) = plan_source_sets(&cfg.plan);
        let valid_resource_sources = Arc::new(Mutex::new(valid_res_set));

        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
        let (reply_tx, reply_rx) = mpsc::channel::<SettledReply>();
        let (reload_ev_tx, reload_ev_rx) = mpsc::channel::<WorkerReloadEvent>();
        let (init_tx, init_rx) = mpsc::channel::<Result<Sender<HostEvent>, String>>();

        let wake_w = wake.clone();
        let coal_w = coalescer.clone();
        let surf_w = surfaces.clone();
        let km_w = kernel_metrics.clone();
        let pend_w = pending_replies.clone();
        let struct_w = structural_failures.clone();
        let quit_w = quit_flag.clone();
        let exit_w = exit_code.clone();
        let logs_w = captured_logs.clone();
        let valid_w = valid_resource_sources.clone();

        let worker = thread::Builder::new()
            .name("exact-tui-ts".to_string())
            .spawn(move || {
                if let Err(error) = ibex_standalone::capabilities::install(policy) {
                    let _ = init_tx.send(Err(error));
                    return;
                }
                run_worker_thread(
                    cfg,
                    cmd_rx,
                    reply_tx,
                    reload_ev_tx,
                    pend_w,
                    struct_w,
                    init_tx,
                    wake_w,
                    coal_w,
                    surf_w,
                    km_w,
                    quit_w,
                    exit_w,
                    logs_w,
                    valid_w,
                );
            })
            .map_err(|e| format!("spawn TS worker thread: {e}"))?;

        let event_wake_tx = init_rx
            .recv()
            .map_err(|_| "TS worker terminated during startup".to_string())??;

        Ok(Self {
            cmd_tx,
            event_wake_tx,
            reply_rx,
            reload_ev_rx,
            pending_replies,
            structural_failures,
            wake,
            coalescer,
            surfaces,
            kernel_metrics,
            mutation_sources,
            valid_resource_sources,
            quit_flag,
            exit_code,
            captured_logs,
            worker: Some(worker),
        })
    }

    /// Session-scoped live kernel override metrics shared with `tui.hot.kernels()`.
    pub fn kernel_metrics(&self) -> Arc<KernelMetricsRegistry> {
        self.kernel_metrics.clone()
    }

    /// Clone a thread-safe wake callback that signals the TTY loop's `wake_fd`.
    pub fn wake_handle(&self) -> Arc<dyn Fn() + Send + Sync> {
        let w = self.wake.clone();
        Arc::new(move || w.signal())
    }

    /// Stage a new `.ibc` module inside the live `ibex3` `Vm` under the staging guard.
    /// Result arrives asynchronously via [`Self::drain_reload_events`] (never blocks main).
    pub fn stage_ts_reload(&self, generation: u64, effective_plan: Plan, ibc_bytes: Vec<u8>) {
        let _ = self.cmd_tx.send(WorkerCmd::StageReload {
            generation,
            effective_plan,
            ibc_bytes,
        });
        let _ = self.event_wake_tx.send(HostEvent::Wake);
    }

    /// Commit a staged TS reload (or Plan-only source-set update) on the worker thread.
    pub fn commit_reload(&mut self, generation: u64, effective_plan: Plan) {
        let (valid_res, mutations) = plan_source_sets(&effective_plan);
        *self.valid_resource_sources.lock().unwrap() = valid_res;
        self.mutation_sources = mutations;
        let _ = self.cmd_tx.send(WorkerCmd::CommitReload {
            generation,
            effective_plan,
        });
        let _ = self.event_wake_tx.send(HostEvent::Wake);
        {
            let mut st = self.coalescer.lock().unwrap();
            st.dirty_all = true;
        }
        self.wake.signal();
    }

    /// Abort a staged TS reload, cancelling staging timers and disposers.
    pub fn abort_ts_reload(&self, generation: u64) {
        let _ = self.cmd_tx.send(WorkerCmd::AbortReload { generation });
        let _ = self.event_wake_tx.send(HostEvent::Wake);
    }

    /// Update `tui.hot.status()` and invoke active `tui.hot.onStatus` listeners.
    pub fn notify_reload_status(&self, status: ReloadStatus) {
        let _ = self.cmd_tx.send(WorkerCmd::UpdateReloadStatus(status));
        let _ = self.event_wake_tx.send(HostEvent::Wake);
    }

    /// Resolve a `HostRoot`-pinned `Promise` returned by `tui.hot.apply()` / `rollback()`.
    pub fn settle_reload_request(&self, req_id: u64, result: ReloadResult) {
        let _ = self
            .cmd_tx
            .send(WorkerCmd::ReloadSettled { req_id, result });
        let _ = self.event_wake_tx.send(HostEvent::Wake);
    }

    /// Non-blocking drain of reload events posted from the TS worker thread.
    pub fn drain_reload_events(&self) -> Vec<WorkerReloadEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.reload_ev_rx.try_recv() {
            out.push(ev);
        }
        out
    }

    /// Drain structural reload failures (wire-encode, missing export, sync throw) recorded
    /// since the last check (for probation rollback; excludes ordinary async rejections).
    pub fn take_structural_failures(&self) -> Vec<ReloadDiagnostic> {
        std::mem::take(&mut *self.structural_failures.lock().unwrap())
    }

    pub fn exit_code(&self) -> i32 {
        self.exit_code.load(Ordering::Acquire)
    }

    pub fn take_captured_logs(&self) -> Vec<(bool, String)> {
        std::mem::take(&mut *self.captured_logs.lock().unwrap())
    }

    pub fn has_in_flight_or_dirty(&self) -> bool {
        let st = self.coalescer.lock().unwrap();
        !st.ticket_to_source.is_empty()
            || !st.dirty_sources.is_empty()
            || st.dirty_all
            || !st.trailing_sources.is_empty()
            || st.trailing_all
    }
}

impl Drop for TsWorkerBridge {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(WorkerCmd::Shutdown);
        let _ = self.event_wake_tx.send(HostEvent::Wake);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

impl CallHandler for TsWorkerBridge {
    fn call(
        &mut self,
        source: &str,
        _args: &[exact_plan::Value],
    ) -> Result<exact_plan::Value, String> {
        Err(format!(
            "TsWorkerBridge operates in async mode; unexpected sync call `{source}`"
        ))
    }

    fn should_quit(&self) -> bool {
        self.quit_flag.load(Ordering::Acquire)
    }

    fn is_async(&self) -> bool {
        true
    }

    fn dispatch_async(&mut self, call: Call<Capability>) {
        let is_mutation = self.mutation_sources.contains(&call.source);
        {
            let mut st = self.coalescer.lock().unwrap();
            *st.in_flight_by_source
                .entry(call.source.clone())
                .or_insert(0) += 1;
            st.ticket_to_source
                .insert(call.capability.ticket(), call.source.clone());
        }
        let _ = self.cmd_tx.send(WorkerCmd::Call { call, is_mutation });
        let _ = self.event_wake_tx.send(HostEvent::Wake);
    }

    fn on_cancelled(&mut self, tickets: &[Ticket]) {
        let mut st = self.coalescer.lock().unwrap();
        let mut rewake = false;
        for t in tickets {
            if let Some(src) = st.ticket_to_source.remove(t)
                && let Some(cnt) = st.in_flight_by_source.get_mut(&src)
            {
                *cnt = cnt.saturating_sub(1);
                if *cnt == 0 {
                    st.in_flight_by_source.remove(&src);
                    if st.trailing_sources.remove(&src) {
                        st.dirty_sources.insert(src);
                        rewake = true;
                    }
                }
            }
        }
        if st.trailing_all && st.in_flight_by_source.is_empty() {
            st.trailing_all = false;
            st.dirty_all = true;
            rewake = true;
        }
        if rewake {
            self.wake.signal();
        }
    }

    fn drain_replies(&mut self) -> Vec<(Capability, Reply)> {
        let mut out = Vec::new();
        let mut st = self.coalescer.lock().unwrap();
        let mut rewake = false;
        while let Ok(settled) = self.reply_rx.try_recv() {
            self.pending_replies.fetch_sub(1, Ordering::AcqRel);
            if st.ticket_to_source.remove(&settled.cap.ticket()).is_some()
                && let Some(cnt) = st.in_flight_by_source.get_mut(&settled.source)
            {
                *cnt = cnt.saturating_sub(1);
                if *cnt == 0 {
                    st.in_flight_by_source.remove(&settled.source);
                    if st.trailing_sources.remove(&settled.source) {
                        st.dirty_sources.insert(settled.source);
                        rewake = true;
                    }
                }
            }
            out.push((settled.cap, settled.reply));
        }
        if st.trailing_all && st.in_flight_by_source.is_empty() {
            st.trailing_all = false;
            st.dirty_all = true;
            rewake = true;
        }
        drop(st);
        if rewake {
            self.wake.signal();
        }
        out
    }

    fn take_refresh_sources(&mut self) -> Option<Vec<String>> {
        let mut st = self.coalescer.lock().unwrap();
        if st.dirty_all {
            st.dirty_all = false;
            st.dirty_sources.clear();
            let valid = self.valid_resource_sources.lock().unwrap();
            let mut ready = Vec::new();
            for src in valid.iter() {
                if st.in_flight_by_source.contains_key(src) {
                    st.trailing_sources.insert(src.clone());
                } else {
                    ready.push(src.clone());
                }
            }
            return if ready.is_empty() { None } else { Some(ready) };
        }
        if st.dirty_sources.is_empty() {
            return None;
        }
        let dirty: Vec<String> = st.dirty_sources.drain().collect();
        let mut ready = Vec::new();
        for src in dirty {
            if st.in_flight_by_source.contains_key(&src) {
                st.trailing_sources.insert(src);
            } else {
                ready.push(src);
            }
        }
        if ready.is_empty() { None } else { Some(ready) }
    }

    #[cfg(unix)]
    fn wake_fd(&self) -> Option<RawFd> {
        Some(self.wake.read_raw_fd())
    }

    fn clear_wake(&mut self) {
        self.wake.drain();
    }

    fn has_engine_work(&self) -> bool {
        if self.pending_replies.load(Ordering::Acquire) > 0 {
            return true;
        }
        let st = self.coalescer.lock().unwrap();
        !st.dirty_sources.is_empty() || st.dirty_all
    }

    fn surfaces(&self) -> Option<&SurfaceStore> {
        Some(&self.surfaces)
    }

    fn on_capabilities_changed(&mut self, caps: TerminalCapabilities) {
        let _ = self.cmd_tx.send(WorkerCmd::CapabilitiesChanged(caps));
        let _ = self.event_wake_tx.send(HostEvent::Wake);
    }

    fn on_surfaces_changed(&mut self, changed: &[(String, SurfaceGeometry)]) {
        if changed.is_empty() {
            return;
        }
        let _ = self
            .cmd_tx
            .send(WorkerCmd::SurfacesChanged(changed.to_vec()));
        let _ = self.event_wake_tx.send(HostEvent::Wake);
    }

    fn on_surfaces_presented(&mut self, acks: &[(String, PresentAck)]) {
        if acks.is_empty() {
            return;
        }
        let _ = self
            .cmd_tx
            .send(WorkerCmd::SurfacesPresented(acks.to_vec()));
        let _ = self.event_wake_tx.send(HostEvent::Wake);
    }
}

#[allow(clippy::too_many_arguments)]
fn run_worker_thread(
    cfg: WorkerConfig,
    cmd_rx: Receiver<WorkerCmd>,
    reply_tx: Sender<SettledReply>,
    reload_ev_tx: Sender<WorkerReloadEvent>,
    pending_replies: Arc<AtomicUsize>,
    structural_failures: Arc<Mutex<Vec<ReloadDiagnostic>>>,
    init_tx: Sender<Result<Sender<HostEvent>, String>>,
    wake: Arc<WakePipe>,
    coalescer: Arc<Mutex<CoalescerState>>,
    surfaces: Arc<SurfaceStore>,
    kernel_metrics: Arc<KernelMetricsRegistry>,
    quit_flag: Arc<AtomicBool>,
    exit_code: Arc<AtomicI32>,
    captured_logs: Arc<Mutex<Vec<(bool, String)>>>,
    valid_sources: Arc<Mutex<HashSet<String>>>,
) {
    set_embedded_vfs(cfg.vfs);

    let staging_flag = Arc::new(AtomicBool::new(false));
    let staging_exit_attempted = Arc::new(AtomicBool::new(false));
    let staged_invals: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));

    let logs_sink = captured_logs.clone();
    let quit_exit = quit_flag.clone();
    let exit_store = exit_code.clone();
    let wake_exit = wake.clone();
    let staging_exit = staging_flag.clone();
    let staging_exit_hit = staging_exit_attempted.clone();
    let coal_inv = coalescer.clone();
    let wake_inv = wake.clone();
    let logs_inv = captured_logs.clone();
    let valid_inv = valid_sources.clone();
    let staging_inv = staging_flag.clone();
    let buf_inv = staged_invals.clone();

    let embedded_cfg = EmbeddedHostConfig {
        allow_stdin: cfg.allow_piped_stdin && !std::io::stdin().is_terminal(),
        allow_raw_mode: false,
        install_signal_bridge: false,
        output_sink: Some(Arc::new(move |is_err, bytes| {
            let mut logs = logs_sink.lock().unwrap();
            if logs.len() >= 1024 {
                logs.remove(0);
            }
            logs.push((is_err, String::from_utf8_lossy(bytes).into_owned()));
        })),
        on_exit: Some(Arc::new(move |code| {
            if staging_exit.load(Ordering::Acquire) {
                staging_exit_hit.store(true, Ordering::Release);
                return;
            }
            exit_store.store(code, Ordering::Release);
            quit_exit.store(true, Ordering::Release);
            wake_exit.signal();
        })),
        on_invalidate: Some(Arc::new(move |src_opt| {
            if staging_inv.load(Ordering::Acquire) {
                buf_inv.lock().unwrap().push(src_opt.map(str::to_string));
                return;
            }
            let mut st = coal_inv.lock().unwrap();
            match src_opt {
                Some(src) => {
                    let valid = valid_inv.lock().unwrap();
                    if !valid.contains(src) {
                        let valid_list: Vec<&str> = valid.iter().map(String::as_str).collect();
                        logs_inv.lock().unwrap().push((
                            true,
                            format!(
                                "tui.invalidate({src:?}): unknown resource source (valid: {valid_list:?})\n"
                            ),
                        ));
                        return;
                    }
                    drop(valid);
                    st.dirty_sources.insert(src.to_string());
                }
                None => {
                    st.dirty_all = true;
                }
            }
            drop(st);
            wake_inv.signal();
        })),
    };

    let wake_surf = wake.clone();
    let surface_wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake_surf.signal());
    let hot_enabled = cfg.hot_reload_enabled && !cfg.is_snapshot;

    let (mut vm, handle, ns, aot_mod_id) = if cfg.is_snapshot {
        let mut vm = match Vm::from_snapshot_with_natives(
            &cfg.ibc_bytes,
            VmConfig::default().max_heap_bytes,
            snapshot_natives(),
        ) {
            Ok(v) => v,
            Err(e) => {
                let _ = init_tx.send(Err(format!("restore TUI snapshot failed: {e}")));
                return;
            }
        };
        let handle = match attach_restored_cli_host_embedded(&mut vm, cfg.argv, embedded_cfg) {
            Ok(h) => h,
            Err(e) => {
                let _ = init_tx.send(Err(format!(
                    "attach_restored_cli_host_embedded failed: {e}"
                )));
                return;
            }
        };
        if let Err(e) = install_surface_tui_api(&mut vm, surfaces.clone(), surface_wake_cb.clone())
        {
            let _ = init_tx.send(Err(format!("install_surface_tui_api failed: {e}")));
            return;
        }
        if let Err(e) = install_serve_tui_api(&mut vm, handle.event_sender()) {
            clear_surface_tui_api();
            let _ = init_tx.send(Err(format!("install_serve_tui_api failed: {e}")));
            return;
        }
        if let Err(e) = install_hot_reload_api(
            &mut vm,
            false,
            reload_ev_tx.clone(),
            surface_wake_cb.clone(),
            kernel_metrics.clone(),
        ) {
            clear_serve_tui_api(&mut vm);
            clear_surface_tui_api();
            let _ = init_tx.send(Err(format!("install_hot_reload_api failed: {e}")));
            return;
        }
        let ns = vm.get_global("__ibex_tui_ns");
        if !ns.is_object() {
            clear_hot_reload_api();
            clear_serve_tui_api(&mut vm);
            clear_surface_tui_api();
            let _ = init_tx.send(Err("snapshot missing __ibex_tui_ns module namespace".into()));
            return;
        }
        (vm, handle, ns, None)
    } else {
        let mut vm = match Vm::new(VmConfig {
            lockdown: false,
            ..VmConfig::default()
        }) {
            Ok(v) => v,
            Err(e) => {
                let _ = init_tx.send(Err(format!("Vm::new failed: {e}")));
                return;
            }
        };
        let handle = match install_cli_host_embedded(
            &mut vm,
            cfg.argv,
            cfg.web_fetch,
            cfg!(feature = "crypto"),
            cfg.lockdown,
            embedded_cfg,
        ) {
            Ok(h) => h,
            Err(e) => {
                let _ = init_tx.send(Err(format!("install_cli_host_embedded failed: {e}")));
                return;
            }
        };
        if let Err(e) = install_surface_tui_api(&mut vm, surfaces.clone(), surface_wake_cb.clone())
        {
            let _ = init_tx.send(Err(format!("install_surface_tui_api failed: {e}")));
            return;
        }
        if let Err(e) = install_serve_tui_api(&mut vm, handle.event_sender()) {
            clear_surface_tui_api();
            let _ = init_tx.send(Err(format!("install_serve_tui_api failed: {e}")));
            return;
        }
        if let Err(e) = install_hot_reload_api(
            &mut vm,
            hot_enabled,
            reload_ev_tx.clone(),
            surface_wake_cb.clone(),
            kernel_metrics.clone(),
        ) {
            clear_serve_tui_api(&mut vm);
            clear_surface_tui_api();
            let _ = init_tx.send(Err(format!("install_hot_reload_api failed: {e}")));
            return;
        }
        #[cfg(feature = "dev-reload")]
        if hot_enabled {
            crate::reload::install_staging_timer_guard(&mut vm);
        }
        if cfg.aot.is_some() && cfg.is_snapshot {
            let _ = init_tx.send(Err("cannot combine AOT boot spec with heap snapshot".into()));
            return;
        }
        let run_init = if let Some(spec) = cfg.aot {
            vm.run_aot_module(
                cfg.ibc_bytes,
                spec.expected_hash,
                spec.abi_version,
                spec.fns,
            )
        } else {
            vm.run_module(cfg.ibc_bytes)
        };
        let ns = match run_init {
            Ok(v) => v,
            Err(e) => {
                let msg = match e {
                    ibex_vm::VmError::Thrown(_) => {
                        vm.inspect_pending_exception().format_with_stack()
                    }
                    other => format!("{other}"),
                };
                clear_hot_reload_api();
                clear_serve_tui_api(&mut vm);
                clear_surface_tui_api();
                let _ = init_tx.send(Err(format!("app module init failed:\n{msg}")));
                return;
            }
        };
        let aot_mod_id = if cfg.aot.is_some() {
            Some(vm.active_module)
        } else {
            None
        };
        (vm, handle, ns, aot_mod_id)
    };
    let r_ns = vm.push_root(ns);

    // Register promise settlement callbacks for `export async function` handlers.
    let promise_mod_id =
        register_named_external_native(&mut vm, "exact-tui-stub/promise", dispatch_promise_hook);
    let resolve_fn =
        match alloc_external_native_fn(&mut vm, "__tuiResolve", promise_mod_id, OP_PROMISE_RESOLVE)
        {
            Ok(p) => JsValue::from_object(p),
            Err(_) => {
                let _ = init_tx.send(Err("OOM allocating promise resolve hook".into()));
                return;
            }
        };
    let reject_fn =
        match alloc_external_native_fn(&mut vm, "__tuiReject", promise_mod_id, OP_PROMISE_REJECT) {
            Ok(p) => JsValue::from_object(p),
            Err(_) => {
                let _ = init_tx.send(Err("OOM allocating promise reject hook".into()));
                return;
            }
        };
    let r_resolve = vm.push_root(resolve_fn);
    let r_reject = vm.push_root(reject_fn);
    let _ = vm.drain_microtasks();

    let aot_spec = cfg.aot;
    let mut active_plan = cfg.plan;
    let mut active_gen: u64 = 0;
    let mut staged_ns: Option<(u64, HostRoot)> = None;

    PROMISE_CTX.with(|cell| {
        *cell.borrow_mut() = Some(PromiseContext {
            plan: active_plan.clone(),
            reply_tx: reply_tx.clone(),
            pending_replies: pending_replies.clone(),
            structural_failures: structural_failures.clone(),
            wake: wake.clone(),
            next_id: 1,
            pending: HashMap::new(),
        });
    });

    let _ = init_tx.send(Ok(handle.event_sender()));

    let mut reload_q: VecDeque<WorkerCmd> = VecDeque::new();
    let mut mutation_q: VecDeque<Call<Capability>> = VecDeque::new();
    let mut resource_q: VecDeque<Call<Capability>> = VecDeque::new();
    let mut pending_caps: Option<TerminalCapabilities> = None;
    let mut pending_resizes: HashMap<String, SurfaceGeometry> = HashMap::new();
    let mut pending_presented: HashMap<String, PresentAck> = HashMap::new();

    let drain_cmds = |cmd_rx: &Receiver<WorkerCmd>,
                      reload_q: &mut VecDeque<WorkerCmd>,
                      mutation_q: &mut VecDeque<Call<Capability>>,
                      resource_q: &mut VecDeque<Call<Capability>>,
                      pending_caps: &mut Option<TerminalCapabilities>,
                      pending_resizes: &mut HashMap<String, SurfaceGeometry>,
                      pending_presented: &mut HashMap<String, PresentAck>|
     -> bool {
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                WorkerCmd::Call { call, is_mutation } => {
                    if is_mutation {
                        mutation_q.push_back(call);
                    } else {
                        resource_q.push_back(call);
                    }
                }
                WorkerCmd::CapabilitiesChanged(caps) => {
                    *pending_caps = Some(caps);
                }
                WorkerCmd::SurfacesChanged(changed) => {
                    for (id, geom) in changed {
                        pending_resizes.insert(id, geom);
                    }
                }
                WorkerCmd::SurfacesPresented(acks) => {
                    for (id, ack) in acks {
                        pending_presented.insert(id, ack);
                    }
                }
                cmd @ (WorkerCmd::StageReload { .. }
                | WorkerCmd::CommitReload { .. }
                | WorkerCmd::AbortReload { .. }
                | WorkerCmd::UpdateReloadStatus(_)
                | WorkerCmd::ReloadSettled { .. }) => {
                    reload_q.push_back(cmd);
                }
                WorkerCmd::Shutdown => return true,
            }
        }
        false
    };

    loop {
        if quit_flag.load(Ordering::Acquire) {
            break;
        }
        if drain_cmds(
            &cmd_rx,
            &mut reload_q,
            &mut mutation_q,
            &mut resource_q,
            &mut pending_caps,
            &mut pending_resizes,
            &mut pending_presented,
        ) {
            break;
        }

        let mut did_work = false;

        // 1. Highest priority: reload lifecycle commands (never blocked behind resource_q).
        while let Some(rcmd) = reload_q.pop_front() {
            did_work = true;
            match rcmd {
                WorkerCmd::StageReload {
                    generation,
                    effective_plan,
                    ibc_bytes,
                } => {
                    if let Some((old_gen, old_root)) = staged_ns.take() {
                        vm.unpin_host_root(old_root);
                        cancel_staging_timers(&mut vm);
                        dispose_surface_listeners_for_gen(&mut vm, old_gen);
                        dispose_hot_gen(&mut vm, old_gen, &captured_logs);
                    }
                    let _ = vm.drain_microtasks();
                    staging_exit_attempted.store(false, Ordering::Release);
                    staged_invals.lock().unwrap().clear();
                    staging_flag.store(true, Ordering::Release);
                    set_surface_reload_state(generation, true);
                    set_serve_reload_state(generation, true);
                    set_hot_reload_staging(&mut vm, generation, true);
                    vm.set_deadline(Some(Instant::now() + Duration::from_secs(2)));
                    let run_res = if let Some(spec) = aot_spec
                        && let Some(mod_id) = aot_mod_id
                        && fnv1a64(&ibc_bytes) == spec.expected_hash
                    {
                        vm.activate_module(mod_id);
                        match vm.run_loaded_module_stepped() {
                            Ok(RunOutcome::Completed(v)) => Ok(v),
                            Ok(RunOutcome::OutOfFuel) => {
                                vm.abandon_paused_turn(None);
                                Err(ibex_vm::VmError::BudgetExceeded)
                            }
                            Err(e) => Err(e),
                        }
                    } else {
                        vm.run_module(ibc_bytes)
                    };
                    vm.set_deadline(None);
                    vm.state.status = DISPATCH_OK;

                    let stage_outcome: Result<JsValue, Vec<ReloadDiagnostic>> = match run_res {
                        Err(e) => {
                            if let ibex_vm::VmError::Thrown(_) = e {
                                let msg = vm.inspect_pending_exception().format_with_stack();
                                vm.roots.pending_exception = JsValue::UNDEFINED;
                                if staging_exit_attempted.swap(false, Ordering::AcqRel) {
                                    Err(vec![ReloadDiagnostic::simple(
                                        "ts-staging-exit",
                                        "process.exit() is forbidden during hot-reload staging",
                                    )])
                                } else {
                                    Err(vec![ReloadDiagnostic::simple("ts-init", msg)])
                                }
                            } else {
                                staging_exit_attempted.store(false, Ordering::Release);
                                Err(vec![ReloadDiagnostic::simple("ts-init", format!("{e}"))])
                            }
                        }
                        Ok(val) => {
                            if staging_exit_attempted.swap(false, Ordering::AcqRel) {
                                Err(vec![ReloadDiagnostic::simple(
                                    "ts-staging-exit",
                                    "process.exit() is forbidden during hot-reload staging",
                                )])
                            } else if !val.is_object() || is_promise(&vm, val) {
                                Err(vec![ReloadDiagnostic::simple(
                                    "ts-top-level-await",
                                    "module namespace must be synchronous (top-level await is unsupported during hot reload)",
                                )])
                            } else {
                                let missing = missing_plan_exports(&mut vm, val, &effective_plan);
                                if missing.is_empty() {
                                    Ok(val)
                                } else {
                                    Err(missing
                                        .into_iter()
                                        .map(|name| {
                                            ReloadDiagnostic::simple(
                                                "missing-export",
                                                format!("TS module does not export function `{name}` required by Contract"),
                                            )
                                        })
                                        .collect())
                                }
                            }
                        }
                    };

                    match stage_outcome {
                        Ok(new_ns) => {
                            let root = vm.pin_host_root(new_ns, generation as u32);
                            staged_ns = Some((generation, root));
                            let _ = reload_ev_tx.send(WorkerReloadEvent::StageResult {
                                generation,
                                result: Ok(()),
                            });
                        }
                        Err(diags) => {
                            set_hot_reload_staging(&mut vm, active_gen, false);
                            set_surface_reload_state(active_gen, false);
                            set_serve_reload_state(active_gen, false);
                            staging_flag.store(false, Ordering::Release);
                            staged_invals.lock().unwrap().clear();
                            cancel_staging_timers(&mut vm);
                            dispose_surface_listeners_for_gen(&mut vm, generation);
                            dispose_serve_for_gen(&mut vm, generation);
                            dispose_hot_gen(&mut vm, generation, &captured_logs);
                            let _ = reload_ev_tx.send(WorkerReloadEvent::StageResult {
                                generation,
                                result: Err(diags),
                            });
                        }
                    }
                    wake.signal();
                }

                WorkerCmd::CommitReload {
                    generation,
                    effective_plan,
                } => {
                    active_plan = effective_plan.clone();
                    PROMISE_CTX.with(|cell| {
                        if let Some(ctx) = cell.borrow_mut().as_mut() {
                            ctx.plan = effective_plan;
                        }
                    });
                    if let Some((s_gen, root)) = staged_ns.take() {
                        if s_gen == generation {
                            if let Some(new_ns) = vm.read_host_root(&root) {
                                vm.set_root(r_ns, new_ns);
                            }
                            vm.unpin_host_root(root);
                            let prev_gen = active_gen;
                            active_gen = generation;
                            commit_staging_timers(&mut vm);
                            set_hot_reload_staging(&mut vm, active_gen, false);
                            set_surface_reload_state(active_gen, false);
                            set_serve_reload_state(active_gen, false);
                            staging_flag.store(false, Ordering::Release);
                            dispose_surface_listeners_for_gen(&mut vm, prev_gen);
                            dispose_serve_for_gen(&mut vm, prev_gen);
                            dispose_hot_gen(&mut vm, prev_gen, &captured_logs);
                            run_on_commit_for_gen(&mut vm, active_gen, &captured_logs);
                            let _ = vm.drain_microtasks();
                        } else {
                            vm.unpin_host_root(root);
                        }
                    } else {
                        set_hot_reload_visible_generation(&mut vm, generation);
                    }
                    // Flush buffered invalidations and trigger full refresh on new generation.
                    staged_invals.lock().unwrap().clear();
                    {
                        let mut st = coalescer.lock().unwrap();
                        st.dirty_all = true;
                    }
                    wake.signal();
                }

                WorkerCmd::AbortReload { generation } => {
                    if let Some((s_gen, root)) = staged_ns.take() {
                        vm.unpin_host_root(root);
                        if s_gen != generation {
                            dispose_surface_listeners_for_gen(&mut vm, s_gen);
                            dispose_hot_gen(&mut vm, s_gen, &captured_logs);
                        }
                    }
                    set_hot_reload_staging(&mut vm, active_gen, false);
                    set_surface_reload_state(active_gen, false);
                    set_serve_reload_state(active_gen, false);
                    staging_flag.store(false, Ordering::Release);
                    staged_invals.lock().unwrap().clear();
                    cancel_staging_timers(&mut vm);
                    dispose_surface_listeners_for_gen(&mut vm, generation);
                    dispose_serve_for_gen(&mut vm, generation);
                    dispose_hot_gen(&mut vm, generation, &captured_logs);
                }

                WorkerCmd::UpdateReloadStatus(status) => {
                    dispatch_reload_status(&mut vm, status, &captured_logs);
                    let _ = vm.drain_microtasks();
                }

                WorkerCmd::ReloadSettled { req_id, result } => {
                    settle_reload_request(&mut vm, req_id, &result, &captured_logs);
                    let _ = vm.drain_microtasks();
                }

                _ => {}
            }
        }

        // 2. Execute queued mutations and resource calls (yielding immediately if a reload arrives).
        while let Some(call) = mutation_q.pop_front().or_else(|| resource_q.pop_front()) {
            did_work = true;
            execute_call(
                &mut vm,
                &active_plan,
                r_ns,
                r_resolve,
                r_reject,
                call,
                &reply_tx,
                &pending_replies,
                &structural_failures,
                &wake,
            );
            let _ = vm.drain_microtasks();
            if quit_flag.load(Ordering::Acquire) {
                break;
            }
            if drain_cmds(
                &cmd_rx,
                &mut reload_q,
                &mut mutation_q,
                &mut resource_q,
                &mut pending_caps,
                &mut pending_resizes,
                &mut pending_presented,
            ) {
                quit_flag.store(true, Ordering::Release);
                break;
            }
            if !reload_q.is_empty() {
                break;
            }
        }
        if quit_flag.load(Ordering::Acquire) {
            break;
        }
        if !reload_q.is_empty() {
            continue;
        }

        // Dispatch coalesced capability / surface resize / frame-presented callbacks after
        // pending mutations so keystroke responsiveness stays prioritized.
        if let Some(caps) = pending_caps.take() {
            did_work = true;
            dispatch_capabilities_changed(&mut vm, caps, &captured_logs);
            let _ = vm.drain_microtasks();
        }
        if !pending_resizes.is_empty() {
            did_work = true;
            let batch: Vec<(String, SurfaceGeometry)> = pending_resizes.drain().collect();
            dispatch_surfaces_changed(&mut vm, &batch, &captured_logs);
            let _ = vm.drain_microtasks();
        }
        if !pending_presented.is_empty() {
            did_work = true;
            let batch: Vec<(String, PresentAck)> = pending_presented.drain().collect();
            dispatch_surfaces_presented(&mut vm, &batch, &captured_logs);
            let _ = vm.drain_microtasks();
        }
        if drain_serve_events(&mut vm, &captured_logs) {
            did_work = true;
        }
        if quit_flag.load(Ordering::Acquire) {
            break;
        }

        let wait = if did_work {
            None
        } else {
            Some(Duration::from_millis(50))
        };
        if let Err(e) = handle.pump_once(&mut vm, wait)
            && CliHostHandle::explicit_exit_code().is_none()
        {
            captured_logs
                .lock()
                .unwrap()
                .push((true, format!("TS event loop error: {e}\n")));
        }
    }

    if let Some((_, root)) = staged_ns.take() {
        vm.unpin_host_root(root);
    }
    clear_hot_reload_api();
    clear_serve_tui_api(&mut vm);
    clear_surface_tui_api();
    PROMISE_CTX.with(|cell| *cell.borrow_mut() = None);
}

fn missing_plan_exports(vm: &mut Vm, ns: JsValue, plan: &Plan) -> Vec<String> {
    let r_ns = vm.push_root(ns);
    let mut missing = Vec::new();
    for src in &plan.sources {
        let name = plan.str(src.name);
        if exact_plan::runner_owned_source(name) {
            continue;
        }
        let atom = vm.roots.atoms.intern(name);
        let val = get_prop_by_atom(vm, vm.root_at(r_ns), atom);
        if !val.is_object() {
            missing.push(name.to_string());
        }
    }
    vm.pop_roots(r_ns);
    missing
}

#[allow(clippy::too_many_arguments)]
fn execute_call(
    vm: &mut Vm,
    plan: &Plan,
    r_ns: usize,
    r_resolve: usize,
    r_reject: usize,
    call: Call<Capability>,
    reply_tx: &Sender<SettledReply>,
    pending_replies: &Arc<AtomicUsize>,
    structural_failures: &Arc<Mutex<Vec<ReloadDiagnostic>>>,
    wake: &Arc<WakePipe>,
) {
    let send_reply =
        |cap: Capability, source: String, reply: Reply, origin: Option<FailureOrigin>| {
            if reply_tx
                .send(SettledReply {
                    cap,
                    source,
                    reply,
                    origin,
                })
                .is_ok()
            {
                pending_replies.fetch_add(1, Ordering::AcqRel);
            }
            wake.signal();
        };
    let Some((param_types, ret_ty)) = source_signature(plan, &call.source) else {
        let msg = format!("unknown plan source `{}`", call.source);
        structural_failures
            .lock()
            .unwrap()
            .push(ReloadDiagnostic::simple("unknown-source", msg.clone()));
        send_reply(
            call.capability,
            call.source.clone(),
            Reply::Called(Err(CallFailure::new(CallFailureKind::UnknownSource, msg))),
            Some(FailureOrigin::Structural),
        );
        return;
    };

    let a_fn = vm.roots.atoms.intern(&call.source);
    let ns_val = vm.root_at(r_ns);
    let export_fn = get_prop_by_atom(vm, ns_val, a_fn);
    if !export_fn.is_object() {
        let msg = format!("TS module does not export function `{}`", call.source);
        structural_failures
            .lock()
            .unwrap()
            .push(ReloadDiagnostic::simple("missing-export", msg.clone()));
        send_reply(
            call.capability,
            call.source.clone(),
            Reply::Called(Err(CallFailure::new(CallFailureKind::UnknownSource, msg))),
            Some(FailureOrigin::Structural),
        );
        return;
    }

    // Root `export_fn` across `decode_call_args_to_js` so minor/major GC cannot relocate it.
    let r_fn = vm.push_root(export_fn);
    let js_args = match decode_call_args_to_js(vm, plan, &param_types, &call.args) {
        Ok(a) => a,
        Err(msg) => {
            vm.pop_roots(r_fn);
            structural_failures
                .lock()
                .unwrap()
                .push(ReloadDiagnostic::simple("bad-arguments", msg.clone()));
            send_reply(
                call.capability,
                call.source.clone(),
                Reply::Called(Err(CallFailure::new(CallFailureKind::BadArguments, msg))),
                Some(FailureOrigin::Structural),
            );
            return;
        }
    };

    let live_fn = vm.root_at(r_fn);
    let result = match vm.call_value(live_fn, JsValue::UNDEFINED, &js_args) {
        Ok(v) => {
            vm.pop_roots(r_fn);
            v
        }
        Err(exc) => {
            vm.pop_roots(r_fn);
            let report = vm.inspect_thrown(exc);
            let msg = report.format_with_stack();
            let code = (!report.cap_denied_branded)
                .then_some(report.code)
                .flatten();
            structural_failures
                .lock()
                .unwrap()
                .push(ReloadDiagnostic::simple("ts-sync-throw", msg.clone()));
            send_reply(
                call.capability,
                call.source.clone(),
                Reply::Called(Err(CallFailure::with_source_code(
                    CallFailureKind::Unavailable,
                    msg,
                    code,
                ))),
                Some(FailureOrigin::Structural),
            );
            return;
        }
    };

    // Check if the export returned a Promise / thenable (`export async function`).
    if result.is_object() {
        let r_res = vm.push_root(result);
        let a_then = vm.roots.atoms.intern("then");
        let then_fn = get_prop_by_atom(vm, vm.root_at(r_res), a_then);
        if then_fn.is_object() {
            let call_id = PROMISE_CTX.with(|cell| {
                let mut b = cell.borrow_mut();
                let ctx = b.as_mut().expect("PROMISE_CTX");
                let id = ctx.next_id;
                ctx.next_id += 1;
                ctx.pending.insert(
                    id,
                    PendingPromise {
                        cap: call.capability,
                        source: call.source,
                        ret_ty,
                    },
                );
                id
            });
            let a_bind = vm.roots.atoms.intern("bind");
            let r_then = vm.push_root(then_fn);
            let bind_res = get_prop_by_atom(vm, vm.root_at(r_resolve), a_bind);
            let bound_ok = vm
                .call_value(
                    bind_res,
                    vm.root_at(r_resolve),
                    &[JsValue::UNDEFINED, JsValue::from_f64(call_id as f64)],
                )
                .unwrap_or(JsValue::UNDEFINED);
            let r_ok = vm.push_root(bound_ok);
            let bind_rej = get_prop_by_atom(vm, vm.root_at(r_reject), a_bind);
            let bound_err = vm
                .call_value(
                    bind_rej,
                    vm.root_at(r_reject),
                    &[JsValue::UNDEFINED, JsValue::from_f64(call_id as f64)],
                )
                .unwrap_or(JsValue::UNDEFINED);
            let r_err = vm.push_root(bound_err);
            let _ = vm.call_value(
                vm.root_at(r_then),
                vm.root_at(r_res),
                &[vm.root_at(r_ok), vm.root_at(r_err)],
            );
            vm.pop_roots(r_res);
            return;
        }
        vm.pop_roots(r_res);
    }

    let (reply, origin) = match encode_js_result_to_plan_bytes(vm, plan, result, ret_ty) {
        Ok(bytes) => (Reply::Called(Ok(bytes)), None),
        Err(e) => {
            let msg = format!("encode `{}` reply: {e}", call.source);
            structural_failures
                .lock()
                .unwrap()
                .push(ReloadDiagnostic::simple("wire-encode", msg.clone()));
            (
                Reply::Called(Err(CallFailure::new(CallFailureKind::Unavailable, msg))),
                Some(FailureOrigin::Structural),
            )
        }
    };
    send_reply(call.capability, call.source, reply, origin);
}

/// Helper for headless `vt100` tests: pump `host.settle()` until all in-flight async TS calls
/// and dirty invalidations settle (or `timeout` elapses).
pub fn wait_for_async_settle<H: HttpHandler>(
    host: &mut Host<TsWorkerBridge, H>,
    timeout: Duration,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        host.calls_mut().clear_wake();
        host.settle()?;
        host.sync_surface_layout_if_needed();
        if !host.calls().has_in_flight_or_dirty() || host.calls().should_quit() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for async TS calls to settle".into());
        }
        thread::sleep(Duration::from_millis(2));
    }
}
