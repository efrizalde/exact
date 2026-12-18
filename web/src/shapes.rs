//! Explicit sibling sites share their three node functions (LLP 1172.011 §1a).
use crate::{census::Census, plan::Plan};
use exact_kernel_style::{NodeType, PropId, StyleId};
use exact_plan::{ArmsId, BindingKind, EventKind, NodesId, Opcode, Stdlib};
use serde_json::{json, Value};
use std::{cell::RefCell, collections::BTreeMap};

#[derive(Clone, Copy)]
pub(crate) struct Site {
    pub level: usize,
    group: usize,
    first: bool,
    fast: bool,
    stringify: bool,
}

#[derive(Default)]
pub(crate) struct Shapes {
    sites: BTreeMap<usize, Site>,
    groups: Vec<Vec<Value>>,
    bodies: RefCell<BTreeMap<(Option<exact_plan::ActionsId>, String), usize>>,
}

/// The environment keeps version inputs first and the lexical frame at the end.
/// Slots in the session stay live. Items, indices and the instance key keep
/// the values they had when the view prepared the record.
#[derive(Default)]
pub(crate) struct ViewFunctions {
    bodies: Vec<String>,
    retained: bool,
}

impl ViewFunctions {
    pub fn constant(&mut self, value: &str, template: Option<&mut String>) -> String {
        let prefix = template.as_ref().map_or("j", |_| "routeMemberTable");
        let name = format!("{prefix}{}", self.bodies.len());
        let declaration = format!("const {name}={value};");
        if let Some(template) = template {
            template.push_str(&declaration);
        }
        self.bodies.push(declaration);
        name
    }

    pub fn declare(&mut self, params: &str, body: &str) -> String {
        let name = format!("j{}", self.bodies.len());
        self.declare_named(&name, params, body);
        name
    }

    pub fn declare_named(&mut self, name: &str, params: &str, body: &str) {
        self.bodies
            .push(format!("function {name}({params}){{{body}}}"));
    }

    pub fn callback(&mut self, plan: &Plan, scope: &crate::expr::Scope, expr: &str) -> String {
        self.compute(plan, scope, &format!("return {expr}"))
    }

    pub fn compute(&mut self, plan: &Plan, scope: &crate::expr::Scope, body: &str) -> String {
        if scope.root_text {
            return self.declare("_,k", body);
        }
        let env = environment(plan, scope);
        // Keep the joined router's packed row vectors byte-stable.
        let packed = scope.component_def.is_none() && crate::routes::joined(plan);
        let locals = env
            .iter()
            .enumerate()
            // A substring match can keep an extra local but never drops a reference.
            .filter(|(_, name)| packed || body.contains(name.as_str()))
            .map(|(at, name)| format!("const {name}=env.at(-{});", env.len() - at))
            .collect::<String>();
        self.declare("_,k,env", &format!("{locals}{body}"))
    }

    pub fn read(&mut self, plan: &Plan, scope: &crate::expr::Scope, expr: &str) -> String {
        self.read_with(plan, scope, "", expr)
    }

    pub fn read_with(
        &mut self,
        plan: &Plan,
        scope: &crate::expr::Scope,
        flag: &str,
        expr: &str,
    ) -> String {
        let env = environment(plan, scope);
        let params = match env.as_slice() {
            [] => "_,k".into(),
            [one] => format!("{one},k"),
            _ => format!("[{}],k", env.join(",")),
        };
        self.declare(&format!("{params}{flag}"), &format!("return {expr}"))
    }

    pub fn retained(&mut self) -> &'static str {
        if !self.retained {
            self.bodies.push(crate::tokens::retained(true));
            self.retained = true;
        }
        "retainedRegion"
    }

    pub fn take(&mut self) -> String {
        std::mem::take(self).bodies.concat()
    }
}

