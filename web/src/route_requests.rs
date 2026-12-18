//! The request started by the document is handed to the first accepted turn.
use crate::{active, mutation, plan::Plan, regions, resource::quote, resource::sources};
use exact_core_engine::DevStyleSnapshot;
use exact_plan::launch_set::{Launch as Term, LaunchSet};
use exact_plan::{RenderPolicy, TypeKind, Value};
use std::collections::BTreeSet;

const RETIRE_LAUNCH: &str = "launch.retire();launch=null;";

pub(crate) fn attach_launch(startup: bool) -> String {
    // Adoption pairs the root's children with view rows before the retirement microtask.
    const ATTACH: &str = "const launchScript=r.exactLaunchScript;delete r.exactLaunchScript;let launch=launchScript.exactLaunch;launchScript.remove();";
    const SHARE: &str = "const {routeRows,paramNames,routeURL,routePathname,urlEncode,encode,formatters,fetchRequest,requestArgs}=launch;";
    if startup {
        format!("{ATTACH}{SHARE}")
    } else {
        format!("{ATTACH}{SHARE}launch.attach();queueMicrotask(()=>{{{RETIRE_LAUNCH}}});")
    }
}

#[derive(Default)]
pub(crate) struct Launch {
    pub html: String,
    pub preconnect: String,
    pub sources: BTreeSet<usize>,
    constant: bool,
    pub eager: bool,
}

/// A constant launch and an adjacent inline turn can share one classic script.
/// The requests still start first. Split activations need their own script boundary.
pub(crate) fn join_constant_launch(
    page: &mut crate::projection::Page,
    census: &crate::census::Census,
) {
    if !page.request_head.constant
        || page.startup_boundary
        || page.activation_module
        || census.split_regions
        || census.tx_split
        || census.edit_scripts.is_some()
        || !page.shape_data.is_empty()
    {
        return;
    }
    if let (Some(launch), Some(turn)) = (
        page.request_head.html.strip_suffix("</script>"),
        page.activation.strip_prefix("<script>"),
    ) {
        page.activation = format!("{launch}{turn}");
        page.request_head.html.clear();
    }
}

/// Whether a resource may ask at the top route: one whose gate is not false there, a launch
/// row's or a refused resource's, or a refused resource whose gate the set could not read.
/// A gate is decided as the launch script decides it (`decide`).
pub(crate) fn initial_read(plan: &Plan, runner: &DevStyleSnapshot, set: &LaunchSet) -> bool {
    if plan.resources.is_empty() || !super::stateful(plan) {
        return false;
    }
    let Ok(Value::Record(entry)) = regions::top(runner) else {
        return false;
    };
    let Some(name) = entry.get(1).and_then(Value::as_str) else {
        return false;
    };
    let route = (plan.routes.iter()).position(|row| !row.notfound && plan.str(row.name) == name);
    let own = route.map(|route| own_params(plan.route_table(), route));
    let open = |gate: &Term| decide(gate, own.as_deref(), name).1 != Some(Value::Bool(false));
    (set.refused.iter()).any(|(_, _, gate)| gate.as_ref().is_none_or(open))
        || set.rows.iter().any(|row| open(&row.gate))
}

