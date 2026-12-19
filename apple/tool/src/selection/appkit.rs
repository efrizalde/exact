//! Plan predicates for AppKit products, independent of host and archive configuration.
pub use exact_core_plan::native_tables::{
    node_has, plan_uses_menu_placement, plan_uses_window_links,
};
use exact_core_plan::{literal_value, presentation};
use exact_plan::{BindingKind, Plan, Value};
use exact_schema::{NodeType, PropId, StyleId};

pub fn plan_uses_form_controls(plan: &Plan) -> bool {
    plan.nodes.iter().any(|n| {
        n.node_type == NodeType::Control as u8
            && !matches!(
                crate::admit::last_prop(plan, &n, PropId::Type)
                    .and_then(|b| super::literal_string(plan, b.expr)),
                Some("button" | "progress")
            )
    })
}

// The scene carries the role and selection, but no per-node appearance override.
// A custom face excludes only its own family, so custom radios can coexist with plain tabs.
pub fn plan_uses_segments(plan: &Plan, group: &str, item: &str, state: PropId) -> bool {
    if !super::native_property(plan, &[state]) {
        return false;
    }
    let mut has_group = false;
    for node in plan.nodes.iter() {
        for role in node
            .bindings
            .iter()
            .map(|id| plan.binding(id))
            .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::AccessibilityRole as u16)
        {
            let name = super::literal_string(plan, role.expr);
            if name.is_none_or(|r| r == group || r == item) {
                let custom = node.bindings.iter().map(|id| plan.binding(id)).any(|b| {
                    b.kind == BindingKind::Style
                        && b.id == StyleId::Appearance as u16
                        && super::literal_string(plan, b.expr) != Some("auto")
                });
                if custom {
                    return false;
                }
                has_group |= name != Some(item);
            }
        }
    }
    has_group
}

pub fn motion(plan: &Plan) -> (bool, bool, bool) {
    let uses_timing = |id: StyleId| {
        plan.bindings.iter().any(|b| {
            b.kind == BindingKind::Style
                && b.id == id as u16
                && !literal_value(plan, &b)
                    .is_some_and(|v| v.as_str().is_some_and(|s| s.trim() == "none"))
        })
    };
    let layout = uses_timing(StyleId::LayoutTransition);
    let transitions = layout || uses_timing(StyleId::Transition);
    let transform = transitions
        || exact_core_link::plan_uses_translate(plan)
        || plan.bindings.iter().any(|b| {
            presentation::planar_rotation(plan, &b).map_or_else(
                || presentation::rotates(&b) && literal_value(plan, &b).is_none(),
                |angle| angle % 360. != 0.,
            ) || (b.kind == BindingKind::Style
                && b.id == StyleId::Scale as u16
                && !matches!(literal_value(plan, &b), Some(Value::Number(n)) if n as f32 == 1.0))
        });
    (layout, transitions, transform)
}

// An empty set requests the full range for computed weights. For literals
// include body and heading defaults, and bound the amount of work at launch.
pub fn worker_font_weights(plan: &Plan) -> Vec<u32> {
    let mut weights = std::collections::BTreeSet::from([400, 700]);
    for b in plan
        .bindings
        .iter()
        .filter(|b| b.kind == BindingKind::Style && b.id == StyleId::FontWeight as u16)
    {
        let Some(choices) = exact_core_plan::literal_numbers(plan, &b) else {
            return Vec::new();
        };
        weights.extend(choices.into_iter().map(|n| (n as u32).clamp(100, 900)));
        if weights.len() > 9 {
            return Vec::new();
        }
    }
    weights.into_iter().collect()
}

pub fn uses_shared_editor(plan: &Plan) -> bool {
    plan.nodes.iter().any(|node| {
        node.node_type == NodeType::TextInput as u8
            && !node.bindings.iter().any(|id| {
                let b = plan.binding(id);
                let literal = || super::literal_string(plan, b.expr);
                b.kind == BindingKind::Prop
                    && match PropId::from_wire(b.id) {
                        Some(PropId::SemanticTag) => literal() == Some("textarea"),
                        Some(PropId::Type) => literal() == Some("password"),
                        Some(PropId::Multiple) => true,
                        _ => false,
                    }
            })
    })
}
