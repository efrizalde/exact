//! IDs and native references are proved from the expanded plan.
use super::{binding, literal, Printer};
use crate::{expr::Scope, plan::Plan, resource::quote};
use exact_kernel_style::PropId;
use exact_plan::{Code, NodesId, RegionKind};
use std::collections::BTreeMap;

type MountedView = (
    exact_core_engine::SsrViewId,
    Vec<exact_core_engine::SsrInstanceStep>,
);

#[derive(Default)]
pub(crate) struct MountedIds {
    pub(in crate::projection) names: Vec<String>,
    pub(super) by_site: std::cell::OnceCell<std::collections::BTreeMap<usize, Vec<MountedView>>>,
}

fn parent_arms(
    plan: &Plan,
    parent: Option<exact_plan::NodesId>,
    arm: Option<exact_plan::ArmsId>,
) -> Vec<exact_plan::ArmsId> {
    fn collect(
        plan: &crate::plan::Plan,
        parent: Option<exact_plan::NodesId>,
        arm: Option<exact_plan::ArmsId>,
        out: &mut Vec<exact_plan::ArmsId>,
    ) {
        if let Some(p) = parent {
            let n = plan.node(p);
            collect(plan, n.parent, n.arm, out);
        } else if let Some(a) = arm {
            let r = &plan.regions[plan.arms[a.0 as usize].region.0 as usize];
            collect(plan, r.parent, r.arm, out);
            out.push(a);
        }
    }
    let mut out = vec![];
    collect(plan, parent, arm, &mut out);
    out
}
pub(crate) fn arms(plan: &Plan, site: usize) -> Vec<exact_plan::ArmsId> {
    let n = plan.node(exact_plan::NodesId(site as u32));
    parent_arms(plan, n.parent, n.arm)
}
pub(crate) fn site_scope(
    plan: &Plan,
    parent: Option<exact_plan::NodesId>,
    arm: Option<exact_plan::ArmsId>,
) -> Scope {
    site_scope_cached(plan, parent, arm, &mut [])
}
/// Sites in one analysis pass share a failure classification per match region.
/// Keep the cache local to the pass so script emission still selects its helpers.
pub(crate) fn site_scope_cached(
    plan: &Plan,
    parent: Option<exact_plan::NodesId>,
    arm: Option<exact_plan::ArmsId>,
    failures: &mut [Option<bool>],
) -> Scope {
    arm.or_else(|| parent.and_then(|node| crate::projection::enclosing_arm(plan, node)))
        .map(|a| Scope::with_arm_cache(plan, a, failures))
        .unwrap_or_default()
}
pub(crate) fn repeated_site(plan: &crate::plan::Plan, site: usize) -> bool {
    let n = plan.node(exact_plan::NodesId(site as u32));
    crate::admission::repeated(plan, n.parent, n.arm)
}
pub(crate) fn repeated_id(plan: &Plan, site: usize) -> Option<String> {
    plan.facts
        .dialog_row_ids
        .borrow()
        .get(&site)
        .cloned()
        .or_else(|| {
            repeated_site(plan, site)
                .then(|| literal(plan, site, PropId::Id))
                .flatten()
        })
}

