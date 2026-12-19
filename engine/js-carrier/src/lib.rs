//! An opted-in hostless session's TypeScript carrier (LLP 1172.005 E20).
#![forbid(unsafe_code)]

use exact_data_actor_api::{DecodeBudget, StatelessCall, StatelessReply, WireMessage};
use exact_engine_api::{CallFailure, CallFailureKind, Reply};
use exact_engine_carrier::{Answered, Asked, Heard};
use exact_js_api::EngineConfig;
use exact_js_ibex::IbexAppCarrier;
use exact_js_ts_build::{build_with_output, BuildMode, BuildRequest, Tools};
use exact_plan::Plan;
use exact_session::{AppCarriers, Hosts, Started};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

mod account;
mod deadline;
pub use account::{AccountJsCarrier, Scope};
use deadline::Deadline;

#[derive(Clone)]
pub struct Options {
    pub mode: BuildMode,
    pub config: EngineConfig,
    /// Time from the first ask to a verified bundle and its compiled bytecode.
    pub bundle_timeout: Duration,
    pub counts: Counts,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: BuildMode::Development {
                skip_typecheck: false,
            },
            config: EngineConfig::default(),
            bundle_timeout: Duration::from_secs(30),
            counts: Counts::default(),
        }
    }
}

impl Options {
    /// Refuse options an app.ts runtime cannot run under.
    pub(crate) fn admit(&self) -> Result<(), String> {
        if self.config.runaway_timeout_ms == 0 {
            return Err("app.ts requires a runaway backstop. Set a positive timeout.".into());
        }
        if self.bundle_timeout.is_zero() {
            return Err("app.ts requires a bundle deadline. Set a positive bundle timeout.".into());
        }
        if self.mode == BuildMode::Release
            && !(self.config.freeze_intrinsics && self.config.disable_eval)
        {
            return Err(
                "app.ts release requires freeze_intrinsics and disable_eval. Enable both options."
                    .into(),
            );
        }
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct Counts {
    #[cfg(debug_assertions)]
    work: Arc<std::sync::Mutex<Work>>,
    #[cfg(debug_assertions)]
    on_invoke: Option<Arc<dyn Fn() + Send + Sync>>,
}

#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub threads: usize,
    pub joined: usize,
    pub bundles: usize,
    pub runtimes: usize,
    /// Answers an account carrier did not deliver: their login had ended.
    pub dropped: usize,
    pub asked: usize,
    pub invoked: usize,
    pub answered: usize,
}

#[cfg(debug_assertions)]
impl Counts {
    /// Observe the worker after it accepts a call and before it invokes the export.
    pub fn on_invoke(observe: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            on_invoke: Some(Arc::new(observe)),
            ..Self::default()
        }
    }

    pub fn read(&self) -> Work {
        *self.work.lock().unwrap()
    }

    pub(crate) fn count(&self, changed: impl FnOnce(&mut Work)) {
        changed(&mut self.work.lock().unwrap());
    }
}

/// Open an app with the carrier selected by its implementation file.
pub fn start_app(
    dir: &Path,
    app: &Path,
    hosts: Hosts,
    options: Options,
) -> Result<Started, String> {
    start_collection_app(dir, app, hosts, options)
}

/// Open an ordinary app on a host that links no collection writer.
pub fn start_module_app(
    dir: &Path,
    app: &Path,
    hosts: Hosts,
    options: Options,
) -> Result<Started, String> {
    exact_session::start_app_verifying(dir, app, hosts, app_carriers(options), None)
}

/// Open an app on the collection host, which can run app sources alongside the writer.
pub fn start_collection_app(
    dir: &Path,
    app: &Path,
    hosts: Hosts,
    options: Options,
) -> Result<Started, String> {
    let carriers = app_carriers(options).with_collection_module();
    exact_session::start_app_verifying(dir, app, hosts, carriers, None)
}

/// A development host's Rust and TypeScript carriers.
pub fn app_carriers(options: Options) -> AppCarriers {
    AppCarriers::with_module(exact_session::built_carrier(), move |app, plan, hear| {
        let terminal = hear.clone();
        let mut carrier = Carrier::start(app, plan, options, hear.clone(), move |why| {
            terminal(Heard::Ended(why));
        })?;
        Ok(move |asked| {
            if let Err(why) = carrier.ask(asked) {
                hear(Heard::Ended(why));
            }
        })
    })
}