/// The launch script of a document: the launch set's rows, each sent where its gate holds at
/// the URL, and none when it sends no row (LLP 1162.000 D4).
pub(crate) fn document(
    plan: &Plan,
    runner: &DevStyleSnapshot,
    set: &LaunchSet,
    keep_headers: bool,
) -> Result<Launch, String> {
    // The paired lab check publishes the same fixture through the ordinary request path.
    #[cfg(debug_assertions)]
    if std::env::var_os("EXACT_ROUTE_REQUESTS_TEST_ORDINARY").is_some_and(|mode| mode == "1") {
        return Ok(Launch::default());
    }
    if plan.resources.is_empty()
        || !super::stateful(plan)
        || !super::enabled(plan)
        || sources::platforms(plan)
    {
        return Ok(Launch::default());
    }
    let Value::Record(entry) = regions::top(runner)? else {
        return Err("The early request needs a route entry".into());
    };
    let name = entry
        .get(1)
        .and_then(Value::as_str)
        .ok_or("The early request needs a route name")?;
    let Some(route) = (plan.routes.iter()).position(|row| entry_matches(plan, row, name)) else {
        return Ok(Launch::default());
    };
    // Guarded destinations suppress protected visit-owned fetches during Hold while
    // allowing R(guard) root auth resources to launch early at cold boot (`LLP 1212.001` D2).
    let mut guarded = None;
    for guard in plan
        .route_guards
        .iter()
        .filter(|g| g.route.0 as usize == route)
    {
        guarded
            .get_or_insert_with(BTreeSet::new)
            .extend(plan.route_guard_resources(guard));
    }
    let own = own_params(plan.route_table(), route);

    let draft = Plan::new(plan);
    let mut calls = String::new();
    let mut sources = BTreeSet::new();
    let mut origins = BTreeSet::new();
    let mut formatters = Vec::new();
    let mut needs_request_helpers = false;
    let mut early = false;
    let mut reads_route = false;
    let mut compares = false;
    // Page zero needs the settled query. Later requests must not overtake it.
    let first_page = plan
        .resource_pages
        .iter()
        .map(|p| p.resource.0 as usize)
        .min();
    for row in &set.rows {
        let (gate, value) = decide(&row.gate, Some(&own), name);
        let prepare = match value {
            Some(Value::Bool(false)) => continue,
            Some(Value::Bool(true)) => None,
            _ => Some(format!("({})?", js(&gate))),
        };
        let index = (plan.resources.iter())
            .position(|r| plan.str(r.name) == row.resource)
            .ok_or("A launch row names a resource")?;
        if first_page.is_some_and(|first| index >= first)
            || guarded
                .as_ref()
                .is_some_and(|allowed| !allowed.contains(&(index as u32)))
        {
            continue;
        }
        let (source, fetch) = (plan.fetches.iter().enumerate())
            .find(|(_, f)| plan.str(plan.sources[f.source.0 as usize].name) == row.source)
            .ok_or("A launch row names a declared source")?;
        let params = &plan.sources[fetch.source.0 as usize].params;
        let kinds = || {
            params
                .iter()
                .map(|p| plan.type_(plan.source_params[p.0 as usize].ty).kind)
        };
        if plan
            .fetch_parts(fetch.headers)
            .any(|(_, v)| v.contains('{'))
            || !matches!(plan.str(fetch.body), "" | "json" | "graphql")
            || kinds().any(|k| {
                !matches!(
                    k,
                    TypeKind::String
                        | TypeKind::Number
                        | TypeKind::Bool
                        | TypeKind::Record
                        | TypeKind::Option
                )
            })
        {
            return Ok(Launch::default());
        }
        needs_request_helpers |= sources::carried(plan, fetch);
        if origins.len() < 2
            && (row.origin.starts_with("https://") || row.origin.starts_with("http://"))
        {
            origins.insert(row.origin.clone());
        }
        // A declared source's `keep` is a native host's (LLP 1162.000 D2): the page asks as
        // it would without it.
        let selected = plan.resources[index].placeholder.is_none();
        let mut kinds = kinds();
        let args = row
            .args
            .iter()
            .map(|(_, arg)| js_for_kind(arg, kinds.next().unwrap_or(TypeKind::String)))
            .collect::<Vec<_>>()
            .join(",");
        let call = if selected {
            format!("start({index},{source},[{args}])")
        } else if plan.facts.development {
            format!("void (work.prepared++,formatters[{source}]([{args}]))")
        } else {
            format!("void formatters[{source}]([{args}])")
        };
        if sources.insert(source) {
            formatters.push(format!("{source}:{}", mutation::request(&draft, fetch)?));
        }
        early |= selected;
        compares |= selected && !row.args.is_empty();
        reads_route |=
            prepare.is_some() || row.args.iter().any(|(_, a)| !matches!(a, Term::Literal(_)));
        match prepare {
            Some(guard) => calls.push_str(&format!("{guard}{call}:null,")),
            None => calls.push_str(&format!("{call},")),
        }
    }
    if !early {
        return Ok(Launch::default());
    }

    let helpers = draft.facts.expr_helpers.get().definitions(false, false)?;
    let eager = !plan.facts.development && mutation::large_view(plan);
    let boot = launch_template(
        include_str!("route-request-launch.js"),
        plan.facts.development,
        compares,
        eager,
    )?;
    let (dev_cold, caught) = if plan.facts.development {
        ("||globalThis.exactSessionCold", "work.caught++")
    } else {
        ("", "")
    };
    // The launch script encodes arguments and shares its encoder, where the route table's URL
    // reading has none.
    let encoder = if super::prelude_encodes(plan) {
        ""
    } else {
        super::ROUTE_ENCODER.trim_end()
    };
    let definitions = super::url_prelude(plan) + encoder;
    let options = request_options(",referrer");
    let send = if eager {
        let response = response_body(RESPONSE, true, keep_headers)?;
        format!("return fetch(request.url,options){response};")
    } else {
        // Observe a rejection until adoption. Unclaimed requests never read the body.
        "const reply=fetch(request.url,options);reply.catch(()=>{});return reply;".into()
    };
    let transport =
        format!("function fetchRequest(request,controller,forced,referrer){{{options}{send}}}");
    let formatters = formatters.join(",");
    let name = quote(name);
    let top = if reads_route {
        format!(
            "const top=[,{name},entry.url,,paramNames.map(n=>entry.params[n])],routeTop=()=>top;"
        )
    } else {
        String::new()
    };
    let helpers = if needs_request_helpers {
        format!("{}{}", helpers, sources::REQUEST_HELPERS)
    } else {
        helpers
    };
    let html = format!(
        "<script data-exact-route-requests>(()=>{{{definitions}{helpers}{transport}const encode=value=>urlEncode(String(value)),formatters={{{formatters}}},requestArgs=Symbol();{boot}if(entry?.row.name!=={name}{dev_cold}||!launchEntry||launchEntry.getState()?.router)return;{top}try{{for(const send of [{calls}])send?.();}}catch{{{caught}}}}})();</script>",
    );
    let preconnect = origins
        .into_iter()
        .map(|origin| {
            format!(
                r#"<link rel="preconnect" href="{}" crossorigin>"#,
                crate::projection::escape(&origin)
            )
        })
        .collect::<String>();
    Ok(Launch {
        html,
        preconnect,
        sources,
        eager,
        constant: set.rows.iter().all(|row| {
            matches!(row.gate, Term::Literal(_))
                && row
                    .args
                    .iter()
                    .all(|(_, arg)| matches!(arg, Term::Literal(_)))
        }),
    })
}

