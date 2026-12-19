#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::vocab::{NodeType, PropId, StyleId};
use crate::{support, AdmissionHost};
use exact_core::layout_seam::eligibility::BoxSummary;
use exact_plan::{BindingKind, BindingsId, BindingsRow, NodesRow, Plan};

/// The core operand for a schema style row, from the same table admission and mount read.
pub fn style_operand(id: StyleId) -> Option<exact_core::style_ir::StylePropId> {
    support::binding(BindingKind::Style, id as u16)
        .or_else(|| crate::terminal_style(&format!("style.{}", id.name())))?
        .style()
}

/// Whether the whole table admits a schema style row and lowers nothing for it: a
/// declaration another host honours, which a product links no style for.
pub fn unread_style(id: StyleId) -> bool {
    support::unread_row(id as u16).is_some()
        || matches!(
            support::binding(BindingKind::Style, id as u16),
            Some(support::Lower::Metadata)
        )
}

/// The rows with no unit a plan declares, as the bits of [`UNREAD_ROWS`]: what the
/// plan's product selects of them. A product's links are made from its own plan, so a
/// plan that declares a row its product did not select is another plan than the
/// product's, and admission refuses it by the row's key.
pub fn unread_rows(p: &Plan) -> u32 {
    let styles = p.bindings.iter().filter(|b| b.kind == BindingKind::Style);
    styles.fold(0, |rows, b| rows | support::unread_row(b.id).unwrap_or(0))
}

// Switching to block changes how lists collapse margins and positioned children align.
// Numeric sizes avoid dependence on flex sizing or a percentage reference box.
fn flow_box(p: &Plan, node: &NodesRow) -> bool {
    matches!(
        NodeType::from_wire(node.node_type),
        Some(NodeType::View | NodeType::Text)
    ) && node.bindings.iter().map(|id| p.binding(id)).all(|b| {
        if b.kind == BindingKind::Prop {
            // Semantic elements and popovers can have their own box rules.
            // Split placement can replace a placeholder's display after mount.
            return ![
                PropId::SemanticTag,
                PropId::Popover,
                PropId::NavigationSplit,
                PropId::NavigationKey,
            ]
            .into_iter()
            .any(|prop| b.id == prop as u16);
        }
        match StyleId::from_bit(b.id.into()) {
            Some(StyleId::PositionType) => {
                unthemed_literal(p, &b).is_some_and(|v| v.as_str() == Some("static"))
            }
            Some(StyleId::FlexBasis) => false,
            Some(
                StyleId::Width
                | StyleId::Height
                | StyleId::MinWidth
                | StyleId::MaxWidth
                | StyleId::MinHeight
                | StyleId::MaxHeight,
            ) => crate::literal_value(p, &b).is_some_and(|v| v.as_number().is_some()),
            _ => true,
        }
    })
}

fn local_display<const OPTIONAL: bool>(
    p: &Plan,
    b: &BindingsRow,
    column: Option<crate::StyleColumn>,
) -> bool {
    use exact_plan::{Opcode, SlotsId, Value};
    let Some(slot) = crate::direct(&p.code_at(b.expr), Opcode::LoadSlot).map(SlotsId) else {
        return crate::code::local_display_guard::<OPTIONAL>(p, b);
    };
    // Terminal reload can carry a keyword outside the new plan's choices.
    column != Some(crate::StyleColumn::Terminal)
        && !crate::code::external_slot(p, slot)
        && p.route_hold_slot() != Some(slot)
        // A decoded enum can admit the initial keyword and reject the next assignment.
        && ["block", "none"]
            .into_iter()
            .all(|word| Value::str(word).conforms(p, p.slot(slot).ty))
}

