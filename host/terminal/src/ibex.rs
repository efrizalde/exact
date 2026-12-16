//! Stateless TypeScript/JS module carrier over `ibex3` for terminal apps (LLP 1211 D9).
//!
//! Opt-in via the `ibex` Cargo feature so Rust-only TUI binaries link zero bytes of
//! `ibex3` (P9). Handles bytecode loading, `Value` decoding across the stateless
//! `RealmTemplate` boundary, and automatic engine recovery after containment faults
//! (OOM or turn timeout).

pub use exact_js_api::{BytecodeFormat, CallSignature, CompiledModule, EngineConfig, RuntimeFault};
pub use exact_js_value::Shape;

use exact_js_api::JsEngine;
use exact_js_ibex::IbexEngine;
use exact_plan::Value;

/// Stateless `ibex3` module runner with automatic retired-engine recovery.
pub struct IbexModule {
    config: EngineConfig,
    engine: IbexEngine,
    module: CompiledModule,
    faults: u64,
}

impl IbexModule {
    /// Construct a carrier from precompiled `.ibc` bytecode using default containment limits.
    pub fn from_bytes(name: impl Into<String>, bytes: &[u8]) -> Result<Self, String> {
        let module = CompiledModule {
            name: name.into(),
            format: BytecodeFormat::Ibex,
            bytes: bytes.to_vec(),
        };
        Self::new(module, EngineConfig::default())
    }

    /// Construct a carrier with a precompiled module and explicit `EngineConfig`.
    pub fn new(module: CompiledModule, config: EngineConfig) -> Result<Self, String> {
        let engine = IbexEngine::new(config.clone()).map_err(|e| format!("init ibex3: {e}"))?;
        Ok(Self {
            config,
            engine,
            module,
            faults: 0,
        })
    }

    /// Replace the active compiled `.ibc` module without discarding host state.
    pub fn replace_module(&mut self, module: CompiledModule) {
        self.module = module;
    }

    /// Number of Pair C `RealmTemplate` zero-`mmap` resets performed by `ibex3`.
    pub fn template_resets(&self) -> u64 {
        self.engine.template_resets()
    }

    /// Total number of containment or runtime faults observed by this module.
    pub fn faults(&self) -> u64 {
        self.faults
    }

    /// Invoke an exported function across the stateless `ibex3` boundary and decode its
    /// `exact_plan::Value` reply. If a containment fault retires the underlying VM, a fresh
    /// `IbexEngine` is instantiated before returning the fault so subsequent calls recover.
    pub fn call(
        &mut self,
        export: &str,
        args: &[Value],
        signature: Option<&CallSignature>,
    ) -> Result<Value, RuntimeFault> {
        match self
            .engine
            .call_stateless(&self.module, export, args, signature)
        {
            Ok(outcome) => {
                let mut reader = exact_plan::bytes::Reader::new(&outcome.value_bytes);
                Value::decode(&mut reader).map_err(|e| {
                    self.faults += 1;
                    RuntimeFault::runtime_error(format!("malformed reply: {e:?}"))
                })
            }
            Err(fault) => {
                self.faults += 1;
                if self.engine.is_retired() {
                    if let Ok(fresh) = IbexEngine::new(self.config.clone()) {
                        self.engine = fresh;
                    }
                }
                Err(fault)
            }
        }
    }
}
