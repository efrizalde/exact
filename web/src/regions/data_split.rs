//! The data split (LLP 1191 D2.3): the documents of a routed app that sends data, or reads data
//! its route addresses (`data_eligible`), share content-addressed modules in place of each
//! carrying its whole activation inline.
//!
//! A document keeps an import map and a small inline boot where its activation was. The boot
//! fetches the shared runtime module and the modules of its document's routes at once, holds
//! the presses that arrive before activation, and leaves typing to the fields, whose text the
//! activation adopts (LLP 1177.022 I2). The runtime names each route's module first (`const
//! regionPaths=`, as a continuation does, so the host checks it the same way), runs the
//! document's, and delivers the held presses in order, once, to the controls still present.
//! A route's module also holds its view (`data_arms`), which a later navigation fetches when
//! it first shows the route. Every module is authenticated by the import map's integrity
//! before it runs (I8). A failed fetch refuses the presses held for it, and the next press
//! fetches again (I1).
use super::{chunk, cold, Files};
use crate::{census::Census, plan::Plan, resource};
use std::collections::BTreeMap;
use std::ops::Range;

/// The end of an inline activation; its opening is `crate::expr::SCRIPT_START`.
const SCRIPT_END: &str = "})();</script>";

/// The shared runtime's loader: everything after the route manifest and the shared library.
/// `regionModule` fetches a route's module once, sharing a pending fetch and forgetting a
/// failed one so a later need fetches again. The loader opens the document's routes, and the
/// routes of the visit history restores, then runs the first, handing it the library. The
/// import map, already applied, and the launch script, which the activation reads through its
/// root, leave the document first, so the activation adopts the cold markup, and the text
/// typed into it, as the root's only content. Edits and presses keep their order: the first held
/// press gets back the values its fields held when it was pressed, a later one only the edits made
/// since the press before it, and after the last a field edited since gets what it holds now, each
/// change delivered as the input it was. Any other field keeps what the presses left in it.
fn runtime(library: Option<&str>, mouse: bool) -> String {
    format!(
        concat!(
            "{library}const regionLoaded=globalThis.__exactLoaded=new Map(),regionLoads=new Map();",
            "function regionModule(name){{let load=regionLoads.get(name);if(!load){{",
            "load=import(regionPaths[name]).then(m=>{{regionLoaded.set(name,m);return m}},",
            "e=>{{regionLoads.delete(name);throw e}});regionLoads.set(name,load);}}return load}}",
            "let regionOpening=null;",
            "export default function(regionScript,routes,door){{",
            "const rs=(globalThis.navigation?navigation.currentEntry?.getState():history.state)?.router;",
            "const stack=rs?.stack;",
            "if(Array.isArray(stack))for(const e of stack)",
            "if(Object.hasOwn(regionPaths,e?.[1])&&!routes.includes(e[1]))routes.push(e[1]);",
            "if(Array.isArray(rs?.tabs))for(const t of rs.tabs)",
            "if(t?.[0]===rs.tab&&Array.isArray(t?.[1]))for(const e of t[1])",
            "if(Object.hasOwn(regionPaths,e?.[1])&&!routes.includes(e[1]))routes.push(e[1]);",
            "return regionOpening??=Promise.all(routes.map(regionModule)).then(([m])=>{{",
            "const r=regionScript.parentElement,held=door.held,map=regionScript.previousElementSibling,",
            "now=door.values(),put=(values,was)=>{{for(const[i,[n,value,checked]]of values.entries())",
            "if(n.isConnected&&(n.value!==value||n.checked!==checked)&&!(was?.[i]?.[1]===value&&was[i][2]===checked)){{",
            "n.value=value;n.checked=checked;",
            "for(const type of['input','change'])n.dispatchEvent(new Event(type,{{bubbles:true}}));}}}};",
            "r.removeEventListener('click',door,true);door.held=null;",
            "if(map?.type==='importmap')map.remove();r.exactLaunchScript?.remove();",
            "m.default(regionScript{argument});",
            "let last;for(const[n,values{event}]of held){{put(values,last);last=values;if(n.isConnected&&r.contains(n){enabled})n.{click};}}",
            "if(last)put(now,last);}},error=>{{regionOpening=null;throw error;}});}}"
        ),
        event = if mouse { ",e" } else { "" },
        enabled = if mouse { "&&!n.closest(':disabled')" } else { "" },
        click = crate::active::events::replay_click(mouse),
        library = library.unwrap_or_default(),
        argument = if library.is_some() { ",regionLibrary" } else { "" },
    )
}

