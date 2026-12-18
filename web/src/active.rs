//! Only live bindings and admitted action bodies enter the activation closure.
#[path = "events.rs"]
pub(crate) mod events;
use crate::lowering::{lower, parameters, Expr, Stage};
use crate::plan::Plan;
use crate::projection::props::{disposition, Disposition};
use exact_kernel_style::{NodeType, PropId};
use exact_plan::{
    bytecode::Instruction, BindingKind, Code, EventKind, HandlersId, NodesId, Opcode, Operand,
    TypeKind, TypesId,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

type Writes = Vec<(u32, Expr)>;

struct Handler {
    event: EventKind,
    writes: Writes,
    checks: Vec<Rc<Expr>>,
    argument: Option<Argument>,
    staging: Vec<Stage>,
    temporaries: bool,
    derives: Vec<usize>,
}

struct Argument {
    value: Expr,
    staging: Vec<Stage>,
    name: Option<String>,
}

struct DeriveGuard {
    id: usize,
    value: Expr,
    staging: Vec<Stage>,
    reads: BTreeSet<u32>,
    numeric: bool,
}

impl Handler {
    fn dependencies(&self, guards: &[DeriveGuard], slots: &mut BTreeSet<u32>) {
        for (id, expr) in &self.writes {
            slots.insert(*id);
            expr.slots(slots);
        }
        if let Some(argument) = &self.argument {
            argument.value.slots(slots);
            for stage in &argument.staging {
                stage.dependencies(slots);
            }
        }
        for stage in &self.staging {
            stage.dependencies(slots);
        }
        for check in &self.checks {
            check.slots(slots);
        }
        for id in &self.derives {
            slots.extend(&guards[*id].reads);
        }
    }

    fn input(&self) -> bool {
        self.event == EventKind::Input
    }
}

#[derive(Default)]
pub(crate) struct Active {
    bindings: BTreeMap<(u32, PropId), Expr>,
    handlers: BTreeMap<(u32, u32), Handler>,
    slots: BTreeMap<u32, Expr>,
    empty_text: BTreeSet<u32>,
    derive_guards: Option<Vec<DeriveGuard>>,
    guards_by_slot: BTreeMap<u32, Vec<usize>>,
    /// Managed text inputs, each with its literal starting value when it has one.
    controls: BTreeMap<u32, Option<String>>,
}

/// Whether the small script can carry every turn of a plan whose text inputs the control writer owns.
pub(crate) fn admits_text_plan(plan: &Plan) -> bool {
    let form = form(plan);
    if !(form || plan.regions.is_empty())
        || !plan.timers.is_empty()
        || !plan.resources.is_empty()
        || plan.router.is_some()
        || !plan.fetches.is_empty()
        || !plan.mutations.is_empty()
    {
        return false;
    }
    let mut probe = Active::default();
    let mut census = crate::census::Census::default();
    for (site, node) in plan.nodes.iter().enumerate() {
        if node.node_type == NodeType::TextInput as u8 {
            if crate::projection::props::has_prop(plan, site, PropId::Editable) {
                return false;
            }
            if node.handlers.iter().any(|id| {
                let event = plan.handler(id).event;
                !(matches!(event, EventKind::Input | EventKind::Change)
                    || form && event == EventKind::Submit)
            }) {
                return false;
            }
        }
        probe.node(plan, NodesId(site as u32), false, false, form, &mut census);
        if !census.refusals.is_empty() {
            return false;
        }
    }
    true
}

pub(crate) fn numeric(plan: &Plan, ty: TypesId) -> bool {
    let ty = plan.type_(ty);
    ty.kind == TypeKind::Number
        || ty.kind == TypeKind::Option
            && ty
                .elem
                .is_some_and(|elem| plan.type_(elem).kind == TypeKind::Number)
}

pub(crate) fn in_region(plan: &Plan, mut node: exact_plan::NodesRow) -> bool {
    loop {
        if node.arm.is_some() {
            return true;
        }
        let Some(parent) = node.parent else {
            return false;
        };
        node = plan.node(parent);
    }
}

/// A form may stay independent when its turns use only the scalar emitter.
pub(crate) fn form(plan: &Plan) -> bool {
    *plan.facts.direct_form.get_or_init(|| {
        if plan.router.is_some()
            || !plan.handlers.iter().any(|h| {
                h.event == EventKind::Submit
                    && crate::lowering::extended(plan, plan.action(h.action).body)
            })
            || plan
                .regions
                .iter()
                .any(|r| [r.subject, r.key].into_iter().any(|c| reads_state(plan, c)))
            || crate::derive::needs_transaction(plan)
        {
            return false;
        }
        let mut active = Active::default();
        let mut census = crate::census::Census::default();
        for (id, node) in plan.nodes.iter().enumerate() {
            let events = || node.handlers.iter().map(|h| plan.handler(h).event);
            if !events().all(|event| match event {
                EventKind::Press => crate::projection::nodes::plan_element(plan, &node)
                    .is_ok_and(|(tag, _)| tag == "button"),
                EventKind::Input | EventKind::Submit => node.node_type == NodeType::TextInput as u8,
                _ => false,
            }) || node.handlers.len > 1
                && !(node.handlers.len == 2
                    && events().any(|event| event == EventKind::Input)
                    && events().any(|event| event == EventKind::Submit))
            {
                return false;
            }
            let marked = active.node(plan, NodesId(id as u32), false, false, true, &mut census);
            if !census.refusals.is_empty() || marked && in_region(plan, node) {
                return false;
            }
        }
        true
    })
}

impl Active {
    pub fn node(
        &mut self,
        plan: &Plan,
        site: NodesId,
        anchor: bool,
        empty: bool,
        form: bool,
        census: &mut crate::census::Census,
    ) -> bool {
        let node = plan.node(site);
        let owner = format!("node:{}", site.0);
        let mut marked = false;
        let is_text_input = node.node_type == NodeType::TextInput as u8;
        if is_text_input && crate::projection::nodes::managed_text(plan, &node) {
            self.controls.insert(site.0, None);
            marked = true;
        }
        for id in node.bindings.iter() {
            let binding = plan.binding(id);
            if crate::projection::props::inert_binding(&binding)
                || crate::projection::props::dataset(&binding)
                || crate::bindings::fixed_style(plan, &binding)
            {
                census.record(format!("binding {}", id.0), "markup");
                continue;
            }
            let value_prop =
                binding.kind == BindingKind::Prop && binding.id == PropId::Value as u16;
            if is_text_input && value_prop {
                if let (Some(slot), Ok(Expr::Text(literal))) = (
                    self.controls.get_mut(&site.0),
                    lower(plan, binding.expr).map(|body| body.value),
                ) {
                    *slot = Some(literal);
                }
            }
            match self.binding(plan, &binding) {
                Ok(Some((PropId::Src, _))) if node.node_type != NodeType::WebView as u8 => {
                    census.refuse(&owner, "active src outside a preview frame");
                }
                Ok(Some((PropId::Value, _))) if !is_text_input => {
                    census.refuse(&owner, "active input value outside a text input");
                }
                Ok(Some((prop, value))) => {
                    if empty && prop == PropId::Text {
                        self.empty_text.insert(site.0);
                    }
                    self.bindings.insert((site.0, prop), value);
                    marked = true;
                }
                Ok(None) => {}
                Err(why) => census.refuse(&owner, why),
            }
        }
        let event_shape = if form {
            Ok(())
        } else {
            crate::census::Census::one_handler(node.handlers.len)
        };
        if let Err(why) = &event_shape {
            census.refuse(&owner, why);
        }
        for id in node.handlers.iter() {
            if crate::snapshot::navigation(plan, site, anchor) {
                census.record(format!("handler {}", id.0), "markup");
                continue;
            }
            match self.handler(plan, id) {
                Ok(handler) if event_shape.is_ok() => {
                    self.handlers.insert((site.0, id.0), handler);
                    marked = true;
                }
                Ok(_) => {}
                Err(why) => census.refuse(&owner, why),
            }
        }
        marked
    }

    fn binding(
        &mut self,
        plan: &Plan,
        binding: &exact_plan::BindingsRow,
    ) -> Result<Option<(PropId, Expr)>, String> {
        // Static expressions are rendered by the runner.
        let body = match lower(plan, binding.expr) {
            Ok(body) => body,
            Err(_) if !reads_state(plan, binding.expr) => return Ok(None),
            Err(why) => return Err(crate::lowering::refusals(plan, binding.expr, why)),
        };
        let mut slots = BTreeSet::new();
        body.value.slots(&mut slots);
        if !body.writes.is_empty() {
            return Err("a binding writes state".into());
        }
        if slots.is_empty() {
            return Ok(None);
        }
        let Some(
            prop @ (PropId::Text
            | PropId::Value
            | PropId::ImageSource
            | PropId::Src
            | PropId::AccessibilityInvalid
            | PropId::AccessibilityPressed),
        ) = (binding.kind == BindingKind::Prop)
            .then(|| PropId::from_wire(binding.id))
            .flatten()
        else {
            return Err(
                "active binding beyond text, input value, image or preview source, \
                 aria-invalid, or aria-pressed"
                    .into(),
            );
        };
        self.keep(plan, &slots)?;
        Ok(Some((prop, body.value)))
    }

    fn handler(&mut self, plan: &Plan, id: HandlersId) -> Result<Handler, String> {
        let handler = plan.handler(id);
        let event = events::admit(handler.event)?;
        let action = plan.action(handler.action);
        let mut checks = Vec::new();
        let mut argument = None;
        let uses = || {
            crate::active::walk(plan, vec![action.body])
                .iter()
                .filter(|i| i.op == Opcode::LoadParam && i.args[0] == 0)
                .count()
        };
        let args = match (
            handler.args.len,
            action.params.len,
            handler.event == EventKind::Input,
        ) {
            (0, 0, false) => vec![],
            (1, 1, false) => {
                let code = plan.arg(handler.args.iter().next().unwrap()).expr;
                let body = parameters(plan, code, &[]).map_err(|why| {
                    format!(
                        "an event handler argument: {}",
                        crate::lowering::refusals(plan, code, why)
                    )
                })?;
                if !body.writes.is_empty() {
                    return Err("an event handler argument writes state".into());
                }
                checks.extend(body.checks);
                let param = plan.param(action.params.iter().next().unwrap());
                let name = plan.str(param.name);
                let name = (!name.starts_with('@')
                    && numeric(plan, param.ty)
                    && body.value.arithmetic()
                    && !body.value.finite_by_construction())
                .then(|| name.to_owned());
                if !body.staging.is_empty() || name.is_some() || uses() > 1 {
                    let value = body.value;
                    let captured = Expr::Parameter(Rc::new(value.clone()), name.is_some());
                    argument = Some(Argument {
                        value,
                        staging: body.staging,
                        name,
                    });
                    vec![captured]
                } else {
                    vec![body.value]
                }
            }
            (0, 1, _)
                if matches!(
                    event.carried,
                    events::Carried::Text | events::Carried::Control | events::Carried::Key
                ) && plan
                    .type_(plan.param(action.params.iter().next().unwrap()).ty)
                    .kind
                    == exact_plan::TypeKind::String =>
            {
                if uses() > 1 {
                    argument = Some(Argument {
                        value: Expr::Input,
                        staging: Vec::new(),
                        name: None,
                    });
                    vec![Expr::Parameter(Rc::new(Expr::Input), false)]
                } else {
                    vec![Expr::Input]
                }
            }
            _ => return Err("an event handler beyond one scalar parameter".into()),
        };
        let body = parameters(plan, action.body, &args).map_err(|why| {
            format!(
                "an event handler: {}",
                crate::lowering::refusals(plan, action.body, why)
            )
        })?;
        if !matches!(body.value, Expr::Unit) || body.writes.is_empty() {
            return Err("an event handler needs state assignments".into());
        }
        checks.extend(body.checks);
        let guards = self.derive_guards.get_or_insert_with(|| {
            let guards: Vec<_> = plan
                .derives
                .iter()
                .enumerate()
                .filter(|(_, d)| d.owner.is_none() && !d.unsettled)
                .filter_map(|(id, d)| {
                    let body = parameters(plan, d.body, &[]).ok()?;
                    let numeric = numeric(plan, d.ty) && body.value.arithmetic();
                    if !numeric && !body.temporaries {
                        return None;
                    }
                    let mut reads = BTreeSet::new();
                    body.value.slots(&mut reads);
                    for stage in &body.staging {
                        stage.dependencies(&mut reads);
                    }
                    Some(DeriveGuard {
                        id,
                        value: body.value,
                        staging: body.staging,
                        reads,
                        numeric,
                    })
                })
                .collect();
            for (id, guard) in guards.iter().enumerate() {
                for slot in &guard.reads {
                    self.guards_by_slot.entry(*slot).or_default().push(id);
                }
            }
            guards
        });
        let derives: BTreeSet<_> = body
            .writes
            .iter()
            .filter_map(|(slot, _)| self.guards_by_slot.get(slot))
            .flatten()
            .copied()
            .collect();
        let handler = Handler {
            event: handler.event,
            writes: body.writes,
            checks,
            argument,
            staging: body.staging,
            temporaries: body.temporaries,
            derives: derives.into_iter().collect(),
        };
        let mut slots = BTreeSet::new();
        handler.dependencies(guards, &mut slots);
        self.keep(plan, &slots)?;
        Ok(handler)
    }

    fn keep(&mut self, plan: &Plan, ids: &BTreeSet<u32>) -> Result<(), String> {
        for id in ids {
            let slot = &plan.slots[*id as usize];
            let body = lower(plan, slot.init)?;
            if slot.persist
                || !matches!(body.value, Expr::Number(_) | Expr::Text(_) | Expr::Bool(_))
                || !body.writes.is_empty()
            {
                return Err("active state needs a scalar literal initializer".into());
            }
            self.slots.insert(*id, body.value);
        }
        Ok(())
    }

    pub fn script(
        &self,
        plan: &Plan,
        cold: crate::control::ColdControls,
        census: &mut crate::census::Census,
    ) -> Result<String, String> {
        if self.handlers.is_empty() && self.controls.is_empty() {
            return Ok(String::new());
        }
        let guards = self.derive_guards.as_deref().unwrap_or_default();
        let mut readers = BTreeMap::new();
        let mut reached = BTreeSet::new();
        let mut nodes: BTreeSet<_> = self.controls.keys().collect();
        for ((node, _), handler) in &self.handlers {
            nodes.insert(node);
            for (id, _) in &handler.writes {
                readers.entry(*id).or_insert_with(Vec::new);
            }
            handler.dependencies(guards, &mut reached);
        }
        let mut images = false;
        for (key @ (node, prop), value) in &self.bindings {
            let mut reads = BTreeSet::new();
            value.slots(&mut reads);
            let mut live = *prop == PropId::Value && self.controls.contains_key(node);
            for slot in &reads {
                if let Some(bindings) = readers.get_mut(slot) {
                    bindings.push((key, value));
                    live = true;
                }
            }
            if live {
                reached.extend(reads);
                nodes.insert(node);
                images |= *prop == PropId::ImageSource;
            }
        }
        let mut helpers = crate::expr::Helpers::default();
        let mut js = "const r=document.currentScript.parentElement;".to_string();
        let mut buttons = self
            .handlers
            .iter()
            .filter(|(_, h)| h.event == EventKind::Press);
        let single = buttons
            .next()
            .map(|((id, _), _)| *id)
            .filter(|_| cold.press && !cold.reader && !cold.submit && buttons.next().is_none());
        if single.is_none() {
            js.push_str(&cold.activation());
        }
        let compact_form = form(plan);
        let control_hooks = (!self.controls.is_empty()).then(|| {
            let mut hooks =
                crate::control::Hooks::for_plan(plan, plan, false, census.fragment.is_some());
            // A standalone form dispatches submit and button presses outside the input writer.
            if compact_form {
                hooks.general_events = false;
            }
            hooks.presses = cold.ordered();
            hooks.cold_ime = cold.reader;
            if hooks.input_text() && self.controls.len() == 1 {
                hooks.text_node = self.controls.keys().next().copied();
            }
            hooks
        });
        if let Some(hooks) = &control_hooks {
            js.push_str("const hidden=false;");
            js.push_str(&hooks.activation()?);
            js.push_str(&hooks.bootstrap(false, false)?);
        }
        if images {
            js.push_str(&crate::projection::props::image_runtime(plan));
        }
        for (id, init) in self.slots.iter().filter(|(id, _)| reached.contains(id)) {
            census.record(format!("slot {id}"), "script");
            js.push_str(&format!("let s{id}={};", init.js()));
        }
        for id in nodes {
            js.push_str(&format!(
                "const n{id}=r.querySelector('[data-{}=\"{id}\"]');",
                crate::projection::props::ACTIVE_SITE_WORD
            ));
            if self.empty_text.contains(id) {
                js.push_str(&format!("n{id}.append(document.createTextNode(''));"));
            }
        }
        // The control writer delivers a managed text input's own input and change.
        let written_control = |node: &u32, event: EventKind| {
            self.controls.contains_key(node)
                && matches!(event, EventKind::Input | EventKind::Change)
        };
        if compact_form {
            js.push_str(&events::direct_form_runtime());
        } else if self.handlers.iter().any(|((node, _), handler)| {
            !written_control(node, handler.event) && events::extended(handler.event)
        }) {
            js.push_str(&events::runtime(plan, false));
        }
        let mut attribute_writer = "";
        let mut text_writer = "";
        for ((node, id), handler) in &self.handlers {
            let input = handler.input();
            let writes = &handler.writes;
            let control_node = written_control(node, handler.event);
            let extended = !control_node && events::extended(handler.event);
            let key = format!("handler {id}");
            if census.drops(&key) {
                continue;
            }
            if control_node {
                let slot = if handler.event == EventKind::Change {
                    "_change"
                } else {
                    "_input"
                };
                js.push_str(&format!("n{node}.{slot}=e=>{{e.stopPropagation();"));
            } else if extended {
                let row = events::admit(handler.event).expect("admitted event");
                let callback = if row.carried == events::Carried::Key {
                    "raw=>{const e={target:{value:raw.key},stopPropagation:()=>raw.stopPropagation()};"
                } else {
                    "e=>{"
                };
                js.push_str(&format!(
                    "attachEvent(n{node},{{{},press:{callback}e.stopPropagation();",
                    events::event_field(handler.event).trim_start_matches(',')
                ));
            } else {
                js.push_str(&format!("n{node}.onclick=e=>{{e.stopPropagation();"));
            }
            let derives = || handler.derives.iter().map(|id| &guards[*id]);
            let proposed = writes.iter().map(|(id, _)| *id).collect();
            let temps: Vec<_> = writes
                .iter()
                .enumerate()
                .map(|(i, (id, _))| {
                    if writes[i + 1..].iter().any(|(next, _)| next == id) {
                        format!("v{id}_{i}")
                    } else {
                        format!("v{id}")
                    }
                })
                .collect();
            let finite_writes = writes.iter().zip(&temps).filter(|((id, value), _)| {
                matches!(self.slots[id], Expr::Number(_)) && value.arithmetic()
            });
            let guarded = finite_writes.clone().next().is_some() || !handler.derives.is_empty();
            let named_checks = finite_writes
                .clone()
                .any(|((_, value), _)| !value.finite_by_construction())
                || derives().any(|guard| {
                    !guard.staging.is_empty() || !guard.value.finite_by_construction()
                });
            let mut earlier = BTreeSet::new();
            let needs_snapshot = writes.iter().any(|(id, value)| {
                let mut reads = BTreeSet::new();
                value.slots(&mut reads);
                let depends = !reads.is_disjoint(&earlier);
                if !matches!(value, Expr::Slot(slot) if slot == id) {
                    earlier.insert(*id);
                }
                depends
            });
            let trapping = named_checks
                || handler.temporaries
                || handler
                    .argument
                    .as_ref()
                    .is_some_and(|arg| arg.name.is_some() || !arg.staging.is_empty());
            let staged = needs_snapshot || trapping || guarded;
            for value in writes
                .iter()
                .map(|(_, value)| value)
                .chain(derives().map(|guard| &guard.value))
            {
                value.helpers(&mut helpers);
            }
            let refusal = || {
                let verdict = if census.development {
                    " r.exact.verdict='CommitRefused'"
                } else if control_node && !crate::control::admission::outside(plan) {
                    crate::control::admission::writer();
                    " 'CommitRefused'"
                } else {
                    ""
                };
                // A refused edit is settled by the control writer when its delivery ends.
                format!("return{verdict};")
            };
            for check in &handler.checks {
                check.helpers(&mut helpers);
                js.push_str(&format!("if(!{}){}", check.js(), refusal()));
            }
            if trapping {
                js.push_str("try{");
            }
            let finite = |helpers: &mut crate::expr::Helpers, value: &str, name: &str| {
                *helpers = helpers.with(crate::expr::Helper::Finite);
                format!("finite({value},{});", crate::resource::quote(name))
            };
            if let Some(argument) = &handler.argument {
                for stage in &argument.staging {
                    stage.emit(&mut js, &mut helpers, &[], &[], &BTreeSet::new());
                }
                argument.value.helpers(&mut helpers);
                js.push_str(&format!("var p0={};", argument.value.js()));
                if let Some(name) = &argument.name {
                    js.push_str(&finite(&mut helpers, "p0", name));
                }
            }
            if trapping && !handler.staging.is_empty() {
                for stage in &handler.staging {
                    stage.emit(&mut js, &mut helpers, writes, &temps, &BTreeSet::new());
                }
            } else if staged {
                for ((_, value), temp) in writes.iter().zip(&temps) {
                    js.push_str(&format!("const {temp}={};", value.js()));
                }
            }
            if guarded && !trapping {
                let values = finite_writes
                    .map(|(_, temp)| temp.clone())
                    .chain(derives().map(|guard| guard.value.js_at(&proposed)))
                    .collect::<Vec<_>>();
                let check = if values.len() == 1 {
                    format!("isFinite({})", values[0])
                } else {
                    format!("[{}].every(isFinite)", values.join(","))
                };
                js.push_str(&format!("if(!{check}){}", refusal()));
            } else if trapping {
                for ((id, _), temp) in finite_writes {
                    js.push_str(&finite(
                        &mut helpers,
                        temp,
                        plan.str(plan.slots[*id as usize].name),
                    ));
                }
                for guard in derives() {
                    let id = guard.id;
                    if !guard.staging.is_empty() {
                        js.push_str(&format!("function d{id}(){{"));
                        for stage in &guard.staging {
                            stage.emit(&mut js, &mut helpers, &[], &[], &proposed);
                        }
                    }
                    if guard.numeric {
                        js.push_str(&finite(
                            &mut helpers,
                            &guard.value.js_at(&proposed),
                            plan.str(plan.derives[id].name),
                        ));
                    }
                    if !guard.staging.is_empty() {
                        js.push_str(&format!("}}d{id}();"));
                    }
                }
            }
            if trapping && census.development {
                js.push_str("r.exact.verdict='Accepted';");
            }
            for (id, value) in writes {
                js.push_str(&format!(
                    "s{id}={};",
                    if staged { format!("v{id}") } else { value.js() }
                ));
            }
            if trapping {
                js.push_str(&format!(
                    "}}catch(error){{if(error.message!=='StringTooLong'&&!error.message.startsWith('NonFiniteValue '))throw error;{}}}",
                    refusal()
                ));
            }
            let settling_text = control_node
                && control_hooks
                    .as_ref()
                    .is_some_and(|hooks| hooks.input_text() || hooks.ordinary_inputs_only());
            let delivery_node = node;
            let updates: BTreeMap<_, _> = writes
                .iter()
                .flat_map(|(id, _)| readers[id].iter().copied())
                .collect();
            for ((node, prop), value) in updates {
                value.helpers(&mut helpers);
                if *prop == PropId::Value && settling_text && node == delivery_node {
                    // The input door repairs its own element when this callback returns.
                    js.push_str(&format!("n{node}.model=String({});", value.js()));
                } else if *prop == PropId::Value {
                    js.push_str(&format!(
                            "{{const v=String({});if(n{node}.model!==v)controlPublish(n{node},v,false);}}",
                            value.js()
                        ));
                } else if *prop == PropId::ImageSource {
                    js.push_str(&format!(
                            "if(n{node}.getAttribute('src')!=={})n{node}.setAttribute('src',$image({}));",
                            value.js(),value.js()
                        ));
                } else if let Disposition::Attribute(name, _, _) = disposition(*prop) {
                    // The plan already converts Boolean ARIA states to their string tokens.
                    attribute_writer =
                        "function attr(n,k,v){if(n.getAttribute(k)!==v)n.setAttribute(k,v)}";
                    js.push_str(&format!("attr(n{node},'{name}',{});", value.js()));
                } else if compact_form {
                    text_writer = "function text(n,v){if(n.data!==v)n.data=v}";
                    js.push_str(&format!("text(n{node}.firstChild,{});", value.js()));
                } else {
                    if input {
                        js.push_str(&format!("if(n{node}.firstChild.data!=={})", value.js()));
                    }
                    js.push_str(&format!("n{node}.firstChild.data={};", value.js()));
                }
                for id in plan.node(NodesId(*node)).bindings.iter() {
                    let binding = plan.binding(id);
                    if binding.kind == BindingKind::Prop && binding.id == *prop as u16 {
                        census.record(format!("binding {}", id.0), "script");
                    }
                }
            }
            js.push_str(if extended { "}});" } else { "};" });
            if cold.press && single.is_none() && handler.event == EventKind::Press {
                js.push_str(&format!("acts.set(n{node},n{node}.onclick);"));
            }
            if cold.submit && handler.event == EventKind::Submit {
                js.push_str(&format!("acts.set(n{node},n{node}._submitRun);"));
            }
            if control_node && handler.event == EventKind::Change {
                js.push_str(&format!(
                    "n{node}.onchange=e=>controlRun(n{node},e,n{node}._change);"
                ));
            }
            census.record(key, "script");
        }
        js.push_str(attribute_writer);
        js.push_str(text_writer);
        if let Some(hooks) = &control_hooks {
            let early = hooks.activates_early();
            for (node, literal) in &self.controls {
                js.push_str(&format!("n{node}._control=2;"));
                if self.handlers.iter().any(|((site, _), handler)| {
                    site == node && written_control(site, handler.event)
                }) {
                    js.push_str(&format!("controlEditor(n{node});"));
                }
                let init = if let Some(value) = self.bindings.get(&(*node, PropId::Value)) {
                    for id in plan.node(NodesId(*node)).bindings.iter() {
                        let binding = plan.binding(id);
                        if binding.kind == BindingKind::Prop && binding.id == PropId::Value as u16 {
                            census.record(format!("binding {}", id.0), "script");
                        }
                    }
                    value.helpers(&mut helpers);
                    Some(format!("String({})", value.js()))
                } else {
                    literal.as_deref().map(crate::resource::quote)
                };
                if early {
                    let value = init.as_deref().unwrap_or("undefined");
                    if hooks.ordinary {
                        js.push_str(&format!("controlEarly.push([n{node},{value},false]);"));
                    } else {
                        crate::control::admission::writer();
                        if hooks.text_node.is_some() {
                            js.push_str(&format!("n{node}.model={value};"));
                        } else if hooks.input_text() {
                            js.push_str(&format!("controlAdopt(n{node},{value});"));
                        } else {
                            js.push_str(&format!("controlAdopt(n{node},{value},false);"));
                        }
                    }
                } else if let Some(value) = init {
                    js.push_str(&format!("controlPublish(n{node},{value},false);"));
                }
            }
            if let Some(node) = hooks.text_node {
                js.push_str(&format!("textSync(n{node},true);"));
            } else if early && !hooks.presses {
                js.push_str("controlActivate();");
            }
        }
        if census.development && crate::resource::guarded(plan, None) {
            js.push_str("r.exact={verdict:'Accepted',deliveries:[],work:[],cancelled:[]};");
        }
        if let Some(node) = single {
            js.push_str(&crate::control::drain_button(
                &format!("n{node}"),
                &format!("n{node}.onclick"),
            ));
        } else if cold.actions() {
            js.push_str("drain();");
        }
        js.push_str("})();</script>");
        Ok(crate::expr::SCRIPT_START.to_string()
            + &helpers.definitions(census.development, false)?
            + &js)
    }
}

pub(crate) fn walk(plan: &Plan, pending: Vec<Code>) -> Vec<Instruction> {
    let mut result = vec![];
    visit(plan, pending, |ops, _| result.extend_from_slice(ops));
    result
}

#[derive(Default)]
pub(crate) struct Bodies {
    walk: u64,
    decoded: std::collections::HashMap<Code, (u64, Box<[Instruction]>, Box<[Code]>)>,
}

// Keep decoded bodies and direct edges. A walk owns the cache until it
// returns, so even a nested walk sees its own marks.
fn visit(
    plan: &Plan,
    mut pending: Vec<Code>,
    mut emit: impl FnMut(&[Instruction], &mut Vec<Code>),
) {
    let mut bodies = plan.facts.bodies.take();
    bodies.walk += 1;
    while let Some(code) = pending.pop() {
        let (seen, ops, inputs) = bodies.decoded.entry(code).or_insert_with(|| {
            let ops: Box<[_]> = exact_plan::bytecode::instructions(plan.code(code))
                .map(Result::unwrap)
                .collect();
            let mut inputs = vec![];
            for i in &ops {
                if i.op == Opcode::LoadDerive {
                    inputs.push(plan.derives[i.args[0] as usize].body);
                }
                for (operand, id) in i.op.operands().iter().zip(i.args) {
                    if matches!(operand, Operand::Idx("resources")) {
                        inputs.extend(resource_inputs(plan, &plan.resources[id as usize]));
                    }
                }
            }
            (0, ops, inputs.into_boxed_slice())
        });
        if *seen == bodies.walk {
            continue;
        }
        *seen = bodies.walk;
        pending.extend_from_slice(inputs);
        emit(ops, &mut pending);
    }
    plan.facts.bodies.set(bodies);
}
pub(crate) fn access(plan: &Plan, code: Code, wanted: Opcode) -> BTreeSet<u32> {
    let key = (code.offset, code.len);
    let cache = &plan.facts.slot_reads;
    if wanted == Opcode::LoadSlot {
        if let Some(slots) = cache.borrow().get(&key) {
            return slots.clone();
        }
    }
    let mut ids = BTreeSet::new();
    let mut indirect = false;
    visit(plan, vec![code], |ops, work| {
        indirect |= !work.is_empty();
        for i in ops.iter().filter(|i| i.op == wanted) {
            ids.insert(i.args[0] as u32);
        }
    });
    if wanted == Opcode::LoadSlot && indirect {
        cache.borrow_mut().insert(key, ids.clone());
    }
    ids
}
pub(crate) fn handler_codes<'a>(
    plan: &'a Plan,
    handler: &exact_plan::HandlersRow,
) -> impl Iterator<Item = Code> + 'a {
    std::iter::once(plan.action(handler.action).body)
        .chain(handler.args.iter().map(move |id| plan.arg(id).expr))
}
pub(crate) fn component_args<'a>(plan: &'a Plan) -> impl Iterator<Item = Code> + 'a {
    plan.component_uses
        .iter()
        .flat_map(|u| u.args.iter().map(|a| plan.arg(a).expr))
}
pub(crate) fn reached(plan: &Plan) -> Vec<u32> {
    let mut reached = writable(plan).clone();
    reached.extend(plan.mutations.iter().map(|m| m.slot.0));
    let mut codes = plan
        .view_bindings()
        .filter(|b| !crate::projection::props::inert_binding(b))
        .map(|b| b.expr)
        .collect::<Vec<_>>();
    codes.extend(plan.regions.iter().flat_map(|r| [r.subject, r.key]));
    codes.extend(plan.facts.replies.actions().map(|id| plan.action(id).body));
    codes.extend(component_args(plan));
    codes.extend(plan.component_use_actions.iter().flat_map(|ua| {
        std::iter::once(plan.action(ua.target).body)
            .chain(ua.curried.iter().map(|a| plan.arg(a).expr))
    }));
    reached.extend(
        plan.component_def_frames
            .iter()
            .flat_map(|df| df.slots.iter().map(|s| s.0)),
    );
    codes.extend(
        plan.view_nodes()
            .flat_map(|(_, n)| crate::drawing::codes(plan, &n)),
    );
    codes.extend(
        plan.derives
            .iter()
            .filter(|d| d.owner.is_none())
            .map(|d| d.body),
    );
    for r in &plan.resources {
        codes.extend(resource_inputs(plan, r));
    }
    codes.extend(plan.view_handlers().flat_map(|h| handler_codes(plan, &h)));
    reached.extend(
        plan.timers
            .iter()
            .flat_map(|t| access(plan, plan.action(t.action).body, Opcode::StoreSlot)),
    );
    codes.extend(
        plan.timers
            .iter()
            .flat_map(|t| [t.gate, t.key, plan.action(t.action).body]),
    );
    codes.extend(plan.route_guards.iter().map(|g| g.predicate));
    // Follow initializers only for reached slots. A slot already seeded by a
    // write, mutation or component frame still needs its initializer visited.
    codes.extend(reached.iter().map(|&id| plan.slots[id as usize].init));
    visit(plan, codes, |ops, pending| {
        for i in ops.iter().filter(|i| i.op == Opcode::LoadSlot) {
            let id = i.args[0] as u32;
            if reached.insert(id) {
                pending.push(plan.slots[id as usize].init);
            }
        }
    });
    reached
        .into_iter()
        .filter(|id| plan.router != Some(exact_plan::SlotsId(*id)))
        .collect()
}
pub(crate) fn resource_inputs<'a>(
    plan: &'a Plan,
    r: &'a exact_plan::ResourcesRow,
) -> impl Iterator<Item = Code> + 'a {
    let pages = plan
        .resource_pages
        .iter()
        .find(|row| plan.resource(row.resource).name == r.name);
    r.args
        .iter()
        .chain(r.gate.iter())
        .chain(r.each.iter())
        .map(|id| plan.arg(id).expr)
        .chain(
            pages
                .into_iter()
                .flat_map(|row| [row.query_key_expr, row.next_expr]),
        )
}
pub(crate) fn writable<'a>(plan: &'a Plan) -> &'a BTreeSet<u32> {
    plan.facts.writable.get_or_init(|| {
        let bodies = plan
            .view_handlers()
            .map(|h| h.action)
            .chain(plan.component_use_actions.iter().map(|ua| ua.target))
            .chain(plan.facts.replies.actions())
            .map(|action| plan.action(action).body)
            .collect();
        stores(plan, bodies, false)
    })
}