/// The session's end of one ordered, typed channel to its module thread.
pub struct Carrier {
    send: Option<mpsc::Sender<Asked>>,
    closing: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    #[cfg(debug_assertions)]
    counts: Counts,
}

impl Carrier {
    /// `lost` reports worker failure independently of the answer observer.
    pub fn start(
        app: &Path,
        plan: Vec<u8>,
        options: Options,
        hear: Arc<dyn Fn(Heard) + Send + Sync>,
        lost: impl FnOnce(String) + Send + 'static,
    ) -> Result<Self, String> {
        Self::spawn(app, plan, options, Arc::default(), hear, lost)
    }

    /// [`Carrier::start`], its runtime made from the bytecode `compiled` holds, built by the
    /// first runtime that needs it.
    pub(crate) fn spawn(
        app: &Path,
        plan: Vec<u8>,
        options: Options,
        compiled: Shared,
        hear: Arc<dyn Fn(Heard) + Send + Sync>,
        lost: impl FnOnce(String) + Send + 'static,
    ) -> Result<Self, String> {
        options.admit()?;
        let app = app.to_owned();
        let (send, receive) = mpsc::channel::<Asked>();
        let closing = Arc::new(AtomicBool::new(false));
        let stopping = closing.clone();
        #[cfg(debug_assertions)]
        let counts = options.counts.clone();
        let thread = thread::Builder::new()
            .name("exact-app-module".into())
            .spawn(move || {
                let mut execution = None;
                for asked in &receive {
                    if stopping.load(Ordering::Acquire) {
                        break;
                    }
                    let outcome = catch_unwind(AssertUnwindSafe(|| {
                        let ready = execution.get_or_insert_with(|| {
                            Execution::prepare(&app, &plan, &options, &compiled)
                        });
                        if stopping.load(Ordering::Acquire) {
                            return;
                        }
                        let reply = match ready {
                            Ok(execution) => execution.run(&asked, &options),
                            Err(why) => why.reply(&asked.source),
                        };
                        #[cfg(debug_assertions)]
                        options.counts.count(|work| work.answered += 1);
                        hear(Heard::Answered(Answered { key: asked.key, reply }));
                    }));
                    if outcome.is_err() {
                        lost(format!(
                            "the app.ts module thread panicked while answering {}. Reopen the session.",
                            asked.source
                        ));
                        break;
                    }
                }
            })
            .map_err(|why| format!("start app.ts's module thread: {why}"))?;
        #[cfg(debug_assertions)]
        counts.count(|work| work.threads += 1);
        Ok(Self {
            send: Some(send),
            closing,
            thread: Some(thread),
            #[cfg(debug_assertions)]
            counts,
        })
    }

    /// Post a call for separate delivery by its owner.
    pub fn ask(&mut self, asked: Asked) -> Result<(), String> {
        let closed = || "The app.ts module thread closed. Reopen the session.".to_owned();
        self.send
            .as_ref()
            .ok_or_else(closed)?
            .send(asked)
            .map_err(|_| closed())?;
        #[cfg(debug_assertions)]
        self.counts.count(|work| work.asked += 1);
        Ok(())
    }

    /// Close the channel and hand back the module thread, unjoined: it ends once the call it
    /// is running returns, and runs none after it.
    pub(crate) fn close(&mut self) -> Option<JoinHandle<()>> {
        self.closing.store(true, Ordering::Release);
        drop(self.send.take());
        self.thread.take()
    }
}

pub(crate) enum BuildFailure {
    Deadline(Duration),
    Invalid(String),
}

impl BuildFailure {
    fn reply(&self, source: &str) -> Reply {
        let message = match self {
            Self::Deadline(limit) => format!(
                "[js:bundle-timeout] {source}: app.ts bundle build exceeded {} ms. Check the compiler or increase the bundle timeout.",
                limit.as_millis()
            ),
            Self::Invalid(why) => format!("{source}: {why}"),
        };
        Reply::Called(Err(CallFailure::new(CallFailureKind::Unavailable, message)))
    }
}

