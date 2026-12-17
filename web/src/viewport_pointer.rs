//! Pointer and size presentation use CSS. Executable reads use the viewport carrier.
use crate::{plan::Plan, projection::styles};
use exact_core_eval::{lower as lower_eval, run, Scope, Step, Trap};
use exact_kernel_style::{NodeType, PropId, StyleId};
use exact_plan::asm::Asm;
use exact_plan::{
    ArmsId, BindingKind, Code, NodesId, Opcode as Op, RegionKind, SlotsId, TypeKind, Value,
};
use exact_plan_analysis::{viewport::Pointer, viewport_reads::Reads};
use std::collections::{BTreeMap, BTreeSet};

const POINTERS: [Pointer; 3] = [Pointer::Fine, Pointer::Coarse, Pointer::None];
type Choices = [Value; POINTERS.len()];

pub(crate) fn declared(plan: &exact_plan::Plan) -> bool {
    plan.resources.iter().any(|row| field(plan, row).is_some())
}

fn field(plan: &exact_plan::Plan, row: &exact_plan::ResourcesRow) -> Option<usize> {
    let ty = plan.type_(row.ty);
    if plan.str(row.source) != exact_plan_analysis::viewport::SOURCE || ty.kind != TypeKind::Record
    {
        return None;
    }
    ty.fields
        .iter()
        .position(|id| plan.str(plan.field(id).name) == "pointer")
}

#[derive(Default)]
pub(crate) struct Sheet {
    nodes: BTreeMap<u32, &'static str>,
    bindings: BTreeSet<u32>,
    styles: BTreeSet<(u32, StyleId)>,
    pub css: String,
    size_start: Option<usize>,
}

impl Sheet {
    // A change to a media rule can invalidate the other selectors in
    // its sheet. Keep size comparisons separate from document defaults.
    pub fn sheets(&self) -> (&str, &str) {
        self.css.split_at(self.size_start.unwrap_or(self.css.len()))
    }

    pub fn marks(&self, site: u32) -> bool {
        self.nodes.contains_key(&site)
    }

    pub fn marker(&self, site: u32) -> Option<&'static str> {
        self.nodes.get(&site).copied()
    }

    pub fn binding(&self, id: u32) -> bool {
        self.bindings.contains(&id)
    }

    pub fn style(&self, site: u32, id: StyleId) -> bool {
        self.styles.contains(&(site, id))
    }

    pub fn supplies_default(&self, site: u32, style: StyleId) -> bool {
        style != StyleId::Display && self.style(site, style)
    }

    fn style_rules(&mut self, site: u32, binding: u32, style: StyleId, values: [String; 3]) {
        use std::fmt::Write;
        self.nodes.insert(site, "data-exact-pointer");
        let selector = format!("[data-exact-pointer=\"{site}\"]");
        let values = values.map(|value| value.replace('<', "\\3c "));
        self.styles.insert((site, style));
        // Keep the box's literal display in its normal layout rule. It can share
        // that rule with other boxes until a media query overrides it.
        if self.supplies_default(site, style) {
            self.bindings.insert(binding);
            write!(self.css, "{selector}{{{}!important}}", values[0]).unwrap();
        }
        for (pointer, value) in POINTERS.iter().skip(1).zip(&values[1..]) {
            if *value != values[0] {
                write!(
                    self.css,
                    "@media (pointer: {}){{{selector}{{{value}!important}}}}",
                    pointer.keyword()
                )
                .unwrap();
            }
        }
    }

    fn hide(&mut self, site: u32, hidden: [bool; 3]) {
        use std::fmt::Write;
        let queries = POINTERS
            .iter()
            .zip(hidden)
            .filter(|(_, hidden)| *hidden)
            .map(|(pointer, _)| format!("(pointer: {})", pointer.keyword()))
            .collect::<Vec<_>>();
        if !queries.is_empty() {
            self.nodes.insert(site, "data-exact-pointer");
            write!(
                self.css,
                "@media {}{{[data-exact-pointer=\"{site}\"]{{display:none!important}}}}",
                queries.join(",")
            )
            .unwrap();
        }
    }
}

