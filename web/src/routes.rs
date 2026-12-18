//! Pattern documents and their URL projection (LLP 1172.011).
use crate::route_scroll::{client, private_paths, scalar_session, scroll_kinds, scroll_session};
use crate::{
    active::events::replace_once,
    census::Census,
    diagnostic::{refusal, STATIC},
    plan::Plan,
    projection::{nodes, props, Page},
};
use serde_json::json;
use std::collections::{BTreeSet, HashSet};
#[path = "route_codec.rs"]
pub(crate) mod codec;
pub(crate) use codec::emit_guards;
#[path = "route_instances.rs"]
mod route_instances;
pub(crate) use route_instances::instances;
#[path = "route_kept.rs"]
mod kept;
pub(crate) use kept::build_note as kept_values_note;
pub(crate) use kept::{opening_address, standalone, InstanceSlots};
#[path = "route_fragments.rs"]
mod fragments;
#[path = "route_moves.rs"]
mod moves;
use fragments::fragment_href;
pub(crate) use fragments::fragment_link;
#[path = "route_requests.rs"]
pub(crate) mod requests;
#[path = "route_split.rs"]
pub(crate) mod split;

pub(crate) fn has_navigate_handler(plan: &Plan) -> bool {
    plan.handlers
        .iter()
        .any(|h| h.event == exact_plan::EventKind::Navigate)
}

pub(crate) fn input(plan: &Plan) -> bool {
    plan.router.is_some()
        && (has_navigate_handler(plan)
            || plan.bindings.iter().any(|b| {
                b.kind == exact_plan::BindingKind::Prop
                    && b.id == exact_kernel_style::PropId::Href as u16
            }))
}
#[path = "route_locations.rs"]
mod locations;
use locations::{declared_rows, location_table};
pub(crate) use locations::{location_params, location_rows, CheckedLocations, LocationLookup};

pub(crate) fn address(plan: &Plan, raw: &str) -> Result<String, String> {
    if plan.route_params.is_empty()
        && plan.redirects.is_empty()
        && !plan.routes.iter().any(|r| r.tab)
    {
        location_table(plan, |table| match table.open(raw) {
            Ok(value) => table.url(&value).map_err(|e| e.to_string()),
            Err(error)
                if error.reason == exact_location::Reason::UnknownRoute
                    && plan.routes.iter().any(|r| r.notfound) =>
            {
                table.unmatched_url(raw).map_err(|e| e.to_string())
            }
            Err(error) => Err(error.to_string()),
        })
    } else {
        let (rows, params, queries) = declared_rows(plan);
        let enum_lists: Vec<Vec<&str>> = plan
            .route_params
            .iter()
            .map(|p| {
                let raw = plan.str(p.enum_values);
                if raw.is_empty() {
                    Vec::new()
                } else {
                    raw.split(',').collect()
                }
            })
            .collect();
        let typed_params: Vec<exact_location::DeclaredParam<'_>> = plan
            .route_params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let kind = match p.kind {
                    exact_plan::RouteParamKind::Text => exact_location::Kind::Text,
                    exact_plan::RouteParamKind::SafeUint => exact_location::Kind::SafeUint,
                    exact_plan::RouteParamKind::SafeInt => exact_location::Kind::SafeInt,
                    exact_plan::RouteParamKind::Bool => exact_location::Kind::Bool,
                    exact_plan::RouteParamKind::Enum => {
                        exact_location::Kind::Enum(enum_lists[i].as_slice())
                    }
                };
                let def = plan.str(p.default_value);
                exact_location::DeclaredParam {
                    route_index: p.route.0 as usize,
                    name: plan.str(p.name),
                    kind,
                    required: p.required,
                    identity: p.identity,
                    default_value: (!def.is_empty()).then_some(def),
                }
            })
            .collect();
        let redirect_maps: Vec<Vec<(&str, &str)>> = plan
            .redirects
            .iter()
            .map(|rd| {
                plan.str(rd.param_map)
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .filter_map(|pair| pair.split_once('='))
                    .collect()
            })
            .collect();
        let redirects: Vec<exact_location::Redirect<'_>> = plan
            .redirects
            .iter()
            .enumerate()
            .filter_map(|(i, rd)| {
                let target = plan.routes.get(rd.to_route.0 as usize)?;
                Some(exact_location::Redirect {
                    from_pattern: plan.str(rd.from_pattern),
                    to_route: plan.str(target.name),
                    param_map: &redirect_maps[i],
                    status: rd.status as u16,
                })
            })
            .collect();
        exact_location::canonical_resolved(
            &rows,
            &params,
            &queries,
            &typed_params,
            &redirects,
            true,
            Some(raw),
        )
        .map_err(|e| e.to_string())
    }
}

pub(crate) fn hint_routes(
    plan: &Plan,
    addresses: BTreeSet<String>,
) -> Result<BTreeSet<String>, String> {
    let (rows, params, queries) = declared_rows(plan);
    exact_location::match_route_names(&rows, &params, &queries, &addresses)
        .map_err(|e| e.to_string())
}

fn is_scheme_relative(trimmed: &str) -> bool {
    trimmed.starts_with("//")
        || trimmed.starts_with("/\\")
        || trimmed.starts_with("\\/")
        || trimmed.starts_with("\\\\")
}

/// True when `raw` (ignoring leading/trailing ASCII spaces) is a single-slash or
/// single-backslash path-absolute URL (excluding scheme-relative prefixes).
pub(crate) fn is_path_href(raw: &str) -> bool {
    let base = raw
        .split_once('#')
        .map_or(raw, |(b, _)| b)
        .trim_matches(' ');
    (base.starts_with('/') || base.starts_with('\\')) && !is_scheme_relative(base)
}