pub(crate) fn environment(plan: &Plan, scope: &crate::expr::Scope) -> Vec<String> {
    if let Some((_, _, len, _)) = scope.component_def {
        let mut env = Vec::new();
        if len > 0 {
            env.push("$p".into());
        }
        if scope.component_def_has_actions {
            env.push("$f".into());
        }
        if scope.component_def_has_slot {
            env.push("$s".into());
        }
        env.extend(scope.values(plan));
        return env;
    }
    if scope.root_text {
        Vec::new()
    } else if !crate::routes::joined(plan) {
        scope.values(plan)
    } else if crate::expr::indexed(plan) {
        vec!["items".into(), "indices".into()]
    } else {
        vec!["items".into()]
    }
}

pub(crate) fn inputs(plan: &Plan, scope: &crate::expr::Scope, mut deps: Vec<String>) -> String {
    if scope.flat {
        deps.extend(environment(plan, scope));
    }
    format!("[{}]", deps.join(","))
}

pub(crate) fn capture(plan: &Plan, scope: &crate::expr::Scope) -> String {
    match environment(plan, scope).as_slice() {
        [] => String::new(),
        [one] => format!(",{one}"),
        many => format!(",[{}]", many.join(",")),
    }
}

struct Column {
    nodes: [usize; 3],
    record: Value,
    key: ShapeKey,
}

#[derive(PartialEq)]
struct ShapeKey {
    properties: Vec<(usize, BindingKind, u16, Option<Value>)>,
    stringify: bool,
    action: exact_plan::ActionsId,
    fast: bool,
}

fn column(plan: &Plan, proof: &Plan, census: &Census, id: usize) -> Option<Column> {
    let literal = |code| {
        if !exact_plan::bytecode::is_literal(proof, proof.code(code)) {
            return None;
        }
        serde_json::from_str::<Value>(&crate::expr::expr(proof, code).ok()?).ok()
    };
    let root = plan.node(NodesId(id as u32));
    let children = |id: usize| plan.children(Some(NodesId(id as u32)), root.arm);
    let (&[button], []) = children(id) else {
        return None;
    };
    let (&[text], []) = children(button) else {
        return None;
    };
    let ([], []) = children(text) else {
        return None;
    };
    let nodes = [id, button, text];
    let mut properties = Vec::new();
    let mut test_id = Value::Null;
    let mut text_binding = None;
    let (mut is_column, mut is_button) = (false, false);
    for (level, (site, kind)) in nodes
        .into_iter()
        .zip([NodeType::View, NodeType::Control, NodeType::Text])
        .enumerate()
    {
        let node = plan.node(NodesId(site as u32));
        if node.node_type != kind as u8
            || node.surface.is_some()
            || node.handlers.len != u32::from(level == 1)
            || census
                .sites
                .get(site)
                .is_some_and(|s| s.get("selections").is_some())
        {
            return None;
        }
        for index in node.bindings.iter() {
            let b = plan.binding(index);
            if crate::projection::props::hatch(&b) {
                continue;
            }
            if level == 2 && b.kind == BindingKind::Prop && b.id == PropId::Text as u16 {
                text_binding = Some(index);
                continue;
            }
            let value = literal(b.expr)?;
            if level == 1 && b.kind == BindingKind::Prop && b.id == PropId::TestId as u16 {
                value.as_str()?;
                test_id = value;
                properties.push((level, b.kind, b.id, None));
                continue;
            }
            if b.written {
                return None;
            }
            if level == 0 && b.kind == BindingKind::Style && b.id == StyleId::FlexDirection as u16 {
                is_column = value == "column";
            }
            if level == 1 && b.kind == BindingKind::Prop && b.id == PropId::Type as u16 {
                is_button = value == "button";
            }
            properties.push((level, b.kind, b.id, Some(value)));
        }
    }
    if !is_column || !is_button {
        return None;
    }
    let binding = text_binding?;
    let expr = plan.binding(binding).expr;
    let ops: Vec<_> = exact_plan::bytecode::instructions(plan.code(expr))
        .collect::<Result<_, _>>()
        .ok()?;
    let stringify = match ops.as_slice() {
        [load, ret] if load.op == Opcode::LoadSlot && ret.op == Opcode::Return => false,
        [load, call, ret]
            if load.op == Opcode::LoadSlot
                && call.op == Opcode::Call
                && call.args[0] == Stdlib::ToString as u64
                && ret.op == Opcode::Return =>
        {
            true
        }
        _ => return None,
    };
    let slot = ops[0].args[0] as u32;
    if plan.slots[slot as usize].owner.is_some() || plan.router.is_some_and(|r| r.0 == slot) {
        return None;
    }
    let slot = crate::resource::slots(plan).binary_search(&slot).ok()?;
    let handler_id = plan.node(NodesId(button as u32)).handlers.iter().next()?;
    if plan
        .facts
        .dialog_row_handlers
        .borrow()
        .contains(&handler_id.0)
    {
        return None;
    }
    let handler = plan.handler(handler_id);
    if handler.event != EventKind::Press
        || handler.args.len != plan.action(handler.action).params.len
    {
        return None;
    }
    let body = plan.action(handler.action).body;
    if crate::active::walk(plan, vec![body])
        .iter()
        .any(|i| match i.op {
            Opcode::LoadItem | Opcode::LoadBound | Opcode::LoadIndex => true,
            Opcode::LoadDerive => plan.derives[i.args[0] as usize].owner.is_some(),
            Opcode::LoadSlot | Opcode::StoreSlot => plan.slots[i.args[0] as usize].owner.is_some(),
            _ => false,
        })
    {
        return None;
    }
    let mut record = vec![
        json!(id),
        json!(button),
        json!(text),
        json!(crate::bindings::runtime_id(plan, binding)),
        test_id,
        json!(slot),
    ];
    for arg in handler.args.iter() {
        record.push(literal(plan.arg(arg).expr)?);
    }
    let fast = !crate::leaf_updates::indices(plan, &[expr]).is_empty();
    Some(Column {
        nodes,
        record: Value::Array(record),
        key: ShapeKey {
            properties,
            stringify,
            action: handler.action,
            fast,
        },
    })
}

