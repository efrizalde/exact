use super::{literal_string, native};

/// Whether this Apple product needs date or time input.
pub fn date_picker(plan: &exact_plan::Plan, canvas: bool, all_controls: bool) -> bool {
    DatePickers::select(plan, canvas, all_controls).any()
}

#[derive(Clone, Copy, Default)]
pub(crate) struct DatePickers {
    pub day: bool,
    pub time: bool,
}

impl DatePickers {
    pub fn select(plan: &exact_plan::Plan, canvas: bool, all: bool) -> Self {
        Self {
            day: !canvas && (all || native(plan, "Date")),
            time: !canvas && (all || native(plan, "Time")),
        }
    }
    pub fn any(self) -> bool {
        self.day || self.time
    }
}

pub(crate) fn field_insets(plan: &exact_plan::Plan) -> bool {
    content_insets(plan, exact_schema::NodeType::TextInput)
}

pub(super) fn content_insets(plan: &exact_plan::Plan, kind: exact_schema::NodeType) -> bool {
    use exact_schema::StyleId::*;
    let edges = [
        PaddingTop,
        PaddingRight,
        PaddingBottom,
        PaddingLeft,
        BorderWidthTop,
        BorderWidthRight,
        BorderWidthBottom,
        BorderWidthLeft,
    ];
    plan.nodes
        .iter()
        .filter(|node| node.node_type == kind as u8)
        .any(|node| {
            node.bindings
                .iter()
                .map(|id| plan.binding(id))
                .any(|binding| {
                    binding.kind == exact_plan::BindingKind::Style
                        && edges.iter().any(|edge| *edge as u16 == binding.id)
                })
        })
}

/// Whether the plan contains any multiline `textarea` (`NodeType::TextInput` with
/// `PropId::SemanticTag == "textarea"`, or dynamic `SemanticTag` on a `TextInput`).
/// Selects `apple/swift/TextArea.swift` via `Links.swift` (`LLP 1245.000` S2, `P9`: 0 B in
/// `apps/hello`, `apps/shop`, `apps/caltrain`, and single-line-only apps).
pub fn textarea(plan: &exact_plan::Plan) -> bool {
    use exact_plan::BindingKind;
    use exact_schema::{NodeType, PropId};
    plan.nodes
        .iter()
        .filter(|node| node.node_type == NodeType::TextInput as u8)
        .any(|node| {
            node.bindings.iter().any(|id| {
                let binding = plan.binding(id);
                binding.kind == BindingKind::Prop
                    && PropId::from_wire(binding.id) == Some(PropId::SemanticTag)
                    && literal_string(plan, binding.expr)
                        .is_none_or(|value| value.eq_ignore_ascii_case("textarea"))
            })
        })
}

pub fn growing_textarea(plan: &exact_plan::Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Style
            && b.id == exact_schema::StyleId::FieldSizing as u16
            && literal_string(plan, b.expr) == Some("content")
    })
}

/// A field with a value and only an input handler already uses the ordinary editor.
pub(crate) fn field_policy(plan: &exact_plan::Plan) -> bool {
    use exact_plan::{BindingKind, EventKind};
    use exact_schema::{NodeType, PropId};
    let observes_focus =
        focus_listener(plan, EventKind::Focus) || focus_listener(plan, EventKind::Blur);
    plan.nodes
        .iter()
        .filter(|node| node.node_type == NodeType::TextInput as u8)
        .any(|node| {
            if observes_focus {
                return true;
            }
            let mut has_value = false;
            for id in node.bindings.iter() {
                let binding = plan.binding(id);
                if binding.kind == BindingKind::Prop {
                    match PropId::from_wire(binding.id) {
                        Some(PropId::Value) => has_value = true,
                        Some(PropId::Editable) => return true,
                        Some(PropId::Type) if field_type_may_be_secure(plan, binding.expr) => {
                            return true;
                        }
                        _ => {}
                    }
                }
            }
            let mut handlers = node.handlers.iter();
            !has_value
                || !matches!((handlers.next(), handlers.next()),
                    (Some(id), None) if plan.handler(id).event == EventKind::Input)
        })
}

fn field_type_may_be_secure(plan: &exact_plan::Plan, expr: exact_plan::Code) -> bool {
    literal_string(plan, expr).is_none_or(|value| value.eq_ignore_ascii_case("password"))
}

pub(crate) fn secure_field_text(plan: &exact_plan::Plan) -> bool {
    use exact_plan::BindingKind;
    use exact_schema::{NodeType, PropId};
    plan.nodes
        .iter()
        .filter(|node| node.node_type == NodeType::TextInput as u8)
        .any(|node| {
            node.bindings.iter().any(|id| {
                let binding = plan.binding(id);
                binding.kind == BindingKind::Prop
                    && PropId::from_wire(binding.id) == Some(PropId::Type)
                    && field_type_may_be_secure(plan, binding.expr)
            })
        })
}

fn focus_listener(plan: &exact_plan::Plan, event: exact_plan::EventKind) -> bool {
    use exact_plan::EventKind::{Blur, Focus, Focusin, Focusout};
    let observer = match event {
        Focus => Focusin,
        Blur => Focusout,
        _ => return false,
    };
    plan.handlers.iter().any(|h| h.event == observer)
}

/// The scene selects individual fields once the containing groups are mounted.
pub(crate) fn field_handles(plan: &exact_plan::Plan, event: exact_plan::EventKind) -> bool {
    let observed = focus_listener(plan, event);
    plan.nodes.iter().any(|node| {
        node.node_type == exact_schema::NodeType::TextInput as u8
            && (observed
                || node
                    .handlers
                    .iter()
                    .any(|id| plan.handler(id).event == event))
    })
}

pub(crate) fn field_submit(plan: &exact_plan::Plan) -> bool {
    field_handles(plan, exact_plan::EventKind::Submit)
}

pub(crate) fn field_completion(plan: &exact_plan::Plan) -> bool {
    use exact_plan::EventKind::{Change, Input};
    plan.nodes.iter().any(|node| {
        node.node_type == exact_schema::NodeType::TextInput as u8
            && [Input, Change].into_iter().all(|event| {
                node.handlers
                    .iter()
                    .any(|handler| plan.handler(handler).event == event)
            })
    })
}
