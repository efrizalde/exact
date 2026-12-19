//! Scene kinds for Apple host selection and UIKit admission (LLP 1258.003 D4).
use exact_plan::{BindingKind, NodesId, NodesRow, Plan};
use exact_scene_images::{Host, Kind};
use exact_schema::{ControlKind, NodeType, PropId};

pub fn literal_string(plan: &Plan, expr: exact_plan::Code) -> Option<&str> {
    use exact_plan::{Opcode, StrId};
    let id = exact_core_plan::direct(&plan.read_code_at(expr).0, Opcode::Str)?;
    Some(plan.str(StrId(id)))
}

pub fn control_kind(plan: &Plan, n: &NodesRow) -> Option<ControlKind> {
    let (mut ty, mut role, mut has_val) = (None, None, false);
    for b in n
        .bindings
        .iter()
        .map(|i| plan.binding(i))
        .filter(|b| b.kind == BindingKind::Prop)
    {
        match PropId::from_wire(b.id) {
            Some(PropId::Type) => ty = literal_string(plan, b.expr),
            Some(PropId::AccessibilityRole) => role = literal_string(plan, b.expr),
            Some(PropId::Value | PropId::Start) => has_val = true,
            _ => {}
        }
    }
    ControlKind::from_parts(NodeType::Control, ty, role, has_val)
}

pub fn native_kind(plan: &Plan, node: &NodesRow) -> Option<Kind> {
    let ty = NodeType::from_wire(node.node_type)?;
    let control = if ty == NodeType::Control {
        control_kind(plan, node)
    } else {
        None
    };
    exact_scene_images::kind_of_schema(ty, control)
}

pub fn scene_table() -> serde_json::Value {
    serde_json::from_str(include_str!("../scene/tables/scene.json")).expect("scene schema")
}

#[derive(Debug)]
pub struct KindRefusal {
    pub key: String,
    pub description: String,
    pub guidance: String,
    pub nodes: Vec<NodesId>,
}

impl KindRefusal {
    pub fn message(&self) -> String {
        format!(
            "UIKit cannot present {}. {}",
            self.description, self.guidance
        )
    }
}

/// A host that checks Canvas surfaces separately supplies its own drawer diagnostics.
pub fn kind_refusals(plan: &Plan, canvas_handled: bool) -> Vec<KindRefusal> {
    let mut sites = std::collections::BTreeMap::<_, Vec<_>>::new();
    for (index, node) in plan.nodes.iter().enumerate() {
        if let Some(kind) = native_kind(plan, &node).filter(|kind| !kind.presented(Host::Uikit)) {
            sites
                .entry(kind.name())
                .or_default()
                .push(NodesId(index as u32));
        }
    }
    if sites.is_empty() {
        return Vec::new();
    }
    let scene = scene_table();
    scene["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| {
            let refusal = row.get("uikit_refusal")?;
            if canvas_handled && row["uikit_drawer"] == true {
                return None;
            }
            Some(KindRefusal {
                nodes: sites.remove(row["name"].as_str().unwrap())?,
                key: refusal["key"].as_str().unwrap().into(),
                description: refusal["description"].as_str().unwrap().into(),
                guidance: refusal["guidance"].as_str().unwrap().into(),
            })
        })
        .collect()
}