/// The runtime module's own bindings, which shared code may not read as globals.
const RUNTIME_NAMES: [&str; 5] = [
    "regionPaths",
    "regionOpening",
    "regionLoaded",
    "regionLoads",
    "regionModule",
];

/// Only a tab panel may defer visits to unloaded routes (LLP 1243.001 D4).
/// An ordinary list can display all the stacks at once.
pub(crate) fn tab_panel_active_expr(
    plan: &Plan,
    region_id: exact_plan::RegionsId,
    scope: &crate::expr::Scope,
    joined: bool,
) -> Option<String> {
    let (_, depth) = crate::route_scroll::entry_frame(plan, region_id).flatten()?;
    let row = plan.region(region_id);
    let parent = crate::route_scroll::dom_parent(plan, row.parent, row.arm)?;
    if !crate::output::is_tabpanel(plan, parent.0 as usize) {
        return None;
    }
    let tab = scope.item(depth, joined)?;
    Some(format!(
        "typeof globalThis.__exactLoaded==='undefined'||nav[0]==={tab}[0]||{tab}[1].some(e=>globalThis.__exactLoaded.has(e[1]))"
    ))
}

/// The inline boot, around the runtime's address and the document's routes, each with its
/// module, the document's own first. It fetches them all at once. A press on a link navigates
/// natively; any other press is held for the activation with the values its fields held when
/// it was pressed, and a failed fetch refuses the presses held until then.
fn boot(runtime: &str, routes: &[(&str, &str)], mouse: bool) -> String {
    let imports: String = routes
        .iter()
        .map(|(_, path)| format!(",import({})", resource::quote(path)))
        .collect();
    let names: Vec<_> = routes.iter().map(|(route, _)| *route).collect();
    format!(
        concat!(
            "<script>{{const s=document.currentScript,r=s.parentElement,",
            "open=()=>Promise.all([import({runtime}){imports}]).then(([m])=>m.default(s,{names},d))",
            ".catch(e=>{{d.held?.splice(0);console.error(e)}}),",
            "d=e=>{{if(!d.held||e.target.closest('a[href]'))return;",
            "e.preventDefault();e.stopImmediatePropagation();d.held.push([e.target,d.values(){event}]);open();}};",
            "d.values=()=>Array.from(r.querySelectorAll('input:not([type=file]),select,textarea'),",
            "n=>[n,n.value,n.checked]);",
            "d.held=[];r.addEventListener('click',d,true);open();}}",
            "</script>"
        ),
        event = if mouse { ",e" } else { "" },
        runtime = resource::quote(runtime),
        names = serde_json::to_string(&names).unwrap(),
        imports = imports,
    )
}

/// The routes a cold entry of `route` stands on, itself first: its parents, and the root under
/// a not-found route, as the router opens it.
fn chain<'p>(plan: &'p Plan, route: usize) -> Vec<&'p str> {
    let row = &plan.routes[route];
    let mut chain = vec![plan.str(row.name)];
    let mut parent = match row.notfound {
        true => (route != 0).then_some(0),
        false => row.parent.map(|p| p.0 as usize),
    };
    while let Some(at) = parent {
        chain.push(plan.str(plan.routes[at].name));
        parent = plan.routes[at].parent.map(|p| p.0 as usize);
    }
    chain
}

/// Whether a routed app's documents share modules: the data rule admits it, and they serve
/// more than one authored route, so that a split has something to share. The compiler says
/// whether it wrote the `notfound` route, having merged every file the app loads.
pub(crate) fn admitted(
    plan: &Plan,
    documents: &[(String, String)],
    map: &contract::SourceMap,
) -> bool {
    let written = map.wrote_notfound();
    #[cfg(test)]
    let written = written && !plan.facts.publication_work.count_written_notfound;
    shares(plan, documents, written) && super::data_eligible(plan)
}

