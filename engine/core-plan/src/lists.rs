//! List constructs selected by the product mask.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
pub(crate) mod cells;
use super::support::{Lower, LIST_SUPPORT};

#[inline(never)]
pub(super) fn lookup(key: &str) -> Option<Lower> {
    LIST_SUPPORT
        .iter()
        .find(|row| row.0 == key)
        .map(|row| row.1)
}

use crate::code::{Scan, Value as Literal};
use crate::vocab::{NodeType, PropId, StyleId};
use crate::{AdmissionHost, AdmissionSite};
use alloc::{collections::BTreeSet, rc::Rc};
use exact_plan::{ArmsId, BindingKind, BindingsRow, EventKind, NodesId, Plan, RegionKind, Value};
mod margin;
use margin::Margin;

/// Keyed collection geometry. Only a selected window links it.
#[allow(dead_code)]
pub(crate) mod index {
    include!("lists/index/geometry.rs");
}

pub const EXTENT: &str = "list.extent-range. Reduce the number or height of list rows so their total fits the signed 1/64-point layout range.";

/// Synthetic view declaration shared by the row wrappers and unmounted spacers.
pub const VIEW: u32 = u32::MAX;

pub fn uses_window(p: &Plan) -> bool {
    p.bindings.iter().any(|b| {
        option(&b, PropId::Virtualized) && crate::literal_value(p, &b) == Some(Value::Bool(true))
    })
}

/// Every windowed list can move its visible key when rows are edited or measured
/// (LLP 1172.002.001 D1).
pub fn places(p: &Plan) -> bool {
    uses_window(p)
}

/// Whether a windowed list opens at its end.
pub fn starts_at_end(p: &Plan) -> bool {
    (0..p.nodes.len()).map(|i| NodesId(i as u32)).any(|id| {
        let follow = Follow::Check(crate::code::boolean_choice::<true>, exact_core_eval::lower);
        enabled(p, id)
            && Options::read(p, id, AdmissionHost::CURRENT, follow).is_ok_and(|o| o.start_end)
    })
}

fn option(b: &BindingsRow, id: PropId) -> bool {
    b.kind == BindingKind::Prop && b.id == id as u16
}

/// Whether `host` applies a list's placement requests, and so opens a list at its end
/// (LLP 1172.002.001). Admission follows the consumer: other hosts refuse `scroll-start="end"`.
pub(crate) fn places_end(host: AdmissionHost) -> bool {
    // Fork slice (koko-windows-host): the shared display host
    // opens a `scroll-start="end"` list at its end and follows
    // growth while it sits there, so Windows places the end too.
    matches!(host, AdmissionHost::UIKit | AdmissionHost::Windows)
}

#[inline(always)]
fn window_policy_gap(p: &Plan, b: &BindingsRow, end: bool) -> Option<&'static str> {
    let literal = || match Scan::default().literal(p.code(b.expr)) {
        Ok(Literal::Str(id)) => Some(p.str(id)),
        _ => None,
    };
    if b.kind == BindingKind::Style && b.id == StyleId::Display as u16 {
        return (literal() != Some("block")).then_some("list.window-axis");
    }
    if option(b, PropId::ScrollStart) {
        return match literal() {
            Some("start") => None,
            Some("end") if end => None,
            _ => Some("list.window-policy"),
        };
    }
    (option(b, PropId::ScrollRestoration)
        || option(b, PropId::KeepMounted)
        || option(b, PropId::EstimatedItemWidth))
    .then_some("list.window-policy")
}

pub(crate) fn owned_option(b: &BindingsRow) -> bool {
    [
        PropId::Virtualized,
        PropId::InitialItemCount,
        PropId::ReachMargin,
        PropId::ScrollFollowEnd,
    ]
    .into_iter()
    .any(|id| option(b, id))
}

fn bindings(p: &Plan, id: NodesId) -> impl Iterator<Item = BindingsRow> + '_ {
    binding_sites(p, id).map(|(_, binding)| binding)
}

fn binding_sites(p: &Plan, id: NodesId) -> impl Iterator<Item = (AdmissionSite, BindingsRow)> + '_ {
    p.node(id)
        .bindings
        .iter()
        .map(|id| (AdmissionSite::Binding(id), p.binding(id)))
}

// Keep the inset test inside the selected list paths in release products.
#[inline(always)]
fn unsupported_window_inset(p: &Plan, b: &BindingsRow) -> bool {
    use StyleId::{ColumnGap, PaddingBottom, PaddingLeft, PaddingRight, PaddingTop, RowGap};
    if b.kind != BindingKind::Style || !b.written {
        return false;
    }
    let horizontal_padding = match StyleId::from_bit(u32::from(b.id)) {
        Some(PaddingLeft | PaddingRight) => true,
        Some(PaddingTop | PaddingBottom | RowGap | ColumnGap) => false,
        _ => return false,
    };
    match Scan::default().literal(p.code(b.expr)) {
        Ok(Literal::Number(n)) => n != 0.,
        Ok(Literal::Str(id)) => match p.str(id) {
            "0" | "0px" | "normal" => false,
            "0%" => !horizontal_padding,
            _ => true,
        },
        _ => true,
    }
}

/// Whether a virtualized list uses container insets, a non-block axis, or a window policy
/// outside the windowed fast path (rendered eagerly on contextual hosts).
pub(crate) fn fallback_eager(p: &Plan, id: NodesId, links: &crate::Links) -> bool {
    let hostless = links.regions.is_some_and(|r| r.hostless_lists());
    let end = hostless || places_end(AdmissionHost::CURRENT);
    bindings(p, id)
        .any(|b| window_policy_gap(p, &b, end).is_some() || unsupported_window_inset(p, &b))
}

