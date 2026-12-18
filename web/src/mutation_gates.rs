//! Which turns need a guard: reachable arithmetic, and resource gates that can feed themselves.
use super::*;

// Only reachable arithmetic can make a finite input non-finite.
pub(crate) fn guarded(plan: &Plan, root: Option<exact_plan::Code>) -> bool {
    match root {
        Some(code) => crate::derive::effects(plan, code).arithmetic,
        None => *plan.facts.guarded.get_or_init(|| arithmetic(plan)),
    }
}

fn arithmetic(plan: &Plan) -> bool {
    let mut codes = if plan.facts.route_arms.is_some() {
        crate::regions::codes(plan)
    } else {
        let mut roots: Vec<_> = plan.view_bindings().map(|b| b.expr).collect();
        roots.extend(plan.regions.iter().flat_map(|r| [r.subject, r.key]));
        for h in plan.view_handlers() {
            roots.extend(crate::active::handler_codes(plan, &h));
        }
        for a in plan.mutations.iter().filter_map(|m| m.then) {
            roots.push(plan.action(a).body);
        }
        for t in plan.timers.iter() {
            roots.extend([t.gate, t.key, plan.action(t.action).body]);
        }
        for r in &plan.resources {
            roots.extend(crate::active::resource_inputs(plan, r));
        }
        roots
    };
    for d in plan.derives.iter().filter(|d| d.owner.is_none()) {
        codes.push(d.body);
    }
    crate::derive::summarize(plan, codes).arithmetic
}

pub(crate) fn can_cycle_gates(plan: &Plan) -> bool {
    let codes: Vec<_> = plan
        .resources
        .iter()
        .flat_map(|r| crate::active::resource_inputs(plan, r))
        .collect();
    !codes.is_empty()
        && crate::active::walk(plan, codes).iter().any(|i| {
            i.op.operands()
                .contains(&exact_plan::Operand::Idx("resources"))
        })
}

pub(crate) fn guard_gates(plan: &Plan, runtime: String, keyed: bool) -> Checked<String> {
    if !can_cycle_gates(plan) {
        return Ok(runtime);
    }
    let (head_from, head_to, limit) = if keyed {
        (
            "let changed;\n  do{changed=false;",
            "let changed,passes=0,limit=resources.filter(r=>r.entries||r.platform).length;\n  do{changed=false;",
            "limit",
        )
    } else {
        (
            "let changed;do{changed=false;",
            "let changed,passes=0;do{changed=false;",
            "resources.length",
        )
    };
    let mut runtime = crate::active::events::replace_once(&runtime, head_from, head_to)?;
    if keyed && !plan.resource_pages.is_empty() {
        runtime = crate::active::events::replace_once(
            &runtime,
            "r.entries||r.platform",
            "r.entries||r.platform||r.pageLimit||r.inputs",
        )?;
    }
    crate::active::events::replace_once(
        &runtime,
        "}while(changed);",
        &format!(
            "if(changed&&++passes>{limit})throw Error('resource gate cycle');}}while(changed);"
        ),
    )
}

/// A resource row's `gate` property, called as its method. A component-owned
/// resource's second gate entry says whether its instance is mounted (LLP
/// 1191 S4b): while it is false the row shows `stand_in` again, as the
/// runner's does, so an instance mounted again shows none of the old one's
/// answer. Closing the gate already lets the request go. A row with one
/// entry, or none, keeps its arrow and its bytes.
pub(crate) fn resource_gate(gates: &[String], stand_in: &str) -> String {
    match gates {
        [gate, mounted] => {
            format!("function(){{if(!({mounted}))this.value={stand_in};return {gate}}}")
        }
        _ => format!("()=>{}", gates.first().map_or("true", String::as_str)),
    }
}