pub(crate) fn href(plan: &Plan, raw: &str) -> Result<String, String> {
    let (base, fragment) = raw
        .split_once('#')
        .map_or((raw, None), |(b, f)| (b, Some(f)));
    let base = base.trim_matches(' ');
    if is_scheme_relative(base) {
        return Err("Unsafe href".into());
    }
    let base = if base.is_empty() {
        String::new()
    } else if base
        .find([':', '/', '\\', '?', '#'])
        .is_some_and(|c| c > 0 && base.as_bytes()[c] == b':')
    {
        base.to_owned()
    } else if plan.router.is_some() && (base.starts_with('/') || base.starts_with('\\')) {
        let (path, query) = base
            .split_once('?')
            .map_or((base, None), |(p, q)| (p, Some(q)));
        let normalized = if path.contains('\\') {
            let mut out = path.replace('\\', "/");
            if let Some(q) = query {
                out.push('?');
                out.push_str(q);
            }
            out
        } else {
            base.to_owned()
        };
        address(plan, &normalized)?
    } else {
        exact_location::url::canonical(base)
    };
    Ok(base + &fragment.map_or(String::new(), |f| format!("#{f}")))
}
pub(crate) fn href_helper(plan: &Plan) -> Result<String, String> {
    let source = crate::sanitize::route_href_runtime_js(&[]);
    if plan.facts.fragment_href.get() {
        fragment_href(&source)
    } else {
        Ok(source)
    }
}
fn navigation_helpers(
    plan: &Plan,
    scroll: bool,
    deferred: bool,
    startup: bool,
    fragments: bool,
    literal_regions: bool,
) -> Result<String, String> {
    let authored = has_navigate_handler(plan);
    let (mode, reset) = if scroll {
        ("scroll:'manual',", "routeScrollRestore(false);")
    } else {
        ("", "")
    };
    let mut js = checked_route_hooks(
        include_str!("route-links.js").into(),
        &[
            ("/*startup*/", if startup { "adoption||" } else { "" }),
            (
                "/*hash1*/).url",
                if plan.facts.route_options.stack_hash {
                    "+url.hash).url+url.hash"
                } else if fragments {
                    "+url.hash).url"
                } else {
                    ").url"
                },
            ),
            (
                "/*hash2*/",
                if fragments || plan.facts.route_options.stack_hash {
                    "+url.hash"
                } else {
                    ""
                },
            ),
            (
                "/*fragment*/\n",
                if fragments {
                    "  if(anchor&&r.contains(anchor)&&event.cancelable&&windowRepeatFragment(event.destination.url)){event.preventDefault();return true;}\n"
                } else {
                    ""
                },
            ),
            (
                "/*listener*/",
                if deferred {
                    "const regionLink=event=>{if(regionState.native)return true;"
                } else {
                    "navigation.addEventListener('navigate',event=>{"
                },
            ),
            (
                "/*action*/",
                if authored && crate::active::events::hover(plan) {
                    "if(owner){if(!owner._retired)owner._navigateRun({location:raw,stopPropagation(){}});return;}"
                } else if authored {
                    "if(owner){owner._navigateRun({location:raw,stopPropagation(){}});return;}"
                } else {
                    ""
                },
            ),
            (
                "/*owner*/",
                if authored {
                    "let owner=anchor;while(owner&&!owner._navigateRun)owner=owner.parentElement;owner??=r.querySelector('[data-route-navigate]');"
                } else {
                    "const owner=null;"
                },
            ),
        ],
    )?;
    if plan.facts.route_href.get()
        || (plan.facts.tx_split
            && plan.bindings.iter().any(|b| {
                b.kind == exact_plan::BindingKind::Prop
                    && b.id == exact_kernel_style::PropId::Href as u16
            }))
    {
        js = href_helper(plan)? + &js;
    }
    let prepare = deferred && crate::regions::redirects(plan);
    if literal_regions {
        js.push_str("const name=routeURL(destination).row.name;");
    }
    if deferred {
        js.push_str("routeCapture();");
    }
    // Interception commits a new entry before the handler runs. Let an
    // authored return to an ancestor pop its original entry and restore focus.
    if !deferred
        && authored
        && plan.facts.route_options.client_shell
        && plan.route_guards.is_empty()
    {
        js.push_str(concat!(
            "if(event.cancelable&&anchor&&owner&&r.contains(anchor)&&",
            "nav.stack.slice(0,-1).some(e=>e[2]===destination)){",
            "event.preventDefault();queueMicrotask(()=>routeInput(destination,owner));return;}"
        ));
    }
    js.push_str("  event.intercept({focusReset:'manual',");
    js.push_str(mode);
    if deferred {
        js.push_str("async handler(){traversing='link';try{");
        if literal_regions {
            js.push_str(concat!(
                "const factory=await regionLoad(name,event.signal);",
                "event.signal.throwIfAborted();",
                "regionPrepareView(name,factory,destination)();",
                "}catch(error){regionFallback(event,error);",
            ));
        } else if prepare {
            js.push_str(concat!(
                "await regionLoad(routeURL(destination).row.name);",
                "const draft=await regionPrepare(destination,owner,event.signal);",
                "event.signal.throwIfAborted();",
                "turn(draft.apply);",
                "}catch(error){regionFallback(event,error);",
            ));
        } else {
            js.push_str(concat!(
                "await regionLoad(routeURL(destination).row.name);",
                "event.signal.throwIfAborted();",
                "routeInput(destination,owner);",
                "}catch(error){regionFallback(event,error);",
            ));
        }
        js.push_str("}finally{traversing=false;}");
        js.push_str(reset);
        js.push_str("}});\n");
    } else if plan.facts.tx_split {
        js.push_str(crate::tx_opt::TX_NAV_HANDLER);
        js.push_str(reset);
        js.push_str("}}});\n");
    } else {
        js.push_str("handler(){traversing='link';try{routeInput(destination,owner);}finally{traversing=false;");
        js.push_str(reset);
        js.push_str("}}});\n");
    }
    if deferred {
        js.push_str("return true;};\nregionListen(navigation,'navigate',event=>{if(!regionLink(event))routeCapture();});\n");
    } else {
        js.push_str("});\n");
    }
    Ok(js)
}
pub(crate) fn has_pattern_shell(plan: &Plan) -> bool {
    plan.routes.iter().any(|r| {
        plan.str(r.pattern).contains(':') && !crate::static_pages::is_static_pages_route(plan, r)
    })
}

pub(crate) fn enabled(plan: &Plan) -> bool {
    plan.router.is_some()
        && (has_navigate_handler(plan)
            || expanded(plan) && crate::route_scroll::client(plan)
            || (split::selected(plan) || crate::route_window::enabled(plan))
                && !plan.handlers.is_empty()
            || crate::admission::clock::enabled(plan)
            || crate::window_mode::enabled(plan)
            || has_pattern_shell(plan)
            || !plan.query_params.is_empty()
            || crate::url_inputs::needed(plan)
            || scalar_session(plan)
            || crate::static_pages::is_scalar_session(plan))
}
type DocumentResult =
    Result<(Vec<(String, String)>, Vec<u8>, BTreeSet<String>), Box<exact_diag::Diagnostic>>;