fn entry_matches(plan: &Plan, row: &exact_plan::RoutesRow, name: &str) -> bool {
    !row.notfound
        && plan.str(row.name) == name
        && matches!(row.render, RenderPolicy::Request | RenderPolicy::Client)
}

/// The places in the route table's parameter record of route `route`'s own path parameters,
/// each named as the router names them (`exact_route::Table::param_names`).
fn own_params(table: &exact_route::Table, route: usize) -> Vec<u16> {
    let names = table.param_names();
    let own = exact_route::Table {
        routes: vec![table.routes[route].clone()],
    };
    (own.param_names().iter())
        .filter_map(|n| names.iter().position(|m| m == n).map(|k| k as u16))
        .collect()
}

/// A gate at a document whose top route is `name`, holding the parameters `own` where it is a
/// route of the table: the gate folded there (`on_route`) and its value (`at`). The launch script
/// and the choice of the startup boundary both decide by it (LLP 1162.000 D4).
fn decide(gate: &Term, own: Option<&[u16]>, name: &str) -> (Term, Option<Value>) {
    let gate = own.map_or_else(|| gate.clone(), |own| on_route(gate, own));
    let value = at(&gate, name, &mut vec![]);
    (gate, value)
}

/// `t` at a URL whose route holds the parameters `own`: each is a nonempty path segment there,
/// so a test of one against "" is false, and the router makes every other parameter "".
fn on_route(t: &Term, own: &[u16]) -> Term {
    let empty = |t: &Term| matches!(t, Term::Literal(v) if v.as_str() == Some(""));
    let fold = |t: &Term| Box::new(on_route(t, own));
    match t {
        Term::Eq(a, b) => match (on_route(a, own), on_route(b, own)) {
            (Term::Param(k), e) | (e, Term::Param(k)) if own.contains(&k) && empty(&e) => {
                Term::Literal(Value::Bool(false))
            }
            (a, b) => Term::Eq(Box::new(a), Box::new(b)),
        },
        Term::Param(k) if !own.contains(k) => Term::Literal(Value::str("")),
        Term::Not(a) => Term::Not(fold(a)),
        Term::If(c, a, b) => Term::If(fold(c), fold(a), fold(b)),
        t => t.clone(),
    }
}

