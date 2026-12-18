//! Plan facts shared by cold projection and the browser window.
use crate::events::reach::EdgeMargin;
use crate::plan::Plan;
use exact_kernel_style::{Dimension, NodeType, PropId, RowValue, StyleId, StyleProps, StyleValue};
use exact_plan::{BindingKind, EventKind, NodesId, NodesRow, Opcode, RegionKind, Value};
use std::collections::{BTreeMap, BTreeSet};

#[path = "list_window_lazy.rs"]
mod lazy;

#[derive(Clone, Copy)]
pub(crate) struct Window {
    pub pitch: f64,
    pub port: Option<f64>,
    pub document: bool,
    pub measured: bool,
    padded: bool,
    pub pins: bool,
    keep: Option<exact_plan::Code>,
    estimate: Option<exact_plan::Code>,
    pub end: bool,
    pub start: bool,
    pub scroll: bool,
    pub fragments: bool,
    patch_items: bool,
    fragment_children: bool,
    pub edge_margin: bool,
    margin: Option<EdgeMargin>,
    pub lazy: bool,
    pub recycle: bool,
    pub item_only_key: bool,
    pub row_root: usize,
}

impl Window {
    pub fn cold_count(self, count: usize) -> usize {
        let visible = (self.port.unwrap_or(960.0) / self.pitch).ceil() as usize;
        count.min(visible.saturating_add(1))
    }

    pub fn row_fields(self, plan: &Plan, scope: &crate::expr::Scope) -> Result<String, String> {
        let mut fields = if let Some(code) = self.estimate {
            format!(
                ",windowPitch:Math.max(1,{}||32)",
                crate::expr::lower(plan, code, scope)?
            )
        } else {
            format!(",windowPitch:{}", self.pitch)
        };
        if let Some(code) = self.keep {
            fields.push_str(&format!(
                ",windowKeep:{}",
                crate::expr::lower(plan, code, scope)?
            ));
        }
        let mixed = |fact: fn(&Window) -> bool| windows(plan).values().any(|w| !fact(w));
        for (selected, property) in [
            (self.padded, ",windowPadded:true"),
            (
                self.document && mixed(|w| w.document),
                ",windowDocument:true",
            ),
            (
                self.measured && mixed(|w| w.measured),
                ",windowEstimate:true",
            ),
            (self.pins && mixed(|w| w.pins), ",windowPins:true"),
            (self.scroll, ",windowScroll:true"),
            (self.fragments, ",windowFragment:true"),
            (
                self.patch_items && mixed(|w| w.patch_items),
                ",windowPatch:true",
            ),
            (
                self.edge_margin && mixed(|w| w.edge_margin),
                ",windowMargin:true",
            ),
            (self.recycle && mixed(|w| w.recycle), ",windowRecycle:true"),
        ] {
            if selected {
                fields.push_str(property);
            }
        }
        Ok(fields)
    }
}

fn binding(
    plan: &Plan,
    node: &NodesRow,
    kind: BindingKind,
    id: u16,
) -> Option<exact_plan::BindingsRow> {
    node.bindings
        .iter()
        .map(|id| plan.binding(id))
        .find(|b| b.kind == kind && b.id == id)
}
fn positive(value: Value) -> Option<f64> {
    match value {
        Value::Number(n) if n.is_finite() && n > 0.0 => Some(n),
        _ => None,
    }
}

fn fixed_pixels(value: Value) -> Option<f64> {
    let Some(text) = value.as_str() else {
        return positive(value);
    };
    let mut style = StyleProps::default();
    style
        .set_dynamic(StyleId::Height, &StyleValue::Text(text.into()))
        .ok()?;
    match style.get(StyleId::Height) {
        RowValue::Dimension(Dimension::Points(height)) if height.is_finite() && height > 0. => {
            Some(f64::from(height))
        }
        _ => None,
    }
}