impl Drop for Carrier {
    fn drop(&mut self) {
        if let Some(thread) = self
            .close()
            .filter(|worker| worker.thread().id() != thread::current().id())
        {
            let _ = thread.join();
            #[cfg(debug_assertions)]
            self.counts.count(|work| work.joined += 1);
        }
    }
}

/// The bytecode compiled from `app.ts` against the plan: immutable bytes, which many runtimes
/// may run.
pub(crate) struct Compiled {
    plan: Plan,
    bytecode: Vec<u8>,
}

/// The slot the runtimes of one carrier share: empty until a build succeeds. A failed build
/// leaves it empty, so the next runtime builds again.
pub(crate) type Shared = Arc<Mutex<Option<Compiled>>>;

impl Compiled {
    fn build(
        app: &Path,
        plan: &[u8],
        options: &Options,
        deadline: &Deadline,
    ) -> Result<Self, String> {
        let plan = Plan::decode(plan).map_err(|e| e.to_string())?;
        let expected_sources: Vec<String> = plan
            .sources
            .iter()
            .map(|row| plan.str(row.name))
            .filter(|name| {
                !exact_plan::host_owned_source(name)
                    && plan.module_named(name).is_none()
                    && plan.fetch_named(name).is_none()
            })
            .map(str::to_owned)
            .collect();
        let dts = contract::typescript(&plan)?;
        let tools = Tools::resolve().map_err(|why| why.to_string())?;
        let output = |command: &mut std::process::Command| deadline.output(command);
        let bundle = build_with_output(
            &tools,
            &BuildRequest {
                app_dir: app,
                entry_file: "app.ts",
                contract_dts: &dts,
                expected_sources: &expected_sources,
                dep_root: None,
                grants: Default::default(),
                mode: options.mode,
            },
            &output,
        )
        .map_err(|why| why.to_string())?;
        if bundle.bundle_mjs.export().is_none() {
            return Err("app.ts has no verified exports. Export the app's sources.".into());
        }
        let bytecode = exact_js_ts_build::compile_to_ibc(&bundle).map_err(|why| why.to_string())?;
        Ok(Self { plan, bytecode })
    }
}

struct Execution {
    carrier: IbexAppCarrier,
}

impl Execution {
    /// A fresh runtime over the bytecode `compiled` holds. While it holds none, this runtime
    /// builds it and opens over it within the bundle deadline, and keeps it only when both
    /// succeed within it.
    fn prepare(
        app: &Path,
        plan: &[u8],
        options: &Options,
        compiled: &Mutex<Option<Compiled>>,
    ) -> Result<Self, BuildFailure> {
        Self::prepare_with(app, plan, options, compiled, |_| {}, Self::keep)
    }

    fn prepare_with(
        app: &Path,
        plan: &[u8],
        options: &Options,
        compiled: &Mutex<Option<Compiled>>,
        after_open: impl FnOnce(&mut Deadline),
        keep: fn(
            &mut Option<Compiled>,
            Result<(Self, Compiled), String>,
            bool,
            Duration,
        ) -> Result<Self, BuildFailure>,
    ) -> Result<Self, BuildFailure> {
        let mut held = compiled.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(compiled) = held.as_ref() {
            return Self::open(compiled, options).map_err(BuildFailure::Invalid);
        }
        #[cfg(debug_assertions)]
        options.counts.count(|work| work.bundles += 1);
        let mut deadline = Deadline::new(options.bundle_timeout);
        let built = Compiled::build(app, plan, options, &deadline)
            .and_then(|compiled| Ok((Self::open(&compiled, options)?, compiled)));
        after_open(&mut deadline);
        keep(&mut held, built, deadline.expired(), options.bundle_timeout)
    }

    /// Keep what was `built` in `held` only when it was built and opened before its deadline
    /// had `expired`: a build over its deadline is refused and not kept.
    fn keep(
        held: &mut Option<Compiled>,
        built: Result<(Self, Compiled), String>,
        expired: bool,
        limit: Duration,
    ) -> Result<Self, BuildFailure> {
        if expired {
            return Err(BuildFailure::Deadline(limit));
        }
        let (execution, compiled) = built.map_err(BuildFailure::Invalid)?;
        *held = Some(compiled);
        Ok(execution)
    }

