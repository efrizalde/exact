//! Fixed interface crate for exact3's native JavaScript carrier (LLP 1198 D3, D5; LLP 1177.010 W3).
//!
//! Phase 1 (v1) binds stateless, one-shot JavaScript module calls directly to
//! `exact_engine_api::Call` and `exact_engine_api::Reply::Called` without forking a
//! second call envelope (LLP 1172 P11). Containment faults map onto
//! `CallFailureKind::Unavailable` with structured diagnostic prefixes and typed turn records.
#![forbid(unsafe_code)]

mod grants;
pub use grants::StatelessGrants;
pub mod execution_mode;
pub use execution_mode::{
    global_access, ExecutionMode, GlobalAccess, GlobalRule, SubtleCryptoGroup,
    EXECUTION_MODE_GLOBALS, SCRUBBED_WEB_WORKER_GLOBALS,
};

use exact_engine_api::{Call, CallFailure, CallFailureKind, Reply};
use exact_js_value::Shape;
use exact_plan::Value;
use std::collections::BTreeMap;
use std::fmt;

/// Default hard memory limit per JS runtime (64 MiB; LLP 1198 D3).
pub const DEFAULT_MEMORY_LIMIT_BYTES: usize = 64 * 1024 * 1024;
/// Default runaway watchdog backstop (2,000 ms; LLP 1177.023 §5.2; LLP 1198 D3).
pub const DEFAULT_RUNAWAY_TIMEOUT_MS: u64 = 2_000;
/// Default native C stack ceiling per JS runtime (1 MiB).
pub const DEFAULT_MAX_STACK_BYTES: usize = 1024 * 1024;

/// Configuration for a native JavaScript runtime instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineConfig {
    /// Hard memory ceiling covering both JS heap objects and external ArrayBuffer backing stores.
    pub memory_limit_bytes: usize,
    /// Runaway backstop in milliseconds; interrupts infinite loops cleanly.
    pub runaway_timeout_ms: u64,
    /// Native stack ceiling in bytes.
    pub max_stack_bytes: usize,
    /// Release hardening: disable `eval` and dynamic `Function` construction.
    pub disable_eval: bool,
    /// Freeze shared intrinsic prototypes while keeping `globalThis` extensible within each call.
    pub freeze_intrinsics: bool,
    /// Optional agent seed for deterministic session-owned `crypto` randomness (`"typescript"` label).
    pub agent_seed: Option<u64>,
    /// A host may further restrict the grants carried by the app.
    pub grant_limit: Option<StatelessGrants>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
            runaway_timeout_ms: DEFAULT_RUNAWAY_TIMEOUT_MS,
            max_stack_bytes: DEFAULT_MAX_STACK_BYTES,
            disable_eval: true,
            freeze_intrinsics: true,
            agent_seed: None,
            grant_limit: None,
        }
    }
}

/// Which backend produced a compiled bytecode artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BytecodeFormat {
    /// QuickJS-NG serialized bytecode (`.qjsb`, W3 interim / CI backend).
    QuickJsNg,
    /// Hermes bytecode (`.hbc`, legacy C++ backend).
    Hermes,
    /// Exact's pure-Rust JS VM bytecode (ibex3, LLP 1189; default on iOS/macOS).
    Ibex,
}

/// Pre-validated immutable serialized bytecode ready for fresh per-call instantiation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledModule {
    pub name: String,
    pub format: BytecodeFormat,
    pub bytes: Vec<u8>,
}

impl CompiledModule {
    pub fn with_grants(mut self, grants: StatelessGrants) -> Self {
        grants.append_to(&mut self.bytes);
        self
    }
}

