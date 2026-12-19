//! The Core half of a differential run (`LLP 1230` Wave 7B-3): boot the plan on
//! `exact-core-plan::Session` (`exact-core-link`), deliver each event, and print
//! what `Contract.Observe.lines` prints for the same configuration
//! (`semantics/Contract/Observe.lean` is the format's definition).

use crate::mirror::Mirror;
use crate::oracle::Oracle;
use crate::script::Event;
use exact_core::SlotId;
use exact_core_data::host_facts::HostFacts;
use exact_core_eval::Trap;
use exact_core_plan::{ActionError, Due, Session, TicketState};
use exact_core_regions::mounted::EventError;
use exact_data_seam::DataSource;
use exact_plan::{ActionsId, DerivesId, EventKind, Plan, SlotsId, TypeKind, TypesId, Value};
use exact_plan_analysis::TIMER_FIRE_LIMIT;
use std::collections::BTreeMap;

/// A number as the observation prints it: its IEEE bits, NaN canonical.
pub fn number(n: f64) -> String {
    let bits = if n.is_nan() {
        0x7ff8_0000_0000_0000
    } else {
        n.to_bits()
    };
    format!("n{bits:016x}")
}

/// A string as the observation quotes it.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u00{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A value as the observation prints it.
pub fn value(v: &Value) -> String {
    match v {
        Value::Number(n) => number(*n),
        Value::Bool(b) => b.to_string(),
        v if v.is_str() => quote(v.as_str().unwrap_or_default()),
        Value::Unit => "()".into(),
        Value::Option(None) => "none".into(),
        Value::Option(Some(inner)) => format!("some({})", value(inner)),
        Value::List(items) => {
            let parts: Vec<String> = items.iter().map(value).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Record(items) => {
            let parts: Vec<String> = items.iter().map(value).collect();
            format!("{{{}}}", parts.join(","))
        }
        _ => "?".into(),
    }
}

/// Error reported by [`CoreRunner`] in the exact Debug spelling `refusal_class` expects.
#[derive(Debug, Clone)]
pub enum ObserveError {
    TimerFireLimit {
        limit: usize,
    },
    UnknownView(u32),
    NoHandler {
        event: &'static str,
    },
    Arity {
        action: String,
        expected: usize,
        actual: usize,
    },
    ArgumentType {
        action: String,
        param: String,
    },
    SlotType {
        slot: String,
    },
    DeriveType {
        derive: String,
    },
    NonFiniteValue {
        name: String,
    },
    NonFiniteClock,
    ClockOutOfRange,
    QueueFull {
        mutation: String,
    },
    HandlerArguments {
        action: String,
        error: String,
    },
    Trap(Trap),
    Router(String),
    Data {
        resource: String,
        error: String,
    },
    Boot(String),
}

/// A stepped delivery result returned by [`CoreRunner::dispatch_at`] and [`CoreRunner::advance_timed`].
#[derive(Debug)]
pub struct Stepped {
    pub receipts: usize,
    pub error: Option<ObserveError>,
    pub needs_apply: bool,
}

#[derive(Clone)]
struct HeldInput {
    slot: SlotId,
    kind: EventKind,
    payload: Option<Value>,
    target_ms: f64,
    action_name: String,
    remaining_fires: usize,
}

/// Runner-free wrapper over `exact_core_plan::Session` for differential testing against Lean.
pub struct CoreRunner {
    plan: Plan,
    session: Session,
    mirror: Mirror,
    oracle: Oracle,
    persisted: BTreeMap<String, Vec<u8>>,
    mutation_requests: u64,
    pending_http: Vec<String>,
    pending_modules: Vec<String>,
    failed_resources: Vec<String>,
    held: Option<HeldInput>,
    trace: Option<Vec<String>>,
}

impl CoreRunner {
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    pub fn data(&self) -> &Oracle {
        &self.oracle
    }

    pub fn now_ms(&self) -> f64 {
        self.session.now()
    }

    pub fn timer_due_ms(&self) -> Option<f64> {
        self.session.due().map(|(at, _)| at)
    }

    pub fn slot(&self, name: &str) -> Option<&Value> {
        self.session.slot_by_name(name)
    }

    pub fn derive(&self, name: &str) -> Option<&Value> {
        self.session.derive_by_name(name)
    }

    pub fn resource(&self, name: &str) -> Option<&Value> {
        self.session.resource_by_name(name)
    }

    pub fn persisted(&self, name: &str) -> Option<Value> {
        let row = self
            .plan
            .slots
            .iter()
            .find(|s| s.persist && self.plan.str(s.name) == name)?;
        let bytes = self.persisted.get(name)?;
        exact_plan_observe::decode(&self.plan, row.ty, bytes)
    }

    pub fn target(&self, test_id: &str) -> Option<SlotId> {
        self.session.target(test_id)
    }

    pub fn site_of(&self, slot: SlotId) -> Option<exact_plan::NodesId> {
        self.session.site_of(slot)
    }

    pub fn mutation_requests(&self) -> u64 {
        self.mutation_requests
    }

    pub fn journal(&self) -> &[String] {
        self.session.journal()
    }

    pub fn act(&mut self, name: &str, params: Vec<Value>) -> Result<(), ObserveError> {
        let id = self
            .plan
            .actions
            .iter()
            .position(|a| self.plan.str(a.name) == name)
            .ok_or_else(|| ObserveError::Boot(format!("unknown action `{name}`")))?;
        let action_id = ActionsId(id as u32);
        self.session
            .action(action_id, &params)
            .map_err(|e| map_action_error(&self.plan, name, e))?;
        self.after_commit()?;
        Ok(())
    }

    pub fn trace_commits<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> (T, Vec<String>) {
        self.trace = Some(Vec::new());
        let out = f(self);
        let ran = self.trace.take().unwrap_or_default();
        (out, ran)
    }

    fn record_trace(&mut self, line: String) {
        if let Some(t) = self.trace.as_mut() {
            t.push(line);
        }
    }

    fn persist_slots(&mut self) {
        for (i, row) in self.plan.slots.iter().enumerate() {
            if !row.persist || row.owner.is_some() {
                continue;
            }
            let Some(v) = self.session.slot(SlotsId(i as u32)) else {
                continue;
            };
            let mut text = String::new();
            exact_plan_observe::encode(v, &mut text);
            if text.len() > exact_plan_observe::PERSIST_LIMIT {
                continue;
            }
            let name = self.plan.str(row.name).to_string();
            self.persisted.insert(name, text.into_bytes());
        }
    }

    fn publish_mirror(&mut self) -> Result<(), ObserveError> {
        if let Some(rev) = self.session.take_revision() {
            let bytes = rev
                .delta
                .encode()
                .map_err(|e| ObserveError::Boot(format!("{e:?}")))?;
            self.mirror.apply(&bytes).map_err(ObserveError::Boot)?;
            self.session
                .acknowledge(rev.epoch)
                .map_err(|e| ObserveError::Boot(format!("{e:?}")))?;
        }
        Ok(())
    }

    fn after_commit(&mut self) -> Result<(), ObserveError> {
        self.persist_slots();
        self.settle_calls()?;
        self.publish_mirror()?;
        Ok(())
    }

    fn settle_calls(&mut self) -> Result<(), ObserveError> {
        for _ in 0..64 {
            let http = self.session.take_http();
            for h in http {
                if !self.pending_http.contains(&h.work.target) {
                    self.pending_http.push(h.work.target);
                }
            }
            let calls = self.session.take_calls();
            if calls.is_empty() {
                return Ok(());
            }
            for issue in calls {
                if !matches!(self.session.work_state(issue.capability), TicketState::Live) {
                    continue;
                }
                if let Some(exact_core_plan::WorkTarget::Mutation { .. }) =
                    self.session.work_target(issue.capability)
                {
                    self.mutation_requests += 1;
                }
                let source = issue.call.source.clone();
                // Native module reads are answered by their substitute JSON or held pending.
                if let Some(module) = self.plan.module_named(&source) {
                    if let Some(val) =
                        substitute_module_answer(&self.plan, module, &self.oracle.grants)
                    {
                        self.session
                            .deliver_answer_unlanded(issue.capability, Ok(val), None)
                            .map_err(|e| map_action_error(&self.plan, &source, e))?;
                    } else if !self.pending_modules.contains(&issue.call.target) {
                        self.pending_modules.push(issue.call.target.clone());
                    }
                    continue;
                }
                let Value::List(args) = Value::from_bytes(&issue.call.args)
                    .map_err(|e| ObserveError::Boot(e.to_string()))?
                else {
                    return Err(ObserveError::Boot("call args not list".into()));
                };
                match self.oracle.query(&source, &args) {
                    Ok(answer) => {
                        self.session
                            .deliver_answer_unlanded(issue.capability, Ok(answer), None)
                            .map_err(|e| map_action_error(&self.plan, &source, e))?;
                    }
                    Err(e) => {
                        if !self.failed_resources.contains(&issue.call.target) {
                            self.failed_resources.push(issue.call.target.clone());
                        }
                        return Err(ObserveError::Data {
                            resource: issue.call.target,
                            error: format!("{e:?}"),
                        });
                    }
                }
            }
        }
        Err(ObserveError::Boot(
            "calls did not settle in 64 rounds".into(),
        ))
    }

    /// Run due work up to `target_ms`, interleaving any held input once due work catches up
    /// or reaches `TIMER_FIRE_LIMIT`.
    pub fn dispatch_at(
        &mut self,
        slot: SlotId,
        kind: EventKind,
        payload: Option<Value>,
        target_ms: f64,
    ) -> Stepped {
        let Some(action_id) = self.session.handler(slot, kind) else {
            return Stepped {
                receipts: 0,
                error: Some(ObserveError::NoHandler { event: kind.name() }),
                needs_apply: false,
            };
        };
        let action_name = self.plan.str(self.plan.action(action_id).name).to_string();
        self.held = Some(HeldInput {
            slot,
            kind,
            payload,
            target_ms,
            action_name,
            remaining_fires: TIMER_FIRE_LIMIT,
        });
        self.run_held_step(target_ms, false)
    }

    /// Advance the clock to `target_ms`, settling any held input and due timers/continuations.
    pub fn advance_timed(&mut self, target_ms: f64) -> Stepped {
        if self.held.is_some() {
            return self.run_held_step(target_ms, false);
        }
        self.advance_due_only(target_ms, true, false)
    }

    /// Run one step of due work / held input at `target_ms`.
    pub fn advance_one_timed(&mut self, target_ms: f64) -> Stepped {
        if self.held.is_some() {
            return self.run_held_step(target_ms, true);
        }
        self.advance_due_only(target_ms, true, true)
    }

    /// Land current-time `then` / `queue` continuations without running elapsed timers.
    pub fn land_then(&mut self) -> Stepped {
        self.advance_due_only(self.session.now(), false, false)
    }

    fn run_held_step(&mut self, target_ms: f64, one: bool) -> Stepped {
        let mut held = self.held.take().expect("held input");
        let cutoff = target_ms.max(held.target_ms);
        let mut receipts = 0usize;
        let mut first_due_error: Option<ObserveError> = None;

        while let Some((at, due)) = self.session.due() {
            if at > cutoff {
                break;
            }
            if one && receipts > 0 {
                self.held = Some(held);
                return Stepped {
                    receipts,
                    error: first_due_error,
                    needs_apply: true,
                };
            }
            if matches!(due, Due::LiveTime) {
                let delta = (at - self.session.now()).max(0.0);
                if delta > 0.0 {
                    let _ = self.session.advance(delta);
                }
                if self.session.run_due().is_ok() {
                    let _ = self.after_commit();
                    receipts += 1;
                }
                continue;
            }
            if held.remaining_fires == 0 {
                // Exhausted due fire allowance before the held input: report TimerFireLimit
                // and still dispatch the held input at cutoff.
                first_due_error = Some(ObserveError::TimerFireLimit {
                    limit: TIMER_FIRE_LIMIT,
                });
                break;
            }
            let delta = (at - self.session.now()).max(0.0);
            if delta > 0.0 {
                if let Err(e) = self.session.advance(delta) {
                    first_due_error.get_or_insert_with(|| map_action_error(&self.plan, "", e));
                    break;
                }
            }
            let (kind_str, item_name) = due_label(&self.plan, due);
            let is_change = matches!(due, Due::Timer(i) if self.plan.timers[i].change);
            let is_then = matches!(due, Due::Then(_) | Due::Completion(..));
            match self.session.run_due() {
                Ok(_) => {
                    receipts += 1;
                    held.remaining_fires -= 1;
                    if let Err(e) = self.after_commit() {
                        first_due_error.get_or_insert(e);
                        break;
                    }
                    if !matches!(due, Due::Poll(_)) {
                        self.record_trace(format!("ran {kind_str} {item_name} ok"));
                    }
                    // Yield after a change timer so the caller observes needs_apply if requested.
                    if is_change && !one && self.session.due().is_some_and(|(t, _)| t <= cutoff) {
                        self.held = Some(held);
                        return Stepped {
                            receipts,
                            error: first_due_error,
                            needs_apply: true,
                        };
                    }
                }
                Err(e) => {
                    let err = map_action_error(&self.plan, &item_name, e);
                    if !matches!(due, Due::Poll(_)) {
                        self.record_trace(format!("ran {kind_str} {item_name} refused"));
                        if matches!(err, ObserveError::HandlerArguments { .. }) {
                            self.record_trace("# arguments refused before the action".into());
                        }
                        self.record_trace(format!("# {err:?}"));
                    }
                    first_due_error.get_or_insert(err);
                    // A refused `then` still leaves subsequent queued work due before the held input.
                    let _ = is_then;
                    // Continue running remaining due work until limit or cutoff.
                }
            }
        }

        // Advance clock to cutoff before dispatching the held input.
        let rem = (cutoff - self.session.now()).max(0.0);
        if rem > 0.0 {
            if let Err(e) = self.session.advance(rem) {
                return Stepped {
                    receipts,
                    error: Some(map_action_error(&self.plan, "", e)),
                    needs_apply: false,
                };
            }
        }

        // Dispatch the held input.
        if !self.session.is_live_slot(held.slot) {
            return Stepped {
                receipts,
                error: Some(ObserveError::UnknownView(held.slot.slot)),
                needs_apply: false,
            };
        }
        let dispatch_res =
            self.session
                .dispatch_at(held.slot, held.kind, held.payload.clone(), None);
        match dispatch_res {
            Ok(_) => {
                receipts += 1;
                if let Err(e) = self.after_commit() {
                    return Stepped {
                        receipts,
                        error: Some(e),
                        needs_apply: false,
                    };
                }
                self.record_trace(format!("ran handler {} ok", held.action_name));
                Stepped {
                    receipts,
                    error: first_due_error,
                    needs_apply: false,
                }
            }
            Err(e) => {
                let err = map_action_error(&self.plan, &held.action_name, e);
                self.record_trace(format!("ran handler {} refused", held.action_name));
                if matches!(err, ObserveError::HandlerArguments { .. }) {
                    self.record_trace("# arguments refused before the action".into());
                }
                self.record_trace(format!("# {err:?}"));
                Stepped {
                    receipts,
                    error: Some(err),
                    needs_apply: false,
                }
            }
        }
    }

    fn advance_due_only(&mut self, target_ms: f64, include_timers: bool, one: bool) -> Stepped {
        if !target_ms.is_finite() {
            return Stepped {
                receipts: 0,
                error: Some(ObserveError::NonFiniteClock),
                needs_apply: false,
            };
        }
        if target_ms > exact_core_plan::MAX_CLOCK {
            return Stepped {
                receipts: 0,
                error: Some(ObserveError::ClockOutOfRange),
                needs_apply: false,
            };
        }
        let mut receipts = 0usize;
        let mut fires = 0usize;
        while let Some((at, due)) = self.session.due() {
            if at > target_ms {
                break;
            }
            if !include_timers && !due.is_mutation() {
                break;
            }
            if one && receipts > 0 {
                return Stepped {
                    receipts,
                    error: None,
                    needs_apply: true,
                };
            }
            if matches!(due, Due::LiveTime) {
                let delta = (at - self.session.now()).max(0.0);
                if delta > 0.0 {
                    let _ = self.session.advance(delta);
                }
                if self.session.run_due().is_ok() {
                    let _ = self.after_commit();
                    receipts += 1;
                }
                continue;
            }
            if fires >= TIMER_FIRE_LIMIT {
                return Stepped {
                    receipts,
                    error: Some(ObserveError::TimerFireLimit {
                        limit: TIMER_FIRE_LIMIT,
                    }),
                    needs_apply: false,
                };
            }
            let delta = (at - self.session.now()).max(0.0);
            if delta > 0.0 {
                if let Err(e) = self.session.advance(delta) {
                    return Stepped {
                        receipts,
                        error: Some(map_action_error(&self.plan, "", e)),
                        needs_apply: false,
                    };
                }
            }
            let is_change = matches!(due, Due::Timer(i) if self.plan.timers[i].change);
            let (kind_str, item_name) = due_label(&self.plan, due);
            match self.session.run_due() {
                Ok(_) => {
                    receipts += 1;
                    fires += 1;
                    if let Err(e) = self.after_commit() {
                        return Stepped {
                            receipts,
                            error: Some(e),
                            needs_apply: false,
                        };
                    }
                    if !matches!(due, Due::Poll(_)) {
                        self.record_trace(format!("ran {kind_str} {item_name} ok"));
                    }
                    if is_change {
                        return Stepped {
                            receipts,
                            error: None,
                            needs_apply: true,
                        };
                    }
                }
                Err(e) => {
                    let err = map_action_error(&self.plan, &item_name, e);
                    if !matches!(due, Due::Poll(_)) {
                        self.record_trace(format!("ran {kind_str} {item_name} refused"));
                        if matches!(err, ObserveError::HandlerArguments { .. }) {
                            self.record_trace("# arguments refused before the action".into());
                        }
                        self.record_trace(format!("# {err:?}"));
                    }
                    return Stepped {
                        receipts,
                        error: Some(err),
                        needs_apply: false,
                    };
                }
            }
        }
        let rem = (target_ms - self.session.now()).max(0.0);
        if rem > 0.0 {
            if let Err(e) = self.session.advance(rem) {
                return Stepped {
                    receipts,
                    error: Some(map_action_error(&self.plan, "", e)),
                    needs_apply: false,
                };
            }
        }
        Stepped {
            receipts,
            error: None,
            needs_apply: false,
        }
    }
}

fn due_label(plan: &Plan, due: Due) -> (&'static str, String) {
    match due {
        Due::Then(i) => (
            "then",
            plan.mutations[i]
                .then
                .map(|a| plan.str(plan.action(a).name).to_string())
                .unwrap_or_default(),
        ),
        Due::Completion(_, action) => {
            ("completion", plan.str(plan.action(action).name).to_string())
        }
        Due::Queue(i) => ("queue", plan.str(plan.mutations[i].name).to_string()),
        Due::Timer(i) => (
            "task",
            plan.str(plan.action(plan.timers[i].action).name)
                .to_string(),
        ),
        Due::Poll(i) => ("poll", plan.str(plan.resources[i].name).to_string()),
        Due::LiveTime => ("live_time", String::new()),
    }
}

fn map_boot_error(plan: &Plan, msg: String) -> ObserveError {
    if let Some(rest) = msg.strip_prefix("derive ") {
        if let Some((name, _)) = rest.split_once(" violates its declared type") {
            return ObserveError::DeriveType {
                derive: name.to_string(),
            };
        }
    }
    if let Some(rest) = msg.strip_prefix("slot ") {
        if let Some((idx_s, _)) = rest.split_once(" initializer violates its declared type") {
            let name = idx_s
                .parse::<usize>()
                .ok()
                .and_then(|i| plan.slots.get(i))
                .map(|s| plan.str(s.name).to_string())
                .unwrap_or_else(|| idx_s.to_string());
            return ObserveError::SlotType { slot: name };
        }
    }
    if msg.contains("holds a number that is not finite")
        || msg.contains("initialized with a number that is not finite")
    {
        let name = msg.split('`').nth(1).unwrap_or("value").to_string();
        return ObserveError::NonFiniteValue { name };
    }
    ObserveError::Boot(msg)
}

fn map_action_error(plan: &Plan, action_name: &str, err: ActionError) -> ObserveError {
    match err {
        ActionError::Arity {
            action,
            expected,
            actual,
        } => ObserveError::Arity {
            action,
            expected,
            actual,
        },
        ActionError::ArgumentType { action, param } => ObserveError::ArgumentType { action, param },
        ActionError::SlotType { slot } => ObserveError::SlotType { slot },
        ActionError::NonFiniteValue { name } | ActionError::NonFiniteDerive { name } => {
            ObserveError::NonFiniteValue { name }
        }
        ActionError::NonFiniteClock => ObserveError::NonFiniteClock,
        ActionError::ClockOutOfRange => ObserveError::ClockOutOfRange,
        ActionError::RouterRefused | ActionError::MissingRouter => {
            ObserveError::Router("router refused".into())
        }
        ActionError::Event(EventError::UnknownTarget(s)) => ObserveError::UnknownView(s.slot),
        ActionError::Event(EventError::MissingHandler(k)) => {
            ObserveError::NoHandler { event: k.name() }
        }
        ActionError::Event(EventError::Argument(trap)) => ObserveError::HandlerArguments {
            action: action_name.to_string(),
            error: format!("Trap({trap:?})"),
        },
        ActionError::Event(EventError::ControlPayload(msg)) => ObserveError::Boot(msg),
        ActionError::Trap(trap) => ObserveError::Trap(trap),
        ActionError::Core(exact_core::CoreVerdict::Refused(exact_core::RefusalCause::Fault(
            exact_core::CoreFault::BudgetExceeded,
        ))) => ObserveError::QueueFull {
            mutation: plan
                .mutations
                .first()
                .map(|m| plan.str(m.name).to_string())
                .unwrap_or_default(),
        },
        other => ObserveError::Boot(format!("{other:?}")),
    }
}

fn decode_json_value(plan: &Plan, ty: TypesId, v: &serde_json::Value) -> Option<Value> {
    let row = plan.type_(ty);
    match row.kind {
        TypeKind::Number => v.as_f64().filter(|n| n.is_finite()).map(Value::Number),
        TypeKind::Bool => v.as_bool().map(Value::Bool),
        TypeKind::String => {
            let val = Value::str(v.as_str()?);
            val.conforms(plan, ty).then_some(val)
        }
        TypeKind::Unit if v.is_null() => Some(Value::Unit),
        TypeKind::Option if v.is_null() => Some(Value::NONE),
        TypeKind::Option => Some(Value::some(decode_json_value(plan, row.elem?, v)?)),
        TypeKind::List => {
            let arr = v.as_array()?;
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                out.push(decode_json_value(plan, row.elem?, item)?);
            }
            Some(Value::list(out))
        }
        TypeKind::Record => {
            let obj = v.as_object()?;
            let mut out = Vec::with_capacity(row.fields.len as usize);
            for fid in row.fields.iter() {
                let f = plan.field(fid);
                let val = obj.get(plan.str(f.name))?;
                out.push(decode_json_value(plan, f.ty, val)?);
            }
            Some(Value::record(out))
        }
        _ => None,
    }
}

