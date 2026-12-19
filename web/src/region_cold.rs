//! The cold activation and its handoff to the continuation.
use super::{codes, handlers, top};
use super::{literal, Document};
use crate::{active, census::Census, plan::Plan, projection, resource};
use exact_core_engine::DevStyleSnapshot;
use exact_plan::Opcode;
use std::collections::BTreeSet;
use std::{cell::OnceCell, collections::BTreeMap};

const URL_BINDINGS: &str = "routeRows,paramNames,routePathname,routeURL,urlEncode";

pub(super) fn digest(path: &str) -> &str {
    path.trim_start_matches("regions/").trim_end_matches(".js")
}

pub(super) fn sri(path: &str) -> String {
    format!(
        "sha256-{}=",
        digest(path).replace('-', "+").replace('_', "/")
    )
}

pub(super) fn verified(path: &str) -> String {
    format!(
        "verifiedRegion({},{})",
        resource::quote(path),
        resource::quote(&sri(path))
    )
}

pub(super) const VERIFY: &str = include_str!("region-verified.js");
/// The name a boot that opens a press loader binds its address to, in the first statement of
/// its script, where the host reads it; the boot opens the loader only through this name.
pub(super) const PRESS: &str = "regionPress";
pub(super) const REFUSED: &str = "error=>console.error(error)";

/// The shared URL module: the route URL code, the integrity of each region module, the
/// verifying loader and, for documents without a press loader, the door. It begins with the
/// continuation its integrity table admits, which its door opens; the host reads it there.
pub(super) fn module(
    url: &str,
    continuation: &str,
    integrity: &std::collections::BTreeMap<&str, String>,
    loader: Option<&str>,
) -> String {
    let continuation = super::continuation_declaration(continuation);
    let integrity = serde_json::to_string(integrity).unwrap();
    let verify: String = include_str!("region-integrity.js")
        .lines()
        .map(str::trim)
        .collect();
    let open = loader.map_or_else(String::new, |loader| {
        format!("export function open(r,regionState){{{loader}}}")
    });
    format!("{continuation}{url}export {{{URL_BINDINGS}}};const regionIntegrity={integrity};{verify}{open}")
}

pub(super) struct Map {
    pub(super) markup: String,
    digest: String,
}

impl Map {
    pub(super) fn new(integrity: impl serde::Serialize, url_module: Option<&str>) -> Self {
        let mut imports = serde_json::json!({"regions/": "/regions/"});
        if let Some(module) = url_module {
            imports["regions/url"] = format!("/{module}").into();
        }
        let map = serde_json::json!({"imports": imports, "integrity": integrity}).to_string();
        let map = crate::sanitize::escape_inline_script(&map);
        let digest = crate::chunk_api::inline_digest(map.as_bytes());
        let mut markup = String::from("<script type=\"importmap\">");
        markup.push_str(&map);
        markup.push_str("</script>");
        Self { markup, digest }
    }

    pub(super) fn attach(&self, maps: &mut crate::chunk_api::ImportMap, file: &str, start: usize) {
        maps.insert(
            file.to_owned(),
            (start..start + self.markup.len(), self.digest.clone()),
        );
    }
}

pub(super) struct ColdScript {
    pub(super) code: String,
    pub(super) module_url: bool,
    reads_url: bool,
}

impl ColdScript {
    pub(super) fn inline(code: String) -> Self {
        Self {
            code,
            module_url: false,
            reads_url: false,
        }
    }

    pub(super) fn install(
        mut self,
        html: &mut Vec<u8>,
        import_map: &mut crate::chunk_api::ImportMap,
        file: &str,
        activation: std::ops::Range<usize>,
        map: &Map,
        shared_url: Option<&str>,
        press: Option<&str>,
    ) {
        let press = press.map_or_else(String::new, |path| {
            format!("const {PRESS}={};", resource::quote(path))
        });
        if self.module_url {
            map.attach(import_map, file, activation.start);
            let verified = verified(shared_url.expect("A shared cold boot needs its URL module"));
            let load =
                format!("{verified}.then(regionModules=>{{const {{{URL_BINDINGS}}}=regionModules;");
            let close = format!("}},{REFUSED});</script>");
            html.splice(
                activation,
                map.markup.bytes()
                    .chain("<script type=\"module\" data-exact-region-boot>".bytes())
                    .chain(press.bytes())
                    .chain(VERIFY.bytes())
                    .chain(load.bytes())
                    .chain("const regionScript=document.querySelector('body > script[data-exact-region-boot]');regionScript.previousElementSibling.remove();".bytes())
                    .chain(self.code.bytes())
                    .chain(close.bytes()),
            );
        } else {
            // The host requires a recorded policy for every boot of a shared publication.
            const OPEN: &str = "<script>";
            assert!(
                self.code.starts_with(OPEN),
                "An inline cold boot opens its script"
            );
            let open = match shared_url {
                Some(_) => "<script data-exact-region-boot>",
                None => OPEN,
            };
            self.code
                .replace_range(..OPEN.len(), &format!("{open}{press}"));
            self.code.push_str("})();</script>");
            let start = activation.start + self.code.len();
            map.attach(import_map, file, start);
            html.splice(activation, self.code.bytes().chain(map.markup.bytes()));
        }
    }
}

