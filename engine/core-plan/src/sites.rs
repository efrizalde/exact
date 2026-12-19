//! Static publications in the same mount order as the session.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::vocab::{NodeType, PropId};
use exact_core::layout_seam::LayoutKind;
use exact_plan::{BindingKind, EventKind, NodesId, Opcode, Plan, StrId};

pub(super) fn literal_clip_rule(
    p: &Plan,
    n: &exact_plan::NodesRow,
    b: &exact_plan::BindingsRow,
) -> bool {
    NodeType::from_wire(n.node_type)
        .is_some_and(|ty| matches!(ty, NodeType::Svg | NodeType::SvgGroup) || ty.is_svg_shape())
        && crate::literal_value(p, b)
            .is_some_and(|v| matches!(v.as_str(), Some("nonzero" | "evenodd")))
}

/// Whole minutes since midnight for a canonical HH:mm control value.
pub fn clock_minutes(value: &str) -> Option<u16> {
    let [a @ b'0'..=b'2', b @ b'0'..=b'9', b':', c @ b'0'..=b'5', d @ b'0'..=b'9'] =
        *value.as_bytes()
    else {
        return None;
    };
    let hours = (a - b'0') * 10 + (b - b'0');
    (hours < 24).then(|| u16::from(hours) * 60 + u16::from((c - b'0') * 10 + (d - b'0')))
}

/// A site's enclosing node: its parent, else the parent of its arm's region.
pub(super) fn enclosing(p: &Plan, n: NodesId) -> Option<NodesId> {
    enclosing_row(p, &p.node(n))
}

pub(super) fn enclosing_row(p: &Plan, node: &exact_plan::NodesRow) -> Option<NodesId> {
    if node.parent.is_some() {
        return node.parent;
    }
    let mut arm = node.arm;
    while let Some(a) = arm {
        let region = p.region(p.arm(a).region);
        if region.parent.is_some() {
            return region.parent;
        }
        arm = region.arm;
    }
    None
}

/// Nodes above a mounted site, including the starting node. A definition can
/// mount at every use. A fill mounts only at the outlets of its own caller.
pub fn ancestor_nodes(
    p: &Plan,
    start: Option<NodesId>,
    start_arm: Option<exact_plan::ArmsId>,
) -> Vec<NodesId> {
    ancestors_until(p, start, start_arm, None, |_| false)
}

/// Only follow paths whose first mounted node has the requested kind.
/// Include the first boundary on each such path.
pub(super) fn ancestors_until(
    p: &Plan,
    start: Option<NodesId>,
    start_arm: Option<exact_plan::ArmsId>,
    first: Option<NodeType>,
    boundary: impl Fn(&exact_plan::NodesRow) -> bool,
) -> Vec<NodesId> {
    use alloc::collections::{BTreeMap, BTreeSet};
    #[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
    enum Path {
        Caller,
        Outlet,
        OutletBeforeParent,
    }
    let mut nodes = BTreeMap::<u32, [bool; 3]>::new();
    let mut arms = BTreeSet::new();
    let mut waiting = BTreeMap::new();
    let mut out = Vec::new();
    let mut stack = Vec::new();
    let mut initial = Some((start, start_arm, Path::Caller, first.is_some()));
    let mut fills = None;
    while let Some((node, arm, path, pending)) = initial.take().or_else(|| stack.pop()) {
        if let Some(id) = node {
            let n = p.node(id);
            if pending && NodeType::from_wire(n.node_type) != first {
                continue;
            }
            let seen = nodes.entry(id.0).or_default();
            if !seen.contains(&true) {
                out.push(id);
            }
            if !core::mem::replace(&mut seen[path as usize], true) && !boundary(&n) {
                stack.push((n.parent, n.arm, path, false));
            }
            continue;
        }
        let Some(arm) = arm else { continue };
        if !arms.insert((arm.0, path, pending)) {
            continue;
        }
        let r = p.region(p.arm(arm).region);
        if r.parent.is_some() || r.arm.is_some() {
            stack.push((r.parent, r.arm, path, pending));
            continue;
        }
        // A slot can forward another fill before the first mounted node.
        // Resume only the callers that entered with the same requirement.
        if path == Path::Caller {
            for u in &p.component_uses {
                if p.component_def(u.def).arm == arm {
                    stack.push((u.parent, u.arm, path, pending));
                }
            }
        } else if let Some(callers) = waiting.get(&(arm.0, path)) {
            for &(parent, arm, outer) in callers {
                stack.push((parent, arm, outer, pending));
            }
        }
        let callers = fills.get_or_insert_with(|| {
            exact_core_regions::template::component_fills(p).collect::<Vec<_>>()
        });
        for &(u, fill) in callers.iter() {
            if fill != arm {
                continue;
            }
            let definition = p.component_def(u.def).arm.0;
            let outlet = if pending {
                Path::OutletBeforeParent
            } else {
                Path::Outlet
            };
            let uses = waiting.entry((definition, outlet)).or_insert_with(Vec::new);
            if uses.is_empty() {
                let slots = p.component_slots.iter().filter(|s| s.def == u.def);
                stack.extend(slots.map(|s| (s.parent, s.arm, outlet, pending)));
            }
            uses.push((u.parent, u.arm, path));
            for remaining in [false, true] {
                if arms.contains(&(definition, outlet, remaining)) {
                    stack.push((u.parent, u.arm, path, remaining));
                }
            }
        }
    }
    out
}

