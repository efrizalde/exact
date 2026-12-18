//! An app-owned invocation keeps its Promise roots in a private realm across
//! provider completions. The session owner only runs JavaScript while starting
//! or completing a call. Dropping the call releases its realm and pending work.

use super::{IbexAppCarrier, IbexEngine, Reply, RuntimeFault};
use crate::{
    decode_plan_bytes_args_to_vm, encode_js_reply_to_plan_bytes, exc_facts, exc_fault, is_callable,
    turn_host, unwrap_promise, CallHostState, JsValue, PumpStop, ReplyDecodeErr, TurnHost,
};
use exact_js_value::{from_json_text, to_json, PlanShapes, Shape};
use exact_plan::{Plan, Value};
use ibex_vm::object::get_prop_result;
use ibex_vm::{Vm, VmError};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// A call to one of this plan's declared operations. Arguments and successful
/// replies use the same plan value wire format as a Contract send.
#[derive(Debug)]
pub struct LocalRequest {
    pub id: u64,
    pub package: String,
    pub operation: String,
    pub args: Vec<u8>,
}

#[derive(Default)]
struct Host {
    allowed: BTreeMap<String, (Option<Shape>, Shape)>,
    pending: BTreeMap<u64, Shape>,
    requests: Vec<LocalRequest>,
    next: u64,
    response: Option<String>,
}

impl Host {
    fn new(plan: &Plan) -> Result<Self, String> {
        let mut host = Host::default();
        let mut shapes = PlanShapes::new(plan);
        for row in &plan.modules {
            let package = plan.str(row.package);
            let operation = plan.str(row.declared);
            if !package.starts_with("local/") || !row.send || operation.contains('.') {
                continue;
            }
            let src = plan.source(row.source);
            let params = src.params;
            let options = match params.len {
                0 => None,
                1 => Some(shapes.shape(plan.source_params[params.start as usize].ty)?),
                _ => {
                    return Err(format!(
                        "{package}.{operation} must take one options object"
                    ))
                }
            };
            host.allowed.insert(
                format!("{package}#{operation}"),
                (options, shapes.shape(src.ty)?),
            );
        }
        Ok(host)
    }
}

impl TurnHost for Host {
    fn request(&mut self, op: &str, text: &str) -> Result<String, String> {
        if op == "poll" {
            return Ok(self.response.take().unwrap_or_default());
        }
        let (options, result) = self
            .allowed
            .get(op)
            .ok_or_else(|| format!("undeclared operation {op}"))?;
        let (package, operation) = op.split_once('#').ok_or("invalid local operation")?;
        let args = match options {
            Some(shape) => vec![from_json_text(text, shape)?],
            None if text == "{}" => Vec::new(),
            None => return Err(format!("{op} takes no arguments")),
        };
        self.next += 1;
        let id = self.next;
        self.pending.insert(id, result.clone());
        self.requests.push(LocalRequest {
            id,
            package: package.into(),
            operation: operation.into(),
            args: Value::list(args).to_bytes(),
        });
        Ok(id.to_string())
    }
}

/// One session-owned app call. Drain the requests and check for a reply after
/// starting it and after each completion. A pending call needs no polling.
pub struct LocalCall {
    running: Option<Box<Invocation>>,
    reply: Option<Reply>,
}

struct Invocation {
    engine: IbexEngine,
    host: Rc<RefCell<Host>>,
    source: String,
    result: Option<Shape>,
    exports: usize,
    promise: usize,
}

impl IbexAppCarrier {
    pub fn start_local_call(&self, source: &str, args: &[u8]) -> LocalCall {
        let mut call = match Invocation::start(self, source, args) {
            Ok(invocation) => LocalCall {
                running: Some(Box::new(invocation)),
                reply: None,
            },
            Err(fault) => {
                return LocalCall {
                    running: None,
                    reply: Some(Reply::Called(Err(fault.to_call_failure(source)))),
                }
            }
        };
        call.resume();
        call
    }
}

impl LocalCall {
    pub fn take_reply(&mut self) -> Option<Reply> {
        self.reply.take()
    }

    pub fn take_requests(&mut self) -> Vec<LocalRequest> {
        self.running
            .as_ref()
            .map(|state| std::mem::take(&mut state.host.borrow_mut().requests))
            .unwrap_or_default()
    }

