//! LLP 1230 D6. Exercise the full CSS setter and its diagnostics on the
//! authored plan, including declarations outside the native paint tables.

use crate::exact_runner::Runner;
use exact_core_engine::{project_static_snapshot, DevStyleSnapshot, SsrNode};
use exact_core_plan::native_tables::NativeTables;
use exact_kernel_style::StyleId;
use exact_plan::{BindingKind, BindingsRange, Plan};

pub fn project(src: &str) -> DevStyleSnapshot {
    let plan = contract::bake(contract::compile(src).unwrap(), ()).unwrap();
    project_static_snapshot(&plan, &[]).unwrap()
}

pub fn node<'a>(snapshot: &'a DevStyleSnapshot, id: &str) -> SsrNode<'a> {
    snapshot
        .view_node(snapshot.find_views_by_test_id(id)[0])
        .unwrap()
}

pub fn style<'a>(snapshot: &'a DevStyleSnapshot, id: &str) -> &'a exact_kernel_style::StyleProps {
    node(snapshot, id).style
}

/// A root-state fixture with native actions and CSS rendering. Give the
/// native session the same nodes, props and handlers. Only the snapshot
/// renders the selected CSS rows, using every binding in the original plan.
pub struct Live {
    pub runner: Runner,
    plan: Plan,
}

impl Live {
    pub fn new(plan: Plan, css: impl Fn(StyleId, bool) -> bool) -> Self {
        let mut native = plan.clone();
        let mut bindings = Vec::new();
        for node in native.nodes.to_mut() {
            let start = bindings.len() as u32;
            for id in node.bindings.iter() {
                let row = plan.binding(id);
                if row.kind == BindingKind::Style
                    && css(
                        StyleId::from_bit(u32::from(row.id)).unwrap(),
                        exact_core_plan::literal_value(&plan, &row).is_some(),
                    )
                {
                    continue;
                }
                bindings.push(row);
            }
            node.bindings = BindingsRange {
                start,
                len: bindings.len() as u32 - start,
            };
        }
        *native.bindings.to_mut() = bindings;
        let runner = Runner::boot_native(
            native,
            (),
            Default::default(),
            "/",
            &NativeTables::UIKIT_TEST,
        )
        .unwrap();
        Self { plan, runner }
    }

    pub fn snapshot(&self) -> DevStyleSnapshot {
        let mut slots = Vec::new();
        for slot in &self.plan.slots {
            assert!(slot.owner.is_none(), "expected only root state");
            let name = self.plan.str(slot.name);
            slots.push((name, self.runner.slot(name).unwrap().clone()));
        }
        project_static_snapshot(&self.plan, &slots).unwrap()
    }
}