pub(crate) fn instance_id(plan: &crate::plan::Plan, site: usize, name: &str) -> String {
    let depth = arms(plan, site)
        .iter()
        .filter(|a| {
            plan.regions[plan.arms[a.0 as usize].region.0 as usize].kind
                == exact_plan::RegionKind::Each
        })
        .count();
    format!(
        "{}+encodeURIComponent(JSON.stringify($ids.slice(0,{depth})))",
        crate::resource::quote(&format!("{name}@{site}:"))
    )
}
fn route_owner(plan: &crate::plan::Plan, site: usize) -> Option<usize> {
    let n = plan.node(exact_plan::NodesId(site as u32));
    if literal(plan, site, PropId::NavigationKey).is_some() {
        return Some(site);
    }
    let mut parent = n.parent;
    let mut arm = n.arm;
    while parent.is_none() {
        let a = arm?;
        let r = &plan.regions[plan.arms[a.0 as usize].region.0 as usize];
        parent = r.parent;
        arm = r.arm;
    }
    route_owner(plan, parent?.0 as usize)
}
fn id_scope(plan: &crate::plan::Plan, site: usize) -> crate::expr::Scope {
    let n = plan.node(exact_plan::NodesId(site as u32));
    site_scope(plan, n.parent, n.arm)
}
// An injective template of the list key names one possible row. Other data
// expressions cannot prove a unique target and retain the named refusal.
fn keyed_template(plan: &Plan, site: usize, id: PropId) -> Option<(String, String)> {
    let binding = binding(plan, site, id)?;
    let context = arms(plan, site);
    let region = plan.region(plan.arm(*context.last()?).region);
    if region.kind != exact_plan::RegionKind::Each {
        return None;
    }
    let scope = id_scope(plan, site);
    let value = crate::expr::lower(plan, binding.expr, &scope).ok()?;
    let key = crate::expr::lower(plan, region.key, &scope).ok()?;
    let literals: Vec<_> = exact_plan::bytecode::instructions(plan.code(binding.expr))
        .filter_map(|i| i.ok())
        .filter(|i| i.op == exact_plan::Opcode::Str)
        .map(|i| plan.str(exact_plan::StrId(i.args[0] as u32)).to_string())
        .chain(std::iter::once(String::new()))
        .collect();
    for key_value in [&key, &format!("String({key})")] {
        for prefix in &literals {
            for suffix in &literals {
                let mut expected = key_value.to_string();
                if !prefix.is_empty() {
                    expected = format!("({}+{expected})", crate::resource::quote(prefix));
                }
                if !suffix.is_empty() {
                    expected = format!("({expected}+{})", crate::resource::quote(suffix));
                }
                if value == expected {
                    return Some((prefix.clone(), suffix.clone()));
                }
            }
        }
    }
    None
}
fn possible_id(plan: &crate::plan::Plan, site: usize, name: &str) -> bool {
    if literal(plan, site, PropId::Id).as_deref() == Some(name) {
        return true;
    }
    if let Some((prefix, suffix)) = keyed_template(plan, site, PropId::Id) {
        return name
            .strip_prefix(&prefix)
            .and_then(|s| s.strip_suffix(&suffix))
            .is_some();
    }
    let Some(binding) = binding(plan, site, PropId::Id) else {
        return false;
    };
    let mut found = false;
    crate::expr::finite(plan, binding.expr, &id_scope(plan, site), &mut |v| {
        found |= v.text() == name;
        Ok(crate::resource::quote(v.text()))
    })
    .is_ok()
        && found
}
fn existing_target(
    plan: &crate::plan::Plan,
    from: Option<usize>,
    name: &str,
) -> Result<usize, String> {
    let ids = declarations(plan);
    let mut candidates = ids.constants.get(name).cloned().unwrap_or_default();
    candidates.extend(&ids.dynamic);
    candidates.sort_unstable();
    candidates.dedup();
    candidates.retain(|&i| possible_id(plan, i, name));
    let context = from.map(|i| arms(plan, i)).unwrap_or_default();
    let visible: Vec<_> = candidates
        .iter()
        .copied()
        .filter(|&i| {
            let target = arms(plan, i);
            (target.is_empty()
                || keyed_template(plan, i, PropId::Id).is_some()
                || (from.is_some() && context.starts_with(&target)))
                && from.is_none_or(|source| {
                    route_owner(plan, i).is_none()
                        || route_owner(plan, i) == route_owner(plan, source)
                })
        })
        .collect();
    match visible.as_slice() {
        [only] => Ok(*only),
        [] if candidates.iter().any(|&site| conditional(plan, site)) => Err(conditional_target(name)),
        [] => Err(format!("id reference {name:?} from site {from:?} matches target sites {candidates:?}; give exactly one target in the same row or one unconditional target")),
        matches => Err(duplicate(plan, name, matches)),
    }
}

/// A constant expansion, or the literal edges of a text template. An
/// unproved expression may name any ID consistent with those edges.
#[derive(Clone)]
pub(crate) enum IdText {
    Constant(String),
    Edges { prefix: String, suffix: String },
}