/// The text view must own a single paragraph and be the one drawing its lines.
pub(super) fn native_paragraph(
    p: &Plan,
    id: NodesId,
    glyph_sites: &mut Option<alloc::collections::BTreeSet<u32>>,
) -> bool {
    let promoted = glyph_sites.get_or_insert_with(|| {
        crate::tier2_text_promotions(p, &Default::default())
            .into_iter()
            .map(|r| r.node)
            .collect()
    });
    for at in ancestor_nodes(p, Some(id), None) {
        let node = p.node(at);
        if promoted.contains(&at.0)
            || (at != id
                && matches!(
                    NodeType::from_wire(node.node_type),
                    Some(
                        NodeType::Control
                            | NodeType::Pressable
                            | NodeType::Text
                            | NodeType::TextInput
                    )
                ))
        {
            return false;
        }
        for binding in node.bindings.iter().map(|b| p.binding(b)) {
            use crate::vocab::StyleId as S;
            if binding.kind == BindingKind::Style
                && matches!(
                    S::from_bit(binding.id.into()),
                    Some(S::OverflowWrap | S::TextAlign)
                )
                && !promoted.is_empty()
                && crate::direct(&p.code_at(binding.expr), Opcode::Str).is_none()
            {
                return false;
            }
        }
    }
    true
}

/// A foreground text filter draws the label's own ink, including its font and colour.
pub(super) fn foreground_text(
    plan: &Plan,
    id: NodesId,
    opt_out: &impl Fn(exact_plan::BindingsId, &exact_plan::BindingsRow) -> Option<bool>,
) -> bool {
    use crate::vocab::StyleId as S;
    let node = plan.node(id);
    if node.node_type != NodeType::Text as u8 || !node.handlers.is_empty() {
        return false;
    }
    if node
        .bindings
        .iter()
        .map(|id| (id, plan.binding(id)))
        .any(|(id, b)| match b.kind {
            BindingKind::Prop => b.id == PropId::Href as u16,
            // A missing opt-out row already has its own admission key.
            BindingKind::Style if b.written && crate::style_selection::opt_out_row(b.id) => {
                opt_out(id, &b) == Some(false)
            }
            BindingKind::Style if b.written => !matches!(
                S::from_bit(b.id.into()),
                Some(
                    S::Filter
                        | S::TextColor
                        | S::FontSize
                        | S::FontWeight
                        | S::FontStyle
                        | S::FontFamily
                        | S::TextAlign
                        | S::LineHeight
                        | S::LetterSpacing
                        | S::Opacity
                        | S::Rotate
                        | S::RotateAxis
                        | S::Scale
                        | S::Translate
                        | S::TranslatePercent
                        | S::TranslateZ
                        | S::TransformOrigin
                        | S::Transition
                        | S::LayoutTransition
                        | S::Width
                        | S::Height
                        | S::MaxWidth
                        | S::MaxHeight
                        | S::MinWidth
                        | S::MinHeight
                        | S::AlignSelf
                        | S::MarginLeft
                        | S::MarginRight
                        | S::MarginTop
                        | S::MarginBottom
                )
            ),
            _ => false,
        })
    {
        return false;
    }
    !core::iter::successors(enclosing(plan, id), |&n| enclosing(plan, n)).any(|n| {
        matches!(
            NodeType::from_wire(plan.node(n).node_type),
            Some(NodeType::Control | NodeType::TextInput | NodeType::Text)
        )
    })
}