pub(crate) fn stores(plan: &Plan, bodies: Vec<Code>, mutations: bool) -> BTreeSet<u32> {
    let mut slots = BTreeSet::new();
    visit(plan, bodies, |ops, pending| {
        for i in ops {
            if i.op == Opcode::StoreSlot {
                slots.insert(i.args[0] as u32);
            } else if mutations && i.op == Opcode::Send {
                let row = &plan.mutations[i.args[0] as usize];
                slots.insert(row.slot.0);
                pending.extend(row.then.map(|id| plan.action(id).body));
            }
        }
    });
    slots
}

pub(crate) fn depends(plan: &Plan, code: Code) -> bool {
    !access(plan, code, Opcode::LoadSlot).is_disjoint(writable(plan))
}
pub(crate) fn changing_regions(plan: &Plan) -> bool {
    // The resource runtime already observes its gates and arguments. Only local
    // reads in the region itself or a derive require the transaction runtime.
    let mut pending: Vec<_> = plan
        .regions
        .iter()
        .filter(|r| plan.baked_path(r.parent, r.arm))
        .flat_map(|r| [r.subject, r.key])
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(code) = pending.pop() {
        for op in exact_plan::bytecode::instructions(plan.code(code)).map(Result::unwrap) {
            let id = op.args[0] as u32;
            match op.op {
                Opcode::LoadDerive if seen.insert(id) => {
                    pending.push(plan.derives[id as usize].body)
                }
                Opcode::LoadSlot
                    if plan.router != Some(exact_plan::SlotsId(id))
                        && !crate::bindings::fixed_slot(plan, id) =>
                {
                    return true
                }
                _ => {}
            }
        }
    }
    false
}
pub(crate) fn reads_state(plan: &Plan, code: Code) -> bool {
    access(plan, code, Opcode::LoadSlot)
        .into_iter()
        .any(|id| plan.router != Some(exact_plan::SlotsId(id)))
}

#[cfg(test)]
#[path = "../tests/support/standalone-generated.rs"]
mod generated;