fn substitute_module_answer(
    plan: &Plan,
    module: &exact_plan::ModulesRow,
    _grants: &str,
) -> Option<Value> {
    let sub: serde_json::Value = serde_json::from_str(plan.str(module.substitute)).ok()?;
    // Modules that gate on a permission prompt wait until granted.
    if plan.str(module.request) == "when-prompt" {
        return None;
    }
    let default = sub.get("default")?;
    if default.get("error").is_some() {
        return None;
    }
    let ty = plan.sources[module.source.0 as usize].ty;
    decode_json_value(plan, ty, default)
}

/// Boot `plan` against `oracle`, on the device store the oracle holds.
pub(crate) fn boot(plan: Plan, oracle: Oracle) -> Result<CoreRunner, ObserveError> {
    let launch = oracle.launch.clone();
    let mut facts = HostFacts::default();
    if let Some(t) = &launch.time {
        facts.epoch_at_zero = t.epoch_at_zero;
        facts.utc_offset = t.utc_offset;
    }
    if let Some(p) = &launch.place {
        if !p.locale.is_empty() {
            facts.locale = p.locale.clone();
            facts.resolved_locale = p.locale.clone();
        }
        if !p.format_locale.is_empty() {
            facts.format_locale = p.format_locale.clone();
        }
        if !p.time_zone.is_empty() {
            facts.time_zone = p.time_zone.clone();
        }
        facts.seed = p.seed;
    }
    let now_ms = launch.clock.unwrap_or(0.0);
    let mut session = exact_core_link::boot_at_with_facts(
        plan.clone(),
        1,
        Default::default(),
        "/",
        now_ms,
        exact_core_plan::StyleColumn::Web,
        Some(facts),
    )
    .map_err(|e| map_boot_error(&plan, e))?;

    // Hydrate persisted slots from the oracle's launch snapshot.
    let mut persisted = BTreeMap::new();
    let mut overrides = Vec::new();
    for (key, bytes) in oracle.snapshot() {
        if let Some(slot_name) = key.strip_prefix(exact_data_seam::Store::STATE) {
            persisted.insert(slot_name.to_string(), bytes.clone());
            if let Some((i, row)) = plan
                .slots
                .iter()
                .enumerate()
                .find(|(_, s)| s.persist && s.owner.is_none() && plan.str(s.name) == slot_name)
            {
                if bytes.len() <= exact_plan_observe::PERSIST_LIMIT {
                    if let Some(val) = exact_plan_observe::decode(&plan, row.ty, &bytes) {
                        if val.conforms(&plan, row.ty) {
                            overrides.push((SlotsId(i as u32), val));
                        }
                    }
                }
            }
        }
    }
    if !overrides.is_empty() {
        session
            .write_slots(overrides, Vec::new())
            .map_err(|e| map_action_error(&plan, "persist", e))?;
    }

    let mut runner = CoreRunner {
        plan,
        session,
        mirror: Mirror::default(),
        oracle,
        persisted,
        mutation_requests: 0,
        pending_http: Vec::new(),
        pending_modules: Vec::new(),
        failed_resources: Vec::new(),
        held: None,
        trace: None,
    };
    runner.after_commit()?;
    Ok(runner)
}

