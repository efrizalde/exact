//! A scalar region has no structural dependency on a write it can make.
use super::*;
use exact_kernel_style::PropId;
use exact_plan::{BindingKind, EventKind, NodesId, SlotsId};

fn reads_frame(op: &exact_plan::bytecode::Instruction) -> bool {
    matches!(
        op.op,
        Opcode::LoadItem | Opcode::LoadIndex | Opcode::LoadBound | Opcode::LoadParam
    )
}

pub(super) fn script(
    plan: &Plan,
    runner: &DevStyleSnapshot,
    has_timers: bool,
    emitted: Option<&BTreeMap<NodesId, bool>>,
    literal_build: bool,
    presses: bool,
) -> Result<Option<String>, String> {
    if has_timers {
        return Ok(None);
    }
    let mut handlers = vec![];
    let mut written = BTreeSet::new();
    let visible = runner.visible_views(|_, _| false);
    let unique = |site| emitted.is_none_or(|sites| sites.get(&site) == Some(&true));
    for &view in &visible {
        let site = runner.view_site(view).ok_or("region site")?;
        let node = plan.node(site);
        if projection::nodes::unread_control(plan, site.0 as usize, &node) {
            return Ok(None);
        }
        for id in node.handlers.iter() {
            let h = plan.handler(id);
            if h.event == EventKind::Navigate
                || crate::snapshot::navigation(
                    plan,
                    site,
                    runner
                        .view_node(view)
                        .unwrap()
                        .props
                        .str(PropId::Href)
                        .is_some(),
                )
            {
                continue;
            }
            if h.event != EventKind::Press || h.args.len != 0 || !unique(site) {
                return Ok(None);
            }
            let action = plan.action(h.action);
            if crate::active::walk(plan, vec![action.body])
                .iter()
                .any(|op| op.op == Opcode::Command || reads_frame(op))
            {
                return Ok(None);
            }
            written.extend(active::access(plan, action.body, Opcode::StoreSlot));
            handlers.push((site, action));
        }
    }
    let reads_url = visible.iter().any(|&view| {
        let site = runner.view_site(view).unwrap();
        plan.node(site)
            .bindings
            .iter()
            .any(|id| crate::url_inputs::reads(plan, plan.binding(id).expr, false).is_some())
    }) || plan
        .regions
        .iter()
        .filter(|r| included(plan, r.parent, r.arm))
        .any(|r| {
            [r.subject, r.key]
                .into_iter()
                .any(|code| crate::url_inputs::reads(plan, code, false).is_some())
        });
    if handlers.is_empty() {
        if reads_url && plan.query_params.is_empty() {
            return Ok(None);
        }
        return Ok(native_navigation(plan, runner)?.then(String::new));
    }
    if plan.derives.iter().any(|derive| {
        derive.owner.is_none()
            && !derive.unsettled
            && !active::access(plan, derive.body, Opcode::LoadSlot).is_disjoint(&written)
            && crate::derive::scalar_may_refuse(
                plan,
                derive.body,
                handlers.iter().map(|(_, action)| action.body),
            )
    }) {
        return Ok(None);
    }
    // Only a structural dependency on a local write needs the DOM transaction.
    for r in plan
        .regions
        .iter()
        .filter(|r| included(plan, r.parent, r.arm))
    {
        if [r.subject, r.key].into_iter().any(|code| {
            !active::access(plan, code, Opcode::LoadSlot).is_disjoint(&written)
                || crate::url_inputs::reads(plan, code, false).is_some()
        }) {
            return Ok(None);
        }
    }
    let mut bindings = vec![];
    let mut reached = written.clone();
    for (_, action) in &handlers {
        reached.extend(active::access(plan, action.body, Opcode::LoadSlot));
    }
    for &view in &visible {
        let site = runner.view_site(view).unwrap();
        for id in plan.node(site).bindings.iter() {
            let b = plan.binding(id);
            let reads = active::access(plan, b.expr, Opcode::LoadSlot);
            if reads.is_disjoint(&written) {
                continue;
            }
            // The scalar script has no live frame for this binding.
            if b.kind != BindingKind::Prop
                || b.id != PropId::Text as u16
                || !unique(site)
                || active::walk(plan, vec![b.expr]).iter().any(reads_frame)
            {
                return Ok(None);
            }
            reached.extend(reads);
            bindings.push((site, b.expr));
        }
    }
    if plan
        .router
        .is_some_and(|router| reached.contains(&router.0))
    {
        return Ok(None);
    }
    let mut scope = crate::expr::Scope::default();
    scope.turns = literal_build;
    scope.ordered = literal_build;
    let mut js = String::new();
    let mut urls = Vec::new();
    for view in visible {
        let site = runner.view_site(view).unwrap();
        for id in plan.node(site).bindings.iter() {
            let binding = plan.binding(id);
            if crate::url_inputs::reads(plan, binding.expr, false).is_none() {
                continue;
            }
            if binding.kind != BindingKind::Prop || binding.id != PropId::Href as u16 {
                return Ok(None);
            }
            let ops = active::walk(plan, vec![binding.expr]);
            if !unique(site)
                || super::uses_router_value(plan, &ops)
                || ops.iter().any(|op| {
                    reads_frame(op)
                        || op.op == Opcode::LoadSlot
                            && Some(SlotsId(op.args[0] as u32)) != plan.router
                })
            {
                return Ok(None);
            }
            let Ok(value) = crate::expr::lower(plan, binding.expr, &scope) else {
                return Ok(None);
            };
            if crate::routes::fragment_link(plan, binding.expr) {
                plan.facts.fragment_href.set(true);
            }
            urls.push((site, value));
        }
    }
    let encodes = (literal_build || !urls.is_empty()) && crate::routes::prelude_encodes(plan);
    if literal_build {
        js.push_str(&super::literal::opening(plan));
    }
    if !urls.is_empty() {
        if literal_build {
            js.push_str("const d=coldAddress,routeTop=()=>[0,d.row.name,d.url,'',paramNames.map(n=>d.params[n]||''),''];");
        } else {
            js.push_str(&crate::routes::prelude(plan, true, false));
            js.push_str("let d;try{d=routeURL(location.pathname+location.search,true);}catch(refusal){r.textContent=JSON.stringify(refusal);return;}const routeTop=()=>[0,d.row.name,d.url,'',paramNames.map(n=>d.params[n]||''),''];");
        }
        js.push_str(&crate::routes::href_helper(plan)?);
        for (site, value) in urls {
            js.push_str(&format!(
                "r.querySelector('[data-k=\"n{}\"]').setAttribute('href',routeHref({value}));",
                site.0
            ));
        }
    }

    let mut locals = vec![];
    for id in reached {
        let i = resource::slots(plan)
            .binary_search(&id)
            .map_err(|_| "region slot")?;
        let init = resource::sources::initial(plan, id, &mut Census::default());
        js.push_str(&format!(
            "let s{i}={init};Object.defineProperty(regionState.slots,{i},{{get:()=>s{i}}});"
        ));
        locals.push((i, id));
    }
    for (site, _) in &bindings {
        js.push_str(&format!(
            "const n{}=r.querySelector('[data-k=\"n{}\"]');",
            site.0, site.0
        ));
    }
    if let [(i, _)] = locals.as_slice() {
        if scope.turns || resource::transactional(plan) {
            js.push_str(&format!(
                "let nextSlot;const write=(_,v)=>{{nextSlot=v;}};function turn(body){{const saved=s{i};nextSlot=saved;try{{body();if(nextSlot!==saved){{s{i}=nextSlot;render();}}return 'Accepted';}}catch(error){{s{i}=saved;turn.error=error;return 'CommitRefused';}}}}"
            ));
        } else {
            js.push_str(&format!(
                "function turn(body){{const saved=s{i};try{{body();if(s{i}!==saved)render();return 'Accepted';}}catch(error){{s{i}=saved;turn.error=error;return 'CommitRefused';}}}}"
            ));
        }
    } else {
        let values = locals
            .iter()
            .map(|(i, _)| format!("s{i}"))
            .collect::<Vec<_>>()
            .join(",");
        js.push_str(&format!(
            "const read=()=>[{values}],restore=v=>{{[{values}]=v}};"
        ));
        js.push_str("let edits=[];const write=(i,v)=>edits.push([i,v]);function turn(body){const saved=read();edits=[];try{body();for(const [i,v]of edits){switch(i){");
        for (i, _) in &locals {
            js.push_str(&format!("case {i}:s{i}=v;break;"));
        }
        js.push_str("}}if(read().some((v,i)=>v!==saved[i]))render();return 'Accepted';}catch(error){restore(saved);turn.error=error;return 'CommitRefused';}}");
    }
    js.push_str("function render(){");
    for (index, (site, code)) in bindings.iter().enumerate() {
        let value = crate::expr::lower(plan, *code, &scope)
            .map_err(|why| format!("Cannot lower the text binding on node {} ({why})", site.0))?;
        js.push_str(&format!("const v{index}=String({value});"));
    }
    for (index, (site, _)) in bindings.iter().enumerate() {
        js.push_str(&format!("if(!n{}.firstChild)n{}.append(document.createTextNode(''));if(n{}.firstChild.data!==v{index})n{}.firstChild.data=v{index};",site.0,site.0,site.0,site.0));
    }
    js.push('}');
    for (site, action) in handlers {
        let body = crate::expr::lower(plan, action.body, &scope)
            .map_err(|why| format!("Cannot lower action {} ({why})", plan.str(action.name)))?;
        if presses {
            js.push_str(&format!("{{const n=r.querySelector('[data-k=\"n{}\"]');acts.set(n,n.onclick=e=>{{e.stopPropagation();turn(()=>{{{body}}});}});}}",site.0));
            continue;
        }
        js.push_str(&format!("r.querySelector('[data-k=\"n{}\"]').onclick=e=>{{e.stopPropagation();turn(()=>{{{body}}});}};",site.0));
    }
    let finite = crate::expr::finite_helper(plan);
    let helpers = plan.facts.expr_helpers.get().definitions(false, false)?;
    let encoder = crate::routes::encoder(plan, encodes);
    let maximum =
        crate::list_maximum::runtime(plan, false, crate::list_maximum::Carrier::ScalarRegion);
    Ok(Some(format!("{finite}{helpers}{encoder}{maximum}{js}")))
}

fn native_navigation(plan: &Plan, runner: &DevStyleSnapshot) -> Result<bool, String> {
    for handler in plan
        .handlers
        .iter()
        .filter(|h| h.event == EventKind::Navigate)
    {
        let ops = exact_plan::bytecode::instructions(plan.code(plan.action(handler.action).body))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("{e:?}"))?;
        if ops.iter().any(|op| super::writes_router(plan, op))
            && !super::forwards_link(plan, handler)
        {
            return Ok(false);
        }
        for (index, op) in ops.iter().enumerate().filter(|(_, i)| {
            i.op == Opcode::StoreSlot && Some(exact_plan::SlotsId(i.args[0] as u32)) != plan.router
        }) {
            let Some(previous) = index.checked_sub(1).map(|i| ops[i]) else {
                return Ok(false);
            };
            let value = match previous.op {
                Opcode::Number => Value::Number(previous.number),
                Opcode::Bool => Value::Bool(previous.args[0] != 0),
                Opcode::Str => Value::str(plan.str(exact_plan::StrId(previous.args[0] as u32))),
                _ => return Ok(false),
            };
            if evaluate(plan, runner, plan.slots[op.args[0] as usize].init)? != value {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
#[path = "scalar_region_tests.rs"]
mod tests;
