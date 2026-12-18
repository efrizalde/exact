//! Per-instance arm-local and framed-component state lowering for the static web route runtime.
use crate::{census::Census, plan::Plan};
use serde_json::json;

use super::{
    checked_route_hooks, commit_call, enabled, entry_frame, kept, route_frame, select_template,
    wrap_direct_handlers, InstanceSlots,
};

pub(crate) fn instances(
    plan: &Plan,
    authored: &Plan,
    (head, tail): (&mut String, &mut String),
    mut view: String,
    census: &Census,
    startup: bool,
    routed: bool,
    slots: &InstanceSlots<'_>,
) -> Result<String, String> {
    let reached = crate::resource::slots(plan);
    let mut depths = vec![0isize; reached.len()];
    let mut framed_slots = false;
    for (i, id) in reached.iter().enumerate() {
        let mut arm = plan.slots[*id as usize].owner;
        if let Some(depth) = slots.kept_depth(i) {
            depths[i] = depth as isize;
            continue;
        }
        if arm.is_some_and(|owner| {
            plan.component_def_frames
                .iter()
                .any(|df| plan.component_def(df.def).arm == owner)
        }) {
            depths[i] = -1;
            framed_slots = true;
            continue;
        }
        while let Some(a) = arm {
            let region = plan.region(plan.arm(a).region);
            depths[i] += isize::from(region.kind == exact_plan::RegionKind::Each);
            arm = region.arm;
        }
    }
    if !plan.facts.flat_view.get() {
        let mut instrument = Census::default();
        instrument.development = census.development;
        instrument.session_selection = census.session_selection;
        instrument.sites = census.sites.clone();
        for (i, id) in reached.iter().enumerate() {
            if let Some(owner) = plan.slots[*id as usize].owner {
                if plan
                    .component_def_frames
                    .iter()
                    .any(|df| plan.component_def(df.def).arm == owner)
                {
                    continue;
                }
                if !plan
                    .slots
                    .iter()
                    .any(|s| s.owner == Some(owner) && crate::resource::sources::delayed(plan, s))
                {
                    let body =
                        crate::resource::view(plan, None, Some(owner), &mut instrument, true)?;
                    view = code_replace(&view, &body, &format!("(routeLocal({i},k),{body})"));
                }
            }
        }
        if wrap_direct_handlers(plan, census.development) {
            view = view
                .replace(
                    "e=>{e.stopPropagation();",
                    "e=>{e.stopPropagation();turn(()=>{",
                )
                .replace("gates();render()}", "})}");
        }
        if !census.development && plan.mutations.is_empty() {
            for (_i, h) in authored.handlers.iter().enumerate().filter(|(i, h)| {
                h.event == exact_plan::EventKind::Input && plan.facts.route_inputs.contains(i)
            }) {
                let body = crate::resource::expr(plan, plan.action(h.action).body)?;
                view = code_replace(
                    &view,
                    &body,
                    &crate::control_emission::routed_payload(h.args.len, &body),
                );
            }
        }
        for (i, id) in reached.iter().enumerate().rev() {
            if plan.slots[*id as usize].owner.is_none() {
                continue;
            }
            view = code_replace(&view, &format!("s{i}"), &format!("routeLocal({i},k).value"));
            view = code_replace(&view, &format!("write({i},"), &format!("routeWrite({i},k,"));
        }
    }
    if plan.facts.cold_region.is_some() {
        return Ok(view);
    }
    if plan.router.is_some() && !plan.facts.flat_view.get() {
        for (id, node) in plan.nodes.iter().enumerate() {
            if entry_frame(plan, &node) {
                view = route_frame(view, id)?;
            }
        }
    }
    let delayed = plan
        .slots
        .iter()
        .any(|s| s.owner.is_some() && crate::resource::sources::delayed(plan, s));
    let snapshot = slots.snapshot(plan);
    let runtime = kept::instances(plan, census.development, delayed, startup, slots);
    let own = slots.keeps();
    let runtime = if plan.facts.binding_graph.get() {
        crate::bindings::scope_runtime(plan, &runtime, snapshot.then_some(reached.len()))?
    } else {
        runtime
    };
    let runtime = if framed_slots {
        checked_route_hooks(
            runtime,
            &[(
                "JSON.parse(key||'[]').slice(0,routeDepth[slot])",
                "(routeDepth[slot]<0?JSON.parse(key||'[]'):JSON.parse(key||'[]').slice(0,routeDepth[slot]))",
            )],
        )?
    } else {
        runtime
    };
    let runtime = if delayed {
        let runtime = if own {
            checked_route_hooks(
                runtime,
                &[("keptValue(slot,key)", "keptValue(slot,key,init)")],
            )?
        } else {
            runtime
        };
        checked_route_hooks(
            runtime,
            &[
                (
                    "function routeLocal(slot,key){",
                    "function routeLocal(slot,key,init){",
                ),
                ("{value:read()[slot]}", "{value:init?init():read()[slot]}"),
            ],
        )?
    } else {
        runtime
    };
    let route_enabled = enabled(plan);
    let locals = !route_enabled
        || reached
            .iter()
            .any(|&id| plan.slots[id as usize].owner.is_some());
    if snapshot && locals {
        head.push_str(&format!("const routeDepth={};", json!(depths)));
    }
    let runtime = select_template(&runtime, "ordinary-local", !own || slots.ordinary);
    head.push_str(&select_template(&runtime, "route-locals", locals));
    let commit = format!("patch(r,prepared);{}", commit_call(plan, routed));
    if snapshot {
        *tail = kept::wire(std::mem::take(tail), &commit, own)?;
    }
    let scope = if plan.facts.binding_graph.get() {
        *tail = crate::bindings::scope_wire(tail, &commit, snapshot)?;
        "scopeNew()"
    } else {
        "new Set()"
    };
    Ok(format!("{{routeSeen={scope};return {view}}}"))
}

// Specialisation sees JavaScript tokens, never the contents of authored strings.
fn code_replace(source: &str, from: &str, to: &str) -> String {
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut out = String::new();
    let mut at = 0;
    while at < source.len() {
        let rest = &source[at..];
        let c = rest.chars().next().unwrap();
        if ['\'', '"', '`'].contains(&c) {
            let mut escaped = false;
            let mut end = at + c.len_utf8();
            for ch in source[end..].chars() {
                end += ch.len_utf8();
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == c {
                    break;
                }
            }
            out.push_str(&source[at..end]);
            at = end;
            continue;
        }
        let end = at + from.len();
        let boundary = (!from.chars().next().is_some_and(ident)
            || !source[..at].chars().next_back().is_some_and(ident))
            && (!from.chars().next_back().is_some_and(ident)
                || !source
                    .get(end..)
                    .and_then(|s| s.chars().next())
                    .is_some_and(ident));
        if rest.starts_with(from) && boundary {
            out.push_str(to);
            at = end;
        } else {
            out.push(c);
            at += c.len_utf8();
        }
    }
    out
}
