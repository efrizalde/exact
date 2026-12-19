//! Layout supplied by a view's semantic tag. The descriptor carries the kernel's
//! fixed defaults as implied rules, below the plan's style bindings.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::vocab::{NodeType, PropId, StyleId};
use exact_core::style_ir::{
    StyleIr, StyleOperand, StylePropId as P, StyleRule, StyleSite, StyleValue as V,
};
use exact_core::{CoreFault, SlotId, Turn};
use exact_plan::{BindingKind, BindingsRow, NodesId, NodesRow, Opcode, Plan, RegionKind, StrId};

fn literal<'p>(p: &'p Plan, b: &BindingsRow) -> Option<&'p str> {
    crate::direct(&p.code_at(b.expr), Opcode::Str).map(|id| p.str(StrId(id)))
}

fn tags<'a>(p: &'a Plan, n: &'a NodesRow) -> impl Iterator<Item = BindingsRow> + 'a {
    n.bindings
        .iter()
        .map(move |id| p.binding(id))
        .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::SemanticTag as u16)
}

/// Whether a generated product needs the implied margins on a region mount.
pub fn needs_conditional_descriptions(p: &Plan) -> bool {
    let span = exact_core_regions::template::interval(p);
    p.nodes.iter().any(|n| {
        n.node_type == NodeType::View as u8
            && tags(p, &n).any(|b| matches!(literal(p, &b), Some("dl" | "dd")))
            && crate::regions::in_forest(p, span, n)
    })
}

pub(super) fn conditional_scope(p: &Plan, n: &NodesRow, word: &str) -> bool {
    // A retained row republishes only changed fields. A second tag could leave stale margins.
    if tags(p, n).nth(1).is_some()
        || word == "dd" && inline_start::<true>(p, n).is_none()
        || !n.bindings.iter().all(|id| known_margin(p, &p.binding(id)))
    {
        return false;
    }
    if n.arm
        .is_some_and(|a| p.region(p.arm(a).region).kind != RegionKind::When)
    {
        return false;
    }
    // A shared body can inherit a different direction at each use.
    let mut arm = n.arm;
    while let Some(a) = arm {
        let id = p.arm(a).region;
        if p.is_component_region(id) {
            return false;
        }
        arm = p.region(id).arm;
    }
    !core::iter::successors(crate::sites::enclosing_row(p, n), |&id| {
        crate::sites::enclosing(p, id)
    })
    .any(|id| p.node(id).node_type == NodeType::List as u8)
}

// The generated row can restore a margin only for values covered by its declarations.
fn known_margin(p: &Plan, b: &BindingsRow) -> bool {
    use StyleId::{MarginBottom, MarginLeft, MarginRight, MarginTop};
    if b.kind != BindingKind::Style
        || !matches!(
            StyleId::from_bit(u32::from(b.id)),
            Some(MarginTop | MarginRight | MarginBottom | MarginLeft)
        )
    {
        return true;
    }
    let fixed = |v: exact_plan::Value| {
        v.as_str()
            .is_none_or(|s| crate::theme::any_token(p, s).is_none())
    };
    if let Some(v) = crate::literal_value(p, b) {
        return fixed(v);
    }
    if let Some(slot) = crate::code::value_expr(p, b)
        .and_then(|expr| crate::direct(&p.code_at(expr), Opcode::LoadSlot))
        .map(exact_plan::SlotsId)
    {
        if crate::code::external_slot(p, slot) || p.route_hold_slot() == Some(slot) {
            return false;
        }
    }
    crate::code::closed_values(p, b, |v| fixed(v).then_some(())).is_some()
}