// Static documents already have the selected stack. A pattern shell must bind
// the ancestors to the parameters of the actual request.
pub(super) fn attach_stack(
    plan: &Plan,
    index: usize,
    runner: Option<&DevStyleSnapshot>,
    script: &mut ColdScript,
    dynamic: bool,
    literal: bool,
) -> Result<(), String> {
    let code = &mut script.code;
    if !dynamic {
        let (leaf, parents) = runner
            .and_then(|runner| crate::routes::split::selected_stack(plan, runner))
            .and_then(|stack| stack.split_last())
            .ok_or("Missing cold route settlement")?;
        let mut visits = String::new();
        for parent in parents {
            exact_data_seam::encoding::value_json(parent, &mut visits);
            visits.push(',');
        }
        // A path can share its head document across several opening queries.
        if script.reads_url {
            visits.push_str("routeTop()");
        } else {
            exact_data_seam::encoding::value_json(leaf, &mut visits);
        }
        let visits = crate::sanitize::escape_inline_script(&visits);
        code.push_str(&format!("regionState.stack=[{visits}];"));
        if literal {
            code.push_str("regionState.stack.at(-1)[2]=coldAddress.url;");
        }
        return Ok(());
    }

    code.push_str("regionState.stack=[routeTop()];");
    let parents = ancestors(plan, index);
    let contexts = tab_contexts(plan);
    if contexts {
        code.push_str("if(d.ctx)regionState.stack.unshift([0,d.ctx.row.name,d.ctx.url,'',regionState.stack[0][4].map(()=>''),'']);else{");
    }
    if !parents.is_empty() {
        let bound = parents.iter().any(|&i| captured(plan, i));
        code.push_str("{const stack=regionState.stack,leaf=stack[0];");
        if bound {
            code.extend(include_str!("route-ancestor.js").lines().map(str::trim));
            code.push_str(
                "const params=Object.fromEntries(paramNames.map((n,i)=>[n,leaf[4][i]]));",
            );
            code.push_str(&format!("for(const i of {parents:?}){{"));
            code.push_str("const a=routeAncestor(routeRows[i],params);if(a)stack.unshift([0,a.row.name,a.url,'',paramNames.map(n=>a.params[n]||''),'']);}");
        } else {
            for i in parents {
                let parent = &plan.routes[i];
                let name = resource::quote(plan.str(parent.name));
                let url = exact_location::url::canonical(plan.str(parent.pattern));
                let url = resource::quote(&url);
                code.push_str(&format!(
                    "stack.unshift([0,{name},{url},'',leaf[4].map(()=>''),'']);"
                ));
            }
        }
        code.push('}');
    }
    if contexts {
        code.push('}');
    }
    Ok(())
}

fn ancestors(plan: &Plan, index: usize) -> Vec<usize> {
    let row = &plan.routes[index];
    let mut next = if row.notfound {
        plan.routes
            .iter()
            .position(|r| !r.notfound && r.parent.is_none())
    } else {
        row.parent.map(|id| id.0 as usize)
    };
    let mut chain = Vec::new();
    while let Some(i) = next {
        chain.push(i);
        next = plan.routes[i].parent.map(|id| id.0 as usize);
    }
    chain
}

fn captured(plan: &Plan, index: usize) -> bool {
    plan.str(plan.routes[index].pattern)
        .split('/')
        .any(|p| p.starts_with(':'))
}

fn tab_contexts(plan: &Plan) -> bool {
    plan.routes
        .iter()
        .filter(|r| !r.notfound && r.tab)
        .nth(1)
        .is_some()
}