    pub fn complete(&mut self, id: u64, result: Result<Vec<u8>, String>) -> Result<(), String> {
        let state = self.running.as_ref().ok_or("app call is no longer live")?;
        let mut host = state.host.borrow_mut();
        let shape = host
            .pending
            .remove(&id)
            .ok_or("unknown or duplicate provider completion")?;
        let payload = result.and_then(|bytes| {
            let v = Value::from_bytes(&bytes).map_err(|e| e.to_string())?;
            to_json(&v, &shape).map(|j| j.to_string())
        });
        host.response = Some(match payload {
            Ok(json) => format!("{id}:+{json}"),
            Err(msg) => format!("{id}:-{msg}"),
        });
        drop(host);
        self.resume();
        Ok(())
    }

    fn resume(&mut self) {
        let state = self.running.as_mut().unwrap();
        let result = match state.pump() {
            Ok(Some(bytes)) => Ok(bytes),
            Ok(None) => return,
            Err(fault) => Err(fault.to_call_failure(&state.source)),
        };
        self.reply = Some(Reply::Called(result));
        self.running = None;
    }
}

impl Invocation {
    fn start(carrier: &IbexAppCarrier, source: &str, args: &[u8]) -> Result<Self, RuntimeFault> {
        let spec = carrier
            .sources
            .get(source)
            .ok_or_else(|| RuntimeFault::UnknownExport {
                name: source.into(),
            })?;
        crate::wire::validate_plan_args_bytes(args, &carrier.plan, &spec.params)?;
        let mut engine = IbexEngine::new(carrier.engine.config.clone())?.with_turn_host();
        let host = Rc::new(RefCell::new(
            Host::new(&carrier.plan).map_err(|detail| RuntimeFault::BadArguments { detail })?,
        ));
        let _bound = engine.turn_host.as_ref().unwrap().bind(host.clone());
        let prelude = Rc::new(RefCell::new(CallHostState::new(engine.crypto.clone())));
        // Each call's engine is opened alike, so what one kept of the module serves the next.
        // The call borrows it only to prepare its realm, and returns it when preparing fails
        // too. The realm, its capabilities and its promise stay the call's own.
        engine.cached = carrier.local_cache.take();
        let prepared = engine.prepare_turn_vm(&carrier.bytecode, prelude);
        if let Some(kept) = engine.cached.take() {
            carrier.local_cache.set(Some(kept));
        }
        let (initial, _) = prepared?;
        let vm = engine.pooled_vm.as_mut().unwrap();
        let exports = vm.push_root(initial);
        let params = decode_plan_bytes_args_to_vm(vm, args, Some(&spec.signature.args))?;
        let roots: Vec<_> = params.iter().map(|v| vm.push_root(*v)).collect();
        let atom = vm.roots.atoms.intern(source);
        let live = vm.root_at(exports);
        let callee =
            get_prop_result(vm, live, atom, None).map_err(|e| thrown(vm, e, &engine.config))?;
        if !is_callable(vm, callee) {
            return Err(RuntimeFault::UnknownExport {
                name: source.into(),
            });
        }
        let args: Vec<_> = roots.into_iter().map(|r| vm.root_at(r)).collect();
        let ret = vm
            .call_value(callee, JsValue::UNDEFINED, &args)
            .map_err(|e| thrown(vm, e, &engine.config))?;
        let promise = vm.push_root(ret);
        Ok(Self {
            engine,
            host,
            source: source.into(),
            result: spec.signature.result.clone(),
            exports,
            promise,
        })
    }