#[derive(Copy, Clone, Default)]
pub struct Site {
    pub declaration: u32,
    pub node_type: u8,
    /// The literal control type, as the plan's string.
    pub control: Option<StrId>,
    pub root: bool,
    pub clips: bool,
    pub placeholder_colour: Option<[u32; 2]>,
    pub press: bool,
    #[cfg(exact_native)]
    pub content_sizing: bool,
}
impl Site {
    /// The complete handler must be just `nav = back(nav)`. Arguments, forwarded
    /// action placeholders and even one extra write can change the outcome.
    pub fn plain_back(&self, p: &Plan) -> bool {
        let Some(router) = p.router else { return false };
        let node = p.node(NodesId(self.declaration));
        let Some(h) = node
            .handlers
            .iter()
            .map(|id| p.handler(id))
            .find(|h| h.event == EventKind::Press)
        else {
            return false;
        };
        let action = p.action(h.action);
        if h.args.len != 0 || action.params.len != 0 {
            return false;
        }
        let mut code = exact_plan::bytecode::instructions_of(p.read_code_at(action.body).0);
        let mut next = || code.next()?.ok().map(|i| (i.op, i.args[0]));
        let slot = u64::from(router.0);
        next() == Some((Opcode::LoadSlot, slot))
            && next() == Some((Opcode::Call, exact_plan::Stdlib::Back as u64))
            && next() == Some((Opcode::StoreSlot, slot))
            && next() == Some((Opcode::Return, 0))
            && code.next().is_none()
    }

    /// Follow the enclosing declarations through conditional and keyed regions.
    pub fn section_header(p: &Plan, id: NodesId) -> bool {
        let tag = |n| literal_prop(p, &p.node(n), PropId::SemanticTag).map(|s| p.str(s));
        tag(id) == Some("header")
            && enclosing(p, id).is_some_and(|section| {
                tag(section) == Some("section")
                    && enclosing(p, section)
                        .is_some_and(|list| p.node(list).node_type == NodeType::List as u8)
            })
    }

    /// The site with the product's style and clip links; admission through the same
    /// links has refused a plan that needs one the product lacks.
    pub fn with_styles(
        p: &Plan,
        id: exact_plan::NodesId,
        styles: Option<crate::StyleLink>,
        clips: Option<&'static crate::ClipUnit>,
    ) -> Self {
        let node = p.node(id);
        Self {
            declaration: id.0,
            node_type: node.node_type,
            clips: axes(clips, p, &node) == [true, true],
            #[cfg(exact_native)]
            content_sizing: node.node_type == NodeType::TextInput as u8
                && node.bindings.iter().map(|id| p.binding(id)).any(|b| {
                    b.kind == BindingKind::Style
                        && b.id == crate::vocab::StyleId::FieldSizing as u16
                        && crate::direct(&p.code_at(b.expr), Opcode::Str)
                            .is_some_and(|s| p.str(StrId(s)) == "content")
                }),
            placeholder_colour: node
                .bindings
                .iter()
                .map(|id| p.binding(id))
                .filter(|b| {
                    b.kind == BindingKind::Style
                        && b.id == crate::vocab::StyleId::PlaceholderColor as u16
                })
                .last()
                .and_then(|b| {
                    let id = crate::direct(&p.code_at(b.expr), Opcode::Str)?;
                    match styles?(p, &b, &exact_plan::Value::str(p.str(StrId(id))))? {
                        crate::Declaration::PlaceholderColour(pair) => Some(pair),
                        _ => None,
                    }
                }),
            root: node.parent.is_none() && node.arm.is_none(),
            press: press_handler(p, &node),
            control: literal_prop(p, &node, PropId::Type),
        }
    }

    /// Only a compiler default can yield to the native column material.
    #[cfg(exact_native)]
    pub fn implicit_background(&self, p: &Plan) -> bool {
        if (p.route_inspectors.is_empty() && p.route_splits.is_empty())
            || self.declaration == crate::lists::VIEW
        {
            return false;
        }
        let mut found = false;
        for id in p.node(NodesId(self.declaration)).bindings.iter() {
            let b = p.binding(id);
            if b.kind == BindingKind::Style && b.id == crate::vocab::StyleId::BackgroundColor as u16
            {
                if b.written {
                    return false;
                }
                found = true;
            }
        }
        found
    }

    /// The literal control type, read from the plan the site was made from.
    pub fn control<'p>(&self, p: &'p Plan) -> Option<&'p str> {
        self.control.map(|id| p.str(id))
    }
}

pub(super) fn press_handler(p: &Plan, node: &exact_plan::NodesRow) -> bool {
    node.handlers
        .iter()
        .any(|id| p.handler(id).event == EventKind::Press)
}

pub(super) const BUTTON_METRICS: bool = cfg!(any(not(exact_core_product), exact_button_metrics));

fn control_size(b: &exact_plan::BindingsRow) -> bool {
    b.kind == BindingKind::Style && b.id == crate::vocab::StyleId::ControlSize as u16
}

/// The grouped sheet carries a switch metric for the Mac. It never
/// contributes a button operand, even in a plan with sized buttons.
pub fn implicit_control_size(b: &exact_plan::BindingsRow) -> bool {
    !b.written && control_size(b)
}