fn admit(plan: &Plan, id: NodesId, node: &NodesRow) -> Option<Window> {
    use StyleId::*;
    let constant = |binding: exact_plan::BindingsRow| {
        let mut ops = exact_plan::bytecode::instructions(plan.code(binding.expr));
        let value = ops.next()?.ok()?;
        if ops.next()?.ok()?.op != Opcode::Return || ops.next().is_some() {
            return None;
        }
        Some(match value.op {
            Opcode::Number => Value::Number(value.number),
            Opcode::Bool => Value::Bool(value.args[0] != 0),
            Opcode::Str => Value::str(plan.str(exact_plan::StrId(value.args[0] as u32))),
            _ => return None,
        })
    };
    let prop = |n: &NodesRow, p: PropId| constant(binding(plan, n, BindingKind::Prop, p as u16)?);
    let style =
        |n: &NodesRow, s: StyleId| constant(binding(plan, n, BindingKind::Style, s as u16)?);
    let has_style =
        |n: &NodesRow, s: StyleId| binding(plan, n, BindingKind::Style, s as u16).is_some();
    let in_flow = |n: &NodesRow| {
        (!has_style(n, PositionType)
            || matches!(
                style(n, PositionType).as_ref().and_then(Value::as_str),
                Some("static" | "relative")
            ))
            && ![Top, Right, Bottom, Left, Transform]
                .into_iter()
                .any(|s| has_style(n, s))
    };
    if node.node_type != NodeType::List as u8
        || !matches!(prop(node, PropId::Virtualized), Some(Value::Bool(true)))
        || has_style(node, Display)
            && style(node, Display).as_ref().and_then(Value::as_str) != Some("block")
        || plan.nodes_at(Some(id), node.arm).next().is_some()
        || !in_flow(node)
        || [RowGap, BorderWidthTop, BorderWidthBottom, ScrollSnapType]
            .into_iter()
            .any(|s| has_style(node, s))
    {
        return None;
    }
    let mut regions = plan.regions_at(Some(id), node.arm);
    let (_, region) = regions.next()?;
    if region.kind != RegionKind::Each || region.key.len == 0 || regions.next().is_some() {
        return None;
    }
    let mut arms = region.arms.iter();
    let arm = arms.next()?;
    let mut rows = plan.nodes_at(None, Some(arm));
    let (root, row) = rows.next()?;
    // The platform button bezel can impose its own minimum height.
    let button = row.node_type == NodeType::Pressable as u8
        && style(&row, Appearance).as_ref().and_then(Value::as_str) == Some("none")
        && style(&row, Display).as_ref().and_then(Value::as_str) == Some("block");
    if rows.next().is_some()
        || arms.next().is_some()
        || plan.regions_at(None, Some(arm)).next().is_some()
        || !button
            && !matches!(
                NodeType::from_wire(row.node_type),
                Some(NodeType::View | NodeType::Text)
            )
        || !in_flow(&row)
        || [MarginTop, MarginBottom, MinHeight, MaxHeight]
            .into_iter()
            .any(|s| has_style(&row, s))
        || has_style(&row, Display)
            && !matches!(
                style(&row, Display).as_ref().and_then(Value::as_str),
                Some("block" | "flex" | "grid")
            )
    {
        return None;
    }

    let fixed = style(&row, Height).and_then(fixed_pixels).filter(|_| {
        ![PaddingTop, PaddingBottom, BorderWidthTop, BorderWidthBottom]
            .into_iter()
            .any(|s| has_style(&row, s))
    });
    if button && fixed.is_none() {
        return None;
    }
    if has_style(node, OverflowY)
        && !matches!(
            style(node, OverflowY).as_ref().and_then(Value::as_str),
            Some("auto" | "scroll")
        )
    {
        return None;
    }
    let port = style(node, Height).and_then(fixed_pixels);
    let capped = has_style(node, MaxHeight)
        && style(node, MaxHeight).as_ref().and_then(Value::as_str) != Some("none");
    let flex_port = (style(node, FlexGrow).and_then(positive).is_some() || capped)
        && matches!(style(node, MinHeight), Some(Value::Number(0.0)));
    let document = port.is_none() && !flex_port;
    // Document ports already account for padding via the rail bounding rect.
    let padded = !document && has_style(node, PaddingTop);
    if document {
        if style(node, Display).as_ref().and_then(Value::as_str) != Some("block")
            || style(node, MaxHeight)?.as_str()? != "none"
            || [Height, MinHeight, FlexGrow, FlexBasis, OverflowY]
                .into_iter()
                .any(|s| has_style(node, s))
        {
            return None;
        }
        let mut parent = node.parent;
        let mut arm = node.arm;
        while parent.is_some() || arm.is_some() {
            if let Some(site) = parent {
                let owner = plan.node(site);
                if matches!(
                    NodeType::from_wire(owner.node_type),
                    Some(NodeType::ScrollView | NodeType::List)
                ) || !in_flow(&owner)
                    // A constrained ancestor can shrink the auto-overflow list into its own port.
                    || [OverflowY, OverflowX, Height, MaxHeight, FlexBasis]
                        .into_iter()
                        .any(|s| {
                            has_style(&owner, s)
                                && !matches!(
                                    style(&owner, s).as_ref().and_then(Value::as_str),
                                    Some("auto" | "none") if !matches!(s, OverflowY | OverflowX)
                                )
                        })
                {
                    return None;
                }
                parent = owner.parent;
                arm = owner.arm;
            } else {
                let region = plan.region(plan.arm(arm?).region);
                parent = region.parent;
                arm = region.arm;
            }
        }
    } else if has_style(node, Height) && port.is_none() {
        return None;
    }
    let keep = binding(plan, node, BindingKind::Prop, PropId::KeepMounted as u16).map(|b| b.expr);
    let estimate = binding(
        plan,
        node,
        BindingKind::Prop,
        PropId::EstimatedItemHeight as u16,
    );
    let pitch = match (fixed, estimate.and_then(constant)) {
        (Some(n), _) => n,
        (None, Some(value)) => positive(value)?,
        _ => 32.0,
    };
    let estimate = estimate
        .filter(|&b| fixed.is_none() && constant(b).is_none())
        .map(|b| b.expr);
    let start = node
        .handlers
        .iter()
        .any(|h| plan.handler(h).event == EventKind::Reachstart);
    let scroll =
        node.handlers.iter().map(|h| plan.handler(h)).any(|h| {
            h.event == EventKind::Scroll && plan.action(h.action).params.len > h.args.len + 2
        });
    let row_id = |node: &NodesRow, depth| {
        binding(plan, node, BindingKind::Prop, PropId::Id as u16).is_some_and(|id| {
            [Opcode::LoadItem, Opcode::LoadIndex]
                .into_iter()
                .any(|op| crate::active::access(plan, id.expr, op).contains(&depth))
        })
    };
    let parent = Some(NodesId(root as u32));
    let fragment_children = descendants(plan, parent, row.arm, 0, &row_id);
    let changing = |node: &NodesRow, depth| {
        depth != 0
            || !node.handlers.is_empty()
            || matches!(
                NodeType::from_wire(node.node_type),
                Some(NodeType::TextInput | NodeType::Control | NodeType::Video)
            )
            || node.bindings.iter().any(|id| {
                let binding = plan.binding(id);
                !exact_plan::bytecode::is_literal(plan, plan.code(binding.expr))
            })
    };
    let patch_items = changing(&row, 0) || descendants(plan, parent, row.arm, 0, &changing);
    let end = node
        .handlers
        .iter()
        .any(|h| plan.handler(h).event == EventKind::Reachend);
    let margin = match prop(node, PropId::ReachMargin) {
        Some(value) => value.as_str().and_then(EdgeMargin::parse),
        None if binding(plan, node, BindingKind::Prop, PropId::ReachMargin as u16).is_none() => {
            Some(EdgeMargin::default())
        }
        None => None,
    };
    let edge_margin =
        end && fixed.is_none() || (start || end) && margin.is_none_or(EdgeMargin::nonzero);
    let fragments = fragment_children || row_id(&row, 0);
    let (lazy, recycle, item_only_key) = lazy::classify(
        plan,
        arm,
        &row,
        root,
        region,
        fragments,
        patch_items,
        &|p, pa, ar, d, f| descendants(p, pa, ar, d, &|n, dep| f(n, dep)),
    );
    Some(Window {
        pitch,
        port,
        document,
        measured: fixed.is_none(),
        padded,
        keep,
        estimate,
        pins: keep.is_some()
            || can_pin(plan, &row)
            || descendants(plan, parent, row.arm, 0, &|node, _| can_pin(plan, node)),
        start,
        scroll,
        fragments,
        patch_items,
        fragment_children,
        end,
        edge_margin,
        margin,
        lazy,
        recycle,
        item_only_key,
        row_root: root,
    })
}

pub(crate) fn lazy_parent(
    plan: &Plan,
    parent: Option<NodesId>,
    has_outlet: bool,
) -> Option<Window> {
    lazy::lazy_parent(plan, parent, has_outlet)
}

fn descendants(
    plan: &Plan,
    parent: Option<NodesId>,
    arm: Option<exact_plan::ArmsId>,
    depth: u32,
    has_fact: &impl Fn(&NodesRow, u32) -> bool,
) -> bool {
    plan.nodes_at(parent, arm).any(|(id, node)| {
        has_fact(&node, depth) || descendants(plan, Some(NodesId(id as u32)), arm, depth, has_fact)
    }) || plan.regions_at(parent, arm).any(|(_, region)| {
        region
            .arms
            .iter()
            .any(|arm| descendants(plan, None, Some(arm), depth + 1, has_fact))
    })
}