/// For each binding that can select block, `choice` says whether it can also select none.
pub fn unsupported_blocks<const OPTIONAL: bool>(
    p: &Plan,
    choice: &dyn Fn(BindingsId) -> Option<bool>,
    column: Option<crate::StyleColumn>,
    refuse: &mut dyn FnMut(BindingsId),
) {
    let block_token = crate::theme::any_token(p, "block").is_some();
    let none_token = crate::theme::any_token(p, "none").is_some();
    let mut panels = alloc::collections::BTreeMap::new();
    for (index, node) in p.nodes.iter().enumerate() {
        if let Some((id, none)) = node
            .bindings
            .iter()
            .find_map(|id| choice(id).map(|none| (id, none)))
        {
            let safe = !block_token
                && !(none && none_token)
                && node.node_type == NodeType::View as u8
                && !node.bindings.iter().any(|other| {
                    let b = p.binding(other);
                    other != id && b.kind == BindingKind::Style && b.id == StyleId::Display as u16
                })
                && local_display::<OPTIONAL>(p, &p.binding(id), column)
                && flow_box(p, &node);
            panels.insert(exact_plan::NodesId(index as u32), (id, safe));
        }
    }
    for node in p.nodes.iter() {
        if let Some((_, safe)) = node.parent.and_then(|id| panels.get_mut(&id)) {
            *safe &= flow_box(p, &node);
        }
    }
    // A region, component or outlet can insert children without a direct node edge.
    for parent in p
        .regions
        .iter()
        .filter_map(|r| r.parent)
        .chain(p.component_uses.iter().filter_map(|u| u.parent))
        .chain(p.component_slots.iter().filter_map(|s| s.parent))
    {
        if let Some((_, safe)) = panels.get_mut(&parent) {
            *safe = false;
        }
    }
    for &(id, safe) in panels.values() {
        if !safe {
            refuse(id);
        }
    }
}

pub(super) fn opt_out_row(style: u16) -> bool {
    support::unread_style::<{ support::PLAIN_TEXT_NONE }>(style)
}

/// Check selection and outline opt-outs for one host. Repeated declarations
/// share a theme lookup per plan and a focus check per node.
pub struct StyleOptOuts<'p, const SELECT: u32> {
    plan: &'p Plan,
    host: AdmissionHost,
    unthemed: core::cell::OnceCell<bool>,
}

impl<'p, const SELECT: u32> StyleOptOuts<'p, SELECT> {
    pub fn new(plan: &'p Plan, host: AdmissionHost) -> Self {
        Self {
            plan,
            host,
            unthemed: core::cell::OnceCell::new(),
        }
    }

    /// `Some(true)` means the host already honours the opt-out. For `Some(false)`,
    /// admission must find a presenter or refuse the value. Unselected and
    /// unrelated rows return `None`.
    pub fn for_node(&self, node: NodesRow) -> impl Fn(&BindingsRow) -> Option<bool> + '_ {
        use AdmissionHost::{AppKit, UIKit};
        use NodeType::{Image, List, Pressable, ScrollView, Text, View};
        let p = self.plan;
        let passive = core::cell::LazyCell::new(move || passive(p, &node));
        move |b| {
            let selected = support::unread_style::<SELECT>(b.id);
            if b.kind != BindingKind::Style || !selected || !opt_out_row(b.id) {
                return None;
            }
            if !literal_none(p, b) || !self.unthemed.get_or_init(|| unthemed_none(p)) {
                return Some(false);
            }
            let kind = NodeType::from_wire(node.node_type);
            if outline_binding(b) {
                return Some(match self.host {
                    AppKit => true,
                    UIKit if support::UIKIT_NONE.contains(&(node.node_type, b.id)) => true,
                    _ => matches!(kind, Some(Text | View)) && *passive,
                });
            }
            let excluded = match (self.host, kind) {
                (AppKit, Some(View | Text | Image | ScrollView | List | Pressable)) => true,
                (_, Some(Text)) => *passive && !grouped_inline_run(p, &node),
                (_, Some(View)) => *passive,
                _ => false,
            };
            Some(excluded && !requests_text_selection(p, &node))
        }
    }
}

// UIKit collects a whole paragraph as one label. An exclusion on a run
// cannot remove its substring from that label's selection document.
fn grouped_inline_run(p: &Plan, node: &NodesRow) -> bool {
    use NodeType::{Control, List, Pressable, ScrollView, TextInput, View};
    let boundary = |n: &NodesRow| {
        selection_boundary(p, n).is_some()
            || match NodeType::from_wire(n.node_type) {
                Some(View) => crate::sites::press_handler(p, n),
                Some(ScrollView | List | Pressable | Control | TextInput) => true,
                _ => false,
            }
    };
    crate::sites::ancestors_until(p, node.parent, node.arm, Some(NodeType::Text), boundary)
        .into_iter()
        .any(|at| selection_boundary(p, &p.node(at)) == Some(true))
}