/// Whether documents serve more than one authored route, or at least two concrete
/// documents of a `pages="@static"` route (`LLP 1243.001` D4). Concrete entries of a
/// non-`pages=` route remain unsplit, and a compiler-written `notfound` route when
/// `written` (LLP 1116.009 D2) is not counted as an authored route.
fn shares(plan: &Plan, documents: &[(String, String)], written: bool) -> bool {
    #[cfg(test)]
    if plan.facts.publication_work.count_data_documents {
        return documents.len() > 1;
    }
    let fallback = plan.route_index().fallback();
    let mut static_pages_docs = 0usize;
    let mut first_route = None;
    for (url, _) in documents {
        let Some(route) = plan.route_pattern(url).or(fallback) else {
            continue;
        };
        if written && plan.routes[route].notfound {
            continue;
        }
        if crate::static_pages::is_static_pages_route(plan, &plan.routes[route]) {
            static_pages_docs += 1;
            if static_pages_docs >= 2 {
                return true;
            }
        }
        match first_route {
            None => first_route = Some(route),
            Some(first) if route != first => return true,
            Some(_) => {}
        }
    }
    false
}

/// The module form of an emitted activation: its body, run with the boot that opens it.
fn route_module(activation: &str, _census: &Census) -> Result<String, String> {
    let body = activation
        .strip_prefix(crate::expr::SCRIPT_START)
        .and_then(|rest| rest.strip_suffix(SCRIPT_END))
        .ok_or("A data split activation is not one emitted script")?;
    #[cfg(test)]
    if _census.publication_work.evaluate_in_data_module {
        return Ok(format!(
            "export default function(regionScript){{{body}eval('0');}}"
        ));
    }
    Ok(format!("export default function(regionScript){{{body}}}"))
}

/// Splits every document whose activation was emitted in module form. A route whose
/// documents emitted different activations keeps them inline, bound to their own script.
pub(crate) fn split(
    plan: &Plan,
    documents: &[(String, String)],
    activations: &BTreeMap<String, Range<usize>>,
    files: &mut Files,
    census: &mut Census,
    import_map: &mut crate::chunk_api::ImportMap,
) -> Result<crate::native_route::SplitOutcome, String> {
    let mut outcome = crate::native_route::SplitOutcome::default();
    let fallback = plan.route_index().fallback();
    let mut routes: BTreeMap<&str, (Option<String>, bool)> = BTreeMap::new();
    let mut placed = Vec::new();
    for (url, file) in documents {
        let Some(range) = activations.get(file) else {
            continue;
        };
        let index = plan
            .route_pattern(url)
            .or(fallback)
            .ok_or_else(|| format!("{file} serves no route"))?;
        let route = plan.str(plan.routes[index].name);
        let activation =
            std::str::from_utf8(&files[file][range.clone()]).map_err(|e| e.to_string())?;
        if !activation.starts_with(crate::expr::SCRIPT_START) {
            return Err(format!(
                "A data split activation for {file} (route {route}) does not start with script wrapper: {:?}",
                &activation[..activation.len().min(80)]
            ));
        }
        let mut module = route_module(activation, census)?;
        if crate::sdui::publish::plan_uses_sdui(plan) {
            module = crate::sdui::publish::rewrite_dynamic_styles_to_cssom(&module);
        }
        let (shared, agrees) = routes.entry(route).or_insert((None, true));
        *agrees &= shared.as_ref().is_none_or(|first| *first == module);
        shared.get_or_insert(module);
        placed.push((file.clone(), index, range.clone()));
    }
    let mut modules: BTreeMap<&str, String> = routes
        .into_iter()
        .filter_map(|(route, (module, agrees))| Some((route, module.filter(|_| agrees)?)))
        .collect();
    let mut views = BTreeMap::new();
    let library = match super::data_library::share(&modules, &RUNTIME_NAMES)? {
        Some((library, split)) => {
            modules = split;
            views.extend(modules.keys().map(|&route| (route, String::new())));
            let selectors = &census.route_selectors;
            #[cfg(test)]
            let selectors = &seeded(selectors, &census.publication_work);
            let mut library = super::data_arms::split(&library, &mut views, selectors)?;
            views.retain(|_, view| !view.is_empty());
            if !views.is_empty() {
                share_start(&mut library, &mut modules)?;
            }
            #[cfg(test)]
            if census.publication_work.duplicate_data_runtime {
                modules.values_mut().for_each(|m| m.push_str(&library));
            }
            Some(library)
        }
        None => None,
    };
    let mut region_files = Files::new();
    let mut templates = BTreeMap::new();
    for (route, module) in &mut modules {
        if let Some(view) = views.get(route) {
            module.push_str(view);
        }
        templates.insert(*route, chunk(&mut region_files, module));
    }
    let manifest = serde_json::to_string(&templates).unwrap();
    let mouse = plan.takes_mouse_record();
    let runtime = chunk(
        &mut region_files,
        &format!(
            "const regionPaths={manifest};{}",
            runtime(library.as_deref(), mouse)
        ),
    );
    let integrity: BTreeMap<_, _> = region_files
        .keys()
        .map(|path| (format!("/{path}"), format!("sha256-{}", cold::digest(path))))
        .collect();
    #[cfg(test)]
    let integrity = {
        let mut integrity = integrity;
        if census.publication_work.omit_data_integrity {
            integrity.remove(&format!("/{}", templates.values().next().unwrap()));
        }
        integrity
    };
    let map = cold::Map::new(integrity, None);
    let mut entries = serde_json::Map::new();
    for (file, index, range) in placed {
        let html = files.get_mut(&file).ok_or("Missing data split document")?;
        let route = plan.str(plan.routes[index].name);
        let Some(template) = templates.get(route) else {
            // Its own script stands in for the boot the activation names.
            let inline = format!(
                "{}const regionScript=document.currentScript;",
                crate::expr::SCRIPT_START
            );
            html.splice(
                range.start..range.start + crate::expr::SCRIPT_START.len(),
                inline.bytes(),
            );
            continue;
        };
        // Its own module, and the module of each route below it that holds a view of its own.
        let mut routes: Vec<(&str, &str)> = vec![];
        for name in chain(plan, index) {
            let Some(path) = templates.get(name) else {
                continue;
            };
            if routes.is_empty() || views.contains_key(name) {
                routes.push((name, path));
            }
        }
        let boot = boot(&runtime, &routes, mouse);
        map.attach(import_map, &file, range.start);
        html.splice(range, map.markup.bytes().chain(boot.bytes()));
        entries.insert(
            file.clone(),
            serde_json::json!({"template": format!("/{template}"), "press": false, "route": route}),
        );
        outcome.scripted.push(file);
    }
    if outcome.scripted.is_empty() {
        return Ok(outcome);
    }
    let urls: BTreeMap<_, _> = templates
        .iter()
        .map(|(route, path)| (*route, format!("/{path}")))
        .collect();
    let patterns: BTreeMap<_, _> = plan
        .routes
        .iter()
        .map(|row| (plan.str(row.name), plan.str(row.pattern)))
        .collect();
    census.regions = Some(serde_json::json!({
        "templates": urls,
        "patterns": patterns,
        "continuation": format!("/{runtime}"),
        "press": null,
        "shared_url": null,
        "entries": entries,
        "data": true,
    }));
    files.append(&mut region_files);
    Ok(outcome)
}