pub fn button_size_binding(b: &exact_plan::BindingsRow) -> bool {
    b.written && control_size(b)
}

pub fn needs_button_metrics(p: &Plan) -> bool {
    p.bindings.iter().any(|b| button_size_binding(&b))
}

/// The layout operand of a directly authored button size.
pub fn button_size(p: &Plan, b: &exact_plan::BindingsRow) -> Option<u32> {
    let id = crate::direct(&p.code_at(b.expr), Opcode::Str)?;
    button_size_word(p, p.str(StrId(id)))
}

/// Visit each known size. An open binding or an unsupported size fails admission.
pub fn button_sizes(p: &Plan, b: &exact_plan::BindingsRow, mut visit: impl FnMut(u32)) -> bool {
    crate::binding_closed_values(p, b, |value| {
        button_size_word(p, value.as_str()?).map(&mut visit)
    })
    .is_some()
}

fn button_size_word(p: &Plan, raw: &str) -> Option<u32> {
    use exact_core::style_ir::{
        literal::{value_in, Literal},
        StylePropId, StyleValue,
    };
    if crate::theme::any_token(p, raw).is_some() {
        return None;
    }
    match value_in(StylePropId::CONTROL_SIZE, Literal::Str(raw), None)? {
        StyleValue::Keyword(size) => Some(size.into()),
        _ => None,
    }
}

pub fn measured_button_style(word: &str) -> Option<u32> {
    let index = exact_schema::BUTTON_STYLES
        .iter()
        .position(|&s| s == word)?;
    exact_core::layout_seam::measured_button_ordinal(index as u32 + 1)
}

pub(super) fn control_sizing<const SELECT: u32>(
    p: &Plan,
    n: &exact_plan::NodesRow,
    b: &exact_plan::BindingsRow,
) -> bool {
    if !b.written {
        return SELECT & crate::LISTS != 0
            && form_control(p, n) == Some(LayoutKind::Switch)
            && crate::direct(&p.code_at(b.expr), Opcode::Str)
                .is_some_and(|id| p.str(StrId(id)) == "-exact-grouped-switch-size");
    }
    BUTTON_METRICS
        && button(p, n)
        && button_sizes(p, b, |_| {})
        && n.bindings.iter().all(|id| {
            let style = p.binding(id);
            if style.kind != BindingKind::Prop || style.id != PropId::ButtonStyle as u16 {
                return true;
            }
            let mut valid = true;
            crate::closed_string_words(p, &style, |word| {
                valid &= measured_button_style(word).is_some();
            }) && valid
        })
}

pub(super) fn editor_sizing(
    plan: &Plan,
    node: &exact_plan::NodesRow,
    binding: &exact_plan::BindingsRow,
) -> bool {
    if node.node_type != NodeType::TextInput as u8
        || literal_prop(plan, node, PropId::SemanticTag)
            .is_none_or(|tag| plan.str(tag) != "textarea")
    {
        return false;
    }
    let value = crate::direct(&plan.code_at(binding.expr), Opcode::Str).map(|s| plan.str(StrId(s)));
    if binding.id == crate::vocab::StyleId::Resize as u16 {
        return value == Some("none");
    }
    match value {
        Some("fixed") => true,
        Some("content") => {
            node.bindings
                .iter()
                .map(|b| plan.binding(b))
                .any(|b| b.kind == BindingKind::Prop && b.id == PropId::Value as u16)
                && node
                    .handlers
                    .iter()
                    .any(|h| plan.handler(h).event == exact_plan::EventKind::Input)
        }
        _ => false,
    }
}