pub(crate) fn literal_documents(
    plan: &crate::plan::Plan,
) -> Result<Vec<(String, String)>, Box<exact_diag::Diagnostic>> {
    if plan.routes.is_empty() {
        return Ok(vec![("/".into(), "index.html".into())]);
    }
    let mut routes = Vec::new();
    for route in &plan.routes {
        let url = plan.str(route.pattern);
        if route.notfound {
            if route.render != exact_plan::RenderPolicy::Build || !plan.str(route.pages).is_empty()
            {
                return Err(refusal(
                    STATIC,
                    "Authored notfound route needs build-time rendering",
                    "Declare notfound with render=build and a static view",
                )
                .into());
            }
            let mut missing = "/__exact_notfound".to_string();
            while plan
                .routes
                .iter()
                .any(|r| !r.notfound && plan.str(r.pattern) == missing)
            {
                missing.push('_');
            }
            if routes.iter().any(|(_, file)| file == "404.html") {
                return Err(refusal(
                    crate::diagnostic::INPUT,
                    "The notfound route repeats an output",
                    "Declare one notfound route",
                )
                .into());
            }
            routes.push((missing, "404.html".into()));
            continue;
        }
        if crate::static_pages::is_static_pages_route(plan, route) {
            crate::static_pages::push_static_documents(plan, route, &mut routes, None)?;
            continue;
        }
        if route.render != exact_plan::RenderPolicy::Build
            || !plan.str(route.pages).is_empty()
            || !url.starts_with('/')
            || (url != "/"
                && url.split('/').skip(1).any(|s| {
                    s.is_empty()
                        || s == "."
                        || s == ".."
                        || !s
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                }))
        {
            return Err(refusal(
                STATIC,
                format!("Route {url} needs request-time route enumeration"),
                "Declare a literal path with render=build",
            )
            .into());
        }
        let file = if url == "/" {
            "index.html".into()
        } else {
            format!("{}/index.html", url.trim_matches('/'))
        };
        if routes.iter().any(|(_, f)| *f == file) {
            return Err(refusal(
                crate::diagnostic::INPUT,
                format!("Route {url} repeats an output"),
                "Give each route a unique path",
            )
            .into());
        }
        routes.push((url.to_string(), file));
    }
    Ok(routes)
}

pub(crate) fn documents(plan: &Plan, exact_paths: bool) -> DocumentResult {
    let shell = plan.facts.route_options.client_shell;
    if shell
        && (exact_paths
            || !stateful(plan)
            || !plan.routes.iter().any(|r| plan.str(r.pattern) == "/")
            || plan
                .routes
                .iter()
                .any(|r| r.render != exact_plan::RenderPolicy::Client))
    {
        return Err(refusal(STATIC, "Cannot publish a single client shell",
            "Use a stateful router at /, client-rendered routes and a pattern-capable host, or remove web_routes.client_shell").into());
    }
    let mut documents = vec![];
    let mut rows = vec![];
    let mut shells = BTreeSet::new();
    for (i, r) in plan.routes.iter().enumerate() {
        let pattern = plan.str(r.pattern);
        if crate::static_pages::is_static_pages_route(plan, r) {
            crate::static_pages::push_static_documents(plan, r, &mut documents, Some(&mut rows))?;
            continue;
        }
        if !plan.str(r.pages).is_empty() {
            return Err(crate::static_pages::refuse_external_pages(
                pattern,
                "needs page enumeration",
                "Use a pure compile-time `pages=` expression or one shell document per route pattern",
            ));
        }
        if shell {
            if r.notfound {
                rows.push(json!({"notfound":true,"document":"index.html","status":404}));
            } else {
                rows.push(json!({"pattern":pattern,"document":"index.html"}));
            }
            continue;
        }
        if r.notfound {
            if r.render != exact_plan::RenderPolicy::Build && !joined(plan) {
                return Err(refusal(
                    STATIC,
                    "Authored notfound route needs build-time rendering",
                    "Declare notfound with render=build and a static view",
                )
                .into());
            }
            documents.push((
                format!(
                    "/{}",
                    vec![
                        "__exact_notfound";
                        plan.routes
                            .iter()
                            .map(|r| plan.str(r.pattern).split('/').count())
                            .max()
                            .unwrap()
                            + 1
                    ]
                    .join("/")
                ),
                "404.html".into(),
            ));
            continue;
        }
        let parameter = pattern.split('/').any(|s| s.starts_with(':'));
        if exact_paths && parameter {
            return Err(refusal(
                STATIC,
                format!("Route {pattern} needs a pattern-capable host"),
                "Deploy this publication to a host that reads routes.json",
            )
            .into());
        }
        let document = if parameter {
            let file = format!("routes/{i}.html");
            shells.insert(file.clone());
            file
        } else if pattern == "/" {
            "index.html".into()
        } else {
            format!("{}/index.html", pattern.trim_matches('/'))
        };
        let sample = pattern
            .split('/')
            .map(|s| {
                if s.starts_with(':') {
                    "__exact_param"
                } else {
                    s
                }
            })
            .collect::<Vec<_>>()
            .join("/");
        if !parameter && pattern != "/" {
            rows.push(crate::static_pages::literal_escape_redirect_row(
                pattern, &document,
            ));
        }
        documents.push((sample, document.clone()));
        rows.push(json!({"pattern":pattern,"document":document}));
    }
    for rd in &plan.redirects {
        if let Some(target) = plan.routes.get(rd.to_route.0 as usize) {
            let from = plan.str(rd.from_pattern);
            let to = plan.str(target.pattern);
            let param_map = plan.str(rd.param_map);
            let mut row = json!({
                "pattern": from,
                "redirect": to,
                "status": rd.status,
            });
            if !param_map.is_empty() {
                row["param_map"] = json!(param_map);
            }
            rows.push(row);
        }
    }
    if shell {
        documents.push(("/".into(), "index.html".into()));
        shells.insert("index.html".into());
    }
    Ok((documents, serde_json::to_vec(&rows).unwrap(), shells))
}
pub(crate) fn pane_attr(plan: &Plan, site: usize, covered: &str) -> String {
    if crate::projection::props::has_prop(plan, site, exact_kernel_style::PropId::Inert) {
        format!("'data-route-pane':({covered}?'':null)")
    } else {
        "'data-route-pane':''".into()
    }
}
pub(crate) fn prelude(plan: &Plan, covered_in_head: bool, split: bool) -> String {
    crate::output::covering_script_if(
        joined(plan) && !covered_in_head && !split,
        crate::output::plan_has_tabpanel(plan),
    ) + &url_prelude(plan)
}

#[derive(Clone, Copy)]
struct ParameterName<'a> {
    text: &'a str,
    #[cfg(test)]
    comparisons: &'a std::cell::Cell<usize>,
}

impl std::hash::Hash for ParameterName<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.text.hash(state);
    }
}

impl PartialEq for ParameterName<'_> {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(test)]
        self.comparisons.set(self.comparisons.get() + 1);
        self.text == other.text
    }
}

impl Eq for ParameterName<'_> {}

