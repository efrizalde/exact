//! The compiler supplies the grouped sheet. Its web publication reads the
//! neutral column and leaves adjacency and paint to the browser.

use crate::plan::Plan;
use exact_kernel_style::{
    generated::MetricValue,
    style::{
        metrics::{self, Column},
        relative::{self, Unit},
        roles,
    },
    ColorValue, NodeType, PropId, StyleId,
};
use exact_plan::{
    ArmsId, BindingKind, BindingsId, Code, NodesId, Opcode, RegionKind, StrId, Value,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fmt::Write,
};

pub(crate) const LIST: &str = "data-exact-list-style";
pub(crate) const ROW: &str = "data-exact-grouped-row";
pub(crate) const SYMBOL: &str = "data-exact-grouped-symbol";
const LOOK_PAST: usize = 2;

fn metric(text: &str) -> Option<MetricValue> {
    let metric = metrics::named(text).filter(|m| m.name.starts_with("grouped-"))?;
    Some(metrics::value(metric, Column::Neutral))
}

/// Specialize only the compiler's style operands. Shared bytecode and
/// authored strings keep their original entries.
pub(crate) fn neutral(plan: &mut exact_plan::Plan) {
    if !selected(plan) {
        return;
    }
    let mut resolved = BTreeMap::new();
    let mut bodies = HashMap::new();
    let mut removed = Vec::new();
    for index in 0..plan.bindings.len() {
        let b = plan.binding(BindingsId(index as u32));
        if b.kind != BindingKind::Style || b.written {
            continue;
        }
        let code = *bodies
            .entry(b.expr)
            .or_insert_with(|| specialize(plan, b.expr, &mut resolved));
        if let Some(code) = code {
            if code != b.expr {
                plan.bindings.to_mut()[index].expr = code;
            }
        } else {
            removed.push(index as u32);
        }
    }
    if !removed.is_empty() {
        let remap = |at| at - removed.partition_point(|&index| index < at) as u32;
        let ranges = plan
            .nodes
            .to_mut()
            .iter_mut()
            .map(|n| &mut n.bindings)
            .chain(plan.looks.iter_mut().map(|look| &mut look.bindings));
        for range in ranges {
            let start = remap(range.start);
            range.len = remap(range.start + range.len) - start;
            range.start = start;
        }
        let mut index = 0;
        plan.bindings.to_mut().retain(|_| {
            let kept = removed.binary_search(&index).is_err();
            index += 1;
            kept
        });
    }
}

// Walk backwards from returns through the joins that carry a value. A
// conditional jump consumes a condition, so its operands never reach here.
fn result_operands(
    ops: &[exact_plan::bytecode::Instruction],
) -> Vec<&exact_plan::bytecode::Instruction> {
    let mut needed = HashSet::new();
    let mut operands = Vec::new();
    let mut next = usize::MAX;
    for op in ops.iter().rev() {
        match op.op {
            Opcode::Return => {
                needed.insert(op.pc);
            }
            Opcode::Jump => {
                if needed.contains(&(op.args[0] as usize)) {
                    needed.insert(op.pc);
                }
            }
            Opcode::DropLocal if needed.contains(&next) => {
                needed.insert(op.pc);
            }
            _ if needed.contains(&next) => operands.push(op),
            _ => {}
        }
        next = op.pc;
    }
    operands
}

