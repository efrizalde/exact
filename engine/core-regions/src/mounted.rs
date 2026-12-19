//! Mounted static sites and their event targets.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::rc::Rc;
use core::cell::RefCell;
use exact_core::{slot::PagedColumn, SlotId};
use exact_core_eval::{Scope, Step, Trap};
use exact_plan::{ActionsId, ArgsRange, Code, EventKind, NodesId, Plan, StrId, Value};

const BODY_CACHE_LIMIT: usize = 1024;
type Lower = fn(&[u8]) -> Result<Vec<Step>, String>;

#[derive(Default)]
pub struct Bodies {
    lower: Option<Lower>,
    cache: RefCell<(
        BTreeMap<(u32, u32), Rc<[Step]>>,
        BTreeMap<u64, (u32, u32)>,
        VecDeque<(u32, u32, u64)>,
    )>,
}

impl Bodies {
    pub fn new(lower: Lower) -> Self {
        Self {
            lower: Some(lower),
            cache: RefCell::default(),
        }
    }

    pub fn resolve(&self, plan: &Plan, code: Code) -> Result<Rc<[Step]>, String> {
        let key = (code.offset, code.len);
        if let Some(steps) = self.cache.borrow().0.get(&key) {
            return Ok(steps.clone());
        }
        let bytes = plan.code_at(code);
        let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        let shared = {
            let cache = self.cache.borrow();
            cache
                .1
                .get(&hash)
                .copied()
                .filter(|&(o, l)| {
                    l == code.len && plan.code_at(Code { offset: o, len: l }) == bytes
                })
                .and_then(|span| cache.0.get(&span).cloned())
        };
        let steps = match shared {
            Some(steps) => steps,
            None => Rc::from((self.lower.ok_or("missing body lowerer")?)(&bytes)?),
        };
        let mut cache = self.cache.borrow_mut();
        if let Some(existing) = cache.0.get(&key) {
            return Ok(existing.clone());
        }
        if cache.2.len() >= BODY_CACHE_LIMIT {
            if let Some((o, l, h)) = cache.2.pop_front() {
                cache.0.remove(&(o, l));
                if cache.1.get(&h) == Some(&(o, l)) {
                    cache.1.remove(&h);
                }
            }
        }
        cache.0.insert(key, steps.clone());
        cache.1.entry(hash).or_insert(key);
        cache.2.push_back((code.offset, code.len, hash));
        Ok(steps)
    }
}

#[derive(Default)]
pub struct Sites {
    pub names: exact_core::scene_names::Names,
    nodes: PagedColumn<(NodesId, Option<StrId>)>,
    arguments: Bodies,
}

#[derive(Debug, PartialEq)]
pub enum EventError {
    UnknownTarget(SlotId),
    MissingHandler(EventKind),
    ControlPayload(String),
    Argument(Trap),
}

impl Sites {
    pub fn new(_p: &Plan, lower: fn(&[u8]) -> Result<Vec<Step>, String>) -> Result<Self, String> {
        Ok(Self {
            arguments: Bodies::new(lower),
            ..Self::default()
        })
    }
    pub fn mount(
        &mut self,
        plan: &Plan,
        id: SlotId,
        row: NodesId,
        control: Option<StrId>,
    ) -> Result<(), exact_core::CoreFault> {
        self.names.show(id, false)?;
        let control = control.filter(|id| {
            "checkbox radio file date time datetime-local"
                .split_ascii_whitespace()
                .any(|t| plan.str(*id).eq_ignore_ascii_case(t))
        });
        self.nodes.insert(id, (row, control))
    }

