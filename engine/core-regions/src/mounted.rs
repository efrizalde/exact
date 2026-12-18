//! Mounted static sites and their event targets.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_core::{slot::PagedColumn, SlotId};
use exact_core_eval::{Scope, Step, Trap};
use exact_plan::{ActionsId, EventKind, NodesId, Plan, StrId, Value};

/// Action and argument programs keep body-relative instruction positions.
/// Only the boundaries, in plan order, are needed to lend each slice.
#[derive(Default)]
pub struct Bodies {
    steps: Box<[Step]>,
    offsets: Box<[usize]>,
}
impl Bodies {
    pub fn lower(
        bodies: impl ExactSizeIterator<Item = Result<Vec<Step>, String>>,
    ) -> Result<Self, String> {
        if bodies.len() == 0 {
            return Ok(Self::default());
        }
        let mut offsets = Vec::with_capacity(bodies.len() + 1);
        let mut steps = Vec::new();
        offsets.push(0);
        for body in bodies {
            steps.extend(body?);
            offsets.push(steps.len());
        }
        Ok(Self {
            steps: steps.into_boxed_slice(),
            offsets: offsets.into_boxed_slice(),
        })
    }
    pub fn get(&self, id: u32) -> &[Step] {
        let i = id as usize;
        &self.steps[self.offsets[i]..self.offsets[i + 1]]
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
    pub fn new(p: &Plan, lower: fn(&[u8]) -> Result<Vec<Step>, String>) -> Result<Self, String> {
        Ok(Self {
            arguments: Bodies::lower(p.args.iter().map(|a| lower(p.code(a.expr))))?,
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
        #[cfg(all(feature = "app-modules", not(exact_core_no_std)))]
        if p.view_event_name(&handler).is_some() {
            let row = occurrence
                .or_else(|| self.node(target))
                .ok_or(EventError::UnknownTarget(target))?;
            let text = payload
                .as_ref()
                .and_then(Value::as_str)
                .ok_or(EventError::MissingHandler(kind))?;
            return named_event(p, row, text);
        }
        let run = run.ok_or(EventError::Argument(Trap::Malformed { pc: 0 }))?;
        let mut params = handler
            .args
            .iter()
            .map(|id| run(self.arguments.get(id.0), p, scope))
            .collect::<Result<Vec<_>, _>>()
            .map_err(EventError::Argument)?;
        // Only append optional host records when the action takes another argument.
        let takes = p
            .actions
            .get(handler.action.0 as usize)
            .map_or(0, |a| a.params.len);
        if !matches!(
            kind,
            EventKind::Navigate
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
fn named_event(p: &Plan, site: NodesId, text: &str) -> Result<(ActionsId, Vec<Value>), EventError> {
    use exact_js_value::{from_json, PlanShapes};
    let invalid = || EventError::ControlPayload("invalid typed view event".into());
    let event: serde_json::Value = serde_json::from_str(text).map_err(|_| invalid())?;
    let name = event["exact:event"].as_str().ok_or_else(invalid)?;
    let args = event["args"].as_array().ok_or_else(invalid)?;
    let h = p
        .node(site)
        .handlers
        .iter()
        .map(|id| p.handler(id))
        .find(|h| p.view_event_name(h) == Some(name))
        .ok_or(EventError::MissingHandler(EventKind::Message))?;
    let params = p.action(h.action).params;
    if args.len() != params.len as usize {
        return Err(invalid());
    }
    let mut shapes = PlanShapes::new(p);
    let values = params
        .iter()
        .zip(args)
        .map(|(id, json)| {
            let ty = shapes.shape(p.param(id).ty).map_err(|_| invalid())?;
            from_json(json, &ty).map_err(|_| invalid())
        })
        .collect::<Result<_, _>>()?;
    Ok((h.action, values))
}