fn passive(p: &Plan, node: &NodesRow) -> bool {
    node.handlers
        .iter()
        .all(|h| p.handler(h).event == exact_plan::EventKind::Selectionchange)
        && !node.bindings.iter().any(|id| {
            let prop = p.binding(id);
            prop.kind == BindingKind::Prop
                && matches!(
                    PropId::from_wire(prop.id),
                    Some(PropId::TabIndex | PropId::Href | PropId::Focusable | PropId::Autofocus)
                )
        })
}

pub fn selection_binding(p: &Plan, b: &BindingsRow) -> bool {
    b.kind == BindingKind::Style
        && b.id == StyleId::UserSelect as u16
        && crate::direct(&p.code_at(b.expr), exact_plan::Opcode::Str)
            .is_some_and(|id| p.str(exact_plan::StrId(id)) == "text")
}

fn requests_text_selection(p: &Plan, node: &NodesRow) -> bool {
    node.bindings
        .iter()
        .any(|id| selection_binding(p, &p.binding(id)))
}

pub fn uses_text_selection(p: &Plan) -> bool {
    p.bindings.iter().any(|b| selection_binding(p, &b))
}

/// A single paragraph uses the native text view. Only an enclosing box
/// needs an interaction shared by several labels.
pub fn uses_selection_group(p: &Plan) -> bool {
    uses_text_selection(p)
        && p.nodes
            .iter()
            .any(|n| selection_boundary(p, &n) == Some(true))
}

pub fn uses_selectable_paragraph(p: &Plan) -> bool {
    (0..p.nodes.len()).any(|i| selectable_text::<{ u32::MAX }>(p, exact_plan::NodesId(i as u32)))
}

impl crate::Links {
    /// A presenter can also load a plan that uses only passive exclusions.
    pub fn publishes_selectable_text<const SELECT: u32>(
        &self,
        p: &Plan,
        used: &crate::Counts,
    ) -> bool {
        support::unread_style::<SELECT>(StyleId::UserSelect as u16)
            && self.native.is_some_and(|n| n.selectable_paragraphs)
            && used.contains_key("style.user_select")
            && uses_selectable_paragraph(p)
    }
}

pub fn selectable_group(p: &Plan, id: exact_plan::NodesId, b: &BindingsRow) -> bool {
    if !selection_binding(p, b) {
        return false;
    }
    let node = p.node(id);
    node.node_type == NodeType::View as u8
        && passive(p, &node)
        && (p.nodes.iter().any(|n| n.parent == Some(id))
            || p.regions.iter().any(|r| r.parent == Some(id))
            || p.component_uses.iter().any(|r| r.parent == Some(id))
            || p.component_slots.iter().any(|r| r.parent == Some(id)))
}

/// Explicit exclusions and inner groups stop traversal. A selectable
/// paragraph already has its own native presenter.
pub(super) fn selection_boundary(p: &Plan, node: &NodesRow) -> Option<bool> {
    node.bindings.iter().find_map(|id| {
        let b = p.binding(id);
        if b.kind != BindingKind::Style || b.id != StyleId::UserSelect as u16 {
            return None;
        }
        if literal_none(p, &b) {
            return Some(false);
        }
        (node.node_type == NodeType::View as u8 && selection_binding(p, &b)).then_some(true)
    })
}

/// Whether a native text row should present a read-only selectable paragraph.
pub fn selectable_text<const SELECT: u32>(p: &Plan, id: exact_plan::NodesId) -> bool {
    if !support::unread_style::<SELECT>(StyleId::UserSelect as u16) {
        return false;
    }
    let node = p.node(id);
    node.node_type == NodeType::Text as u8 && requests_text_selection(p, &node) && passive(p, &node)
}

fn literal_none(p: &Plan, b: &BindingsRow) -> bool {
    crate::direct(&p.code_at(b.expr), exact_plan::Opcode::Str)
        .is_some_and(|id| p.str(exact_plan::StrId(id)) == "none")
}

pub(super) fn outline_binding(b: &BindingsRow) -> bool {
    b.kind == BindingKind::Style && b.id == StyleId::OutlineStyle as u16
}

fn unthemed_none(p: &Plan) -> bool {
    crate::theme::any_token(p, "none").is_none()
}