pub(super) fn literal_prop(p: &Plan, node: &exact_plan::NodesRow, prop: PropId) -> Option<StrId> {
    node.bindings
        .iter()
        .map(|id| p.binding(id))
        .filter(|b| b.kind == BindingKind::Prop && b.id == prop as u16)
        .last()
        .and_then(|b| crate::direct(&p.code_at(b.expr), Opcode::Str))
        .map(StrId)
}
/// A pressable that may lay out as a button box: any pressable without a literal
/// destination. One with a computed destination starts as a button box and switches to
/// `LayoutKind::Link` whenever `href` is set.
pub fn button_box(p: &Plan, n: &exact_plan::NodesRow) -> bool {
    n.node_type == NodeType::Pressable as u8 && literal_prop(p, n, PropId::Href).is_none()
}
pub(super) fn dialog_block(p: &Plan, n: &exact_plan::NodesRow) -> bool {
    n.node_type == NodeType::View as u8
        && literal_prop(p, n, PropId::SemanticTag).is_some_and(|id| p.str(id) == "dialog")
}
pub(super) fn view_kind(p: &Plan, n: &exact_plan::NodesRow) -> Option<LayoutKind> {
    if n.node_type != NodeType::View as u8 {
        return None;
    }
    let (mut tag, mut popover, mut sticky) = (None, false, false);
    for b in n.bindings.iter().map(|id| p.binding(id)) {
        if b.kind == BindingKind::Prop {
            if b.id == PropId::SemanticTag as u16 {
                tag = crate::direct(&p.code_at(b.expr), Opcode::Str).map(StrId);
            } else if b.id == PropId::Popover as u16 {
                popover = crate::direct(&p.code_at(b.expr), Opcode::Str).is_some();
            }
        } else if b.written
            && b.kind == BindingKind::Style
            && b.id == crate::vocab::StyleId::PositionType as u16
        {
            sticky = crate::direct(&p.code_at(b.expr), Opcode::Str)
                .is_some_and(|s| p.str(StrId(s)) == "sticky");
        }
    }
    match tag.map(|id| p.str(id)) {
        Some("dialog") => Some(LayoutKind::Dialog),
        _ if popover && !sticky => Some(LayoutKind::Popover),
        Some(tag) => table_tag(tag),
        None => None,
    }
}
fn table_tag(tag: &str) -> Option<LayoutKind> {
    Some(match tag {
        "table" => LayoutKind::Table,
        "caption" => LayoutKind::TableCaption,
        "thead" => LayoutKind::TableHead,
        "tbody" => LayoutKind::TableBody,
        "tfoot" => LayoutKind::TableFoot,
        "tr" => LayoutKind::TableRow,
        "th" | "td" => LayoutKind::TableCell,
        _ => return None,
    })
}
pub(crate) fn table_part(p: &Plan, n: &exact_plan::NodesRow) -> Option<LayoutKind> {
    (n.node_type == NodeType::View as u8)
        .then(|| literal_prop(p, n, PropId::SemanticTag))
        .flatten()
        .and_then(|tag| table_tag(p.str(tag)))
}
pub(super) fn form_control(p: &Plan, n: &exact_plan::NodesRow) -> Option<LayoutKind> {
    if n.node_type != NodeType::Control as u8 {
        return None;
    }
    let ty = literal_prop(p, n, PropId::Type).map(|id| p.str(id));
    let role = literal_prop(p, n, PropId::AccessibilityRole).map(|id| p.str(id));
    Some(match ty {
        Some("button" | "progress") => return None,
        Some("file") => LayoutKind::File,
        Some("select") => LayoutKind::Select,
        Some("range") => LayoutKind::Range,
        Some("date") => LayoutKind::Date,
        Some("time") => LayoutKind::Time,
        Some("datetime-local") => LayoutKind::DateTimeLocal,
        Some("radio") => LayoutKind::Checkbox,
        _ if role == Some("switch") => LayoutKind::Switch,
        _ => LayoutKind::Checkbox,
    })
}

pub fn needs_switch(p: &Plan) -> bool {
    p.nodes
        .iter()
        .any(|n| form_control(p, &n) == Some(LayoutKind::Switch))
}

/// Products with a date control need the native calendar picker.
pub fn needs_date_picker(p: &Plan) -> bool {
    p.nodes
        .iter()
        .any(|n| form_control(p, &n) == Some(LayoutKind::Date))
}

/// File inputs need a document picker on the target host.
pub fn file_inputs(p: &Plan) -> impl Iterator<Item = NodesId> + '_ {
    p.nodes.iter().enumerate().filter_map(|(i, n)| {
        (form_control(p, &n) == Some(LayoutKind::File)).then_some(NodesId(i as u32))
    })
}

pub(super) fn button(p: &Plan, n: &exact_plan::NodesRow) -> bool {
    n.node_type == NodeType::Control as u8
        && literal_prop(p, n, PropId::Type).is_some_and(|id| p.str(id) == "button")
}
/// The initial progress kind. A timed bar becomes indeterminate when
/// its endpoints no longer define a valid interval.
pub(super) fn progress(p: &Plan, n: &exact_plan::NodesRow) -> Option<LayoutKind> {
    if n.node_type != NodeType::Control as u8
        || !literal_prop(p, n, PropId::Type).is_some_and(|id| p.str(id) == "progress")
    {
        return None;
    }
    let mut determinate = false;
    for b in n.bindings.iter().map(|id| p.binding(id)) {
        if b.kind == BindingKind::Prop
            && (b.id == PropId::Value as u16 || b.id == PropId::Start as u16)
        {
            if may_emit_none(&p.code_at(b.expr)) {
                return None;
            }
            determinate = true;
        }
    }
    Some(if determinate {
        LayoutKind::ProgressBar
    } else {
        LayoutKind::Progress
    })
}

