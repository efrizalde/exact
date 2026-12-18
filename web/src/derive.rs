//! The declared dependency graph is emitted data, not discovered by executing a derive.
use crate::{expr::Scope, plan::Plan, resource::slots};
use exact_plan::bytecode::{
    instructions, page_derive, page_projection, Instruction, PageProjection,
};
use exact_plan::{Code, Opcode};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn equality() -> &'static str {
    crate::expr::Helper::Equal.source()
}

pub(crate) const RUNTIME: &str = include_str!("derive.js");

pub(crate) fn runtime(scoped: bool, journal: bool, root_only: bool) -> Result<String, String> {
    // The unscoped range runtime has no owner path or retirement journal.
    if root_only {
        return crate::active::events::replace_once(
            RUNTIME,
            "const identity=id+'|'+key,",
            "const identity=id,",
        );
    }
    let runtime = if journal {
        crate::active::events::replace_once(
            RUNTIME,
            "const deriveCache=new Map();",
            "const deriveCache=cacheTrack(new Map());",
        )?
    } else {
        RUNTIME.into()
    };
    if !scoped {
        return Ok(runtime);
    }
    crate::active::events::replace_once(
        &runtime,
        "const identity=id+'|'+key,old=deriveCache.get(identity);",
        "const identity=id+'|'+key;scopeUse('d',identity);const old=deriveCache.get(identity);",
    )
}

fn field_view(flat: PageProjection) -> String {
    format!("pageView(resources[{}],{})", flat.resource, flat.field)
}

fn loaded_view(plan: &Plan, op: Opcode, id: u32) -> Option<(String, exact_plan::TypesId)> {
    match op {
        Opcode::LoadResource => {
            let resource = exact_plan::ResourcesId(id);
            plan.pagination(resource)?;
            let item = plan.type_(plan.resource(resource).ty).elem?;
            Some((format!("pageView(resources[{id}],-1)"), item))
        }
        Opcode::LoadDerive => {
            page_derive(plan, id as usize).map(|flat| (field_view(flat), flat.item))
        }
        _ => None,
    }
}

/// A virtualized subject can visit the staged suffix without requesting the aggregate.
pub(crate) fn page_view(plan: &Plan, code: Code) -> Option<String> {
    Some(typed_view(plan, code)?.0)
}

pub(crate) fn scalar_page_item(plan: &Plan, scope: &Scope, depth: u64) -> bool {
    use exact_plan::TypeKind::{Bool, Number, String};
    if plan.resource_pages.is_empty() {
        return false;
    }
    scope
        .frame_region(depth)
        .and_then(|id| typed_view(plan, plan.region(id).subject))
        .is_some_and(|(_, item)| matches!(plan.type_(item).kind, Bool | Number | String))
}

fn typed_view(plan: &Plan, code: Code) -> Option<(String, exact_plan::TypesId)> {
    if plan.resource_pages.is_empty() {
        return None;
    }
    let body = plan.code(code);
    if let Some(flat) = page_projection(plan, body) {
        return Some((field_view(flat), flat.item));
    }
    let mut ops = instructions(body);
    let first = ops.next()?.ok()?;
    if ops.next()?.ok()?.op != Opcode::Return || ops.next().is_some() {
        return None;
    }
    loaded_view(plan, first.op, first.args[0] as u32)
}

pub(crate) fn length_input(
    plan: &Plan,
    ops: &[Instruction],
    callback_end: Option<usize>,
) -> Option<String> {
    if plan.resource_pages.is_empty() {
        return None;
    }
    let length = ops.get(1)?;
    if callback_end == Some(length.pc)
        || length.op != Opcode::Call
        || length.args[0] != exact_plan::Stdlib::Length as u64
    {
        return None;
    }
    Some(loaded_view(plan, ops[0].op, ops[0].args[0] as u32)?.0)
}

pub(crate) fn resource_input(plan: &Plan, id: u32) -> String {
    if plan.pagination(exact_plan::ResourcesId(id)).is_some() {
        format!("resources[{id}].version")
    } else {
        format!("resources[{id}].value")
    }
}