impl Shapes {
    pub fn select(plan: &Plan, census: &Census) -> Self {
        let mut out = Self::default();
        if !plan.facts.binding_graph.get() || crate::regions::eligible(plan) {
            return out;
        }
        // Literal projection cannot register a helper in the page being inspected.
        let proof = Plan::new(plan);
        let mut siblings: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (id, n) in plan.nodes.iter().enumerate().filter(|(_, n)| {
            n.node_type == NodeType::View as u8 && crate::regions::included(plan, n.parent, n.arm)
        }) {
            if let Some(row) = column(plan, &proof, census, id) {
                if in_list(plan, n.parent, n.arm) {
                    continue;
                }
                siblings
                    .entry((n.parent.map(|p| p.0), n.arm.map(|a| a.0)))
                    .or_default()
                    .push((n.order, row));
            }
        }
        for rows in siblings.values_mut() {
            rows.sort_by_key(|(order, _)| *order);
            for run in rows
                .chunk_by(|(a, x), (b, y)| a + 1 == *b && x.key == y.key)
                .filter(|r| r.len() > 1)
            {
                let group = out.groups.len();
                for (i, (_, row)) in run.iter().enumerate() {
                    for (level, id) in row.nodes.into_iter().enumerate() {
                        out.sites.insert(
                            id,
                            Site {
                                level,
                                group,
                                first: i == 0,
                                fast: row.key.fast,
                                stringify: row.key.stringify,
                            },
                        );
                    }
                }
                out.groups
                    .push(run.iter().map(|(_, r)| r.record.clone()).collect());
            }
        }
        out
    }
    pub fn site(&self, id: usize) -> Option<Site> {
        self.sites.get(&id).copied()
    }
    fn function(&self, action: Option<exact_plan::ActionsId>, body: String) -> String {
        let mut bodies = self.bodies.borrow_mut();
        let next = bodies.len();
        format!("shape{}", bodies.entry((action, body)).or_insert(next))
    }
    pub fn action(&self, handler: &exact_plan::HandlersRow, body: &str, mode_arg: &str) -> String {
        let params = (0..handler.args.len)
            .map(|i| format!("const p{i}=s[{}];", 6 + i))
            .collect::<String>();
        let result = if handler.event == exact_plan::EventKind::Hover {
            "return "
        } else {
            ""
        };
        self.function(
            Some(handler.action),
            format!(
                "(e,s,k){{e.stopPropagation();{result}turn(({mode_arg})=>{{{params}{body}}})}}"
            ),
        )
    }
    // A shared row receives the site record, the instance key and the ordered
    // environment. The environment holds the values `kept` compares: current
    // dependencies followed by any lexical captures. These shapes capture no
    // lexical values beyond the key; a leaf supplies its dependencies on refresh.
    fn row_function(&self, body: &str) -> String {
        self.function(None, format!("(s,k,env){{{body}}}"))
    }
    pub fn row(&self, site: Site, row: String) -> Option<String> {
        let func = self.row_function(&format!("return {row}"));
        let at = site.level;
        let value = if !site.fast || at == 2 {
            "shapeSlot(s[5])"
        } else {
            ""
        };
        let deps = format!("[{value}]");
        let call = if site.fast && at == 2 {
            let version = self.function(None, format!("(s){{return {deps}}}"));
            format!("leaf('n'+s[2],k,{version},{func},[s[5]],s,shapeEnv)")
        } else {
            format!("kept('n'+s[{at}],k,{deps},{func},s)")
        };
        if at > 0 {
            Some(call)
        } else if site.first {
            Some(format!("...shapeSites[{}].map(s=>{call})", site.group))
        } else {
            None
        }
    }
    pub fn text(&self, site: Site, dev: bool) -> String {
        let slot = "shapeSlot(s[5])";
        let value = if site.stringify {
            "String(env[0])"
        } else {
            "env[0]"
        };
        let count = if dev { "$work.bindings++;" } else { "" };
        let read = self.row_function(&format!("{count}return {value}"));
        format!("kept('binding:'+s[3],k,[{slot}],{read},s)")
    }
    pub fn data(&self) -> String {
        if self.groups.is_empty() {
            return String::new();
        }
        let data = crate::sanitize::escape_inline_script(&self.group_data());
        format!("<script type=\"application/json\">{data}</script>")
    }
    fn group_data(&self) -> String {
        serde_json::to_string(&self.groups).unwrap()
    }
    pub fn runtime(&self, slots: usize, inline: bool) -> String {
        if self.groups.is_empty() {
            return String::new();
        }
        // The page already declares one scalar per reached slot. The indexed read has
        // the same layout for every selection of sites over those declarations.
        let cases = (0..slots)
            .map(|i| format!("case {i}:return s{i};"))
            .collect::<String>();
        let mut js = if inline {
            format!(
                "const shapeSites={};",
                crate::sanitize::escape_inline_script(&self.group_data())
            )
        } else {
            "const shapeData=document.currentScript.previousElementSibling,shapeSites=JSON.parse(shapeData.textContent);shapeData.remove();".into()
        };
        js.push_str(&format!("function shapeSlot(i){{switch(i){{{cases}}}throw Error('Unknown shape slot; rebuild the page')}}function shapeDoor(e){{const row=this._row;if((this._k??this.dataset.k)!==row.key||this.disabled||this.closest('[inert]'))return 'Dropped';return row.action(e,row.site,row.instance)}}"));
        if self.sites.values().any(|site| site.fast) {
            js.push_str("const shapeEnv=[];");
        }
        for ((_, body), i) in self.bodies.borrow().iter() {
            js.push_str(&format!("function shape{i}{body}"));
        }
        js
    }
    pub fn selected(&self) -> bool {
        !self.groups.is_empty()
    }
}