/// The state, commands and view lines of one configuration.
pub(crate) fn state(r: &mut CoreRunner, plan: &Plan, out: &mut Vec<String>) {
    for (i, row) in plan.slots.iter().enumerate() {
        let id = SlotsId(i as u32);
        if row.owner.is_some() || plan.locale == Some(id) || plan.format == Some(id) {
            continue;
        }
        let name = plan.str(row.name);
        if let Some(v) = r.session.slot(id) {
            out.push(format!("slot {name} {}", value(v)));
        }
    }
    // What the store keeps for each persisted state (LLP 1116 D5).
    for row in plan.slots.iter().filter(|s| s.persist) {
        let name = plan.str(row.name);
        let kept = r.persisted(name).map_or("-".to_string(), |v| value(&v));
        out.push(format!("store {name} {kept}"));
    }
    for (i, d) in plan.derives.iter().enumerate() {
        if d.owner.is_some() || d.unsettled {
            continue;
        }
        let name = plan.str(d.name);
        if let Some(v) = r.session.derive(DerivesId(i as u32)) {
            out.push(format!("derive {name} {}", value(v)));
        }
    }
    for (i, res) in plan.resources.iter().enumerate() {
        let name = plan.str(res.name);
        if let Some(v) = r.session.resource_value(i) {
            out.push(format!("resource {name} {}", value(v)));
        }
    }
    // Each queue's waiting sends (LLP 1092 D12), in declaration order.
    for (i, m) in plan.mutations.iter().enumerate() {
        if m.mode == exact_plan::MutationMode::Queue {
            let name = plan.str(m.name);
            out.push(format!("queued {name} {}", r.session.queued(i)));
        }
    }
    for (name, args) in r
        .session
        .drain_commands()
        .into_iter()
        .filter(|(n, _)| n != "scrollToFragment")
    {
        let args_str: String = args.iter().map(|a| format!(" {}", value(a))).collect();
        out.push(format!("command {name}{args_str}"));
    }
    for (id, text) in r.mirror.preorder() {
        let Some(test_id) = r.mirror.test_id(id) else {
            continue;
        };
        let is_live_time = r
            .session
            .site_of(id)
            .is_some_and(|node| is_live_time_node(plan, node));
        let shows = r.session.role(id).is_some_and(|(s, _)| s) && !is_live_time;
        let rendered = if shows { quote(text) } else { "-".into() };
        out.push(format!("view {} {rendered}", quote(test_id)));
    }
}