/// `t`'s value at a URL whose top route is `name`, where that decides it; a branch it does not
/// decide holds its condition in each way, as the machine's local does, through its negations.
fn at<'t>(t: &'t Term, name: &str, held: &mut Vec<(&'t Term, bool)>) -> Option<Value> {
    if let Some((_, b)) = held.iter().find(|(c, _)| *c == t) {
        return Some(Value::Bool(*b));
    }
    match t {
        Term::Literal(v) => Some(v.clone()),
        Term::RouteName => Some(Value::str(name)),
        Term::Param(_) | Term::Query(_) | Term::Record(_) | Term::OptSome(_) => None,
        Term::Eq(a, b) => Some(Value::Bool(at(a, name, held)? == at(b, name, held)?)),
        Term::Not(a) => match at(a, name, held)? {
            Value::Bool(b) => Some(Value::Bool(!b)),
            _ => None,
        },
        Term::If(c, a, b) => match at(c, name, held) {
            Some(Value::Bool(c)) => at(if c { a } else { b }, name, held),
            _ => {
                let (mut c, mut way) = (&**c, true);
                while let Term::Not(n) = c {
                    (c, way) = (&**n, !way);
                }
                held.push((c, way));
                let a = at(a, name, held);
                held.last_mut()?.1 = !way;
                let b = at(b, name, held);
                held.pop();
                Some(a?).filter(|a| Some(a) == b.as_ref())
            }
        },
    }
}