fn may_emit_none(mut code: &[u8]) -> bool {
    use exact_plan::Operand;
    while let Some((&tag, rest)) = code.split_first() {
        let Some(op) = Opcode::from_wire(tag) else {
            return true;
        };
        if op == Opcode::None {
            return true;
        }
        code = rest;
        for operand in op.operands() {
            let width = match operand {
                Operand::U8 | Operand::Enum(_) => 1,
                Operand::U16 => 2,
                Operand::U32 | Operand::Str | Operand::Idx(_) => 4,
                Operand::F64 => 8,
            };
            if code.len() < width {
                return true;
            }
            code = &code[width..];
        }
    }
    false
}

/// Whether the node's clipping needs the clip lowering: a scroll view, or an
/// overflow declaration on any node.
pub fn needs_clips(p: &Plan, n: &exact_plan::NodesRow) -> bool {
    use crate::vocab::{NodeType, StyleId};
    NodeType::ALL
        .iter()
        .any(|ty| *ty as u16 == u16::from(n.node_type) && ty.scrolls_by_default())
        || n.bindings.iter().map(|id| p.binding(id)).any(|b| {
            b.kind == BindingKind::Style
                && (b.id == StyleId::OverflowX as u16 || b.id == StyleId::OverflowY as u16)
        })
}

/// The bound horizontal axes used by nodes and whether any belongs to a list.
/// Binding ranges can overlap or leave rows in the wire table unused.
pub fn bound_overflows(p: &Plan) -> (Vec<bool>, bool) {
    let mut used = Vec::new();
    let mut lists = false;
    for node in p.nodes.iter() {
        for id in node.bindings.iter() {
            if bound_overflow(p, &p.binding(id)) {
                if used.is_empty() {
                    used.resize(p.bindings.len(), false);
                }
                used[id.0 as usize] = true;
                lists |= node.node_type == NodeType::List as u8;
            }
        }
    }
    (used, lists)
}

/// Only a computed X axis can defer admission until a node uses it.
pub fn bound_overflow(p: &Plan, b: &exact_plan::BindingsRow) -> bool {
    b.kind == BindingKind::Style
        && b.id == crate::vocab::StyleId::OverflowX as u16
        && matches!(
            crate::code::Scan::default().literal(&p.code_at(b.expr)),
            Err(crate::code::ExpressionError::Opcode(_))
        )
}

/// The clipped axes through the product's clip link; a node that needs none clips nothing.
pub(super) fn axes(
    clips: Option<&'static crate::ClipUnit>,
    p: &Plan,
    n: &exact_plan::NodesRow,
) -> [bool; 2] {
    clips.map_or([false; 2], |unit| (unit.axes)(p, n))
}

// Horizontal input can only move right from the start of the scrollport.
fn scrolls_right(p: &Plan, mut id: NodesId, all_ltr: &mut Option<bool>) -> bool {
    let direction = |b: &exact_plan::BindingsRow| {
        b.kind == BindingKind::Style && b.id == crate::vocab::StyleId::Direction as u16
    };
    let ltr = |b: exact_plan::BindingsRow| {
        crate::direct(&p.code_at(b.expr), Opcode::Str).is_some_and(|id| p.str(StrId(id)) == "ltr")
            && crate::theme::any_token(p, "ltr").is_none()
    };
    loop {
        let node = p.node(id);
        let mut rows = node
            .bindings
            .iter()
            .map(|id| p.binding(id))
            .filter(direction);
        if let Some(b) = rows.next() {
            return rows.next().is_none() && ltr(b);
        }
        let Some(parent) = enclosing(p, id) else {
            // A component may inherit from several different use sites.
            return node.arm.is_none()
                || p.component_defs.is_empty()
                || *all_ltr.get_or_insert_with(|| p.bindings.iter().filter(direction).all(ltr));
        };
        id = parent;
    }
}

