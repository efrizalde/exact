//! Resolve application-owned region declarations against a compiled plan (LLP 1231.000 D18).
use crate::{
    ancestor_nodes, direct,
    vocab::{NodeType, PropId},
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};
use exact_plan::{
    BindingKind, NodesId, Opcode, Plan, RegionKind, RegionsId, ResourcesId, SourcesId, StrId,
    TypeKind,
};

#[derive(Clone, Copy)]
pub struct Declaration<'a> {
    pub anchor: &'a str,
    pub kind: Kind<'a>,
}

#[derive(Clone, Copy)]
pub enum Kind<'a> {
    Screen {
        resource: &'a str,
        source: &'a str,
        url: &'a str,
    },
    Widget,
    RepeatedWidget {
        rows: &'a str,
        key: &'a str,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub node: NodesId,
    pub binding: Binding,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Binding {
    Screen {
        resource: ResourcesId,
        source: SourcesId,
    },
    Widget,
    RepeatedWidget {
        rows: ResourcesId,
        repetition: RegionsId,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Content<'a> {
    Screen { handle: Option<&'a str> },
    Widget { row: Option<&'a str> },
}

/// Match every slot exactly once. Output order is the registry's declaration order.
pub fn resolve(plan: &Plan, declarations: &[Declaration<'_>]) -> Result<Vec<Site>, &'static str> {
    let mut anchors = BTreeMap::new();
    let mut slots = BTreeMap::new();
    for (i, node) in plan.nodes.iter().enumerate() {
        let id = NodesId(i as u32);
        for b in node.bindings.iter().map(|at| plan.binding(at)) {
            if b.kind != BindingKind::Prop {
                continue;
            }
            let prop = PropId::from_wire(b.id);
            if !matches!(prop, Some(PropId::Id | PropId::SemanticTag)) {
                continue;
            }
            let Some(value) = direct(&plan.code_at(b.expr), Opcode::Str) else {
                continue;
            };
            let text = plan.str(StrId(value));
            if prop == Some(PropId::Id) {
                // Remember ambiguous literals even when one occurrence is not a slot.
                anchors
                    .entry(text)
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(id));
            } else if matches!(text, "remote-surface" | "widget-surface")
                && (node.node_type != NodeType::View as u8 || slots.insert(id, text).is_some())
            {
                return Err("invalid region site");
            }
        }
    }
    if slots.len() != declarations.len() {
        return Err("each region needs one declaration");
    }
    let mut sites = Vec::new();
    let mut used = BTreeSet::new();
    let mut screens = BTreeSet::new();
    for decl in declarations {
        let anchor = anchors
            .remove(decl.anchor)
            .flatten()
            .ok_or("expected one literal anchor")?;
        if decl.anchor.is_empty() || enclosing_each(plan, anchor)?.is_some() {
            return Err("expected one non-repeating region anchor");
        }
        let (node, binding) = match decl.kind {
            Kind::Screen {
                resource,
                source,
                url,
            } => {
                let resource = resource_id(plan, resource)?;
                let source = screen_source(plan, resource, source, url)?;
                screens.insert(source);
                (anchor, Binding::Screen { resource, source })
            }
            Kind::Widget => (anchor, Binding::Widget),
            Kind::RepeatedWidget { rows, key } => {
                // A repeated child has no global element id. Its enclosing list does.
                let node = one(slots.keys().copied().filter(|id| {
                    let node = plan.node(*id);
                    ancestor_nodes(plan, node.parent, node.arm).contains(&anchor)
                }))
                .ok_or("expected one widget in the anchored list")?;
                let rows = resource_id(plan, rows)?;
                let repetition = enclosing_each(plan, node)?.ok_or("expected a keyed widget")?;
                check_key(plan, repetition, rows, key)?;
                (node, Binding::RepeatedWidget { rows, repetition })
            }
        };
        let expected = if matches!(binding, Binding::Screen { .. }) {
            "remote-surface"
        } else {
            "widget-surface"
        };
        if slots.get(&node).copied() != Some(expected) || !used.insert(node) {
            return Err("region site does not match its declared profile");
        }
        sites.push(Site { node, binding });
    }
    for fetch in plan.fetches.iter() {
        if plan.fetch_parts(fetch.headers).any(|(_, v)| v == MIME)
            && !screens.contains(&fetch.source)
        {
            return Err("unbound server screen");
        }
    }
    Ok(sites)
}

const MIME: &str = "application/vnd.exact.x3rs+bin";

fn one<T>(mut iter: impl Iterator<Item = T>) -> Option<T> {
    let found = iter.next()?;
    iter.next().is_none().then_some(found)
}

fn resource_id(plan: &Plan, name: &str) -> Result<ResourcesId, &'static str> {
    one(plan
        .resources
        .iter()
        .enumerate()
        .filter(|(_, r)| plan.str(r.name) == name)
        .map(|(i, _)| ResourcesId(i as u32)))
    .ok_or("expected a unique region resource")
}

fn screen_source(
    plan: &Plan,
    resource: ResourcesId,
    name: &str,
    url: &str,
) -> Result<SourcesId, &'static str> {
    if plan.str(plan.resource(resource).source) != name {
        return Err("region resource uses a different source");
    }
    let fetch = one(plan
        .fetches
        .iter()
        .filter(|f| plan.str(plan.source(f.source).name) == name))
    .ok_or("expected a single declared screen fetch")?;
    let accept = one(plan.fetch_parts(fetch.headers));
    if plan.str(fetch.method) != "GET"
        || plan.str(fetch.url) != url
        || !plan.str(fetch.body).is_empty()
        || !matches!(accept, Some((k, MIME)) if k.eq_ignore_ascii_case("accept"))
    {
        return Err("screen request differs from the linked registry");
    }
    Ok(fetch.source)
}

fn enclosing_each(plan: &Plan, start: NodesId) -> Result<Option<RegionsId>, &'static str> {
    let mut node = Some(start);
    let mut arm = None;
    let mut found = None;
    for _ in 0..=plan.nodes.len().saturating_add(plan.regions.len()) {
        if let Some(id) = node {
            let row = plan.node(id);
            node = row.parent;
            arm = row.arm;
        } else if let Some(id) = arm {
            let region = plan.arm(id).region;
            let row = plan.region(region);
            if row.kind == RegionKind::Each && found.replace(region).is_some() {
                return Err("nested region keys require a composite identity");
            }
            node = row.parent;
            arm = row.arm;
        } else {
            return Ok(found);
        }
    }
    Err("invalid region ancestry")
}

fn check_key(
    plan: &Plan,
    repetition: RegionsId,
    rows: ResourcesId,
    key: &str,
) -> Result<(), &'static str> {
    let row = plan.region(repetition);
    let invalid = "widget needs the declared list and its direct string key";
    if direct(&plan.code_at(row.subject), Opcode::LoadResource) != Some(rows.0) {
        return Err(invalid);
    }
    let ty = &plan.types[plan.resource(rows).ty.0 as usize];
    let elem = &plan.types[ty.elem.ok_or(invalid)?.0 as usize];
    let (i, field) = one(elem
        .fields
        .iter()
        .enumerate()
        .map(|(i, id)| (i, plan.field(id)))
        .filter(|(_, f)| plan.str(f.name) == key))
    .ok_or(invalid)?;
    let [lo, hi] = u16::try_from(i).map_err(|_| invalid)?.to_le_bytes();
    if ty.kind != TypeKind::List
        || elem.kind != TypeKind::Record
        || plan.types[field.ty.0 as usize].kind != TypeKind::String
        || plan.code_at(row.key)
            != [
                Opcode::LoadItem as u8,
                0,
                0,
                Opcode::Field as u8,
                lo,
                hi,
                Opcode::Return as u8,
            ]
    {
        return Err(invalid);
    }
    Ok(())
}

/// Identify a live slot in the registry that was resolved for this plan.
pub fn mounted<'a, const DATA: bool, const SELECT: u32>(
    session: &'a crate::Session<DATA, SELECT>,
    slot: exact_core::SlotId,
    sites: &[Site],
) -> Option<(usize, Content<'a>)> {
    let declaration = session.node_site(slot)?;
    let index = sites.iter().position(|s| s.node == declaration)?;
    let content = match sites[index].binding {
        Binding::RepeatedWidget { .. } => {
            // Stateless rows have an address even when there is no handler context.
            let row = session.core().repeated_row(slot)?;
            let exact_core::keyed::Scalar::Utf8(address) = row.key(0)? else {
                return None;
            };
            let mut keys = exact_core_regions::template::occurrences(address)
                .filter(|key| !key.bytes().all(|b| b.is_ascii_digit()));
            let key = keys.next()?.strip_prefix("s:")?;
            if keys.next().is_some() {
                return None;
            }
            Content::Widget { row: Some(key) }
        }
        Binding::Widget => Content::Widget { row: None },
        Binding::Screen { resource, .. } => {
            let index = resource.0 as usize;
            let handle = session
                .resource_value(index)
                .and_then(exact_plan::Value::as_str)
                .filter(|s| !s.is_empty() && session.is_resource_current(index));
            Content::Screen { handle }
        }
    };
    Some((index, content))
}
