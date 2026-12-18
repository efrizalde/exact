//! Seeded tests for `exact-js-api` (LLP 1198 D3; LLP 1177.010 W1, W3).

use exact_engine_api::{Call, CallFailure, CallFailureKind, Reply};
use exact_js_api::{
    BytecodeFormat, CallOutcome, CallSignature, CompiledModule, EngineConfig, JsEngine,
    RuntimeFault, StatelessDispatcher,
};
use exact_plan::Value;
use std::collections::BTreeMap;

struct StubEngine {
    config: EngineConfig,
    retired: bool,
    fault_once: Option<RuntimeFault>,
}

impl JsEngine for StubEngine {
    fn format(&self) -> BytecodeFormat {
        BytecodeFormat::QuickJsNg
    }
    fn config(&self) -> &EngineConfig {
        &self.config
    }
    fn compile_module(&self, name: &str, src: &str) -> Result<CompiledModule, RuntimeFault> {
        Ok(CompiledModule {
            name: name.into(),
            format: BytecodeFormat::QuickJsNg,
            bytes: src.as_bytes().to_vec(),
        })
    }
    fn call_stateless(
        &mut self,
        _module: &CompiledModule,
        export: &str,
        args: &[Value],
        _signature: Option<&CallSignature>,
    ) -> Result<CallOutcome, RuntimeFault> {
        if self.retired {
            return Err(RuntimeFault::EngineRetired {
                prior_fault: "retired".into(),
            });
        }
        if let Some(fault) = self.fault_once.take() {
            if fault.retires_vm() {
                self.retired = true;
            }
            return Err(fault);
        }
        if export == "echo" {
            let first = args.first().cloned().unwrap_or(Value::Unit);
            Ok(CallOutcome {
                value_bytes: first.to_bytes(),
                entropy_draws: 0,
                clock_reads: 0,
                console_lines: Vec::new(),
                engine_crossings: 1,
            })
        } else {
            Err(RuntimeFault::UnknownExport {
                name: export.into(),
            })
        }
    }
    fn call_stateless_bytes(
        &mut self,
        module: &CompiledModule,
        export: &str,
        args_bytes: &[u8],
        signature: Option<&CallSignature>,
    ) -> Result<CallOutcome, RuntimeFault> {
        let args = exact_js_api::decode_arg_list(args_bytes)?;
        self.call_stateless(module, export, &args, signature)
    }
    fn is_retired(&self) -> bool {
        self.retired
    }
    fn live_vm_count(&self) -> usize {
        usize::from(!self.retired)
    }
}

#[test]
fn seeded_containment_fault_maps_to_unavailable_and_retires_vm_without_leaking() {
    let mut generation = 0u32;
    let module = CompiledModule {
        name: "app.ts".into(),
        format: BytecodeFormat::QuickJsNg,
        bytes: vec![1, 2, 3],
    };
    let mut dispatcher = StatelessDispatcher::new(
        EngineConfig::default(),
        |cfg| {
            generation += 1;
            Ok(StubEngine {
                config: cfg.clone(),
                retired: false,
                fault_once: (generation == 1).then_some(RuntimeFault::MemoryLimitExceeded {
                    limit_bytes: 16 << 20,
                }),
            })
        },
        module,
        BTreeMap::new(),
    )
    .unwrap();

    let call = Call {
        capability: 7u64,
        target: "items".into(),
        source: "echo".into(),
        args: Value::list(vec![Value::Number(42.0)]).to_bytes(),
    };
    let reply1 = dispatcher.answer(&call);
    match reply1 {
        Reply::Called(Err(failure)) => {
            assert_eq!(failure.kind, CallFailureKind::Unavailable);
            assert!(failure.message.starts_with("[js:oom] echo:"), "{failure:?}");
        }
        other => panic!("expected Unavailable CallFailure, got {other:?}"),
    }
    assert_eq!(
        dispatcher.live_vm_count(),
        0,
        "dead VM must not be retained"
    );

    let reply2 = dispatcher.answer(&call);
    assert_eq!(reply2, Reply::Called(Ok(Value::Number(42.0).to_bytes())));
    assert_eq!(dispatcher.replacements(), 1);
    assert_eq!(dispatcher.live_vm_count(), 1);

    let unknown = Call {
        capability: 8u64,
        target: "items".into(),
        source: "missing".into(),
        args: Value::list(vec![]).to_bytes(),
    };
    assert!(matches!(
        dispatcher.answer(&unknown),
        Reply::Called(Err(CallFailure {
            kind: CallFailureKind::UnknownSource,
            ..
        }))
    ));
    let bad = Call {
        capability: 9u64,
        target: "items".into(),
        source: "echo".into(),
        args: vec![0xff, 0xff],
    };
    assert!(matches!(
        dispatcher.answer(&bad),
        Reply::Called(Err(CallFailure {
            kind: CallFailureKind::BadArguments,
            ..
        }))
    ));
}
