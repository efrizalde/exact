//! Build-time selection of the optional browser tab focus helper (LLP 1172.011 E6).
use crate::{expr, plan::Plan, projection::props};
use exact_kernel_style::PropId;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default)]
pub(crate) struct Selection {
    pub(crate) enabled: bool,
    pub(crate) authored: BTreeSet<u32>,
}

pub(crate) fn select(plan: &Plan) -> Selection {
    if !plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop && b.id == PropId::AccessibilityRole as u16
    }) {
        return Selection::default();
    }
    let mut lists = BTreeMap::new();
    let mut keys = Vec::new();
    let mut authored = BTreeSet::new();
    let mut guarded = plan.unselected();
    let mut arms = plan.facts.route_arms.clone().unwrap_or_default();
    expr::constant_guards(&guarded, &mut arms, true);
    guarded.facts.route_arms = (!arms.is_empty()).then_some(arms);
    let mut failures = vec![None; guarded.regions.len()];
    for (id, node) in plan.nodes.iter().enumerate() {
        let Some(binding) = props::binding(plan, id, PropId::AccessibilityRole) else {
            continue;
        };
        if !crate::regions::included(&guarded, node.parent, node.arm) {
            continue;
        }
        let mut scope = props::site_scope_cached(&guarded, node.parent, node.arm, &mut failures);
        scope.finite_items = true;
        scope.budget = Some(Default::default());
        let mut roles = BTreeSet::new();
        let _ = expr::finite(&guarded, binding.expr, &scope, &mut |value| {
            if let Some(role) = value.as_str() {
                roles.insert(role.to_owned());
            }
            Ok(String::new())
        });
        let handles_keys = node.handlers.iter().any(|h| {
            crate::active::events::admit(plan.handler(h).event)
                .is_ok_and(|row| matches!(row.dom, "keydown" | "keyup" | "keypress"))
        });
        if roles.contains("tablist") {
            lists.insert(id as u32, roles.len() == 1);
            if handles_keys {
                authored.insert(id as u32);
            }
        }
        if handles_keys && roles.contains("tab") {
            keys.push((node.parent, node.arm));
        }
    }
    for (mut parent, mut arm) in keys {
        loop {
            if let Some(id) = parent {
                if let Some(always_list) = lists.get(&id.0) {
                    authored.insert(id.0);
                    if *always_list {
                        break;
                    }
                }
                let node = plan.node(id);
                (parent, arm) = (node.parent, node.arm);
            } else if let Some(id) = arm {
                let region = plan.region(plan.arm(id).region);
                (parent, arm) = (region.parent, region.arm);
            } else {
                break;
            }
        }
    }
    let enabled = lists.keys().any(|site| !authored.contains(site));
    if !enabled {
        authored.clear();
    }
    Selection { enabled, authored }
}

pub(crate) fn select_arms(plan: &Plan, arms: BTreeMap<u32, usize>) -> Selection {
    let mut selected = plan.unselected();
    selected.facts.route_arms = Some(arms);
    select(&selected)
}

pub(crate) fn applies(
    plan: &Plan,
    runner: &exact_core_engine::DevStyleSnapshot,
) -> Result<Selection, String> {
    Ok(select_arms(plan, crate::regions::selection(plan, runner)))
}

pub(crate) fn emit(html: &mut Vec<u8>, root: Option<&str>, authored: bool) {
    html.extend_from_slice(b"<script>");
    if let Some(root) = root {
        // A script inside a shadow tree has no currentScript. The fragment id
        // names the host in either case, and only the mount listens for keys.
        html.extend_from_slice(b"(()=>{const h=document.getElementById(");
        html.extend_from_slice(crate::resource::quote(root).as_bytes());
        html.extend_from_slice(b");const r=document.currentScript?h:h?.shadowRoot;if(!r||h.hasAttribute('data-exact-tabs'))return;h.setAttribute('data-exact-tabs','');r.");
    } else {
        html.extend_from_slice(b"document.");
    }
    html.extend_from_slice(b"addEventListener(\"keydown\",e=>{");
    if root.is_some() {
        html.extend_from_slice(b"const document=r.getRootNode();");
    }
    for line in include_str!("tab-key-input.js").lines() {
        html.extend_from_slice(line.trim().as_bytes());
    }
    if root.is_some() {
        // Claim the press before focus handlers can send focus back. The
        // document must leave this event alone even if it was not canceled.
        html.extend_from_slice(
            b"if(!r.isConnected||!r.contains(p)||(n.closest('[data-exact-tabs]')??r.host)!==h)return;e.exactTabs=1;",
        );
    }
    if authored {
        html.extend_from_slice(b"if(p.hasAttribute('data-exact-key'))return;");
    }
    for line in include_str!("tab-keys.js").lines() {
        html.extend_from_slice(line.trim().as_bytes());
    }
    html.extend_from_slice(b"});");
    if root.is_some() {
        html.extend_from_slice(b"})();");
    }
    html.extend_from_slice(b"</script>");
}

/// Emits an idempotent tab keyboard handler for lazy sibling route templates.
pub(crate) fn idempotent_inline_install(authored: bool) -> String {
    let mut out =
        String::from("if(!r._exactTabs){r._exactTabs=1;document.addEventListener(\"keydown\",e=>{");
    for line in include_str!("tab-key-input.js").lines() {
        out.push_str(line.trim());
    }
    if authored {
        out.push_str("if(p.hasAttribute('data-exact-key'))return;");
    }
    for line in include_str!("tab-keys.js").lines() {
        out.push_str(line.trim());
    }
    out.push_str("});}");
    out
}

#[cfg(test)]
#[path = "tab_keys_tests.rs"]
mod tests;