impl IdText {
    pub(crate) fn concat(left: Option<Self>, right: Option<Self>) -> Self {
        if let (Some(Self::Constant(left)), Some(Self::Constant(right))) = (&left, &right) {
            return Self::Constant(format!("{left}{right}"));
        }
        let prefix = match left {
            Some(Self::Constant(prefix) | Self::Edges { prefix, .. }) => prefix,
            None => String::new(),
        };
        let suffix = match right {
            Some(Self::Constant(suffix) | Self::Edges { suffix, .. }) => suffix,
            None => String::new(),
        };
        Self::Edges { prefix, suffix }
    }

    fn could_be(&self, name: &str) -> bool {
        match self {
            Self::Constant(value) => value == name,
            Self::Edges { prefix, suffix } => name.starts_with(prefix) && name.ends_with(suffix),
        }
    }
}

#[derive(Default)]
pub(crate) struct Declarations {
    dynamic: Vec<usize>,
    constants: BTreeMap<String, Vec<usize>>,
    open: Vec<(usize, IdText)>,
}

fn declarations<'a>(plan: &'a Plan) -> &'a Declarations {
    plan.facts.id_declarations.get_or_init(|| {
        let proof = plan.unselected();
        let mut declarations = Declarations::default();
        for site in 0..plan.nodes.len() {
            let Some(id) = binding(plan, site, PropId::Id) else {
                continue;
            };
            // Computed IDs and row keys still need the current scope's proof.
            if crate::routes::split::literal_value(plan, id.expr).is_none()
                || repeated_site(plan, site)
            {
                declarations.dynamic.push(site);
            }
            match crate::expr::id_text(&proof, id.expr, &id_scope(&proof, site)) {
                Some(IdText::Constant(text)) => {
                    declarations.constants.entry(text).or_default().push(site);
                }
                proof => declarations.open.push((
                    site,
                    proof.unwrap_or(IdText::Edges {
                        prefix: String::new(),
                        suffix: String::new(),
                    }),
                )),
            }
        }
        declarations
    })
}

// Two unconditional walks of the router's tabs have the same unique names.
// Check the actual IDs against every other declaration, including open templates.
fn tab_panel_reference(plan: &Plan, site: usize) -> bool {
    let tab_row = |site| match arms(plan, site).as_slice() {
        [arm] => crate::route_scroll::router_tabs(plan, plan.arm(*arm).region),
        _ => false,
    };
    if !tab_row(site) || literal(plan, site, PropId::AccessibilityRole).as_deref() != Some("tab") {
        return false;
    }
    let Some(template) = keyed_template(plan, site, PropId::AccessibilityControls) else {
        return false;
    };
    let ids = declarations(plan);
    let Some((target, _)) = ids.open.iter().find(|(target, _)| {
        tab_row(*target)
            && crate::output::is_tabpanel(plan, *target)
            && keyed_template(plan, *target, PropId::Id).as_ref() == Some(&template)
    }) else {
        return false;
    };
    let (prefix, suffix) = template;
    let mut tabs = plan.routes.iter().filter(|route| route.tab).peekable();
    tabs.peek().is_some()
        && tabs.all(|route| {
            let name = format!("{prefix}{}{suffix}", plan.str(route.name));
            !name.bytes().any(|b| b.is_ascii_whitespace())
                && !ids.constants.contains_key(&name)
                && ids
                    .open
                    .iter()
                    .all(|(other, text)| other == target || !text.could_be(&name))
        })
}

fn conditional(plan: &Plan, site: usize) -> bool {
    arms(plan, site)
        .iter()
        .any(|&arm| plan.region(plan.arm(arm).region).kind != RegionKind::Each)
}

fn conditional_target(name: &str) -> String {
    format!("id reference {name:?} target is conditional; place the target outside the conditional")
}