fn declaration(
    plan: &Plan,
    binding: &exact_plan::BindingsRow,
    style: StyleId,
    value: &Value,
) -> Option<String> {
    let mut patch = exact_kernel_style::StyleProps::default();
    let (applied, names) = exact_kernel_style::style::theme::recorded(|| {
        exact_plan_kernel_helpers::bridge::set_binding_style(&mut patch, binding, value, plan)
    });
    // Compound declarations and themed values keep their original lowering.
    applied.ok()?;
    if !names.is_empty() || styles::root_value(&patch) || styles::paired_shadow(&patch) {
        return None;
    }
    let text = styles::declaration(&patch, style, plan).ok()?;
    let text = text.strip_suffix(';')?;
    (!text.contains(';')).then(|| text.to_owned())
}

// A size choice can live in the stylesheet when neither arm reads any
// other value. Keep the resource declaration for activation and request
// lifetime. Only executable reads need a resize subscription.
impl Sheet {
    pub fn lower_sizes(&mut self, plan: &mut exact_plan::Plan) {
        if !plan
            .resources
            .iter()
            .any(|r| plan.str(r.source) == exact_plan_analysis::viewport::SOURCE)
        {
            return;
        }
        let view = Plan::new(plan);
        let mut replacements = Vec::new();
        for (index, node) in plan.nodes.iter().enumerate() {
            let site = index as u32;
            if node.node_type != NodeType::View as u8 || node.arm.is_some() || self.marks(site) {
                continue;
            }
            for id in node.bindings.iter() {
                let binding = plan.binding(id);
                if binding.kind != BindingKind::Style || !binding.written {
                    continue;
                }
                let Some(style @ (StyleId::Width | StyleId::Height)) =
                    StyleId::from_bit(binding.id as u32)
                else {
                    continue;
                };
                let Some((query, yes, no)) = size_choice(plan, binding.expr) else {
                    continue;
                };
                let render = |value: &Value| declaration(&view, &binding, style, value);
                let (Some(on), Some(off)) = (render(&yes), render(&no)) else {
                    continue;
                };
                replacements.push((site, style, id, no, on, off, query));
            }
        }
        if replacements.is_empty() {
            return;
        }
        // A change to both structure and presentation must still be one
        // accepted turn. Prove the remaining plan has no executable size read.
        let mut projected = plan.clone();
        for (_, _, id, value, ..) in &replacements {
            let expr = literal(&mut projected, value);
            projected.bindings.to_mut()[id.0 as usize].expr = expr;
        }
        let reads = Reads::of(&projected);
        if reads.reads("width") || reads.reads("height") {
            return;
        }
        *plan = projected;
        for (site, style, id, _, on, off, query) in replacements {
            if on == off {
                continue;
            }
            use std::fmt::Write;
            self.size_start.get_or_insert(self.css.len());
            let selector = format!("[data-exact-size=\"{site}\"]");
            write!(
                self.css,
                "{selector}{{{off}!important}}@media {query}{{{selector}{{{on}!important}}}}"
            )
            .unwrap();
            self.nodes.insert(site, "data-exact-size");
            self.bindings.insert(id.0);
            self.styles.insert((site, style));
        }
    }
}