pub(crate) fn path_parameter_names<'a>(
    plan: &'a Plan<'_>,
    mut first: impl FnMut(&'a str) -> bool,
) -> Vec<&'a str> {
    let mut names = vec![];
    for r in &plan.routes {
        for name in plan
            .str(r.pattern)
            .split('/')
            .filter_map(|p| p.strip_prefix(':'))
        {
            if first(name) {
                names.push(name);
            }
        }
    }
    names
}

#[cfg(test)]
#[path = "../tests/support/route_walk.rs"]
mod route_walk;

pub(crate) fn url_prelude(plan: &Plan) -> String {
    #[cfg(test)]
    let comparisons = std::cell::Cell::new(0);
    emit_url_prelude(plan, || {
        parameter_prelude(
            plan,
            #[cfg(test)]
            &comparisons,
        )
    })
}

fn emit_url_prelude(_plan: &Plan, write: impl FnOnce() -> String) -> String {
    let source = write();
    #[cfg(test)]
    _plan.facts.publication_work.record_url_write(&source);
    source
}

fn parameter_prelude(plan: &Plan, #[cfg(test)] comparisons: &std::cell::Cell<usize>) -> String {
    #[cfg(not(test))]
    let mut seen = HashSet::new();
    #[cfg(test)]
    let mut seen =
        HashSet::with_hasher(std::hash::BuildHasherDefault::<std::hash::DefaultHasher>::default());
    url_prelude_with(plan, |text| {
        seen.insert(ParameterName {
            text,
            #[cfg(test)]
            comparisons,
        })
    })
}

fn url_prelude_with<'a>(plan: &'a Plan<'_>, first: impl FnMut(&'a str) -> bool) -> String {
    let names = path_parameter_names(plan, first);
    let rows = plan.routes.iter().map(|r| url_row(plan, &r)).collect();
    emit_url_rows(plan, rows, &names, plan.routes.iter().any(|r| r.notfound))
}

pub(crate) fn url_row(plan: &Plan, r: &exact_plan::RoutesRow) -> serde_json::Value {
    let pattern = plan.str(r.pattern);
    let parts: Vec<_> = if r.notfound || pattern == "/" {
        vec![]
    } else {
        pattern.trim_start_matches('/').split('/').collect()
    };
    // Literal parts retain their canonical spelling when it differs from the pattern.
    let spell: Vec<_> = parts
        .iter()
        .map(|p| {
            if p.starts_with(':') {
                (*p).into()
            } else {
                exact_location::url::canonical(&format!("/{p}"))[1..].into()
            }
        })
        .collect::<Vec<String>>();
    let mut row = json!({"name":plan.str(r.name),"parts":parts,"parent":r.parent.map(|p|p.0),"notfound":r.notfound});
    if spell.iter().zip(&parts).any(|(a, b)| a != b) {
        row["spell"] = json!(spell);
    }
    row
}

pub(crate) fn emit_url_rows(
    plan: &Plan,
    rows: Vec<serde_json::Value>,
    names: &[&str],
    _fallback: bool,
) -> String {
    if rows.len() == plan.routes.len() {
        return plan
            .facts
            .url_prelude
            .get_or_init(|| codec::emit_for_plan(plan))
            .clone();
    }
    let mut spec = codec::CodecSpec::from_plan(plan);
    let keep: BTreeSet<&str> = rows
        .iter()
        .filter_map(|r| r.get("name").and_then(|v| v.as_str()))
        .collect();
    spec.routes.retain(|r| keep.contains(r.name.as_str()));
    let _ = names;
    spec.redirects.clear();
    spec.guards.clear();
    codec::emit_codec(&spec)
}

const ROUTE_ENCODER: &str = include_str!("route-url-encode.js");

pub(crate) fn prelude_encodes(plan: &Plan) -> bool {
    codec::plan_needs_encoder(plan)
}