pub(crate) fn inputs(plan: &Plan, code: Code, scope: &Scope) -> Result<Vec<String>, String> {
    let mut inputs = BTreeSet::new();
    let conditional = instructions(plan.code(code))
        .any(|i| i.is_ok_and(|i| matches!(i.op, Opcode::JumpIfFalse | Opcode::JumpIfNone)));
    // Keep instruction adjacency while traversing conditional derives. Pulling
    // one here could evaluate an untaken branch and change its refusal boundary.
    let mut pending = vec![code];
    let mut seen = BTreeSet::new();
    while let Some(code) = pending.pop() {
        if !seen.insert((code.offset, code.len)) {
            continue;
        }
        let ops = instructions(plan.code(code))
            .map(Result::unwrap)
            .collect::<Vec<_>>();
        for (at, i) in ops.iter().enumerate() {
            let id = i.args[0] as u32;
            let value = match i.op {
                Opcode::LoadSlot if plan.router.is_some_and(|r| r.0 == id) => "nav".into(),
                Opcode::LoadSlot => scope.slot(
                    plan,
                    id,
                    slots(plan).binary_search(&id).map_err(|_| "derive slot")?,
                ),
                Opcode::LoadDerive
                    if scope
                        .component_def
                        .is_some_and(|(_, start, len, _)| id >= start && id < start + len) =>
                {
                    let (_, start, _, _) = scope.component_def.unwrap();
                    format!("$p[{}]", id - start)
                }
                Opcode::LoadDerive
                    if !conditional
                        && page_derive(plan, id as usize).is_none()
                        && !lazy_input(plan, id)
                        && scope.component_def.is_none() =>
                {
                    call(plan, id, scope)?
                }
                Opcode::LoadDerive => {
                    let body = plan.derives[id as usize].body;
                    if effects(plan, body).nonliteral {
                        pending.push(body);
                    }
                    continue;
                }
                Opcode::LoadResource => resource_input(plan, id),
                Opcode::PendingResource => format!("resources[{id}].pending"),
                Opcode::FailedResource => format!("resources[{id}].failed"),
                Opcode::FailureResource => format!("resources[{id}].failure"),
                Opcode::PendingMutation => format!("mutations[{id}].pending"),
                Opcode::FailedMutation | Opcode::FailureMutation => {
                    format!("mutations[{id}].failure")
                }
                op => match crate::expr::page_read(plan, op, id) {
                    Some(value) => value,
                    None => continue,
                },
            };
            inputs.insert(projected(&ops[at + 1..], value));
        }
    }
    // A lexical frame is an explicit input, including a row and its index.
    if !scope.flat {
        inputs.extend(scope.values(plan));
    }
    Ok(inputs.into_iter().collect())
}

// A refusing input stays at the body read. Its declared dependencies still
// determine when the parent's cached value can be reused.
fn lazy_input(plan: &Plan, id: u32) -> bool {
    let derive = &plan.derives[id as usize];
    crate::expr::capture_thunk(plan, derive) || read_may_refuse(plan, id)
}

#[derive(Default)]
pub(crate) struct BodyChecks {
    read: std::cell::OnceCell<bool>,
    candidate: std::cell::OnceCell<bool>,
}

/// Cache only checks of the declared body. Route selection still decides if it validates.
fn checks<'a>(plan: &'a Plan, id: u32) -> &'a BodyChecks {
    &plan
        .facts
        .derive_checks
        .get_or_init(|| plan.derives.iter().map(|_| BodyChecks::default()).collect())[id as usize]
}

fn literal_op(op: Opcode) -> bool {
    use Opcode::*;
    matches!(
        op,
        Str | Number | Bool | List | Record | None | Some | Return
    )
}

pub(crate) fn read_may_refuse(plan: &Plan, id: u32) -> bool {
    *checks(plan, id).read.get_or_init(|| check_read(plan, id))
}