fn size_choice(plan: &exact_plan::Plan, code: Code) -> Option<(String, Value, Value)> {
    let ops = exact_plan::bytecode::instructions(plan.code(code))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let [resource, field, bound, compare, branch, yes, jump, no, end] = ops.as_slice() else {
        return None;
    };
    if resource.op != Op::LoadResource
        || field.op != Op::Field
        || bound.op != Op::Number
        || bound.number.fract() != 0.
        || !matches!(compare.op, Op::Ge | Op::Gt | Op::Lt | Op::Le)
        || branch.op != Op::JumpIfFalse
        || branch.args[0] != no.pc as u64
        || jump.op != Op::Jump
        || jump.args[0] != end.pc as u64
        || end.op != Op::Return
        || [yes, no]
            .iter()
            .any(|op| op.op != Op::Number || !op.number.is_finite() || op.number < 0.)
    {
        return None;
    }
    let row = plan.resources.get(resource.args[0] as usize)?;
    if !row.gate.is_empty() || crate::resource::sources::viewport_placeholder(row) {
        return None;
    }
    let media = Reads::of_codes(plan, &[code], &[]).media()?;
    let [test] = media.as_slice() else {
        return None;
    };
    matches!(test.fact, "width" | "height").then(|| {
        (
            test.query.clone(),
            Value::Number(yes.number),
            Value::Number(no.number),
        )
    })
}

struct Inputs<'a> {
    plan: &'a exact_plan::Plan,
    fields: Vec<Option<usize>>,
    resources: [Vec<Option<Value>>; 3],
    derives: [Vec<Option<Value>>; 3],
}

