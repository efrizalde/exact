//! Shared build-time Tier-2 inline text promotion predicate (`LLP 1186.003` D1, `LLP 1236.000` D1/D4).
//!
//! Single source of truth consumed by Apple (`apple/tool`), Android (`exact-core-link --has-tier2`),
//! and Tier-2 product link emitters (`P11`, `P18`).
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use alloc::collections::BTreeSet;
use exact_plan::{BindingKind, Code, Opcode, Operand, Plan, StrId};
use exact_schema::StyleId as S;

/// One authored plan site that promotes a build from Tier 1 (`0 B` `exact-text`)
/// to Tier 2 (`exact-text` + platform shaper + glyph-line renderer; `LLP 1186.003` D1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tier2Promotion {
    pub node: u32,
    pub property: &'static str,
    pub reason: &'static str,
}

fn is_inline_box_edge_style(id: u32) -> Option<&'static str> {
    Some(match id {
        x if x == S::PaddingTop as u32 => "padding_top",
        x if x == S::PaddingRight as u32 => "padding_right",
        x if x == S::PaddingBottom as u32 => "padding_bottom",
        x if x == S::PaddingLeft as u32 => "padding_left",
        x if x == S::MarginTop as u32 => "margin_top",
        x if x == S::MarginRight as u32 => "margin_right",
        x if x == S::MarginBottom as u32 => "margin_bottom",
        x if x == S::MarginLeft as u32 => "margin_left",
        x if x == S::BorderWidthTop as u32 => "border_width_top",
        x if x == S::BorderWidthRight as u32 => "border_width_right",
        x if x == S::BorderWidthBottom as u32 => "border_width_bottom",
        x if x == S::BorderWidthLeft as u32 => "border_width_left",
        _ => return None,
    })
}

fn literal_string<'a>(plan: &'a Plan, code: Code) -> Option<&'a str> {
    let id = crate::direct(&plan.code_at(code), Opcode::Str)?;
    Some(plan.str(StrId(id)))
}

fn pushes_str(plan: &Plan, code: Code, target: &str) -> bool {
    let bytes = plan.code_at(code);
    let mut at = 0usize;
    while at < bytes.len() {
        let Some(op) = Opcode::from_wire(bytes[at]) else {
            return false;
        };
        at += 1;
        for operand in op.operands() {
            let width = match operand {
                Operand::U8 | Operand::Enum(_) => 1,
                Operand::U16 => 2,
                Operand::U32 | Operand::Str | Operand::Idx(_) => 4,
                Operand::F64 => 8,
            };
            if let (Operand::Str, Some(word)) = (operand, bytes.get(at..at + 4)) {
                let text = plan.str(StrId(u32::from_le_bytes(word.try_into().unwrap())));
                if text == target {
                    return true;
                }
            }
            at = at.saturating_add(width);
        }
    }
    false
}

/// Build-time per-feature predicate (`P18`, `LLP 1186.003` D1) naming every authored
/// plan node and property that promotes a build from Tier 1 (`0 B` `exact-text`) to
/// Tier 2. Nodes in `skip_nodes` (such as vector/SVG subtrees) are excluded.
pub fn tier2_text_promotions(plan: &Plan, skip_nodes: &BTreeSet<u32>) -> Vec<Tier2Promotion> {
    let mut out = Vec::new();
    for (i, n) in plan.nodes.iter().enumerate() {
        let node = i as u32;
        if skip_nodes.contains(&node) {
            continue;
        }
        let is_inline = n.bindings.iter().map(|id| plan.binding(id)).any(|b| {
            b.kind == BindingKind::Style
                && u32::from(b.id) == S::Display as u32
                && pushes_str(plan, b.expr, "inline")
        });
        for b in n.bindings.iter().map(|id| plan.binding(id)) {
            if b.kind != BindingKind::Style {
                continue;
            }
            let id = u32::from(b.id);
            if id == S::OverflowWrap as u32
                && n.node_type != exact_schema::NodeType::TextInput as u8
                && literal_string(plan, b.expr) == Some("anywhere")
            {
                out.push(Tier2Promotion {
                    node,
                    property: "overflow_wrap",
                    reason: "CSS overflow-wrap: anywhere (min-content and line breaks)",
                });
            } else if id == S::TextWrapStyle as u32 && literal_string(plan, b.expr) != Some("auto")
            {
                out.push(Tier2Promotion {
                    node,
                    property: "text_wrap_style",
                    reason: "CSS text-wrap: balance",
                });
            } else if id == S::WrapFlow as u32 {
                out.push(Tier2Promotion {
                    node,
                    property: "wrap_flow",
                    reason: "CSS exclusions wrap-flow",
                });
            } else if id == S::ShapeOutside as u32 {
                out.push(Tier2Promotion {
                    node,
                    property: "shape_outside",
                    reason: "CSS shapes shape-outside",
                });
            } else if id == S::ShapeMargin as u32 {
                out.push(Tier2Promotion {
                    node,
                    property: "shape_margin",
                    reason: "CSS shapes shape-margin",
                });
            } else if id == S::TextAlign as u32 && pushes_str(plan, b.expr, "justify") {
                out.push(Tier2Promotion {
                    node,
                    property: "text_align",
                    reason: "CSS text-align: justify",
                });
            } else if is_inline {
                if let Some(edge) = is_inline_box_edge_style(id) {
                    out.push(Tier2Promotion {
                        node,
                        property: edge,
                        reason: "non-atomic inline box edges",
                    });
                }
            }
        }
    }
    out
}

/// Whether the authored plan promotes to Tier-2 inline text (`LLP 1186.003` D1).
pub fn needs_tier2_text(plan: &Plan) -> bool {
    let empty = BTreeSet::new();
    !tier2_text_promotions(plan, &empty).is_empty()
}

/// Styles additionally carried natively by the Tier-2 inline text stack.
pub fn tier2_carried_style(id: u32) -> bool {
    id == S::TextWrapStyle as u32
        || id == S::FontFamily as u32
        || id == S::OverflowWrap as u32
        || id == S::WrapFlow as u32
        || id == S::ShapeOutside as u32
        || id == S::ShapeMargin as u32
}

/// Formats a build diagnostic naming every plan node and property that promoted to Tier 2.
pub fn format_tier2_promotion_diagnostic(promotions: &[Tier2Promotion]) -> String {
    let sites: Vec<String> = promotions
        .iter()
        .map(|p| format!("{} on plan node {} ({})", p.property, p.node, p.reason))
        .collect();
    format!("Tier-2 inline text promoted by {}", sites.join(", "))
}