fn specialize(
    plan: &mut exact_plan::Plan,
    code: Code,
    strings: &mut BTreeMap<StrId, StrId>,
) -> Option<Code> {
    let ops = exact_plan::bytecode::instructions(&plan.code_at(code))
        .collect::<Result<Vec<_>, _>>()
        .expect("compiled style bytecode");
    let changes = result_operands(&ops)
        .into_iter()
        .filter(|op| op.op == Opcode::Str)
        .filter_map(|op| {
            let id = StrId(op.args[0] as u32);
            Some((op.pc, (id, metric(plan.str(id))?)))
        })
        .collect::<BTreeMap<_, _>>();
    if changes.is_empty() {
        return Some(code);
    }
    // An unset sheet row has no declaration in either projection.
    if matches!(ops.as_slice(), [value, end] if end.op == Opcode::Return
        && matches!(changes.get(&value.pc), Some((_, MetricValue::Text("unset")))))
    {
        return None;
    }
    let offset = plan.code_len() as u32;
    let original = plan.code_at(code).to_vec();
    // Replacing a string operand with a number grows that instruction by
    // four bytes. Move the targets in the copied body by the same amount.
    let numbers = changes
        .iter()
        .filter_map(|(&pc, (_, v))| matches!(v, MetricValue::Number(_)).then_some(pc))
        .collect::<Vec<_>>();
    let moved = |pc: usize| pc as u32 + 4 * numbers.partition_point(|&at| at < pc) as u32;
    let mut body = Vec::<u8>::new();
    for (i, op) in ops.iter().enumerate() {
        let next = ops.get(i + 1).map_or(original.len(), |next| next.pc);
        let mut asm = exact_plan::asm::Asm::new();
        if let Some(&(id, value)) = changes.get(&op.pc) {
            match value {
                MetricValue::Number(n) => {
                    asm.number(n);
                }
                MetricValue::Text(text) => {
                    let id = *strings.entry(id).or_insert_with(|| {
                        let new = StrId(plan.strings.len() as u32);
                        plan.strings.push(css_length(text));
                        new
                    });
                    asm.str(id);
                }
                MetricValue::Em(_) | MetricValue::Rem(_) => {
                    unreachable!("style metric units are CSS text")
                }
            }
            let bytes = asm.finish();
            body.extend(&bytes[..bytes.len() - 1]);
        } else if matches!(
            op.op,
            Opcode::Jump | Opcode::JumpIfFalse | Opcode::JumpIfNone | Opcode::Map | Opcode::Filter
        ) {
            asm.op(
                op.op,
                &[exact_plan::asm::Arg::U32(moved(op.args[0] as usize))],
            );
            let bytes = asm.finish();
            body.extend(&bytes[..bytes.len() - 1]);
        } else {
            body.extend(&original[op.pc..next]);
        }
    }
    let len = body.len() as u32;
    plan.code_mut().extend(body);
    Some(Code { offset, len })
}

fn is_prop(binding: &exact_plan::BindingsRow, id: PropId) -> bool {
    binding.kind == BindingKind::Prop && binding.id == id as u16
}

fn says(plan: &Plan, node: &exact_plan::NodesRow, ids: &[StyleId]) -> bool {
    node.bindings.iter().map(|id| plan.binding(id)).any(|b| {
        b.kind == BindingKind::Style && b.written && ids.iter().any(|&id| id as u16 == b.id)
    })
}

fn top(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    says(
        plan,
        node,
        &[StyleId::BorderWidthTop, StyleId::BorderStyleTop],
    )
}

fn bottom(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    says(
        plan,
        node,
        &[
            StyleId::BorderWidthBottom,
            StyleId::BorderStyleBottom,
            StyleId::BackgroundImage,
        ],
    )
}

fn css_length(text: &str) -> String {
    match relative::named_length(text) {
        Some(unit @ Unit::Ramp(_)) => {
            let medium = relative::MEDIUM;
            let amount = unit.basis(medium, medium, 1.0, &Default::default()) / medium;
            format!("{amount}rem")
        }
        _ => text.to_owned(),
    }
}

fn length_metric(name: &str) -> String {
    match metric(name) {
        Some(MetricValue::Number(n)) => format!("{n}px"),
        Some(MetricValue::Text(text)) => css_length(text),
        _ => unreachable!("the grouped length is in the neutral sheet"),
    }
}

fn symbol(plan: &Plan, site: usize, source: &str) -> Option<(NodesId, &'static str)> {
    let row = plan.node(NodesId(site as u32));
    let name = source.strip_prefix("symbol:")?.trim_start_matches("sf/");
    let owner = parent(plan, row.parent, row.arm)?;
    if !marked(plan, &plan.node(owner)) {
        return None;
    }
    if matches!(
        name,
        "forward-chevron" | "chevron.forward" | "chevron.right" | "checkmark"
    ) {
        return Some((owner, "accessory"));
    }
    (!says(
        plan,
        &row,
        &[StyleId::Width, StyleId::Height, StyleId::ObjectFit],
    ))
    .then_some((owner, "lead"))
}