fn check_read(plan: &Plan, id: u32) -> bool {
    let derive = &plan.derives[id as usize];
    let body = derive.body;
    let ops = crate::active::walk(plan, vec![body]);
    // Publication has already settled literal root values. They have no input
    // that could change their evaluation on the page.
    if derive.owner.is_none()
        && !derive.unsettled
        && ops
            .iter()
            .all(|i| i.op == Opcode::LoadDerive || literal_op(i.op))
    {
        return false;
    }
    let scalar = std::cell::OnceCell::new();
    let lower_scalar = || {
        scalar
            .get_or_init(|| crate::lowering::lower(plan, body))
            .as_ref()
    };
    string_checks(plan, body)
        || ops.iter().any(|i| match i.op {
            Opcode::Call => exact_plan::Stdlib::from_wire(i.args[0] as u8).is_some_and(|f| {
                match crate::expr::call_check(f) {
                    crate::expr::CallCheck::Total => false,
                    crate::expr::CallCheck::ListWork => lower_scalar().is_err(),
                    _ => true,
                }
            }),
            Opcode::Unwrap => true,
            Opcode::List => i.args[0] > 1,
            _ => false,
        })
        || crate::active::numeric(plan, derive.ty)
            && crate::resource::guarded(plan, Some(body))
            && lower_scalar().map_or(true, |lowered| !lowered.value.finite_by_construction())
}

// A direct projection carries exactly the value read. Aliases and dynamic
// indexing retain their whole input; unioning both branches remains sound.
fn projected(ops: &[exact_plan::bytecode::Instruction], mut value: String) -> String {
    let mut rest = ops;
    if value == "nav"
        && rest.first().is_some_and(|i| {
            i.op == Opcode::Call
                && exact_plan::Stdlib::from_wire(i.args[0] as u8) == Some(exact_plan::Stdlib::Top)
        })
    {
        value = "routeTop()".into();
        rest = &rest[1..];
    }
    for i in rest.iter().take_while(|i| i.op == Opcode::Field) {
        value.push_str(&format!("?.[{}]", i.args[0]));
    }
    value
}