fn duplicate(plan: &Plan, name: &str, sites: &[usize]) -> String {
    if let Some(map) = plan.idref_sources {
        if let Some(origin) = map.node(sites[0]) {
            if sites.iter().all(|&site| map.node(site) == Some(origin)) {
                return repeated_target(name);
            }
        }
    }
    format!("id reference {name:?} constant id is declared more than once at sites {sites:?}; give every target a distinct id")
}

fn repeated_target(name: &str) -> String {
    format!("id reference {name:?} target repeats with the same id in several copies; pass each copy a different constant prefix")
}

fn unique_constant(plan: &Plan, name: &str) -> Result<usize, String> {
    let declarations = declarations(plan);
    let sites = declarations
        .constants
        .get(name)
        .map_or(&[][..], Vec::as_slice);
    let site = match sites {
        [site] => *site,
        [] => {
            return Err(format!(
            "id reference {name:?} has no constant target; declare a target with that constant id"
        ))
        }
        _ => return Err(duplicate(plan, name, sites)),
    };
    if declarations
        .open
        .iter()
        .any(|(_, text)| text.could_be(name))
    {
        return Err(format!("id reference {name:?} non-constant id could take the same value; use a constant id or distinct literal prefix or suffix"));
    }
    Ok(site)
}

fn parent(plan: &Plan, site: usize) -> Option<usize> {
    let node = plan.node(NodesId(site as u32));
    let (mut parent, mut arm) = (node.parent, node.arm);
    while parent.is_none() {
        let region = plan.region(plan.arm(arm?).region);
        parent = region.parent;
        arm = region.arm;
    }
    parent.map(|parent| parent.0 as usize)
}

fn dialog_copy(plan: &Plan, source: usize, target: usize) -> Option<Vec<exact_plan::ArmsId>> {
    let context = arms(plan, target);
    (context == arms(plan, source)).then_some(context)
}

fn native_dialog_command(
    plan: &Plan,
    source: usize,
    target: usize,
    name: &str,
) -> Result<(), String> {
    let context = dialog_copy(plan, source, target).ok_or_else(|| conditional_target(name))?;
    // A routed component can mount inside its visit's guard. Its own
    // declaration and button must be unconditional inside that visit.
    let rows: Vec<_> = context
        .iter()
        .filter_map(|&arm| {
            let region = plan.arm(arm).region;
            (plan.region(region).kind == RegionKind::Each).then_some(region)
        })
        .collect();
    let router_stack = match rows.as_slice() {
        [tabs, entries] => crate::route_scroll::entry_tabs(plan, *entries) == Some(Some(*tabs)),
        [_] | [] | [_, _, _, ..] => false,
    };
    let visit_root = router_stack
        && std::iter::successors(parent(plan, target), |&site| parent(plan, site)).any(|site| {
            arms(plan, site) == context
                && binding(plan, site, PropId::NavigationKey).is_some_and(|key| {
                    !crate::active::access(plan, key.expr, exact_plan::Opcode::LoadItem).is_empty()
                })
        });
    if !visit_root {
        if conditional(plan, target) {
            return Err(conditional_target(name));
        }
        if repeated_site(plan, target) {
            return Err(repeated_target(name));
        }
    }
    let owner =
        std::iter::successors(parent(plan, source), |&site| parent(plan, site)).find(|&site| {
            let node = plan.node(NodesId(site as u32));
            crate::projection::nodes::plan_element(plan, &node)
                .is_ok_and(|(tag, _)| tag == "dialog")
        });
    if owner != Some(target) {
        return Err(format!("id reference {name:?} is outside its dialog copy; put the command button inside the dialog whose id it names"));
    }
    Ok(())
}

fn text_constant(plan: &Plan, site: usize, code: Code) -> Option<String> {
    let proof = plan.unselected();
    match crate::expr::id_text(&proof, code, &id_scope(&proof, site))? {
        IdText::Constant(text) => Some(text),
        IdText::Edges { .. } => None,
    }
}

#[derive(PartialEq, serde::Deserialize)]
pub(crate) struct ComponentCopy {
    component: String,
    chain: Vec<serde_json::Value>,
}