/// [`resource_gate`] for a family row of the keyed runtime, called as the
/// family's method with an entry's item. A mounted entry's family is never a
/// list (a lifted resource is refused one), so its one member is the row
/// that holds the answer, and the member shows `initial()` again while the
/// instance is unmounted. A row with one entry, or none, keeps its arrow.
pub(crate) fn keyed_gate(gates: &[String]) -> String {
    match gates {
        [gate, mounted] => format!(
            "function(p0){{if(!({mounted}))for(const i of this.members)resources[i].value=this.initial();return {gate}}}"
        ),
        _ => format!("p0=>{}", gates.first().map_or("true", String::as_str)),
    }
}

pub(crate) fn unread_router(plan: &Plan, router: exact_plan::SlotsId) -> bool {
    let mut codes = crate::regions::codes(plan);
    codes.extend(
        plan.slots
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != router.0 as usize)
            .map(|(_, slot)| slot.init),
    );
    codes.extend(
        plan.derives
            .iter()
            .filter(|derive| derive.owner.is_none())
            .map(|derive| derive.body),
    );
    !crate::active::walk(plan, codes).iter().any(|i| {
        matches!(i.op, Opcode::LoadSlot | Opcode::StoreSlot) && i.args[0] == u64::from(router.0)
    })
}

#[cfg(test)]
mod resource_gate_tests {
    use super::resource_gate;