// Only iteration through the router's tabs and visit stacks supplies a visit key.
// A collection, including a collection nested directly in a routed document, keeps its row lowering.
fn in_list(plan: &Plan, mut parent: Option<NodesId>, mut arm: Option<ArmsId>) -> bool {
    let mut ancestry = Vec::new();
    loop {
        if let Some(id) = parent {
            let node = plan.node(id);
            if node.node_type == NodeType::List as u8 {
                return true;
            }
            (parent, arm) = (node.parent, node.arm);
        } else if let Some(id) = arm {
            let region = plan.region(plan.arm(id).region);
            ancestry.push(region);
            (parent, arm) = (region.parent, region.arm);
        } else {
            break;
        }
    }
    let mut frames: Vec<Option<exact_plan::TypesId>> = Vec::new();
    for region in ancestry.into_iter().rev() {
        let mut item = None;
        if region.kind == exact_plan::RegionKind::Each {
            let Some(router) = plan.router else {
                return true;
            };
            let ops: Vec<_> = exact_plan::bytecode::instructions(plan.code(region.subject))
                .map(Result::unwrap)
                .collect();
            let [load, operation, ret] = ops.as_slice() else {
                return true;
            };
            if ret.op != Opcode::Return {
                return true;
            }
            let record = match load.op {
                Opcode::LoadSlot if load.args[0] == u64::from(router.0) => {
                    Some(plan.slot(router).ty)
                }
                Opcode::LoadItem => frames
                    .iter()
                    .rev()
                    .nth(load.args[0] as usize)
                    .copied()
                    .flatten(),
                _ => None,
            };
            if operation.op == Opcode::Field {
                item = record
                    .and_then(|ty| plan.type_(ty).fields.iter().nth(operation.args[0] as usize))
                    .map(|id| plan.field(id))
                    .filter(|field| matches!(plan.str(field.name), "tabs" | "stack"))
                    .and_then(|field| plan.type_(field.ty).elem);
            }
            if item.is_none()
                && !(load.op == Opcode::LoadSlot
                    && record.is_some()
                    && operation.op == Opcode::Call
                    && operation.args[0] == Stdlib::Stack as u64)
            {
                return true;
            }
        }
        frames.push(item);
    }
    false
}

