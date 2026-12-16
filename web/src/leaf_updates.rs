//! Scalar leaves update through the same prepared rows and DOM patcher.
use crate::{active, plan::Plan, projection::props};
use exact_kernel_style::PropId;
use exact_plan::{BindingKind, NodesId, Opcode, TypeKind};
use std::collections::BTreeSet;

// Only link the incremental text writer if a text binding reads a slot
// behind an editable textarea, including through a derive.
pub(crate) fn text_preview(plan: &Plan) -> bool {
    use crate::projection::nodes;
    let visible = |n: &exact_plan::NodesRow| crate::regions::included(plan, n.parent, n.arm);
    let drafts = plan
        .view_nodes()
        .filter(|(_, n)| visible(n) && nodes::textarea(plan, n) && nodes::reads_control(plan, n))
        .filter_map(|(site, _)| props::binding(plan, site, PropId::Value))
        .flat_map(|b| crate::derive::dependencies(plan, b.expr))
        .collect::<BTreeSet<_>>();
    !drafts.is_empty()
        && plan
            .view_nodes()
            .filter(|(_, n)| visible(n))
            .filter_map(|(site, _)| props::binding(plan, site, PropId::Text))
            .any(|b| !crate::derive::dependencies(plan, b.expr).is_disjoint(&drafts))
}

// A flat leaf can retain the value in its row alone when both caches
// have exactly the same inputs. A narrower projection keeps its own entry.
pub(crate) fn row_covers_value(
    plan: &Plan,
    scope: &crate::expr::Scope,
    site: NodesId,
    binding: &exact_plan::BindingsRow,
) -> Result<bool, String> {
    if !scope.flat
        || scope.direct_rows
        || plan.facts.development
        || !plan.facts.binding_graph.get()
        || binding.kind != BindingKind::Prop
        || !matches!(
            PropId::from_wire(binding.id),
            Some(PropId::Text | PropId::Value)
        )
        || !plan.resources.is_empty()
        || !slots(plan).is_empty()
        || crate::mode::retained(plan)
        || plan.node(site).arm.is_some()
        || !matches!(plan.children(Some(site), None), ([], []))
    {
        return Ok(false);
    }
    let value = crate::derive::inputs(plan, binding.expr, scope)?;
    let row = crate::bindings::node_inputs(plan, site).collect();
    Ok(!value.is_empty() && value == crate::bindings::inputs(plan, row, scope)?)
}

