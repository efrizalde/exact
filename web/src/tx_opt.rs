//! cold-session specialization helpers for single-session `tx_split` documents.
//! Keeps `mutation.rs` and `region_tx.rs` modular and under the 1,500-line file cap.
use crate::{active::events, plan::Plan};

/// Drawing arguments participate in binding dependencies. The delivery and
/// cold patch predicates below still keep the drawing hooks in the runtime.
pub(crate) fn release_single_session(
    plan: &Plan,
    options: &crate::Build,
    census: &crate::census::Census,
    tx_split: bool,
) -> bool {
    let large = |r: &exact_plan::RegionsRow| {
        crate::list_hint::literal_range_count(plan, r.subject) >= Some(48)
    };
    !options.development
        && options.fragment.is_none()
        && census.embed.is_none()
        && !census.edit_only
        && !census.split_regions
        && !crate::routes::visit_state(plan)
        && !crate::resource::sources::platforms(plan)
        && !crate::window_mode::enabled(plan)
        && (tx_split || plan.nodes.len() >= 48 || plan.regions.iter().any(large))
}

/// True when a release single-session plan has zero resources and only `newest`-mode mutations,
/// enabling generator-fact pruning of dead resource/queue/parallel machinery.
pub(crate) fn newest_only_no_resources(plan: &Plan, development: bool) -> bool {
    !development
        && (plan.facts.tx_split || plan.facts.release_single_session)
        && plan.resources.is_empty()
        && !plan.mutations.is_empty()
        && plan
            .mutations
            .iter()
            .all(|m| m.mode == exact_plan::MutationMode::Newest)
}

/// True when a release single-session plan has zero resources (even if mixed mutation modes).
pub(crate) fn no_resources(plan: &Plan, development: bool) -> bool {
    !development
        && (plan.facts.tx_split || plan.facts.release_single_session)
        && plan.resources.is_empty()
}

/// True when a release routed plan has zero delivery obligations (no fetches, resources,
/// mutations, timers, commands, drawings, platforms, or window mode) and can reuse the
/// canonical `DELIVERY_MARKERS` local template directly.
pub(crate) fn no_delivery_routed(plan: &Plan, development: bool, cold: bool) -> bool {
    !development
        && !cold
        && plan.fetches.is_empty()
        && plan.resources.is_empty()
        && plan.mutations.is_empty()
        && plan.timers.is_empty()
        && !crate::commands::enabled(plan)
        && !plan.facts.drawings.enabled()
        && !crate::resource::sources::platforms(plan)
        && !crate::window_mode::enabled(plan)
}

/// True when the cold view of `plan` (under `plan.facts.route_arms`) carries at least one
/// non-navigation interactive handler (press, input, change, submit, etc.).
pub(crate) fn has_cold_interactive_handlers(plan: &Plan) -> bool {
    plan.view_nodes().any(|(_, node)| {
        crate::regions::included(plan, node.parent, node.arm)
            && node
                .handlers
                .iter()
                .any(|hid| plan.handler(hid).event != exact_plan::EventKind::Navigate)
    })
}

