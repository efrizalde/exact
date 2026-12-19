//! Build-time selection of the optional browser role keys (LLP 1172.011 E6).
use crate::{expr, plan::Plan, projection::props};
use exact_kernel_style::{NodeType, PropId, RoleAxis, ROLE_KEYS};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default)]
pub(crate) struct Selection {
    pub(crate) script: Option<Script>,
    pub(crate) authored: BTreeSet<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Script {
    Tabs,
    Guarded,
    Roving,
}

pub(crate) fn select(plan: &Plan) -> Selection {
    if !plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop && b.id == PropId::AccessibilityRole as u16
    }) {
        return Selection::default();
    }
    let mut lists = BTreeMap::new();
    let mut members = Vec::new();
    let mut authored = BTreeSet::new();
    let mut guarded = plan.unselected();
    let mut arms = plan.facts.route_arms.clone().unwrap_or_default();
    expr::constant_guards(&guarded, &mut arms, true);
    guarded.facts.route_arms = (!arms.is_empty()).then_some(arms);
    let mut failures = vec![None; guarded.regions.len()];
    for (id, node) in plan.nodes.iter().enumerate() {
        let role = props::binding(plan, id, PropId::AccessibilityRole);
        let button = node.node_type == NodeType::Control as u8
            || node.node_type == NodeType::Pressable as u8;
        if (role.is_none() && !button) || !crate::regions::included(&guarded, node.parent, node.arm)
        {
            continue;
        }
        let mut roles = BTreeSet::new();
        if let Some(binding) = role {
            let mut scope =
                props::site_scope_cached(&guarded, node.parent, node.arm, &mut failures);
            scope.finite_items = true;
            scope.budget = Some(Default::default());
            let _ = expr::finite(&guarded, binding.expr, &scope, &mut |value| {
                if let Some(role) = value.as_str() {
                    roles.insert(role.to_owned());
                }
                Ok(String::new())
            });
        }
        let handles_keys = node.handlers.iter().any(|h| {
            crate::active::events::admit(plan.handler(h).event)
                .is_ok_and(|row| matches!(row.dom, "keydown" | "keyup" | "keypress"))
        });
        if roles
            .iter()
            .any(|r| r == "toolbar" || ROLE_KEYS.iter().any(|k| k.role == r))
        {
            if handles_keys && !roles.contains("toolbar") {
                authored.insert(id as u32);
            }
            lists.insert(id as u32, roles);
        } else if button {
            members.push((id, roles, handles_keys));
        }
    }
    let mut roving = BTreeSet::new();
    // A single fixed menu item has no arrow destination.
    let mut seen_menus = BTreeSet::new();
    for (id, roles, handles_keys) in members {
        let has = |prop| props::binding(plan, id, prop).is_some();
        let indexed = has(PropId::TabIndex);
        let mut changing = indexed || has(PropId::Disabled) || has(PropId::AccessibilityDisabled);
        let mut node = plan.node(exact_plan::NodesId(id as u32));
        while let Some(parent) = crate::mode::parent(plan, &node) {
            let child = node;
            node = plan.node(parent);
            changing |= child.arm != node.arm;
            let Some(groups) = lists.get(&parent.0) else {
                continue;
            };
            let tab = groups.contains("tablist") && roles.contains("tab");
            let radio = groups.contains("radiogroup") && roles.contains("radio");
            let menu = groups.contains("menu");
            if handles_keys && (tab || radio || menu) {
                authored.insert(parent.0);
            }
            if tab && changing
                || radio
                || groups.contains("toolbar") && indexed
                || menu && (changing || !seen_menus.insert(parent.0))
            {
                roving.insert(parent.0);
            }
            if groups.len() == 1 {
                break;
            }
        }
    }
    let mut script = None;
    for (id, groups) in lists {
        if authored.contains(&id) {
            continue;
        }
        if roving.contains(&id) {
            script = Some(Script::Roving);
            break;
        }
        if groups.contains("tablist") {
            script = Some(if authored.is_empty() {
                Script::Tabs
            } else {
                Script::Guarded
            });
        }
    }
    if script.is_none() {
        authored.clear();
    }
    Selection { script, authored }
}

pub(crate) fn select_arms(plan: &Plan, arms: BTreeMap<u32, usize>) -> Selection {
    let mut selected = plan.unselected();
    selected.facts.route_arms = Some(arms);
    select(&selected)
}

pub(crate) fn emit(html: &mut Vec<u8>, root: Option<&str>, script: Script) {
    html.extend_from_slice(b"<script>");
    if let Some(root) = root {
        // A script inside a shadow tree has no currentScript.
        html.extend_from_slice(b"(()=>{const h=document.getElementById(");
        html.extend_from_slice(crate::resource::quote(root).as_bytes());
        html.extend_from_slice(b");const r=document.currentScript?h:h?.shadowRoot;if(!r||h.hasAttribute('data-exact-tabs'))return;h.setAttribute('data-exact-tabs','');");
    }
    html.extend_from_slice(install(script, root.is_some()).as_bytes());
    if root.is_some() {
        html.extend_from_slice(b"})();");
    }
    html.extend_from_slice(b"</script>");
}

// The web projects only focusable button and link members. Plain toolbars
// keep authored keys. An explicit index identifies their roving buttons.
fn rules() -> String {
    let mut rules = serde_json::json!({"toolbar": {"selector": "[tabindex]"}});
    for row in ROLE_KEYS {
        let mut selectors = row.member_tags.join(",");
        if selectors.is_empty() {
            selectors = row
                .member_roles
                .iter()
                .map(|r| format!("[role={r}]"))
                .collect::<Vec<_>>()
                .join(",");
        }
        let axis = match row.axis {
            RoleAxis::Both => "both",
            RoleAxis::Horizontal => "horizontal",
            RoleAxis::Vertical => "vertical",
        };
        rules[row.role] = serde_json::json!({
            "selector": selectors, "direct": !row.descendants, "axis": axis,
            "orient": row.orientation, "press": row.press,
        });
    }
    rules.to_string()
}

fn install(script: Script, fragment: bool) -> String {
    let root = if fragment { "r" } else { "document" };
    let roving = script == Script::Roving;
    let mut out = String::new();
    if roving {
        out = format!("(()=>{{const root={root},rules={};", rules());
        out.extend(include_str!("tab-recovery.js").lines().map(str::trim));
    }
    let mut keys = include_str!("tab-keys.js").to_owned();
    for (part, selected) in [
        ("fragment", fragment),
        ("guarded", script != Script::Tabs),
        ("roving", roving),
    ] {
        keys = crate::routes::select_template(&keys, part, selected);
    }
    out.extend(keys.lines().map(str::trim));
    if roving {
        out.push_str("})();");
    }
    out
}

pub(crate) fn idempotent_inline_install(script: Script) -> String {
    format!(
        "if(!r._exactTabs){{r._exactTabs=1;{}}}",
        install(script, false)
    )
}

#[cfg(test)]
#[path = "tab_keys_tests.rs"]
mod tests;