const KEPT: (&str, &str) = (
    "function kept(id,key,inputs,compute){",
    "function kept(id,key,inputs,compute,site){",
);
const SAME_INPUTS: (&str, &str) = (
    "inputs.length===old.inputs.length&&inputs.every((v,i)=>cacheEqual(v,old.inputs[i]))",
    "shapeSameInputs(inputs,old.inputs)",
);
const COMPUTE: (&str, &str) = (
    "const value=compute();",
    "const value=compute(site,key,inputs);",
);
const COMPUTE_SCOPED: (&str, &str) = (
    "{value:compute()}:scopeCapture(identity,compute)",
    "{value:compute(site,key,inputs)}:scopeCapture(identity,compute,site,key,inputs)",
);
const SCOPE: &[(&str, &str)] = &[
    (
        "function scopeCapture(identity,compute){",
        "function scopeCapture(identity,compute,site,key,inputs){",
    ),
    (
        "return {value:compute(),scope};",
        "return {value:compute(site,key,inputs),scope};",
    ),
];
pub(crate) const LEAF: &[(&str, &str)] = &[
    (
        "function leaf(id,key,version,compute,slots){",
        "function leaf(id,key,version,compute,slots,site,env){",
    ),
    (
        "value=kept(id,key,version(),compute);",
        "inputs=version(site),cached=site&&bindingCache.get(identity);if(env?.length)inputs.push(...env);const value=kept(id,key,inputs,compute,site);if(site&&old?.value===value&&cached===bindingCache.get(identity))return value;",
    ),
    (
        "refresh:()=>leaf(id,key,version,compute,slots)",
        "refresh:()=>leaf(id,key,version,compute,slots,site,env)",
    ),
];
pub(crate) const HOST: &[(&str, &str)] = &[("(id,key,inputs,compute)=>hostReading?compute():hostKept(id,key,inputs,compute)", "(id,key,inputs,compute,site)=>hostReading?compute(site,key,inputs):hostKept(id,key,inputs,compute,site)")];