/// Prune dead empty-resource loops and unused queue/parallel mutation branches inside the
/// single transactional runtime (matching LLP 1172.011 E16).
pub(crate) fn prune_dead_mutation_runtime(
    plan: &Plan,
    development: bool,
    delivery: bool,
    drop_adopt: bool,
    mut runtime: String,
) -> String {
    if drop_adopt {
        strip_adopt_fn(&mut runtime);
        // Skip expensive `snapshot()` (structuredClone of large state tables) during settled
        // cold boot (`coldPatch === true`) where `body` is a no-op and rollback is unreachable.
        runtime = runtime.replace(
            "const saved=snapshot();",
            "const saved=coldPatch?null:snapshot();",
        );
        runtime = runtime.replace("putBack(saved);", "if(saved)putBack(saved);");
    }
    if !delivery || !no_resources(plan, development) {
        if !development
            && (plan.facts.tx_split
                || (!crate::routes::visit_state(plan) && plan.nodes.len() >= 48))
        {
            runtime = runtime.replace(
                "function each(rows,key,emit,site){const counts=new Map();return rows.flatMap(v=>{const id=JSON.stringify(key(v,site)),ordinal=counts.get(id)||0;counts.set(id,ordinal+1);return emit(v,id+':'+ordinal,site);});}",
                "function each(rows,key,emit,site){const counts=new Map(),out=[];for(let i=0;i<rows.length;i++){const v=rows[i],id=JSON.stringify(key(v,site)),o=counts.get(id)||0;counts.set(id,o+1);const r=emit(v,id+':'+o,site);for(let j=0;j<r.length;j++)out.push(r[j]);}return out;}",
            );
        }
        return runtime;
    }
    let newest_only = newest_only_no_resources(plan, development);

    // 1. Whole-function dead empty-resource & queue/parallel removals FIRST (before token cuts).
    for (from, to) in [
        (
            "function reconcile(index){for(const r of mutations[index].refresh)if(!mutations.some(m=>(m.active.length||m.waiting.length)&&m.refresh.includes(r)))forced.add(r);}",
            "",
        ),
        (
            "function gates(){const before=resources.map(r=>r.enabled);let changed;do{changed=false;for(const r of resources){const enabled=r.gate();if(enabled!==r.enabled){r.enabled=enabled;r.pending=enabled;r.failed=false;r.failure=null;changed=true;}}}while(changed);resources.forEach((r,index)=>{if(!r.enabled){r.pending=false;r.failed=false;r.failure=null;r.active=null;}else if(r.enabled!==before[index]||forced.has(index)){r.pending=true;r.failed=false;r.failure=null;r.active={resource:index,request:r.request(),forced:forced.has(index)||before[index]===false};}});forced.clear();}",
            "",
        ),
        ("function routeGates(){forced.clear();}", ""),
    ] {
        runtime = runtime.replace(from, to);
    }
    if newest_only {
        for (from, to) in [
            (
                "function basis(){return JSON.stringify([read(),resources.map(r=>r.value)]);}",
                "",
            ),
            (
                "function idle(m){return !m.active.length&&!Number.isFinite(m.due)&&!Number.isFinite(m.next)&&m.stalled===null;}",
                "",
            ),
            (
                "function scan(stood){const now=sample();for(const m of mutations){if(stood&&m.stalled!==null&&m.stalled!==basis())m.stalled=null;if(m.waiting.length&&idle(m))m.next=now;}}",
                "",
            ),
            (
                "function conclude(m,number){if(m.mode==='parallel'&&m.concluded>number)return false;m.concluded=number;return true;}",
                "",
            ),
            (
                "function send(index,source,args){args.forEach(finite);const mutation=mutations[index],head={mutation:index,source,args,number:++sequence};if(mutation.mode==='queue'&&(!idle(mutation)||mutation.waiting.length)){if(mutation.waiting.length>=64)throw Error('queue full');mutation.waiting.push(head);}else{if(mutation.mode==='parallel'&&mutation.active.length>=64)throw Error('parallel full');head.request=requestFor(source,args);if(mutation.mode==='newest'){if(mutation.active.length)ended.add(index);mutation.active=[];}mutation.active.push(head);}}",
                "function send(index,source,args){args.forEach(finite);const mutation=mutations[index],head={mutation:index,source,args,number:++sequence};head.request=requestFor(source,args);mutation.active=[head];}",
            ),
            (
                "function send(index,source,args){const mutation=mutations[index],head={mutation:index,source,args,number:++sequence};if(mutation.mode==='queue'&&(!idle(mutation)||mutation.waiting.length)){if(mutation.waiting.length>=64)throw Error('queue full');mutation.waiting.push(head);}else{if(mutation.mode==='parallel'&&mutation.active.length>=64)throw Error('parallel full');head.request=requestFor(source,args);if(mutation.mode==='newest'){if(mutation.active.length)ended.add(index);mutation.active=[];}mutation.active.push(head);}}",
                "function send(index,source,args){const mutation=mutations[index],head={mutation:index,source,args,number:++sequence};head.request=requestFor(source,args);mutation.active=[head];}",
            ),
            (
                "function land(){if(hidden)return verdict='Accepted';pumping=true;let result='Accepted';while(true){const due=mutations.flatMap((m,i)=>[{m,i,at:m.due,kind:0},{m,i,at:m.next,kind:1}]).filter(t=>Number.isFinite(t.at)&&t.at<=sample()).sort((a,b)=>a.at-b.at||a.kind-b.kind||a.i-b.i)[0];if(!due)break;const {m,i,kind}=due;if(kind===0){m.due=Infinity;result=turn(m.then);}else{m.next=Infinity;result=turn(()=>{const head=m.waiting.shift();m.failure=null;head.request=requestFor(head.source,head.args);m.active.push(head);});if(result==='CommitRefused'){m.next=Infinity;m.stalled=basis();}}if(result==='CommitRefused')break;}pumping=false;schedule();return verdict=result;}",
                "function land(){if(hidden)return verdict='Accepted';pumping=true;let result='Accepted';while(true){const due=mutations.map((m,i)=>({m,i,at:m.due})).filter(t=>Number.isFinite(t.at)&&t.at<=sample()).sort((a,b)=>a.at-b.at||a.i-b.i)[0];if(!due)break;due.m.due=Infinity;result=turn(due.m.then);if(result==='CommitRefused')break;}pumping=false;schedule();return verdict=result;}",
            ),
        ] {
            runtime = runtime.replace(from, to);
        }
    }

    // 2. Remaining empty-resource call sites and fields.
    for (from, to) in [
        ("forced=new Set(),", ""),
        ("forced=new Set();", ""),
        ("forced.clear();", ""),
        (",ended=new Set()", ""),
        ("ended=new Set();", ""),
        ("for(const m of ended)reconcile(m);", ""),
        ("if(!success)reconcile(entry.mutation);", ""),
        (
            "if(success){for(const r of mutation.refresh)forced.add(r);}",
            "",
        ),
        ("resources:resources.map(r=>({...r})),", ""),
        (
            "resources.splice(0,resources.length,...saved.resources);",
            "",
        ),
        ("routeGates();", ""),
        ("gates();", ""),
        (
            "const wanted=[...resources.map(r=>r.active).filter(Boolean),...mutations.flatMap(m=>m.active).sort((a,b)=>a.number-b.number)];",
            "const wanted=mutations.flatMap(m=>m.active).sort((a,b)=>a.number-b.number);",
        ),
        (
            "if(request.method==='GET')options.cache=forced?'reload':'default';",
            "",
        ),
        (
            "const row=entry.mutation===undefined?resources[entry.resource]:mutations[entry.mutation],source=entry.mutation===undefined?row.source:sourceNames[entry.source],origin=entry.mutation===undefined?row.origin:origins[entry.source];",
            "const row=mutations[entry.mutation],source=sourceNames[entry.source],origin=origins[entry.source];",
        ),
        (
            "if(entry.mutation===undefined){const row=resources[entry.resource];row.active=null;row.pending=false;row.failed=!success;row.failure=answer.failure||null;if(success)row.value=answer.value;}else{const mutation=mutations[entry.mutation];",
            "{const mutation=mutations[entry.mutation];",
        ),
    ] {
        runtime = runtime.replace(from, to);
    }

    // 3. Remaining queue/parallel call sites when all mutations use `mode: "newest"`.
    if newest_only {
        for (from, to) in [
            ("scan(true);", ""),
            ("scan(false);", ""),
            (
                "if(conclude(mutation,entry.number)){mutation.failure=answer.failure||null;if(success)mutation.value=answer.value;}",
                "mutation.failure=answer.failure||null;if(success)mutation.value=answer.value;",
            ),
            (",waiting:[...m.waiting]", ""),
            (
                "m.pending=!!(m.active.length||m.waiting.length);",
                "m.pending=!!m.active.length;",
            ),
            (
                "if(mutations.some(m=>Number.isFinite(m.due)||Number.isFinite(m.next)))",
                "if(mutations.some(m=>Number.isFinite(m.due)))",
            ),
            (
                "for(const m of mutations){m.waiting=[];m.due=m.next=Infinity;}",
                "for(const m of mutations)m.due=Infinity;",
            ),
        ] {
            runtime = runtime.replace(from, to);
        }
    }

    // 3. Drop legacy `scalar`/`array`/`field` helpers when `$scalar`/`$array`/`$record` are used instead.
    if !runtime.contains("scalar(") || runtime.matches("scalar(").count() == 1 {
        runtime = runtime.replace(
            "function scalar(value,type){if(typeof value!==type||(type==='number'&&!Number.isFinite(value)))throw Error('expected '+type+', got '+(value===null?'null':typeof value));return value;}",
            "",
        );
    }
    if !runtime.contains("array(") || runtime.matches("array(").count() == 1 {
        runtime = runtime.replace(
            "function array(value){if(!Array.isArray(value))throw Error('expected list, got '+typeof value);return value;}",
            "",
        );
    }
    if !runtime.contains("field(") || runtime.matches("field(").count() == 1 {
        runtime = runtime.replace(
            "function field(value,name,decode){if(!value||typeof value!=='object'||Array.isArray(value))throw Error('expected an object, got '+(Array.isArray(value)?'an array':value===null?'null':typeof value));if(!Object.hasOwn(value,name))throw Error('field `'+name+'` is missing');try{return decode(value[name]);}catch(error){throw Error('field `'+name+'`: '+error.message);}}",
            "",
        );
    }

    // 4. Specialize `each` (flat loop without per-row flatMap closure) on release
    // non-tabbed single-session builds.
    if !development
        && (plan.facts.tx_split || (!crate::routes::visit_state(plan) && plan.nodes.len() >= 48))
    {
        runtime = runtime.replace(
            "function each(rows,key,emit,site){const counts=new Map();return rows.flatMap(v=>{const id=JSON.stringify(key(v,site)),ordinal=counts.get(id)||0;counts.set(id,ordinal+1);return emit(v,id+':'+ordinal,site);});}",
            "function each(rows,key,emit,site){const counts=new Map(),out=[];for(let i=0;i<rows.length;i++){const v=rows[i],id=JSON.stringify(key(v,site)),o=counts.get(id)||0;counts.set(id,o+1);const r=emit(v,id+':'+o,site);for(let j=0;j<r.length;j++)out.push(r[j]);}return out;}",
        );
    }

    runtime
}

/// Remove the unused `function adopt(parent,rows){...}` declaration when `coldPatch`
/// handles cold boot without an early-press fallback path.
fn strip_adopt_fn(runtime: &mut String) {
    const HEAD: &str = "function adopt(parent,rows){";
    let Some(start) = runtime.find(HEAD) else {
        return;
    };
    let bytes = runtime.as_bytes();
    let mut depth = 0i32;
    let mut in_str: Option<u8> = None;
    let mut escape = false;
    let mut i = start + HEAD.len() - 1;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == q {
                in_str = None;
            }
        } else {
            match b {
                b'\'' | b'"' | b'`' => in_str = Some(b),
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        runtime.replace_range(start..=i, "");
                        return;
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
}

/// Slot writes invalidate pending work only when the plan declares mutations.
pub(crate) fn apply_write(plan: &Plan, development: bool) -> &'static str {
    if plan.mutations.is_empty() {
        "function applyWrite(i,v){const a=read();a[i]=v;restore(a);}"
    } else if newest_only_no_resources(plan, development) {
        "function applyWrite(i,v){const a=read();a[i]=v;restore(a);if(writes[i]>=0){const m=mutations[writes[i]];m.failure=null;m.active=[];}}"
    } else if no_resources(plan, development) {
        "function applyWrite(i,v){const a=read();a[i]=v;restore(a);if(writes[i]>=0){const m=mutations[writes[i]];m.failure=null;if(m.mode==='newest')m.active=[];}}"
    } else {
        "function applyWrite(i,v){const a=read();a[i]=v;restore(a);if(writes[i]>=0){const m=mutations[writes[i]];m.failure=null;if(m.mode==='newest'){if(m.active.length)ended.add(writes[i]);m.active=[];}}}"
    }
}

