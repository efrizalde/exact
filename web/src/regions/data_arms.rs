//! The data split's route views (LLP 1191 D2.3): the view code one route alone draws moves
//! from the shared library into that route's module, so a document fetches it when it first
//! shows the route, and never before.
//!
//! A view selects a route's arm by name, `entry.name == "note"`, and the emitter records each
//! such conditional (`route_test`): no other comparison of a string with a route's name
//! selects anything. Every arm a route selects, with every top-level declaration of the
//! library that only those arms reach, moves into the route's module as `regionArm` when they
//! hold at least `ARM_BYTES`. The moved code reads the library through `$a`, the explicit
//! context of the bindings it reads (a getter, or the value of a hoisted function nothing
//! reassigns) and writes (a setter). The library keeps a stub of each arm's name, which draws
//! through the module once it is loaded.
//!
//! A turn whose view reaches a route not loaded yet is refused, its state put back, and run
//! again when the module arrives, unless a later visit has superseded it by then: any turn
//! that replaced the router's top entry, a push or a replace, loaded or deferred, a traversal
//! of the history, or any change of the URL. A failed fetch leaves
//! it refused (LLP 1177.022 I1), and the next turn that reaches the route fetches again. A
//! document's own routes are loaded before it activates, so its first view never waits.
use super::data_library::{accessor, read, splice, through};
use crate::plan::Plan;
use exact_plan::{ArmsId, NodesId, Opcode as O, RegionKind, Stdlib, StrId};
use std::collections::{BTreeMap, BTreeSet};

/// A route module's handle on the library.
const ARMS: &str = "$a";
/// How a route module that holds its view exports it.
pub(super) const ARM_EXPORT: &str = "export function regionArm($a){";
/// The library's read of the router's top entry, which every navigation replaces.
const VISIT: &str = "routeTop";
/// The least view code worth a fetch of its own.
pub(super) const ARM_BYTES: usize = 1_024;
const HEAD: &str = "function regionLibrary($c){";
/// The names the moved views add to the library and read from the runtime module.
const NAMES: [&str; 8] = [
    "regionTurn",
    "regionArm",
    "regionArms",
    "regionScope",
    "regionVisit",
    "regionEntry",
    "regionLoaded",
    "regionModule",
];

/// The route a `when` region's test selects by name: it compares a route entry's name with a
/// route's, `entry.name == "note"`, where the entry is the router's top, read directly or
/// through a derive, or the item of the `each` over the router's stack the region stands in,
/// at the depth the test reads it.
/// A comparison of any other value, a query among them, selects nothing.
pub(crate) fn route_test<'p>(plan: &'p Plan, region: usize) -> Option<&'p str> {
    let router = u64::from(plan.router?.0);
    let ops = |code| {
        exact_plan::bytecode::instructions(plan.code(code))
            .map(|i| i.ok().map(|i| (i.op, i.args[0])))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default()
    };
    let row = &plan.regions[region];
    let test = ops(row.subject);
    let [entry @ .., (O::Str, name), (O::Eq, _), (O::Return, _)] = test.as_slice() else {
        return None;
    };
    let name = plan.str(StrId(*name as u32));
    if !plan.routes.iter().any(|route| plan.str(route.name) == name) {
        return None;
    }
    #[cfg(test)]
    if plan.facts.publication_work.any_route_test {
        return Some(name);
    }
    let read = |f: Stdlib| [(O::LoadSlot, router), (O::Call, f as u64), (O::Return, 0)];
    let selects = match entry {
        [(O::LoadSlot, slot), (O::Call, f), (O::Field, 1)] => {
            *slot == router && *f == Stdlib::Top as u64
        }
        [(O::LoadDerive, d), (O::Field, 1)] => {
            let d = &plan.derives[*d as usize];
            d.owner.is_none() && ops(d.body) == read(Stdlib::Top)
        }
        [(O::LoadItem, depth), (O::Field, 1)] => {
            #[cfg(test)]
            if plan.facts.publication_work.item_frame_zero && *depth != 0 {
                return None;
            }
            frame(plan, row.parent, row.arm, *depth).is_some_and(|arm| {
                let region_id = plan.arm(arm).region;
                let each = &plan.regions[region_id.0 as usize];
                each.kind == RegionKind::Each
                    && (ops(each.subject) == read(Stdlib::Stack)
                        || crate::route_scroll::entry_tabs(plan, region_id).is_some())
            })
        }
        _ => false,
    };
    selects.then_some(name)
}