pub(crate) fn encoder(plan: &Plan, encodes: bool) -> &'static str {
    if plan.facts.route_encode.get() && !encodes {
        ROUTE_ENCODER.trim_end()
    } else {
        ""
    }
}
/// Whether a document's URL can differ from the one the build settled: a pattern with a parameter,
/// the not-found page, a declared query or a location read. Any other stateless document ships no script.
pub(crate) fn varies(plan: &Plan, sample: &str) -> bool {
    stateful(plan)
        || sample.contains("__exact_")
        || !plan.query_params.is_empty()
        || crate::url_inputs::needed(plan)
}
pub(crate) fn stateful(plan: &Plan) -> bool {
    !plan.resource_pages.is_empty()
        || (input(plan) && enabled(plan) || crate::resource::sources::platforms(plan))
        || scalar_session(plan)
        || crate::static_pages::is_scalar_session(plan)
        || crate::admission::clock::enabled(plan)
        || joined(plan)
        || crate::drawing::Drawings::any_surface(plan)
        || crate::window_mode::enabled(plan)
        || crate::app_data::esm::enabled(plan)
        || (plan.router.is_some()
            && !expanded(plan)
            && !plan.resources.is_empty()
            && plan.mutations.is_empty()
            && !plan.query_params.is_empty())
        || (!plan.handlers.is_empty()
            && !plan.resources.is_empty()
            && !plan.mutations.is_empty()
            && plan.resources.iter().all(|r| {
                matches!(
                    plan.type_(r.ty).kind,
                    exact_plan::TypeKind::Record | exact_plan::TypeKind::List
                )
            }))
}
pub(crate) fn admit(plan: &Plan) -> Result<(), Box<exact_diag::Diagnostic>> {
    if plan.resource_pages.is_empty()
        && scalar_session(plan)
        && plan.handlers.iter().any(|h| {
            exact_plan::bytecode::instructions(plan.code(plan.action(h.action).body))
                .any(|i| i.is_ok_and(|i| i.op == exact_plan::Opcode::Refresh))
        })
    {
        return Err(refusal(
            STATIC,
            "Unsupported pair: resource refresh + scalar routes. Scalar routed refresh needs transactional action lowering",
            "Use a mutation refresh or add transactional scalar route actions",
        )
        .into());
    }
    if !stateful(plan)
        && (!plan.resources.is_empty()
            || !plan.mutations.is_empty()
            || !plan.handlers.is_empty()
            || plan.slots.len() != 1)
    {
        return Err(refusal(
            STATIC,
            "Routed state needs visit-owned history and retirement lowering",
            "Add an action handler or mark the root route `tab` for multi-screen push stacks",
        )
        .into());
    }
    if plan
        .routes
        .iter()
        .filter(|r| !r.notfound && r.parent.is_none())
        .count()
        == 0
    {
        return Err(refusal(
            STATIC,
            "URL shells need a route root",
            "Declare a literal tab root",
        )
        .into());
    }
    Ok(())
}
/// The plan a routed release writes its rows from, and the handlers it lowered. Input is
/// installed by the DOM node; the event wrapper supplies its scalar.
pub(crate) fn lowered_inputs(plan: &Plan, development: bool) -> BTreeSet<usize> {
    let mut route_inputs = BTreeSet::new();
    if !development && expanded(plan) && plan.mutations.is_empty() {
        let cold_handlers = plan.facts.cold_region.as_ref().map(|_| {
            plan.nodes
                .iter()
                .filter(|node| crate::regions::included(plan, node.parent, node.arm))
                .flat_map(|node| node.handlers.iter().map(|id| id.0 as usize))
                .collect::<BTreeSet<_>>()
        });
        let ordinary = crate::control::admission::outside(plan);
        let mut excluded = std::collections::HashSet::new();
        for n in plan.nodes.iter() {
            if n.handlers.len > 1
                || !ordinary && n.node_type == exact_kernel_style::NodeType::Control as u8
            {
                for h in n.handlers.iter() {
                    excluded.insert(h.0 as usize);
                }
            }
        }
        for (i, h) in plan.handlers.iter().enumerate() {
            if h.event == exact_plan::EventKind::Input
                && cold_handlers.as_ref().is_none_or(|ids| ids.contains(&i))
                && !excluded.contains(&i)
            {
                route_inputs.insert(i);
            }
        }
    }
    route_inputs
}
pub(crate) fn script(plan: &Plan, page: &mut Page, census: &mut Census) -> Result<(), String> {
    if !census.development {
        admit(plan).map_err(|d| d.message.clone())?;
    }
    if census.development || stateful(plan) {
        let mut selected = plan.selection();
        selected.facts.route_inputs = lowered_inputs(plan, census.development);
        #[cfg(test)]
        census.observe_routes(&mut selected);
        crate::control::admission::hand(plan, &selected);
        if crate::route_scroll::scalar_session(plan) || crate::static_pages::is_scalar_session(plan)
        {
            selected.facts.transactional.get_or_init(|| true);
        }
        plan.facts
            .copy_to_selection(&mut selected.facts, census.development);
        crate::mutation::script(&selected, page, census, census.development, Some(plan))?;
        page.route_href |= selected.facts.route_href.get();
        let mut script = std::mem::take(&mut page.activation);
        if !census.refusals.is_empty() {
            page.shape_data.clear();
            return Ok(());
        }
        if split::has_route_modal(&selected) {
            let end = "})();</script>";
            if let Some(body) = script.strip_suffix(end) {
                script = format!("{body}{}{end}", split::MODAL_ESCAPE_JS);
            }
        }
        if input(plan) && plan.facts.cold_region.is_none() {
            let end = "})();</script>";
            let body = script.strip_suffix(end).ok_or("route script wrapper")?;
            let scroll = !scroll_kinds(plan).is_empty();
            let fragments = census.list_windows.fragments;
            let helpers = if crate::tx_opt::defer_nav_eligible(
                &selected,
                census.development,
                page.startup_boundary,
                visit_state(&selected),
                census.embed.is_some(),
                census.fragment.is_none() && split::selected(&selected),
            ) {
                crate::tx_opt::cold_nav_intercept(&selected)?
            } else {
                navigation_helpers(
                    &selected,
                    scroll,
                    false,
                    page.startup_boundary,
                    fragments,
                    false,
                )?
            };
            if census.split_regions {
                let deferred = navigation_helpers(
                    &selected,
                    scroll,
                    true,
                    false,
                    fragments,
                    census.literal_regions,
                )?;
                page.region_edits.push(crate::regions::Edit::at(
                    body.len(),
                    &helpers,
                    Some(deferred),
                ));
            }
            script = format!("{body}{helpers}{end}");
        }
        page.activation = script;
        return Ok(());
    }
    let mut js = format!(
        "{}const r=document.currentScript.parentElement;{}",
        crate::expr::SCRIPT_START,
        prelude(plan, page.covered, split::active(plan, census),)
    );
    js.push_str("let nav;const routeTop=()=>nav;try{const d=routeURL(location.pathname+location.search,true);let depth=0,row=d.row;while(row.parent!==null){depth++;row=routeRows[row.parent];}nav=[d.row.notfound?1:depth,d.row.name,d.url,routeRows.find(r=>!r.notfound&&r.parent===null).name,paramNames.map(n=>d.params[n]),location.hash.slice(1)];if(location.pathname+location.search!==d.url)history.replaceState(history.state,'',d.url+location.hash);}catch(refusal){r.textContent=JSON.stringify(refusal);return;}const k='';");
    if expanded(plan) {
        js=js.replace("let nav;", "const roots=routeRows.filter(r=>!r.notfound&&r.parent===null);let nav;")
            .replace("d.row.notfound?1:depth", "d.row.notfound?roots.length:depth?roots.length+depth-1:roots.findIndex(r=>r.name===row.name)")
            .replace("routeRows.find(r=>!r.notfound&&r.parent===null).name", "(row.notfound?roots[0]:row).name");
    }
    let helper = if plan
        .regions
        .iter()
        .any(|r| r.kind == exact_plan::RegionKind::Each)
    {
        "function each("
    } else {
        "function patch("
    };
    let template = select_template(crate::resource::RUNTIME, "reask", true);
    let runtime = template
        .split_once(helper)
        .unwrap()
        .1
        .split_once("r.exact=")
        .unwrap()
        .0;
    let runtime = format!("{helper}{runtime}").replace("node.onclick=row.press||null;", "");
    let runtime = crate::head::simple_patch(plan, &runtime, census)?;
    js.push_str(&crate::resource::each_runtime(plan, &runtime, false)?);
    let view = crate::resource::children(plan, None, None, census)?;
    crate::list_maximum::route_helpers(plan, &mut js);
    if plan.facts.route_href.get() {
        js.push_str(&href_helper(plan)?);
    }
    if crate::route_window::enabled(plan) {
        js.push_str(&crate::route_window::runtime(
            plan,
            census.app_id.as_deref(),
            census.webpage_origin.as_deref(),
        ));
    }
    js.push_str("const view=()=>");
    js.push_str(&view);
    js.push_str(";patch(r,view());addEventListener('hashchange',()=>{nav[5]=location.hash.slice(1);patch(r,view());});})();</script>");
    page.activation = crate::expr::script(plan, js, false, prelude_encodes(plan), census)?;
    Ok(())
}
// Match exact_location::search_param_url, including form encoding and first match.
fn query_param(entry: &str, name: &str) -> String {
    format!("((u,k)=>new URLSearchParams(u.split('#',1)[0].replace(/^[^?]*/,'')).get(k)??'')({entry}[2],{name})")
}