/// Emit one mutation row literal (compact form when `newest_only_no_resources`).
pub(crate) fn mutation_row(
    plan: &Plan,
    development: bool,
    row: &exact_plan::MutationsRow,
    slot: usize,
    then_fn: &str,
    dec: &str,
) -> String {
    if newest_only_no_resources(plan, development) {
        format!(
            "{{get value(){{return s{slot}}},set value(v){{s{slot}=v}},pending:false,failure:null,active:[],then:{then_fn},due:Infinity,decode:v=>{dec}}},",
        )
    } else {
        let refresh = &plan.mutation_refreshes
            [row.refreshes.start as usize..(row.refreshes.start + row.refreshes.len) as usize];
        let mode = crate::resource::quote(match row.mode {
            exact_plan::MutationMode::Newest => "newest",
            exact_plan::MutationMode::Queue => "queue",
            _ => "parallel",
        });
        let refs = refresh
            .iter()
            .map(|r| r.resource.0.to_string())
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{get value(){{return s{slot}}},set value(v){{s{slot}=v}},mode:{mode},pending:false,failure:null,active:[],waiting:[],then:{then_fn},due:Infinity,next:Infinity,stalled:null,concluded:0,refresh:[{refs}],decode:v=>{dec}}},",
        )
    }
}

/// Emit single-pass settled cold activation boot code.
pub(crate) fn emit_cold_boot(
    js: &mut String,
    controls: &crate::control::Hooks,
    presses: bool,
    keep_hydration: bool,
) {
    if keep_hydration {
        js.push_str("const keptBoot=keptHasAny();if(keptBoot){coldPatch=true;try{patch(r,view());}finally{coldPatch=false;}turn(()=>{});}else{coldPatch=true;try{turn(()=>{});}finally{coldPatch=false;}}");
    } else {
        js.push_str("coldPatch=true;try{turn(()=>{});}finally{coldPatch=false;}");
    }
    controls.finish_adoption(js, presses, "verdict!=='Accepted'");
}

/// True when `plan` contains any `NodeType::List` with a `PropId::Virtualized` binding.
/// Unwindowed virtualized lists emit an empty `<div data-k="n..."></div>` placeholder at cold
/// SSR expecting boot `turn(()=>{})` to mount their rows, so `coldPatch` and `tx_lazy` must
/// not skip or defer initial list materialization.
pub(crate) fn has_virtualized_list(plan: &Plan) -> bool {
    plan.nodes.iter().any(|n| {
        n.node_type == exact_kernel_style::NodeType::List as u8
            && n.bindings.iter().any(|id| {
                let b = plan.binding(id);
                b.kind == exact_plan::BindingKind::Prop
                    && b.id == exact_kernel_style::PropId::Virtualized as u16
            })
    })
}

/// True when single-pass `coldPatch` activation applies to this cold transactional document.
/// Covers release `tx_split` documents as well as non-tabbed single-session release
/// documents large enough to amortize the positional adoption preamble.
#[allow(clippy::too_many_arguments)]
pub(crate) fn cold_patch_eligible(
    plan: &Plan,
    development: bool,
    restore_readers: bool,
    census: &crate::census::Census,
    focus: bool,
    retire: bool,
    split: bool,
    mode_sheet: bool,
    viewport_lists: bool,
) -> bool {
    let scope_ok = plan.facts.tx_split
        || (!census.split_regions && !crate::routes::visit_state(plan) && plan.nodes.len() >= 48);
    // A parameter shell or a path shared by several queries can open
    // with different row values from the ones in its static markup.
    let reads_url = !census.literal_regions
        && plan
            .facts
            .cold_region
            .as_ref()
            .is_some_and(|cold| cold.has_url);
    scope_ok
        && !plan.facts.route_options.client_shell
        && !development
        && !reads_url
        // Restored readers and queued gestures bind to the original nodes during adoption.
        && !restore_readers
        && !crate::resource::sources::platforms(plan)
        && !focus
        // Repeated controls need the runtime instance IDs and references before
        // a dialog command can address them. Cold adoption skips those writes.
        && !crate::projection::nodes::scoped_ids(plan)
        && !retire
        && !census.list_windows.enabled()
        && !has_virtualized_list(plan)
        && !census.mode_children
        && !split
        && !plan.facts.drawings.enabled()
        && !plan.facts.worlds.enabled()
        && !plan.facts.modules.enabled()
        && !plan.facts.motion.enabled()
        && !plan.facts.media.enabled()
        && !mode_sheet
        && !viewport_lists
        && !crate::web_persist::has_persisted_slots(plan)
        && !crate::leaf_updates::enabled(plan)
}

/// True when node `id` in a cold `tx_split` document is a maximal static-pure subtree whose
/// entire ancestry from the cold route root is unconditionally mounted.
/// Never fires inside `regions/<hash>.js` sibling/constructible templates (`region_template`).
pub(crate) fn is_unconditional_static_keep(
    plan: &Plan,
    id: usize,
    development: bool,
    region_template: bool,
) -> bool {
    if !plan.facts.tx_split || development || region_template || !plan.resources.is_empty() {
        return false;
    }
    let node = plan.node(exact_plan::NodesId(id as u32));
    // Never elide the root node itself (carries navigate handler and route outlet).
    if node.parent.is_none() && node.arm.is_none() {
        return false;
    }
    // 1. Verify entire ancestry from cold route root is unconditionally mounted
    // (only baked route arms allowed; never inside dynamic When/Match/Each).
    let mut cur_parent = node.parent;
    let mut cur_arm = node.arm;
    loop {
        if let Some(arm_id) = cur_arm {
            let region_id = plan.arm(arm_id).region;
            if plan.route_arm(region_id.0).is_none() {
                return false;
            }
            let region = plan.region(region_id);
            cur_parent = region.parent;
            cur_arm = region.arm;
        } else if let Some(p_id) = cur_parent {
            let p = plan.node(p_id);
            cur_parent = p.parent;
            cur_arm = p.arm;
        } else {
            break;
        }
    }
    // 2. Verify entire subtree below `id` is static-pure (no state/resource/mutation reads,
    // no handlers, no controls, no <head> metadata, no dynamic regions).
    subtree_static_pure(plan, id, false)
}

fn only_reads_route_name(plan: &Plan, code: exact_plan::Code, router: u64) -> bool {
    use exact_plan::bytecode::{instructions, Instruction};
    use exact_plan::{Opcode, Stdlib};
    let is_router = |op: Instruction| op.op == Opcode::LoadSlot && op.args[0] == router;
    let is_top = |op: Instruction| op.op == Opcode::Call && op.args[0] == Stdlib::Top as u64;
    let is_name = |op: Instruction| op.op == Opcode::Field && op.args[0] == 1;
    let mut pending = vec![code];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(body) = pending.pop() {
        if !seen.insert((body.offset, body.len)) {
            continue;
        }
        let Ok(list) = instructions(plan.code(body)).collect::<Result<Vec<_>, _>>() else {
            return false;
        };
        let mut ops = list.into_iter().peekable();
        while let Some(op) = ops.next() {
            if is_router(op) && !(ops.next().is_some_and(is_top) && ops.next().is_some_and(is_name))
            {
                return false;
            }
            if op.op == Opcode::LoadDerive {
                let dbody = plan.derives[op.args[0] as usize].body;
                let Ok(dlist) = instructions(plan.code(dbody)).collect::<Result<Vec<_>, _>>()
                else {
                    return false;
                };
                let mut dops = dlist.into_iter();
                let projects_name = ops.peek().copied().is_some_and(is_name)
                    && dops.next().is_some_and(is_router)
                    && dops.next().is_some_and(is_top)
                    && dops.next().is_some_and(|i| i.op == Opcode::Return);
                if !projects_name {
                    pending.push(dbody);
                }
            }
        }
    }
    true
}