pub(crate) fn call(plan: &Plan, id: u32, scope: &Scope) -> Result<String, String> {
    let d = &plan.derives[id as usize];
    if let Some(flat) = page_derive(plan, id as usize) {
        return Ok(format!("{}.value", field_view(flat)));
    }
    let owner = scope.owner(plan, d.owner)?;
    let functions = &plan.facts.derive_functions;
    if d.owner.is_none() {
        if let Some(lit) = plan.facts.tx_constant_derives.get(&id) {
            functions.borrow_mut().entry(id).or_insert_with(|| {
                format!("const d{id}_v={lit};function d{id}(){{return d{id}_v;}}")
            });
            return Ok(format!("d{id}()"));
        }
    }
    let joined = d.owner.is_some() && crate::routes::joined(plan);
    let args = if joined {
        let offset = owner.shift();
        let slice = if offset == 0 {
            String::new()
        } else {
            format!(".slice({offset})")
        };
        if crate::expr::indexed(plan) {
            format!("items{slice},indices{slice}")
        } else {
            format!("items{slice}")
        }
    } else {
        owner.values(plan).join(",")
    };
    if !functions.borrow().contains_key(&id) {
        let mut declared = d.owner.map(|a| Scope::at_arm(plan, a)).unwrap_or_default();
        declared.turns = true;
        declared.derive_body = true;
        // A cached root can be reached first by either a view or a request.
        declared.page = d.owner.is_none() && !plan.resource_pages.is_empty();
        declared.ordered = string_checks(plan, d.body)
            || instructions(plan.code(d.body)).any(|i| {
                i.is_ok_and(|i| i.op == Opcode::LoadDerive && lazy_input(plan, i.args[0] as u32))
            });
        let mut raw_body = crate::expr::lower(plan, d.body, &declared)?;
        let thunk = crate::expr::capture_thunk(plan, d);
        let trivial_tx = (plan.facts.tx_split || plan.facts.release_single_session)
            && !plan.facts.development
            && !d.unsettled
            && !thunk
            && instructions(plan.code(d.body)).all(|i| {
                i.is_ok_and(|op| {
                    matches!(
                        op.op,
                        Opcode::LoadItem
                            | Opcode::LoadIndex
                            | Opcode::Field
                            | Opcode::Str
                            | Opcode::Number
                            | Opcode::Bool
                            | Opcode::None
                            | Opcode::Some
                            | Opcode::Return
                    )
                })
            });
        let params = if d.owner.is_some() {
            crate::shapes::environment(plan, &declared).join(",")
        } else {
            String::new()
        };
        let comma = if params.is_empty() { "" } else { "," };
        let mut definition = format!("function d{id}(k{comma}{params}){{");
        if joined {
            definition.push_str("const v=items[0];");
        }
        if trivial_tx {
            definition.push_str(&format!("return {raw_body};"));
        } else {
            // A plain row projection reads one value, even in a deeply nested scope.
            let mut ops = instructions(plan.code(d.body)).map(Result::unwrap);
            let direct = joined
                && !thunk
                && ops.next().is_some_and(|op| match op.op {
                    Opcode::LoadItem | Opcode::LoadIndex => true,
                    Opcode::LoadDerive => {
                        page_derive(plan, op.args[0] as usize).is_none()
                            && !lazy_input(plan, op.args[0] as u32)
                    }
                    _ => false,
                })
                && ops.all(|op| matches!(op.op, Opcode::Field | Opcode::Return));
            let deps = if direct {
                definition.push_str(&format!("const $input={raw_body};"));
                raw_body = "$input".into();
                "[$input]".into()
            } else {
                crate::shapes::inputs(plan, &declared, inputs(plan, d.body, &declared)?)
            };
            let body = if !thunk && crate::resource::guarded(plan, None) {
                format!(
                    "finite({raw_body},{})",
                    crate::resource::quote(plan.str(d.name))
                )
            } else {
                raw_body
            };
            let body = if plan.facts.development {
                format!("($work.derives[{id}]=($work.derives[{id}]||0)+1,{body})")
            } else {
                body
            };
            let locals = crate::active::access(plan, d.body, Opcode::LoadSlot)
                .into_iter()
                .filter_map(|slot| {
                    plan.slots[slot as usize].owner?;
                    let index = slots(plan).binary_search(&slot).ok()?;
                    Some(format!("const s{index}=routeLocal({index},k).value;"))
                })
                .collect::<String>();
            definition.push_str(&format!(
                "{locals}return derived({id},k,{deps},()=>{body});"
            ));
        }
        definition.push('}');
        functions.borrow_mut().insert(id, definition);
    }
    Ok(format!(
        "d{id}({}{}{args})",
        if d.owner.is_none() { "''" } else { "k" },
        if args.is_empty() { "" } else { "," }
    ))
}
// A trusted browser source runs after commit. Its prior reply may feed a
// different read on the next turn. Only cut those edges if the full graph
// cycles. Pending flags, joins, pages and derive edges still impose order.
pub(crate) fn reply_order(plan: &Plan, resources: bool) -> Result<Vec<usize>, &'static str> {
    let order = if resources {
        exact_core_engine::resource_evaluation_order(plan)
    } else {
        exact_core_engine::derive_evaluation_order(plan)
    };
    if !matches!(order, Err("derives.cycle")) || !plan.facts.app_module.has_owned_sources() {
        return order;
    }
    let n = plan.derives.len();
    let ready = exact_core_engine::deferred_evaluation_order(plan, |i| {
        crate::app_data::esm::resource(plan, &plan.resources[i])
    })?;
    Ok(ready
        .into_iter()
        .filter_map(|i| {
            if resources {
                i.checked_sub(n)
            } else {
                (i < n).then_some(i)
            }
        })
        .collect())
}