fn component_copies<'a>(plan: &'a Plan<'_>) -> Result<&'a std::rc::Rc<[ComponentCopy]>, String> {
    if let Some(copies) = plan.facts.dialog_copies.get() {
        return Ok(copies);
    }
    #[derive(serde::Deserialize)]
    struct Sites {
        nodes: Vec<ComponentCopy>,
    }
    let map = plan
        .idref_sources
        .ok_or("showModal needs mapped component copies")?;
    let copies: Sites = serde_json::from_str(&map.json(&plan.encode()))
        .map_err(|why| format!("showModal needs mapped component copies: {why}"))?;
    Ok(plan.facts.dialog_copies.get_or_init(|| copies.nodes.into()))
}

pub(crate) fn share_dialog_copies(plan: &Plan, authored: &Plan) -> Result<(), String> {
    if authored.idref_sources.is_some() {
        let copies = component_copies(authored)?;
        plan.facts.dialog_copies.get_or_init(|| copies.clone());
    }
    Ok(())
}

pub(crate) struct DialogTarget {
    pub site: usize,
    pub scoped: bool,
}

pub(crate) fn command_target(
    plan: &Plan,
    source: Option<usize>,
    name: &str,
    tag: &str,
    command: &str,
) -> Result<DialogTarget, String> {
    let subject = format!("browser Command {command} target {name:?}");
    let matches_tag = |site| {
        let node = plan.node(NodesId(site as u32));
        crate::projection::nodes::plan_element(plan, &node).is_ok_and(|(element, _)| element == tag)
    };
    let non_dialog = || format!("{subject} must name a dialog. Give that id to a dialog.");
    let outside = || {
        format!("{subject} is outside the handler's dialog copy. Put the dialog in the component that opens it.")
    };
    let Some(source) =
        source.filter(|_| plan.idref_sources.is_some() || plan.facts.dialog_copies.get().is_some())
    else {
        let target = target_site(plan, None, name)?;
        if !matches_tag(target) {
            return Err(non_dialog());
        }
        if !arms(plan, target).is_empty() {
            return Err(outside());
        }
        return Ok(DialogTarget {
            site: target,
            scoped: false,
        });
    };
    let copies = component_copies(plan)?;
    let sites = declarations(plan)
        .constants
        .get(name)
        .map_or(&[][..], Vec::as_slice);
    let own = |site| {
        copies
            .get(site)
            .is_some_and(|copy| Some(copy) == copies.get(source))
    };
    if let Ok(site) = existing_target(plan, None, name) {
        if own(site) && matches_tag(site) && arms(plan, site).is_empty() {
            if !sites.is_empty() {
                unique_constant(plan, name)?;
            }
            return Ok(DialogTarget {
                site,
                scoped: false,
            });
        }
    }
    let mut dialogs = sites
        .iter()
        .copied()
        .filter(|&site| own(site) && matches_tag(site));
    if let Some(site) = dialogs.next() {
        if dialogs.next().is_some() {
            return Err(format!("{subject} is declared by more than one dialog in this copy. Give each dialog a distinct id."));
        }
        if arms(plan, site).is_empty() {
            // Standalone ids share one DOM namespace, including across component copies.
            target_site(plan, None, name)?;
            return Ok(DialogTarget {
                site,
                scoped: false,
            });
        }
        if dialog_copy(plan, source, site).is_some() {
            if !repeated_site(plan, site) {
                if sites.iter().filter(|&&site| matches_tag(site)).count() > 1 {
                    return Err(format!("{subject} is shared by more than one dialog copy. Give each copy a distinct id."));
                }
                unique_constant(plan, name)?;
            }
            return Ok(DialogTarget { site, scoped: true });
        }
        return Err(outside());
    }
    if sites.iter().any(|&site| matches_tag(site)) {
        return Err(outside());
    }
    if !sites.is_empty() {
        return Err(non_dialog());
    }
    Err(format!(
        "{subject} needs a matching dialog. Declare a dialog with that constant id."
    ))
}

pub(crate) fn target_site(plan: &Plan, from: Option<usize>, name: &str) -> Result<usize, String> {
    let existing = existing_target(plan, from, name);
    if existing.is_ok() || from.is_some() || !declarations(plan).constants.contains_key(name) {
        return existing;
    }
    let site = unique_constant(plan, name)?;
    if conditional(plan, site) {
        return Err(conditional_target(name));
    }
    Ok(site)
}