/// True when an included `Each` region on the currently selected cold route reads mutable
/// state or derives (not pure static build-time data), indicating an interactive collection
/// view that benefits from eager 0-RTT inline activation.
pub(crate) fn has_reactive_each(plan: &Plan) -> bool {
    plan.regions.iter().any(|r| {
        r.kind == exact_plan::RegionKind::Each
            && crate::regions::included(plan, r.parent, r.arm)
            && !expr_pure_static(plan, r.subject, true)
    })
}

pub(crate) fn expr_pure_static(
    plan: &Plan,
    code: exact_plan::Code,
    allow_local_item: bool,
) -> bool {
    use exact_plan::{Opcode, Stdlib};
    let router = plan.router.map(|r| u64::from(r.0));
    let mut reads_router = false;
    let ok = crate::active::walk(plan, vec![code]).iter().all(|ins| {
        if ins.op == Opcode::LoadSlot && Some(ins.args[0]) == router {
            reads_router = true;
            return plan.facts.route_arms.is_some();
        }
        let disallowed_op = matches!(
            ins.op,
            Opcode::LoadSlot
                | Opcode::PendingMutation
                | Opcode::FailedMutation
                | Opcode::FailureMutation
        ) || ins
            .op
            .operands()
            .contains(&exact_plan::Operand::Idx("resources"))
            || (!allow_local_item
                && matches!(
                    ins.op,
                    Opcode::LoadItem | Opcode::LoadIndex | Opcode::LoadBound
                ));
        let disallowed_call = ins.op == Opcode::Call
            && matches!(
                Stdlib::from_wire(ins.args[0] as u8),
                Some(
                    Stdlib::PerformanceNow
                        | Stdlib::SearchParam
                        | Stdlib::Fragment
                        | Stdlib::SharedFiles
                        | Stdlib::Frame
                        | Stdlib::Measure
                        | Stdlib::RangeFrame
                        | Stdlib::ElementFromPoint
                        | Stdlib::ElementsFromPoint
                        | Stdlib::QuerySelectorAll
                )
            );
        !disallowed_op && !disallowed_call
    });
    if !ok {
        return false;
    }
    if reads_router {
        return router.is_some_and(|r| only_reads_route_name(plan, code, r));
    }
    true
}

fn region_static_pure(plan: &Plan, reg_idx: usize, allow_local_item: bool) -> bool {
    let region = &plan.regions[reg_idx];
    if let Some(selected_arm_idx) = plan.route_arm(reg_idx as u32) {
        let Some(arm) = region.arms.iter().nth(selected_arm_idx) else {
            return true;
        };
        return arm_static_pure(plan, arm, allow_local_item);
    }
    match region.kind {
        exact_plan::RegionKind::Each => {
            if !expr_pure_static(plan, region.subject, allow_local_item)
                || !expr_pure_static(plan, region.key, true)
            {
                return false;
            }
            region
                .arms
                .iter()
                .all(|arm| arm_static_pure(plan, arm, true))
        }
        exact_plan::RegionKind::When | exact_plan::RegionKind::Match => {
            if !expr_pure_static(plan, region.subject, allow_local_item) {
                return false;
            }
            region
                .arms
                .iter()
                .all(|arm| arm_static_pure(plan, arm, allow_local_item))
        }
    }
}

fn arm_static_pure(plan: &Plan, arm: exact_plan::ArmsId, allow_local_item: bool) -> bool {
    for (child_id, _) in plan.nodes_at(None, Some(arm)) {
        if !subtree_static_pure(plan, child_id, allow_local_item) {
            return false;
        }
    }
    for (sub_idx, sub) in plan.regions.iter().enumerate() {
        if sub.parent.is_none()
            && sub.arm == Some(arm)
            && !region_static_pure(plan, sub_idx, allow_local_item)
        {
            return false;
        }
    }
    true
}

fn subtree_static_pure(plan: &Plan, id: usize, allow_local_item: bool) -> bool {
    use exact_kernel_style::NodeType;
    let node = plan.node(exact_plan::NodesId(id as u32));
    let node_id = exact_plan::NodesId(id as u32);
    if matches!(
        NodeType::from_wire(node.node_type),
        Some(
            NodeType::Head
                | NodeType::Canvas
                | NodeType::Control
                | NodeType::Video
                | NodeType::NativeView
        )
    ) {
        return false;
    }
    if node.handlers.len > 0 || crate::control::row_kind(plan, id, &node) != 0 {
        return false;
    }
    if crate::list_window::pitch(plan, node_id).is_some()
        || crate::mode::has_pin(plan, node_id)
        || crate::routes::split::pane(plan, id)
        || crate::resource::navigation_shell(plan, node_id)
    {
        return false;
    }
    if let Ok((tag, _)) = crate::projection::nodes::plan_element(plan, &node) {
        if matches!(tag.as_str(), "input" | "select" | "textarea" | "dialog") {
            return false;
        }
    } else {
        return false;
    }
    for b in node.bindings.iter() {
        if !expr_pure_static(plan, plan.binding(b).expr, allow_local_item) {
            return false;
        }
    }
    // Check all direct child nodes.
    for (child_id, _) in plan.nodes_at(Some(node_id), node.arm) {
        if !subtree_static_pure(plan, child_id, allow_local_item) {
            return false;
        }
    }
    // Check all direct child regions.
    for (reg_idx, region) in plan.regions.iter().enumerate() {
        if region.parent != Some(node_id) || region.arm != node.arm {
            continue;
        }
        if !region_static_pure(plan, reg_idx, allow_local_item) {
            return false;
        }
    }
    true
}

pub(crate) const TX_COLD_NAV_MARK: &str = "/*tx.cold.nav*/";

fn needs_boot_url_parse(plan: &Plan) -> bool {
    if crate::url_inputs::first_read(plan, true).is_some() {
        return true;
    }
    let mut codes = crate::regions::codes(plan);
    codes.extend(plan.derives.iter().map(|d| d.body));
    crate::active::walk(plan, codes).iter().any(|i| {
        i.op == exact_plan::Opcode::Call
            && matches!(
                exact_plan::Stdlib::from_wire(i.args[0] as u8),
                Some(exact_plan::Stdlib::SearchParam | exact_plan::Stdlib::Fragment)
            )
    })
}

/// True when a `tx_split` publication can defer navigation-only router machinery into
/// `regions/nav-<hash>.js` behind a synchronous `intercept()` shim.
pub(crate) fn defer_nav_eligible(
    plan: &Plan,
    development: bool,
    startup: bool,
    visit: bool,
    is_embed: bool,
    split: bool,
) -> bool {
    plan.facts.tx_split
        && !plan.facts.route_options.stack_hash
        && !development
        && !startup
        && !visit
        && !is_embed
        && !split
        && plan.resources.is_empty()
        && plan.route_guards.is_empty()
        && plan.redirects.is_empty()
        && plan.query_params.is_empty()
        && !needs_boot_url_parse(plan)
        && !crate::routes::codec::CodecSpec::from_plan(plan).has_typed_params()
        && !plan.routes.iter().any(|r| {
            plan.str(r.pattern).contains(':')
                && (r.parent.is_some() || plan.route_static_pages(r).is_none())
        })
}

/// Extract the exact `const scopeKey="...";` literal from the canonical `routes::session`.
fn extract_scope_key(full_session: &str) -> Result<&str, String> {
    let start = full_session
        .find("const scopeKey=")
        .ok_or("defer_nav: missing scopeKey")?;
    let end = full_session[start..]
        .find(';')
        .map(|off| start + off + 1)
        .ok_or("defer_nav: unterminated scopeKey")?;
    Ok(&full_session[start..end])
}