// The copied runner settles root derives even when no binding reads them.
// Preserve its refusal boundary for code which can trap; pure unread work stays absent.
pub(crate) fn validation(plan: &Plan) -> Result<(String, String, String), String> {
    let mut eager = Vec::new();
    let mut boot = String::new();
    let mut boot_ranges = false;
    let mut ranges = BTreeMap::<usize, Vec<usize>>::new();
    // Validation keys are settlement ranks; dN and work counters still use authored IDs.
    let ids = reply_order(plan, false)?;
    for (rank, &id) in ids.iter().enumerate() {
        let derive = &plan.derives[id];
        if derive.owner.is_some() || derive.unsettled {
            continue;
        }
        if indexed_range(plan, derive) {
            let initial = range_may_refuse(plan, derive.body, std::iter::empty());
            let deps = dependencies(plan, derive.body);
            let mut edits = deps.intersection(crate::active::writable(plan)).peekable();
            if initial || edits.peek().is_some() {
                crate::expr::Helper::RangeLimit.require(plan);
                let invoke = call(plan, id as u32, &Scope::default())?;
                if initial {
                    boot_ranges = true;
                    boot.push_str(&format!("{invoke};"));
                }
                for slot in edits {
                    let index = slots(plan).binary_search(slot).map_err(|_| "derive slot")?;
                    ranges.entry(index).or_default().push(rank);
                }
            }
        } else if validates(plan, id as u32) {
            if standalone(plan) && range_may_refuse(plan, derive.body, action_bodies(plan)) {
                crate::expr::Helper::RangeLimit.require(plan);
            }
            let invoke = call(plan, id as u32, &Scope::default())?;
            boot.push_str(&format!("{invoke};"));
            eager.push(rank);
        }
    }
    if !boot_ranges {
        boot.clear();
    }
    if ranges.is_empty() {
        let checks = eager
            .iter()
            .map(|&rank| format!("d{}('');", ids[rank]))
            .collect();
        return Ok((String::new(), checks, boot));
    }
    let row = ranges
        .iter()
        .map(|(i, derives)| format!("{i}:{}", indices(derives.iter().copied())))
        .collect::<Vec<_>>()
        .join(",");
    let functions = ranges
        .values()
        .flatten()
        .copied()
        .chain(eager.iter().copied())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|rank| format!("{rank}:d{}", ids[rank]))
        .collect::<Vec<_>>()
        .join(",");
    let edge = if plan.facts.development {
        "$work.rangeEdges=($work.rangeEdges||0)+1;"
    } else {
        ""
    };
    let visit = if plan.facts.development {
        "$work.rangeChecks=($work.rangeChecks||0)+1;"
    } else {
        ""
    };
    let order = if plan.facts.development {
        "(a,b)=>{$work.rangeOrder=($work.rangeOrder||0)+1;return a-b}"
    } else {
        "(a,b)=>a-b"
    };
    let eager = indices(eager.into_iter());
    let lookup = format!(
        "const ranges={{{row}}},validators={{{functions}}};function validateRanges(){{const checks=new Set({eager});for(const i of new Set(edits.map(e=>e[0])))for(const d of ranges[i]??[]){{{edge}checks.add(d);}}for(const d of [...checks].sort({order})){{{visit}validators[d]('');}}}}"
    );
    Ok((lookup, "validateRanges();".into(), boot))
}

fn indices(values: impl Iterator<Item = usize>) -> String {
    format!(
        "[{}]",
        values.map(|i| i.to_string()).collect::<Vec<_>>().join(",")
    )
}

pub(crate) fn dependencies(plan: &Plan, body: Code) -> BTreeSet<u32> {
    crate::active::access(plan, body, Opcode::LoadSlot)
}

fn standalone(plan: &Plan) -> bool {
    plan.router.is_none()
        && plan.facts.route_arms.is_none()
        && plan.facts.cold_region.is_none()
        && plan.resources.is_empty()
        && plan.mutations.is_empty()
        && plan.timers.is_empty()
}

pub(crate) fn needs_transaction(plan: &Plan) -> bool {
    standalone(plan)
        && *plan.facts.derive_transaction.get_or_init(|| {
            plan.derives.iter().any(|d| {
                d.owner.is_none()
                    && !d.unsettled
                    && (crate::active::depends(plan, d.body)
                        || range_may_refuse(plan, d.body, std::iter::empty()))
                    && (crate::active::numeric(plan, d.ty)
                        && crate::resource::guarded(plan, Some(d.body))
                        || string_checks(plan, d.body)
                        || range_may_refuse(plan, d.body, action_bodies(plan)))
                    && crate::lowering::lower(plan, d.body).is_err()
            })
        })
}

fn action_bodies<'a>(plan: &'a Plan) -> impl Iterator<Item = Code> + 'a {
    plan.view_handlers().map(|h| plan.action(h.action).body)
}

fn indexed_range(plan: &Plan, d: &exact_plan::DerivesRow) -> bool {
    standalone(plan)
        && !crate::resource::guarded(plan, Some(d.body))
        && range_may_refuse(plan, d.body, action_bodies(plan))
}