/// Typed containment or execution fault from a native JS engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeFault {
    /// Native allocator refused an allocation exceeding `memory_limit_bytes`.
    MemoryLimitExceeded { limit_bytes: usize },
    /// Watchdog interrupted execution after `timeout_ms`.
    TurnTimeout { timeout_ms: u64 },
    /// Code attempted to invoke an unguarded forbidden global or disabled eval/Function.
    ForbiddenGlobal { name: String },
    /// Export returned a Promise still pending after draining the turn's microtask queue.
    UnsettledMicrotask { detail: String },
    /// An uncaught JS exception or value conversion error.
    /// `source_code` is populated only for application-thrown JS errors carrying a valid
    /// bounded `.code` string; internal VM/decode errors leave it `None`.
    RuntimeError {
        detail: String,
        source_code: Option<String>,
    },
    /// Call attempted on a VM already retired by a prior containment fault.
    EngineRetired { prior_fault: String },
    /// Bytecode compilation or deserialization failed.
    InvalidBytecode { detail: String },
    /// Export name was not found on the module.
    UnknownExport { name: String },
    /// Call arguments failed decoding or shape validation.
    BadArguments { detail: String },
}

impl RuntimeFault {
    /// Whether this fault permanently retires the underlying VM instance.
    pub fn retires_vm(&self) -> bool {
        matches!(
            self,
            Self::MemoryLimitExceeded { .. }
                | Self::TurnTimeout { .. }
                | Self::EngineRetired { .. }
        )
    }

    /// Stable machine-readable diagnostic prefix for turn logs and `CallFailure.message`.
    pub fn prefix(&self) -> &'static str {
        match self {
            Self::MemoryLimitExceeded { .. } => "[js:oom]",
            Self::TurnTimeout { .. } => "[js:timeout]",
            Self::ForbiddenGlobal { .. } => "[js:forbidden-global]",
            Self::UnsettledMicrotask { .. } => "[js:unsettled-microtask]",
            Self::RuntimeError { .. } => "[js:runtime]",
            Self::EngineRetired { .. } => "[js:retired]",
            Self::InvalidBytecode { .. } => "[js:bytecode]",
            Self::UnknownExport { .. } => "[js:unknown-export]",
            Self::BadArguments { .. } => "[js:bad-arguments]",
        }
    }

    /// Construct a [`RuntimeFault::RuntimeError`] with no explicit application error code.
    pub fn runtime_error(detail: impl Into<String>) -> Self {
        Self::RuntimeError {
            detail: detail.into(),
            source_code: None,
        }
    }

    /// Map this fault onto `exact_engine_api::CallFailure` without extending the closed
    /// `CallFailureKind` enum (LLP 1198 D3; LLP 1172 P11).
    pub fn to_call_failure(&self, source: &str) -> CallFailure {
        let kind = match self {
            Self::UnknownExport { .. } => CallFailureKind::UnknownSource,
            Self::BadArguments { .. } => CallFailureKind::BadArguments,
            Self::MemoryLimitExceeded { .. }
            | Self::TurnTimeout { .. }
            | Self::ForbiddenGlobal { .. }
            | Self::UnsettledMicrotask { .. }
            | Self::RuntimeError { .. }
            | Self::EngineRetired { .. }
            | Self::InvalidBytecode { .. } => CallFailureKind::Unavailable,
        };
        let source_code = match self {
            Self::RuntimeError { source_code, .. } => source_code.clone(),
            _ => None,
        };
        CallFailure::with_source_code(
            kind,
            format!("{} {source}: {self}", self.prefix()),
            source_code,
        )
    }
}

impl fmt::Display for RuntimeFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MemoryLimitExceeded { limit_bytes } => {
                write!(f, "memory limit exceeded ({limit_bytes} bytes)")
            }
            Self::TurnTimeout { timeout_ms } => {
                write!(f, "turn exceeded runaway backstop ({timeout_ms} ms)")
            }
            Self::ForbiddenGlobal { name } => write!(f, "forbidden global `{name}`"),
            Self::UnsettledMicrotask { detail } => {
                write!(f, "unsettled microtask or pending promise: {detail}")
            }
            Self::RuntimeError { detail, .. } => write!(f, "{detail}"),
            Self::EngineRetired { prior_fault } => {
                write!(f, "engine retired after prior fault: {prior_fault}")
            }
            Self::InvalidBytecode { detail } => write!(f, "invalid bytecode: {detail}"),
            Self::UnknownExport { name } => write!(f, "export `{name}` not found"),
            Self::BadArguments { detail } => write!(f, "bad arguments: {detail}"),
        }
    }
}