fn is_live_time_node(plan: &Plan, node: exact_plan::NodesId) -> bool {
    let row = plan.node(node);
    let mut is_time = false;
    let mut has_dt = false;
    for bid in row.bindings.iter() {
        let b = plan.binding(bid);
        if b.kind == exact_plan::BindingKind::Prop {
            if b.id == exact_schema::PropId::Datetime as u16 {
                has_dt = true;
            }
            if b.id == exact_schema::PropId::SemanticTag as u16 {
                if let Ok(steps) = exact_core_eval::lower(plan.code(b.expr)) {
                    if steps.len() == 2 {
                        let code = plan.code(b.expr);
                        if code.len() >= 5 && code[0] == exact_plan::Opcode::Str as u8 {
                            let id = u32::from_le_bytes(code[1..5].try_into().unwrap());
                            if plan.str(exact_plan::StrId(id)) == "time" {
                                is_time = true;
                            }
                        }
                    }
                }
            }
        }
    }
    is_time && has_dt
}

/// Boot `plan` against `oracle`, deliver `events`, and return the
/// observation lines and the source (with its transcript).
pub fn run(plan: Plan, oracle: Oracle, events: &[Event]) -> (Vec<String>, Option<Oracle>) {
    let (mut driver, mut out) = Driver::new(plan, oracle);
    for event in events {
        out.extend(driver.step(event));
    }
    (out, Some(driver.oracle))
}