/// `t` as script over the launch script's `routeTop()`, spelled as the engine's lowering
/// spells it.
fn js(t: &Term) -> String {
    match t {
        Term::Literal(Value::Number(n)) if n.is_sign_negative() => format!("({n})"),
        Term::Literal(Value::Number(n)) => n.to_string(),
        Term::Literal(Value::Bool(b)) => b.to_string(),
        Term::Literal(v) => quote(v.as_str().unwrap_or_default()),
        Term::RouteName => "routeTop()[1]".into(),
        Term::Param(k) => format!("routeTop()[4][{k}]"),
        Term::Query(q) => super::query_param("routeTop()", &quote(q)),
        Term::Eq(a, b) => format!("({}==={})", js(a), js(b)),
        Term::Not(t) => match &**t {
            Term::Eq(a, b) => format!("({}!=={})", js(a), js(b)),
            t => format!("(!{})", js(t)),
        },
        Term::If(c, a, b) => format!("({}?{}:{})", js(c), js(a), js(b)),
        Term::Record(fields) => format!(
            "[{}]",
            fields
                .iter()
                .map(|(_, v)| js(v))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Term::OptSome(inner) => js(inner),
    }
}

/// Format a launch term for a declared source parameter kind (`Text`/`Enum`, `SafeUint`/`SafeInt`/`Number`, `Bool`).
fn js_for_kind(t: &Term, kind: TypeKind) -> String {
    match kind {
        TypeKind::Number if !matches!(t, Term::Literal(Value::Number(_))) => {
            format!("Number({})", js(t))
        }
        TypeKind::Bool
            if !matches!(
                t,
                Term::Literal(Value::Bool(_)) | Term::Eq(..) | Term::Not(_)
            ) =>
        {
            format!("({})==='true'", js(t))
        }
        _ => js(t),
    }
}

/// The launch boot, with its development work counts and its comparison of a held request's
/// arguments where a row it sends has any.
fn launch_template(
    template: &str,
    development: bool,
    compares: bool,
    startup: bool,
) -> Result<String, String> {
    for (marker, count) in [
        ("/*work{*/", 8),
        ("/*}work*/", 8),
        ("/*args{*/", 2),
        ("/*}args*/", 2),
        ("/*settle{*/", 1),
        ("/*}settle*/", 1),
        ("/*}else{*/", 11),
    ] {
        if template.matches(marker).count() != count {
            return Err(format!("Restore the launch alternatives: {marker}"));
        }
    }
    let template = super::select_template(template, "work", development);
    let template = super::select_template(&template, "settle", startup);
    Ok(super::select_template(&template, "args", compares)
        .lines()
        .map(str::trim)
        .collect())
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Transport {
    pub startup: bool,
    pub eager: bool,
    pub development: bool,
    pub keyed: bool,
    pub mutations: bool,
    pub app_mutations: bool,
    pub modules: bool,
}

const TRACE_REQUEST: &str = "const {request}=entry,forced=entry.forced||false;work.push({ticket,forced,method:request.method,url:request.url,body:request.body,headers:request.headers});";
// Claim before yielding so the launch script's retirement preserves the reply.
const LAUNCH_TAKE: &str = "const {request,forced=false}=entry,held=launch?.take(entry.resource,request,forced,routeTop()[2]);if(held)entry.controller=held.controller;";
const LAUNCH_TAKE_KEYED: &str = "const {request,forced=false}=entry,held=launch?.take(resources[entry.resource]?.family??entry.resource,request,forced,routeTop()[2]);if(held)entry.controller=held.controller;";

// A visible document can outlive a navigation whose signal never aborts.
const STARTUP_BOUNDARY: &str = concat!(
    "let adoption,cold;function startupBoundary(activate){",
    "if(document.hidden||document.prerendering)return;",
    "if(activate)adoption=true;",
    "/*control.entry*/let resume=activate;let timer=setTimeout(open);let held;",
    "const listener=new AbortController(),options={signal:listener.signal,capture:true};",
    "/*control.wake*/function open(event){",
    "if(timer===null||!hidden&&(document.hidden||event?.persisted===false/*control.show*/||event?.isTrusted===false))return;",
    "/*control.wait*/const waiting=activate&&adoption?.aborted===false&&!event?.persisted;",
    "if(waiting&&!held){",
    "held=true;clearTimeout(timer);timer=setTimeout(open,250);",
    "addEventListener('pointerdown',open,options);addEventListener('keydown',open,options);return;",
    "}",
    "clearTimeout(timer);timer=null;listener.abort();",
    "if(hidden)return;",
    "if(!waiting)return resume();",
    // Publish the view while the browser owns the entry.
    "const writers=[stamp,writeRecord];stamp=writeRecord=()=>{};",
    "try{resume();}finally{[stamp,writeRecord]=writers;}}",
    "addEventListener('visibilitychange',open,options);addEventListener('pageshow',open,options);",
    "return activate||new Promise(done=>resume=done);}",
);

const STARTUP_ACCEPTS: &str = concat!(
    "function startupAccepts(entry){if(entry.status!=='Pending')return false;",
    "const row=resources[entry.resource];if(row?.active===entry&&row.enabled)return true;",
    "entry.status='Cancelled';cancelled.push(entry.capability.ticket);entry.controller?.abort();return false;}",
);

const STARTUP_ACCEPTS_RELEASE: &str = concat!(
    "function startupAccepts(entry){if(!book.has(entry.capability))return false;",
    "const row=resources[entry.resource];if(row?.active===entry&&row.enabled)return true;",
    "book.delete(entry.capability);entry.controller?.abort();return false;}",
);

/// Only the root URL has matching cold markup in a shared client shell.
/// Other visits go through the keyed patch directly. Positional adoption
/// would give a new pane attributes from unrelated elements of the same tag.
pub(crate) fn adopt(plan: &crate::plan::Plan) -> &'static str {
    if plan.facts.route_options.client_shell {
        "if(location.pathname==='/'&&!location.search&&!location.hash&&nav.stack.length===1)adopt(r,view());"
    } else {
        "adopt(r,view());"
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn startup_activation(
    js: &mut String,
    adoption: &str,
    launch: bool,
    development: bool,
    scroll: bool,
    restore_controls: bool,
    cold_press: bool,
    guards: bool,
    cold_patch: bool,
    keep_hydration: bool,
    controls: &crate::control::Hooks,
) {
    let (entry, show, wake, wait) = if restore_controls && !controls.ordinary {
        crate::control::admission::writer();
        (
            "const back=activate&&performance.getEntriesByType('navigation')[0]?.type==='back_forward'&&performance.now()+250;let ready;",
            "&&!back",
            concat!(
                "if(back&&document.readyState!=='complete'){",
                "const parsed=()=>setTimeout(()=>setTimeout(()=>{ready=true;if(timer===null)controlSnapshot();else if(!controlRestored)open()}));",
                "if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',parsed,{once:true});else parsed();}",
            ),
            concat!(
                "if(back&&!hidden&&!controlRestored){const left=back-performance.now();",
                "if(left>0&&!ready&&document.readyState!=='complete'){",
                "clearTimeout(timer);timer=setTimeout(open,left);return;}captureControls();}",
            ),
        )
    } else {
        ("", "", "", "")
    };
    js.push_str(
        &STARTUP_BOUNDARY
            .replace("/*control.entry*/", entry)
            .replace("/*control.show*/", show)
            .replace("/*control.wake*/", wake)
            .replace("/*control.wait*/", wait),
    );
    if scroll {
        js.push_str("let startupScroll;");
    }
    js.push_str("function activate(){try{if(routeOpen())return;");
    if guards {
        js.push_str("routeGuardEnforce();");
    }
    if scroll {
        js.push_str("startupScroll=startupScroll?.();");
    }
    if cold_patch {
        js.push_str("adoption=undefined;");
    } else {
        js.push_str(adoption);
        js.push_str("adoption=undefined;");
    }
    let early = controls.activates_early() || cold_press;
    if early && development {
        js.push_str("if(globalThis.exactSessionCold){");
        controls.finish_adoption(js, cold_press, "true");
        js.push_str("return;}");
    } else if development {
        js.push_str("if(globalThis.exactSessionCold)return;");
    }
    js.push_str("cold=startupBoundary();");
    if cold_patch {
        if keep_hydration {
            js.push_str("const keptBoot=keptHasAny();if(keptBoot){coldPatch=true;try{patch(r,view());}finally{coldPatch=false;}}else coldPatch=true;try{");
        } else {
            js.push_str("coldPatch=true;try{");
        }
    }
    if controls.ordinary {
        js.push_str("if(turn(()=>{})==='CommitRefused')throw turn.error;");
        if early {
            js.push_str("controlActivate();");
        }
        if restore_controls {
            js.push_str("if(controlRestored)controlSnapshot();");
        }
    } else if early {
        crate::control::admission::writer();
        js.push_str("const refused=turn(()=>{})==='CommitRefused';");
        if restore_controls {
            js.push_str("if(!refused&&controlRestored)controlSnapshot();");
        }
        controls.finish_adoption(js, cold_press, "refused");
        js.push_str("if(refused)throw turn.error;");
    } else {
        js.push_str("if(turn(()=>{})==='CommitRefused')throw turn.error;");
        if restore_controls {
            js.push_str("if(controlRestored)controlSnapshot();");
        }
    }
    if cold_patch {
        js.push_str("}finally{coldPatch=false;}");
    }
    js.push_str("}finally{cold=null;");
    if scroll {
        js.push_str("startupScroll=undefined;");
    }
    if restore_controls {
        js.push_str("controlRestored=undefined;");
    }
    if launch {
        js.push_str(RETIRE_LAUNCH);
    }
    js.push_str("}}if(");
    if development {
        js.push_str("globalThis.exactSessionCold||");
    }
    js.push_str("!startupBoundary(activate))activate();");
    if scroll {
        js.push_str(concat!(
            "if(adoption){const x=scrollX,y=scrollY,nodes=Array.from(routeScrollers(),n=>[n,n.scrollLeft,n.scrollTop]);",
            "startupScroll=()=>x!==scrollX||y!==scrollY||nodes.some(([n,left,top])=>n.scrollLeft!==left||n.scrollTop!==top);}",
        ));
    }
    js.push_str("})();</script>");
}

fn startup_carrier(sender: &str, launch: bool, transport: Transport) -> String {
    // A replacement keeps the entry's key: `take` adopts only at the URL the launch read.
    let take = if transport.keyed {
        LAUNCH_TAKE_KEYED
    } else {
        LAUNCH_TAKE
    };
    let claim = if launch {
        format!("launch?.attach();{take}")
    } else {
        String::new()
    };
    let held = if launch { ",held" } else { "" };
    let mutation = if transport.mutations {
        "||entry.mutation!==undefined"
    } else {
        ""
    };
    let accepts = if transport.development {
        STARTUP_ACCEPTS
    } else {
        STARTUP_ACCEPTS_RELEASE
    };
    format!(
        "{accepts}{sender}function carry(entry){{{claim}\
         if(!cold{mutation})return sendRequest(entry,undefined{held});\
         const referrer=location.href;cold.then(()=>{{if(!startupAccepts(entry))return;\
         try{{sendRequest(entry,referrer{held});}}catch(error){{complete(entry.capability,{{kind:'Network',message:error.message}});}}}});}}"
    )
}

pub(crate) fn wire_transport(
    source: &str,
    launch: bool,
    transport: Transport,
    normalized: bool,
    keep_headers: bool,
) -> Result<String, String> {
    let factory = if transport.app_mutations {
        "typeof source==='string'?{appSource:source,args}:sources[source](args)"
    } else {
        "sources[source](args)"
    };
    let module_factory;
    let factory = if transport.modules {
        module_factory = format!("Array.isArray(source)?{{module:source,args}}:{factory}");
        &module_factory
    } else {
        factory
    };
    let prepare = if launch {
        format!("const requestFor=(source,args)=>{{const request={factory};if(launch)request[requestArgs]=args;return request;}};")
    } else {
        format!("const requestFor=(source,args)=>{factory};")
    };
    let encode = if launch {
        ""
    } else {
        "const encode=value=>encodeURIComponent(String(value)).replace(/[!'()*]/g,c=>'%'+c.charCodeAt(0).toString(16).toUpperCase());"
    };
    // Only a deferred boot needs to wake on settlement before adoption.
    let mut response = if transport.eager {
        String::new()
    } else {
        response_body(RESPONSE, launch || normalized, keep_headers)?
    };
    if launch || normalized {
        response.push_str(".then(reply=>complete(capability,reply))");
    }
    let carrier = if transport.startup {
        let sender = if launch {
            format!("function sendRequest(entry,referrer,held){{const {{capability,request,forced=false}}=entry;(held?.reply??fetchRequest(request,entry.controller=new AbortController(),forced,referrer)){response};}}")
        } else {
            let options = request_options(",referrer");
            format!("function sendRequest(entry,referrer){{const {{capability,request,forced=false}}=entry,controller=entry.controller=new AbortController();{options}fetch(request.url,options){response};}}")
        };
        startup_carrier(&sender, launch, transport)
    } else {
        let send = if launch {
            let target = if transport.keyed {
                "resources[e.resource]?.family??e.resource"
            } else {
                "e.resource"
            };
            format!("const e=book.get(capability),held=launch?.take({target},request,forced,routeTop()[2]);if(held)e.controller=held.controller;(held?held.reply:fetchRequest(request,controller,forced))")
        } else {
            format!("{}fetch(request.url,options)", request_options(""))
        };
        format!("function carry(capability,request,controller,forced){{{send}{response};}}")
    };
    let grant = if transport.startup {
        ";book.set(capability,Object.assign(entry,{capability,status:'Pending'}));"
    } else {
        ",controller=new AbortController();Object.assign(entry,{capability,controller,status:'Pending'});book.set(capability,entry);"
    };
    let send = match (transport.startup, transport.development) {
        (true, true) => format!("{TRACE_REQUEST}carry(entry);"),
        (true, false) => "carry(entry);".into(),
        (false, _) => format!("{TRACE_REQUEST}carry(capability,request,controller,forced);"),
    };
    let decode = if !transport.mutations {
        "const row=resources[entry.resource],{source,origin}=row;"
    } else {
        "const row=entry.mutation===undefined?resources[entry.resource]:mutations[entry.mutation],source=entry.mutation===undefined?row.source:sourceNames[entry.source],origin=entry.mutation===undefined?row.origin:origins[entry.source];"
    };
    let (send, decode) = if transport.app_mutations {
        (format!("if(entry.request.appSource!==undefined){{appMutationStart(entry);continue;}}{send}"),
         format!("if(entry.request.appSource!==undefined)return appMutationReply(entry,reply);{decode}"))
    } else {
        (send, decode.to_owned())
    };
    let send = if transport.modules {
        format!("if(entry.request.module){{moduleStart(entry);continue;}}{send}")
    } else {
        send
    };
    let mut carrier = carrier + "\n";
    if transport.app_mutations {
        carrier.push_str(include_str!("app-mutation.js"));
    }
    let (direct, deferred, retirement) = if transport.startup {
        ("", carrier.as_str(), "entry.controller?.abort();")
    } else {
        (carrier.as_str(), "", "entry.controller.abort();")
    };
    let mut source = source.to_owned();
    for (anchor, content) in [
        ("/*request.factory*/", prepare.as_str()),
        ("/*request.encode*/", encode),
        ("/*request.transport*/", direct),
        ("/*request.startup*/", deferred),
        ("/*request.grant*/", grant),
        ("/*request.send*/", &send),
        ("/*request.decode*/", decode.as_str()),
    ] {
        source = active::events::replace_once(&source, anchor, content)?;
    }
    const RETIRE: &str = "entry.controller/*request.retire*/.abort();";
    if source.matches(RETIRE).count() != 2 {
        return Err("Restore both request retirement hooks".into());
    }
    Ok(source.replace(RETIRE, retirement))
}

const RESPONSE: &str = include_str!("request-transport.js");

fn request_options(referrer: &str) -> String {
    format!("const options={{method:request.method,headers:request.headers,body:request.body||undefined,signal:controller.signal,redirect:'error',credentials:'omit'{referrer}}};if(request.method==='GET')options.cache=forced?'reload':'default';")
}

fn response_body(template: &str, normalized: bool, keep_headers: bool) -> Result<String, String> {
    for (marker, count) in [
        ("/*reply{*/", 4),
        ("/*}reply*/", 4),
        ("/*keep-headers{*/", 1),
        ("/*}keep-headers*/", 1),
        ("/*}else{*/", 5),
    ] {
        if template.matches(marker).count() != count {
            return Err(format!(
                "Restore the transport reply alternatives: {marker}"
            ));
        }
    }
    let body = super::select_template(template.trim_end(), "keep-headers", keep_headers);
    Ok(super::select_template(&body, "reply", !normalized))
}

#[cfg(test)]
#[path = "route_requests_tests.rs"]
mod tests;