/// The arm `depth` frames out from what stands at `(parent, arm)`: each arm it stands in, by
/// way of the nodes between, is a frame. The `notfound` screen the compiler writes puts an
/// author's route branches in an arm of its own, one frame inside the `each` (LLP 1116.009 D2).
fn frame(
    plan: &Plan,
    mut parent: Option<NodesId>,
    mut arm: Option<ArmsId>,
    mut depth: u64,
) -> Option<ArmsId> {
    loop {
        match arm {
            Some(id) if depth == 0 => return Some(id),
            Some(id) => {
                depth -= 1;
                let region = &plan.regions[plan.arm(id).region.0 as usize];
                (parent, arm) = (region.parent, region.arm);
            }
            None => {
                let node = plan.node(parent?);
                (parent, arm) = (node.parent, node.arm);
            }
        }
    }
}

/// The statements reachable from `from`, entering no statement `stop` refuses after the first.
fn reach(
    edges: &[BTreeSet<usize>],
    from: &[usize],
    stop: impl Fn(usize) -> bool,
) -> BTreeSet<usize> {
    let (mut seen, mut pending): (BTreeSet<usize>, Vec<usize>) = (BTreeSet::new(), from.to_vec());
    while let Some(at) = pending.pop() {
        if !seen.insert(at) {
            continue;
        }
        pending.extend(edges[at].iter().filter(|&&to| !stop(to)));
    }
    seen
}

/// Whether `source` parses as a module.
fn parses(source: &str) -> Result<(), String> {
    let allocator = oxc_allocator::Allocator::default();
    let parsed = oxc_parser::Parser::new(&allocator, source, oxc_span::SourceType::mjs()).parse();
    match parsed.diagnostics.first() {
        Some(error) => Err(format!("A data split module does not parse: {error:?}")),
        None => Ok(()),
    }
}