// A native host can report vertical movement if any leaf extends below the row.
// An id can make the row a search result whose controller replaces its height.
fn frame_height(p: &Plan, n: &exact_plan::NodesRow, port: bool) -> Option<f64> {
    use crate::vocab::StyleId::{self, *};
    let node = NodeType::from_wire(n.node_type)?;
    if !port && !matches!(node, NodeType::View | NodeType::Text) {
        return None;
    }
    let mut height = None;
    let mut fixed = n.parent.is_none() && n.arm.is_none();
    for b in n.bindings.iter().map(|id| p.binding(id)) {
        let word = || crate::direct(&p.code_at(b.expr), Opcode::Str).map(|id| p.str(StrId(id)));
        if b.kind == BindingKind::Prop {
            match PropId::from_wire(b.id)? {
                PropId::TestId | PropId::AccessibilityLabel => {}
                // An implicit role still reaches the host. An alert dialog owns its content.
                PropId::AccessibilityRole if !b.written => match (node, word()?) {
                    (NodeType::List, "list")
                    | (NodeType::Text, "paragraph")
                    | (NodeType::View, "blockquote") => {}
                    _ => return None,
                },
                PropId::Text if node == NodeType::Text => {}
                PropId::Virtualized if port => {}
                _ => return None,
            }
            continue;
        }
        match StyleId::from_bit(b.id.into())? {
            Height if height.is_none() => {
                let h = crate::literal_value(p, &b)?.as_number()?;
                if h <= 0. || h * 64. != f64::from((h * 64.) as i32) || h != f64::from(h as f32) {
                    return None;
                }
                // AppKit snaps both port edges to device pixels but compares the unsnapped content.
                if port && h != f64::from(h as i32) {
                    return None;
                }
                height = Some(h);
            }
            FlexShrink if port => {
                if crate::literal_value(p, &b)?.as_number()? != 0. {
                    return None;
                }
                fixed = true;
            }
            Width | MinWidth | MaxWidth | FlexShrink | BackgroundColor | TextColor | Opacity => {}
            Appearance | Direction | Display | FlexDirection | JustifyContent | ColumnGap
            | OverflowX | OverflowY
                if port => {}
            PositionType
                if port
                    && !b.written
                    && word()? == "relative"
                    && crate::theme::any_token(p, "relative").is_none() => {}
            _ => return None,
        }
    }
    if port && !fixed {
        return None;
    }
    height
}

pub(super) fn horizontal_ports<const LISTS: bool>(p: &Plan, children: &[usize]) -> Vec<bool> {
    let mut all_ltr = None;
    let mut heights: Vec<_> = p
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            if n.bindings
                .iter()
                .any(|id| bound_overflow(p, &p.binding(id)))
                && horizontal_port::<LISTS>(p, NodesId(i as u32), &mut all_ltr)
            {
                frame_height(p, &n, true)
            } else {
                None
            }
        })
        .collect();
    for (i, n) in p.nodes.iter().enumerate() {
        if let Some(parent) = n.parent {
            let port = &mut heights[parent.0 as usize];
            if let Some(limit) = *port {
                if children[i] != 0 || frame_height(p, &n, false).is_none_or(|h| h > limit) {
                    *port = None;
                }
            }
        }
    }
    // A region or component can add children to either the row or one of its items.
    for parent in p
        .regions
        .iter()
        .filter_map(|r| r.parent)
        .chain(p.component_uses.iter().filter_map(|u| u.parent))
        .chain(p.component_slots.iter().filter_map(|s| s.parent))
    {
        heights[parent.0 as usize] = None;
        if let Some(port) = p.node(parent).parent {
            heights[port.0 as usize] = None;
        }
    }
    heights.into_iter().map(|h| h.is_some()).collect()
}

// Hosts apply nonnegative offsets from the physical origin. Open values
// are checked when the driver converts the resolved style.
pub(super) fn reverses_scroll(p: &Plan, binding: &exact_plan::BindingsRow) -> bool {
    use exact_core::style_ir::FlexDirection;
    let mut reversed = false;
    // An omitted declaration in a conditional class clears the property.
    // Keep visiting the other arms after that non-string value.
    crate::code::binding_closed_values(p, binding, |v| {
        reversed |= v
            .as_str()
            .and_then(FlexDirection::from_word)
            .is_some_and(FlexDirection::reversed);
        Some(())
    });
    reversed
}