/// Whether AppKit needs the focus ring override. Source selection runs
/// before admission, so it must also rule out a theme token named `none`.
pub fn uses_focus_ring_override(p: &Plan) -> bool {
    p.nodes
        .iter()
        .any(|node| suppress_focus_ring::<{ u32::MAX }>(p, &node))
        && unthemed_none(p)
}

/// Whether this mounted site suppresses its AppKit focus ring. Admission
/// has already checked the theme.
pub fn suppress_focus_ring<const SELECT: u32>(p: &Plan, node: &NodesRow) -> bool {
    support::unread_style::<SELECT>(StyleId::OutlineStyle as u16)
        && node.bindings.iter().any(|id| {
            let binding = p.binding(id);
            outline_binding(&binding) && literal_none(p, &binding)
        })
        && !(node.node_type == NodeType::Text as u8 && passive(p, node))
}

fn grid_binding(b: &BindingsRow) -> bool {
    b.kind == BindingKind::Style && b.id == StyleId::GridTemplateColumns as u16
}

/// Whether a grid or list binding can read the frame that owns its guard.
pub fn grid_guard_in_scope<const COMPONENTS: bool>(
    p: &Plan,
    arm: Option<exact_plan::ArmsId>,
    owner: exact_plan::ArmsId,
) -> bool {
    if COMPONENTS {
        crate::display_scope::guard_in_scope(p, arm, owner)
    } else {
        p.component_defs.is_empty()
            && p.frame_cut(arm, Some(owner))
                .is_some_and(|depth| depth as usize <= exact_plan::MAX_SITE_DEPTH)
    }
}

/// Whether the plan has a bound grid choice and whether it needs a mounted
/// table. Literal templates and the keyed forest use the mounted table.
pub fn grid_style_links(p: &Plan) -> (bool, bool) {
    let (mut choices, mut mounted) = (false, false);
    for b in p.bindings.iter().filter(grid_binding) {
        let literal = crate::direct(&p.code_at(b.expr), exact_plan::Opcode::Str).is_some();
        choices |= !literal;
        mounted |= literal;
    }
    if choices && !mounted {
        let span = exact_core_regions::template::interval(p);
        mounted = p.nodes.iter().any(|node| {
            node.bindings.iter().any(|id| grid_binding(&p.binding(id)))
                && crate::regions::in_forest(p, span, node)
        });
    }
    (choices, mounted)
}

/// Resolve IDs against the loaded plan. A product can receive the same words
/// at different offsets from the ones seen by the generator.
pub fn grid_templates<'a, const CHOICES: bool>(
    p: &'a Plan,
    b: &BindingsRow,
) -> impl Iterator<Item = (u32, &'a str)> + use<'a, CHOICES> {
    let mut templates = [None, None];
    if !grid_binding(b) {
        return templates.into_iter().flatten();
    }
    if let Some(id) = crate::direct(&p.code_at(b.expr), exact_plan::Opcode::Str) {
        let word = p.str(exact_plan::StrId(id));
        templates[0] = b.expr.offset.checked_add(1).map(|offset| (offset, word));
    } else if CHOICES {
        let fixed = |&(_, word): &(u32, &str)| crate::theme::any_token(p, word).is_none();
        if let Some(arms) = crate::code::string_choice(p, b).filter(|arms| arms.iter().all(fixed)) {
            templates = arms.map(Some);
        }
    }
    templates.into_iter().flatten()
}

pub fn grid_template_id<const CHOICES: bool>(p: &Plan, b: &BindingsRow, word: &str) -> Option<u32> {
    grid_templates::<CHOICES>(p, b).find_map(|(id, s)| (s == word).then_some(id))
}

/// The fewest columns need the most rows. Every alternative must be linked.
pub fn grid_column_count<const CHOICES: bool>(
    p: &Plan,
    b: &BindingsRow,
    columns: fn(&str) -> Option<usize>,
) -> Option<usize> {
    let mut templates = grid_templates::<CHOICES>(p, b);
    let first = columns(templates.next()?.1)?;
    templates.try_fold(first, |count, (_, word)| Some(count.min(columns(word)?)))
}

pub(super) fn centered_caption<'a>(
    p: &Plan,
    button: usize,
    text: usize,
    literal: impl Fn(exact_plan::BindingsId) -> Option<&'a crate::translate::Binding>,
) -> bool {
    use crate::translate::Binding;
    use exact_core::style_ir::{StylePropId as P, StyleValue as V};
    use exact_plan::NodesId;

    let button = NodesId(button as u32);
    let text = NodesId(text as u32);
    let caption = p.node(text);
    if caption.parent != Some(button) || caption.node_type != NodeType::Text as u8 {
        return false;
    }
    let mut aligned = false;
    for id in caption.bindings.iter() {
        let b = p.binding(id);
        if b.kind == BindingKind::Style && b.id == StyleId::TextAlign as u16 {
            aligned = b.written
                && matches!(
                    literal(id),
                    Some(Binding::Style(P::TEXT_ALIGN, V::Keyword(2)))
                );
        }
    }
    aligned
}