/// Emit the minimal inline cold route-session core (~1.1 KB raw / ~530 B br) that preserves
/// startup history restoration, `routeScope`, `routeTop()`, and cold `routeCommit()` while
/// deferring `routeURL`, `routeMove`, `route-scroll`, and `route-focus` to `regions/nav-<hash>.js`.
pub(crate) fn cold_nav_core(plan: &Plan, full_session: &str) -> Result<String, String> {
    let scope_key = extract_scope_key(full_session)?;
    let expanded = crate::routes::expanded(plan);
    let tabs_helpers = if expanded {
        let mut idx_entries = Vec::new();
        let mut n = 0usize;
        for row in &plan.routes {
            if !row.notfound && row.parent.is_none() {
                idx_entries.push(format!(
                    "{}:{n}",
                    crate::resource::quote(plan.str(row.name))
                ));
                n += 1;
            }
        }
        format!(
            "const routeTabIndex={{{}}};\
const routeTab=(t,k)=>{{const i=routeTabIndex[k];return i!==undefined&&t[i]?.[0]===k?t[i]:t.find(x=>x[0]===k);}};\
function routeShape(v){{return Object.defineProperties(v,{{stack:{{get(){{return routeTab(this.tabs,this.tab)?.[1]||[];}},set(x){{routeTab(this.tabs,this.tab)[1]=x;}},enumerable:true}},0:{{get(){{return this.tab;}}}},1:{{get(){{return this.tabs;}}}},2:{{get(){{return this.next;}}}}}});}}",
            idx_entries.join(",")
        )
    } else {
        String::new()
    };
    let restore_router = if expanded {
        "routeShape(start.router)"
    } else {
        "start.router"
    };
    let url_encode = if plan
        .routes
        .iter()
        .any(|r| plan.str(r.pattern).contains(':'))
    {
        include_str!("route-url-encode.js").trim()
    } else {
        ""
    };
    Ok(format!(
        "{scope_key}{url_encode}{tabs_helpers}\
const navigation=globalThis.navigation||{{currentEntry:{{key:'0',index:0,getState:()=>history.state}},entries(){{return[this.currentEntry]}},updateCurrentEntry(o){{history.replaceState(o.state,'')}},addEventListener(t,f){{t=='currententrychange'&&addEventListener('popstate',()=>f({{navigationType:'traverse'}}))}},removeEventListener(){{}},traverseTo(){{}}}};\
const historyEntry=()=>navigation.currentEntry;\
let record,writing,published,traversing,publishing=0,navMod,navLoad,routeMove,routeCommitFn,routeScrollRestore;\
let routeHref=r=>{{if(typeof r!='string'||/\\p{{Cc}}/u.test(r)||(r=r.replace(/^ +| +$/g,''),/^[/\\\\]{{2}}|^(?!(?:https?|mailto|tel):)[^/?#\\\\:]*:/i.test(r)))throw Error('Unsafe href');return /^[/\\\\]/.test(r)?r.replace(/^[^?]*/,p=>p.replace(/\\\\/g,'/')):r;}};\
const current=()=>record??=readRecord();\
function readRecord(){{const s=historyEntry().getState();if(!s)return {{}};if(typeof s.scope==='string'&&s.scope.startsWith(scopeKey))return s;const {{scope,router,visitState,focus,focusVisit,focusFrame,scroll,kept,...host}}=s;return host;}}\
const routeAddress=()=>location.pathname+location.search;\
const start=current(),routeScope=start.scope||scopeKey+crypto.randomUUID();\
let nav={TX_COLD_NAV_MARK};\
if(start.router?.stack?.at(-1)?.[2]===routeAddress())nav={restore_router};\
if(start.scope){{const at=historyEntry().index;for(const e of navigation.entries()){{const s=e.index===at?start:e.getState();const next=s?.router?.next;if(s?.scope===routeScope&&next>nav.next)nav.next=next;}}}}\
const routeTop=()=>nav.stack.at(-1);\
function routeCommit(){{if(routeCommitFn)return routeCommitFn();publishing++;try{{if(publishing>1)return;if(!published){{const old=current(),state={{...old,scope:routeScope,router:nav}};delete state.kept;delete state.visitState;writing=true;try{{navigation.updateCurrentEntry({{state}});if(record===old)record=state;}}finally{{writing=false;}}}}published=nav;}}finally{{publishing--;}}}}"
    ))
}

/// Build the `visit[4]` positional parameter array literal matching `route-session.js`'s
/// `paramNames.map(n => params?.[n] || '')` for one cold document URL.
fn cold_visit_params(plan: &Plan, url: &str, param_names: &[String]) -> String {
    if param_names.is_empty() {
        return "[]".to_owned();
    }
    let matched = plan.route_table().matches(url);
    let values: Vec<&str> = param_names
        .iter()
        .map(|name| {
            matched
                .as_ref()
                .and_then(|m| m.params.get(name).map(String::as_str))
                .unwrap_or("")
        })
        .collect();
    crate::sanitize::escape_inline_script(&serde_json::to_string(&values).unwrap())
}

/// Emit the compile-time-baked initial `nav` expression for a specific cold route document.
pub(crate) fn cold_nav_init(plan: &Plan, route_name: &str, url: &str) -> Result<String, String> {
    let target_idx = plan
        .routes
        .iter()
        .position(|r| plan.str(r.name) == route_name)
        .ok_or_else(|| format!("defer_nav: unknown cold route {route_name}"))?;
    let q = crate::resource::quote;
    let param_names = crate::routes::codec::CodecSpec::from_plan(plan).param_names();
    let empty_params = if param_names.is_empty() {
        "[]".to_owned()
    } else {
        serde_json::to_string(&vec![""; param_names.len()]).unwrap()
    };
    let target_params = cold_visit_params(plan, url, &param_names);
    let first_root = plan
        .routes
        .iter()
        .position(|r| !r.notfound && r.parent.is_none())
        .ok_or("defer_nav: missing root route")?;
    let mut chain = vec![target_idx];
    let mut cur = &plan.routes[target_idx];
    if cur.notfound {
        chain.push(first_root);
    } else {
        while let Some(parent_id) = cur.parent {
            let p = parent_id.0 as usize;
            chain.push(p);
            cur = &plan.routes[p];
        }
    }
    chain.reverse();
    let root_idx = chain[0];
    let root_name = plan.str(plan.routes[root_idx].name);

    if crate::routes::expanded(plan) {
        let mut next_id = 0usize;
        let mut tabs_js = Vec::new();
        let mut tab_stacks: Vec<(usize, String, Vec<String>)> = Vec::new();
        for (idx, row) in plan.routes.iter().enumerate() {
            if !row.notfound && row.parent.is_none() {
                let name = plan.str(row.name);
                let (url, params) = if idx == target_idx {
                    ("routeAddress()".to_owned(), target_params.as_str())
                } else {
                    (q(plan.str(row.pattern)), empty_params.as_str())
                };
                let visit = format!("[{next_id},{},{url},{},{params},'']", q(name), q(name));
                next_id += 1;
                tab_stacks.push((idx, name.to_owned(), vec![visit]));
            }
        }
        if chain.len() > 1 {
            if let Some((_, _, stack)) = tab_stacks.iter_mut().find(|(idx, _, _)| *idx == root_idx)
            {
                for &c_idx in &chain[1..] {
                    let row = &plan.routes[c_idx];
                    let name = plan.str(row.name);
                    let (url, params) = if c_idx == target_idx {
                        ("routeAddress()".to_owned(), target_params.as_str())
                    } else {
                        (q(plan.str(row.pattern)), empty_params.as_str())
                    };
                    stack.push(format!(
                        "[{next_id},{},{url},{},{params},'']",
                        q(name),
                        q(root_name)
                    ));
                    next_id += 1;
                }
            }
        }
        for (_, name, stack) in tab_stacks {
            tabs_js.push(format!("[{},[{}]]", q(&name), stack.join(",")));
        }
        Ok(format!(
            "routeShape({{tabs:[{}],tab:{},next:{next_id}}})",
            tabs_js.join(","),
            q(root_name)
        ))
    } else {
        let mut stack_js = Vec::new();
        for (i, &c_idx) in chain.iter().enumerate() {
            let row = &plan.routes[c_idx];
            let name = plan.str(row.name);
            let (url, params) = if c_idx == target_idx {
                ("routeAddress()".to_owned(), target_params.as_str())
            } else {
                (q(plan.str(row.pattern)), empty_params.as_str())
            };
            stack_js.push(format!(
                "[{i},{},{url},{},{params},'']",
                q(name),
                q(root_name)
            ));
        }
        Ok(format!(
            "{{stack:[{}],next:{}}}",
            stack_js.join(","),
            chain.len()
        ))
    }
}