/// A booted Core session. Each delivery returns exactly one block of [`run`]'s observation.
pub struct Driver {
    plan: Plan,
    runner: Option<CoreRunner>,
    oracle: Oracle,
}

/// A rendered test target and the actions its input handlers name.
#[derive(Clone, Debug)]
pub struct Control {
    pub id: String,
    pub press: Option<String>,
    pub input: Option<String>,
}

impl Driver {
    /// Boot once, retaining the oracle even when boot refuses.
    pub fn new(plan: Plan, oracle: Oracle) -> (Self, Vec<String>) {
        let kept = oracle.handle();
        let mut out = vec!["== boot".into()];
        let runner = match boot(plan.clone(), oracle) {
            Err(e) => {
                out.extend(["outcome refused".into(), format!("# {e:?}")]);
                None
            }
            Ok(mut r) => {
                out.push("outcome ok".into());
                trapped(&r, 0, &mut out);
                for (i, res) in plan.resources.iter().enumerate() {
                    if answers_itself(&plan, res) {
                        let name = plan.str(res.name);
                        let unanswered = r.pending_modules.iter().any(|n| n == name)
                            || r.failed_resources.iter().any(|n| n == name)
                            || r.pending_http.iter().any(|n| n == name);
                        if !unanswered {
                            if let Some(v) = r.session.resource_value(i).cloned() {
                                r.data()
                                    .facts
                                    .borrow_mut()
                                    .push((name.to_string(), res.ty, v));
                            }
                        }
                    }
                }
                state(&mut r, &plan, &mut out);
                Some(r)
            }
        };
        (
            Self {
                plan,
                runner,
                oracle: kept,
            },
            out,
        )
    }