pub(crate) fn enabled(p: &Plan, id: NodesId) -> bool {
    p.node(id).node_type == NodeType::List as u8
        && bindings(p, id).any(|b| {
            option(&b, PropId::Virtualized)
                && crate::literal_value(p, &b) == Some(Value::Bool(true))
        })
}

pub(crate) struct FollowReader {
    pub body: Rc<[exact_core_eval::Step]>,
    pub reads: BTreeSet<usize>,
}

/// Admission proves the expression in the list's scope. A mounted window
/// shares the admitted body with other occurrences in the same session.
pub(crate) enum Follow<'a> {
    Check(
        fn(&Plan, Option<ArmsId>, &BindingsRow) -> bool,
        crate::BodyLink,
    ),
    Mount(&'a exact_core_regions::mounted::Bodies),
}

#[derive(Clone)]
pub(crate) struct Options {
    pub estimate: f64,
    pub initial: usize,
    pub margin: Margin,
    pub follow_end: bool,
    pub follow_reader: Option<Rc<FollowReader>>,
    /// `scroll-start="end"`, admitted only where a host places the list.
    pub start_end: bool,
}

fn estimate_expr(p: &Plan, expr: exact_plan::Code) -> Result<exact_plan::Code, &'static str> {
    let Some(id) = crate::direct(p.code(expr), exact_plan::Opcode::LoadDerive) else {
        return Ok(expr);
    };
    let row = p.derives.get(id as usize).ok_or("list.estimate")?;
    // A component argument can override the body of an at-read derive.
    if row.unsettled || p.type_(row.ty).kind != exact_plan::TypeKind::Number {
        return Err("list.estimate");
    }
    Ok(row.body)
}

impl Options {
    pub fn read(
        p: &Plan,
        id: NodesId,
        host: AdmissionHost,
        follow: Follow<'_>,
    ) -> Result<Self, &'static str> {
        use PropId::{
            EstimatedItemHeight, InitialItemCount, ReachMargin, ScrollFollowEnd, ScrollStart,
        };

        let mut estimate = 32.0;
        let mut initial = None;
        let mut margin = Margin::default();
        let mut follow_end = false;
        let mut follow_reader = None;
        let mut start_end = false;
        for b in bindings(p, id).filter(|b| b.kind == BindingKind::Prop) {
            let Some(prop) = PropId::from_wire(b.id) else {
                continue;
            };
            let expr = match prop {
                EstimatedItemHeight => estimate_expr(p, b.expr)?,
                InitialItemCount | ReachMargin | ScrollFollowEnd | ScrollStart => b.expr,
                _ => continue,
            };
            match (prop, Scan::default().literal(p.code(expr))) {
                (EstimatedItemHeight, Ok(Literal::Number(n))) if n.is_finite() && n > 0.0 => {
                    let units = n * 64.;
                    if !crate::vocab::f64_fract_is_zero(units) || units > f64::from(i32::MAX) {
                        return Err("list.estimate-precision");
                    }
                    estimate = n;
                }
                (EstimatedItemHeight, _) => return Err("list.estimate"),
                (InitialItemCount, Ok(Literal::Number(n)))
                    if crate::vocab::f64_fract_is_zero(n) && (1.0..=64.0).contains(&n) =>
                {
                    initial = Some(n as usize);
                }
                (InitialItemCount, _) => return Err("list.initial-count"),
                (ReachMargin, Ok(Literal::Str(s))) => {
                    margin = Margin::parse(p.str(s)).ok_or("list.reach-margin")?;
                }
                (ReachMargin, _) => return Err("list.reach-margin"),
                (ScrollFollowEnd, Ok(Literal::Bool(flag))) => follow_end = flag,
                (ScrollFollowEnd, Err(_))
                    if host == AdmissionHost::AppKit
                        || host == AdmissionHost::Portable && !cfg!(target_family = "wasm") =>
                {
                    follow_reader = match follow {
                        Follow::Check(prove, lower) => {
                            if !prove(p, p.node(id).arm, &b) || lower(p.code(expr)).is_err() {
                                return Err("list.follow-end");
                            }
                            None
                        }
                        Follow::Mount(bodies) => Some(Rc::new(FollowReader {
                            body: bodies.resolve(p, expr).map_err(|_| "list.follow-end")?,
                            reads: BTreeSet::new(),
                        })),
                    };
                }
                (ScrollFollowEnd, _) => return Err("list.follow-end"),
                (ScrollStart, Ok(Literal::Str(s))) => start_end = p.str(s) == "end",
                _ => continue,
            }
        }
        Ok(Self {
            estimate,
            initial: initial.unwrap_or_else(|| {
                crate::vocab::f64_ceil(512.0 / estimate).clamp(1.0, 16.0) as usize
            }),
            margin,
            follow_end,
            follow_reader,
            start_end,
        })
    }
}

pub(crate) fn every_value(p: &Plan, b: &BindingsRow, allows: impl Fn(&Value) -> bool) -> bool {
    match crate::literal_value(p, b) {
        Some(v) => allows(&v),
        None => crate::code::closed_values(p, b, |v| allows(&v).then_some(())).is_some(),
    }
}

fn style(p: &Plan, id: NodesId, key: StyleId) -> Option<BindingsRow> {
    bindings(p, id).find(|b| b.kind == BindingKind::Style && b.id == key as u16)
}

fn fixed(v: &Value) -> Option<f64> {
    v.as_number()
        .or_else(|| v.as_str()?.strip_suffix("px")?.parse().ok())
}

fn horizontal_direction(p: &Plan, id: NodesId) -> bool {
    !style(p, id, StyleId::FlexDirection).is_some_and(|b| {
        every_value(p, &b, |v| {
            matches!(v.as_str(), Some("column" | "column-reverse"))
        })
    })
}

fn fixed_height(p: &Plan, id: NodesId) -> bool {
    style(p, id, StyleId::Height).is_some_and(|b| every_value(p, &b, |v| fixed(v).is_some()))
}