/// Emit the tiny inline synchronous `intercept()` + `currententrychange` shim for deferred
/// parallel loading of `regions/nav-<hash>.js` and destination/cold route chunks.
pub(crate) fn cold_nav_intercept(plan: &Plan) -> Result<String, String> {
    let authored = plan
        .handlers
        .iter()
        .any(|h| h.event == exact_plan::EventKind::Navigate);
    let action = if authored {
        "if(owner){owner._navigateRun({location:raw,stopPropagation(){}});return;}"
    } else {
        ""
    };
    let owner_expr = if authored {
        "let owner=anchor;while(owner&&!owner._navigateRun)owner=owner.parentElement;owner??=r.querySelector('[data-route-navigate]');"
    } else {
        "const owner=null;"
    };
    Ok(format!(
        "function routeInput(raw,owner){{{action}turn(()=>{{nav=routeMove('go',nav,raw)}});}}\
function regionRunLink(event,url,anchor){{{owner_expr}const guess=regionUrlMap[url.pathname];return (async()=>{{const seq=++regionNavSeq;traversing='link';try{{const [nm]=await Promise.all([loadNav(),guess?regionLoad(guess):null]);event.signal.throwIfAborted();if(seq!==regionNavSeq)return;await nm.handleLink(event,url,owner,seq);}}catch(error){{if(!event.signal.aborted)location.assign(event.destination.url);}}finally{{traversing=false;routeScrollRestore?.(false);}}}})();}}\
function regionEntryChange(e){{if(navMod)return navMod.onEntryChange(e);if(writing){{writing=false;return;}}record=null;if(e.navigationType!=='traverse')return;const seq=++regionNavSeq,guess=regionUrlMap[location.pathname];Promise.all([loadNav(),guess?regionLoad(guess):null]).then(([nm])=>{{if(seq===regionNavSeq&&!hidden)nm.onEntryChange(e);}},()=>{{if(seq===regionNavSeq&&!hidden)location.reload();}});}}\
navigation.addEventListener('navigate',event=>{{if(publishing||!r.isConnected||!event.canIntercept||event.hashChange||event.downloadRequest!==null||!['push','replace'].includes(event.navigationType))return;\
const anchor=event.sourceElement?.closest('a');if(anchor&&(anchor.hasAttribute('target')||anchor.hasAttribute('download')))return;\
const url=new URL(event.destination.url);if(url.origin!==location.origin)return;\
event.intercept({{focusReset:'manual',scroll:'manual',handler:()=>regionRunLink(event,url,anchor)}});\
}});\
navigation.addEventListener('currententrychange',regionEntryChange);"
    ))
}

/// Build the raw body of the shared deferred navigation module `regions/nav-<hash>.js` from
/// the canonical `routes::prelude` + `routes::session` output, stripping only declarations
/// already owned by `cold_nav_core` and assigning live router hooks back into the session context.
pub(crate) fn build_nav_module(plan: &Plan) -> Result<String, String> {
    let prelude = crate::routes::prelude(plan, true, false);
    let full = crate::routes::session(
        plan,
        no_delivery_routed(plan, false, false),
        false,
        false,
        (false, false),
    )?;
    // 1. Slice [0 .. const scopeKey=) from `full` (usually empty when prelude is separate)
    // and prepend the full URL codec prelude (`routeURL`, `routeRows`, `urlDecode`, `urlEncode`).
    let sk_pos = full
        .find("const scopeKey=")
        .ok_or("nav_module: missing scopeKey")?;
    let codec_part = format!("{prelude}{}", &full[..sk_pos]);

    // 2. Slice [function routeMove( .. let nav=) -> routeMove (+ routeAncestor if any).
    let rm_pos = full[sk_pos..]
        .find("function routeMove(")
        .map(|o| sk_pos + o)
        .ok_or("nav_module: missing routeMove")?;
    let ln_pos = full[rm_pos..]
        .find("let nav=")
        .map(|o| rm_pos + o)
        .ok_or("nav_module: missing let nav")?;
    let move_part = full[rm_pos..ln_pos].replacen("function routeMove(", "function _routeMove(", 1);

    // 3. Preserve native-pop locals (`entry,pending;const requests=new Map();`) and
    // scroll locals (`foreign,fresh={};`) without redeclaring shared cold_nav_core variables.
    let wr_pos = full[ln_pos..]
        .find("function writeRecord(")
        .map(|o| ln_pos + o)
        .ok_or("nav_module: missing writeRecord")?;
    let mid_decls = &full[ln_pos..wr_pos];
    let mut local_decls = String::new();
    if mid_decls.contains("const requests=new Map();") {
        local_decls.push_str("let entry,pending;const requests=new Map();");
    }
    if mid_decls.contains("foreign,fresh={}") {
        local_decls.push_str("let foreign,fresh={};");
    }

    // 4. Slice [function writeRecord( .. const start=current(), / const routeAddress=) -> writeRecord.
    let ra_pos = full[wr_pos..]
        .find("const start=current(),")
        .or_else(|| full[wr_pos..].find("const routeAddress="))
        .map(|o| wr_pos + o)
        .ok_or("nav_module: missing routeAddress")?;
    let write_record_part = &full[wr_pos..ra_pos];

    // 5. Slice [function stamp( .. try{...const d=routeURL() -> stamp.
    let st_pos = full[ra_pos..]
        .find("function stamp(")
        .map(|o| ra_pos + o)
        .ok_or("nav_module: missing stamp")?;
    let try_pos = full[st_pos..]
        .find("try{const d=routeURL(")
        .or_else(|| full[st_pos..].find("try{\n  const d=routeURL("))
        .map(|o| st_pos + o)
        .ok_or("nav_module: missing boot try")?;
    let stamp_part = &full[st_pos..try_pos];

    // 6. Slice [function routeFocus( .. end) -> focus, scroll, commit, pop, entrychange, pageshow.
    let rf_pos = full[try_pos..]
        .find("function routeFocus(")
        .map(|o| try_pos + o)
        .ok_or("nav_module: missing routeFocus")?;
    let mut tail_part = full[rf_pos..].to_owned();
    tail_part = events::replace_once(
        &tail_part,
        "function routeCommit(){",
        "function _routeCommit(){",
    )?;
    // Remove dead `function routeGates(){forced.clear();}` (no resources on defer_nav).
    tail_part = tail_part.replace("function routeGates(){forced.clear();}", "");
    // Convert `navigation.addEventListener('currententrychange',(...)=>{...});addEventListener('pageshow'`
    // into `const onEntryChange=(...)=>{...};addEventListener('pageshow'`.
    tail_part = events::replace_once(
        &tail_part,
        "navigation.addEventListener('currententrychange',(",
        "const onEntryChange=(",
    )?;
    tail_part = events::replace_once(
        &tail_part,
        "});addEventListener('pageshow'",
        "};addEventListener('pageshow'",
    )?;
    // Use local `_routeMove` inside `onEntryChange` and elsewhere in nav module.
    tail_part = tail_part.replace("routeMove(", "_routeMove(");

    let scroll_assign = if tail_part.contains("function routeScrollRestore(") {
        "routeScrollRestore=_routeScrollRestore;"
    } else {
        ""
    };
    if !scroll_assign.is_empty() {
        tail_part = tail_part.replace("routeScrollRestore(", "_routeScrollRestore(");
    }

    let href_code = crate::routes::href_helper(plan)?.replacen(
        "function routeHref(",
        "function _routeHref(",
        1,
    );

    Ok(format!(
        "(()=>{{{codec_part}{local_decls}{move_part}{write_record_part}{stamp_part}{tail_part}{href_code}\
routeMove=_routeMove;routeHref=_routeHref;routeCommitFn=_routeCommit;{scroll_assign}\
return {{async handleLink(event,url,owner,seq){{let destination;try{{destination=routeURL(url.pathname+url.search).url;}}catch(error){{event.preventDefault?.();routeInput(url.pathname+url.search,owner);return;}}const target=routeURL(destination).row.name;await regionLoad(target);event.signal.throwIfAborted();if(seq!==regionNavSeq)return;routeInput(destination,owner);}},onEntryChange}};}})()"
    ))
}