    pub fn node(&self, id: SlotId) -> Option<NodesId> {
        self.nodes.get(id).map(|(row, _)| *row)
    }
    pub fn handler(
        &self,
        p: &Plan,
        target: SlotId,
        occurrence: Option<NodesId>,
        kind: EventKind,
    ) -> Result<exact_plan::HandlersRow, EventError> {
        let row = occurrence
            .or_else(|| self.node(target))
            .ok_or(EventError::UnknownTarget(target))?;
        // A virtual list inserts layout wrappers between a link and its
        // navigation handler. These slots have no declaration in the plan.
        p.nodes
            .get(row.0 as usize)
            .ok_or(EventError::UnknownTarget(target))?
            .handlers
            .iter()
            .map(|id| p.handler(id))
            .find(|h| h.event == kind)
            .cloned()
            .ok_or(EventError::MissingHandler(kind))
    }
    pub fn invocation(
        &self,
        p: &Plan,
        target: SlotId,
        occurrence: Option<NodesId>,
        kind: EventKind,
        payload: Option<Value>,
        scope: &mut dyn Scope,
        run: Option<fn(&[Step], &Plan, &mut dyn Scope) -> Result<Value, Trap>>,
    ) -> Result<(ActionsId, Vec<Value>), EventError> {
        let handler = self.handler(p, target, occurrence, kind)?;
        if let Some(control) = self
            .nodes
            .get(target)
            .and_then(|n| n.1)
            .filter(|_| payload.is_some())
        {
            return Err(EventError::ControlPayload(p.str(control).into()));
        }
        let mut evaluate = |bound: ArgsRange| {
            let run = run.ok_or(EventError::Argument(Trap::Malformed { pc: 0 }))?;
            bound
                .iter()
                .map(|id| {
                    let steps = self
                        .arguments
                        .resolve(p, p.arg(id).expr)
                        .map_err(|_| Trap::Malformed { pc: 0 })?;
                    run(&steps, p, scope)
                })
                .collect::<Result<Vec<_>, _>>()
                .map_err(EventError::Argument)
        };
        #[cfg(all(feature = "app-modules", not(exact_core_no_std)))]
        if p.view_event_name(&handler).is_some() {
            let row = occurrence
                .or_else(|| self.node(target))
                .ok_or(EventError::UnknownTarget(target))?;
            let text = payload
                .as_ref()
                .and_then(Value::as_str)
                .ok_or(EventError::MissingHandler(kind))?;
            return named_event(p, row, text, evaluate);
        }
        let mut params = evaluate(handler.args)?;
        // Only append optional host records when the action takes another argument.
        let takes = p
            .actions
            .get(handler.action.0 as usize)
            .map_or(0, |a| a.params.len);
        if !matches!(
            kind,
            EventKind::Navigate
                | EventKind::Toggle
                | EventKind::Keyboardgeometrychange
                | EventKind::Dragenter
                | EventKind::Dragover
                | EventKind::Dragleave
                | EventKind::Drop
        ) || params.len() < takes as usize
        {
            params.extend(payload);
        }
        Ok((handler.action, params))
    }
}

/// Decode only the handler declared on this mount. The marker occupies an
/// argument row in the plan but is never a parameter of the authored action.
#[cfg(all(feature = "app-modules", not(exact_core_no_std)))]
fn named_event(
    p: &Plan,
    site: NodesId,
    text: &str,
    evaluate: impl FnOnce(ArgsRange) -> Result<Vec<Value>, EventError>,
) -> Result<(ActionsId, Vec<Value>), EventError> {
    use exact_js_value::{from_json, PlanShapes};
    let invalid = || EventError::ControlPayload("invalid typed view event".into());
    let event: serde_json::Value = serde_json::from_str(text).map_err(|_| invalid())?;
    let name = event["exact:event"].as_str().ok_or_else(invalid)?;
    let args = event["args"].as_array().ok_or_else(invalid)?;
    let (action, bound) = p
        .node(site)
        .handlers
        .iter()
        .find_map(|id| {
            let h = p.handler(id);
            let (event, bound) = p.view_event(h)?;
            (event == name).then_some((h.action, bound))
        })
        .ok_or(EventError::MissingHandler(EventKind::Message))?;
    let params = p.action(action).params;
    if params.len as usize != bound.len as usize + args.len() {
        return Err(invalid());
    }
    let mut values = evaluate(bound)?;
    let mut shapes = PlanShapes::new(p);
    for (id, json) in params.iter().skip(bound.len as usize).zip(args) {
        let ty = shapes.shape(p.param(id).ty).map_err(|_| invalid())?;
        values.push(from_json(json, &ty).map_err(|_| invalid())?);
    }
    Ok((action, values))
}

#[cfg(test)]
#[path = "mounted_tests.rs"]
mod tests;