fn can_pin(plan: &Plan, node: &NodesRow) -> bool {
    let kind = NodeType::from_wire(node.node_type);
    matches!(
        kind,
        Some(NodeType::Pressable | NodeType::TextInput | NodeType::Control | NodeType::Video)
    ) || node.bindings.iter().any(|b| {
        let b = plan.binding(b);
        b.kind == BindingKind::Prop
            && [
                PropId::Href,
                PropId::Focusable,
                PropId::Selectable,
                PropId::TabIndex,
            ]
            .iter()
            .any(|p| *p as u16 == b.id)
    }) || kind == Some(NodeType::Text)
        && !matches!(
            binding(plan, node, BindingKind::Style, StyleId::UserSelect as u16)
                .and_then(|b| exact_plan::bytecode::instructions(plan.code(b.expr))
                    .next()?
                    .ok())
                .filter(|instruction| instruction.op == Opcode::Str)
                .map(|instruction| plan.str(exact_plan::StrId(instruction.args[0] as u32))),
            Some("none")
        )
}

fn windows<'a>(plan: &'a Plan) -> &'a BTreeMap<usize, Window> {
    plan.facts.list_windows.get_or_init(|| {
        plan.nodes
            .iter()
            .enumerate()
            .filter_map(|(i, node)| {
                if node.node_type != NodeType::List as u8 || crate::routes::split::pane(plan, i) {
                    return None;
                }
                admit(plan, NodesId(i as u32), &node).map(|window| (i, window))
            })
            .collect()
    })
}

pub(crate) fn pitch(plan: &Plan, id: NodesId) -> Option<Window> {
    windows(plan).get(&(id.0 as usize)).copied()
}

pub(crate) fn contains_region(plan: &Plan, id: usize) -> bool {
    !windows(plan).is_empty()
        && plan
            .facts
            .window_regions
            .get_or_init(|| window_regions(plan))
            .contains(&id)
}

// A shared factory must emit element rows if any caller is in a window.
// Its definition has no lexical parent, so walk from the windows to their calls.
fn window_regions(plan: &Plan) -> BTreeSet<usize> {
    let mut regions = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let scopes = exact_core_regions::template::component_scopes(plan);
    let mut pending: Vec<_> = windows(plan)
        .keys()
        .map(|&i| NodesId(i as u32))
        .map(|site| (Some(site), plan.node(site).arm))
        .collect();
    while let Some((parent, arm)) = pending.pop() {
        for (i, node) in plan.nodes_at(parent, arm) {
            if !matches!(
                NodeType::from_wire(node.node_type),
                Some(NodeType::List | NodeType::ScrollView)
            ) {
                pending.push((Some(NodesId(i as u32)), arm));
            }
        }
        for (i, region) in plan.regions_at(parent, arm) {
            regions.insert(i);
            pending.extend(region.arms.iter().map(|a| (None, Some(a))));
        }
        for (i, call) in plan.uses_at(parent, arm) {
            if seen.insert(call.def) {
                pending.push((None, Some(plan.component_def(call.def).arm)));
            }
            if let Some(fill) = scopes[i].slot_arm {
                pending.push((None, Some(fill)));
            }
        }
    }
    regions
}

pub(crate) fn owns_intersection(plan: &Plan, node: &NodesRow) -> bool {
    contains(plan, node.parent, node.arm, true)
        || binding(
            plan,
            node,
            BindingKind::Prop,
            PropId::IntersectMargin as u16,
        )
        .is_some()
}

pub(crate) fn contains_node(plan: &Plan, node: &NodesRow) -> bool {
    contains(plan, node.parent, node.arm, false)
}

fn contains(
    plan: &Plan,
    mut parent: Option<NodesId>,
    mut arm: Option<exact_plan::ArmsId>,
    stop_at_list: bool,
) -> bool {
    while parent.is_some() || arm.is_some() {
        if let Some(site) = parent {
            let node = plan.node(site);
            match NodeType::from_wire(node.node_type) {
                Some(NodeType::List) if pitch(plan, site).is_some() => return true,
                Some(NodeType::List) if stop_at_list => return false,
                _ => {}
            }
            (parent, arm) = (node.parent, node.arm);
        } else if let Some(id) = arm {
            let owner = plan.region(plan.arm(id).region);
            (parent, arm) = (owner.parent, owner.arm);
        }
    }
    false
}

pub(crate) fn enabled(plan: &Plan) -> bool {
    !windows(plan).is_empty()
}

fn has_enclosing_repeat(plan: &Plan, node: &NodesRow) -> bool {
    let (mut parent, mut arm) = (node.parent, node.arm);
    loop {
        if let Some(id) = parent {
            let node = plan.node(id);
            (parent, arm) = (node.parent, node.arm);
        } else if let Some(id) = arm {
            let region = plan.region(plan.arm(id).region);
            if region.kind == RegionKind::Each {
                return true;
            }
            (parent, arm) = (region.parent, region.arm);
        } else {
            return false;
        }
    }
}

enum Retention {
    Pruned,
    Dead,
    Shell,
    ShortRepeat,
    Kept,
}

pub(crate) fn kept_ports(plan: &Plan, qualified_keys: bool) -> Option<(bool, bool)> {
    let mut ports = (false, false);
    for (&site, window) in windows(plan).iter().filter(|(_, window)| window.measured) {
        let id = NodesId(site as u32);
        let node = plan.node(id);
        let retention = match () {
            _ if !crate::regions::included(plan, node.parent, node.arm) => Retention::Pruned,
            _ if crate::bindings::dead_length_site(plan, &node) => Retention::Dead,
            _ if crate::resource::outlet_key(plan).is_some()
                && crate::resource::navigation_shell(plan, id) =>
            {
                Retention::Shell
            }
            _ if !qualified_keys && has_enclosing_repeat(plan, &node) => Retention::ShortRepeat,
            _ => Retention::Kept,
        };
        match retention {
            Retention::Pruned | Retention::Dead | Retention::Shell => {}
            // A short enclosing key disables kept heights for every measured window in the document's one runtime.
            Retention::ShortRepeat => return None,
            Retention::Kept => ports = (true, ports.1 || window.document),
        }
    }
    Some(ports)
}