/// The inline start side of a description whose inherited direction is fixed.
fn inline_start<const REGIONAL: bool>(p: &Plan, n: &NodesRow) -> Option<P> {
    let mut node = *n;
    loop {
        let mut directions = node
            .bindings
            .iter()
            .map(|id| p.binding(id))
            .filter(|b| b.kind == BindingKind::Style && b.id == StyleId::Direction as u16);
        if let Some(first) = directions.next() {
            let last = directions.last();
            let word = literal(p, &last.unwrap_or(first))?;
            // A theme token or a second writer can change direction after the region fixes the side.
            if REGIONAL && (last.is_some() || crate::theme::any_token(p, word).is_some()) {
                return None;
            }
            return match word {
                "ltr" => Some(P::MARGIN_LEFT),
                "rtl" => Some(P::MARGIN_RIGHT),
                _ => None,
            };
        }
        let parent = if REGIONAL {
            crate::sites::enclosing_row(p, &node)
        } else {
            node.parent
        };
        let Some(parent) = parent else {
            return Some(P::MARGIN_LEFT);
        };
        node = p.node(parent);
    }
}

/// Report tag refusals and identify regional descriptions whose style writers must agree.
pub(super) fn inspect(
    p: &Plan,
    n: &NodesRow,
    descriptions: Option<&crate::regions::DescriptionMargins>,
    in_region: &mut impl FnMut(NodesRow) -> bool,
    missing: &mut impl FnMut(String, usize),
) -> bool {
    let mut regional_description = false;
    for b in tags(p, n) {
        let fixed = literal(p, &b);
        let mut check = |word: &str| {
            let prop = |id: PropId| {
                n.bindings
                    .iter()
                    .map(|id| p.binding(id))
                    .find(|b| b.kind == BindingKind::Prop && b.id == id as u16)
            };
            if word == "textarea" && n.node_type == NodeType::TextInput as u8 {
                let _ = prop(PropId::Rows);
            }
            let refused = match word {
                _ if n.node_type != NodeType::View as u8 => false,
                "table" | "caption" | "thead" | "tbody" | "tfoot" | "tr" | "th" | "td" => {
                    fixed.is_none()
                }
                "dl" | "dd" => {
                    let regional = in_region(*n);
                    regional_description |= regional;
                    fixed.is_none()
                        || if regional {
                            !descriptions.is_some_and(|link| (link.accepts)(p, n, word))
                        } else {
                            word == "dd" && inline_start::<false>(p, n).is_none()
                        }
                }
                _ => false,
            };
            if refused {
                missing(format!("value.prop.semanticTag.{word}"), 1);
            }
        };
        if let Some(word) = fixed {
            check(word);
        } else if !crate::closed_words(p, &b, check) {
            missing("value.prop.semanticTag".into(), 1);
        }
    }
    regional_description
}

pub(super) fn mount(
    p: &Plan,
    turn: &mut Turn<'_>,
    node: SlotId,
    value: Option<&exact_plan::Value>,
) -> Result<(), CoreFault> {
    if !matches!(value.and_then(exact_plan::Value::as_str), Some("dl" | "dd")) {
        return Ok(());
    }
    let id = turn.declaration(node).ok_or(CoreFault::InvalidPlan)?;
    let row = p.node(NodesId(id));
    if row.node_type != NodeType::View as u8 {
        return Ok(());
    }
    let mut rules = vec![StyleRule::initial_content_box()];
    defaults::<true>(p, &row, &mut rules);
    turn.set_layout_style(node, StyleSite::new(StyleIr::compile(&rules)?))
}

pub(super) fn defaults<const REGIONAL: bool>(p: &Plan, n: &NodesRow, rules: &mut Vec<StyleRule>) {
    if n.node_type != NodeType::View as u8 {
        return;
    }
    let Some(b) = tags(p, n).last() else {
        return;
    };
    let mut implied = |property, value| {
        rules.push(StyleRule {
            selector: Default::default(),
            specificity: 0,
            order: rules.len() as u32,
            property,
            operand: StyleOperand::Implied(value),
        })
    };
    match literal(p, &b) {
        Some("dl") => {
            for side in [P::MARGIN_TOP, P::MARGIN_BOTTOM] {
                implied(side, V::Em(1f32.to_bits()));
            }
        }
        Some("dd") => {
            if let Some(side) = inline_start::<REGIONAL>(p, n) {
                implied(side, V::Length(40 * 64));
            }
        }
        _ => {}
    }
}