    fn pump(&mut self) -> Result<Option<Vec<u8>>, RuntimeFault> {
        let engine = &mut self.engine;
        let _bound = engine.turn_host.as_ref().unwrap().bind(self.host.clone());
        let deadline = engine.deadline();
        let vm = engine.pooled_vm.as_mut().unwrap();
        vm.set_deadline(deadline);
        let (outcome, _) =
            turn_host::pump_turns(vm, self.exports, self.promise, "__exactLocalPump");
        let timed = vm.budget_exhausted();
        let oom = vm.memory_exhausted();
        if timed || oom {
            return Err(exc_fault(
                &engine.config,
                crate::ExcFacts::contained(timed, oom),
            ));
        }
        let value = match outcome {
            Ok(value) => value,
            Err(PumpStop::Thrown(e)) => return Err(thrown(vm, e, &engine.config)),
            Err(PumpStop::Vm(VmError::Thrown(_))) => {
                return Err(thrown(vm, vm.roots.pending_exception, &engine.config))
            }
            Err(PumpStop::Vm(err)) => return Err(engine.map_vm_error(err, None)),
        };
        let settled = match unwrap_promise(vm, value, &self.source, &engine.config) {
            Err(RuntimeFault::UnsettledMicrotask { .. })
                if !self.host.borrow().pending.is_empty() =>
            {
                vm.set_deadline(None);
                return Ok(None);
            }
            result => result?,
        };
        encode_js_reply_to_plan_bytes(
            vm,
            settled,
            self.result.as_ref(),
            engine.config.memory_limit_bytes,
            #[cfg(debug_assertions)]
            None,
        )
        .map(Some)
        .map_err(|e| match e {
            ReplyDecodeErr::Shape(detail) => RuntimeFault::runtime_error(detail),
            ReplyDecodeErr::Fault(fault) => fault,
        })
    }
}