fn placed_by_parent(b: &BindingsRow) -> bool {
    !option(b, PropId::SemanticTag)
        && !option(b, PropId::Popover)
        && !option(b, PropId::NavigationKey)
        && !option(b, PropId::NavigationSplit)
}

fn block_binding<const COMPONENTS: bool>(p: &Plan, id: NodesId, b: &BindingsRow) -> bool {
    if b.kind == BindingKind::Prop {
        return placed_by_parent(b);
    }
    b.id != StyleId::Display as u16
        || local_values::<COMPONENTS>(p, id, b, |v| v.as_str() == Some("block"))
}

fn flow_block<const COMPONENTS: bool>(p: &Plan, id: NodesId) -> bool {
    matches!(
        NodeType::from_wire(p.node(id).node_type),
        Some(NodeType::View | NodeType::List)
    ) && !enabled(p, id)
        && bindings(p, id).all(|b| {
            if b.kind == BindingKind::Style {
                match StyleId::from_bit(b.id.into()) {
                    Some(StyleId::SafeArea) => return false,
                    Some(StyleId::PositionType) => {
                        return local_values::<COMPONENTS>(p, id, &b, |v| {
                            matches!(v.as_str(), Some("static" | "relative"))
                        })
                    }
                    _ => {}
                }
            }
            block_binding::<COMPONENTS>(p, id, &b)
        })
}

// A border style alone can consume the default width inside the declared height.
fn exact_block_heights<const COMPONENTS: bool>(p: &Plan, id: NodesId) -> Option<Vec<i32>> {
    use StyleId::*;
    let in_flow = match crate::sites::enclosing(p, id) {
        Some(outer) => flow_block::<COMPONENTS>(p, outer),
        // A component body or slot fill can mount in a flex container without a declared parent.
        None => p.node(id).arm.is_none(),
    };
    if !in_flow || !flow_block::<COMPONENTS>(p, id) {
        return None;
    }
    let mut heights = Vec::new();
    for b in bindings(p, id).filter(|b| b.kind == BindingKind::Style) {
        match StyleId::from_bit(b.id.into()) {
            Some(Height)
                if local_values::<COMPONENTS>(p, id, &b, |v| {
                    let Some(units) = layout_units(v) else {
                        return false;
                    };
                    heights.push(units);
                    true
                }) => {}
            Some(
                Height | MinHeight | MaxHeight | PaddingTop | PaddingBottom | BorderWidthTop
                | BorderWidthBottom | BorderStyleTop | BorderStyleBottom,
            ) => return None,
            _ => {}
        }
    }
    heights.sort_unstable();
    heights.dedup();
    (!heights.is_empty()).then_some(heights)
}

fn absolute(v: &Value) -> bool {
    v.as_str().is_none_or(|s| !s.contains('%'))
}

fn eager_height_value(v: &Value, bases: &[i32]) -> bool {
    if layout_units(v).is_some() {
        return true;
    }
    let Some(text) = v.as_str().and_then(|s| s.strip_suffix('%')) else {
        return false;
    };
    let Some(percent) = crate::computed::parse_css_number_open(text) else {
        return false;
    };
    let Some(bp) = exact_core::style_ir::literal::basis_points(text) else {
        return false;
    };
    // The baker stores the percentage in f32. Large adjacent hundredths can alias.
    if exact_num::roundtrip_basis_points(percent as f32) != Some(bp) {
        return false;
    }
    bases.iter().all(|&basis| {
        let product = i64::from(basis) * i64::from(bp);
        let units = product / 10_000;
        product % 10_000 == 0
            && units <= i64::from(i32::MAX)
            && f64::from(units as f32) == units as f64
    })
}

// With no other flex items or insets, the whole track is available to the fill.
fn full_column_height<const COMPONENTS: bool>(
    p: &Plan,
    id: NodesId,
    fixed_children: &impl Fn(usize, usize) -> bool,
) -> bool {
    use StyleId::*;
    let Some(track) = p.node(id).parent else {
        return false;
    };
    if !fixed_children(track.0 as usize, 1)
        || !fixed_children(id.0 as usize, 0)
        || !crate::sites::enclosing(p, track).is_some_and(|n| flow_block::<COMPONENTS>(p, n))
        || style(p, track, Display).is_none()
        || style(p, track, FlexDirection).is_none()
        || style(p, track, Height).is_none()
    {
        return false;
    }
    [track, id].into_iter().all(|node| {
        p.node(node).node_type == NodeType::View as u8
            && bindings(p, node).all(|b| {
                if b.kind == BindingKind::Prop {
                    return block_binding::<COMPONENTS>(p, node, &b);
                }
                let keyword =
                    |word| local_values::<COMPONENTS>(p, node, &b, |v| v.as_str() == Some(word));
                match StyleId::from_bit(b.id.into()) {
                    Some(Display) => keyword("flex"),
                    Some(FlexDirection) => keyword("column"),
                    Some(Height) if node == id => keyword("100%"),
                    Some(Height) => {
                        local_values::<COMPONENTS>(p, node, &b, |v| layout_units(v).is_some())
                    }
                    Some(PositionType) => keyword("static") || keyword("relative"),
                    Some(
                        SafeArea | MinHeight | MaxHeight | FlexBasis | MarginTop | MarginBottom
                        | PaddingTop | PaddingBottom | PaddingLeft | PaddingRight | BorderWidthTop
                        | BorderWidthBottom | BorderWidthLeft | BorderWidthRight | BorderStyleTop
                        | BorderStyleBottom | BorderStyleLeft | BorderStyleRight,
                    ) => false,
                    _ => true,
                }
            })
    })
}