    /// Whether another event can be delivered.
    pub fn live(&self) -> bool {
        self.runner.is_some()
    }

    /// Deliver one event; a refused boot returns no further blocks.
    pub fn step(&mut self, event: &Event) -> Vec<String> {
        if !self.live() {
            return Vec::new();
        }
        let r = self.runner.as_mut().expect("live runner");
        let mut before = Vec::new();
        state(r, &self.plan, &mut before);
        let mut out = vec![format!("== {}", event.label())];
        let journaled = r.journal().len();
        let ((result, receipts), ran) = r.trace_commits(|r| apply(r, event));
        let traced = ran
            .iter()
            .filter(|l| l.starts_with("ran ") && l.ends_with(" ok"))
            .count();
        let interrupted = match result {
            Ok(()) => {
                out.push("outcome ok".into());
                false
            }
            Err(DeliveryError::Runner(e)) => {
                out.extend(["outcome refused".into(), format!("# {e:?}")]);
                false
            }
            Err(DeliveryError::HeldInputLimit) => {
                out.extend([
                    "outcome interrupted".into(),
                    format!(
                        "# input still held after {TIMER_FIRE_LIMIT} resumptions; inspect the due tasks and continuations"
                    ),
                ]);
                true
            }
        };
        out.extend(ran);
        trapped(r, journaled, &mut out);
        let mut after = Vec::new();
        state(r, &self.plan, &mut after);
        let moved_without_trace = traced == 0 && before != after;
        if (receipts > traced || moved_without_trace) && !out.iter().any(|l| l == OMITTED_COMMIT) {
            out.push(OMITTED_COMMIT.into());
        }
        if moved_without_trace && !out.iter().any(|l| l == "untraced configuration moved") {
            out.push("untraced configuration moved".into());
        }
        out.extend(module_moved(r, &self.plan));
        out.extend(after);
        if interrupted {
            self.runner = None;
        }
        out
    }

