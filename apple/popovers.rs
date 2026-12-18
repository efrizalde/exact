//! UIKit popover admission for source checks, per-app builds and prebuilt hosts.
//! Only the per-app compiler can exclude sites using fixed data answers.

use exact_core_plan::native_tables::{
    is_alertdialog_role, is_popover_command, is_popover_hide_action, uikit_admits_popover_close,
    uikit_refuses_popover_root,
};
use exact_plan::{ArmsId, BindingKind, BindingsRow, NodesId, NodesRow, Plan};
use exact_schema::{NodeType, PropId};
use std::collections::BTreeSet;

pub const MESSAGE: &str =
    "UIKit presents popovers only as alert dialogs or supported navigation bar and link menus";
pub const GUIDANCE: &str = "Use a dialog or a native select, or open the menu from a navigation bar button or a routed link.";

pub fn last_prop(plan: &Plan, node: &NodesRow, prop: PropId) -> Option<BindingsRow> {
    node.bindings
        .iter()
        .map(|id| plan.binding(id))
        .filter(|b| b.kind == BindingKind::Prop && b.id == prop as u16)
        .last()
}

pub fn all_closed_words(
    plan: &Plan,
    binding: &BindingsRow,
    mut pred: impl FnMut(&str) -> bool,
) -> bool {
    let mut saw = false;
    let mut ok = true;
    let closed = exact_core_plan::closed_string_words(plan, binding, |word| {
        saw = true;
        ok &= pred(word);
    });
    closed && saw && ok
}

pub fn single_constant_word(plan: &Plan, binding: &BindingsRow) -> Option<String> {
    let mut first = None;
    let same = all_closed_words(plan, binding, |word| {
        !word.is_empty() && first.get_or_insert_with(|| word.to_owned()).as_str() == word
    });
    first.filter(|_| same)
}

pub fn node_scope(plan: &Plan, node: NodesId) -> Option<TargetScope> {
    let mut arms = Vec::new();
    let mut top = node;
    let (mut parent, mut arm) = (Some(node), None);
    // Each step discards one node or arm. A valid chain cannot be longer than the plan.
    for _ in 0..=plan.nodes.len() + plan.arms.len() {
        if let Some(n) = parent.take() {
            top = n;
            let row = plan.node(n);
            (parent, arm) = (row.parent, row.arm);
            continue;
        }
        let Some(a) = arm.take() else {
            return Some((top, arms));
        };
        arms.push(a);
        let region = plan.region(plan.arm(a).region);
        (parent, arm) = (region.parent, region.arm);
    }
    None
}

type TargetScope = (NodesId, Vec<ArmsId>);

fn collect_alertdialog_popover_targets(plan: &Plan) -> Vec<(String, TargetScope)> {
    let mut candidates = Vec::new();
    let mut shadowed = BTreeSet::new();
    for (idx, node) in plan.nodes.iter().enumerate() {
        let prop = |key| last_prop(plan, &node, key);
        let Some(id) = prop(PropId::Id) else { continue };
        let popover = prop(PropId::Popover).is_some_and(|b| all_closed_words(plan, &b, |_| true));
        let alert = prop(PropId::AccessibilityRole)
            .is_some_and(|b| all_closed_words(plan, &b, is_alertdialog_role));
        if popover && alert {
            if let Some(target) =
                single_constant_word(plan, &id).zip(node_scope(plan, NodesId(idx as u32)))
            {
                candidates.push(target);
                continue;
            }
        }
        if !exact_core_plan::closed_string_words(plan, &id, |name| {
            shadowed.insert(name.to_owned());
        }) {
            // An open id can shadow any alert target.
            return Vec::new();
        }
    }
    candidates.retain(|(id, _)| !shadowed.contains(id));
    candidates
}