/// Build the JSON literal mapping literal and small static-pages route URLs to route names
/// for 1-RTT parallel chunk discovery inside the inline `navigate` intercept shim.
pub(crate) fn literal_url_map_json(plan: &Plan) -> String {
    let mut map: std::collections::BTreeMap<String, &str> = std::collections::BTreeMap::new();
    for row in &plan.routes {
        if !row.notfound {
            let pat = plan.str(row.pattern);
            let name = plan.str(row.name);
            if !pat.contains(':') {
                map.insert(pat.to_owned(), name);
            } else if let Ok(docs) = crate::static_pages::expand_route_documents(plan, row) {
                if docs.len() <= 32 {
                    for (url, _) in docs {
                        map.insert(url, name);
                    }
                }
            }
        }
    }
    crate::sanitize::escape_inline_script(&serde_json::to_string(&map).unwrap())
}

/// Tree-shake unused top-level fields of folded constant record derives (e.g., `data` tables)
/// strictly for the route selected in `plan.facts.route_arms`.
///
/// Only prunes a folded derive `id` when every reachable bytecode occurrence of `LoadDerive(id)`
/// in the route's active non-folded closure is immediately followed by `Opcode::Field(idx)`.
/// Unused field slots are replaced with `0` so every live field index stays unchanged.
pub(crate) fn prune_constant_record_fields(
    plan: &Plan,
    runner: &exact_core_engine::DevStyleSnapshot,
    folded: &mut std::collections::BTreeMap<u32, String>,
    js_value: fn(&exact_plan::Value) -> Option<String>,
) {
    if !plan.facts.tx_split || plan.facts.route_arms.is_none() || folded.is_empty() {
        return;
    }
    let mut queue = crate::regions::codes(plan);
    queue.extend(plan.slots.iter().map(|s| s.init));
    queue.extend(
        plan.mutations
            .iter()
            .filter_map(|m| m.then)
            .map(|a| plan.action(a).body),
    );
    for r in &plan.resources {
        queue.extend(crate::active::resource_inputs(plan, r));
    }
    for t in &plan.timers {
        queue.extend([t.gate, t.key, plan.action(t.action).body]);
    }
    for d in &plan.derives {
        if d.owner.is_none() && crate::derive::validation_candidate(plan, d.body) {
            queue.push(d.body);
        }
    }

    let mut seen_derives = std::collections::BTreeSet::new();
    let mut used_fields: std::collections::BTreeMap<u32, std::collections::BTreeSet<usize>> =
        std::collections::BTreeMap::new();
    let mut escaped = std::collections::BTreeSet::new();
    let mut cursor = 0usize;
    while cursor < queue.len() {
        let code = queue[cursor];
        cursor += 1;
        let Ok(ops) =
            exact_plan::bytecode::instructions(plan.code(code)).collect::<Result<Vec<_>, _>>()
        else {
            return;
        };
        for (idx, ins) in ops.iter().enumerate() {
            if ins.op != exact_plan::Opcode::LoadDerive {
                continue;
            }
            let did = ins.args[0] as u32;
            if folded.contains_key(&did) {
                match ops.get(idx + 1) {
                    Some(next) if next.op == exact_plan::Opcode::Field => {
                        used_fields
                            .entry(did)
                            .or_default()
                            .insert(next.args[0] as usize);
                    }
                    _ => {
                        escaped.insert(did);
                    }
                }
            } else if seen_derives.insert(did) {
                if let Some(d) = plan.derives.get(did as usize) {
                    queue.push(d.body);
                }
            }
        }
    }

    let ids: Vec<u32> = folded.keys().copied().collect();
    for did in ids {
        if escaped.contains(&did) {
            continue;
        }
        let Some(used) = used_fields.get(&did) else {
            continue;
        };
        if used.is_empty() {
            continue;
        }
        let name = plan.str(plan.derives[did as usize].name);
        let Some(exact_plan::Value::Record(fields)) = runner.derive(name) else {
            continue;
        };
        if fields.len() < 2 || used.len() >= fields.len() {
            continue;
        }
        let pruned = exact_plan::Value::Record(
            fields
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    if used.contains(&i) {
                        v.clone()
                    } else {
                        exact_plan::Value::Number(0.0)
                    }
                })
                .collect(),
        );
        if let Some(lit) = js_value(&pruned) {
            if folded.get(&did).is_some_and(|prev| lit.len() < prev.len()) {
                folded.insert(did, lit);
            }
        }
    }
}

/// True when sibling mutation bodies (request builders, JSON decoders, `then` continuations)
/// can be hoisted out of cold `tx_split` documents into sibling `regions/<hash>.js` chunks
/// while keeping the complete root slot table and stub `mutations[]` rows intact.
pub(crate) fn hoist_mutations_eligible(plan: &Plan, development: bool) -> bool {
    plan.facts.tx_split
        && newest_only_no_resources(plan, development)
        && plan.facts.route_arms.is_some()
        && plan.mutations.len() > 1
}

/// Compute `(reachable_mutations, reachable_fetches, mutation_fetch_pairs)` reachable from the
/// currently selected route (`plan.facts.route_arms`) including transitive `mutation.then` sends.
pub(crate) fn route_mutations(
    plan: &Plan,
) -> (
    std::collections::BTreeSet<usize>,
    std::collections::BTreeSet<usize>,
    std::collections::BTreeMap<usize, usize>,
) {
    use exact_plan::Opcode;
    use std::collections::{BTreeMap, BTreeSet};
    let mut queue = crate::regions::codes(plan);
    for timer in &plan.timers {
        queue.push(plan.action(timer.action).body);
    }
    let mut muts = BTreeSet::new();
    let mut fetches = BTreeSet::new();
    let mut pairs = BTreeMap::new();
    while !queue.is_empty() {
        let batch = std::mem::take(&mut queue);
        for ins in crate::active::walk(plan, batch) {
            if ins.op == Opcode::Send {
                let m = ins.args[0] as usize;
                let name = plan.str(exact_plan::StrId(ins.args[1] as u32));
                if let Some(f_idx) = plan
                    .fetches
                    .iter()
                    .position(|f| plan.str(plan.sources[f.source.0 as usize].name) == name)
                {
                    fetches.insert(f_idx);
                    pairs.insert(m, f_idx);
                }
                if muts.insert(m) {
                    if let Some(then_id) = plan.mutations[m].then {
                        queue.push(plan.action(then_id).body);
                    }
                }
            }
        }
    }
    (muts, fetches, pairs)
}

pub(crate) const TX_NAV_HANDLER: &str = concat!(
    "async handler(){const seq=++regionNavSeq;traversing='link';try{",
    "await regionLoad(routeURL(destination).row.name);",
    "event.signal.throwIfAborted();if(seq!==regionNavSeq)return;",
    "routeInput(destination,owner);",
    "}catch(error){if(!event.signal.aborted)location.assign(event.destination.url);}",
    "finally{traversing=false;",
);