pub(super) fn capture(plan: &Plan) -> Result<String, String> {
    use crate::route_scroll::{private_paths, private_pattern, scroll_kinds, scroll_selector};
    use crate::routes::{expanded, scope_key, select_template};
    let (key, _) = scope_key(plan)?;
    let mut script = format!("const scopeKey={};", resource::quote(&key));
    let tabs = expanded(plan);
    if tabs {
        let roots: Vec<_> = plan
            .routes
            .iter()
            .filter(|r| !r.notfound && r.parent.is_none())
            .map(|r| {
                (
                    plan.str(r.name),
                    exact_location::url::canonical(plan.str(r.pattern)),
                )
            })
            .collect();
        let rows = crate::sanitize::escape_inline_script(&serde_json::json!(roots).to_string());
        script.push_str(&format!("const regionRoots={rows};"));
    }
    let kinds = scroll_kinds(plan);
    if !kinds.is_empty() {
        let selector = resource::quote(&scroll_selector(plan, &kinds, true));
        script.push_str(&format!("const regionScrollers={selector};"));
    }
    let private = private_paths(plan).then(|| private_pattern(plan)).flatten();
    if let Some(pattern) = &private {
        script.push_str(&format!("const privateKey={pattern};"));
    }
    let nodes = crate::route_scroll::capture_nodes(
        plan,
        &kinds,
        "r.inert||r.hidden?[]:r.querySelectorAll(regionScrollers)",
        "[routePath(n),n.scrollLeft,n.scrollTop,null]",
        false,
    );
    let capture = crate::control_emission::parts(
        include_str!("region-capture.js"),
        &[("capture-nodes", &nodes)],
    )?;
    let capture = select_template(&capture, "scroll", !kinds.is_empty());
    let capture = select_template(&capture, "private", private.is_some());
    let capture = crate::events::replace_once(
        &capture,
        "/*route.valid*/",
        include_str!("route-valid.js").trim(),
    )?;
    let capture = select_template(&capture, "tabs", tabs);
    script.push_str(include_str!("route-path.js").trim());
    script.extend(capture.lines().map(str::trim));
    Ok(script)
}

pub(super) fn cold_entry(press: bool) -> &'static str {
    if press {
        ""
    } else {
        ",entry:location.pathname+location.search"
    }
}

#[derive(Default)]
pub(super) struct Prelude {
    full: OnceCell<String>,
    parameters: OnceCell<BTreeMap<String, usize>>,
}

impl Prelude {
    fn timer_route(&self, plan: &Plan, index: usize) -> String {
        use crate::routes::codec;

        let mut spec = codec::CodecSpec::from_plan(plan);
        let parameters = self.parameters.get_or_init(|| {
            spec.param_names()
                .into_iter()
                .enumerate()
                .map(|(i, name)| (name, i))
                .collect()
        });
        let mut entry = format!("const coldParams=Array({}).fill('');", parameters.len());
        for name in spec.routes[index].path_params() {
            entry.push_str(&format!(
                "coldParams[{}]=d.params[{}];",
                parameters[name],
                resource::quote(name)
            ));
        }
        if spec.routes.len() > 1 {
            let name = plan.str(plan.routes[index].name);
            spec.routes.retain(|r| r.name == name);
            spec.redirects.clear();
        }
        codec::emit_codec(&spec)
            + OPEN_URL
            + &entry
            + "const routeTop=()=>[0,d.row.name,d.url,'',coldParams,''];let nav;"
    }
}

const OPEN_URL: &str = "let d;try{d=routeURL(location.pathname+location.search,true);}catch(refusal){r.textContent=JSON.stringify(refusal);return;}";