pub(crate) fn call(
    plan: &Plan,
    f: exact_plan::Stdlib,
    stack: &mut Vec<String>,
) -> Result<String, String> {
    use exact_plan::Stdlib::*;
    let pop = |s: &mut Vec<String>| s.pop().ok_or("route argument".to_string());
    Ok(match f {
        EncodeRouteSegment => {
            plan.facts.route_encode.set(true);
            format!("((v)=>{{if(!v||v==='.'||v==='..'||/[\\/\\\\]/.test(v))throw Error('PathParameter: Use a non-empty path segment without separators');return urlEncode(v)}})({})",pop(stack)?)
        }
        Select => {
            let name = pop(stack)?;
            let nav = pop(stack)?;
            format!("routeMove('select',{nav},{name})")
        }
        Back => format!("routeMove('back',{},'')", pop(stack)?),
        Stack => format!("{}.stack", pop(stack)?),
        Top => {
            let router = pop(stack)?;
            if router == "nav" {
                "routeTop()".into()
            } else {
                format!("{router}.stack.at(-1)")
            }
        }
        SearchParam => {
            let name = pop(stack)?;
            let entry = pop(stack)?;
            query_param(&entry, &name)
        }
        Push | Replace | Go | Open | Reset => {
            let url = pop(stack)?;
            let nav = pop(stack)?;
            format!(
                "routeMove({}, {nav}, {url})",
                crate::resource::quote(match f {
                    Push => "push",
                    Replace => "replace",
                    Go => "go",
                    Reset => "reset",
                    _ => "open",
                })
            )
        }
        Fragment => format!("{}[5]", pop(stack)?),
        _ => {
            return Err(format!("route {f:?} standard function"));
        }
    })
}

pub(crate) fn joined(plan: &Plan) -> bool {
    *plan.facts.joined.get_or_init(|| joined_fact(plan))
}
fn joined_fact(plan: &Plan) -> bool {
    let retained = plan.slots.len() > 1
        || !plan.mutations.is_empty()
        || crate::route_scroll::back_or_select(plan);
    (expanded(plan) && client(plan) && retained && !plan.handlers.is_empty())
        || (split::selected(plan) || crate::route_window::enabled(plan))
            && !plan.handlers.is_empty()
        || !plan.handlers.is_empty()
            && plan.resources.len() == 2
            && plan.mutations.len() == 1
            && [exact_plan::TypeKind::List, exact_plan::TypeKind::Record]
                .into_iter()
                .all(|kind| {
                    plan.resources
                        .iter()
                        .filter(|r| plan.type_(r.ty).kind == kind)
                        .count()
                        == 1
                })
}

/// A visit frame and several roots are linked only by plans that use them.
pub(crate) fn expanded(plan: &Plan) -> bool {
    plan.slots.iter().any(|s| s.owner.is_some())
        || multiple_roots(plan)
        || crate::route_scroll::back_or_select(plan)
}
fn multiple_roots(plan: &Plan) -> bool {
    let routes = plan.routes.iter();
    let mut roots = routes.filter(|r| !r.notfound && r.parent.is_none());
    roots.nth(1).is_some()
}
pub(crate) fn select_template(mut rest: &str, choice: &str, selected: bool) -> String {
    let start = format!("/*{choice}{{*/");
    let end = format!("/*}}{choice}*/");
    let mut out = String::with_capacity(rest.len());
    // contains can rule out the long suffix after the last marker with a vectorized search.
    while rest.contains(&start) {
        let (head, tail) = rest.split_once(&start).unwrap();
        out.push_str(head);
        let (yes, tail) = tail.split_once("/*}else{*/").expect("route alternative");
        let (no, tail) = tail.split_once(&end).expect("route alternative end");
        out.push_str(if selected { yes } else { no });
        rest = tail;
    }
    out + rest
}

// These hooks apply to the fixed focus template before authored code enters.
const HEADING_CHILD: &str = "const heading=routeHeading(child,within);if(heading)return heading;";
const PLAIN_HEADING: &[(&str, &str)] = &[
    ("function routeHeading(node=r,within=false)", "function routeHeading(node)"),
    (
        "node.inert||node.hidden)return;within||=!!node.getAttribute('data-route-frame');if(within&&(/^h[1-6]$/i.test(node.tagName)||node.getAttribute('role')==='heading'))",
        "node.hidden||node.inert)return;if(/^h[1-6]$/i.test(node.tagName)||node.getAttribute('role')==='heading')",
    ),
    ("routeHeading()||routeHeading(r,true)", "routeHeading(r)"),
];

fn record_key(plan: &Plan) -> serde_json::Value {
    use exact_plan::RoutesRow;
    let text = |id| plan.str(id);
    let parent = |r: &RoutesRow| r.parent.map(|p| p.0);
    let row = |r: &RoutesRow| (text(r.name), text(r.pattern), parent(r), r.tab, r.notfound);
    let routes: Vec<_> = plan.routes.iter().map(row).collect();
    let query: Vec<_> = plan.query_params.iter().map(|q| text(q.name)).collect();
    // When the capture rule changes, advance its version so older entries of every
    // sensitive publication become foreign.
    const SAVED_PATH_RULE_VERSION: u32 = 1;
    let version = private_paths(plan).then_some(SAVED_PATH_RULE_VERSION);
    json!([routes, query, expanded(plan), version])
}

pub(crate) use kept::scope_key;

pub(crate) fn activated(plan: &Plan, development: bool) -> bool {
    plan.router.is_some() && (development || enabled(plan)) && plan.facts.cold_region.is_none()
}

pub(crate) fn repeat_page_gates(plan: &Plan) -> bool {
    (!plan.resource_pages.is_empty() || plan.facts.app_module.has_owned_sources())
        && !crate::resource::sources::keyed(plan)
        && crate::mutation::can_cycle_gates(plan)
}