pub(super) fn solver_gaps(
    plan: &Plan,
    styles: Option<&crate::StyleUnit>,
    boxes: &[BoxSummary],
    parent: impl Fn(usize) -> Option<usize>,
    gap: impl FnMut(&'static str),
) {
    exact_core::layout_seam::eligibility::solver_gaps(
        boxes,
        parent,
        |node| {
            let grid = styles?.grid?;
            let binding = plan
                .node(exact_plan::NodesId(node as u32))
                .bindings
                .iter()
                .map(|id| plan.binding(id))
                .filter(grid_binding)
                .last()?;
            (grid.columns)(plan, &binding)
        },
        gap,
    );
}

/// Whether the plan declares a property consumed by extended text measurement.
pub fn measures_typography(plan: &Plan) -> bool {
    plan.bindings
        .iter()
        .any(|binding| typography_style(&binding))
}

pub(super) fn typography_style(b: &BindingsRow) -> bool {
    b.kind == BindingKind::Style
        && [
            StyleId::LetterSpacing,
            StyleId::LineClamp,
            StyleId::WhiteSpace,
            StyleId::TextOverflow,
            StyleId::OverflowWrap,
            StyleId::Hyphens,
            StyleId::TextWrapStyle,
            StyleId::TextBoxTrim,
            StyleId::TextBoxEdge,
        ]
        .iter()
        .any(|&id| b.id == id as u16)
}

pub(super) fn stacking_style(b: &BindingsRow) -> bool {
    (b.kind == BindingKind::Style
        && [
            StyleId::ZIndex,
            StyleId::Opacity,
            StyleId::Translate,
            StyleId::Scale,
            StyleId::Rotate,
        ]
        .iter()
        .any(|&id| b.id == id as u16))
        || (b.kind == BindingKind::Prop
            && matches!(
                PropId::from_wire(b.id),
                Some(PropId::BackgroundMaterial | PropId::ButtonStyle)
            ))
}

pub(super) fn percent_block_offset<const SELECT: u32>(
    p: &Plan,
    b: &BindingsRow,
    style: Option<&crate::StyleUnit>,
) -> bool {
    use exact_core::style_ir::StyleValue;
    if b.kind != BindingKind::Style
        || ![StyleId::Top as u16, StyleId::Bottom as u16].contains(&b.id)
    {
        return false;
    }
    let mut percent = false;
    let proven = crate::code::guarded_values::<SELECT>(p, b, |v| {
        let crate::Declaration::Set(value) = (style?.parse)(p, b, &v)? else {
            return Some(());
        };
        percent |= matches!(value, StyleValue::Percent(_))
            || matches!(value, StyleValue::Calc(v) if v.basis_points != 0);
        Some(())
    });
    proven.is_some() && percent
}

const OFFSET_BASIS_KEY: &str = "layout.computed-offset-basis";

pub fn needs_offset_bases(used: &crate::Counts) -> bool {
    used.contains_key(OFFSET_BASIS_KEY)
}

/// A product without percentage offsets omits the checks and their root count.
pub struct OffsetLink {
    pub(crate) covers: fn(&mut OffsetBases, &Plan, &NodesRow, crate::StyleLink, bool) -> bool,
    pub(crate) record: fn(OffsetBases, &mut crate::Admission),
}

pub const OFFSET_BASES: OffsetLink = OffsetLink {
    covers: OffsetBases::covers,
    record: OffsetBases::record,
};

fn offset_input(p: &Plan, b: &BindingsRow, parse: crate::StyleLink, terminal: bool) -> bool {
    use exact_core::style_ir::{StylePropId as P, StyleValue};
    let property = match StyleId::from_bit(b.id.into()) {
        Some(StyleId::Top) => P::TOP,
        Some(StyleId::Bottom) => P::BOTTOM,
        Some(StyleId::Height) => P::HEIGHT,
        _ => return false,
    };
    crate::code::offset_values(p, b, terminal, |v| {
        // A design refresh reads the original scalar. The column parser can
        // accept other spellings or round a length through f32.
        let exact = crate::baked::scalar(property, v, None)?;
        if property == P::HEIGHT && !matches!(exact, StyleValue::Length(_)) {
            return None;
        }
        (parse(p, b, v)? == crate::Declaration::Set(exact)).then_some(())
    })
}

/// Siblings share one proof, including the scan of all writes to a bound height.
#[derive(Default)]
pub(super) struct OffsetBases(alloc::collections::BTreeMap<exact_plan::NodesId, bool>);

impl OffsetBases {
    fn covers(
        &mut self,
        p: &Plan,
        node: &NodesRow,
        parse: crate::StyleLink,
        terminal: bool,
    ) -> bool {
        if node.surface.is_some() || node.arm.is_some() {
            return false;
        }
        let Some(parent) = node.parent else {
            return false;
        };
        let mut position = None;
        let (mut top, mut bottom) = (None, None);
        for b in node.bindings.iter().map(|id| p.binding(id)) {
            if changes_layout_kind(&b) {
                return false;
            }
            if b.kind != BindingKind::Style {
                continue;
            }
            // Two subscriptions can publish in a different order after a state change.
            match StyleId::from_bit(b.id.into()) {
                Some(StyleId::Top) if top.is_none() => top = Some(b),
                Some(StyleId::Bottom) if bottom.is_none() => bottom = Some(b),
                Some(StyleId::PositionType) if position.is_none() && b.written => {
                    position = Some(b)
                }
                Some(StyleId::Top | StyleId::Bottom | StyleId::PositionType) => return false,
                _ => {}
            }
        }
        // The host can trim a literal or expand a token inside a function.
        let stable_inset = |b| match unthemed_literal(p, &b) {
            Some(v) => v.as_str().is_none_or(|s| s == s.trim() && !s.contains('(')),
            None => offset_input(p, &b, parse, terminal),
        };
        position
            .and_then(|b| unthemed_literal(p, &b))
            .is_some_and(|v| v.as_str() == Some("relative"))
            // Refresh and reload publish both insets even when only one sets the position.
            && [top, bottom].into_iter().flatten().all(stable_inset)
            && *self
                .0
                .entry(parent)
                .or_insert_with(|| definite_root_height(p, parent, parse, terminal))
    }

    fn record(self, admission: &mut crate::Admission) {
        let roots = self.0.values().filter(|&&fixed| fixed).count();
        if roots != 0 {
            admission.count(OFFSET_BASIS_KEY.into(), roots, true);
        }
    }
}

fn changes_layout_kind(b: &BindingsRow) -> bool {
    if b.kind == BindingKind::Style {
        return b.id == StyleId::SafeArea as u16;
    }
    b.kind == BindingKind::Prop
        && matches!(
            PropId::from_wire(b.id),
            Some(
                PropId::SemanticTag
                    | PropId::Popover
                    | PropId::NavigationKey
                    | PropId::NavigationSplit
            )
        )
}

/// Only block flow is proven here. A grid item resolves against its grid area.
fn definite_root_height(
    p: &Plan,
    parent: exact_plan::NodesId,
    parse: crate::StyleLink,
    terminal: bool,
) -> bool {
    let root = p.node(parent);
    if root.parent.is_some()
        || root.arm.is_some()
        || root.surface.is_some()
        || root.node_type != NodeType::View as u8
    {
        return false;
    }
    let mut height = None;
    for b in root.bindings.iter().map(|id| p.binding(id)) {
        if changes_layout_kind(&b) {
            return false;
        }
        if b.kind != BindingKind::Style {
            continue;
        }
        match StyleId::from_bit(b.id.into()) {
            Some(StyleId::Display)
                if unthemed_literal(p, &b).is_some_and(|v| v.as_str() == Some("block")) => {}
            Some(StyleId::Height) if b.written && height.is_none() => height = Some(b),
            Some(StyleId::Height | StyleId::Display | StyleId::PositionType) => return false,
            _ => {}
        }
    }
    height.is_some_and(|b| offset_input(p, &b, parse, terminal))
}

pub(super) fn paint_order_key<const SELECT: u32>(links: crate::Links) -> &'static str {
    if SELECT & links.property_mask & crate::PAINT_ORDER != 0 {
        "layout.positioned-paint-order"
    } else {
        "layout.positioned-paint-order-unlinked"
    }
}