impl<'a> Inputs<'a> {
    fn new(plan: &'a exact_plan::Plan) -> Self {
        let fields = plan
            .resources
            .iter()
            .map(|row| {
                if plan.type_(row.ty).fields.iter().all(|id| {
                    crate::resource::sources::viewport_field(plan.str(plan.field(id).name))
                }) && row.gate.is_empty()
                    && row.args.is_empty()
                    && row.each.is_empty()
                    && !row.keep
                    && !row.reader
                    && row.initial.len == 0
                    && !crate::resource::sources::viewport_placeholder(row)
                {
                    field(plan, row)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        let resources = POINTERS.map(|pointer| {
            fields
                .iter()
                .zip(&plan.resources)
                .map(|(index, row)| {
                    let index = (*index)?;
                    let mut values = vec![Value::Unit; plan.type_(row.ty).fields.len as usize];
                    values[index] = Value::str(pointer.keyword());
                    Some(Value::record(values))
                })
                .collect()
        });
        Self {
            plan,
            fields,
            resources,
            derives: std::array::from_fn(|_| Vec::new()),
        }
    }

    // Only expressions whose external inputs are pointer reads can be run in
    // this build-time environment. The evaluator owns equality and branches.
    fn read(&self, code: Code) -> Option<Choices> {
        struct PointerScope<'a> {
            resources: &'a [Option<Value>],
            derives: &'a [Option<Value>],
        }
        impl Scope for PointerScope<'_> {
            fn slot(&mut self, _: SlotsId, pc: usize) -> Result<Value, Trap> {
                Err(Trap::Malformed { pc })
            }
            fn derive(&mut self, index: u32, pc: usize) -> Result<Value, Trap> {
                self.derives
                    .get(index as usize)
                    .and_then(|v| v.clone())
                    .ok_or(Trap::Malformed { pc })
            }
            fn resource(
                &mut self,
                index: u32,
                part: exact_core_eval::ResourcePart,
                pc: usize,
            ) -> Result<Value, Trap> {
                match part {
                    exact_core_eval::ResourcePart::Value => self
                        .resources
                        .get(index as usize)
                        .and_then(|v| v.clone())
                        .ok_or(Trap::Malformed { pc }),
                    _ => Err(Trap::Malformed { pc }),
                }
            }
            fn executable(&self, _: u32) -> Option<std::rc::Rc<[Step]>> {
                None
            }
            fn cut(&self, _: Option<u32>) -> Option<u16> {
                Some(0)
            }
        }
        let mut instructions = exact_plan::bytecode::instructions(self.plan.code(code));
        let mut pointer = false;
        while let Some(instruction) = instructions.next() {
            let instruction = instruction.ok()?;
            let id = instruction.args[0] as usize;
            match instruction.op {
                Op::LoadResource => {
                    let field = instructions.next()?.ok()?;
                    if field.op != Op::Field || self.fields[id] != Some(field.args[0] as usize) {
                        return None;
                    }
                    pointer = true;
                }
                Op::LoadDerive if matches!(self.derives[0].get(id), Some(Some(_))) => {
                    pointer = true
                }
                Op::Bool
                | Op::Number
                | Op::Str
                | Op::Eq
                | Op::Ne
                | Op::Not
                | Op::Jump
                | Op::JumpIfFalse
                | Op::Return => {}
                _ => return None,
            }
        }
        if !pointer {
            return None;
        }
        let steps = lower_eval(self.plan.code(code)).ok()?;
        let evaluate = |index: usize| {
            let mut scope = PointerScope {
                resources: &self.resources[index],
                derives: &self.derives[index],
            };
            run(&steps, self.plan, &mut scope).ok()
        };
        Some([evaluate(0)?, evaluate(1)?, evaluate(2)?])
    }
}

fn literal(plan: &mut exact_plan::Plan, value: &Value) -> Code {
    let mut asm = Asm::new();
    match value {
        Value::Number(n) => asm.number(*n),
        Value::Bool(b) => asm.bool(*b),
        value => {
            let name = value
                .as_str()
                .expect("a pointer presentation uses a scalar");
            let id = plan.strings.iter().position(|s| s == name);
            let id = id.unwrap_or_else(|| {
                let id = plan.strings.len();
                plan.strings.push(name);
                id
            });
            asm.str(exact_plan::StrId(id as u32))
        }
    };
    asm.op(Op::Return, &[]);
    let code = plan.code.to_mut();
    let offset = code.len() as u32;
    code.extend(asm.finish());
    Code {
        offset,
        len: code.len() as u32 - offset,
    }
}

pub(crate) fn lower(plan: &mut exact_plan::Plan) -> Sheet {
    let mut sheet = Sheet::default();
    if !declared(plan) {
        return sheet;
    }
    let view = Plan::new(plan);
    let mut inputs = Inputs::new(plan);
    for row in &plan.derives {
        let choices = row.owner.is_none().then(|| inputs.read(row.body)).flatten();
        for (index, values) in inputs.derives.iter_mut().enumerate() {
            values.push(choices.as_ref().map(|choices| choices[index].clone()));
        }
    }

    let mut lowered = BTreeMap::new();
    for (site, node) in plan.nodes.iter().enumerate() {
        for id in node.bindings.iter() {
            let binding = plan.binding(id);
            if binding.kind != BindingKind::Style || !binding.written {
                continue;
            }
            let Some(style) = StyleId::from_bit(binding.id as u32) else {
                continue;
            };
            if !styles::STYLES.iter().any(|(id, ..)| *id == style)
                || style == StyleId::TextColor && !plan.axes.is_empty()
            {
                continue;
            }
            let Some(values) = inputs.read(binding.expr) else {
                continue;
            };
            let render = |value: &Value| declaration(&view, &binding, style, value);
            let [Some(fine), Some(coarse), Some(none)] = values.each_ref().map(render) else {
                continue;
            };
            let site = site as u32;
            if fine != coarse || fine != none {
                sheet.style_rules(site, id.0, style, [fine, coarse, none]);
            }
            lowered.insert(id.0, values[0].clone());
        }
    }

    let mut visibility = Vec::new();
    let mut hidden_sites = BTreeMap::<u32, [bool; 3]>::new();
    for (id, region) in plan.regions.iter().enumerate() {
        if region.kind != RegionKind::When {
            continue;
        }
        let Some([Value::Bool(fine), Value::Bool(coarse), Value::Bool(none)]) =
            inputs.read(region.subject)
        else {
            continue;
        };
        let [a, b] = region.arms.iter().collect::<Vec<_>>()[..] else {
            continue;
        };
        let branches = [a, b].map(|arm| {
            let mut roots = Vec::new();
            passive(&view, &inputs, &lowered, arm, None, Some(&mut roots)).then_some(roots)
        });
        if let [Some(then), Some(otherwise)] = branches {
            let move_else = (!otherwise.is_empty()).then_some(b);
            for (branch, sites) in [then, otherwise].into_iter().enumerate() {
                let hidden = [fine, coarse, none].map(|value| value != (branch == 0));
                for site in sites {
                    let combined = hidden_sites.entry(site).or_default();
                    for (result, hide) in combined.iter_mut().zip(hidden) {
                        *result |= hide;
                    }
                }
            }
            visibility.push((id, move_else));
        }
    }
    for (site, hidden) in hidden_sites {
        sheet.hide(site, hidden);
    }

    let [baked, ..] = inputs.derives;
    if lowered.is_empty() && visibility.is_empty() {
        return sheet;
    }
    for (binding, value) in lowered {
        let code = literal(plan, &value);
        plan.bindings.to_mut()[binding as usize].expr = code;
    }
    if !visibility.is_empty() {
        mount_visible_arms(plan, visibility);
    }
    bake_unused_derives(plan, baked);
    sheet
}

// Holding an invisible branch in the DOM is safe only for presentation
// without local state, events, network effects, IDs or dynamic content.
fn passive(
    plan: &Plan,
    inputs: &Inputs,
    lowered: &BTreeMap<u32, Value>,
    arm: ArmsId,
    parent: Option<NodesId>,
    mut roots: Option<&mut Vec<u32>>,
) -> bool {
    if parent.is_none()
        && (plan.slots.iter().any(|row| row.owner == Some(arm))
            || plan.derives.iter().any(|row| row.owner == Some(arm)))
    {
        return false;
    }
    for (site, node) in plan.nodes_at(parent, Some(arm)) {
        let safe = node.handlers.is_empty()
            && node.surface.is_none()
            && matches!(
                NodeType::from_wire(node.node_type),
                Some(NodeType::View | NodeType::Text)
            )
            && node.bindings.iter().all(|id| {
                let binding = plan.binding(id);
                (binding.kind != BindingKind::Prop || binding.id != PropId::Id as u16)
                    && (lowered.contains_key(&id.0)
                        || exact_plan::bytecode::is_literal(plan, plan.code(binding.expr)))
            });
        let site = NodesId(site as u32);
        if !safe || !passive(plan, inputs, lowered, arm, Some(site), None) {
            return false;
        }
        if let Some(roots) = roots.as_deref_mut() {
            roots.push(site.0);
        }
    }
    for (_, region) in plan.regions_at(parent, Some(arm)) {
        let constant = exact_plan::bytecode::is_literal(plan, plan.code(region.subject));
        if region.kind != RegionKind::When || !(constant || inputs.read(region.subject).is_some()) {
            return false;
        }
        for child in region.arms.iter() {
            if !passive(plan, inputs, lowered, child, None, roots.as_deref_mut()) {
                return false;
            }
        }
    }
    true
}

// Keep the arm scopes and node indices. Each former else arm moves to a
// second always-present region immediately after its sibling.
fn mount_visible_arms(plan: &mut exact_plan::Plan, visibility: Vec<(usize, Option<ArmsId>)>) {
    let yes = literal(plan, &Value::Bool(true));
    for region in &mut plan.regions {
        region.order *= 2;
    }
    let mut moved = BTreeMap::new();
    for (id, otherwise) in visibility {
        plan.regions[id].subject = yes;
        let Some(otherwise) = otherwise else { continue };
        let mut region = plan.regions[id].clone();
        region.order += 1;
        region.arms = exact_plan::ArmsRange {
            start: plan.arms.len() as u32,
            len: 2,
        };
        moved.insert(otherwise, ArmsId(region.arms.start));
        let owner = exact_plan::RegionsId(plan.regions.len() as u32);
        plan.regions.push(region);
        plan.arms.extend([
            exact_plan::ArmsRow { region: owner },
            exact_plan::ArmsRow { region: owner },
        ]);
    }
    let move_arm = |arm: &mut Option<ArmsId>| {
        if let Some(next) = arm.and_then(|id| moved.get(&id)) {
            *arm = Some(*next);
        }
    };
    for region in &mut plan.regions {
        move_arm(&mut region.arm);
    }
    for node in plan.nodes.to_mut() {
        node.order *= 2;
        move_arm(&mut node.arm);
    }
}

// Keep private comparisons at their original indices and release their
// platform dependency once their last executable reader was lowered to CSS.
fn bake_unused_derives(plan: &mut exact_plan::Plan, baked: Vec<Option<Value>>) {
    if baked.iter().all(Option::is_none) {
        return;
    }
    fn references(plan: &exact_plan::Plan, code: Code) -> impl Iterator<Item = usize> + '_ {
        exact_plan::bytecode::instructions(plan.code(code))
            .flatten()
            .filter(|i| i.op == Op::LoadDerive)
            .map(|i| i.args[0] as usize)
    }
    let mut uses = vec![0; baked.len()];
    plan.each_code(&mut |code| {
        for id in references(plan, code) {
            uses[id] += 1;
        }
    });
    for (id, value) in baked.into_iter().enumerate().rev() {
        if let Some(value) = value.filter(|_| uses[id] == 0) {
            for called in references(plan, plan.derives[id].body) {
                uses[called] -= 1;
            }
            plan.derives[id].body = literal(plan, &value);
        }
    }
}