/// The cold script, and whether it resolves a route href with only a local route row.
pub(super) fn dynamic(
    plan: &Plan,
    runner: Option<&DevStyleSnapshot>,
    dynamic_url: bool,
    timers: &[usize],
    census: &Census,
    press: bool,
    document: &Document,
    shared_prelude: &Prelude,
    shared_route: Option<usize>,
    local: bool,
) -> Result<(ColdScript, bool), String> {
    let mut cold_plan = plan.select_timers(timers);
    crate::control::admission::hand(plan, &cold_plan);
    cold_plan.facts.route_arms = plan.facts.route_arms.clone();
    cold_plan
        .facts
        .authored_tab_keys
        .clone_from(&plan.facts.authored_tab_keys);
    cold_plan.facts.cold_region = Some(crate::plan::ColdRegion {
        prelude: String::new(),
        has_url: dynamic_url || census.literal_regions,
        module_url: false,
        slots: Vec::new(),
    });
    let mut lowered = codes(&cold_plan);
    lowered.extend(resource::outlet_key(&cold_plan));
    // Validation can run an unread derive after a visible action writes one of its inputs.
    if crate::bindings::selection(&cold_plan).0 {
        for (id, derive) in cold_plan.derives.iter().enumerate() {
            if crate::derive::validates(&cold_plan, id as u32) {
                lowered.push(derive.body);
            }
        }
    }
    let has_url = dynamic_url
        || lowered
            .iter()
            .any(|&code| crate::url_inputs::reads(&cold_plan, code, false).is_some());
    // A literal region reads its address from its own opening, as its entry.
    let reads_url = dynamic_url || has_url && !census.literal_regions;
    let module_url = shared_route.is_some() && reads_url && timers.is_empty();
    let local_url = shared_route.filter(|&i| {
        local
            && !module_url
            && !tab_contexts(plan)
            && !ancestors(plan, i).iter().any(|&a| captured(plan, a))
    });
    #[cfg(test)]
    let local_url = local_url.filter(|_| !plan.facts.publication_work.inline_timer_tables);
    let mut prelude = if reads_url {
        let split = crate::routes::split::active(plan, census);
        let cover = || {
            crate::output::covering_script_if(
                crate::routes::joined(plan) && !split,
                crate::output::plan_has_tabpanel(plan),
            )
        };
        if let Some(index) = local_url {
            cover() + &shared_prelude.timer_route(plan, index)
        } else {
            let mut prelude = if module_url {
                cover()
            } else {
                shared_prelude
                    .full
                    .get_or_init(|| crate::routes::prelude(plan, false, split))
                    .clone()
            };
            prelude.push_str(OPEN_URL);
            prelude.push_str("const routeTop=()=>[0,d.row.name,d.url,'',paramNames.map(n=>d.params[n]||''),''];let nav;");
            prelude
        }
    } else {
        let mut entry = String::new();
        exact_data_seam::encoding::value_json(
            &top(runner.ok_or("Missing cold route settlement")?)?,
            &mut entry,
        );
        let entry = crate::sanitize::escape_inline_script(&entry);
        if census.literal_regions {
            format!(
                "{}const routeEntry={entry};routeEntry[2]=coldAddress.url;const routeTop=()=>routeEntry;let nav;",
                literal::opening(plan)
            )
        } else {
            format!("const routeEntry={entry};const routeTop=()=>routeEntry;let nav;")
        }
    };
    prelude.push_str(&crate::admission::clock::cold_origin(plan, timers));
    let reached = active::walk(&cold_plan, lowered)
        .into_iter()
        .filter(|i| matches!(i.op, Opcode::LoadSlot | Opcode::StoreSlot))
        .map(|i| i.args[0] as u32)
        .filter(|id| Some(exact_plan::SlotsId(*id)) != plan.router)
        .collect::<BTreeSet<_>>();
    let cold = cold_plan.facts.cold_region.as_mut().unwrap();
    cold.prelude = prelude;
    cold.has_url = has_url || census.literal_regions;
    cold.module_url = module_url;
    cold.slots = reached.into_iter().collect();
    let mut local = Census::default();
    #[cfg(test)]
    {
        local.publication_work = census.publication_work.clone();
    }
    local.length_stops = census.length_stops.clone();
    local.title.clone_from(&census.title);
    local.literal_regions = census.literal_regions;
    // Both openings share the continuation, so empty route guards have no cold work.
    local.shared_region_url = shared_route.is_some() && reads_url;
    local.row_markup.clone_from(&census.row_markup);
    local.scheme_cookie.clone_from(&census.scheme_cookie);
    let mut page = projection::Page::default();
    page.cold = document.cold;
    page.deferred_href = document.deferred_href;
    crate::routes::script(&cold_plan, &mut page, &mut local)?;
    crate::control::activate(&cold_plan, &mut page)?;
    projection::nodes::runtime(&cold_plan, &mut page.activation)?;
    crate::markup::row::finish(&mut local, &mut page);
    if census.literal_regions && !local.refusals.is_empty() {
        return Err("A literal cold region did not emit".into());
    }
    let body = page
        .activation
        .strip_prefix("<script>(()=>{")
        .and_then(|s| s.strip_suffix("})();</script>"))
        .ok_or("cold region wrapper")?;
    let mut bridge = resource::slots(&cold_plan)
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let target = resource::slots(plan)
                .binary_search(id)
                .expect("cold slot belongs to the plan");
            format!("Object.defineProperty(regionState.slots,{target},{{get:()=>s{i}}});")
        })
        .collect::<String>();
    let mut retire = "hidden=true;".to_owned();
    if !timers.is_empty() {
        bridge.push_str(&crate::admission::clock::handoff(timers));
        retire.push_str(crate::admission::clock::retire(
            timers.iter().any(|&i| plan.timers[i].frame),
        ));
    }
    if let Some(hooks) = &page.control_hooks {
        retire.push_str(hooks.retire());
    }
    if crate::control::admission::outside(&cold_plan)
        || handlers(&cold_plan).contains(&exact_plan::EventKind::Submit)
    {
        retire.push_str("r.removeEventListener('submit',regionState.submit);");
    }
    let entry = cold_entry(press);
    let opening = if module_url {
        ""
    } else {
        crate::expr::SCRIPT_START
    };
    let script = ColdScript {
        reads_url,
        code: format!("{opening}const regionState={{slots:[]{entry}}};{body}{bridge}regionState.retire=()=>{{{retire}}};"),
        module_url,
    };
    Ok((
        script,
        local_url.is_some() && (page.route_href || cold_plan.facts.route_href.get()),
    ))
}