    /// A runtime of its own over `compiled`: nothing another runtime ran is in its heap.
    fn open(compiled: &Compiled, options: &Options) -> Result<Self, String> {
        let carrier = IbexAppCarrier::from_plan(
            compiled.plan.clone(),
            compiled.bytecode.clone(),
            options.config.clone(),
        )?;
        #[cfg(debug_assertions)]
        let carrier = {
            let mut carrier = carrier;
            if matches!(options.mode, BuildMode::Development { .. }) {
                carrier.engine_mut().record_diagnostics(|source, warning| {
                    use std::io::Write;
                    let _ = writeln!(std::io::stderr().lock(), "app.ts {source}: {warning}");
                });
            }
            carrier
        };
        #[cfg(debug_assertions)]
        options.counts.count(|work| work.runtimes += 1);
        Ok(Self { carrier })
    }

    fn run(&mut self, asked: &Asked, options: &Options) -> Reply {
        let fail = |kind: CallFailureKind, message: String| {
            Reply::Called(Err(CallFailure::new(kind, message)))
        };
        let wire_req = WireMessage::StatelessCall(StatelessCall {
            correlation: asked.key,
            grant_id: asked.key,
            export_name: asked.source.clone(),
            args_bytes: asked.args.clone(),
        });
        let encoded_req = match wire_req.encode() {
            Ok(bytes) => bytes,
            Err(err) => {
                return fail(
                    CallFailureKind::Unavailable,
                    format!("[wire:v2] encode {}: {err:?}", asked.source),
                );
            }
        };
        let decoded_req = match WireMessage::decode(&encoded_req, &DecodeBudget::default()) {
            Ok(WireMessage::StatelessCall(call)) => call,
            Ok(_) | Err(_) => {
                return fail(
                    CallFailureKind::Unavailable,
                    format!("[wire:v2] decode {}: malformed request frame", asked.source),
                );
            }
        };
        let before = self.carrier.retire_replacements();
        #[cfg(debug_assertions)]
        if let Some(observe) = &options.counts.on_invoke {
            observe();
        }
        let res = self
            .carrier
            .invoke_bytes(&decoded_req.export_name, &decoded_req.args_bytes);
        let replaced = self.carrier.retire_replacements() - before;
        #[cfg(not(debug_assertions))]
        let _ = (options, replaced);
        #[cfg(debug_assertions)]
        {
            let invoked = !matches!(
                res,
                Err(exact_js_api::RuntimeFault::UnknownExport { .. }
                    | exact_js_api::RuntimeFault::BadArguments { .. })
            );
            options.counts.count(|work| {
                work.runtimes += replaced;
                work.invoked += usize::from(invoked);
            });
        }
        let mut failure_kind = CallFailureKind::Unavailable;
        let mut failure_code: Option<String> = None;
        let wire_reply = match res {
            Ok((value_bytes, _)) => WireMessage::StatelessReply(StatelessReply {
                correlation: decoded_req.correlation,
                ok: true,
                value_bytes,
                error_text: String::new(),
            }),
            Err(why) => {
                let failure = why.to_call_failure(&decoded_req.export_name);
                failure_kind = failure.kind;
                failure_code = failure.source_code;
                WireMessage::StatelessReply(StatelessReply {
                    correlation: decoded_req.correlation,
                    ok: false,
                    value_bytes: Vec::new(),
                    error_text: failure.message,
                })
            }
        };
        let encoded_reply = match wire_reply.encode() {
            Ok(bytes) => bytes,
            Err(err) => {
                return fail(
                    CallFailureKind::Unavailable,
                    format!("[wire:v2] encode reply {}: {err:?}", asked.source),
                );
            }
        };
        match WireMessage::decode(&encoded_reply, &DecodeBudget::default()) {
            Ok(WireMessage::StatelessReply(reply)) if reply.ok => {
                Reply::Called(Ok(reply.value_bytes))
            }
            Ok(WireMessage::StatelessReply(reply)) => Reply::Called(Err(
                CallFailure::with_source_code(failure_kind, reply.error_text, failure_code),
            )),
            Ok(_) => fail(
                CallFailureKind::Unavailable,
                format!(
                    "[wire:v2] decode reply {}: unexpected frame kind",
                    asked.source
                ),
            ),
            Err(err) => fail(
                CallFailureKind::Unavailable,
                format!("[wire:v2] decode reply {}: {err:?}", asked.source),
            ),
        }
    }
}

#[cfg(test)]
mod tests;