/// Emit `const sources=[...],resources=[...],mutations=[...` tables, applying
/// sibling-mutation hoisting on eligible cold `tx_split` documents.
/// Returns `true` if any resource uses reply sources.
pub(crate) fn emit_source_tables(
    plan: &Plan,
    development: bool,
    reached: &[u32],
    page: &crate::projection::Page,
    census: &mut crate::census::Census,
    js: &mut String,
) -> Result<bool, String> {
    if hoist_mutations_eligible(plan, development) {
        emit_hoisted_mutations(plan, development, reached, page, census, js)?;
        return Ok(false);
    }
    let mut reply_source = false;
    js.push_str("const sources=[");
    for (index, f) in plan.fetches.iter().enumerate() {
        if page.request_head.sources.contains(&index) {
            js.push_str(&format!("formatters[{index}]"));
        } else {
            js.push_str(&crate::admission::auth::factory(
                plan,
                f,
                crate::mutation::request(plan, f)?,
            ));
        }
        js.push(',');
    }
    js.push_str("],resources=[");
    for (i, row) in plan.resources.iter().enumerate() {
        let special = if let Some(page) = plan.pagination(exact_plan::ResourcesId(i as u32)) {
            reply_source |= !crate::app_data::esm::resource(plan, row);
            Some(crate::resource::sources::paginated_row(plan, page)?)
        } else if crate::resource::sources::platform(plan, row) {
            Some(crate::resource::sources::platform_row(plan, row)?)
        } else if crate::world::resource(plan, row) {
            Some(crate::world::resource_row(plan, row)?)
        } else if crate::modules::resource(plan, row) {
            reply_source = true;
            Some(crate::modules::local::resource_row(plan, row)?)
        } else if crate::app_data::esm::resource(plan, row) {
            Some(crate::app_data::esm::resource_row(plan, row)?)
        } else {
            None
        };
        if let Some(special) = special {
            js.push_str(&special);
            js.push(',');
            census.record(format!("resource {i}"), "script");
            continue;
        }
        reply_source = true;
        // Issue scalar and page requests in declaration order before item members.
        if crate::resource::sources::keyed(plan)
            && (plan.resource_pages.is_empty() || !row.each.is_empty())
        {
            js.push_str(&crate::resource::sources::keyed_row(plan, row)?);
            js.push(',');
            census.record(format!("resource {i}"), "script");
            continue;
        }
        let initial = crate::resource::sources::resource(plan, row)?;
        let source = plan
            .fetches
            .iter()
            .position(|f| plan.str(plan.sources[f.source.0 as usize].name) == plan.str(row.source))
            .ok_or("mutation refresh needs a declared source")?;
        let args = crate::resource::sources::arguments(plan, row)?;
        let request = if !plan.resource_pages.is_empty() {
            format!("inputs:()=>[{args}],request:args=>pageRequest({source},args)")
        } else {
            format!("request:()=>requestFor({source},[{args}])")
        };
        let gates = crate::resource::sources::gates(plan, row)?;
        js.push_str(&format!(
            "{{value:{},pending:false,failed:false,failure:null,active:null,gate:{},{request},decode:v=>{},source:{},origin:{}}},",
            initial,
            crate::mutation::resource_gate(&gates, &initial),
            crate::admission::auth::seen(
                plan,
                row,
                crate::resource::decode(
                    plan,
                    row.ty,
                    &crate::resource::sources::selected(plan, plan.fetches[source].pointer, "v"),
                    Some(plan.str(row.name))
                )?
            ),
            crate::resource::quote(plan.str(row.source)),
            crate::resource::quote(plan.str(plan.fetches[source].origin))
        ));
        let key = format!("resource {i}");
        if !census.drops(&key) {
            census.record(key, "script");
        }
    }
    js.push_str("],mutations=[");
    for (mutation_id, row) in plan.mutations.iter().enumerate() {
        let slot = reached
            .binary_search(&row.slot.0)
            .map_err(|_| "mutation slot")?;
        let then_fn = row
            .then
            .map(|id| {
                let body = census.action_expression(
                    plan,
                    id,
                    &crate::expr::Scope::default(),
                    &format!("mutation:{mutation_id}"),
                );
                format!("({})=>{{{body}}}", crate::window_mode::argument(plan))
            })
            .unwrap_or("null".into());
        let dec = crate::resource::decode(plan, row.ty, "v", Some(plan.str(row.name)))?;
        js.push_str(&mutation_row(plan, development, row, slot, &then_fn, &dec));
    }
    Ok(reply_source)
}

/// Emit `sources=[...]` and `mutations=[...]` for `tx_split` cold documents with optional
/// sibling-mutation body hoisting.
pub(crate) fn emit_hoisted_mutations(
    plan: &Plan,
    development: bool,
    reached: &[u32],
    page: &crate::projection::Page,
    census: &mut crate::census::Census,
    js: &mut String,
) -> Result<(), String> {
    let (reach_m, reach_f, _) = route_mutations(plan);
    js.push_str("const sources=[");
    for (index, f) in plan.fetches.iter().enumerate() {
        if !reach_f.contains(&index) {
            js.push_str("null,");
        } else if page.request_head.sources.contains(&index) {
            js.push_str(&format!("formatters[{index}],"));
        } else {
            js.push_str(&crate::admission::auth::factory(
                plan,
                f,
                crate::mutation::request(plan, f)?,
            ));
            js.push(',');
        }
    }
    js.push_str("],resources=[],mutations=[");
    for (mutation_id, row) in plan.mutations.iter().enumerate() {
        let slot = reached
            .binary_search(&row.slot.0)
            .map_err(|_| "mutation slot")?;
        if !reach_m.contains(&mutation_id) {
            js.push_str(&format!(
                "{{get value(){{return s{slot}}},set value(v){{s{slot}=v}},pending:false,failure:null,active:[],then:null,due:Infinity}},"
            ));
        } else {
            let then_fn = row
                .then
                .map(|id| {
                    let body = census.action_expression(
                        plan,
                        id,
                        &crate::expr::Scope::default(),
                        &format!("mutation:{mutation_id}"),
                    );
                    format!("({})=>{{{body}}}", crate::window_mode::argument(plan))
                })
                .unwrap_or("null".into());
            let dec = crate::resource::decode(plan, row.ty, "v", Some(plan.str(row.name)))?;
            js.push_str(&mutation_row(plan, development, row, slot, &then_fn, &dec));
        }
    }
    Ok(())
}

/// Emit `regionRegisterMutations(srcs, muts);` inside a sibling `regions/<hash>.js` module for
/// every source and mutation reachable from that route.
pub(crate) fn emit_sibling_mutation_registration(
    plan: &Plan,
    census: &mut crate::census::Census,
) -> Result<String, String> {
    if !newest_only_no_resources(plan, false) || plan.mutations.len() <= 1 {
        return Ok(String::new());
    }
    let (reach_m, reach_f, _) = route_mutations(plan);
    if reach_m.is_empty() && reach_f.is_empty() {
        return Ok(String::new());
    }
    let mut srcs = Vec::new();
    for fi in reach_f {
        let req_js = crate::admission::auth::factory(
            plan,
            &plan.fetches[fi],
            crate::mutation::request(plan, &plan.fetches[fi])?,
        );
        srcs.push(format!("[{fi},{req_js}]"));
    }
    let mut muts = Vec::new();
    for m in reach_m {
        let row = &plan.mutations[m];
        let dec = crate::resource::decode(plan, row.ty, "v", Some(plan.str(row.name)))?;
        let then_fn = row
            .then
            .map(|id| {
                let body = census.action_expression(
                    plan,
                    id,
                    &crate::expr::Scope::default(),
                    &format!("mutation:{m}"),
                );
                format!("({})=>{{{body}}}", crate::window_mode::argument(plan))
            })
            .unwrap_or("null".into());
        muts.push(format!("[{m},v=>{dec},{then_fn}]"));
    }
    Ok(format!(
        "regionRegisterMutations([{}],[{}]);",
        srcs.join(","),
        muts.join(",")
    ))
}

#[cfg(test)]
#[path = "tx_opt_tests.rs"]
mod tests;