/// True when validation root `id` is provably invariant on the currently selected route.
pub(crate) fn validator_disjoint_on_route(plan: &Plan, id: u32) -> bool {
    let d = &plan.derives[id as usize];
    let ops = crate::active::walk(plan, vec![d.body]);
    if ops.iter().any(|i| {
        matches!(
            i.op,
            Opcode::PendingMutation
                | Opcode::FailedMutation
                | Opcode::FailureMutation
                | Opcode::LoadResource
                | Opcode::PendingResource
                | Opcode::FailedResource
                | Opcode::FailureResource
                | Opcode::CurrentResource
                | Opcode::HasMoreResource
                | Opcode::CappedResource
                | Opcode::PendingMoreResource
                | Opcode::FailedMoreResource
                | Opcode::FailureMoreResource
        ) || (i.op == Opcode::Call
            && matches!(
                exact_plan::Stdlib::from_wire(i.args[0] as u8),
                Some(
                    exact_plan::Stdlib::PerformanceNow
                        | exact_plan::Stdlib::SearchParam
                        | exact_plan::Stdlib::Fragment
                        | exact_plan::Stdlib::SharedFiles
                        | exact_plan::Stdlib::Frame
                        | exact_plan::Stdlib::Measure
                        | exact_plan::Stdlib::RangeFrame
                        | exact_plan::Stdlib::ElementFromPoint
                        | exact_plan::Stdlib::ElementsFromPoint
                        | exact_plan::Stdlib::QuerySelectorAll
                )
            ))
    }) {
        return false;
    }
    let read_slots = crate::active::access(plan, d.body, Opcode::LoadSlot);
    if plan.router.is_some_and(|r| read_slots.contains(&r.0)) {
        return false;
    }
    let writes = plan.facts.validation_writes.get_or_init(|| {
        let mut queue = crate::regions::codes(plan);
        for timer in &plan.timers {
            queue.push(plan.action(timer.action).body);
        }
        crate::active::stores(plan, queue, true)
    });
    read_slots.is_disjoint(writes)
}

/// Validation roots active on the currently selected route (`plan.facts.route_arms`).
pub(crate) fn route_validators(plan: &Plan) -> Vec<u32> {
    (0..plan.derives.len() as u32)
        .filter(|&id| {
            let d = &plan.derives[id as usize];
            d.owner.is_none()
                && !d.unsettled
                && page_derive(plan, id as usize).is_none()
                && candidate(plan, id)
                && !validator_disjoint_on_route(plan, id)
        })
        .collect()
}

// Root refusal checks have run before view preparation, so their equal values
// can cut off an enclosing subtree without entering its retained instances.
pub(crate) fn validates(plan: &Plan, id: u32) -> bool {
    let d = &plan.derives[id as usize];
    // The page transaction validates the projected list before exposing the new version.
    if d.owner.is_some() || d.unsettled || page_derive(plan, id as usize).is_some() {
        return false;
    }
    if indexed_range(plan, d) {
        return crate::active::depends(plan, d.body);
    }
    if plan.facts.route_arms.is_some() {
        if plan.facts.tx_split {
            if validator_disjoint_on_route(plan, id) {
                return false;
            }
        } else {
            let writes = plan
                .facts
                .validation_writes
                .get_or_init(|| crate::active::stores(plan, crate::regions::codes(plan), false));
            if crate::active::access(plan, d.body, Opcode::LoadSlot).is_disjoint(writes) {
                return false;
            }
        }
    }
    candidate(plan, id)
}

fn candidate(plan: &Plan, id: u32) -> bool {
    *checks(plan, id)
        .candidate
        .get_or_init(|| validation_candidate(plan, plan.derives[id as usize].body))
}

/// Reachable refusal triggers. Route-specific decisions stay with the caller.
#[derive(Default, Copy, Clone)]
pub(crate) struct Effects {
    pub nonliteral: bool,
    pub arithmetic: bool,
    pub resource: bool,
    pub concat: bool,
    pub range: bool,
    pub to_fixed: bool,
}

pub(crate) fn effects(plan: &Plan, code: Code) -> Effects {
    let mut cache = plan.facts.effects.borrow_mut();
    *cache
        .entry(code)
        .or_insert_with(|| summarize(plan, vec![code]))
}