pub fn needs_paint_order(counts: &crate::Counts) -> bool {
    [
        "layout.positioned-paint-order",
        "layout.image-paint-order",
        "node.Canvas",
        "style.z_index",
        "style.opacity",
        "style.translate",
        "style.scale",
        "style.rotate",
        "prop.backgroundMaterial",
        "prop.buttonStyle",
    ]
    .iter()
    .any(|key| counts.contains_key(*key))
}

pub(super) fn binding_name(b: &BindingsRow) -> String {
    let (kind, rows) = match b.kind {
        BindingKind::Prop => ("prop", crate::catalog::PROPS),
        BindingKind::Style => ("style", crate::catalog::STYLES),
    };
    ordinal(kind, rows, b.id)
}

pub(super) fn ordinal(kind: &str, rows: &[(u16, &'static str)], id: u16) -> String {
    match crate::catalog::name(rows, id) {
        Some(name) => format!("{kind}.{name}"),
        None => format!("{kind}.unknown-{id}"),
    }
}

fn is_terminal_dialog(p: &Plan, links: crate::Links, declaration: exact_plan::NodesId) -> bool {
    links.style_column == Some(crate::StyleColumn::Terminal)
        && p.node(declaration).bindings.iter().any(|id| {
            let b = p.binding(id);
            b.kind == BindingKind::Prop
                && b.id == PropId::SemanticTag as u16
                && matches!(
                    crate::code::Scan::default().literal(&p.code_at(b.expr)).ok(),
                    Some(crate::code::Value::Str(s)) if p.str(s) == "dialog"
                )
        })
}

pub const POSITIONED_VIEWPORT_GEOMETRY: &str = "layout.positioned-viewport-geometry";

fn unthemed_literal(p: &Plan, b: &BindingsRow) -> Option<exact_plan::Value> {
    let value = crate::literal_value(p, b)?;
    value
        .as_str()
        .and_then(|s| crate::theme::any_token(p, s))
        .is_none()
        .then_some(value)
}

fn plain_viewport_root(p: &Plan, id: exact_plan::NodesId) -> bool {
    use exact_core::layout_seam::eligibility::viewport_edge;
    use exact_core::style_ir::{literal, StylePropId as P};
    let root = p.node(id);
    root.parent.is_none()
        && root.arm.is_none()
        && root.surface.is_none()
        && root.node_type == NodeType::View as u8
        && root.bindings.iter().all(|id| {
            let b = p.binding(id);
            // Tags can add margins or cell padding. A popover enters the top layer.
            if b.kind == BindingKind::Prop {
                return !matches!(
                    PropId::from_wire(b.id),
                    Some(PropId::SemanticTag | PropId::Popover)
                );
            }
            let Some(prop) = StyleId::from_bit(u32::from(b.id)).and_then(style_operand) else {
                return true;
            };
            if !viewport_edge(prop)
                && prop.limit().is_none()
                && !matches!(prop, P::DISPLAY | P::POSITION)
            {
                return true;
            }
            // The resolved box loses theme names and skips clears that remove earlier rules at mount.
            let Some(value) = unthemed_literal(p, &b) else {
                return false;
            };
            let word = value.as_str();
            match prop {
                P::DISPLAY => word == Some("block"),
                P::POSITION => word == Some("static"),
                P::WIDTH | P::HEIGHT => {
                    word.and_then(|s| s.strip_suffix('%'))
                        .and_then(literal::basis_points)
                        == Some(10_000)
                }
                P::MAX_WIDTH | P::MAX_HEIGHT => false,
                _ if prop.border_style_side().is_some() => word.is_some_and(|s| {
                    literal::value_in(prop, literal::Literal::Str(s), None).is_some()
                }),
                _ => value.as_number() == Some(0.) || word == Some("0px"),
            }
        })
}

fn viewport_roots(p: &Plan, boxes: &[BoxSummary]) -> Vec<bool> {
    use exact_core::style_ir::{literal, StylePropId as P};
    // A descendant's block margin can collapse through its ancestors and move the
    // root. A region or component can supply different descendants on each mount.
    let mut fixed = vec![true; boxes.len()];
    let unproved = p.nodes.iter().filter_map(|n| {
        let parent = n.parent?;
        n.bindings
            .iter()
            .any(|id| {
                let b = p.binding(id);
                match b.kind {
                    BindingKind::Prop => b.id == PropId::SemanticTag as u16,
                    BindingKind::Style => match StyleId::from_bit(u32::from(b.id)) {
                        Some(StyleId::MarginTop | StyleId::MarginBottom) => true,
                        // A clear can remove a positioned ancestor that paint_gaps still sees.
                        Some(StyleId::PositionType) => unthemed_literal(p, &b)
                            .and_then(|v| {
                                literal::value_in(
                                    P::POSITION,
                                    literal::Literal::Str(v.as_str()?),
                                    None,
                                )
                            })
                            .is_none(),
                        _ => false,
                    },
                }
            })
            .then_some(parent)
    });
    for parent in unproved
        .chain(p.regions.iter().filter_map(|r| r.parent))
        .chain(p.component_uses.iter().filter_map(|u| u.parent))
    {
        let mut at = Some(parent);
        while let Some(id) = at {
            if !core::mem::replace(&mut fixed[id.0 as usize], false) {
                break;
            }
            at = p.node(id).parent;
        }
    }
    for (i, candidate) in fixed.iter_mut().enumerate() {
        *candidate = *candidate
            && boxes[i].viewport_with_zero_minima()
            && plain_viewport_root(p, exact_plan::NodesId(i as u32));
    }
    fixed
}

pub(super) fn positioned_gaps<const SELECT: u32>(
    p: &Plan,
    links: crate::Links,
    boxes: &[BoxSummary],
    children: &[usize],
    layout_parent: impl Fn(usize) -> Option<usize>,
    mut gap: impl FnMut(&'static str),
) -> usize {
    use exact_core::layout_seam::eligibility::{paint_gaps, PositionedGap};
    let mut zero_minima = 0;
    let mut roots = None;
    paint_gaps(boxes, layout_parent, |node, reason| {
        let declaration = exact_plan::NodesId(node as u32);
        // Terminal and native modal dialogs are anchored against the viewport
        // out of flow, independent of the document root's containing block.
        if matches!(reason, PositionedGap::ViewportGeometry { .. })
            && (is_terminal_dialog(p, links, declaration)
                || crate::sites::dialog_block(p, &p.node(declaration)))
        {
            return;
        }
        if matches!(
            reason,
            PositionedGap::ViewportGeometry { constrained: true }
        ) {
            if SELECT & links.property_mask & crate::VIEWPORT_MINIMA != 0
                && p.node(declaration).parent.is_some_and(|id| {
                    roots.get_or_insert_with(|| viewport_roots(p, boxes))[id.0 as usize]
                })
            {
                zero_minima += 1;
                return;
            }
            gap(POSITIONED_VIEWPORT_GEOMETRY);
            return;
        }
        // Along a chain of only children a positioned box has no box outside its
        // parent to lie under.
        let window_children = SELECT & links.property_mask & crate::LISTS != 0
            && crate::lists::enabled(p, declaration)
            && p.regions
                .iter()
                .all(|region| region.parent == Some(declaration));
        // A region inside the window cannot create a sibling of its ancestors.
        if p.regions.is_empty() || window_children {
            let mut at = p.node(exact_plan::NodesId(node as u32)).parent;
            let mut depth = 0;
            while let Some(parent) = at {
                at = p.node(parent).parent;
                if at.is_some_and(|id| children[id.0 as usize] != 1) {
                    break;
                }
                if at.is_none() {
                    return;
                }
                depth += 1;
                if depth >= exact_core::layout_seam::MAX_LAYOUT_DEPTH {
                    break;
                }
            }
        }
        let key = match reason {
            PositionedGap::ViewportGeometry { .. } => POSITIONED_VIEWPORT_GEOMETRY,
            PositionedGap::PaintOrder => paint_order_key::<SELECT>(links),
        };
        gap(key)
    });
    zero_minima
}