pub(crate) fn subscriber(plan: &Plan, reads: &Reads) -> Option<String> {
    use exact_plan_analysis::viewport_reads::Constant;

    if !reads.reads("pointer") || !declared(plan) {
        return None;
    }
    let compared = reads.media_for("pointer");
    let keywords = POINTERS.map(Pointer::keyword);
    let used = keywords
        .iter()
        .copied()
        .filter(|keyword| {
            compared.as_ref().is_none_or(|values| {
                values.iter().any(
                    |media| matches!(&media.constant, Constant::Str(value) if value == keyword),
                )
            })
        })
        .collect::<Vec<_>>();
    let fallback = keywords
        .iter()
        .find(|keyword| !used.contains(keyword))
        .unwrap_or(&"fine");
    let queries = used
        .iter()
        .map(|value| format!("['{value}',matchMedia('(pointer: {value})')]"))
        .collect::<Vec<_>>()
        .join(",");
    Some(format!(
        "const platformPointer=[{queries}];function platformPointerValue(){{return platformPointer.find(([,list])=>list.matches)?.[0]??'{fallback}'}}for(const [,list]of platformPointer)list.addEventListener('change',platformChanged);"
    ))
}

#[cfg(test)]
mod sizes {
    use super::*;
    const SOURCE: &str = include_str!("../tests/workloads/pressure.contract");