fn exact_eager_height<const COMPONENTS: bool>(p: &Plan, id: NodesId) -> bool {
    use StyleId::*;
    if p.node(id).node_type != NodeType::View as u8 || !flow_block::<COMPONENTS>(p, id) {
        return false;
    }
    let Some(bases) = crate::sites::enclosing(p, id)
        .and_then(|parent| exact_block_heights::<COMPONENTS>(p, parent))
    else {
        return false;
    };
    // An implied limit can clamp the height between grid points.
    bindings(p, id)
        .filter(|b| b.kind == BindingKind::Style)
        .all(|b| match StyleId::from_bit(b.id.into()) {
            Some(Height) => {
                local_values::<COMPONENTS>(p, id, &b, |v| eager_height_value(v, &bases))
            }
            Some(MinHeight | MaxHeight) => {
                local_values::<COMPONENTS>(p, id, &b, |v| layout_units(v).is_some())
            }
            _ => true,
        })
}

fn indefinite_flex_row(p: &Plan, id: NodesId) -> bool {
    style(p, id, StyleId::Display)
        .is_some_and(|b| !every_value(p, &b, |v| v.as_str() != Some("flex")))
        && horizontal_direction(p, id)
        && !fixed_height(p, id)
}

fn single_row_template(p: &Plan, port: NodesId) -> Result<(ArmsId, NodesId), &'static str> {
    let mut content = p.regions.iter().filter(|r| r.parent == Some(port));
    let arm = content
        .next()
        .filter(|r| r.kind == RegionKind::Each && r.arms.len == 1)
        .and_then(|r| r.arms.iter().next())
        .ok_or("list.window-content")?;
    if content.next().is_some() || p.nodes.iter().any(|n| n.parent == Some(port)) {
        return Err("list.window-content");
    }
    let mut roots = p
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.arm == Some(arm) && n.parent.is_none());
    let (index, _) = roots.next().ok_or("list.row-root")?;
    if roots.next().is_some()
        || p.regions
            .iter()
            .any(|r| r.arm == Some(arm) && r.parent.is_none())
    {
        return Err("list.row-root");
    }
    Ok((arm, NodesId(index as u32)))
}

fn layout_units(v: &Value) -> Option<i32> {
    let n = v
        .as_number()
        .or_else(|| crate::computed::parse_css_number_open(v.as_str()?.strip_suffix("px")?))?;
    let units = n * 64.;
    (n >= 0. && units == f64::from(units as i32) && n == f64::from(n as f32))
        .then_some(units as i32)
}

fn local_values<const COMPONENTS: bool>(
    p: &Plan,
    site: NodesId,
    b: &BindingsRow,
    mut allows: impl FnMut(&Value) -> bool,
) -> bool {
    use exact_plan::{Opcode, SlotsId};
    let mut accepted = |v: &Value| {
        v.as_str()
            .is_none_or(|s| crate::theme::any_token(p, s).is_none())
            && allows(v)
    };
    if let Some(value) = crate::literal_value(p, b) {
        return accepted(&value);
    }
    let code = p.code(b.expr);
    let direct = crate::direct(code, Opcode::LoadSlot).is_some();
    let mut scoped = true;
    Scan::default().walk(code, |i| match i.op {
        // A derive can hide a caller's argument or alias a slot supplied by the host.
        Opcode::LoadDerive
        | Opcode::LoadParam
        | Opcode::LoadLocal
        | Opcode::BindLocal
        | Opcode::DropLocal => scoped = false,
        Opcode::LoadBound | Opcode::LoadItem | Opcode::LoadIndex => {
            // List geometry requires an item in the row's own arm chain.
            scoped &= crate::display_scope::guard_payload::<COMPONENTS>(
                p,
                None,
                p.node(site).arm,
                i.operand as usize,
                i.op,
            );
        }
        Opcode::LoadSlot => {
            let slot = SlotsId(i.operand as u32);
            scoped &= crate::code::guard_slot::<COMPONENTS>(p, p.node(site).arm, slot).is_some()
                && (!direct || !crate::code::external_slot(p, slot));
        }
        _ => {}
    });
    let minimum = b.id == StyleId::MinWidth as u16;
    scoped
        && crate::code::binding_values::<0>(p, b, minimum, false, |v| accepted(&v).then_some(()))
            .is_some()
}

fn keyed_min_width<const COMPONENTS: bool>(p: &Plan, port: NodesId) -> bool {
    use StyleId::*;
    let Ok((arm, row)) = single_row_template(p, port) else {
        return false;
    };
    // Uses and slot outlets contribute children outside the node table.
    let sibling = |parent: Option<NodesId>, owner| {
        parent == Some(port) || parent.is_none() && owner == Some(arm)
    };
    if p.node(row).node_type != NodeType::View as u8
        || p.component_uses.iter().any(|u| sibling(u.parent, u.arm))
        || p.component_slots.iter().any(|s| sibling(s.parent, s.arm))
    {
        return false;
    }
    let block = |id| bindings(p, id).all(|b| block_binding::<COMPONENTS>(p, id, &b));
    if !block(port) || !block(row) {
        return false;
    }
    let mut positive = false;
    for b in bindings(p, row).filter(|b| b.kind == BindingKind::Style) {
        match StyleId::from_bit(b.id.into()) {
            Some(MinWidth)
                if b.written
                    && local_values::<COMPONENTS>(p, row, &b, |v| {
                        layout_units(v).is_some_and(|n| n > 0)
                    }) =>
            {
                positive = true
            }
            Some(PositionType)
                if local_values::<COMPONENTS>(p, row, &b, |v| v.as_str() == Some("static")) => {}
            Some(
                MinWidth | PositionType | MarginLeft | MarginRight | Translate | TranslatePercent
                | TranslateZ | Scale,
            ) => return false,
            _ => {}
        }
    }
    positive
}