pub(crate) fn route_restore(
    runtime: &str,
    keep_rows: bool,
    document_window: bool,
    split: bool,
    task: bool,
) -> Result<String, String> {
    let entry_key = "/*native-pop{*/entry.key/*}else{*/key/*}native-pop*/";
    let wait_at = if split {
        "waitAt(path)"
    } else {
        "waiting=true"
    };
    let element_target = format!("if(next===undefined){wait_at};else y=next;");
    let restore_row = if document_window {
        format!(
            "const list=windowLists.get(node);if(list?.port===node){{const next=windowRestore(list,{entry_key},y);{element_target}}}else if(top===recorded)top=windowRestore(list,{entry_key},top);"
        )
    } else if keep_rows {
        format!("const next=windowRestore(windowLists.get(node),{entry_key},y);{element_target}")
    } else {
        String::new()
    };
    let (before, after, reached) = if document_window {
        let pending = if split {
            "if(top===undefined){top=recorded;waiting=outside=true;}"
        } else {
            "if(top===undefined){top=recorded;waiting=true;}"
        };
        (
            "const [left,recorded]=saved?.window||[0,0];let top=recorded;",
            pending,
            "left||Math.abs(scrollY-top)>=1",
        )
    } else {
        let reached = if task {
            "left||scrollY!==top"
        } else {
            "saved.window[0]||scrollY!==saved.window[1]"
        };
        ("", "const [left,top]=saved?.window||[0,0];", reached)
    };
    let (binding, element_reached) = if keep_rows {
        ("let", "Math.abs(node.scrollTop-y)>=1")
    } else {
        ("const", "node.scrollTop!==y")
    };
    crate::control_emission::parts(
        runtime,
        &[
            ("scroll-binding", binding),
            ("restore-row", &restore_row),
            ("element-reached", element_reached),
            ("window-before", before),
            ("window-after", after),
            ("window-reached", reached),
        ],
    )
}

pub(crate) fn containment(plan: &Plan) -> bool {
    plan.nodes.iter().enumerate().any(|(i, node)| {
        !windows(plan).contains_key(&i)
            && binding(plan, &node, BindingKind::Prop, PropId::Virtualized as u16).is_some()
    })
}