impl std::error::Error for RuntimeFault {}

/// Ownership discipline for a byte buffer crossing from Rust into JS (LLP 1198 D3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BufferOwnership {
    /// Copied into allocator-accounted backing owned by the JS runtime.
    Owned(Vec<u8>),
    /// Borrowed only for the synchronous callback and deterministically detached before return.
    DetachedOnReturn,
}

/// Optional declared shapes for one source call (arguments and return value).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CallSignature {
    pub args: Vec<Shape>,
    pub result: Option<Shape>,
}

/// Result of one successful stateless v1 call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallOutcome {
    /// Encoded `exact_plan::Value` bytes ready for `Reply::Called(Ok(...))`.
    pub value_bytes: Vec<u8>,
    /// Number of randomness draws made during the call (marks device-dependent reads, E20/E1).
    pub entropy_draws: u64,
    pub clock_reads: u64,
    /// Session-local console lines emitted during the call.
    pub console_lines: Vec<String>,
    /// Engine boundary crossings executed (counted cost law W10: 1 per call).
    pub engine_crossings: u32,
}

/// Structured record appended to the session turn log for every JS call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallRecord {
    pub source: String,
    pub entropy_draws: u64,
    pub clock_reads: u64,
    pub console_lines: Vec<String>,
    pub fault: Option<RuntimeFault>,
    pub vm_retired: bool,
    pub engine_crossings: u32,
}

/// Narrow native JavaScript engine interface (LLP 1177.010 W3; LLP 1198 D3, D5).
pub trait JsEngine {
    /// Backend bytecode format produced and accepted by this engine.
    fn format(&self) -> BytecodeFormat;

    /// Configuration active on this engine instance.
    fn config(&self) -> &EngineConfig;

    /// Compile an ES module source string into immutable serialized bytecode.
    fn compile_module(
        &self,
        module_name: &str,
        source: &str,
    ) -> Result<CompiledModule, RuntimeFault>;

    /// Execute one v1 stateless call in a fresh execution context over `module`, passing
    /// `args` (plan `Value::List` items) directly across the engine boundary and returning
    /// the encoded `exact_plan::Value` bytes.
    fn call_stateless(
        &mut self,
        module: &CompiledModule,
        export: &str,
        args: &[Value],
        signature: Option<&CallSignature>,
    ) -> Result<CallOutcome, RuntimeFault>;

    /// Execute one v1 stateless call directly from canonical `exact_plan::Value`
    /// argument list bytes, avoiding intermediate `exact_plan::Value` tree allocation
    /// in `StatelessDispatcher::answer` (LLP 1208 D2).
    fn call_stateless_bytes(
        &mut self,
        module: &CompiledModule,
        export: &str,
        args_bytes: &[u8],
        signature: Option<&CallSignature>,
    ) -> Result<CallOutcome, RuntimeFault>;

    /// Whether this engine has been retired by a containment fault and must be replaced.
    fn is_retired(&self) -> bool;

    /// Number of live underlying VMs currently held by this handle (0 once retired).
    fn live_vm_count(&self) -> usize;
}

/// Decode canonical `exact_plan::Value` bytes expecting one top-level `Value::List`.
pub fn decode_arg_list(args_bytes: &[u8]) -> Result<Vec<Value>, RuntimeFault> {
    match Value::from_bytes(args_bytes) {
        Ok(Value::List(items)) => Ok(items.to_vec()),
        _ => Err(RuntimeFault::BadArguments {
            detail: "arguments are not one plan list value".into(),
        }),
    }
}

/// Stateless v1 dispatcher binding `exact_engine_api::Call` directly to `Reply::Called`.
///
/// Automatically retires and drops any VM that hits a containment fault (OOM or runaway
/// backstop) and instantiates a fresh VM on the next eligible call (`0` retained dead VMs).
pub struct StatelessDispatcher<E, F> {
    config: EngineConfig,
    factory: F,
    engine: Option<E>,
    module: CompiledModule,
    signatures: BTreeMap<String, CallSignature>,
    records: Vec<CallRecord>,
    replacements: u64,
}

