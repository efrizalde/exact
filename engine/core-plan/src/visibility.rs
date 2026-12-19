use crate::support::{VISIBILITY_ID, VISIBILITY_KEY};
use crate::vocab::{NodeType, PropId};
use exact_plan::{BindingKind, BindingsRow, NodesRow, Opcode, Plan, StrId};

pub fn selected(used: &crate::Counts) -> bool {
    used.contains_key(VISIBILITY_KEY)
}

pub fn declaration(b: &BindingsRow) -> bool {
    b.kind == BindingKind::Style && b.id == VISIBILITY_ID
}

/// Scene projection of an admitted declaration. Admission checked the value and its owner.
pub fn at(p: &Plan, id: exact_plan::NodesId) -> bool {
    p.node(id)
        .bindings
        .iter()
        .any(|b| declaration(&p.binding(b)))
}

/// The build-time style check runs before plan admission verifies the child lists.
pub fn carried(p: &Plan, n: &NodesRow, b: &BindingsRow) -> bool {
    declaration(b) && hidden_label(p, n)
}

/// A paragraph can draw its descendants' glyphs. Only an independent label
/// can suppress all of its drawing and accessibility rows at its own site.
pub fn hidden_label(p: &Plan, n: &NodesRow) -> bool {
    if n.node_type != NodeType::Text as u8 || n.handlers.len != 0 {
        return false;
    }
    let mut parent = n.parent;
    let mut arm = n.arm;
    while parent.is_none() {
        let Some(a) = arm else { break };
        let id = p.arm(a).region;
        // A component root or slot fill can be mounted under different kinds of parent.
        if p.is_component_region(id) {
            return false;
        }
        let region = p.region(id);
        parent = region.parent;
        arm = region.arm;
    }
    if parent.is_some_and(|id| {
        let kind = p.node(id).node_type;
        kind != NodeType::View as u8 && kind != NodeType::ScrollView as u8
    }) {
        return false;
    }
    let (mut hidden, mut text) = (false, false);
    for id in n.bindings.iter() {
        let b = p.binding(id);
        if declaration(&b) {
            if hidden
                || !crate::direct(&p.code_at(b.expr), Opcode::Str)
                    .is_some_and(|s| p.str(StrId(s)) == "hidden")
            {
                return false;
            }
            hidden = true;
        } else if b.kind == BindingKind::Prop {
            match PropId::from_wire(b.id) {
                Some(PropId::Text) => text = true,
                Some(PropId::TestId | PropId::AccessibilityLabel) => {}
                _ => return false,
            }
        }
    }
    hidden && text
}