pub(crate) fn session(
    plan: &Plan,
    deferred_local: bool,
    has_continuation: bool,
    startup: bool,
    kept_windows: (bool, bool),
) -> Result<String, String> {
    use exact_kernel_style::PropId;
    use exact_plan::{BindingKind, Opcode, RoutesRow, Stdlib};
    let (root, _) = plan
        .nodes_at(None, None)
        .next()
        .ok_or("route landing needs a root node")?;
    let root = format!("r.querySelector('[data-k=n{root}]')");
    let frames =
        plan.nodes
            .iter()
            .enumerate()
            .filter_map(|(id, node)| {
                let binding = node.bindings.iter().map(|b| plan.binding(b)).find(|b| {
                    b.kind == BindingKind::Prop && b.id == PropId::NavigationKey as u16
                })?;
                let item = !crate::active::access(plan, binding.expr, Opcode::LoadItem).is_empty();
                item.then(|| format!("[data-k^='n{id}[']"))
            })
            .collect::<Vec<_>>();
    let pane = match frames.as_slice() {
        [] => root,
        [frame] => format!(r#"r.querySelector(`[data-k$=',"${{visit[0]}}:0"]]']{frame}`)||{root}"#),
        _ => format!(
            r#"r.querySelector(`[data-k$=',"${{visit[0]}}:0"]]']:is({})`)||{root}"#,
            frames.join(",")
        ),
    };
    let overlay = plan.nodes.iter().enumerate().any(|(id, node)| {
        nodes::plan_element(plan, &node).is_ok_and(|(tag, _)| tag == "dialog")
            || props::has_prop(plan, id, PropId::Popover)
            || props::literal(plan, id, PropId::AccessibilityRole).as_deref() == Some("menu")
    });
    let blur = if commit_blurs(plan) {
        crate::active::events::focused_blur(plan)
    } else {
        String::new()
    };
    let parameters = |r: &RoutesRow| plan.str(r.pattern).split('/').any(|p| p.starts_with(':'));
    let captured_parent = plan.routes.iter().any(|row| {
        row.parent
            .is_some_and(|id| parameters(&plan.routes[id.0 as usize]))
    });
    let captured_root = plan
        .routes
        .iter()
        .find(|row| !row.notfound && row.parent.is_none())
        .is_some_and(parameters);
    let parameterized = plan.routes.iter().any(parameters);
    let fallback = plan.routes.iter().any(|r| r.notfound);
    let redo = plan.routes.len() > 1 || fallback || parameterized || !plan.query_params.is_empty();
    // The development route door can invoke these operations without an authored call.
    let [mut back, mut replace, mut select, mut reset] = [plan.facts.development; 4];
    let mut authored_shorten = false;
    let shrinking = [
        Stdlib::Back,
        Stdlib::Go,
        Stdlib::Open,
        Stdlib::Select,
        Stdlib::Reset,
    ]
    .map(|op| op as u64);
    let router = plan.router.map(|id| u64::from(id.0));
    let (mut saved_router, mut router_store) = (false, false);
    plan.each_code(&mut |code| {
        if back && replace && select && reset && authored_shorten && saved_router && router_store {
            return;
        }
        let instructions = exact_plan::bytecode::instructions(plan.code(code))
            .flatten()
            .collect::<Vec<_>>();
        for op in &instructions {
            if op.op == Opcode::Call {
                back |= op.args[0] == Stdlib::Back as u64;
                replace |= op.args[0] == Stdlib::Replace as u64;
                select |= op.args[0] == Stdlib::Select as u64;
                reset |= op.args[0] == Stdlib::Reset as u64;
                authored_shorten |= shrinking.contains(&op.args[0]);
            }
        }
        if let Some(router) = router.filter(|router| {
            instructions
                .iter()
                .any(|op| op.op == Opcode::StoreSlot && op.args[0] == *router)
        }) {
            router_store = true;
            authored_shorten |= !authored_shorten
                && moves::stores_live(plan, &instructions, router, false).is_none();
            saved_router |=
                !saved_router && moves::stores_live(plan, &instructions, router, true).is_none();
        }
    });
    let kinds = scroll_kinds(plan);
    let routed_input = input(plan);
    let place_scroll_in_task = redo || routed_input || router_store;
    let private = private_paths(plan);
    let mut source = scroll_session(
        plan,
        &kinds,
        crate::route_scroll::enabled(plan),
        place_scroll_in_task,
        routed_input || router_store && authored_shorten,
        private,
        kept_windows,
    )?;
    source = select_template(&source, "overlay-scroll", overlay);
    if !plan.nodes.iter().any(|node| entry_frame(plan, &node)) {
        source = checked_route_hooks(source, PLAIN_HEADING)?;
        // Preserve the shorter Brotli spelling for each existing pane selection.
        let recurse = if frames.is_empty() {
            "const first=routeHeading(child);if(first)return first;"
        } else if !plan.facts.development && place_scroll_in_task && !kinds.is_empty() {
            "const h=routeHeading(child);if(h)return h;"
        } else {
            "const heading=routeHeading(child);if(heading)return heading;"
        };
        source = checked_route_hooks(source, &[(HEADING_CHILD, recurse)])?;
    }
    let continuation = crate::regions::eligible(plan);
    let source = select_template(&source, "embed", plan.facts.embed_non_doc.get());
    let source = select_template(&source, "cold-continuation", continuation);
    let source = select_template(&source, "continuation", has_continuation);
    let source = select_template(&source, "startup", startup);
    let viewport = crate::resource::sources::platforms(plan);
    let source = select_template(&source, "gate-sweep", repeat_page_gates(plan));
    let source = select_template(&source, "platform-gates", viewport);
    let source = select_template(&source, "page-gates", !plan.resource_pages.is_empty());
    let source = select_template(&source, "world-gates", plan.facts.worlds.enabled());
    let source = select_template(
        &source,
        "route-gates",
        viewport || !plan.resources.is_empty(),
    );
    let source = select_template(&source, "route-delivery", !deferred_local);
    let source = select_template(&source, "tab-focus", plan.routes.iter().any(|r| r.tab));
    let autofocus = plan.facts.route_options.client_shell
        && plan.view_bindings().any(|b| {
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_kernel_style::PropId::Autofocus as u16
        });
    let source = select_template(&source, "arrival-autofocus", autofocus);
    let visit_params = parameterized || has_continuation;
    let source = select_template(&source, "path-params", parameterized);
    let source = select_template(&source, "visit-params", visit_params);
    let source = select_template(&source, "ancestor", captured_parent || captured_root);
    let source = select_template(&source, "fallback", fallback);
    let source = select_template(&source, "back", back || split::has_route_modal(plan));
    let has_id_queries = plan.route_params.iter().any(|p| p.is_query && p.identity);
    let source = select_template(&source, "id-queries", has_id_queries);
    let has_guards = !plan.route_guards.is_empty();
    let source = select_template(&source, "guards", has_guards);
    let source = select_template(&source, "auth-fence", has_guards);
    let has_modal = plan
        .routes
        .iter()
        .any(|r| r.presentation != exact_plan::RoutePresentation::Push);
    let source = select_template(&source, "modal", has_modal);
    let has_tab_contexts = plan.routes.iter().filter(|r| !r.notfound && r.tab).count() >= 2;
    let source = select_template(&source, "tab-contexts", has_tab_contexts);
    let source = select_template(&source, "replace", replace);
    let source = select_template(&source, "reset", reset);
    let source = select_template(&source, "select", select);
    let expanded = expanded(plan);
    let source = select_template(&source, "tabs", expanded);
    let other_tabs = multiple_roots(plan);
    let source = select_template(&source, "other-tabs", other_tabs);
    let root = plan
        .routes
        .iter()
        .position(|row| !row.notfound && row.parent.is_none());
    let fixed_root = fallback && !other_tabs && !parameterized;
    let source = select_template(&source, "fixed-root", fixed_root && root.is_some());
    let source = if fallback || !expanded {
        let root = match root {
            Some(root) if !expanded || fixed_root || !visit_params => format!("routeRows[{root}]"),
            _ => "routeRows.find(r=>!r.notfound&&r.parent===null)".into(),
        };
        checked_route_hooks(source, &[("/*fallback.root*/", &root)])?
    } else {
        source
    };
    let slots = crate::resource::slots(plan);
    let source = kept::session(plan, &source, plan.facts.development)?;
    let source = select_template(&source, "split-push", !plan.route_splits.is_empty());
    let source = select_template(&source, "redo", redo);
    let source = select_template(&source, "saved-router", redo && saved_router);
    let source = select_template(&source, "stamp-skip", !slots.is_empty());
    let native = authored_shorten || plan.facts.development;
    let source = select_template(&source, "native-pop", native);
    let source = select_template(&source, "stack-prefix", native);
    // Boot opens an empty stack. Later live writes on a single stack preserve its root.
    let source = select_template(&source, "empty-stack", expanded || native);
    let source = select_template(&source, "development", plan.facts.development);
    let source = select_template(
        &source,
        "frame-record",
        plan.facts.development || !frames.is_empty(),
    );
    let source = select_template(&source, "visit-frame", !frames.is_empty());
    // The templates use explicit statement boundaries. Authored strings enter after this step.
    let source: String = source.lines().map(str::trim).collect();
    const OVERLAY: &str = "||Array.from(r.querySelectorAll('dialog[open],:popover-open,[role=menu]:not([popover])')).some(routeVisible)";
    const EMBED_MODAL: &str = "||!!(typeof document==='object'&&document.querySelector?.('dialog:modal')&&!r.closest?.('dialog:modal'))";
    let arrival_overlay = [
        overlay.then_some(OVERLAY).unwrap_or(""),
        plan.facts
            .embed_non_doc
            .get()
            .then_some(EMBED_MODAL)
            .unwrap_or(""),
    ]
    .concat();
    // A navigationSplit push moves focus into the detail. Adaptive columns
    // keep focus in an interactive list while its selected detail changes.
    let covered = if split::bound(plan) {
        ",[data-route-top=false]:not([data-route-width]),[data-route-top=false]:not([data-route-width]) *"
    } else if !plan.route_splits.is_empty() {
        ",[data-route-top=false]:not([data-route-list]),[data-route-top=false]:not([data-route-list]) *"
    } else if split::selected(plan) {
        ",[data-route-top=false],[data-route-top=false] *"
    } else {
        ""
    };
    checked_route_hooks(
        source,
        &[
            ("/*arrival.cover*/", covered),
            ("/*arrival.pane*/", &pane),
            ("/*arrival.overlay*/", &arrival_overlay),
            ("/*route.blur*/", &blur),
        ],
    )
}
pub(crate) fn development(plan: &Plan) -> String {
    let source = select_template(include_str!("route-dev.js"), "tabs", expanded(plan));
    source.lines().map(str::trim).collect()
}
pub(crate) fn wrap_direct_handlers(plan: &Plan, development: bool) -> bool {
    plan.router.is_some()
        && !development
        && !crate::resource::transactional(plan)
        && plan.mutations.is_empty()
        && plan.timers.is_empty()
        && !crate::active::events::multiple(plan)
        && !crate::resource::guarded(plan, None)
}

pub(crate) fn entry_frame(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    node.bindings.iter().map(|b| plan.binding(b)).any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && b.id == exact_kernel_style::PropId::NavigationKey as u16
            && exact_plan::bytecode::instructions(plan.code(b.expr))
                .any(|i| i.is_ok_and(|i| i.op == exact_plan::Opcode::LoadItem && i.args[0] == 0))
    })
}