pub(crate) fn symbol_mark(
    plan: &Plan,
    site: usize,
    source: &str,
) -> Option<(&'static str, &'static str)> {
    symbol(plan, site, source).map(|(_, kind)| (SYMBOL, kind))
}

fn leading_rows(plan: &Plan) -> BTreeSet<NodesId> {
    plan.nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n.node_type == NodeType::Image as u8 && crate::regions::included(plan, n.parent, n.arm)
        })
        .filter_map(|(site, _)| {
            let source = crate::projection::props::literal(plan, site, PropId::ImageSource)?;
            let (owner, kind) = symbol(plan, site, &source)?;
            (kind == "lead").then_some(owner)
        })
        .collect()
}

fn fixed_length(plan: &Plan, node: &exact_plan::NodesRow, id: StyleId) -> Option<String> {
    let Some(binding) = crate::mode::style(plan, node, id) else {
        return Some(String::new());
    };
    let scope = crate::projection::props::site_scope(plan, node.parent, node.arm);
    let value = crate::expr::constant(plan, binding.expr, &scope)?;
    if value.as_str() == Some("unset") {
        return Some("0px".into());
    }
    let styles = if id == StyleId::ColumnGap {
        let (styles, tokens) = crate::mode::read(plan, &binding, &value, 0).ok()?;
        if !tokens.is_empty() {
            return None;
        }
        styles
    } else {
        let mut styles = exact_kernel_style::StyleProps::default();
        exact_plan_kernel_helpers::bridge::set_binding_style(&mut styles, &binding, &value, plan)
            .ok()?;
        styles
    };
    let declaration = crate::projection::styles::declaration(&styles, id, plan).ok()?;
    let value = declaration
        .strip_prefix(crate::projection::styles::css_name(id))?
        .strip_prefix(':')?
        .strip_suffix(';')?;
    // A percentage and a background offset use different bases.
    (!value.contains('%')).then(|| value.into())
}

fn padding_bottom(plan: &Plan, node: &exact_plan::NodesRow) -> Option<String> {
    fixed_length(plan, node, StyleId::PaddingBottom).map(|value| {
        if value == "0px" {
            String::new()
        } else {
            value
        }
    })
}