#[derive(PartialEq)]
enum FlexRole {
    Row,
    Port,
    Sibling,
}

// The row supplies a lower bound in layout units. Reserve a fixed sibling's
// whole width and one unit per equal share, including the scroll port.
fn flex_units(p: &Plan, id: NodesId, role: FlexRole) -> Option<i32> {
    use StyleId::*;
    let row = role == FlexRole::Row;
    let mut seen = exact_schema::StyleMask::EMPTY;
    let mut width = None;
    let mut minimum = None;
    for b in bindings(p, id) {
        if b.kind == BindingKind::Prop {
            if !placed_by_parent(&b) {
                return None;
            }
            continue;
        }
        let key = StyleId::from_bit(b.id.into())?;
        if !key.affects_layout()
            || matches!(
                key,
                Height | MinHeight | MaxHeight | FlexShrink | BoxSizing | OverflowY
            )
        {
            continue;
        }
        if seen.has(key) {
            return None;
        }
        seen.set(key);
        let v = crate::literal_value(p, &b)?;
        if v.as_str()
            .is_some_and(|s| crate::theme::any_token(p, s).is_some())
        {
            return None;
        }
        match key {
            PositionType if matches!(v.as_str(), Some("static" | "relative")) => {}
            Appearance if v.as_str() == Some("none") => {}
            Display if row && v.as_str() == Some("flex") => {}
            FlexDirection if row && matches!(v.as_str(), Some("row" | "row-reverse")) => {}
            Width if row && v.as_str() == Some("100%") => {}
            Width => width = Some(layout_units(&v)?),
            MinWidth => minimum = Some(layout_units(&v)?),
            FlexGrow if row || v.as_number() == Some(1.) => {}
            FlexBasis if row || layout_units(&v) == Some(0) || v.as_str() == Some("0%") => {}
            _ => return None,
        }
    }
    if row {
        // A host viewport always has at least one unit of usable width.
        return Some(width.unwrap_or(1).max(minimum.unwrap_or(0)));
    }
    match (seen.has(FlexGrow), seen.has(FlexBasis), width, minimum) {
        // The port's automatic minimum can only enlarge it. A sibling's
        // automatic minimum could consume the port's share.
        (true, true, None, Some(0)) => Some(1),
        (true, true, None, None) if role == FlexRole::Port => Some(1),
        (false, false, Some(n), None | Some(0)) if role == FlexRole::Sibling => Some(n),
        _ => None,
    }
}

fn positive_flex_width(p: &Plan, port: NodesId) -> bool {
    let Some(row) = p.node(port).parent else {
        return false;
    };
    let root = p.node(row);
    // A region, component call or slot can add items outside the node table.
    if root.parent.is_some()
        || root.arm.is_some()
        || root.node_type != NodeType::View as u8
        || p.regions.iter().any(|r| r.parent == Some(row))
        || p.component_uses.iter().any(|u| u.parent == Some(row))
        || p.component_slots.iter().any(|s| s.parent == Some(row))
    {
        return false;
    }
    let Some(mut available) = flex_units(p, row, FlexRole::Row) else {
        return false;
    };
    for (i, node) in p.nodes.iter().enumerate() {
        if node.parent != Some(row) {
            continue;
        }
        let id = NodesId(i as u32);
        if !matches!(
            NodeType::from_wire(node.node_type),
            Some(NodeType::View | NodeType::List)
        ) {
            return false;
        }
        let role = if id == port {
            FlexRole::Port
        } else {
            FlexRole::Sibling
        };
        let Some(required) = flex_units(p, id, role) else {
            return false;
        };
        available -= required;
        if available < 0 {
            return false;
        }
    }
    true
}

fn box_shape<const COMPONENTS: bool>(
    p: &Plan,
    id: NodesId,
    window: bool,
    count: &mut impl FnMut(String, AdmissionSite),
) {
    let parent = exact_core_regions::template::layout_parent(p, &p.node(id));
    let display = parent.and_then(|id| style(p, id, StyleId::Display));
    let flex = display.is_some_and(|b| !every_value(p, &b, |v| v.as_str() != Some("flex")));
    let horizontal = flex && parent.is_some_and(|id| horizontal_direction(p, id));
    let block = !flex
        && !display.is_some_and(|b| every_value(p, &b, |v| v.as_str() == Some("grid")))
        && !parent.is_some_and(|id| {
            matches!(
                NodeType::from_wire(p.node(id).node_type),
                Some(NodeType::ScrollView | NodeType::List)
            )
        });
    let positive_width = |id| {
        [StyleId::Width, StyleId::MinWidth].into_iter().any(|key| {
            style(p, id, key)
                .is_some_and(|b| every_value(p, &b, |v| fixed(v).is_some_and(|n| n > 0.)))
        })
    };
    let possibly_zero =
        style(p, id, StyleId::Width).is_some_and(|b| !every_value(p, &b, |v| fixed(v) != Some(0.)));
    if !window && (horizontal || possibly_zero) && !positive_width(id) {
        // A zero-area child cannot supply a scrollable overflow rectangle. Its
        // height still contributes to the current engine's eager content size.
        let rows_have_width = if p.regions.iter().any(|r| r.parent == Some(id)) {
            keyed_min_width::<COMPONENTS>(p, id)
        } else {
            p.nodes
                .iter()
                .enumerate()
                .all(|(i, n)| n.parent != Some(id) || positive_width(NodesId(i as u32)))
        };
        if !(rows_have_width || horizontal && positive_flex_width(p, id)) {
            count("list.eager-cross-size".into(), AdmissionSite::Node(id));
        }
    }
    for (site, b) in binding_sites(p, id).filter(|(_, b)| b.kind == BindingKind::Style && b.written)
    {
        let Some(key) = StyleId::from_bit(u32::from(b.id)) else {
            continue;
        };
        let name = key.name();
        let zero =
            |v: &Value| fixed(v) == Some(0.) || matches!(v.as_str(), Some("auto" | "0" | "0%"));
        let corner = |v: &Value| fixed(v).is_some() || v.as_str() == Some("0%");
        let root_list = parent.is_none();
        let flex_basis = |v: &Value| absolute(v) || zero(v);
        let flex_padding = |v: &Value| absolute(v) || !window && zero(v);
        let refusal = match name {
            "top" | "right" | "bottom" | "left" if root_list && !every_value(p, &b, zero) => {
                "list.root-inset"
            }
            "direction" if root_list && !every_value(p, &b, |v| v.as_str() != Some("rtl")) => {
                "list.root-direction"
            }
            "overflow_y"
                if !window
                    && !every_value(p, &b, |v| {
                        matches!(v.as_str(), Some("auto" | "scroll" | "hidden"))
                    }) =>
            {
                "list.scroll-overflow"
            }
            "align_content"
                if !every_value(p, &b, |v| {
                    !matches!(v.as_str(), Some("center" | "end" | "flex-end"))
                }) =>
            {
                "list.content-alignment"
            }
            "margin_top" | "margin_bottom" if block && !every_value(p, &b, zero) => {
                "list.collapsing-margin"
            }
            "flex_basis" if flex && !every_value(p, &b, flex_basis) => "list.percentage-box",
            "padding_left" | "padding_right" if horizontal && !every_value(p, &b, flex_padding) => {
                "list.percentage-box"
            }
            n if n.starts_with("border_radius_")
                && !every_value(p, &b, absolute)
                && (window || !every_value(p, &b, corner)) =>
            {
                "list.percentage-box"
            }
            _ => continue,
        };
        count(refusal.into(), site);
    }
}