// The shared publisher's scalar history hooks select no work under visit ownership.
pub(crate) fn visit_state(_plan: &Plan) -> bool {
    false
}
pub(crate) fn commit_call(plan: &Plan, routed: bool) -> String {
    if !routed {
        return String::new();
    }
    let cache = plan.facts.covered_regions.get();
    let modules = crate::app_data::esm::enabled(plan);
    if !(cache || modules) || !commit_blurs(plan) {
        return "routeCommit();".into();
    }
    // A blur handler can start a turn before this turn releases its module requests.
    let (save, restore) = if cache {
        ("const undo=cacheUndo;cacheUndo=null;", "cacheUndo=undo")
    } else {
        ("", "")
    };
    let (jobs, resume) = if modules {
        ("const jobs=$appPending;", "$appPending=jobs;")
    } else {
        ("", "")
    };
    format!("{save}{jobs}try{{routeCommit()}}finally{{{resume}{restore}}}")
}
pub(crate) fn session_template() -> Result<String, String> {
    let hooks = [
        ("/*route.path*/", include_str!("route-path.js").trim()),
        ("/*route.valid*/", include_str!("route-valid.js").trim()),
        (
            "/*route.ancestor*/",
            include_str!("route-ancestor.js").trim(),
        ),
    ];
    checked_route_hooks(include_str!("route-session.js").into(), &hooks)
}

fn checked_route_hooks(script: String, hooks: &[(&str, &str)]) -> Result<String, String> {
    hooks
        .iter()
        .try_fold(script, |body, &(from, to)| replace_once(&body, from, to))
}
// A declared visit frame distinguishes route keys from equal-valued global row keys.
fn route_frame(view: String, id: usize) -> Result<String, String> {
    let anchor = format!("key:'n{id}'+k,attrs:{{");
    let replacement = format!("{anchor}'data-route-frame':k,");
    checked_route_hooks(view, &[(&anchor, &replacement)])
}

/// Whether the route commit blurs a focused field that listens for `blur`. Where this holds,
/// the commit reads what each `blur` listener's attachment writes (`events::focused_blur`).
pub(crate) fn commit_blurs(plan: &Plan) -> bool {
    plan.router.is_some()
        && plan
            .handlers
            .iter()
            .any(|h| h.event == exact_plan::EventKind::Blur)
}

#[cfg(test)]
#[path = "routes_tests.rs"]
mod tests;