/// A native bar presents flat actions. A link can open a submenu. A repeated route
/// can have several live instances, each with the same local menu id.
pub fn menu_nodes(plan: &Plan, inactive_site: fn(&Plan, NodesId) -> bool) -> BTreeSet<NodesId> {
    use exact_plan::{EventKind, Opcode};
    use exact_schema::StyleId;
    use PropId::*;
    let mut accepted = BTreeSet::new();
    if plan.router.is_none()
        || !plan
            .bindings
            .iter()
            .any(|b| b.kind == BindingKind::Prop && b.id == Popover as u16)
    {
        return accepted;
    }
    let word =
        |n, prop| last_prop(plan, &plan.node(n), prop).and_then(|b| single_constant_word(plan, &b));
    let has = |n, prop| last_prop(plan, &plan.node(n), prop).is_some();
    let mut by_parent = vec![Vec::new(); plan.nodes.len()];
    for (at, n) in plan.nodes.iter().enumerate() {
        let parent = n.parent.or_else(|| {
            exact_core_plan::ancestor_nodes(plan, None, n.arm)
                .first()
                .copied()
        });
        if let Some(parent) = parent {
            by_parent[parent.0 as usize].push(NodesId(at as u32));
        }
    }
    let children = |id: NodesId| by_parent[id.0 as usize].iter().copied();
    let standalone = |id| {
        ![Commandfor, Command, ContextPopover, Popover, Href]
            .into_iter()
            .any(|prop| has(id, prop))
    };
    let button = |id| {
        plan.node(id).node_type == NodeType::Control as u8
            && word(id, Type).as_deref() == Some("button")
            && standalone(id)
    };
    let visible = |id, check_appearance: bool| {
        let n = plan.node(id);
        n.bindings.iter().map(|b| plan.binding(b)).all(|b| {
            let hides = b.id == StyleId::Display as u16
                || (check_appearance && b.id == StyleId::Appearance as u16);
            b.kind != BindingKind::Style || !hides || all_closed_words(plan, &b, |s| s != "none")
        })
    };
    let handles = |n: &NodesRow, event| n.handlers.iter().any(|h| plan.handler(h).event == event);
    let text_label = |id, label| {
        let child = plan.node(label);
        child.node_type == NodeType::Text as u8 && child.parent == Some(id)
    };
    // Each link uses the menu in its nearest navigation entry. A loop can
    // have no links, or several links sharing one data-dependent menu.
    let route_of = |id: NodesId| {
        let n = plan.node(id);
        exact_core_plan::ancestor_nodes(plan, n.parent, n.arm)
            .into_iter()
            .find(|&id| has(id, NavigationKey))
    };
    let contextual = |id: NodesId| {
        let n = plan.node(id);
        n.node_type == NodeType::Pressable as u8
            && has(id, Href)
            && !has(id, Popovertarget)
            && !has(id, Popover)
            && word(id, AccessibilityRole).as_deref() == Some("link")
            && handles(&n, EventKind::Contextmenu)
    };
    let contexts: Vec<_> = (0..plan.nodes.len())
        .map(|i| NodesId(i as u32))
        .filter(|&id| {
            last_prop(plan, &plan.node(id), ContextPopover)
                .is_some_and(|b| !all_closed_words(plan, &b, str::is_empty))
                && !inactive_site(plan, id)
        })
        .map(|id| (id, route_of(id)))
        .collect();
    let menu = |id| {
        plan.node(id).node_type == NodeType::View as u8
            && has(id, Id)
            && word(id, Popover).as_deref() == Some("auto")
            && word(id, AccessibilityRole).as_deref() == Some("menu")
    };
    let expr =
        |id, prop| last_prop(plan, &plan.node(id), prop).map(|p| plan.read_code_at(p.expr).0);
    // A forwarded binding can retain the outer expression. A reference
    // written inside a repeat reads the same item through extra scopes.
    // In either case, check the evaluated target again at publication.
    let points_to = |id, prop, root| -> Option<bool> {
        let (_, invoker) = node_scope(plan, id)?;
        let (_, owner) = node_scope(plan, root)?;
        if !invoker.ends_with(&owner) {
            return Some(false);
        }
        let distance = (invoker.len() - owner.len()) as u64;
        let from = expr(id, prop)?;
        let to = expr(root, Id)?;
        if from == to {
            return Some(true);
        }
        if from.len() != to.len() {
            return Some(false);
        }
        use exact_plan::bytecode::instructions_of;
        for (a, b) in instructions_of(from).zip(instructions_of(to)) {
            let mut a = a.ok()?;
            let b = b.ok()?;
            if a.op == exact_plan::Opcode::LoadItem {
                a.args[0] = a.args[0].checked_sub(distance)?;
            }
            if a != b {
                return Some(false);
            }
        }
        Some(true)
    };
    // A menu and its header buttons may have separate "if" sites reading
    // the same guard. They must mount on the same branch of the same visit.
    let same_guard = |id: NodesId, root: NodesId| {
        let a = plan.node(id).arm;
        let b = plan.node(root).arm;
        if a == b {
            return true;
        }
        let (Some(a), Some(b)) = (a, b) else {
            return false;
        };
        let left = plan.region(plan.arm(a).region);
        let right = plan.region(plan.arm(b).region);
        left.kind == exact_plan::RegionKind::When
            && right.kind == left.kind
            && left.arm == right.arm
            && a.0 - left.arms.start == b.0 - right.arms.start
            && plan.code_at(left.subject) == plan.code_at(right.subject)
    };
    let names = |id, root| same_guard(id, root) && expr(id, Popovertarget) == expr(root, Id);
    let choice = |id, root| {
        let mut labels = children(id);
        let Some(label) = labels.next() else {
            return false;
        };
        button(id)
            && match word(id, AccessibilityRole).as_deref() {
                Some("menuitemradio") => has(id, AccessibilityChecked),
                Some("button" | "menuitem" | "menuitemcheckbox") => true,
                _ => false,
            }
            && (points_to(id, Popovertarget, root) == Some(true)
                || word(root, Id).is_some_and(|s| word(id, Popovertarget) == Some(s)))
            && word(id, Popovertargetaction).is_some_and(|s| is_popover_hide_action(&s))
            && handles(&plan.node(id), EventKind::Press)
            && text_label(id, label)
            && labels.next().is_none()
    };
    let group_opener = |id| {
        let n = plan.node(id);
        let mut labels = children(id);
        // A pressable has no native button appearance. UIKit supplies its menu row.
        (button(id) || (n.node_type == NodeType::Pressable as u8 && standalone(id)))
            && visible(id, false)
            && word(id, AccessibilityRole).as_deref() == Some("menuitem")
            && n.handlers.iter().next().is_none()
            && !has(id, Popovertargetaction)
            && labels.next().is_some_and(|label| text_label(id, label))
            && labels.all(|label| {
                let hidden = [Opcode::Bool as u8, 1, Opcode::Return as u8];
                plan.node(label).node_type == NodeType::Text as u8
                    && expr(label, AccessibilityElementsHidden).as_deref()
                        == Some(hidden.as_slice())
            })
    };
    let mut context_routes = std::collections::BTreeMap::new();
    for node in (0..plan.nodes.len()).map(|i| NodesId(i as u32)) {
        if menu(node) && children(node).any(menu) {
            *context_routes.entry(route_of(node)).or_insert(0usize) += 1;
        }
    }
    let context_items = |root: NodesId, inner: NodesId| -> Option<Vec<NodesId>> {
        let mut items = vec![root, inner];
        let mut opened = false;
        for parent in [root, inner] {
            let mut count = 0;
            for id in children(parent) {
                if id == inner {
                    continue;
                }
                if !button(id)
                    || !visible(id, true)
                    || !matches!(
                        word(id, AccessibilityRole).as_deref(),
                        Some("button" | "menuitem" | "menuitemcheckbox")
                    )
                {
                    return None;
                }
                let mut labels = children(id);
                let mut label = labels.next()?;
                if plan.node(label).node_type == NodeType::Image as u8 {
                    if plan.node(label).parent != Some(id) {
                        return None;
                    }
                    label = labels.next()?;
                }
                if !text_label(id, label) || labels.next().is_some() {
                    return None;
                }
                let n = plan.node(id);
                if n.handlers.iter().next().is_none() {
                    if opened
                        || parent != root
                        || n.parent != Some(root)
                        || has(id, Popovertargetaction)
                        || word(id, AccessibilityRole).as_deref() != Some("button")
                        || !points_to(id, Popovertarget, inner)?
                    {
                        return None;
                    }
                    opened = true;
                } else if !handles(&n, EventKind::Press)
                    || !word(id, Popovertargetaction).is_some_and(|s| is_popover_hide_action(&s))
                    || !points_to(id, Popovertarget, parent)?
                {
                    return None;
                }
                items.push(id);
                count += 1;
            }
            if count == 0 {
                return None;
            }
        }
        opened.then_some(items)
    };
    // Run the same placement rule as the mounted navigation bar. A button
    // inside a header that cannot be projected has no native anchor.
    struct Header<'a> {
        tree: &'a [Vec<NodesId>],
        read: &'a dyn Fn(NodesId) -> u32,
    }
    impl exact_schema::bars::Tree for Header<'_> {
        type Node = NodesId;
        fn children(&self, n: NodesId) -> Vec<NodesId> {
            self.tree[n.0 as usize].clone()
        }
        fn facts(&self, n: NodesId) -> u32 {
            (self.read)(n)
        }
    }
    let read = |n| {
        use exact_schema::bars::fact::{self, BarAttrs};
        let node = plan.node(n);
        fact::from_attrs(BarAttrs {
            node_type: NodeType::from_wire(node.node_type),
            role: word(n, AccessibilityRole).as_deref(),
            semantic_tag: word(n, SemanticTag).as_deref(),
            control_type: word(n, Type).as_deref(),
            has_popover: has(n, Popover),
            press: handles(&node, EventKind::Press),
            opens: has(n, Popovertarget) || has(n, Commandfor),
            ..Default::default()
        })
    };
    let tree = Header {
        tree: &by_parent,
        read: &read,
    };
    for (at, node) in plan.nodes.iter().enumerate() {
        let root = NodesId(at as u32);
        if !menu(root) || inactive_site(plan, root) {
            continue;
        }
        let (Some(route), Some(id_code)) = (route_of(root), expr(root, Id)) else {
            continue;
        };
        let mut nested = children(root).filter(|&id| menu(id));
        if let Some(inner) = nested.next() {
            let local = contexts
                .iter()
                .filter(|(_, r)| *r == Some(route))
                .map(|&(id, _)| id)
                .collect::<Vec<_>>();
            if nested.next().is_none()
                && plan.node(inner).parent == Some(root)
                && !local.is_empty()
                && local
                    .iter()
                    .all(|&id| contextual(id) && points_to(id, ContextPopover, root) == Some(true))
                && context_routes.get(&Some(route)) == Some(&1)
                && Some(id_code) != expr(inner, Id)
            {
                if let Some(items) = context_items(root, inner) {
                    accepted.extend(local);
                    accepted.extend(items);
                }
            }
            continue;
        }
        if !children(route).any(|id| id == root)
            || last_prop(plan, &node, Id).is_some_and(|b| all_closed_words(plan, &b, str::is_empty))
            || last_prop(plan, &plan.node(route), NavigationBar)
                .is_some_and(|b| !all_closed_words(plan, &b, |s| s != "none"))
            || children(route)
                .filter(|&child| expr(child, Id).as_ref() == Some(&id_code))
                .count()
                != 1
        {
            continue;
        }
        let Some(shape) = exact_schema::bars::header_bar(&tree, route, true) else {
            continue;
        };
        // The header shape above must hold for every mount. A conditional
        // or repeated heading can change which controls have a native slot.
        let mut header_nodes = vec![shape.header];
        let mut fixed = true;
        while let Some(id) = header_nodes.pop() {
            if NodeType::from_wire(plan.node(id).node_type).is_some_and(NodeType::is_metadata) {
                continue;
            }
            // A single optional search field has its own native slot. Showing it
            // does not move the menu button or change the heading.
            let optional_search = shape.search == Some(id)
                && plan.node(id).arm.is_some_and(|arm| {
                    let region = plan.region(plan.arm(arm).region);
                    region.kind == exact_plan::RegionKind::When
                        && region.parent == Some(shape.header)
                        && region.arm == plan.node(route).arm
                });
            let guarded_button = plan.node(id).arm != plan.node(route).arm
                && same_guard(id, root)
                && (has(id, Popovertarget)
                    || plan.node(id).parent.is_some_and(|p| has(p, Popovertarget)));
            if (plan.node(id).arm != plan.node(route).arm && !optional_search && !guarded_button)
                || !visible(id, true)
                || [Type, SemanticTag, AccessibilityRole, Commandfor]
                    .into_iter()
                    .any(|prop| has(id, prop) && word(id, prop).is_none())
            {
                fixed = false;
                break;
            }
            header_nodes.extend(children(id));
        }
        if !fixed
            || contexts.iter().any(|&(id, owner)| {
                (owner == Some(route) || owner.is_none() || !contextual(id))
                    && word(id, ContextPopover)
                        .is_none_or(|target| word(root, Id).is_none_or(|s| s == target))
            })
        {
            continue;
        }
        let mut actions = Vec::new();
        let mut groups = BTreeSet::new();
        if !children(root).all(|id| {
            actions.push(id);
            if choice(id, root) {
                return true;
            }
            if !group_opener(id) || plan.node(id).arm != node.arm {
                return false;
            }
            let mut targets = children(route).filter(|&n| menu(n) && names(id, n));
            let Some(group) = targets.next() else {
                return false;
            };
            if group == root
                || targets.next().is_some()
                || !groups.insert(group)
                || children(group).next().is_none()
            {
                return false;
            }
            actions.push(group);
            children(group).all(|child| {
                actions.push(child);
                choice(child, root)
            })
        }) || actions.is_empty()
        {
            continue;
        }
        let openers = shape
            .leading
            .into_iter()
            .chain(shape.trailing)
            .filter(|&id| {
                button(id)
                    && word(id, AccessibilityRole).as_deref() == Some("button")
                    && names(id, root)
                    && !has(id, Popovertargetaction)
                    && (!has(id, Id)
                        || !plan.bindings.iter().any(|b| {
                            b.kind == BindingKind::Prop
                                && b.id == NavigationBack as u16
                                && !all_closed_words(plan, &b, |name| {
                                    word(id, Id).is_some_and(|s| s != name)
                                })
                        }))
                    && plan.node(id).handlers.iter().next().is_none()
            })
            .collect::<Vec<_>>();
        if !openers.is_empty() {
            accepted.extend(openers);
            accepted.extend(actions);
            accepted.insert(root);
        }
    }
    accepted
}