// A full cross size copies the strip's resolved height without rounding
// another fraction per card. Every intervening box must supply a basis.
fn full_strip_height(
    p: &Plan,
    port: NodesId,
    id: NodesId,
    styles: Option<&crate::StyleUnit>,
) -> bool {
    use exact_core::style_ir::StyleValue;
    let plain = |s: &str| crate::theme::any_token(p, s).is_none();
    let unique = |node, key: StyleId| {
        let mut values =
            bindings(p, node).filter(|b| b.kind == BindingKind::Style && b.id == key as u16);
        let first = values.next()?;
        values.next().is_none().then_some(first)
    };
    let keyword = |key, word: &str| {
        unique(port, key)
            .is_some_and(|b| every_value(p, &b, |v| v.as_str() == Some(word) && plain(word)))
    };
    if !keyword(StyleId::Display, "flex")
        || (style(p, port, StyleId::FlexDirection).is_some()
            && !keyword(StyleId::FlexDirection, "row"))
        || !plain("100%")
    {
        return false;
    }
    let mut parent = crate::sites::enclosing(p, id);
    while let Some(box_id) = parent {
        let Some(b) = unique(box_id, StyleId::Height) else {
            return false;
        };
        if !every_value(p, &b, |v| {
            if let Some(s) = v.as_str() {
                if !plain(s) {
                    return false;
                }
                if s == "100%" {
                    return box_id != port;
                }
                if s.contains('%') || s.contains("var(") {
                    return false;
                }
            }
            layout_units(v).is_some_and(|n| n > 0)
                || matches!(
                    styles.and_then(|s| (s.parse)(p, &b, v)),
                    Some(crate::Declaration::Set(
                        StyleValue::Math(_) | StyleValue::Inset(_) | StyleValue::Length(_)
                    ))
                )
        }) {
            return false;
        }
        if box_id == port {
            return true;
        }
        parent = crate::sites::enclosing(p, box_id);
    }
    false
}

/// Both the flow of eager siblings and the measured index add each row's extent.
/// Resolve authored nodes through region arms so conditional descendants count too.
fn row_geometry<const COMPONENTS: bool>(
    p: &Plan,
    port: NodesId,
    window: bool,
    percentage_insets: bool,
    images: bool,
    styles: Option<&crate::StyleUnit>,
    fixed_children: &impl Fn(usize, usize) -> bool,
    count: &mut impl FnMut(String, AdmissionSite),
) {
    for i in 0..p.nodes.len() {
        let id = NodesId(i as u32);
        let parent = crate::sites::enclosing(p, id);
        if !core::iter::successors(parent, |&n| crate::sites::enclosing(p, n)).any(|n| n == port) {
            continue;
        }
        if !images && p.node(id).node_type == NodeType::Image as u8 {
            count("list.row-image".into(), AdmissionSite::Node(id));
        }
        let root = parent == Some(port);
        for (site, b) in
            binding_sites(p, id).filter(|(_, b)| b.written && b.kind == BindingKind::Style)
        {
            let Some(key) = StyleId::from_bit(b.id.into()) else {
                continue;
            };
            let inset = |v: &Value| {
                if v.as_str() != Some("0%") {
                    return absolute(v);
                }
                !window
                    || matches!(key, StyleId::PaddingTop | StyleId::PaddingBottom)
                        && crate::direct(p.code(b.expr), exact_plan::Opcode::Str).is_some()
                        && crate::theme::any_token(p, "0%").is_none()
            };
            let nonnegative = |v: &Value| {
                v.as_number()
                    .or_else(|| v.as_str()?.strip_suffix("px")?.parse().ok())
                    .is_some_and(|n| n >= 0.)
            };
            let reason = match key.name() {
                // Fork slice (koko-windows-host): the shared
                // display host measures rows at the list's width,
                // so a percentage inset resolves against that
                // width in the measured height as in layout.
                "padding_top" | "padding_bottom" | "margin_top" | "margin_bottom"
                    if !percentage_insets && !every_value(p, &b, inset) =>
                {
                    "list.row-percentage-inset"
                }
                // The percentage resolves against the nearest fixed height; an
                // automatic flex row before it gives the engines two answers.
                "height" | "min_height" | "max_height"
                    if window
                        && !every_value(p, &b, absolute)
                        && core::iter::successors(parent, |&n| crate::sites::enclosing(p, n))
                            .take_while(|&n| n != port)
                            .find(|&n| fixed_height(p, n) || indefinite_flex_row(p, n))
                            .is_some_and(|n| indefinite_flex_row(p, n)) =>
                {
                    "list.window-flex-percentage-height"
                }
                "height" | "min_height" | "max_height"
                    if !window
                        && !every_value(p, &b, |v| {
                            absolute(v)
                                || key == StyleId::Height
                                    && v.as_str() == Some("100%")
                                    && full_strip_height(p, port, id, styles)
                        })
                        && (key != StyleId::Height
                            || !exact_eager_height::<COMPONENTS>(p, id)
                                && !full_column_height::<COMPONENTS>(p, id, fixed_children)) =>
                {
                    "list.row-percentage-height"
                }
                "margin_top" | "margin_bottom"
                    if root && window && !every_value(p, &b, nonnegative) =>
                {
                    "list.row-margin"
                }
                "flex_basis"
                    if root && window && !every_value(p, &b, |v| v.as_str() == Some("auto")) =>
                {
                    "list.row-flex-basis"
                }
                "position_type"
                    if root && window && !every_value(p, &b, |v| v.as_str() == Some("static")) =>
                {
                    "list.row-position"
                }
                _ => continue,
            };
            count(reason.into(), site);
        }
    }
}