pub(crate) fn unwindowed_reach(plan: &Plan) -> bool {
    plan.nodes.iter().enumerate().any(|(i, node)| {
        !windows(plan).contains_key(&i)
            && node
                .handlers
                .iter()
                .any(|id| plan.handler(id).event == EventKind::Reachend)
    })
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Selection {
    document: bool,
    element: bool,
    proven: bool,
    estimated: bool,
    measured_document: bool,
    measured_element: bool,
    padded: bool,
    pins: bool,
    keep: bool,
    resize_pitch: bool,
    unpinned: bool,
    pub reach: bool,
    pub measured_reach: bool,
    pub measured_end: bool,
    start: bool,
    end: bool,
    pub scroll: bool,
    pub(crate) fragments: bool,
    pub(crate) patch_items: bool,
    literal_items: bool,
    fragment_children: bool,
    pub edge_margin: bool,
    pub margin: Option<EdgeMargin>,
    no_edge_margin: bool,
    pub lazy: bool,
    pub page_items_indexed: Option<bool>,
    pub recycle: bool,
    no_recycle: bool,
}

impl Selection {
    pub(crate) fn merge_from(&mut self, other: &Self) {
        self.document |= other.document;
        self.element |= other.element;
        self.proven |= other.proven;
        self.estimated |= other.estimated;
        self.measured_document |= other.measured_document;
        self.measured_element |= other.measured_element;
        self.padded |= other.padded;
        self.pins |= other.pins;
        self.keep |= other.keep;
        self.resize_pitch |= other.resize_pitch;
        self.unpinned |= other.unpinned;
        self.reach |= other.reach;
        self.measured_reach |= other.measured_reach;
        self.measured_end |= other.measured_end;
        self.start |= other.start;
        self.end |= other.end;
        self.scroll |= other.scroll;
        self.fragments |= other.fragments;
        self.patch_items |= other.patch_items;
        self.literal_items |= other.literal_items;
        self.fragment_children |= other.fragment_children;
        self.edge_margin |= other.edge_margin;
        if self.margin.is_none() {
            self.margin = other.margin;
        }
        self.no_edge_margin |= other.no_edge_margin;
        self.lazy |= other.lazy;
        self.page_items_indexed = self.page_items_indexed.or(other.page_items_indexed);
        self.recycle |= other.recycle;
        self.no_recycle |= other.no_recycle;
    }

    pub(crate) fn include(&mut self, window: Window) {
        self.document |= window.document;
        self.element |= !window.document;
        self.proven |= !window.measured;
        self.estimated |= window.measured;
        self.measured_document |= window.measured && window.document;
        self.measured_element |= window.measured && !window.document;
        self.padded |= window.padded;
        self.pins |= window.pins;
        self.keep |= window.keep.is_some();
        self.resize_pitch |= window.estimate.is_some();
        self.unpinned |= !window.pins;
        if window.start || window.end {
            let previous = self.margin.and_then(EdgeMargin::uniform);
            let margin = if self.reach && previous != window.margin {
                None
            } else {
                window.margin
            };
            self.margin = if self.end || window.end {
                margin
            } else {
                Some(EdgeMargin::start_only(margin))
            };
            self.reach = true;
        }
        self.measured_reach |= (window.start || window.end) && window.measured;
        self.measured_end |= window.end && window.measured;
        self.start |= window.start;
        self.end |= window.end;
        self.scroll |= window.scroll;
        self.fragments |= window.fragments;
        self.patch_items |= window.patch_items;
        self.literal_items |= !window.patch_items;
        self.fragment_children |= window.fragment_children;
        self.edge_margin |= window.edge_margin;
        self.no_edge_margin |= !window.edge_margin;
        self.no_recycle |= !window.recycle;
    }

    pub(crate) fn include_lazy(&mut self, window: Window) {
        self.lazy |= window.lazy;
        self.recycle |= window.recycle;
    }

    pub(crate) fn estimated(self) -> bool {
        self.estimated
    }

    pub(crate) fn enabled(self) -> bool {
        self.proven || self.estimated
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Runtime flags mirror emission facts."
)]
pub(crate) fn runtime(
    development: bool,
    (record_scroll, keep_heights): (bool, bool),
    route_links: bool,
    selection: Selection,
    baked: bool,
    retained: bool,
    intersection: bool,
    (scoped, qualified_keys, scoped_ids): (bool, bool, bool),
) -> Result<String, String> {
    let counter = |body| if development { body } else { "" };
    let optional = |enabled, body| if enabled { body } else { "" };
    let pins = |body| optional(selection.pins || selection.edge_margin, body);
    let focus = |body| if selection.pins { body } else { "" };
    let margin = |body| if selection.edge_margin { body } else { "" };
    let measured = |body| if selection.estimated { body } else { "" };
    let kept = keep_heights && selection.estimated;
    let keep = |body| if kept { body } else { "" };
    let fresh = kept && selection.measured_reach;
    let fresh_only = |body| if fresh { body } else { "" };
    let approach = |body| if selection.measured_end { body } else { "" };
    let cold = |body| if baked { body } else { "" };
    let save_height = selection.reach || selection.measured_element;
    let fragments = |body| if selection.fragments { body } else { "" };
    let fragment_count = optional(
        selection.fragment_children,
        "node.windowRowWork.fragmentNodes=0;",
    );
    let either_port = selection.document && selection.element;
    let mixed_extent = selection.proven && selection.estimated;
    let mixed_pins = selection.pins && selection.unpinned;
    let mixed_margin = selection.edge_margin && selection.no_edge_margin;
    let mixed_items = selection.patch_items && selection.literal_items;
    let mixed_recycle = selection.recycle && selection.no_recycle;
    let lazy_parts = lazy::parts(
        development,
        selection,
        mixed_items,
        mixed_recycle,
        retained,
        (scoped, qualified_keys, scoped_ids),
    )?;
    let remove_items = "if(changed[0]<before.length)for(const [i,slot]of state.slots)\n    if(!keys.has(slot.dataset.k.slice(2)))windowRemoveSlot(state,i,slot);";
    let patch_items = concat!(
        "if(changed[0]<before.length&&state.slots.size)windowPatchBand(state,rows,keys);\n",
        "  else for(const [i,slot]of state.slots){\n",
        "    const next=rows[keys.get(slot.dataset.k.slice(2))];\n",
        "    if(next)windowPatchItem(slot,next);\n",
        "    else windowRemoveSlot(state,i,slot);\n",
        "  }"
    );
    let mounted_items = if mixed_items {
        format!("if(state.patchItems){{{patch_items}}}else {remove_items}")
    } else if selection.patch_items {
        patch_items.to_owned()
    } else {
        remove_items.to_owned()
    };
    let port_part = |element, document, both| match (selection.element, selection.document) {
        (true, true) => both,
        (false, true) => document,
        _ => element,
    };
    let kept_port =
        |element, document, both| match (selection.measured_element, selection.measured_document) {
            (true, true) => both,
            (false, true) => document,
            _ => element,
        };
    let extent = |publish: &str, proven: &str| {
        if mixed_extent {
            format!("if(state.publish){publish}else {proven}")
        } else if selection.estimated {
            publish.to_owned()
        } else {
            proven.to_owned()
        }
    };
    let measured_port = port_part("port", "rail", "port===node?port:rail");
    let direct_width = kept && !either_port;
    let width_argument = if direct_width {
        String::new()
    } else {
        format!("{measured_port},")
    };
    let listen_pins = "node.addEventListener('focusout',queue,{signal});document.addEventListener('selectionchange',queue,{signal});";
    // Start each gesture against the published rail, including a rail
    // that an accepted append has published before mounting its rows.
    let live_offset = port_part(
        "y",
        "-rail.getBoundingClientRect().top",
        "(port===node?y:-rail.getBoundingClientRect().top)",
    );
    // Window offsets are relative to the first row. Only DOM reads and writes
    // include the gap between the top of the scrollport and the rail.
    let inset = optional(selection.padded, "-(state.inset??0)");
    let padding = optional(selection.padded, "+(state.inset??0)");
    let samples = counter("node.windowRowWork.endMoves++;");
    let end_work = approach("endMoves:0,");
    let snapshot = if selection.measured_end {
        format!(
            concat!(
                "const s=state,y=port.scrollTop,d=y-(s.y||0);s.y=y;",
                "if(d&&s.total&&node._edgeQueue){{{samples}",
                "let a=s.scrolling&&s.a;if(!a){{const x={live_offset}{inset}-d;a=s.a={{n:s.total,o:x,x,h:port.clientHeight}};}}",
                "a.o=Math.min(a.o,a.x+=d);}}"
            ),
            live_offset = live_offset,
            inset = inset,
            samples = samples
        )
    } else {
        String::new()
    };
    // A measured end distinguishes retreat from forward travel. The rail's
    // gesture owner only reads whether scrolling is active.
    let scroll = if mixed_extent && selection.measured_end {
        format!("if(state.observer){{{snapshot}s.scrolling=d<0?-1:1;}}")
    } else if mixed_extent {
        "if(state.observer)state.scrolling=true;".into()
    } else if selection.measured_end {
        format!("{snapshot}s.scrolling=d<0?-1:1;")
    } else {
        measured("state.scrolling=true;").to_owned()
    };
    let scroll_report = optional(
        selection.scroll,
        "if(row.windowScroll)state.scrollPending=true;",
    );
    let relative = |expr: &str| match selection.padded {
        true => format!("({expr}){inset}"),
        false => expr.to_owned(),
    };
    let read_offset = relative(port_part(
        "port.scrollTop",
        "-rail.getBoundingClientRect().top",
        "port===node?port.scrollTop:-rail.getBoundingClientRect().top",
    ));
    let raw = format!("offset{padding}");
    let element = format!("node.scrollTo({{top:{raw},behavior:'instant'}});");
    let document = "window.scrollTo({top:scrollY+rail.getBoundingClientRect().top+offset,behavior:'instant'});";
    let both = format!("{{if(port===node){element}else {document}}}");
    let scroll_owner = port_part(&element, document, &both);
    let correct = if mixed_extent {
        format!("{{if(state.move)state.move(offset);else {scroll_owner}}}")
    } else if selection.estimated {
        "state.move(offset);".into()
    } else {
        scroll_owner.into()
    };
    let anchor_active = port_part(
        "actual>0",
        "actual>=0&&port.scrollTop>0",
        "(port===node?actual>0:actual>=0&&port.scrollTop>0)",
    );
    let revise = "rows,key,actual-top,actual";
    let place = if selection.fragments {
        "windowBand(node,state,undefined,true);"
    } else {
        "windowBand(node,state,true);"
    };
    // A retained key must move inside the last index unless the list grows.
    // Remember the transition here; two accepted turns can precede one band.
    let rearm = if selection.end {
        "const len=rows.length;state.arm||=!len||keys.get(before.at(-1)?.key)<len-(len<=before.length);"
    } else {
        ""
    };
    #[rustfmt::skip]
    let mut source = crate::control_emission::parts(
        include_str!("list-window.js"),
        &[
            ("check-pitch",if selection.resize_pitch {"state.nextPitch=pitch;if(state.next===rows&&pitch!==state.pitch)state.queue();"}else{""}),
            ("declared-pins", if selection.keep {"if(row.windowKeep)windowKeep(state,rows,row.windowKeep);"} else {""}),
            // A newly built subtree can receive a focus command as soon as the turn mounts it.
            ("detached-pins", if selection.keep {"&&!state.requestPins"} else {""}),
            ("hidden-pins", if selection.keep {"&&!state.requestPins"} else {""}),
            ("deliver-pins", if selection.keep {"if(state.requestPins)windowBand(node,state);"} else {""}),
            ("include-pins", if selection.keep {"for(const i of state.authoredPins||[])if((i<first||i>=end)&&!pins.includes(i))pins.push(i);state.requestPins=false;"}else{""}),
            ("height-holder", keep("const windowHeights=new Map();")),
            ("reuse-heights", keep("if(state.reuse){state.reuse=0;state.revise(rows);}")),
            ("keep-leading", &if kept {
                let guard = if mixed_extent { "if(state.heights)" } else { "" };
                format!("{guard}for(const key of state.heights.keys())if(!state.keys.has(key))state.heights.delete(key);")
            } else { String::new() }),
            ("retry-before", keep("const i=state.indexed;")),
            ("retry-after", &if kept {
                let identity = crate::route_scroll::RETRY_IDENTITY;
                format!("i!==state.indexed&&{identity}&&routeScrollRestore(true);")
            } else { String::new() }),
            ("leading", &if kept {
                let guard = if mixed_extent { "if(state.heights)" } else { "" };
                let document = kept_port("", ",scrollY+offset-actual", ",port===node?undefined:scrollY+offset-actual");
                let scrolled = kept_port("", "&&scrollY>0", "&&(port===node||scrollY>0)");
                format!("// The last band records the row before route placement can clamp the port.\n  {guard}state.leading=offset>0{scrolled}&&rows[start]?[rows[start].key,offset-offsetAt(start),{raw}{document}]:null;\n  ")
            } else { String::new() }),
            ("cold-rail", cold("node.firstElementChild||")),
            ("cold-style", cold("if(!rail.style.position)")),
            ("port", port_part("node", "document.scrollingElement", "row.windowDocument?document.scrollingElement:node")),
            ("scroll-target", port_part("node", "document", "port===node?node:document")),
            ("queue-inset", inset),
            ("make-extent", if selection.proven {
                "offsetAt:i=>i*pitch,rowAt:y=>Math.max(0,Math.floor(y/pitch)),"
            } else { "" }),
            ("item-selection", if mixed_items { "patchItems:row.windowPatch," } else { "" }),
            ("padding-selection", optional(selection.padded, "padded:row.windowPadded,")),
            ("read-padding", optional(selection.padded, "state.inset=state.padded?parseFloat(getComputedStyle(node).paddingTop)||0:0;")),
            ("recycle-selection", lazy_parts.recycle_selection),
            ("close-scopes", &lazy_parts.close_scopes),
            ("discover-open", lazy_parts.discover_open),
            ("discover-start", if selection.page_items_indexed.is_some() { "rows._publish?.(before)??" } else { "" }),
            ("discover-close", lazy_parts.discover_close),
            ("slot-scope-drop", lazy_parts.slot_scope_drop),
            ("clear-stub", lazy_parts.clear_stub),
            ("leave-slot", &lazy_parts.leave_slot),
            ("pool-init", ""),
            ("enter-slot", &lazy_parts.enter_slot),
            ("pool-drain", lazy_parts.pool_drain),
            ("drop-node-scope", lazy_parts.drop_node_scope),
            ("mounted-items", &mounted_items),
            ("item-runtime", &lazy_parts.patch_runtime),
            ("slot-item", &lazy_parts.slot_item),
            // Resize delivery can move existing slots. Band membership and rail size wait for the frame.
            (
                "resize",
                if mixed_extent {
                    format!("entries=>{{if(state.resize?.(entries)&&state.rows===state.next){place}queue();}}")
                } else if selection.estimated {
                    format!("entries=>{{if(state.resize(entries)&&state.rows===state.next){place}queue();}}")
                } else {
                    "queue".into()
                }.as_str(),
            ),
            ("placement-argument", measured(",placing")),
            ("measured-placement", &if selection.estimated {
                let count = counter("windowWork.positions++;");
                let restore = if mixed_extent {
                    "offset=state.restore?.(offset,actual-top,placing)??offset;"
                } else {
                    "offset=state.restore(offset,actual-top,placing);"
                };
                format!("{restore}if(placing){{if(changed)for(const [i,slot]of slots){{{count}slot.style.top=offsetAt(i)+'px';}}if(offset!==actual){correct}return;}}")
            } else {
                String::new()
            }),
            (
                "measured-port",
                &if selection.estimated {
                    let guard = if mixed_extent {
                        "if(row.windowEstimate)"
                    } else {
                        ""
                    };
                    format!(
                        "{guard}measuredWindowExtent(state,observer,{width_argument}signal,scrollTarget);"
                    )
                } else {
                    String::new()
                },
            ),
            ("observe-document-rail", port_part("", "observer.observe(rail);", "if(port!==node)observer.observe(rail);")),
            ("port-rect", port_part(
                "",
                "const rect=rail.getBoundingClientRect();",
                "const rect=port===node?null:rail.getBoundingClientRect();",
            )),
            ("hidden-document-rail", port_part("", "||!rect.width&&!rect.height", "||rect&&!rect.width&&!rect.height")),
            ("scroll-record", if selection.scroll { "scrollRecord:row.windowScroll," } else { "" }),
            ("fragment-open", fragments("if(row.windowFragment)windowFragmentLists.add(state);")),
            ("fragment-close", fragments("windowFragmentLists.delete(state);")),
            ("fragment-queue", fragments("if(row.windowFragment)windowQueueFragment();")),
            ("fragment-argument", fragments(",landing")),
            ("fragment-offset", fragments("if(landing!==undefined)offset=offsetAt(landing);")),
            ("fragment-write", fragments("landing===undefined&&")),
            ("fragment-work", &format!("{}{}", fragments(counter("node.windowRowWork.fragments=0;")), counter(fragment_count))),
            (
                "scroll-queue",
                &if scroll.is_empty() && scroll_report.is_empty() {
                    "onScroll".to_owned()
                } else {
                    format!("event=>{{{scroll}{scroll_report}onScroll(event);}}")
                },
            ),
            ("report-scroll", if selection.scroll {
                "if(state.scrollPending){state.scrollPending=false;state.reportScroll?.(windowScrollEvent(state));}"
            } else { "" }),
            ("disconnect-intersection", if intersection { "node._windowIntersection?.disconnect();" } else { "" }),
            (
                "mark-keys",
                &format!("{rearm}{}", if mixed_extent {
                    "state.markKeys?.(changed);"
                } else {
                    measured("state.markKeys(changed);")
                }),
            ),
            ("prepare-extent", &extent(
                "state.publish(state.offsetAt(rows.length));",
                "state.rail.style.height=(rows.length*pitch)+'px';",
            )),
            ("observe-approach", &if selection.measured_end {
                let frame = if selection.fragments { "!placing&&landing===undefined" } else { "!placing" };
                let count = counter("windowWork.endObservations=(windowWork.endObservations??0)+1;");
                format!("if({frame}&&state.a){{{count}if(state.a.h!==height)state.a=null;}}")
            } else { String::new() }),
            ("edge-height", if save_height { "state.height=" } else { "" }),
            ("read-offset", &relative(port_part("port.scrollTop", "-rect.top", "rect?-rect.top:port.scrollTop"))),
            ("read-clamped", &read_offset),
            // CSS Scroll Anchoring suppresses adjustments at a scroller's zero offset.
            // https://drafts.csswg.org/css-scroll-anchoring/#suppression-triggers
            ("anchor-active", anchor_active),
            ("key-offset", if kept {
                "offset=windowOffset(state,key,offset-top)??offset;"
            } else if record_scroll {
                "offset=windowOffset(state,key,offset-top,rows)??offset;"
            } else {
                "const i=state.keys.get(key)??-1;\nif(i>=0)offset+=offsetAt(i)-top;"
            }),
            ("shrink-source", &extent(
                "state.publish(offsetAt(rows.length),true);",
                "rail.style.height=offsetAt(rows.length)+'px';",
            )),
            ("revise-extent", &if mixed_extent {
                format!("changed=state.revise?.({revise})||changed;")
            } else if selection.estimated {
                format!("changed=state.revise({revise})||changed;")
            } else { String::new() }),
            ("unwatch-band", measured("for(const slot of slots.values())if(slot.parentElement!==rail)state.observer?.unobserve(slot);")),
            ("observe", measured("state.observer?.observe(slot);")),
            ("observe-crossing", measured("state.observer?.observe(slot);")),
            ("unobserve", measured("state.observer?.unobserve(slot);")),
            (
                "publish-extent",
                if mixed_extent {
                    "if(state.revise)state.publish(offsetAt(rows.length));"
                } else {
                    measured("state.publish(offsetAt(rows.length));")
                },
            ),
            ("scroll-owner", &correct),
            ("adopt", cold("windowAdopt(state,rows);")),
            (
                "edge-margin",
                if mixed_margin {
                    "edgeMargin:row.windowMargin,"
                } else {
                    ""
                },
            ),
            (
                "read-pins",
                &format!(
                    "{}{}{}{}{}",
                    pins(if selection.pins {
                        "const pins=[],"
                    } else {
                        "const pins=[];"
                    }),
                    focus("selection=document.getSelection();"),
                    if mixed_pins {
                        "if(node._windowPins)"
                    } else {
                        ""
                    },
                    focus(concat!(
                        "for(let target of [document.activeElement,",
                        "selection?.isCollapsed?null:selection?.anchorNode,selection?.isCollapsed?null:selection?.focusNode]){",
                        "while(target&&target.parentElement!==rail)target=target.parentElement;",
                        "if(!target)continue;let i=Number(target.getAttribute('aria-posinset'))-1;",
                        "const key=target.firstElementChild?.dataset.k;",
                        "if(changed&&rows[i]?.key!==key)i=state.keys.get(key)??-1;",
                        "if(i>=0&&(i<first||i>=end)&&!pins.includes(i))pins.push(i);}"
                    )),
                    if mixed_margin {
                        "if(state.edgeMargin)windowEdgePins(state,first,end,offset,height,pins);"
                    } else {
                        margin("windowEdgePins(state,first,end,offset,height,pins);")
                    },
                ),
            ),
            (
                "listen-pins",
                &if mixed_pins {
                    format!("if(row.windowPins){{node._windowPins=true;{listen_pins}}}")
                } else {
                    focus(listen_pins).to_owned()
                },
            ),
            ("enter-band", if selection.edge_margin || selection.keep { "const enter=" }
                else { "windowOutside(first,end,state.first,state.end," }),
            ("finish-band", if selection.edge_margin || selection.keep {
                ";windowOutside(first,end,state.first,state.end,enter);for(const i of pins)enter(i);"
            } else { ");" }),
            ("order-leading-pin", if selection.keep {"if(i<first&&!next)next=slots.get(first)||null;"} else if selection.start {
                margin("if(i<first&&!next)next=slots.get(first)||null;")
            } else { "" }),
            ("same-pins", pins("&&pins.join()===state.pins?.join()")),
            ("same-offset", measured(if selection.fragments {
                "&&(landing!==undefined||offset===actual)"
            } else {
                "&&offset===actual"
            })),
            ("keep-pin", pins("if(pins.includes(i))return;")),
            ("merge-pins", pins(".concat(pins).sort((a,b)=>a-b)")),
            ("leave-pins", pins("for(const i of state.pins||[])if(i<first||i>=end)leave(i);")),
            ("order-pins", pins("for(const pin of pins)if(pin>i&&(!next||pin<Number(next.getAttribute('aria-posinset'))-1))next=slots.get(pin);")),
            ("skip-pin", pins("if(slots.has(i))return;")),
            ("save-pins", pins("state.pins=pins;")),
            ("queue-edge", match (selection.start, selection.end) {
                (true, true) => "node._edgeQueue?.();node._startQueue?.();",
                (true, false) => "node._startQueue?.();",
                (false, true) => "node._edgeQueue?.();",
                _ => "",
            }),
            ("reset-rail-slots", if retained { "rail._slots=null;" } else { "" }),
            ("work-init", &if development {
                format!("node.windowRowWork={{{end_work}frames:0,reads:0,positions:0,mounted:0,removed:0,patches:0,prefix:0,measurements:0,discovered:0,reindexed:0}};")
            } else { String::new() }),
            ("work-discover", counter("node.windowRowWork.discovered++;")),
            ("work-frame", counter("const windowWork=node.windowRowWork;windowWork.frames++;windowWork.reads+=2;")),
            ("work-leave", counter("const work=state.node.windowRowWork;work.positions++;work.removed++;")),
            ("work-enter", counter("windowWork.positions++;windowWork.mounted++;windowWork.patches++;")),
            ("work-publish", counter("windowWork.positions+=wanted.length;windowWork.patches+=wanted.length;")),
        ],
    )?;
    for (selected, runtime) in [
        (baked, include_str!("list-window-baked.js")),
        (
            baked || selection.scroll || selection.keep,
            include_str!("list-window-item.js"),
        ),
        (selection.scroll, include_str!("list-window-scroll.js")),
        (selection.keep, include_str!("list-window-keep.js")),
        (intersection, include_str!("list-window-intersection.js")),
    ] {
        if selected {
            source.push_str(runtime);
        }
    }
    source.push_str(&lazy_parts.lazy_runtime);
    if record_scroll {
        let anchor = crate::routes::select_template(
            include_str!("list-window-anchor.js"),
            "window-kept",
            kept,
        );
        let next = format!("next{padding}");
        let mixed = format!("y+({next}-a[3])");
        let parts: &[(&str, &str)] = if kept {
            &[
                ("recorded-offset", kept_port("a[3]", "a[4]", "(a[4]??a[3])")),
                ("restored-offset", kept_port(&next, "y+(next-a[3])", &mixed)),
            ]
        } else {
            &[("offset-read", &read_offset)]
        };
        source.push_str(&crate::control_emission::parts(&anchor, parts)?);
    }
    if selection.edge_margin {
        let uniform_margin = selection.margin.and_then(EdgeMargin::uniform);
        let (read, [before, after]) = match uniform_margin {
            Some(margin) => ("", margin.expressions("height")),
            None => (
                "const [before,after]=listEdgeMargins(node,height);",
                ["before".into(), "after".into()],
            ),
        };
        source.push_str(&crate::control_emission::parts(
            include_str!("list-window-edge.js"),
            &[
                ("margins", read),
                ("leading-edge", &if selection.start {
                    format!("if(first>0&&node._startQueue&&offsetAt(1)>offset-({before})&&!pins.includes(0))pins.push(0);")
                } else { String::new() }),
                ("trailing-edge", &if selection.end {
                    let nearby = format!("offsetAt(last)<offset+height+{after}");
                    let nearby = if selection.measured_end {
                        let seen = format!("state.near?.(height,{after})");
                        if before == "0" && after == "0" {
                            seen
                        } else if uniform_margin.is_none() {
                            format!("(({before}>0||{after}>0)&&{nearby}||{seen})")
                        } else {
                            format!("({nearby}||{seen})")
                        }
                    } else {
                        nearby
                    };
                    format!("if(last>=end&&node._edgeQueue&&{nearby}&&!pins.includes(last))pins.push(last);")
                } else { String::new() }),
            ],
        )?);
    }
    if selection.fragments {
        if selection.fragment_children {
            let arg = counter(",work");
            let count = counter("work.fragmentNodes++;");
            source.push_str(&format!(
                "function windowFragmentRow(row,id{arg}){{{count}return row.attrs.id===id||row.children?.some(child=>windowFragmentRow(child,id{arg}));}}\n"
            ));
        }
        source.push_str(&crate::control_emission::parts(
            include_str!("list-window-fragment.js"),
            &[
                (
                    "fragment-read",
                    counter("state.node.windowRowWork.fragments++;"),
                ),
                (
                    "fragment-match",
                    if selection.fragment_children {
                        if development {
                            "windowFragmentRow(row,id,state.node.windowRowWork)"
                        } else {
                            "windowFragmentRow(row,id)"
                        }
                    } else {
                        "row.attrs.id===id"
                    },
                ),
                (
                    "fragment-target",
                    if selection.fragment_children {
                        "document.getElementById(id)"
                    } else {
                        "state.slots.get(index)?.firstElementChild"
                    },
                ),
                (
                    "click-fallback",
                    if route_links {
                        "if(!window.navigation)"
                    } else {
                        ""
                    },
                ),
            ],
        )?);
    }
    if selection.estimated {
        let work = counter("node.windowRowWork.prefix++;");
        let template = crate::routes::select_template(
            include_str!("list-window-measured.js"),
            "window-element",
            selection.measured_element,
        );
        let extent = crate::control_emission::parts(
            &template,
            &[
                ("pitch-binding", if selection.resize_pitch {"let"}else{"const"}),
                ("apply-pitch",if selection.resize_pitch {"if(state.nextPitch&&pitch!==state.nextPitch){pitch=state.pitch=state.nextPitch;invalid=true;}"}else{""}),
                (
                    "height-table",
                    keep(concat!(
                        "const key=JSON.stringify([routeTop()[0],node.dataset.k]),",
                        "heights=windowHeights.get(key)??new Map();\n",
                        "windowHeights.delete(key);\n",
                        "if(windowHeights.size===32)windowHeights.delete(windowHeights.keys().next().value);\n",
                        "windowHeights.set(key,heights);\n",
                    )),
                ),
                ("heights", if kept { "" } else { "heights=new Map()," }),
                (
                    "height-reuse",
                    keep("state.reuse=(state.heights=heights).size;"),
                ),
                ("width-parameter", if direct_width { "" } else { "widthTarget," }),
                ("width-target", if direct_width { measured_port } else { "widthTarget" }),
                ("width-local", if kept { "" } else { "width," }),
                (
                    "width-observed",
                    if kept {
                        "if((heights.width??next)!==next)reset();\n        heights.width=next;"
                    } else {
                        "if(width!==undefined&&width!==next)reset();\n        width=next;"
                    },
                ),
                ("indexed-rows", keep("state.indexed=")),
                ("fresh-heights", fresh_only("const fresh=new Set();")),
                ("clear-fresh", fresh_only("fresh.clear();")),
                (
                    "forget-height",
                    if fresh {
                        "{heights.delete(oldKey);fresh.delete(oldKey);}"
                    } else {
                        "heights.delete(oldKey);"
                    },
                ),
                ("record-fresh", fresh_only("fresh.add(key);")),
                ("measured-keys", if fresh { "fresh" } else { "heights" }),
                ("work-add", work),
                ("work-sum", work),
                ("work-search", work),
                (
                    "work-anchor",
                    counter(
                        "node.windowRowWork.resetChecks=(node.windowRowWork.resetChecks??0)+1;",
                    ),
                ),
                (
                    "work-correct",
                    counter(
                        "node.windowRowWork.corrections=(node.windowRowWork.corrections??0)+1;",
                    ),
                ),
                (
                    "retire-approach",
                    approach("if(positions.length){state.a=null;state.y=port.scrollTop;}"),
                ),
                ("reset-approach", approach("state.a=null;")),
                (
                    "reset-rail",
                    // A reset can replace the old rail during travel if the
                    // current viewport still fits at the same offset.
                    approach(
                        "const n=next.length*pitch;if(node._edgeQueue&&actual+state.height<=n)state.publish(n,true);",
                    ),
                ),
                ("travel-before", ""),
                ("scroll-owner", scroll_owner),
                (
                    "save-travel",
                    if selection.measured_end {
                        "state.y=port.scrollTop;if(anchor)anchor.y=state.y;"
                    } else {
                        "if(anchor)anchor.y=port.scrollTop;"
                    },
                ),
                (
                    "focus-reset",
                    focus("node.addEventListener('focusin',()=>{anchor=undefined;},{signal});"),
                ),
                (
                    "approached",
                    &if selection.measured_end {
                        let count = counter(
                            "const work=node.windowRowWork,key=c?'endChecks':'endPins';work[key]=(work[key]??0)+1;",
                        );
                        // A height change invalidates reach on the old rail, as a width reset does.
                        format!(
                            "state.near=(h,m,c)=>{{{count}const a=state.a;return a?.h===h&&a.n>a.o+h+m&&a.n<=a.x+h+m&&a.n;}};"
                        )
                    } else {
                        String::new()
                    },
                ),
                ("work-reindex", counter("node.windowRowWork.reindexed++;")),
                (
                    "work-measure",
                    counter("node.windowRowWork.measurements++;"),
                ),
            ],
        )?;
        source.push_str(&extent);
    }
    if development {
        return Ok(source);
    }
    // Only the runtime templates and their fixed parts enter this fragment.
    let mut release = String::with_capacity(source.len());
    for line in source.lines().map(str::trim) {
        if !line.is_empty() && !line.starts_with("//") {
            release.push_str(line);
            release.push('\n');
        }
    }
    Ok(release)
}

#[cfg(test)]
mod tests;