pub(super) fn reference_target(
    plan: &Plan,
    site: usize,
    id: PropId,
    name: &str,
) -> Result<usize, String> {
    if id == PropId::Commandfor && literal(plan, site, id).is_none() {
        let binding = binding(plan, site, id).ok_or("reference binding is absent")?;
        if text_constant(plan, site, binding.expr).is_some() {
            let target = unique_constant(plan, name)?;
            native_dialog_command(plan, site, target, name)?;
            return Ok(target);
        }
    }
    existing_target(plan, Some(site), name)
}

pub(super) fn alert_id(plan: &Plan, site: usize) -> Result<String, String> {
    if let Some(text) = literal(plan, site, PropId::Id) {
        return Ok(text);
    }
    let Some(id) = binding(plan, site, PropId::Id) else {
        return Ok(format!("_exact_alert_{site}"));
    };
    let name = text_constant(plan, site, id.expr)
        .ok_or("alert title id is not constant; give the title a constant id")?;
    unique_constant(plan, &name)?;
    if repeated_site(plan, site) {
        return Err(repeated_target(&name));
    }
    Ok(name)
}

#[allow(
    clippy::too_many_arguments,
    reason = "Shares the property printer's inputs."
)]
pub(super) fn expression(
    plan: &Plan,
    site: usize,
    id: PropId,
    value: &str,
    name: &str,
    printer: Printer,
    scope: &Scope,
    retained: impl FnOnce() -> Result<String, String>,
) -> Result<String, String> {
    if plan.facts.mounted_refs {
        return Ok(format!("'data-exact-ref-{name}':{value}"));
    }
    let resolve = |text: &str| -> Result<String, String> {
        if printer == Printer::Reference && text.split_ascii_whitespace().count() > 1 {
            return Err(format!("property {} needs one id", id.name()));
        }
        let mut values = Vec::new();
        for name in text.split_ascii_whitespace() {
            let target = reference_target(plan, site, id, name)?;
            values.push(if repeated_id(plan, target).is_some() {
                instance_id(plan, target, name)
            } else {
                quote(name)
            });
        }
        Ok(if values.is_empty() {
            "\"\"".into()
        } else {
            values.join("+' '+")
        })
    };

    let lowered = if let Ok(text) = serde_json::from_str::<String>(value) {
        resolve(&text)?
    } else {
        let binding = binding(plan, site, id).ok_or("reference binding is absent")?;
        if let Some(text) = (id == PropId::Commandfor)
            .then(|| text_constant(plan, site, binding.expr))
            .flatten()
        {
            resolve(&text)?
        } else {
            let reference = crate::expr::lower(plan, binding.expr, scope)?;
            match crate::expr::finite(plan, binding.expr, scope, &mut |v| resolve(v.text())) {
                Ok((value, _)) => value,
                Err(why) if why.starts_with("id reference ") || why.starts_with("property ") => {
                    return Err(why);
                }
                Err(_)
                    if id == PropId::AccessibilityControls && tab_panel_reference(plan, site) =>
                {
                    retained()?
                }
                Err(_) => {
                    let context = arms(plan, site);
                    let matches = declarations(plan)
                        .dynamic
                        .iter()
                        .copied()
                        .filter(|&target| {
                            arms(plan, target) == context
                                && keyed_template(plan, target, PropId::Id).is_some()
                                && super::binding(plan, target, PropId::Id).is_some_and(|b| {
                                    crate::expr::lower(plan, b.expr, scope).as_deref()
                                        == Ok(reference.as_str())
                                })
                        })
                        .count();
                    if matches != 1 {
                        return Err("id reference is not constant; use a literal id or the matching id of a target in the same keyed row".into());
                    }
                    retained()?
                }
            }
        }
    };
    let name = if name.contains('-') {
        format!("'{name}'")
    } else {
        name.into()
    };
    Ok(format!("{name}:{lowered}"))
}