/// The keyed regions for which mount installs a window renderer.
pub(crate) fn window_regions<'a>(
    p: &'a Plan,
    links: &'a crate::Links,
) -> impl Iterator<Item = (u32, NodesId)> + 'a {
    let contextual = crate::theme::contextual(*links);
    p.regions.iter().enumerate().filter_map(move |(i, row)| {
        let id = row.parent?;
        (enabled(p, id) && !(contextual && fallback_eager(p, id, links))).then_some((i as u32, id))
    })
}

// Rows replay their nested arms and any fills supplied there. A component
// called in a row starts a new call, so its own outlets have a live slot link.
pub(super) fn window_arms(
    p: &Plan,
    links: &crate::Links,
    filled: &mut alloc::collections::BTreeSet<exact_plan::ComponentDefsId>,
) -> Vec<Option<NodesId>> {
    let mut pending: Vec<_> = window_regions(p, links)
        .flat_map(|(i, list)| p.regions[i as usize].arms.iter().map(move |a| (a, list)))
        .collect();
    if pending.is_empty() {
        return Vec::new();
    }
    let mut children = vec![Vec::new(); p.arms.len()];
    for r in p.regions.iter() {
        if let Some(parent) = r.arm {
            children[parent.0 as usize].extend(r.arms.iter());
        }
    }
    for (caller, fill) in exact_core_regions::template::component_fills(p) {
        filled.insert(caller.def);
        if let Some(parent) = caller.arm {
            children[parent.0 as usize].push(fill);
        }
    }
    let mut windows = vec![None; p.arms.len()];
    while let Some((arm, list)) = pending.pop() {
        let i = arm.0 as usize;
        if windows[i].is_none() {
            windows[i] = Some(list);
            pending.extend(children[i].iter().map(|&a| (a, list)));
        }
    }
    windows
}

pub(super) fn inspect<const SELECT: u32>(
    p: &Plan,
    id: NodesId,
    links: crate::Links,
    host: AdmissionHost,
    fixed_children: &impl Fn(usize, usize) -> bool,
    count: &mut impl FnMut(String, AdmissionSite),
) {
    let n = p.node(id);
    let list = n.node_type == NodeType::List as u8;
    let virtualized = list && enabled(p, id);
    if virtualized && SELECT & links.property_mask & crate::WINDOWS == 0 {
        count("list.window-unlinked".into(), AdmissionSite::Node(id));
        return;
    }
    for (site, b) in binding_sites(p, id) {
        let name = if option(&b, PropId::Virtualized) {
            "virtualized"
        } else if option(&b, PropId::InitialItemCount) {
            "initialItemCount"
        } else if option(&b, PropId::ReachMargin) {
            "reachMargin"
        } else {
            continue;
        };
        if !virtualized
            && !(list
                && name == "virtualized"
                && crate::literal_value(p, &b) == Some(Value::Bool(false)))
        {
            count(format!("value.prop.{name}"), site);
        }
    }
    if n.handlers.iter().any(|h| {
        matches!(
            p.handler(h).event,
            EventKind::Reachstart | EventKind::Reachend
        )
    }) && !virtualized
    {
        count("list.edge-without-window".into(), AdmissionSite::Node(id));
    }
    if !list {
        return;
    }
    let images = crate::IMAGE_NODES || (SELECT & links.property_mask & crate::IMAGES != 0);
    let styles = links.styles;
    let prove = if const { SELECT & crate::COMPONENTS != 0 } {
        box_shape::<true>(p, id, virtualized, count);
        row_geometry::<true>(
            p,
            id,
            virtualized,
            host == AdmissionHost::Windows,
            images,
            styles,
            fixed_children,
            count,
        );
        crate::code::boolean_choice::<true>
    } else {
        box_shape::<false>(p, id, virtualized, count);
        row_geometry::<false>(
            p,
            id,
            virtualized,
            host == AdmissionHost::Windows,
            images,
            styles,
            fixed_children,
            count,
        );
        crate::code::boolean_choice::<false>
    };
    if !virtualized {
        return;
    }
    if let Err(reason) = Options::read(p, id, host, Follow::Check(prove, links.body.lower)) {
        count(reason.into(), AdmissionSite::Node(id));
    }
    if links.regions.is_none_or(|r| r.kept.is_none()) {
        count("list.window-content".into(), AdmissionSite::Node(id));
    } else if let Err(reason) = single_row_template(p, id) {
        count(reason.into(), AdmissionSite::Node(id));
    }
    if core::iter::successors(crate::sites::enclosing(p, id), |&n| {
        crate::sites::enclosing(p, n)
    })
    .any(|n| enabled(p, n))
    {
        count("list.nested-window".into(), AdmissionSite::Node(id));
    }
    if !crate::theme::contextual(links) {
        let vertical_padding =
            host == AdmissionHost::AppKit || host.uikit_viewport(links.style_column);
        for (site, b) in binding_sites(p, id) {
            let vertical = vertical_padding
                && b.kind == BindingKind::Style
                && matches!(
                    StyleId::from_bit(u32::from(b.id)),
                    Some(StyleId::PaddingTop | StyleId::PaddingBottom)
                );
            if !vertical && unsupported_window_inset(p, &b) {
                count("list.window-insets".into(), site);
            }
            if let Some(reason) = window_policy_gap(p, &b, places_end(host)) {
                count(reason.into(), site);
            }
        }
    }
}