/// Different views give otherwise identical modules different hashes. Publish their
/// common startup once, leaving the call in place so only the opening route runs it.
fn share_start(library: &mut String, modules: &mut BTreeMap<&str, String>) -> Result<(), String> {
    let Some(start) = modules.values().next() else {
        return Ok(());
    };
    if !modules.values().all(|module| module == start) {
        return Ok(());
    }
    let activation = super::data_library::read(start)?;
    if activation
        .globals
        .iter()
        .any(|(name, _)| RUNTIME_NAMES.contains(&name.as_str()))
    {
        return Ok(());
    }
    let function = start
        .strip_prefix("export default ")
        .ok_or("Missing route activation")?;
    library.insert_str(0, &format!("regionLibrary.start={function};"));
    for module in modules.values_mut() {
        *module = concat!(
            "export default function(regionScript,regionLibrary){",
            "return regionLibrary.start.call(this,regionScript,regionLibrary)}"
        )
        .into();
    }
    Ok(())
}

/// The selectors as a seed leaves them: none when every view stays in the library, or only
/// each route's first.
#[cfg(test)]
fn seeded(
    selectors: &BTreeMap<(String, String), String>,
    work: &crate::census::PublicationWork,
) -> BTreeMap<(String, String), String> {
    let mut seen = std::collections::BTreeSet::new();
    selectors
        .iter()
        .filter(|_| !work.keep_data_views)
        .filter(|(_, route)| !work.one_data_arm || seen.insert(route.as_str()))
        .map(|(test, route)| (test.clone(), route.clone()))
        .collect()
}

#[cfg(test)]
#[path = "data_split_tests.rs"]
mod tests;