    pub(crate) fn mutation_requests(&self) -> u64 {
        self.runner
            .as_ref()
            .map_or(0, CoreRunner::mutation_requests)
    }

    pub(crate) fn soon(&self) -> Option<f64> {
        let r = self.runner.as_ref().filter(|_| self.live())?;
        let now = r.now_ms();
        r.session
            .armed_timers()
            .into_iter()
            .map(|(_, at)| at)
            .filter(|at| at.is_finite() && now < *at && *at <= now + 1.0)
            .reduce(f64::max)
            .map(|at| at - now)
    }

    /// Controls among the same live elements whose `view` lines the observation prints.
    pub fn controls(&self) -> Vec<Control> {
        let Some(r) = self.runner.as_ref().filter(|_| self.live()) else {
            return Vec::new();
        };
        let mut seen = std::collections::BTreeSet::new();
        r.mirror
            .preorder()
            .into_iter()
            .filter_map(|(slot, _)| {
                let id = r.mirror.test_id(slot)?.to_string();
                if !seen.insert(id.clone()) {
                    return None;
                }
                let node = r.session.site_of(slot)?;
                let action = |kind| {
                    self.plan
                        .node(node)
                        .handlers
                        .iter()
                        .map(|h| self.plan.handler(h))
                        .find(|h| h.event == kind)
                        .map(|h| self.plan.str(self.plan.action(h.action).name).to_string())
                };
                Some(Control {
                    id,
                    press: action(EventKind::Press),
                    input: action(EventKind::Input).or_else(|| action(EventKind::Change)),
                })
            })
            .collect()
    }
}