    fn sheet(source: &str) -> Sheet {
        let mut plan = contract::compile(source).unwrap();
        let mut sheet = Sheet::default();
        sheet.lower_sizes(&mut plan);
        sheet
    }

    #[test]
    fn viewport_size_rules_keep_other_size_reads_in_the_same_turn() {
        let original = "width=(viewport.width >= 840 ? 160 : 68)";
        let both = format!("{original} height=(viewport.height < 600 ? 40 : 80)");
        let sized = sheet(&SOURCE.replace(original, &both));
        assert_eq!(sized.styles.len(), 2);
        assert!(sized.css.contains("@media (height < 600px)"));
        assert!(sized.css.contains("@media (width >= 840px)"));
        for (from, to) in [
            ("as shape Viewport", "as shape Viewport else empty()"),
            ("text \"Sent\"", "text viewport.width.toString()"),
            (
                "text \"Sent\"",
                "text (viewport.height < 600 ? \"A\" : \"B\")",
            ),
            ("i == expanded ? 64", "viewport.width >= 840 ? 64"),
            ("? 160 : 68", "? current : 68"),
            ("viewport.width >= 840", "viewport.width + 1 >= 840"),
            ("viewport.width >= 840", "viewport.width >= 839.75"),
        ] {
            let changed = SOURCE.replace(from, to);
            assert_ne!(changed, SOURCE);
            let result = sheet(&changed);
            assert!(result.nodes.is_empty() && result.css.is_empty(), "{to}");
        }
    }
}