impl<E: JsEngine, F: FnMut(&EngineConfig) -> Result<E, RuntimeFault>> StatelessDispatcher<E, F> {
    pub fn new(
        config: EngineConfig,
        mut factory: F,
        module: CompiledModule,
        signatures: BTreeMap<String, CallSignature>,
    ) -> Result<Self, RuntimeFault> {
        let engine = factory(&config)?;
        Ok(Self {
            config,
            factory,
            engine: Some(engine),
            module,
            signatures,
            records: Vec::new(),
            replacements: 0,
        })
    }

    /// Answer one `exact_engine_api::Call` and produce the exact `Reply::Called` to deliver
    /// via `Engine::deliver`, passing canonical argument bytes straight across the engine seam
    /// without an intermediate `bytes -> exact_plan::Value -> bytes` round-trip (LLP 1208 D2).
    pub fn answer<C>(&mut self, call: &Call<C>) -> Reply {
        if call.args.first().copied() != Some(6) {
            let fault = RuntimeFault::BadArguments {
                detail: "arguments are not one plan list value".into(),
            };
            self.records.push(CallRecord {
                source: call.source.clone(),
                entropy_draws: 0,
                clock_reads: 0,
                console_lines: Vec::new(),
                fault: Some(fault.clone()),
                vm_retired: false,
                engine_crossings: 0,
            });
            return Reply::Called(Err(fault.to_call_failure(&call.source)));
        }

        if self.engine.as_ref().is_none_or(JsEngine::is_retired) {
            self.engine = None;
            match (self.factory)(&self.config) {
                Ok(fresh) => {
                    self.engine = Some(fresh);
                    self.replacements += 1;
                }
                Err(fault) => {
                    self.records.push(CallRecord {
                        source: call.source.clone(),
                        entropy_draws: 0,
                        clock_reads: 0,
                        console_lines: Vec::new(),
                        fault: Some(fault.clone()),
                        vm_retired: true,
                        engine_crossings: 0,
                    });
                    return Reply::Called(Err(fault.to_call_failure(&call.source)));
                }
            }
        }

        let sig = self.signatures.get(&call.source);
        let result = self
            .engine
            .as_mut()
            .expect("engine ensured above")
            .call_stateless_bytes(&self.module, &call.source, &call.args, sig);

        match result {
            Ok(outcome) => {
                self.records.push(CallRecord {
                    source: call.source.clone(),
                    entropy_draws: outcome.entropy_draws,
                    clock_reads: outcome.clock_reads,
                    console_lines: outcome.console_lines,
                    fault: None,
                    vm_retired: false,
                    engine_crossings: outcome.engine_crossings,
                });
                Reply::Called(Ok(outcome.value_bytes))
            }
            Err(fault) => {
                let retired =
                    fault.retires_vm() || self.engine.as_ref().is_some_and(JsEngine::is_retired);
                if retired {
                    // Drop the dead VM immediately: 0 retained dead VMs (LLP 1198 Step 3 W10).
                    self.engine = None;
                }
                let crossings = u32::from(!matches!(fault, RuntimeFault::BadArguments { .. }));
                self.records.push(CallRecord {
                    source: call.source.clone(),
                    entropy_draws: 0,
                    clock_reads: 0,
                    console_lines: Vec::new(),
                    fault: Some(fault.clone()),
                    vm_retired: retired,
                    engine_crossings: crossings,
                });
                Reply::Called(Err(fault.to_call_failure(&call.source)))
            }
        }
    }

    pub fn records(&self) -> &[CallRecord] {
        &self.records
    }

    pub fn replacements(&self) -> u64 {
        self.replacements
    }

    pub fn live_vm_count(&self) -> usize {
        self.engine.as_ref().map_or(0, JsEngine::live_vm_count)
    }
}
