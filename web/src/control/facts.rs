//! The five facts of a page's structure that select parts of its control writer
//! (LLP 1172.011.000 §7), and what each selects. The admitted writer, its recorder and the
//! reference writer read the one rule here.
use super::{pick, textarea, ColdControls, Hooks, RowHooks};
use crate::plan::Plan;
use exact_kernel_style::NodeType;
use exact_plan::EventKind::{Change, Input};

/// Whether a node is mounted once and for the page's life: no region arm (`if`, `match`, `for`,
/// a keyed region, a component instance under one) and no list window is among its ancestors.
/// What a region's subject reads is not asked.
pub(crate) fn unconditional(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    let mut parent = node.parent;
    while let Some(id) = parent {
        let node = plan.node(id);
        if node.arm.is_some() {
            return false;
        }
        parent = node.parent;
    }
    node.arm.is_none() && !crate::list_window::contains_node(plan, node)
}

/// Whether a control's row, as the emitter lowered it, gives `controlListen` a reader. A lowered
/// `input` on a text field keeps its press as the field's reader; on any other control the row
/// carries `click` and installs none.
pub(super) fn listened(lowered: &Plan, node: &exact_plan::NodesRow) -> bool {
    node.handlers.iter().any(|id| {
        matches!(lowered.handler(id).event, Change | Input)
            || node.node_type == NodeType::TextInput as u8
                && lowered.facts.route_inputs.contains(&(id.0 as usize))
    })
}

/// `if(a||b)then` over the tests a page's facts keep, or nothing where they keep none.
pub(super) fn tested(tests: &[(bool, &str)], joiner: &str, then: &str) -> String {
    let kept: Vec<_> = tests.iter().filter(|t| t.0).map(|t| t.1).collect();
    if kept.is_empty() {
        return String::new();
    }
    format!("if({}){then}", kept.join(joiner))
}

impl ColdControls {
    /// Takes the facts of an admitted document's structure that cut its recorder and drain
    /// (LLP 1172.011.000 §7) from the hooks' reading of the plan.
    pub(crate) fn cut(&mut self, plan: &Plan, facts: &Hooks) {
        self.single = !facts.many;
        self.calendar = facts.calendar;
        self.text_inputs = plan.nodes.iter().all(|node| {
            node.node_type != NodeType::Control as u8
                || crate::projection::nodes::plan_element(plan, &node)
                    .is_ok_and(|(tag, _)| tag != "input")
        });
        self.no_textarea = !plan.nodes.iter().any(|node| textarea(plan, &node));
    }
}

impl Hooks {
    pub(crate) fn select_inputs(&self, plan: &Plan, rows: &mut RowHooks) {
        use crate::projection::nodes::plan_element;
        if rows.window_rows
            && rows.control_dispatch.is_none()
            && !plan.nodes.iter().any(|node| {
                plan_element(plan, &node).is_ok_and(|(tag, _)| {
                    matches!(tag.as_str(), "input" | "select" | "textarea" | "option")
                })
            })
        {
            rows.attrs.clear();
        }
        let filtered = plan.facts.cold_region.is_some() && !self.ordinary;
        let included = |node: &exact_plan::NodesRow| {
            !filtered || crate::regions::included(plan, node.parent, node.arm)
        };
        rows.row_input = plan.view_nodes().any(|(_, node)| {
            node.node_type == NodeType::TextInput as u8 && included(&node) && !textarea(plan, &node)
        });
        if filtered
            && !rows.row_input
            && !plan.view_nodes().any(|(_, node)| {
                included(&node) && plan_element(plan, &node).is_ok_and(|(tag, _)| tag == "input")
            })
        {
            rows.click = "";
        }
    }

    /// A removed row retires the managed controls inside it: only where one can leave the page.
    pub(super) fn retires(&self) -> bool {
        self.selected && self.removable
    }

    /// The selector of a control that cannot act, by what the page's structure can do to one:
    /// disable it, make an ancestor inert, both or neither.
    pub(super) fn closed(&self) -> Option<&'static str> {
        match (self.disabled, self.inert) {
            (true, true) => Some(":disabled,[inert],[inert] *"),
            (true, false) => Some(":disabled"),
            (false, true) => Some("[inert],[inert] *"),
            (false, false) => None,
        }
    }

    /// A closed control's event is dropped and the control repaired, where one can be closed.
    pub(super) fn blocked(&self) -> String {
        self.closed().map_or_else(String::new, |closed| {
            format!("if(n.matches('{closed}'))return controlRepair(n),'Dropped';")
        })
    }

    /// The closed control's door. A writer that delivers to text fields alone drops a retired
    /// or detached field's event where a field can leave the page, and a closed one's where
    /// one can close. Any other writer's door also carries every other node's press, and is whole.
    pub(super) fn door(&self, text_only: bool) -> String {
        if !text_only {
            return "if(n._retired)return 'Dropped';if(!n._control)return run(e);if(!r.isConnected||!r.contains(n))return 'Dropped';if(n.matches(':disabled')||n.closest('[inert]'))return controlEnd(n),'Dropped';".into();
        }
        let gone = pick(
            self.removable,
            "if(n._retired)return 'Dropped';if(!n.isConnected||!r.contains(n))return 'Dropped';",
        );
        format!("{gone}{}", self.blocked())
    }

    /// The guard on the repair that follows a delivery: a field that cannot leave the page
    /// needs none. `pending` keeps an awaited offer.
    pub(super) fn present_repair(&self, text_only: bool, pending: &str) -> String {
        if text_only && !self.removable {
            String::new()
        } else {
            format!("if(r.contains(n){pending})")
        }
    }

    /// Every managed control's row installs a reader, so none is repaired without a delivery.
    pub(super) fn all_read(&self) -> bool {
        !self.unread && !self.unread_row
    }

    /// How a history return orders its deliveries: with more than one control the focused one
    /// is last. The parts are the declarations, the queueing of one reading, and the close.
    pub(super) fn return_order(&self) -> [&'static str; 3] {
        if self.many {
            [
                "const active=document.activeElement,pending=[];let last;",
                "{const item=[n,p];if(n===active)last=item;else pending.push(item);}",
                "if(last)pending.push(last);",
            ]
        } else {
            ["const pending=[];", "pending.push([n,p]);", ""]
        }
    }
}