pub(crate) fn summarize(plan: &Plan, roots: Vec<Code>) -> Effects {
    let mut e = Effects::default();
    for i in crate::active::walk(plan, roots) {
        use Opcode::*;
        if literal_op(i.op) {
            continue;
        }
        e.nonliteral = true;
        match i.op {
            Add | Sub | Mul | Div | Rem => e.arithmetic = true,
            Concat => e.concat = true,
            Call if i.args[0] == exact_plan::Stdlib::Range as u64 => e.range = true,
            Call if i.args[0] == exact_plan::Stdlib::ToFixed as u64 => e.to_fixed = true,
            op => e.resource |= crate::bindings::uses_resource(op),
        }
    }
    e
}

pub(crate) fn string_checks(plan: &Plan, body: Code) -> bool {
    effects(plan, body).concat
        && crate::lowering::lower(plan, body).map_or(true, |body| !body.checks.is_empty())
}

pub(crate) fn validation_candidate(plan: &Plan, body: Code) -> bool {
    let e = effects(plan, body);
    string_checks(plan, body) || e.arithmetic || e.range || e.to_fixed
}

pub(crate) fn scalar_may_refuse(
    plan: &Plan,
    body: Code,
    actions: impl Iterator<Item = Code>,
) -> bool {
    crate::resource::guarded(plan, Some(body)) || range_may_refuse(plan, body, actions)
}

fn range_may_refuse(plan: &Plan, body: Code, actions: impl Iterator<Item = Code>) -> bool {
    if !effects(plan, body).range {
        return false;
    }
    // Contract bounds toFixed's digits at admission. A range count can still
    // trap unless its operand and every possible writer stay within the VM bound.
    let ops = crate::active::walk(plan, vec![body]);
    let is_range = |op: &exact_plan::bytecode::Instruction| {
        op.op == Opcode::Call && op.args[0] == exact_plan::Stdlib::Range as u64
    };
    let mut ranges = ops.iter().enumerate().filter(|(_, op)| is_range(op));
    let Some((at, _)) = ranges.next() else {
        return false;
    };
    if ranges.next().is_some()
        || ops.iter().any(|op| {
            use Opcode::*;
            match op.op {
                Call => !is_range(op) && op.args[0] != exact_plan::Stdlib::Length as u64,
                Number | LoadSlot | LoadDerive | Field | Return => false,
                _ => true,
            }
        })
    {
        return true;
    }
    let Some(count) = ops[..at].last() else {
        return true;
    };
    if count.op != Opcode::LoadSlot {
        return !range_literal(count);
    }
    let slot = count.args[0];
    let mut initial = instructions(plan.code(plan.slots[slot as usize].init));
    let known = initial
        .next()
        .is_some_and(|op| op.is_ok_and(|op| range_literal(&op)))
        && initial.all(|op| op.is_ok_and(|op| op.op == Opcode::Return));
    !known
        || actions
            .into_iter()
            .any(|action| !bounded_range_writes(plan, action, slot))
}

fn range_literal(op: &exact_plan::bytecode::Instruction) -> bool {
    op.op == Opcode::Number
        && op.number.fract() == 0.0
        && (0.0..=f64::from(exact_plan::bytecode::MAX_LIST_STEPS)).contains(&op.number)
}

fn bounded_range_writes(plan: &Plan, action: Code, slot: u64) -> bool {
    let ops = instructions(plan.code(action))
        .map(Result::unwrap)
        .collect::<Vec<_>>();
    let stores =
        |op: &exact_plan::bytecode::Instruction| op.op == Opcode::StoreSlot && op.args[0] == slot;
    !ops.iter().any(stores)
        || !ops.iter().any(|op| {
            matches!(
                op.op,
                Opcode::Jump
                    | Opcode::JumpIfFalse
                    | Opcode::JumpIfNone
                    | Opcode::Map
                    | Opcode::Filter
            )
        }) && ops
            .iter()
            .enumerate()
            .filter(|(_, op)| stores(op))
            .all(|(at, _)| at.checked_sub(1).is_some_and(|i| range_literal(&ops[i])))
}

#[cfg(test)]
#[path = "derive_tests.rs"]
mod tests;
