use super::SourceMap;
use exact_kernel_style::{PropId, StyleId};
use exact_plan::{ArmsId, BindingKind, NodesId, Plan, Value as Literal};
use serde_json::{json, Value};

fn place(entry: &mut Value, parent: Option<NodesId>, arm: Option<ArmsId>, order: u32) {
    entry["parent"] = json!(parent.map(|p| p.0));
    entry["arm"] = json!(arm.map(|a| a.0));
    entry["order"] = json!(order);
}

impl SourceMap {
    /// Add declaration placement and direct binding values to the compiler map.
    pub fn detailed_plan_map(&self, plan: &Plan, bytes: &[u8]) -> String {
        let mut doc: Value = serde_json::from_str(&self.json(bytes)).expect("compiler map is JSON");
        let uses = crate::module_targets::module_uses(plan, self);
        if !uses.is_empty() {
            doc["moduleUses"] = json!(uses);
        }
        let mut lines = Default::default();
        for (i, node) in plan.nodes.iter().enumerate() {
            let entry = &mut doc["nodes"][i];
            place(entry, node.parent, node.arm, node.order);
            let span = self.sites.nodes[i].span;
            let text = &self.sources.texts[span.source_id as usize];
            let range = self.source_range(span, span, &mut lines).ok();
            entry["tag"] = json!(range.and_then(|[a, b]| text.get(a as usize..b as usize)));
            entry["props"] = json!({});
            entry["styles"] = json!({});
            for id in node.bindings.iter() {
                let b = plan.binding(id);
                let (kind, name) = match b.kind {
                    BindingKind::Prop => ("props", PropId::from_wire(b.id).unwrap().name()),
                    BindingKind::Style => {
                        ("styles", StyleId::from_bit(b.id.into()).unwrap().name())
                    }
                };
                entry[kind][name] = match exact_core_plan::binding_literal_value(plan, &b) {
                    Some(Literal::Number(n)) => json!(n),
                    Some(Literal::Bool(b)) => json!(b),
                    Some(Literal::Option(None)) => Value::Null,
                    Some(text @ exact_plan::str_value!()) => json!(text.text()),
                    _ => json!({"computed": true}),
                };
            }
        }
        let mut arms = Vec::with_capacity(plan.arms.len());
        for (i, arm) in plan.arms.iter().enumerate() {
            let r = plan.region(arm.region);
            let mut entry = json!({
                "region": arm.region.0, "kind": r.kind.name(), "index": i as u32 - r.arms.start
            });
            place(&mut entry, r.parent, r.arm, r.order);
            arms.push(entry);
        }
        doc["arms"] = Value::Array(arms);
        let mut fills = vec![None; plan.component_uses.len()];
        for frame in &plan.component_use_frames {
            fills[frame.use_id.0 as usize] = frame.slot_arm.map(|a| a.0);
        }
        for (i, &(_, id)) in self.sites.component_uses.iter().enumerate() {
            let call = plan.component_use(id);
            let entry = &mut doc["component_uses"][i];
            place(entry, call.parent, call.arm, call.order);
            entry["body"] = json!(plan.component_def(call.def).arm.0);
            entry["slot_arm"] = json!(fills[id.0 as usize]);
        }
        let mut slots = Vec::new();
        for slot in &plan.component_slots {
            let mut entry = json!({"body": plan.component_def(slot.def).arm.0});
            place(&mut entry, slot.parent, slot.arm, slot.order);
            slots.push(entry);
        }
        doc["component_slots"] = Value::Array(slots);
        doc.to_string()
    }
}