pub(crate) fn flat_controls(plan: &Plan) -> bool {
    plan.router.is_none()
        && plan.fetches.is_empty()
        && plan.resources.is_empty()
        && plan.mutations.is_empty()
        && plan.derives.is_empty()
        && plan.timers.is_empty()
        && plan.slots.iter().all(|s| s.owner.is_none())
        && !plan
            .regions
            .iter()
            .any(|r| r.kind == exact_plan::RegionKind::Each)
        && crate::projection::nodes::controlled(plan)
        && plan.nodes.iter().enumerate().any(|(site, node)| {
            node.node_type == exact_kernel_style::NodeType::Control as u8
                && !crate::projection::nodes::needs_control(plan, site, &node)
        })
}
pub(crate) fn slots<'a>(plan: &'a Plan) -> &'a BTreeSet<u32> {
    plan.facts.leaf_slots.get_or_init(|| {
        let flat = flat_controls(plan);
        let mut eligible = active::writable(plan)
            .iter()
            .copied()
            .filter(|id| {
                let slot = &plan.slots[*id as usize];
                slot.owner.is_none()
                    && (plan.type_(slot.ty).kind == TypeKind::String
                        || flat
                            && matches!(
                                plan.type_(slot.ty).kind,
                                TypeKind::Bool | TypeKind::Number
                            ))
            })
            .collect::<BTreeSet<_>>();
        let mut observed = BTreeSet::new();
        let mut exclude = |reads: BTreeSet<u32>| {
            for id in reads {
                eligible.remove(&id);
            }
        };
        for (id, node) in plan.nodes.iter().enumerate() {
            // List styling copies each immediate row before the DOM attaches it.
            let copied = flat
                && node.parent.is_some_and(|parent| {
                    props::has_prop(plan, parent.0 as usize, PropId::Virtualized)
                });
            let leaf = matches!(plan.children(Some(NodesId(id as u32)), node.arm), ([], []));
            let mut arm = node.arm;
            let mut repeated = false;
            while let Some(current) = arm {
                let region = plan.region(plan.arm(current).region);
                repeated |= region.kind == exact_plan::RegionKind::Each;
                arm = region.arm;
                let mut parent = region.parent;
                while let Some(id) = parent {
                    let node = plan.node(id);
                    parent = node.parent;
                    arm = node.arm;
                }
            }
            for binding in node.bindings.iter().map(|id| plan.binding(id)) {
                let reads = active::access(plan, binding.expr, Opcode::LoadSlot);
                if repeated {
                    observed.extend(reads.iter().copied());
                } else if flat {
                    observed.extend(reads.iter().copied().filter(|id| {
                        matches!(
                            plan.type_(plan.slots[*id as usize].ty).kind,
                            TypeKind::Bool | TypeKind::Number
                        )
                    }));
                }
                let body = exact_plan::bytecode::instructions(plan.code(binding.expr))
                    .map(Result::unwrap)
                    .filter(|i| i.op != Opcode::Return)
                    .collect::<Vec<_>>();
                let direct = body.first().is_some_and(|i| i.op == Opcode::LoadSlot)
                    && (body.len() == 1
                        || flat
                            && body.len() == 2
                            && body[1].op == Opcode::Call
                            && body[1].args[0] == exact_plan::Stdlib::ToString as u64);
                let plain = binding.kind == BindingKind::Prop
                    && match PropId::from_wire(binding.id) {
                        Some(PropId::Text | PropId::Value) => true,
                        Some(PropId::Checked | PropId::AccessibilityChecked) => flat,
                        _ => false,
                    };
                if copied || !leaf || !direct || !plain {
                    exclude(reads);
                }
            }
            for argument in crate::drawing::codes(plan, &node) {
                exclude(active::access(plan, argument, Opcode::LoadSlot));
            }
        }
        for region in &plan.regions {
            exclude(active::access(plan, region.subject, Opcode::LoadSlot));
            exclude(active::access(plan, region.key, Opcode::LoadSlot));
        }
        eligible.retain(|id| observed.contains(id));
        eligible
    })
}
pub(crate) fn enabled(plan: &Plan) -> bool {
    !crate::viewport_list::enabled(plan) && crate::bindings::scoped(plan) && !slots(plan).is_empty()
}
pub(crate) fn indices(plan: &Plan, codes: &[exact_plan::Code]) -> Vec<usize> {
    if !enabled(plan) {
        return vec![];
    }
    let read = codes
        .iter()
        .flat_map(|code| active::access(plan, *code, Opcode::LoadSlot))
        .collect::<BTreeSet<_>>();
    slots(plan)
        .intersection(&read)
        .map(|id| {
            crate::resource::slots(plan)
                .binary_search(id)
                .expect("a read scalar is reached")
        })
        .collect()
}
const HOOKS: &[(&str,&str)] = &[
    ("bindingCache.set(identity,{inputs,value,scope:captured.scope});", "bindingCache.set(identity,{inputs,value,scope:captured.scope});leafLinks('b|'+identity,value);"),
    ("function commitView(){patch(r,prepared);", "function commitView(){leafCommit();patch(r,prepared);"),
    ("node._row=row;", "node._row=row;leafAttach(node,row);"),
    ("function cacheRefuse(){", "function cacheRefuse(){leafClear();"),
];
pub(crate) fn turn(plan: &Plan, source: String) -> Result<String, String> {
    if !enabled(plan) {
        return Ok(source);
    }
    crate::active::events::replace_once(
        &source,
        "/*turn.validate*/prepared=view();",
        "/*turn.validate*/prepared=leafPrepare(saved.slots,view);",
    )
}
const WORK: &[&str] = &[
    "function leafLinks(owner,value){",
    "function leafReplace(old,value){",
    "function leaf(id,key,version,compute,slots){",
    "function leafPrepare(before,view){",
    "function leafAttach(node,row){",
    "function leafCommit(){",
    "function leafForget(owner){",
    "for(const link of leafOwners.get(owner)||[]){",
    "for(let at=0;at<rows.length;at++){",
    "for(const link of parents.values()){",
    "for(const slot of slots){",
    "for(const slot of leafInputs){",
    "for(const identity of leafSlots.get(slot)||[]){",
    "for(const identity of dirty){",
    "for(const [node,row]of rows){",
    "for(const readers of leafSlots.values()){",
];
fn instrument(source: &str) -> Result<String, String> {
    let mut source = source.to_owned();
    for from in WORK {
        source = crate::active::events::replace_once(
            &source,
            from,
            &format!("{from}$work.leafWork++;"),
        )?;
    }
    Ok(source)
}
pub(crate) fn wire(plan: &Plan, mut script: String) -> Result<String, String> {
    if !enabled(plan) {
        return Ok(script);
    }
    for (from, to) in HOOKS {
        script = crate::active::events::replace_once(&script, from, to)?;
    }
    let region = crate::bindings::region_store(plan.facts.flat_view.get());
    script = crate::active::events::replace_once(
        &script,
        &region,
        &format!("{region}leafLinks('r|'+identity,value);"),
    )?;
    Ok(script)
}