pub(super) fn repair<const SELECT: u32>(missing: &crate::Counts, reason: &mut String) {
    if SELECT & crate::WINDOWS != 0
        && SELECT & crate::COMPONENTS != 0
        && missing.contains_key("list.window-slot")
    {
        reason
            .push_str(". Use an eager list when a row renders the enclosing component’s children");
    }
    for (key, repair) in repairs() {
        if missing.contains_key(key) {
            reason.push_str(". ");
            reason.push_str(repair);
        }
    }
}

/// Return the same advice for one ranged diagnostic as for a refused plan.
pub fn repair_for(key: &str) -> Option<&'static str> {
    repairs().find_map(|(name, fix)| (name == key).then_some(fix))
}

fn repairs() -> impl Iterator<Item = (&'static str, &'static str)> {
    [
        ("list.window-unlinked", "Regenerate the product links with the virtual-window entry"),
        (
            "list.window-content",
            "Give the virtualized list one keyed loop as its only content",
        ),
        (
            "list.row-root",
            "Give each windowed row one flow root and put its conditional content inside it",
        ),
        (
            "list.nested-window",
            "Use an eager list inside a windowed row",
        ),
        (
            "list.intrinsic-row-height",
            "Give the measured text or its enclosing row a definite row height",
        ),
        (
            "list.grouped-cells",
            "Use an ungrouped list or select the grouped-cell host",
        ),
        (
            "list.scroll-overflow",
            "Use auto, scroll or hidden vertical overflow on the eager list so the layout supplies its scroll extent",
        ),
        (
            "list.eager-cross-size",
            "Give the list a positive fixed width, or give its keyed block row a positive minimum width without horizontal margins, translation or scaling",
        ),
        (
            "list.content-alignment",
            "Start the list content at its block start instead of aligning overflowing rows to the center or end",
        ),
        (
            "list.collapsing-margin",
            "Put the vertical spacing inside the row or use a flex parent to contain the list margin",
        ),
        (
            "list.window-flex-percentage-height",
            "Give the flex row a fixed height or its descendants fixed height bounds",
        ),
        (
            "list.row-percentage-height",
            "Use fixed heights and limits. A single leaf can fill a fixed-height column in block flow with height 100% and no padding or borders. A horizontal flex strip allows 100% through definite boxes. For a block view, choose a fixed block parent without vertical padding, borders or height limits and a percentage that lands on the 1/64-point grid in every branch",
        ),
        (
            "list.row-percentage-inset",
            "Give vertical padding and margins inside the row fixed point lengths",
        ),
        (
            "list.row-image",
            "Use a row with supported content until image layout and publication are available",
        ),
        (
            "list.row-margin",
            "Give the outer row nonnegative fixed vertical margins",
        ),
        (
            "list.row-flex-basis",
            "Give the outer row a fixed height and leave its flex basis automatic",
        ),
        (
            "list.row-position",
            "Keep the outer row in normal flow and position content inside it",
        ),
        (
            "list.root-inset",
            "Place the list inside a positioned container and move that container",
        ),
        (
            "list.root-direction",
            "Put the right-to-left list inside a full-width container",
        ),
        (
            "list.percentage-box",
            "Give the list fixed lengths for percentage flex basis, horizontal flex padding and rounded corners",
        ),
        ("list.window-axis", "Use a vertical block list"),
        (
            "list.window-insets",
            "Put padding and spacing inside each row",
        ),
        (
            "list.window-policy",
            "Use `scroll-start=\"start\"`, or `\"end\"` on iOS, and omit `scroll-restoration`, `keep-mounted` and `estimated-item-width`. `scrollFollowEnd` controls later updates separately.",
        ),
        (
            "list.edge-without-window",
            "Attach reachend to a virtualized list",
        ),
        (
            "list.estimate",
            "Give the row estimate a positive literal height",
        ),
        (
            "list.estimate-precision",
            "Give the estimate in 1/64-point steps within the signed layout range",
        ),
        (
            "list.initial-count",
            "Use a literal initial row count from 1 through 64",
        ),
        (
            "list.reach-margin",
            "Use one or two nonnegative px or percent lengths",
        ),
        (
            "list.follow-end",
            "Use a boolean expression on AppKit or a literal boolean on any virtualized list",
        ),
        (
            "value.prop.virtualized",
            "Set virtualized to a literal boolean on a list",
        ),
        (
            "value.prop.initialItemCount",
            "Set initialItemCount on a virtualized list",
        ),
        (
            "value.prop.reachMargin",
            "Set reachMargin on a virtualized list",
        ),
    ].into_iter()
}
