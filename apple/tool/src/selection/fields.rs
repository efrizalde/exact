use super::{literal_string, native};
use exact_plan::{BindingKind, BindingsRow, Plan};
use exact_schema::{NodeType, PropId};

/// Whether this Apple product needs date or time input.
pub fn date_picker(plan: &Plan, canvas: bool, all_controls: bool) -> bool {
    DatePickers::select(plan, canvas, all_controls).any()
}

#[derive(Clone, Copy, Default)]
pub(crate) struct DatePickers {
    pub day: bool,
    pub time: bool,
}

impl DatePickers {
    pub fn select(plan: &Plan, canvas: bool, all: bool) -> Self {
        Self {
            day: !canvas && (all || native(plan, "Date")),
            time: !canvas && (all || native(plan, "Time")),
        }
    }
    pub fn any(self) -> bool {
        self.day || self.time
    }
}

pub(crate) fn field_insets(plan: &Plan) -> bool {
    content_insets(plan, NodeType::TextInput)
}

pub(super) fn content_insets(plan: &Plan, kind: NodeType) -> bool {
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
    bindings_for(plan, kind)
        .any(|b| b.kind == BindingKind::Style && edges.iter().any(|edge| *edge as u16 == b.id))
}

fn bindings_for(plan: &Plan, kind: NodeType) -> impl Iterator<Item = BindingsRow> + '_ {
    plan.nodes
        .iter()
        .filter(move |node| node.node_type == kind as u8)
        .flat_map(|node| node.bindings.iter())
        .map(|id| plan.binding(id))
}

fn field_property(plan: &Plan, prop: PropId, matches: impl Fn(&BindingsRow) -> bool) -> bool {
    bindings_for(plan, NodeType::TextInput)
        .any(|b| b.kind == BindingKind::Prop && b.id == prop as u16 && matches(&b))
}

pub fn textarea(plan: &Plan) -> bool {
    field_property(plan, PropId::SemanticTag, |b| {
        literal_string(plan, b.expr).is_none_or(|tag| tag.eq_ignore_ascii_case("textarea"))
    })
}

pub fn search_field(plan: &Plan) -> bool {
    field_property(plan, PropId::Type, |b| {
        let mut search = false;
        let closed = exact_core_plan::closed_words(plan, b, |ty| {
            search |= ty.eq_ignore_ascii_case("search");
        });
        search || !closed
    })
}

pub fn growing_textarea(plan: &Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == BindingKind::Style
            && b.id == exact_schema::StyleId::FieldSizing as u16
            && literal_string(plan, b.expr) == Some("content")
    })
}

/// A field with a value and only an input handler already uses the ordinary editor.
pub(crate) fn field_policy(plan: &Plan) -> bool {
    use exact_plan::EventKind;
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

fn field_type_may_be_secure(plan: &Plan, expr: exact_plan::Code) -> bool {
    literal_string(plan, expr).is_none_or(|value| value.eq_ignore_ascii_case("password"))
}

pub(crate) fn secure_field_text(plan: &Plan) -> bool {
    field_property(plan, PropId::Type, |b| {
        field_type_may_be_secure(plan, b.expr)
    })
}

fn focus_listener(plan: &Plan, event: exact_plan::EventKind) -> bool {
    use exact_plan::EventKind::{Blur, Focus, Focusin, Focusout};
    let observer = match event {
        Focus => Focusin,
        Blur => Focusout,
        _ => return false,
    };
    plan.handlers.iter().any(|h| h.event == observer)
}

/// The scene selects individual fields once the containing groups are mounted.
pub(crate) fn field_handles(plan: &Plan, event: exact_plan::EventKind) -> bool {
    let observed = focus_listener(plan, event);
    plan.nodes.iter().any(|node| {
        node.node_type == NodeType::TextInput as u8
            && (observed
                || node
                    .handlers
                    .iter()
                    .any(|id| plan.handler(id).event == event))
    })
}

pub(crate) fn field_submit(plan: &Plan) -> bool {
    field_handles(plan, exact_plan::EventKind::Submit)
}

pub(crate) fn field_completion(plan: &Plan) -> bool {
    use exact_plan::EventKind::{Change, Input};
    plan.nodes.iter().any(|node| {
        node.node_type == NodeType::TextInput as u8
            && [Input, Change].into_iter().all(|event| {
                node.handlers
                    .iter()
                    .any(|handler| plan.handler(handler).event == event)
            })
    })
}