#[derive(Default)]
pub struct Admission {
    pub menus: BTreeSet<NodesId>,
    pub refused: Vec<NodesId>,
}

impl Admission {
    pub fn message(&self) -> Option<String> {
        (!self.refused.is_empty()).then(|| format!("{MESSAGE}. {GUIDANCE}"))
    }
}

pub fn inspect(plan: &Plan, inactive_site: fn(&Plan, NodesId) -> bool) -> Admission {
    use PropId::*;
    if !plan.bindings.iter().any(|b| {
        b.kind == BindingKind::Prop
            && matches!(
                PropId::from_wire(b.id),
                Some(Popover | Popovertarget | ContextPopover | Command)
            )
    }) {
        return Admission::default();
    }
    let menus = menu_nodes(plan, inactive_site);
    let mut refused = Vec::new();
    let mut alert_popover_targets = None;
    for (idx, node) in plan.nodes.iter().enumerate() {
        let id = NodesId(idx as u32);
        let prop = |p| last_prop(plan, &node, p);
        let unsupported_command = prop(Command).is_some_and(|b| {
            let mut popover = false;
            !exact_core_plan::closed_string_words(plan, &b, |cmd| {
                popover |= is_popover_command(cmd)
            }) || popover
        });
        let context =
            prop(ContextPopover).is_some_and(|b| !all_closed_words(plan, &b, str::is_empty));
        if !unsupported_command && menus.contains(&id) && (!context || prop(Href).is_some()) {
            continue;
        }
        let root = uikit_refuses_popover_root(
            prop(Popover).is_some(),
            prop(AccessibilityRole)
                .is_some_and(|b| all_closed_words(plan, &b, is_alertdialog_role)),
        );
        let target = prop(Popovertarget).is_some_and(|b| {
            let hide = prop(Popovertargetaction)
                .is_some_and(|a| all_closed_words(plan, &a, is_popover_hide_action));
            let targets = alert_popover_targets
                .get_or_insert_with(|| collect_alertdialog_popover_targets(plan));
            let in_scope = node_scope(plan, id).is_some_and(|(root, arms)| {
                all_closed_words(plan, &b, |target| {
                    targets.iter().any(|(name, (owner, scope))| {
                        name == target && *owner == root && arms.ends_with(scope)
                    })
                })
            });
            !uikit_admits_popover_close(prop(Commandfor).is_some(), hide, in_scope)
        });
        if (unsupported_command || root || target || context) && !inactive_site(plan, id) {
            refused.push(id);
        }
    }
    Admission { menus, refused }
}
