//! Build the route templates and install their cold documents.
use super::press::{press_rows, PressRows};
use super::{
    chunk, codes_for, cold, cold_timers, continuation, included, literal, loader, navigation,
    needs_router, quote_rows, route_name, scalar, selection, stack_views, template_selection,
    writes_router, Document, Files, Handoff, GUARD,
};
use crate::{active, census::Census, plan::Plan, projection, resource};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn split_drafts(
    plan: &Plan,
    literal_build: bool,
    documents: &[(String, String)],
    links: &BTreeMap<String, Vec<String>>,
    scripts: &BTreeMap<String, Document>,
    files: &mut Files,
    census: &mut Census,
    import_map: &mut crate::chunk_api::ImportMap,
    shared_url: Option<&str>,
) -> Result<crate::native_route::SplitOutcome, String> {
    let mut outcome = crate::native_route::SplitOutcome::default();
    let Some((filename, document)) = documents
        .iter()
        .find_map(|(_, filename)| scripts.get(filename).map(|document| (filename, document)))
    else {
        return Ok(outcome);
    };
    let script = std::str::from_utf8(
        files[filename]
            .get(document.activation.clone())
            .ok_or("Document activation range")?,
    )
    .map_err(|e| e.to_string())?
    .to_owned();
    let script = script.as_str();
    let full_view = script
        .get(document.view.clone())
        .ok_or("Document view range")?;
    let mut region_files = Files::new();
    let mut raw_templates = BTreeMap::new();
    let mut selections = BTreeMap::new();
    #[cfg(test)]
    let mut manifest_rows = 0;
    let hrefs: BTreeSet<_> = links.values().flatten().map(String::as_str).collect();
    let fallback = plan.route_index().fallback();
    let mut samples = vec![None; plan.routes.len()];
    for (url, file) in documents {
        if let Some(route) = plan.route_pattern(url).or(fallback) {
            samples[route].get_or_insert((url, file));
        }
    }
    let targets: BTreeMap<_, _> = hrefs
        .into_iter()
        .map(|url| (url, plan.route_pattern(url)))
        .collect();
    let route_indices: BTreeMap<_, _> = plan
        .routes
        .iter()
        .enumerate()
        .map(|(i, row)| (plan.str(row.name), i))
        .collect();
    for (row, sample) in plan.routes.iter().zip(samples) {
        let name = plan.str(row.name).to_string();
        let (sample, file) = sample.ok_or_else(|| format!("No cold sample for route {name}"))?;
        let selected = if let Some(draft) = scripts.get(file).and_then(|doc| doc.draft.as_ref()) {
            draft.arms.clone()
        } else {
            let runner = plan.boot(sample).map_err(|d| d.message)?;
            selection(plan, &runner)
        };
        let mut selected_plan = plan.selection();
        crate::control::admission::hand(plan, &selected_plan);
        let template_arms = if literal_build {
            selected.clone()
        } else {
            // Preserve the delivered request template addresses.
            template_selection(plan, selected.clone())
        };
        selected_plan.facts.route_arms = Some(template_arms);
        // Continuation templates need a target for every declared route-frame marker.
        if selected_plan.nodes.iter().any(|node| {
            crate::routes::entry_frame(&selected_plan, &node)
                && !included(&selected_plan, node.parent, node.arm)
        }) {
            if let Some((file, _)) = scripts.iter().find(|(_, doc)| doc.own_selection) {
                return Err(format!(
                    "{file} was projected for its route alone, but the continuation keeps every document whole"
                ));
            }
            return Ok(outcome);
        }
        selected_plan
            .facts
            .authored_tab_keys
            .clone_from(&plan.facts.authored_tab_keys);
        let mut local = Census::default();
        #[cfg(test)]
        {
            local.publication_work = census.publication_work.clone();
        }
        local.length_stops = census.length_stops.clone();
        local.literal_regions = literal_build;
        local.region_template = true;
        local.shared_region_url = shared_url.is_some();
        local.member_tables = (!literal_build).then(String::new);
        local.row_markup.clone_from(&census.row_markup);
        local.mixed = true;
        local.scheme_cookie = census.scheme_cookie.clone();
        let mut page = projection::Page::default();
        crate::routes::script(&selected_plan, &mut page, &mut local)?;
        if !local.refusals.is_empty() {
            return Err(format!("Route {name} region: {:?}", local.refusals));
        }
        let view = &page.activation[page.activation_view.ok_or("selected route view")?];
        // The continuation's transaction already defines equal. The chunk
        // context binds it only for templates that compare structured values.
        let helpers = page.view_helpers.definitions(false, true)?;
        let row_tables = crate::markup::row::tables(&mut local);
        let tables = local.member_tables.as_deref().unwrap_or_default();
        let code = &local.region_view_code;
        let view = format!("(()=>{{{tables}{row_tables}{helpers}{code}return ({view});}})()");
        raw_templates.insert(name.clone(), view);
        selections.insert(name, selected);
    }
    let mut hints = BTreeSet::new();
    let redirects = navigation(plan, &mut hints);
    let hints = if hints.is_empty() {
        BTreeSet::new()
    } else {
        crate::routes::hint_routes(plan, hints)?
    };
    let factory = crate::routes::select_template(
        include_str!("region-factory.js"),
        "integrity",
        shared_url.is_some(),
    );
    let factory = crate::routes::select_template(&factory, "redirect", redirects);
    let factory = crate::routes::select_template(&factory, "literal", literal_build);
    let factory: String = factory.lines().map(str::trim).collect();
    let routed_press = active::walk(plan, codes_for(plan, true, &BTreeSet::new()))
        .iter()
        .any(|op| writes_router(plan, op));
    let view_for = |context: &str| {
        let factory =
            format!("let regionScope;const regionContext=()=>regionScope??={context};{factory}");
        if literal_build {
            return literal::continuation_view(&factory);
        }
        let view = if routed_press {
            // A routed press can reach a view that a link has not requested.
            format!("()=>{{const local=regionViews.get(routeTop()[1]);return local?local():({full_view})();}}")
        } else {
            "()=>{const name=routeTop()[1];if(!regionViews.has(name))throw Error('Region not loaded: '+name);return regionViews.get(name)();}".into()
        };
        format!("const regionViews=new Map(),regionLoads=new Map();{factory}const view={view}")
    };
    let slots = resource::slots(plan);
    let excluded = if crate::routes::visit_state(plan) {
        crate::visit_writes::indices(plan, slots, &census.visit_excluded)?
    } else {
        Vec::new()
    };
    let mut live = String::new();
    for index in excluded {
        // The visit snapshot must still see the declaration.
        live.push_str(&format!("s{index}=regionState.slots[{index}]??s{index};"));
    }
    // Each template reads the session through one context argument; what the session binds
    // and rebinds is read from the session module itself.
    let draft = Handoff {
        literal_build,
        redirects,
        route_url: shared_url.unwrap_or_default(),
        paths: "{}",
        ..Default::default()
    };
    let draft = continuation(script, document, &view_for("{}"), &live, draft, false)?;
    let (modules, context) = crate::chunk_api::close_templates(&raw_templates, &draft)?;
    let templates: BTreeMap<_, _> = modules
        .iter()
        .map(|(name, module)| (name.clone(), chunk(&mut region_files, module)))
        .collect();
    let paths = if literal_build {
        let entries: Vec<_> = templates.iter().collect();
        format!("new Map({})", serde_json::to_string(&entries).unwrap())
    } else {
        serde_json::to_string(&templates).unwrap()
    };
    let view = view_for(&context);
    let full_manifest = std::cell::OnceCell::new();
    let mut press_manifest = None;
    let hints = hints
        .iter()
        .map(|name| &templates[name])
        .collect::<Vec<_>>();
    let hint_setup = if redirects && !hints.is_empty() {
        format!(
            "const hints=new Map();for(const path of {})if(path!==clickPath&&path!==sourcePath){{const hint=get(path);hint.catch(()=>{{}});hints.set(path,hint);}}",
            serde_json::to_string(&hints).unwrap()
        )
    } else {
        String::new()
    };
    let fallback = plan.routes.iter().any(|route| route.notfound);
    let mut cold_documents = Vec::new();
    let mut query_shells = BTreeMap::new();
    let mut exact_rows = Vec::new();
    let prelude = cold::Prelude::default();
    let mut carries_timers = false;
    let joined = crate::routes::joined(plan);
    for (url, file) in documents {
        let Some(document) = scripts.get(file) else {
            continue;
        };
        let original = String::from_utf8(files[file].clone()).map_err(|e| e.to_string())?;
        let start = document
            .activation
            .start
            .checked_sub(document.shape_bytes)
            .ok_or("Document shape table range")?;
        let activation = start..document.activation.end;
        let before = &original[..start];
        let after = &original[document.activation.end..];
        let runner = if document.draft.is_none() {
            Some(plan.boot(url).map_err(|d| d.message)?)
        } else {
            None
        };
        let name = match &document.draft {
            Some(draft) => draft.name.clone(),
            None => route_name(runner.as_ref().unwrap())?,
        };
        let mut selected_plan = plan.selection();
        crate::control::admission::hand(plan, &selected_plan);
        selected_plan.facts.route_arms = Some(selections[&name].clone());
        selected_plan
            .facts
            .authored_tab_keys
            .clone_from(&plan.facts.authored_tab_keys);
        let dynamic_url = document.pattern_shell;
        let selected_timers;
        let timers = match &document.draft {
            Some(draft) => draft.timers.as_slice(),
            None => {
                selected_timers =
                    cold_timers(&selected_plan, runner.as_ref().unwrap(), dynamic_url);
                &selected_timers
            }
        };
        // A document projected for its route alone has no other route's view to keep.
        let kept = || match document.own_selection {
            true => Err(format!(
                "{file} was projected for its route alone, but keeps its activation"
            )),
            false => Ok(()),
        };
        let stack_views = stack_views(&selected_plan);
        // A shared address can settle a different entry than the baked panes.
        if !stack_views.is_empty() && (dynamic_url || !plan.query_params.is_empty()) {
            kept()?;
            continue;
        }
        let needs_entry = needs_router(&selected_plan, timers, &stack_views);
        if literal_build && (dynamic_url || needs_entry) {
            return Err("The document needs the full route entry".into());
        }
        if needs_entry {
            kept()?;
            continue;
        }
        let index = route_indices[name.as_str()];
        let press = links.get(file).is_some_and(|hrefs| {
            hrefs
                .iter()
                .any(|href| targets[href.as_str()].is_some_and(|route| route != index))
        });
        let source = press.then(|| {
            press_manifest
                .get_or_insert_with(|| press_rows(plan, &templates, redirects))
                .sources[&name]
        });
        let emit_dynamic = |dynamic_url| -> Result<_, String> {
            let emit = |local| {
                cold::dynamic(
                    &selected_plan,
                    runner.as_ref(),
                    dynamic_url,
                    timers,
                    census,
                    press,
                    document,
                    &prelude,
                    shared_url.map(|_| index),
                    local,
                )
            };
            // A local opening holds its own route's row. An href resolved at
            // run time needs every row, so emit it again with the whole table.
            match emit(true)? {
                (_, true) => Ok(emit(false)?.0),
                (script, false) => Ok(script),
            }
        };
        let cold = if dynamic_url {
            None
        } else {
            scalar::script(
                &selected_plan,
                runner.as_ref().ok_or("Missing literal route settlement")?,
                !timers.is_empty(),
                Some(&document.sites),
                literal_build,
                document.cold.press,
            )?
        };
        if cold.is_none() && !stack_views.is_empty() {
            kept()?;
            continue;
        }
        if literal_build && cold.as_ref().is_some_and(String::is_empty) {
            return Err(format!(
                "A cold activation must keep the navigation door on route {name}"
            ));
        }
        let script = match cold {
            Some(js) if js.is_empty() && (stack_views.is_empty() || !press) => None,
            Some(js) => Some(super::scalar_cold_script(
                &selected_plan,
                timers,
                document,
                press,
                &js,
            )),
            None => Some(emit_dynamic(dynamic_url)?),
        };
        if !literal_build
            && script.is_none()
            && !url.contains('?')
            && !plan.query_params.is_empty()
            && plan.str(plan.routes[index].pattern) == url
        {
            let shell = format!("routes/{index}.html");
            let mut code = emit_dynamic(true)?;
            cold::attach_stack(plan, index, runner.as_ref(), &mut code, true, false)?;
            carries_timers |= !timers.is_empty();
            outcome.shells.push((file.clone(), shell.clone()));
            files.insert(shell.clone(), original.clone().into_bytes());
            cold_documents.push((
                shell.clone(),
                activation.clone(),
                code,
                source,
                false,
                index,
            ));
            query_shells.insert(url.as_str(), (shell, exact_rows.len()));
            exact_rows.push(serde_json::json!({"url":url,"document":file,"head_path":false}));
        }
        if let Some(mut code) = script {
            cold::attach_stack(
                plan,
                index,
                runner.as_ref(),
                &mut code,
                dynamic_url,
                literal_build,
            )?;
            carries_timers |= !timers.is_empty();
            // A dynamic URL prelude or split paint sheet already installs pane visibility rules.
            let needs_cover = joined
                && !document.covered
                && !dynamic_url
                && !crate::routes::split::active(plan, census);
            cold_documents.push((file.clone(), activation, code, source, needs_cover, index));
        } else {
            outcome.stripped.insert(file.clone());
            files.insert(file.clone(), format!("{before}{after}").into_bytes());
        }
    }
    if !query_shells.is_empty() {
        let mut rows: Vec<serde_json::Value> =
            serde_json::from_slice(&files["routes.json"]).map_err(|e| e.to_string())?;
        for row in &mut rows {
            #[cfg(test)]
            {
                manifest_rows += 1;
            }
            if let Some((url, (shell, exact))) = row["pattern"]
                .as_str()
                .and_then(|url| query_shells.get_key_value(url))
                .filter(|_| row["redirect"].is_null())
            {
                if let Some(status) = row.get("status") {
                    exact_rows[*exact]["status"] = status.clone();
                }
                row["document"] = serde_json::json!(shell);
                row["sample_url"] = serde_json::json!(format!(
                    "{url}?{}=__exact_unpublished",
                    plan.str(plan.query_params[0].name)
                ));
            }
        }
        exact_rows.reverse();
        exact_rows.append(&mut rows);
        files.insert(
            "routes.json".into(),
            serde_json::to_vec(&exact_rows).unwrap(),
        );
    }
    if !cold_documents.is_empty() {
        // Keep the original prelude when it serves every cold document.
        let keep_covering = document.edits.iter().any(|edit| edit.covering)
            && cold_documents.iter().all(|(_, _, _, _, needs, _)| *needs);
        let covering = !keep_covering && cold_documents.iter().any(|(_, _, _, _, needs, _)| *needs);
        let continuation = continuation(
            script,
            document,
            &view,
            &live,
            Handoff {
                literal_build,
                redirects,
                timers: carries_timers,
                covering,
                tabpanel_covering: crate::output::plan_has_tabpanel(plan),
                keep_covering,
                route_url: shared_url.unwrap_or_default(),
                paths: &paths,
            },
            plan.fetches.is_empty(),
        )?;
        let kernel = chunk(&mut region_files, &continuation);
        let capture = cold::capture(plan)?;
        let load = |press: Option<&PressRows>, integrity: bool| {
            let manifest = if press.is_none() {
                full_manifest.get_or_init(|| navigation_manifest(plan, &paths))
            } else {
                ""
            };
            loader(
                &kernel,
                manifest,
                &hint_setup,
                press,
                fallback,
                redirects,
                literal_build,
                integrity,
                &capture,
            )
        };
        let url_module = if let Some(url) = shared_url {
            let templates = templates
                .values()
                .map(String::as_str)
                .chain(std::iter::once(kernel.as_str()))
                .map(|path| (path, cold::sri(path)))
                .collect();
            let open = cold_documents
                .iter()
                .any(|(_, _, _, source, _, _)| source.is_none())
                .then(|| load(None, true))
                .transpose()?;
            Some(chunk(
                &mut region_files,
                &cold::module(url, &kernel, &templates, open.as_deref()),
            ))
        } else {
            None
        };
        outcome.verified_template_modules = url_module.is_some();
        let press_module = if let Some(rows) = &press_manifest {
            let press = load(Some(rows), url_module.is_some())?;
            Some(chunk(&mut region_files, &press))
        } else {
            None
        };
        let map_of = |paths: Vec<&str>| {
            cold::Map::new(
                paths
                    .into_iter()
                    .map(|path| (format!("/{path}"), format!("sha256-{}", cold::digest(path))))
                    .collect::<BTreeMap<_, _>>(),
                url_module.as_deref(),
            )
        };
        let full_map = url_module
            .is_none()
            .then(|| map_of(region_files.keys().map(String::as_str).collect()));
        if literal_build && literal::overlaps(&region_files, files) {
            return Err("A generated region overlaps an authored artifact".into());
        }
        let mut inline_loader = None;
        let mut entries = BTreeMap::new();
        for (file, activation, mut cold, source, needs_cover, index) in cold_documents {
            let press = source.zip(press_module.as_deref());
            let code = &mut cold.code;
            if covering && needs_cover {
                code.push_str("regionState.needsCover=true;");
            }
            if let Some(url) = url_module.as_deref() {
                let ready = "regionState.loadTemplate=regionModules.regionLoader(verifiedRegion);";
                let install = match press {
                    Some((row, module)) => format!(
                        "{ready}verifiedRegion({},{}).then(m=>m.default(r,regionState,{row}),{});",
                        cold::PRESS,
                        resource::quote(&cold::sri(module)),
                        cold::REFUSED,
                    ),
                    None => format!("{ready}regionModules.open(r,regionState);"),
                };
                code.push_str(GUARD[0]);
                if cold.module_url {
                    code.push_str(&install);
                } else {
                    code.push_str(cold::VERIFY);
                    code.push_str(&format!(
                        "addEventListener('DOMContentLoaded',()=>{}.then(regionModules=>{{{install}}},{}));",
                        cold::verified(url), cold::REFUSED,
                    ));
                }
            } else if let Some((row, _)) = press {
                code.push_str(&format!(
                    // Let WebKit restore the window before the module request keeps the document loading.
                    "{}addEventListener('DOMContentLoaded',()=>setTimeout(()=>import({}).then(m=>m.default(r,regionState,{row}))));\n",
                    GUARD[usize::from(literal_build)],
                    cold::PRESS,
                ));
            } else {
                if inline_loader.is_none() {
                    inline_loader = Some(load(None, false)?);
                }
                code.push_str(inline_loader.as_deref().unwrap());
            }
            let local_map;
            let route = plan.str(plan.routes[index].name);
            let template = &templates[route];
            entries.insert(
                file.clone(),
                serde_json::json!({
                    "template": format!("/{template}"), "press": press.is_some(), "route": route,
                }),
            );
            let map = if let Some(url) = url_module.as_deref() {
                let mut paths = vec![url, kernel.as_str(), template.as_str()];
                paths.extend(press.map(|(_, module)| module));
                local_map = map_of(paths);
                &local_map
            } else {
                full_map.as_ref().unwrap()
            };
            let html = files.get_mut(&file).ok_or("Missing cold document")?;
            cold.install(
                html,
                import_map,
                &file,
                activation,
                map,
                url_module.as_deref(),
                press.map(|(_, module)| module),
            );
            outcome.scripted.push(file);
        }
        let urls: BTreeMap<_, _> = templates
            .iter()
            .map(|(n, s)| (n, format!("/{s}")))
            .collect();
        let patterns: BTreeMap<_, _> = plan
            .routes
            .iter()
            .map(|row| (plan.str(row.name), plan.str(row.pattern)))
            .collect();
        census.regions = Some(serde_json::json!({
            "templates": urls,
            "patterns": patterns,
            "continuation": format!("/{kernel}"),
            "press": press_module.map(|path| format!("/{path}")),
            "shared_url": url_module.map(|path| format!("/{path}")),
            "entries": entries,
        }));
        #[cfg(test)]
        if let Some(regions) = census.regions.as_mut() {
            regions["publication_work"] = serde_json::json!({
                "manifest_rows": manifest_rows,
                "activation_bytes": census.publication_work.activation_bytes.get(),
                "url_bytes": census.publication_work.url_bytes.get(),
                "url_writes": census.publication_work.url_writes.get(),
                "max_single_write_bytes": census.publication_work.max_single_write_bytes.get(),
            });
        }
        files.append(&mut region_files);
    }
    Ok(outcome)
}

fn navigation_manifest(plan: &Plan, paths: &str) -> String {
    let rows = plan
        .routes
        .iter()
        .map(|r| {
            [
                serde_json::json!(plan.str(r.name)),
                serde_json::json!(plan.str(r.pattern)),
                serde_json::json!(r.notfound),
            ]
        })
        .collect::<Vec<_>>();
    format!(
        "const regionPaths={paths},regionRows={};",
        quote_rows(&rows)
    )
}