// Scroll input takes the horizontal extent of a flex row. A literal hidden Y
// keeps the published clip on both axes for either scrolling X keyword.
fn horizontal_port<const LISTS: bool>(p: &Plan, id: NodesId, all_ltr: &mut Option<bool>) -> bool {
    use crate::vocab::StyleId;
    let n = p.node(id);
    let list = match NodeType::from_wire(n.node_type) {
        Some(NodeType::ScrollView) => false,
        Some(NodeType::List) if LISTS => true,
        _ => return false,
    };
    let unthemed = |word| crate::theme::any_token(p, word).is_none();
    for b in n.bindings.iter().map(|id| p.binding(id)) {
        if b.kind == BindingKind::Style
            && b.id == StyleId::JustifyContent as u16
            && !crate::direct(&p.code_at(b.expr), Opcode::Str).is_some_and(|id| {
                let word = p.str(StrId(id));
                matches!(word, "flex-start" | "start" | "normal") && unthemed(word)
            })
        {
            return false;
        }
        if b.kind == BindingKind::Prop
            && b.id == PropId::Virtualized as u16
            && (!list || crate::literal_value(p, &b) != Some(exact_plan::Value::Bool(false)))
        {
            return false;
        }
    }
    let unique = |key: StyleId| {
        let mut rows = n
            .bindings
            .iter()
            .map(|id| p.binding(id))
            .filter(|b| b.kind == BindingKind::Style && b.id == key as u16);
        let row = rows.next()?;
        rows.next().is_none().then_some(row)
    };
    let Some(binding) = unique(StyleId::OverflowX) else {
        return false;
    };
    let Some(arms) = crate::code::string_choice(p, &binding) else {
        return false;
    };
    // A shared binding can escape its arm. Late slots and the route hold slot
    // have no guaranteed value when the port mounts.
    let mut scoped = true;
    crate::code::Scan::default().walk(&p.code_at(binding.expr), |step| {
        if step.op == Opcode::LoadSlot {
            let id = exact_plan::SlotsId(step.operand as u32);
            let slot = p.slot(id);
            scoped &= slot.owner.is_none() && !slot.late && p.route_hold_slot() != Some(id);
        } else if step.op == Opcode::LoadDerive {
            scoped = false;
        }
    });
    if !scoped
        || !scrolls_right(p, id, all_ltr)
        || !arms
            .iter()
            .all(|&(_, word)| matches!(word, "auto" | "scroll") && unthemed(word))
    {
        return false;
    }
    [
        (StyleId::Display, "flex"),
        (StyleId::FlexDirection, "row"),
        (StyleId::OverflowY, "hidden"),
    ]
    .into_iter()
    .all(|(key, word)| {
        unique(key)
            // Scroll layout replaces an implied Y axis with auto.
            .filter(|b| key != StyleId::OverflowY || b.written)
            .and_then(|b| crate::direct(&p.code_at(b.expr), Opcode::Str))
            .is_some_and(|id| p.str(StrId(id)) == word && unthemed(word))
    })
}

/// Resolve the two authored axes with the kernel rule and the scroll node's default.
pub(super) fn clip_axes(p: &Plan, n: &exact_plan::NodesRow) -> [bool; 2] {
    use crate::vocab::{NodeType, Overflow, StyleId};
    let scroll = NodeType::from_wire(n.node_type).is_some_and(|ty| ty.scrolls_by_default());
    let mut axes = [
        Overflow::Visible,
        if scroll {
            Overflow::Auto
        } else {
            Overflow::Visible
        },
    ];
    for id in n.bindings.iter() {
        let b = p.binding(id);
        if b.kind != BindingKind::Style
            || !(b.id == StyleId::OverflowX as u16 || b.id == StyleId::OverflowY as u16)
        {
            continue;
        }
        if let Some(v) = crate::direct(&p.code_at(b.expr), Opcode::Str)
            .and_then(|id| Overflow::from_name(p.str(StrId(id))))
        {
            axes[usize::from(b.id == StyleId::OverflowY as u16)] = v;
        }
    }
    let [x, y] = axes;
    [
        x.computed(y) != Overflow::Visible,
        y.computed(x) != Overflow::Visible,
    ]
}

/// The kind a node mounts as, before a text binding is read: a native button, a
/// button box, or the kind its node type lowers to.
pub(super) fn selected_layout_kind<const LISTS: bool, const ROWS: u32>(
    p: &Plan,
    n: &exact_plan::NodesRow,
) -> Option<LayoutKind> {
    let ty = NodeType::from_wire(n.node_type);
    let special = match ty {
        Some(NodeType::Control) => button(p, n)
            .then_some(LayoutKind::Button)
            .or_else(|| progress(p, n))
            .or_else(|| form_control(p, n)),
        Some(NodeType::Pressable) => button_box(p, n).then_some(LayoutKind::ButtonBox),
        Some(NodeType::View) => view_kind(p, n),
        _ => None,
    };
    if special.is_some() {
        return special;
    }
    let rule = crate::support::node(n.node_type).or_else(|| match ty {
        Some(NodeType::Image) if p.surface == "terminal" => {
            Some(crate::support::Lower::Node(LayoutKind::Container))
        }
        Some(NodeType::Image) if crate::IMAGE_NODES || ROWS & crate::IMAGES != 0 => {
            Some(crate::support::Lower::Node(LayoutKind::Image))
        }
        Some(NodeType::List) if LISTS => crate::lists::lookup("node.List"),
        _ => None,
    });
    match rule {
        Some(crate::support::Lower::Node(kind)) => Some(kind),
        _ if ROWS & crate::CONTROLS != 0 => Some(LayoutKind::Container),
        _ => None,
    }
}