const REGION: &str = "\nfunction region(";
const SHAPE_SAME_INPUTS: &str = "function shapeSameInputs(a,b){if(a.length!==b.length)return false;for(let i=0;i<a.length;i++)if(!cacheEqual(a[i],b[i]))return false;return true;}";

pub(crate) fn scopes(plan: &Plan, source: String) -> Result<String, String> {
    let runtime = arguments(plan, source, SCOPE)?;
    if !plan.facts.range_prior.get() {
        return Ok(runtime);
    }
    hooks(
        runtime,
        &[
            (
                SCOPE[0].1,
                "function scopeCapture(identity,compute,site,key,inputs,prior){",
            ),
            (
                SCOPE[1].1,
                "return {value:compute(site,key,inputs,prior),scope};",
            ),
        ],
    )
}

pub(crate) fn kept(
    plan: &Plan,
    runtime: String,
    scoped: bool,
    root_only: bool,
) -> Result<String, String> {
    if !selected(plan) && !plan.facts.flat_view.get() {
        return Ok(runtime);
    }
    let (kept, region) = runtime
        .split_once(REGION)
        .filter(|(_, tail)| !tail.contains(REGION))
        .ok_or("Expected one region boundary after kept")?;
    let compute = if scoped { COMPUTE_SCOPED } else { COMPUTE };
    let mut kept = hooks(kept.to_owned(), &[KEPT, SAME_INPUTS, compute])?;
    if root_only && plan.facts.flat_view.get() && !crate::viewport_list::enabled(plan) {
        kept = crate::active::events::replace_once(
            &kept,
            "const identity=id+'|'+key,",
            "const identity=id,",
        )?;
    }
    if plan.facts.range_prior.get() {
        let prior = if scoped {
            "{value:compute(site,key,inputs)}:scopeCapture(identity,compute,site,key,inputs,old?.value)"
        } else {
            "const value=compute(site,key,inputs,old?.value);"
        };
        kept = crate::active::events::replace_once(&kept, compute.1, prior)?;
    }
    if root_only
        && plan.regions.len() == 1
        && plan.facts.fixed_text_range.get()
        && !crate::viewport_list::enabled(plan)
    {
        // The only region returned a kept group. No other cache owns it.
        let (_, rollback) = region
            .split_once("\nfunction cacheRefuse(")
            .ok_or("Expected cache rollback after region")?;
        let kept = crate::active::events::replace_once(&kept, ",regionCache=new Map()", "")?;
        let rollback = crate::active::events::replace_once(rollback, "regionCache.clear();", "")?;
        return Ok(format!(
            "{SHAPE_SAME_INPUTS}{kept}\nfunction cacheRefuse({rollback}"
        ));
    }
    let region = if plan.facts.flat_view.get() {
        let mut region = hooks(
            region.into(),
            &[
                ("compute,members){", "compute,members,site){"),
                SAME_INPUTS,
                ("version()", "version(site,key)"),
                compute,
            ],
        )?;
        if scoped {
            region = hooks(
                region,
                &[
                    (
                        "scopeCovered(identity,old,version,members)",
                        "scopeCovered(identity,old,version,members,site,key)",
                    ),
                    ("members()", "members(site,key)"),
                ],
            )?;
        }
        region
    } else {
        region.into()
    };
    Ok(format!("{SHAPE_SAME_INPUTS}{kept}{REGION}{region}"))
}

fn selected(plan: &Plan) -> bool {
    plan.facts.shapes.get().is_some_and(Shapes::selected)
}

pub(crate) fn arguments(
    plan: &Plan,
    runtime: String,
    rows: &[(&str, &str)],
) -> Result<String, String> {
    if selected(plan) || plan.facts.flat_view.get() {
        hooks(runtime, rows)
    } else {
        Ok(runtime)
    }
}

fn hooks(runtime: String, rows: &[(&str, &str)]) -> Result<String, String> {
    rows.iter().try_fold(runtime, |source, (from, to)| {
        crate::active::events::replace_once(&source, from, to)
    })
}

#[cfg(test)]
#[path = "shapes_tests.rs"]
mod tests;