fn thrown(vm: &mut Vm, e: JsValue, config: &crate::EngineConfig) -> RuntimeFault {
    let facts = exc_facts(vm, e);
    exc_fault(config, facts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CachedModule;
    use exact_js_api::EngineConfig;
    use exact_js_ibex_compile::compile_module;
    use exact_plan::{builder::PlanBuilder, TypeKind, TypesId};

    /// A carrier for `source`, whose `run(id)` is the app call and whose plan declares one
    /// local operation, `local/probe#wait`.
    fn open(source: &str) -> IbexAppCarrier {
        open_with(source, EngineConfig::default())
    }

    fn open_with(source: &str, config: EngineConfig) -> IbexAppCarrier {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        open_probe(source, config, b, num)
    }

    fn open_probe(
        source: &str,
        config: EngineConfig,
        mut b: PlanBuilder,
        result: TypesId,
    ) -> IbexAppCarrier {
        let num = b.primitive(TypeKind::Number);
        b.source("run", &[num], num);
        let wait = b.source("wait", &[], result);
        b.module(
            wait,
            ("probe", "local/probe"),
            "wait",
            true,
            false,
            "",
            "",
            "",
        );
        let ibc = compile_module("probe.ts", source).unwrap().bytes;
        IbexAppCarrier::from_plan(b.finish().unwrap(), ibc, config).unwrap()
    }

    fn start(carrier: &IbexAppCarrier, id: f64) -> LocalCall {
        carrier.start_local_call("run", &Value::list(vec![Value::Number(id)]).to_bytes())
    }

    /// Start `run(id)` and return it pending, with the id of its one request.
    fn start_pending(carrier: &IbexAppCarrier, id: f64) -> (LocalCall, u64) {
        let mut call = start(carrier, id);
        assert_eq!(call.take_reply(), None);
        let requests = call.take_requests();
        let [request] = requests.as_slice() else {
            panic!("expected one request, got {requests:?}")
        };
        assert_eq!(
            (request.package.as_str(), request.operation.as_str()),
            ("local/probe", "wait")
        );
        (call, request.id)
    }

    /// The engine of a pending call.
    fn engine_of(call: &LocalCall) -> &IbexEngine {
        &call.running.as_ref().expect("a pending call").engine
    }

    /// Answer a call's request with `value` and return the call's reply.
    fn answer(call: &mut LocalCall, request: u64, value: f64) -> Option<Reply> {
        call.complete(request, Ok(Value::Number(value).to_bytes()))
            .unwrap();
        call.take_reply()
    }

    fn number(n: f64) -> Option<Reply> {
        Some(Reply::Called(Ok(Value::Number(n).to_bytes())))
    }

    /// The message of the failure a call ended with.
    fn failure(call: &mut LocalCall) -> String {
        match call.take_reply() {
            Some(Reply::Called(Err(failure))) => failure.message,
            other => panic!("expected a failed call, got {other:?}"),
        }
    }

    /// What the carrier keeps of its module for the next local call.
    fn kept(carrier: &IbexAppCarrier) -> Option<&'static str> {
        let entry = carrier.local_cache.take();
        let kind = entry.as_ref().map(|entry| match entry.module {
            CachedModule::Template { .. } => "template",
            CachedModule::FreshEval => "fresh evaluation",
        });
        carrier.local_cache.set(entry);
        kind
    }

    #[test]
    fn local_replies_keep_null_options_and_require_every_record_key() {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let string = b.primitive(TypeKind::String);
        let boolean = b.primitive(TypeKind::Bool);
        let value = b.option(num);
        let reading = b.record("Reading", &[("value", value)]);
        let label = b.option(string);
        let flag = b.option(boolean);
        let nested = b.option(reading);
        let list = b.list(num);
        let samples = b.option(list);
        let values = b.list(value);
        let report = b.record(
            "Report",
            &[
                ("id", string),
                ("label", label),
                ("flag", flag),
                ("reading", nested),
                ("samples", samples),
                ("values", values),
            ],
        );
        let source = r#"
            let finish;
            export function run(id: number) {
                __exact_turn_host("local/probe#wait", "{}");
                return new Promise(resolve => { finish = resolve; });
            }
            export function __exactLocalPump() {
                const text = __exact_turn_host("poll", "");
                if (!text) return false;
                const r = JSON.parse(text.slice(3));
                if (r.id !== "a" || r.flag !== null || r.label !== null ||
                    r.samples !== null || r.values[0] !== 1 || r.values[1] !== null)
                    throw Error("wrong report");
                finish(r.reading === null ? -1 : r.reading.value === null ? 0 : r.reading.value);
                return true;
            }
        "#;
        let carrier = open_probe(source, EngineConfig::default(), b, report);
        let shape = Shape::from_plan(&carrier.plan, report).unwrap();
        for (reading, expected) in [
            (r#"{"value":42}"#, 42.),
            (r#"{"value":null}"#, 0.),
            ("null", -1.),
        ] {
            let (mut call, request) = start_pending(&carrier, 1.);
            let json = format!(
                r#"{{"id":"a","label":null,"flag":null,"reading":{reading},"samples":null,"values":[1,null]}}"#
            );
            let value = from_json_text(&json, &shape).unwrap();
            call.complete(request, Ok(value.to_bytes())).unwrap();
            assert_eq!(call.take_reply(), number(expected));
        }
        let reading = Shape::from_plan(&carrier.plan, reading).unwrap();
        assert_eq!(
            from_json_text(r#"{"value":null}"#, &reading).unwrap(),
            Value::record(vec![Value::Option(None)])
        );
        assert_eq!(
            from_json_text("{}", &reading).unwrap_err(),
            "field `value` is missing"
        );
        assert_eq!(
            from_json_text("{}", &shape).unwrap_err(),
            "field `id` is missing"
        );
    }

    /// Every call writes a global, a module `Map` and a class prototype and freezes a module
    /// object, and refuses a realm that already shows any of it.
    const DETERMINISTIC: &str = r#"
        let total = 0;
        for (let i = 0; i < 10000; i++) total += i;
        const seen = new Map();
        const token = {};
        class Box {}
        let finish;
        export function run(id: number) {
            const written = globalThis.tag || seen.size || Box.prototype.tag;
            if (total !== 49995000 || written || Object.isFrozen(token)) throw Error("dirty realm");
            globalThis.tag = id;
            seen.set("id", id);
            Box.prototype.tag = id;
            Object.freeze(token);
            if (id < 0) throw Error("refused");
            __exact_turn_host("local/probe#wait", "{}");
            return new Promise(resolve => { finish = resolve; });
        }
        export function __exactLocalPump() {
            const text = __exact_turn_host("poll", "");
            if (!text) return false;
            if (text.slice(0, 3) !== "1:+" || !Object.isFrozen(token)) throw Error("wrong reply");
            finish(globalThis.tag + seen.get("id") + Box.prototype.tag + Number(text.slice(3)));
            return true;
        }
    "#;

    /// A deterministic module is evaluated and captured by the carrier's first local call
    /// only. Each later call resets a realm of its own from that template: calls pending
    /// together, a call that throws and a call started after the others ended all find the
    /// module as it was captured.
    #[test]
    fn local_calls_share_one_template_and_keep_their_realms_apart() {
        let carrier = open(DETERMINISTIC);
        assert_eq!(kept(&carrier), None);
        let mut pending = Vec::new();
        for id in [1., 2., 3.] {
            let (call, request) = start_pending(&carrier, id);
            let engine = engine_of(&call);
            assert_eq!(
                (
                    engine.template_captures(),
                    engine.template_resets(),
                    engine.fresh_fallbacks(),
                ),
                (u64::from(id == 1.), 1, 0),
                "call {id}"
            );
            assert_eq!(kept(&carrier), Some("template"));
            pending.push((id, call, request));
        }

        // A call that throws after writing its realm leaves the template as it was.
        let mut refused = start(&carrier, -1.);
        let message = failure(&mut refused);
        assert!(message.contains("refused"), "{message}");
        assert!(refused.take_requests().is_empty());

        for (id, mut call, request) in pending.into_iter().rev() {
            assert_eq!(answer(&mut call, request, id * 10.), number(id * 13.));
        }

        let (mut last, request) = start_pending(&carrier, 4.);
        assert_eq!(engine_of(&last).template_captures(), 0);
        assert!(engine_of(&last).last_used_template());
        // A pending call owns its realm: it outlives the carrier and the template it kept.
        drop(carrier);
        assert_eq!(answer(&mut last, request, 40.), number(52.));
    }

    /// A module that calls the host while it loads is never kept as a template. The carrier
    /// keeps that decision, and each call evaluates the module against its own host:
    /// the request made while loading reaches the call that loaded it.
    #[test]
    fn a_module_that_calls_the_host_while_loading_is_evaluated_for_each_call() {
        let carrier = open(
            r#"
            const seen = new Map();
            let finish;
            const first = __exact_turn_host("local/probe#wait", "{}");
            export function run(id: number) {
                if (first !== "1" || globalThis.tag || seen.size) throw Error("dirty realm");
                globalThis.tag = id;
                seen.set("id", id);
                return new Promise(resolve => { finish = resolve; });
            }
            export function __exactLocalPump() {
                const text = __exact_turn_host("poll", "");
                if (!text) return false;
                if (text.slice(0, 3) !== "1:+") throw Error("wrong reply");
                finish(globalThis.tag + seen.get("id") + Number(text.slice(3)));
                return true;
            }
            "#,
        );
        let mut pending = Vec::new();
        for id in [1., 2., 3.] {
            let (call, request) = start_pending(&carrier, id);
            let engine = engine_of(&call);
            assert_eq!(
                (
                    engine.template_captures(),
                    engine.template_resets(),
                    engine.fresh_fallbacks(),
                ),
                (0, 0, 1),
                "call {id}"
            );
            assert_eq!(kept(&carrier), Some("fresh evaluation"));
            pending.push((id, call, request));
        }
        for (id, mut call, request) in pending.into_iter().rev() {
            assert_eq!(answer(&mut call, request, id * 10.), number(id * 12.));
        }
    }

    /// A call whose module fails to load returns what the carrier keeps of the module, so the
    /// next call does not decide again how to evaluate it.
    #[test]
    fn a_call_whose_module_fails_to_load_returns_what_the_carrier_keeps() {
        let carrier = open(
            r#"
            __exact_turn_host("local/probe#missing", "{}");
            export function run(id: number) { return id; }
            "#,
        );
        for _ in 0..2 {
            let message = failure(&mut start(&carrier, 1.));
            assert!(message.contains("undeclared operation"), "{message}");
            assert_eq!(kept(&carrier), Some("fresh evaluation"));
        }
    }

    /// Replacing the carrier's engine drops what local calls kept. A template captured with
    /// unfrozen intrinsics does not serve a call made under a configuration that freezes
    /// them: that call's module loads and runs in a frozen realm.
    #[test]
    fn replacing_the_engine_drops_what_local_calls_kept() {
        let source = r#"
            const loaded = Object.isFrozen(Object.prototype);
            export function run(id: number) {
                return id + (loaded ? 1 : 0) + (Object.isFrozen(Object.prototype) ? 2 : 0);
            }
        "#;
        let unfrozen = EngineConfig {
            freeze_intrinsics: false,
            ..EngineConfig::default()
        };
        let mut carrier = open_with(source, unfrozen);
        assert_eq!(start(&carrier, 0.).take_reply(), number(0.));
        assert_eq!(kept(&carrier), Some("template"));

        *carrier.engine_mut() = IbexEngine::new(EngineConfig::default()).unwrap();
        assert_eq!(start(&carrier, 0.).take_reply(), number(3.));
        assert_eq!(kept(&carrier), Some("template"));
    }
}