pub(crate) fn runtime(plan: &Plan, bindings: String) -> Result<String, String> {
    if !enabled(plan) {
        return Ok(bindings);
    }
    let inputs = slots(plan)
        .iter()
        .map(|id| {
            crate::resource::slots(plan)
                .binary_search(id)
                .unwrap()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join(",");
    let source = include_str!("leaf-updates.js");
    let helper = if crate::mode::changing(plan) {
        const UNLINK: &str = "for(const link of leafOwners.get(owner)||[]){leafParents.get(link.value)?.delete(owner);}";
        const ROWS: &str = "const rows=Array.isArray(value)?value:value?.children,links=[];";
        let reuse = "if(rows&&rows===leafOwners.get(owner)?.[0]?.rows)return;";
        crate::active::events::replace_once(
            source,
            &format!("{UNLINK}{ROWS}"),
            &format!("{ROWS}{reuse}{UNLINK}"),
        )?
    } else {
        source.into()
    };
    let helper = if plan.facts.development {
        instrument(&helper)?
    } else {
        helper
    };
    // Window stubs have no leaf bindings. Only their mounted rows do.
    let helper = if !plan.resource_pages.is_empty() && crate::list_window::enabled(plan) {
        crate::active::events::replace_once(
            &helper,
            "if(rows)for(let at=",
            "if(rows&&!rows._page)for(let at=",
        )?
    } else {
        helper
    };
    let helper = crate::shapes::arguments(plan, helper, crate::shapes::LEAF)?;
    let helper = if plan.facts.flat_view.get() {
        let hook = crate::active::events::replace_once;
        let helper = hook(&helper, "version(site)", "version(site,key)")?;
        let helper = hook(
            &helper,
            "cached=site&&bindingCache.get(identity)",
            "cached=bindingCache.get(identity)",
        )?;
        hook(
            &helper,
            "if(site&&old?.value===value&&cached",
            "if(old?.value===value&&cached",
        )?
    } else {
        helper
    };
    let helper = if plan.facts.covered_regions.get() {
        journal(&helper)?
    } else {
        helper
    };
    let caches = crate::bindings::cache_declarations(plan);
    crate::active::events::replace_once(
        &bindings,
        caches,
        &format!("{caches}const leafInputs=[{inputs}];{helper}"),
    )
}

fn journal(source: &str) -> Result<String, String> {
    const HOOKS: &[(&str, &str)] = &[
        (
            "let leafParents=new WeakMap(),leafRows=new WeakMap();",
            "const leafParents=cacheTrack(new WeakMap()),leafRows=cacheTrack(new WeakMap());",
        ),
        (
            "const leafOwners=new Map(),leafNodes=new Map(),leafSlots=new Map();",
            "const leafOwners=cacheTrack(new Map()),leafNodes=cacheTrack(new Map()),leafSlots=cacheTrack(new Map());",
        ),
        (
            "leafParents.get(value)||new Map()",
            "leafParents.get(value)||cacheTrack(new Map())",
        ),
        (
            "link.rows[link.at]=value;link.value=value;",
            "cacheUndo?.push([leafRestore,link,old]);leafRestore(link,value);",
        ),
        (
            "readers.add(identity);",
            "if(!readers.has(identity)){cacheUndo?.push([leafRemove,readers,identity]);readers.add(identity);}",
        ),
        (
            "function leafClear(){leafParents=new WeakMap();leafRows=new WeakMap();leafOwners.clear();leafNodes.clear();leafSlots.clear();leafPaint.clear();}",
            "function leafClear(){leafPaint.clear();}",
        ),
    ];
    let source = HOOKS
        .iter()
        .try_fold(source.to_owned(), |runtime, (from, to)| {
            crate::active::events::replace_once(&runtime, from, to)
        })?;
    let source = crate::active::events::replace_once(
        &source,
        "if(old&&old.value!==value)",
        "if(old?.value===value)return value;if(old)",
    )?;
    // Every view produces a fresh outer array. Only cached child arrays need links.
    let source = crate::active::events::replace_once(&source, "leafLinks('root',rows);", "")?;
    let source = crate::active::events::replace_once(
        &source,
        "if(!value?.tag)continue;",
        "if(!leafRows.has(value))continue;",
    )?;
    let source = crate::active::events::replace_once(
        &source,
        "leafOwners.set(owner,links);",
        "if(links.length)leafOwners.set(owner,links);else leafOwners.delete(owner);",
    )?;
    Ok(format!(
        "function leafRestore(link,value){{link.rows[link.at]=link.value=value;}}function leafRemove(readers,identity){{readers.delete(identity);}}{source}"
    ))
}
#[cfg(test)]
#[path = "leaf_updates_tests.rs"]
mod tests;