pub(crate) fn row(plan: &Plan, site: usize) -> String {
    let site = NodesId(site as u32);
    let node = plan.node(site);
    let padding = padding_bottom(plan, &node)
        .filter(|value| !value.is_empty())
        .map(|_| format!("p{}", site.0));
    let gap = says(plan, &node, &[StyleId::ColumnGap]).then(|| format!("g{}", site.0));
    [
        top(plan, &node).then_some("top"),
        bottom(plan, &node).then_some("bottom"),
        padding.as_deref(),
        gap.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ")
}

fn separator_color() -> String {
    let role = match metric("-exact-grouped-separator") {
        Some(MetricValue::Text(role)) => {
            roles::role(role).expect("the separator names a color role")
        }
        _ => unreachable!("the neutral separator reads a color role"),
    };
    let ColorValue::LightDark(light, dark) = roles::role_pair(role, roles::Column::Neutral) else {
        unreachable!("the separator has ink in both schemes");
    };
    let ink = |color: exact_kernel_style::Color| {
        let alpha = (color.0 & 255) as f64 * 100.0 / 255.0;
        format!("color-mix(in srgb,CanvasText {alpha:.3}%,transparent)")
    };
    format!("light-dark({},{})", ink(light), ink(dark))
}

pub(crate) fn selected(plan: &exact_plan::Plan) -> bool {
    plan.bindings.iter().any(|b| is_prop(&b, PropId::ListStyle))
}

pub(crate) fn document_sheet(
    plan: &Plan,
    runner: &exact_core_engine::DevStyleSnapshot,
    changes_route: bool,
) -> String {
    let mut document = Plan::new(plan);
    let mut arms = if plan.router.is_some() && !changes_route {
        crate::regions::selection(plan, runner)
    } else {
        BTreeMap::new()
    };
    for (id, region) in plan.regions.iter().enumerate() {
        if !matches!(region.kind, RegionKind::When | RegionKind::Match)
            || arms.contains_key(&(id as u32))
        {
            continue;
        }
        let scope = crate::projection::props::site_scope(&document, region.parent, region.arm);
        let selected = match (
            region.kind,
            crate::expr::constant(&document, region.subject, &scope),
        ) {
            (RegionKind::When, Some(Value::Bool(on))) => usize::from(!on),
            (RegionKind::Match, Some(Value::Option(value))) => usize::from(value.is_none()),
            _ => continue,
        };
        arms.insert(id as u32, selected);
    }
    document.facts.route_arms = (!arms.is_empty()).then_some(arms);
    stylesheet(&document)
}

fn stylesheet(plan: &Plan) -> String {
    let styles = plan
        .nodes
        .iter()
        .filter(|n| crate::regions::included(plan, n.parent, n.arm))
        .flat_map(|n| n.bindings.iter())
        .map(|id| plan.binding(id))
        .filter(|b| is_prop(b, PropId::ListStyle))
        .map(|b| {
            crate::routes::split::literal_value(plan, b.expr)
                .expect("the compiler emits a literal list style")
        })
        .collect::<BTreeSet<_>>();
    if styles.is_empty() {
        return String::new();
    }

    let list = styles
        .iter()
        .map(|s| format!("[{LIST}=\"{s}\"]"))
        .collect::<Vec<_>>()
        .join(",");
    let list = format!(":is({list})");
    let card = format!("{list}>section>div");
    let hidden = ":is([style*='display:none;'],[style*='display: none;'])";
    let shown = format!(":not({hidden})");
    let color = separator_color();
    let mut css = format!(
        "{list}{{--exact-background:Canvas;--exact-label:CanvasText;--exact-secondary-label:color-mix(in srgb,CanvasText 72%,Canvas);--exact-tertiary-label:GrayText;--exact-separator:{color}}}"
    );
    if styles.contains("inset-grouped") {
        let inset = format!("[{LIST}=inset-grouped]>section>div");
        let Some(MetricValue::Number(radius)) = metric("-exact-grouped-card-radius") else {
            unreachable!("the neutral inset surface has a radius");
        };
        write!(css, "{inset}:empty{{border-style:none!important}}").unwrap();
        write!(css, "@supports(corner-shape:superellipse(2)){{{inset}:has(>[{ROW}]){{border-radius:calc({radius}px * 1.52)!important;corner-shape:superellipse(1.6)}}}}").unwrap();
    }
    let cards = cards(plan);
    if cards.is_empty() {
        return css;
    }
    let row = format!("{card}>[{ROW}]");
    let mut eligible =
        format!("{row}{shown}:not([{ROW}~=bottom],[aria-hidden=true]):has(~{shown})");
    let included = |n: &exact_plan::NodesRow| crate::regions::included(plan, n.parent, n.arm);
    if plan.nodes.iter().any(|n| {
        included(&n)
            && parent(plan, n.parent, n.arm).is_some_and(|p| cards.contains(&p))
            && top(plan, &n)
    }) {
        let skip = (0..=LOOK_PAST).map(|n| {
            format!(r#"{}+{shown}:is([{ROW}~=top],:not([{ROW}]):is([style*="border-top-width:"],[style*="border-top-style:"]))"#, format!("+{hidden}").repeat(n))
        }).collect::<Vec<_>>().join(",");
        write!(eligible, ":not(:has({skip}))").unwrap();
    }
    // Direction follows the document and the inline style projection.
    for (dir, x, sign) in [("ltr", 0, 1), ("rtl", 100, -1)] {
        write!(css, ":where([dir={dir}],[dir=auto]:dir({dir})){{--exact-separator-origin:{x}%;--exact-separator-sign:{sign}}}").unwrap();
    }
    if plan
        .nodes
        .iter()
        .any(|n| included(&n) && crate::mode::style(plan, &n, StyleId::Direction).is_some())
    {
        for (dir, x, sign) in [("ltr", 0, 1), ("rtl", 100, -1)] {
            write!(css, ":where([style^='direction:{dir};'],[style*=';direction:{dir};']){{--exact-separator-origin:{x}%;--exact-separator-sign:{sign}}}").unwrap();
        }
    }
    // The content box resolves the inline inset, including percentages.
    // The last background layer preserves the row's background colour clip.
    write!(
        css,
        "{eligible}{{background-image:linear-gradient(var(--exact-separator),var(--exact-separator)),none!important;\
         background-origin:content-box,padding-box!important;background-clip:padding-box,border-box!important;\
         background-size:calc(100% + 100vw) 1px,auto!important;background-repeat:no-repeat!important;\
         background-position:calc(var(--exact-separator-origin,0%) + var(--exact-separator-sign,1) * var(--exact-separator-lead,0px)) \
         calc(100% + var(--exact-separator-bottom,0px)),0 0!important}}"
    ).unwrap();

    let mut offsets = false;
    for (site, node) in plan.nodes.iter().enumerate() {
        if !included(&node) {
            continue;
        }
        if marked(plan, &node) {
            if let Some(value) = padding_bottom(plan, &node).filter(|value| !value.is_empty()) {
                if !offsets {
                    write!(css, "{row}{{--exact-separator-bottom:0px}}").unwrap();
                    offsets = true;
                }
                write!(
                    css,
                    "{row}[{ROW}~=p{site}]{{--exact-separator-bottom:{value}}}"
                )
                .unwrap();
            }
        }
    }
    let symbols = leading_rows(plan);
    if !symbols.is_empty() {
        let leading = format!("{eligible}:has(>[{SYMBOL}=lead]:nth-child(1 of {shown})):has(>:nth-child(2 of {shown}:not([{SYMBOL}=accessory])))");
        let width = length_metric("-exact-grouped-symbol-width");
        let gap = length_metric("-exact-grouped-row-gap");
        let margin = length_metric("-exact-grouped-symbol-gap");
        write!(css, "{row}{{--exact-separator-lead:0px}}{leading}{{--exact-separator-lead:calc({width} + {gap} + {margin})}}").unwrap();
        for site in symbols {
            let node = plan.node(site);
            if says(plan, &node, &[StyleId::ColumnGap]) {
                if let Some(gap) = fixed_length(plan, &node, StyleId::ColumnGap) {
                    write!(css, "{leading}[{ROW}~=g{}]{{--exact-separator-lead:calc({width} + {gap} + {margin})}}", site.0).unwrap();
                }
            }
        }
    }

    css
}

fn marked(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    node.bindings
        .iter()
        .any(|id| is_prop(&plan.binding(id), PropId::GroupedRowSeparator))
}

fn parent(plan: &Plan, mut node: Option<NodesId>, mut arm: Option<ArmsId>) -> Option<NodesId> {
    while node.is_none() {
        let region = plan.region(plan.arm(arm?).region);
        node = region.parent;
        arm = region.arm;
    }
    node
}

fn cards(plan: &Plan) -> BTreeSet<NodesId> {
    plan.nodes
        .iter()
        .filter(|n| crate::regions::included(plan, n.parent, n.arm) && marked(plan, n))
        .filter_map(|n| parent(plan, n.parent, n.arm))
        .collect()
}

#[derive(Default)]
pub(crate) struct PointerChecks {
    guards: BTreeMap<u32, Vec<(usize, Code)>>,
    always_shown: BTreeSet<u32>,
}

/// Read the display alternatives before the pointer lowerer bakes a default
/// value. Also keep the guard identities to detect rows hidden by media arms.
pub(crate) fn pointer_checks(plan: &exact_plan::Plan) -> PointerChecks {
    if !selected(plan) || !crate::viewport_pointer::declared(plan) {
        return PointerChecks::default();
    }
    let plan = Plan::new(plan);
    let cards = cards(&plan);
    let mut guards = BTreeMap::<u32, Vec<_>>::new();
    let mut always_shown = BTreeSet::new();
    for (site, node) in plan.nodes.iter().enumerate() {
        if !parent(&plan, node.parent, node.arm).is_some_and(|p| cards.contains(&p)) {
            continue;
        }
        let site = site as u32;
        if !visibility(&plan, &node).1 {
            always_shown.insert(site);
        }
        let mut arm = node.arm.filter(|_| node.parent.is_none());
        while let Some(id) = arm {
            let guard = plan.arm(id).region;
            let region = plan.region(guard);
            if region.kind == RegionKind::When {
                guards
                    .entry(site)
                    .or_default()
                    .push((guard.0 as usize, region.subject));
            }
            arm = region.arm.filter(|_| region.parent.is_none());
        }
    }
    PointerChecks {
        guards,
        always_shown,
    }
}

fn visibility(plan: &Plan, node: &exact_plan::NodesRow) -> (bool, bool) {
    let Some(display) = crate::mode::style(plan, node, StyleId::Display) else {
        return (true, false);
    };
    let hidden = |text: &str| text.trim().eq_ignore_ascii_case("none");
    let scope = crate::projection::props::site_scope(plan, node.parent, node.arm);
    if let Some(value) = crate::expr::constant(plan, display.expr, &scope) {
        let hides = value.as_str().is_some_and(hidden);
        return (!hides, hides);
    }
    let mut shown = false;
    let mut can_hide = false;
    if crate::expr::finite(plan, display.expr, &scope, &mut |value| {
        if value.as_str().is_some_and(hidden) {
            can_hide = true;
        } else {
            shown = true;
        }
        Ok(String::new())
    })
    .is_ok()
    {
        return (shown, can_hide);
    }
    // Some presentation-only inputs are consumed by the pointer lowerer.
    // Direct literals at the value's joins still establish the alternatives.
    let ops = exact_plan::bytecode::instructions(plan.code(display.expr))
        .collect::<Result<Vec<_>, _>>()
        .expect("compiled display bytecode");
    let leaves = result_operands(&ops);
    if !leaves.is_empty() && leaves.iter().all(|op| op.op == Opcode::Str) {
        let values = leaves
            .iter()
            .map(|op| hidden(plan.str(StrId(op.args[0] as u32))));
        return (
            values.clone().any(|hide| !hide),
            values.into_iter().any(|hide| hide),
        );
    }
    (true, true)
}

fn refuse(
    census: &mut crate::census::Census,
    map: &contract::SourceMap,
    app: &std::path::Path,
    site: usize,
    message: &str,
    fix: &str,
) {
    let mut diagnostic = crate::diagnostic::refusal(crate::diagnostic::STATIC, message, fix);
    diagnostic.range = crate::provenance::range(map, site, app).ok();
    census.refuse_unmapped_node(Some(NodesId(site as u32)), diagnostic);
}

pub(crate) fn admit(
    plan: &Plan,
    map: &contract::SourceMap,
    app: &std::path::Path,
    census: &mut crate::census::Census,
    pointer: &PointerChecks,
) {
    if !selected(plan) {
        return;
    }
    let cards = cards(plan);
    let mut media = BTreeMap::new();
    for (site, node) in plan.nodes.iter().enumerate() {
        let Some(card) = parent(plan, node.parent, node.arm).filter(|p| cards.contains(p)) else {
            continue;
        };
        let marker = site as u32;
        let can_hide = census.pointer.style(marker, StyleId::Display)
            && !pointer.always_shown.contains(&marker);
        let has_media_arm = census.pointer.marks(marker)
            && pointer.guards.get(&marker).is_some_and(|guards| {
                guards
                    .iter()
                    .any(|&(guard, before)| plan.regions[guard].subject != before)
            });
        if can_hide || has_media_arm {
            media.entry(card).or_insert(site);
        }
    }
    for site in media.into_values() {
        refuse(census, map, app, site,
            "groupedListMediaVisibility: a pointer media rule controls row visibility inside this card",
            "Move the pointer condition to a separate grouped section",
        );
    }
    for (site, node) in plan
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| marked(plan, node) && !bottom(plan, node))
    {
        if node.node_type == NodeType::Image as u8
            && !crate::projection::props::literal(plan, site, PropId::ImageSource)
                .is_some_and(|source| source.starts_with("symbol:"))
        {
            refuse(
                census,
                map,
                app,
                site,
                "groupedListReplacedRow: the separator under a raster image needs a row box",
                "Wrap the image in a row, or give it an authored bottom edge",
            );
        } else if padding_bottom(plan, &node).is_none() {
            refuse(
                census,
                map,
                app,
                site,
                "groupedListSeparatorPadding: a separator needs a fixed block-end padding length",
                "Give the row a fixed bottom inset or an authored bottom edge",
            );
        }
    }
    for site in leading_rows(plan) {
        let node = plan.node(site);
        if !bottom(plan, &node)
            && says(plan, &node, &[StyleId::ColumnGap])
            && (census.pointer.style(site.0, StyleId::ColumnGap)
                || fixed_length(plan, &node, StyleId::ColumnGap).is_none())
        {
            refuse(
                census,
                map,
                app,
                site.0 as usize,
                "groupedListSeparatorGap: a separator after a leading symbol needs a fixed column gap",
                "Give the row a literal column gap or an authored bottom edge",
            );
        }
    }
    for card in cards {
        if let Err(site) = runs(plan, Some(card), None, 0) {
            refuse_edge(census, map, app, site);
        }
    }
}

fn refuse_edge(
    census: &mut crate::census::Census,
    map: &contract::SourceMap,
    app: &std::path::Path,
    site: usize,
) {
    refuse(census, map, app, site,
        "groupedListNextShownEdge: three or more potentially hidden rows separate this authored top edge from its preceding row",
        "Give the edge to the row above, or show the rows in a separate section",
    );
}

/// A bit per possible length of the hidden run after a separating row.
/// The final bit includes all runs longer than the selector can express.
fn runs(
    plan: &Plan,
    card: Option<NodesId>,
    arm: Option<ArmsId>,
    mut state: u8,
) -> Result<u8, usize> {
    const LONG: u8 = 1 << (LOOK_PAST + 1);
    let nodes = plan
        .nodes_at(card, arm)
        .map(|(site, node)| (node.order, site, true));
    let regions = plan
        .regions_at(card, arm)
        .map(|(site, region)| (region.order, site, false));
    let mut children = nodes.chain(regions).collect::<Vec<_>>();
    children.sort_unstable();
    for (_, site, node) in children {
        if node {
            let row = plan.node(NodesId(site as u32));
            let (can_show, can_hide) = visibility(plan, &row);
            if can_show && state & LONG != 0 && top(plan, &row) {
                return Err(site);
            }
            state = if can_hide {
                ((state << 1) & (2 * LONG - 1)) | (state & LONG)
            } else {
                0
            };
            let aria_hidden =
                crate::projection::props::binding(plan, site, PropId::AccessibilityElementsHidden)
                    .and_then(|b| crate::expr::constant(plan, b.expr, &Default::default()))
                    == Some(Value::Bool(true));
            if can_show && marked(plan, &row) && !bottom(plan, &row) && !aria_hidden {
                state |= 1;
            }
        } else {
            let region = &plan.regions[site];
            let constant = crate::expr::constant(plan, region.subject, &Default::default());
            let selected = match (&constant, region.kind) {
                (Some(Value::Bool(on)), RegionKind::When) => Some(usize::from(!on)),
                (Some(Value::Option(value)), RegionKind::Match) => {
                    Some(usize::from(value.is_none()))
                }
                _ => None,
            };
            let apply = |state| {
                region
                    .arms
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| selected.is_none_or(|n| *index == n))
                    .try_fold(0, |after, (_, arm)| {
                        runs(plan, None, Some(arm), state).map(|next| after | next)
                    })
            };
            if region.kind != RegionKind::Each {
                state = apply(state)?;
            } else if let Some(Value::List(items)) = constant {
                for _ in 0..items.len() {
                    let next = apply(state)?;
                    if next == state {
                        break;
                    }
                    state = next;
                }
            } else {
                loop {
                    let next = state | apply(state)?;
                    if next == state {
                        break;
                    }
                    state = next;
                }
            }
        }
    }
    Ok(state)
}