/// Moves each route's view into its module, given each routed module by route name and the
/// conditionals the view emitted that select a route, and returns the library that remains.
/// Nothing moves when the library declares no `turn` to refuse with, or binds a name the move
/// needs.
pub(super) fn split(
    library: &str,
    modules: &mut BTreeMap<&str, String>,
    selectors: &BTreeMap<(String, String), String>,
) -> Result<String, String> {
    let body = library
        .strip_prefix(HEAD)
        .and_then(|rest| rest.strip_suffix('}'))
        .ok_or("The shared library does not open as one function")?;
    let a = read(&format!("export default function($c){{{body}}}"))?;
    let taken = |name: &str| a.symbols.contains(name) || a.globals.iter().any(|(g, _)| g == name);
    let turn = a
        .statements
        .iter()
        .position(|s| s.hoisted && s.names == ["turn"]);
    let Some(turn) = turn.filter(|_| {
        !a.bound["turn"].iter().any(|u| u.write)
            && a.statements.iter().any(|s| s.names == [VISIT])
            && !NAMES.iter().chain([&ARMS]).any(|n| taken(n))
    }) else {
        return Ok(library.to_owned());
    };
    let declares: BTreeMap<_, _> = a.declarations().collect();
    let references = a.references();
    let edges: Vec<BTreeSet<_>> = references
        .iter()
        .map(|uses| {
            uses.iter()
                .filter_map(|(n, _)| declares.get(n).copied())
                .collect()
        })
        .collect();
    // A route's arms are the top-level functions its recorded conditionals call, each called
    // nowhere else and selected for no other route.
    let mut callees: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut selected: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut sites: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    for d in &a.dispatches {
        let Some(route) = selectors.get(&(d.test.clone(), d.callee.clone())) else {
            continue;
        };
        callees.entry(route).or_default().insert(&d.callee);
        selected.entry(&d.callee).or_default().insert(route);
        sites.entry(&d.callee).or_default().insert(d.at);
    }
    let roots: BTreeMap<&str, Vec<usize>> = callees
        .iter()
        .filter(|(route, _)| modules.contains_key::<str>(route))
        .map(|(route, callees)| {
            let arms = callees.iter().filter_map(|callee| {
                let at = *declares.get(callee)?;
                let only = a.bound[*callee]
                    .iter()
                    .all(|u| sites[callee].contains(&u.at));
                (only && selected[callee].len() == 1 && a.statements[at].hoisted && at != turn)
                    .then_some(at)
            });
            (*route, arms.collect())
        })
        .filter(|(_, arms): &(&str, Vec<usize>)| !arms.is_empty())
        .collect();
    let arms: BTreeSet<usize> = roots.values().flatten().copied().collect();
    let entries: Vec<usize> = (0..a.statements.len())
        .filter(|&i| a.statements[i].names.is_empty())
        .collect();
    let base = reach(&edges, &entries, |i| arms.contains(&i));
    let reached: BTreeMap<&str, BTreeSet<usize>> = roots
        .iter()
        .map(|(route, at)| (*route, reach(&edges, at, |i| arms.contains(&i))))
        .collect();
    let (mut moved, mut stubs, mut context) = (BTreeSet::new(), BTreeMap::new(), BTreeMap::new());
    'routes: for (route, at) in &roots {
        let own: BTreeSet<usize> = reached[route]
            .iter()
            .copied()
            .filter(|i| !base.contains(i))
            .filter(|i| !reached.iter().any(|(r, set)| r != route && set.contains(i)))
            .filter(|&i| a.statements[i].hoisted || !a.statements[i].live)
            .collect();
        let bytes: usize = own
            .iter()
            .map(|&i| a.statements[i].end - a.statements[i].start)
            .sum();
        if bytes < ARM_BYTES {
            continue;
        }
        let mut reads = BTreeMap::new();
        let mut text = ARM_EXPORT.to_owned();
        for &i in &own {
            let s = &a.statements[i];
            let mut points = vec![];
            for &(name, u) in &references[i] {
                if declares.get(name).is_some_and(|d| own.contains(d)) {
                    continue;
                }
                if u.destructures {
                    continue 'routes;
                }
                *reads.entry(name.to_owned()).or_insert(false) |= u.write;
                points.extend(through(ARMS, name, u));
            }
            text.push_str(&splice(&a.source, s.start..s.end, &points, &[]));
            if !text.ends_with([';', '}']) {
                text.push(';');
            }
        }
        let names: Vec<&str> = at
            .iter()
            .map(|&i| a.statements[i].names[0].as_str())
            .collect();
        text.push_str(&format!("return{{{}}}}}", names.join(",")));
        let module = modules
            .get_mut::<str>(route)
            .expect("a route with an arm has a module");
        module.push_str(&text);
        parses(module)?;
        for (name, written) in reads {
            *context.entry(name).or_insert(false) |= written;
        }
        moved.extend(own);
        stubs.extend(at.iter().map(|&i| (i, *route)));
    }
    if stubs.is_empty() {
        return Ok(library.to_owned());
    }
    let fields: Vec<String> = context
        .iter()
        .map(|(name, written)| {
            let fixed = declares
                .get(name.as_str())
                .is_some_and(|&d| a.statements[d].hoisted)
                && !a.bound[name].iter().any(|u| u.write);
            match fixed {
                true => name.clone(),
                false => accessor((name, written)),
            }
        })
        .collect();
    let mut out = HEAD.to_owned();
    for (i, s) in a.statements.iter().enumerate() {
        if let Some(route) = stubs.get(&i) {
            out.push_str(&format!(
                "function {0}(...a){{return regionArm({1}).{0}(...a)}}",
                s.names[0],
                crate::resource::quote(route)
            ));
            continue;
        }
        if moved.contains(&i) {
            continue;
        }
        if i + 1 == a.statements.len() {
            out.push_str(concat!(
                "function turn(...a){const o=routeTop(),v=regionTurn(...a),p=v==='CommitRefused'&&turn.error?.regionPending;",
                "if(routeTop()!==o)regionVisit++;if(!p)return v;const t=++regionVisit,u=location.href,tr=traversing;regionEntry=historyEntry().key;",
                "p.then(()=>t===regionVisit&&u===location.href&&(tr?(traversing=tr,(()=>{try{turn(...a);}finally{traversing=false;}routeRestore();})()):turn(...a)),e=>console.error(e));return 'Deferred'}",
                "let regionScope,regionVisit=0,regionEntry;addEventListener('popstate',()=>{const k=historyEntry().key;if(!globalThis.navigation||k!==regionEntry){regionEntry=k;regionVisit++;}});",
                "const regionArms=new Map();",
                "function regionArm(name){let f=regionArms.get(name);if(!f){const m=regionLoaded.get(name);",
                "if(!m)throw{regionPending:regionModule(name)};",
            ));
            out.push_str(&format!(
                "regionArms.set(name,f=m.regionArm(regionScope??={{{}}}));}}return f}}",
                fields.join(",")
            ));
        }
        let text = a.text(s);
        match i == turn {
            true => out.push_str(
                &text
                    .strip_prefix("function turn(")
                    .map(|rest| format!("function regionTurn({rest}"))
                    .ok_or("The library's turn is not one function declaration")?,
            ),
            false => out.push_str(text),
        }
        if !out.ends_with([';', '}']) {
            out.push(';');
        }
    }
    out.push('}');
    parses(&out)?;
    Ok(out)
}

/// The routes whose module holds their view, in a publication's runtime.
#[cfg(test)]
pub(super) fn armed(runtime: &str) -> BTreeSet<String> {
    let stub = "(...a){return regionArm(\"";
    runtime
        .match_indices(stub)
        .map(|(at, _)| {
            let rest = &runtime[at + stub.len()..];
            rest[..rest.find('"').unwrap()].to_owned()
        })
        .collect()
}