    #[test]
    fn routed_pages_settle_later_dependencies_before_releasing_requests() {
        let source = r#"routes nav:
  home "/"
type Page = { after: string? }
component App:
  resource feed = read(cursor)
    pages cursor: string
    next p => p.after
    limit 3
    when current(other)
    as shape Page
  resource other = read(cursor)
    pages cursor: string
    next p => p.after
    limit 3
    as shape Page
  action load:
    refresh other
  view:
    input value=top(nav).url blur=load aria-label="Query"
"#;
        let gates = |source: &str| {
            let compiled = contract::compile(source).unwrap();
            let mut plan = crate::plan::Plan::new(&compiled);
            let runtime =
                crate::routes::session(&plan, false, false, false, (false, false)).unwrap();
            let start = runtime.find("function routeGates(){").unwrap();
            let tail = &runtime[start..];
            let end = tail.find("navigation.addEventListener(").unwrap();
            plan.facts.app_module.asset_path = "app.mjs".into();
            let commits = [false, true].map(|covered| {
                plan.facts.covered_regions.set(covered);
                crate::routes::commit_call(&plan, true)
            });
            (
                tail[..end].to_owned(),
                crate::app_data::esm::runtime(&plan),
                commits,
            )
        };
        let (dependent, app, [direct, covered]) = gates(source);
        let (independent, ..) = gates(&source.replace("    when current(other)\n", ""));
        assert!(!independent.contains("resource gate cycle"));
        let helpers = crate::resource::sources::page_helpers(false);
        let check = r#"
const forced=new Set();
let term=0;
const batch={pageLimit:3,request:c=>[term,c],next:v=>v[0]};
const other=pages({...batch,gate:()=>true,query:()=>[term]});
const feed=pages({...batch,gate:()=>other.current,query:()=>[other.current]});
const first={gate:()=>feed.current,request:()=>[]};
const resources=[first,feed,other];
routeGates();
pageAnswer(other,other.active,{value:['a']});routeGates();
pageAnswer(feed,feed.active,{value:['b']});routeGates();
pageDemand(1,'more');routeGates();
const tail=feed.active;
if(!first.active||!feed.current||!feed.pendingMore||tail.cursor!=='b')throw Error('tail setup');
term++;
routeGates();
if(first.active||feed.active||feed.current||feed.pendingMore||feed.count)throw Error('stale dependent');
pageAnswer(feed,tail,{value:['stale']});
if(feed.count||other.active.request[0]!==term)throw Error('stale answer');
const generation=other.generation;
forced.add(2);routeGates();
if(other.generation!==generation+1||!other.active.forced)throw Error('refresh replayed');
let error,cycles=0;
first.gate=()=>{if(++cycles>10)throw Error('unbounded gates');return !first.pending;};
try{routeGates();}catch(e){error=e.message;}
if(error!=='resource gate cycle')throw Error('unbounded gates');
"#;
        let plain = source[source.find("type Page").unwrap()..]
            .replace("top(nav).url", "feed.length.toString()");
        let compiled = contract::compile(&plain).unwrap();
        let mut plan = crate::plan::Plan::new(&compiled);
        plan.facts.app_module.asset_path = "app.mjs".into();
        let runtime = crate::resource::sources::wire(
            &plan,
            crate::mutation::full_transaction(),
            &Default::default(),
            false,
            false,
        )
        .unwrap();
        let runtime = crate::app_data::esm::wire(&plan, runtime, true).unwrap();
        let mut routed = crate::app_data::esm::wire_route_gates(dependent.clone(), true);
        let runtime = crate::resource::sources::order_gates(&plan, &mut routed, runtime).unwrap();
        let begin = runtime.find("function gates(){").unwrap();
        let end = runtime[begin..].find("function commitView(").unwrap();
        let plain_gates = format!("{app}{}", &runtime[begin..begin + end]);
        let app_gates = app + &routed;
        let app_check = r#"
const forced=new Set();
const moduleRow={appEsm:'read',gate:()=>true,pending:false,args:()=>[],decode:v=>v};
const feed=pages({pageLimit:3,gate:()=>moduleRow.pending,query:()=>[moduleRow.pending],request:()=>[]});
const resources=[feed,moduleRow];
routeGates();
if(!feed.active||$appPending.length!==1||moduleRow.seq!==1)throw Error('lost module request');
$appMod={read:()=>1};
forced.add(1);routeGates();
if(feed.active||$appPending.length||moduleRow.seq!==2)throw Error('module request replayed');
let pinned=true;
feed.gate=()=>pinned||moduleRow.pending;
feed.query=()=>[feed.gate()];
routeGates();
const head=feed.active;
pinned=false;
$appMod=null;
forced.add(1);routeGates();
if(!head||feed.active!==head||!moduleRow.pending)throw Error('transient module gate');
"#;
        // Blur re-evaluates the same gates before the first request can start.
        let blur = |call: &str| {
            format!("{app_check}
let cacheUndo=[], nested=false;
function routeCommit(){{nested=true;routeGates()}}
{call}
if(!nested||!cacheUndo||$appPending.length!==1||$appPending[0][1]!==moduleRow.seq)throw Error('lost module request');")
        };
        let stale = blur("routeCommit();");
        let plain_check = app_check.replace("routeGates()", "gates()");
        let mut script = String::new();
        for (code, body, expected) in [
            (&dependent, check, ""),
            (&independent, check, "stale dependent"),
            (&app_gates, blur(&covered).as_str(), ""),
            (&app_gates, blur(&direct).as_str(), ""),
            (&app_gates, &stale, "lost module request"),
            (&plain_gates, &plain_check, ""),
        ] {
            script.push_str(&format!(
                "{{let cause='';try{{(()=>{{{}{helpers}{code}{body}}})();}}catch(e){{cause=e.message;}}if(cause!=={expected:?})throw Error(cause);}}",
                crate::derive::equality()
            ));
        }
        let output = crate::tests::bun::run(&script);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn only_a_row_with_a_mount_entry_puts_its_stand_in_back() {
        assert_eq!(resource_gate(&[], "0"), "()=>true");
        assert_eq!(resource_gate(&["s0".into()], "0"), "()=>s0");
        let mounted = resource_gate(&["s0&&s1".into(), "s0".into()], "\"\"");
        assert_eq!(
            mounted,
            "function(){if(!(s0))this.value=\"\";return s0&&s1}"
        );
    }

    #[test]
    fn only_a_keyed_row_with_a_mount_entry_puts_its_members_back() {
        use super::keyed_gate;
        assert_eq!(keyed_gate(&[]), "p0=>true");
        assert_eq!(keyed_gate(&["s0".into()]), "p0=>s0");
        assert_eq!(
            keyed_gate(&["s0&&s1".into(), "s0".into()]),
            "function(p0){if(!(s0))for(const i of this.members)resources[i].value=this.initial();return s0&&s1}"
        );
    }
}