fn trapped(r: &CoreRunner, from: usize, out: &mut Vec<String>) {
    for line in r
        .journal()
        .iter()
        .skip(from)
        .filter(|l| l.contains(" trapped Trap("))
    {
        out.push(format!("# {line}"));
    }
}

/// The plan node of the first element with `test_id` after `events`, by
/// the same boot and delivery as [`run`].
pub fn site(plan: Plan, oracle: Oracle, events: &[Event], test_id: &str) -> Option<usize> {
    let mut r = boot(plan, oracle).ok()?;
    for e in events {
        if matches!(apply(&mut r, e).0, Err(DeliveryError::HeldInputLimit)) {
            return None;
        }
    }
    let slot = r.target(test_id)?;
    r.site_of(slot).map(|node| node.0 as usize)
}

#[derive(Debug)]
pub(crate) enum DeliveryError {
    Runner(ObserveError),
    HeldInputLimit,
}

fn deliver(
    r: &mut CoreRunner,
    slot: SlotId,
    kind: EventKind,
    payload: Option<Value>,
) -> (Result<(), DeliveryError>, usize) {
    if r.session.handler(slot, kind).is_none() {
        return (
            Err(DeliveryError::Runner(ObserveError::NoHandler {
                event: kind.name(),
            })),
            0,
        );
    }
    let now = r.now_ms();
    let mut step = r.dispatch_at(slot, kind, payload, now);
    let mut receipts = step.receipts;
    let mut refusal = step.error;
    for _ in 0..=TIMER_FIRE_LIMIT {
        if !step.needs_apply {
            return (
                refusal.map_or(Ok(()), |e| Err(DeliveryError::Runner(e))),
                receipts,
            );
        }
        step = r.advance_one_timed(now);
        receipts += step.receipts;
        if step.error.is_some() {
            refusal = step.error;
        }
    }
    (Err(DeliveryError::HeldInputLimit), receipts)
}

fn answers_itself(plan: &Plan, res: &exact_plan::ResourcesRow) -> bool {
    let source = plan.str(res.source);
    (exact_plan::runner_owned_source(source) && !matches!(source, "exactTransport" | "exactMIDI"))
        || (plan.module_named(source).is_some() && res.each.len == 0)
}

/// The start of the note a step carries when a module's read holds other
/// than at boot.
pub const MODULE_MOVED: &str = "# outside: a module's answer moved";

fn module_moved(r: &mut CoreRunner, plan: &Plan) -> Vec<String> {
    let facts = r.data().facts.clone();
    let facts = facts.borrow();
    facts
        .iter()
        .filter(|(name, _, _)| {
            plan.resources.iter().any(|res| {
                plan.str(res.name) == name && plan.module_named(plan.str(res.source)).is_some()
            })
        })
        .filter(|(name, _, boot)| r.resource(name).map(value) != Some(value(boot)))
        .map(|(name, _, _)| {
            format!("{MODULE_MOVED}: resource {name} no longer holds its boot answer")
        })
        .collect()
}

/// Commit kinds for which the semantics has no branch (LLP 1151 D3).
pub const OMITTED_KINDS: &[&str] = &[
    "a transport's or MIDI port's answer",
    "a re-ask",
    "a wake's delivery and expiry",
    "a drop deadline",
    "a transport-end action",
    "the advance tail's presence",
    "polls",
    "live times",
    "text-axis frames",
];

/// A receipt with no modeled commit. Property checks must exclude this step from `after`.
pub const OMITTED_COMMIT: &str = "# a commit the semantics has no branch for";

pub(crate) fn apply(r: &mut CoreRunner, e: &Event) -> (Result<(), DeliveryError>, usize) {
    match e {
        Event::Tap(t) | Event::Type(t, _) => match r.target(t) {
            Some(slot) => match e {
                Event::Type(_, s) if r.session.handler(slot, EventKind::Input).is_some() => {
                    deliver(r, slot, EventKind::Input, Some(Value::str(s)))
                }
                Event::Type(_, s) => deliver(r, slot, EventKind::Change, Some(Value::str(s))),
                _ => deliver(r, slot, EventKind::Press, None),
            },
            None => (Err(DeliveryError::Runner(ObserveError::UnknownView(0))), 0),
        },
        Event::Clock(ms) | Event::TestClock(ms) => {
            let a = r.advance_timed(r.now_ms() + ms);
            (
                a.error.map_or(Ok(()), |e| Err(DeliveryError::Runner(e))),
                a.receipts,
            )
        }
        Event::Land | Event::InputLand => {
            let a = r.land_then();
            (
                a.error.map_or(Ok(()), |e| Err(DeliveryError::Runner(e))),
                a.receipts,
            )
        }
    }
}
