use crate::{verify_ibc_bytes, IbexEngine};
use exact_engine_api::{Call, Reply};
use exact_js_api::{
    BytecodeFormat, CallSignature, CompiledModule, EngineConfig, RuntimeFault, StatelessDispatcher,
};
use exact_js_value::PlanShapes;
use exact_plan::{Plan, Value as PlanValue};
use std::collections::BTreeMap;

/// Extracts typed [`CallSignature`]s for every declared source in `plan`.
pub fn signatures_from_plan(plan: &Plan) -> Result<BTreeMap<String, CallSignature>, RuntimeFault> {
    let mut out = BTreeMap::new();
    let mut shapes = PlanShapes::new(plan);
    for source in &plan.sources {
        let name = plan.str(source.name);
        if name.starts_with("exact") {
            continue;
        }
        let mut args = Vec::with_capacity(source.params.len as usize);
        for param_id in source.params.iter() {
            let ty = plan.source_param(param_id).ty;
            let shape = shapes.shape(ty).map_err(|detail| {
                RuntimeFault::runtime_error(format!("{name}: param shape: {detail}"))
            })?;
            args.push(shape);
        }
        let result = shapes.shape(source.ty).map_err(|detail| {
            RuntimeFault::runtime_error(format!("{name}: return shape: {detail}"))
        })?;
        out.insert(
            name.to_string(),
            CallSignature {
                args,
                result: Some(result),
            },
        );
    }
    Ok(out)
}

type IbexFactory = fn(&EngineConfig) -> Result<IbexEngine, RuntimeFault>;

fn make_ibex_engine(cfg: &EngineConfig) -> Result<IbexEngine, RuntimeFault> {
    IbexEngine::new(cfg.clone())
}

/// High-level runtime-only `ibex3` dispatcher over precompiled `.ibc` bytecode.
pub struct IbexRuntime {
    dispatcher: StatelessDispatcher<IbexEngine, IbexFactory>,
    bytecode: Vec<u8>,
}

impl IbexRuntime {
    /// Boots directly from precompiled `.ibc` bytecode with zero parse/compile cost.
    pub fn from_bytecode(
        name: &str,
        bytes: Vec<u8>,
        signatures: BTreeMap<String, CallSignature>,
        config: EngineConfig,
    ) -> Result<Self, RuntimeFault> {
        verify_ibc_bytes(&bytes)?;
        let module = CompiledModule {
            name: name.to_string(),
            format: BytecodeFormat::Ibex,
            bytes: bytes.clone(),
        };
        let dispatcher =
            StatelessDispatcher::new(config, make_ibex_engine as IbexFactory, module, signatures)?;
        Ok(Self {
            dispatcher,
            bytecode: bytes,
        })
    }

    /// Raw verified `BytecodeFormat::Ibex` (`.ibc`) bytes.
    pub fn bytecode(&self) -> &[u8] {
        &self.bytecode
    }

    /// Answers an [`exact_engine_api::Call`] directly on `ibex3` without double conversion.
    pub fn answer<C>(&mut self, call: &Call<C>) -> Reply {
        self.dispatcher.answer(call)
    }

    /// Invokes exported function `source` with typed `exact_plan::Value` arguments.
    pub fn call(&mut self, source: &str, args: &[PlanValue]) -> Result<PlanValue, RuntimeFault> {
        let call = Call {
            capability: (),
            target: source.to_string(),
            source: source.to_string(),
            args: PlanValue::list(args.to_vec()).to_bytes(),
        };
        match self.dispatcher.answer(&call) {
            Reply::Called(Ok(bytes)) => PlanValue::from_bytes(&bytes).map_err(|e| {
                RuntimeFault::runtime_error(format!("decode answer for `{source}`: {e:?}"))
            }),
            Reply::Called(Err(failure)) => Err(RuntimeFault::RuntimeError {
                detail: failure.message,
                source_code: failure.source_code,
            }),
            other => Err(RuntimeFault::runtime_error(format!(
                "unexpected reply for `{source}`: {other:?}"
            ))),
        }
    }
}