/// Only a lone heading at the top of a sheet gets the platform layout. A
/// branch or component beside the heading can introduce another child later.
pub(crate) fn sheet_headers(p: &Plan) -> alloc::collections::BTreeSet<u32> {
    use crate::sites::literal_prop;
    let word = |node: &NodesRow, prop| literal_prop(p, node, prop).map(|id| p.str(id));
    let plain = |node: &NodesRow| {
        !node.bindings.iter().any(|id| {
            let b = p.binding(id);
            b.written
                && (b.kind == BindingKind::Style
                    || b.kind == BindingKind::Prop && b.id == PropId::FontShorthand as u16)
        })
    };
    let mut headers = alloc::collections::BTreeSet::new();
    for title in p.nodes.iter() {
        let Some(id) = title.parent else { continue };
        if title.order != 0
            || title.node_type != NodeType::Text as u8
            || word(&title, PropId::AccessibilityRole) != Some("heading")
        {
            continue;
        }
        let header = p.node(id);
        let Some(parent) = header.parent else {
            continue;
        };
        if header.order != 0
            || word(&header, PropId::SemanticTag) != Some("header")
            || !plain(&header)
            || !plain(&title)
        {
            continue;
        }
        if crate::native_tables::sheet_dialog(p, &p.node(parent)) {
            headers.insert(id.0);
        }
    }
    if !headers.is_empty() {
        for parent in p
            .nodes
            .iter()
            .filter(|n| n.order != 0)
            .filter_map(|n| n.parent)
            .chain(p.regions.iter().filter_map(|r| r.parent))
            .chain(p.component_uses.iter().filter_map(|u| u.parent))
            .chain(p.component_slots.iter().filter_map(|s| s.parent))
        {
            headers.remove(&parent.0);
        }
    }
    headers
}

pub(crate) type SheetHeaders = dyn Fn(u32) -> Option<StyleSite>;
pub(crate) type PrepareHeaders = fn(&Plan) -> Option<Box<SheetHeaders>>;

pub(crate) fn prepare_headers(p: &Plan) -> Option<Box<SheetHeaders>> {
    use exact_core::style_ir::{Align, Display};
    let declarations = sheet_headers(p);
    if declarations.is_empty() {
        return None;
    }
    const JUSTIFY_CENTER: V = V::Keyword(3);
    const TEXT_CENTER: V = V::Keyword(2);
    const BORDER_BOX: V = V::Keyword(1);
    // Keep the heading clear of the corners when it wraps past the minimum height.
    let rules = [
        (P::DISPLAY, V::Display(Display::Flex)),
        (P::ALIGN, V::Align(Align::Center)),
        (P::JUSTIFY, JUSTIFY_CENTER),
        (P::TEXT_ALIGN, TEXT_CENTER),
        (P::BOX_SIZING, BORDER_BOX),
        (P::MIN_HEIGHT, V::Length(56 * 64)),
        (P::PAD_LEFT, V::Length(20 * 64)),
        (P::PAD_RIGHT, V::Length(20 * 64)),
        (P::PAD_TOP, V::Length(12 * 64)),
        (P::PAD_BOTTOM, V::Length(12 * 64)),
    ]
    .map(|(property, value)| StyleRule {
        property,
        // UIKit needs the alignment in the text row to centre wrapped lines.
        operand: StyleOperand::binding(value, property == P::TEXT_ALIGN),
        ..StyleRule::initial_content_box()
    });
    let style = StyleSite::new(StyleIr::compile(&rules).expect("sheet header defaults"));
    Some(Box::new(move |id| {
        declarations.contains(&id).then(|| style.clone())
    }))
}
