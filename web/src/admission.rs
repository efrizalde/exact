#[path = "auth.rs"]
pub(crate) mod auth;
#[path = "clock.rs"]
pub(crate) mod clock;

use crate::plan::Plan;
use exact_diag::Diagnostic;
use std::path::Path;

use crate::{
    diagnostic::{refusal, STATIC},
    provenance,
};

/// Check a saved or unsaved Contract entry with the release web publisher.
pub fn check_source(entry: &Path, source: &str) -> Vec<Diagnostic> {
    let mut session = contract::CompileSession::new();
    session.set_contract_overlay(entry, source);
    check_session(entry, &mut session)
}

/// Run web admission against the editor's entry and imported buffers.
pub fn check_session(entry: &Path, session: &mut contract::CompileSession) -> Vec<Diagnostic> {
    let app = entry.parent().unwrap_or(Path::new("."));
    // The publisher uses a canonical root. The overlay itself may not exist on disk.
    let root = app.canonicalize().unwrap_or_else(|_| app.to_owned());
    let path = entry.file_name().map(|name| root.join(name));
    let entry = path.as_deref().unwrap_or(entry);
    let compiled = match session.compile_path_mapped_with_omissions(entry, false) {
        Ok(compiled) => compiled,
        Err(errors) => {
            return errors
                .into_iter()
                .map(|e| compile_refusal(e, entry, &root))
                .collect()
        }
    };
    let options = crate::Build {
        app: root.clone(),
        out: Default::default(),
        development: false,
        fragment: None,
    };
    let mut findings =
        match crate::prepare_checked(&options, &mut Default::default(), Some(&compiled)) {
            Err(errors) => errors,
            Ok(prepared) => {
                return prepared
                    .warnings
                    .into_iter()
                    .filter(|w| w.id == crate::app_data::types::SKIPPED.name)
                    .collect()
            }
        };

    // Published provenance includes the app directory. The check API returns
    // paths within the app, including sources supplied by an editor overlay.
    let parent = root.parent().unwrap_or(&root);
    let sources: std::collections::BTreeMap<_, _> = compiled
        .1
        .compiled_sources()
        .filter_map(|(file, _)| {
            Some((
                file.strip_prefix(parent).ok()?,
                file.strip_prefix(&root).ok()?,
            ))
        })
        .collect();
    for range in findings
        .iter_mut()
        .filter_map(|finding| finding.range.as_mut())
    {
        if let Some(relative) = sources.get(Path::new(&range.file)) {
            range.file = relative.to_string_lossy().into_owned();
        }
    }
    findings
}

enum Source<'a> {
    Node(usize),
    Declaration(&'a str),
}

pub(crate) fn authored_account(manifest: &serde_json::Value) -> Result<(), Box<Diagnostic>> {
    if let Some((message, fix)) = contract::Manifest::web_account_refusal(manifest) {
        return Err(refusal(STATIC, message, fix).into());
    }
    Ok(())
}

pub(crate) fn compile_refusal(e: contract::CompileError, entry: &Path, app: &Path) -> Diagnostic {
    if e.id == "target-account-unsupported" {
        for fix in [contract::WEB_FIX, contract::WEB_PATHS] {
            if let Some(message) = e.message.strip_suffix(&format!(". {fix}")) {
                return refusal(STATIC, message, fix);
            }
        }
        return refusal(STATIC, &e.message, contract::WEB_FIX);
    }
    if e.id != "app-auth-required" {
        return crate::diagnostic::compiler_refusal(e, entry, app);
    }
    let mut d = account_refusal(e.auth_required_construct().unwrap_or(&e.message), None);
    let file = e.file.as_deref().unwrap_or(entry);
    if let Ok(text) = std::fs::read_to_string(file) {
        let start = text
            .split_inclusive('\n')
            .take(e.span.line.saturating_sub(1) as usize)
            .map(str::len)
            .sum::<usize>();
        d.range = Some(exact_diag::Range::in_text(
            file.strip_prefix(app).unwrap_or(file).to_string_lossy(),
            &text,
            start + e.span.col.saturating_sub(1) as usize,
            start + e.span.end_col.saturating_sub(1) as usize,
        ));
    }
    d
}

pub(crate) fn authored_data(manifest: &serde_json::Value) -> Result<(), Box<Diagnostic>> {
    if let Some(words) = manifest["data"].as_array() {
        for word in words.iter().filter_map(serde_json::Value::as_str) {
            crate::projection::props::data_name(word).map_err(|why| {
                refusal(
                    crate::diagnostic::INPUT,
                    why,
                    "Rename the word in app.json and Contract",
                )
            })?;
        }
    }
    Ok(())
}

pub(crate) fn snapshot_data(
    plan: &Plan,
    runner: &exact_core_engine::DevStyleSnapshot,
    route: &str,
    map: &contract::SourceMap,
    app: &Path,
) -> Result<(), Box<Diagnostic>> {
    use crate::projection::props;

    let mut selected = Plan::new(plan);
    selected.facts.route_arms = Some(crate::regions::selection(plan, runner));
    for (site, node) in plan.nodes.iter().enumerate() {
        if !crate::regions::included(&selected, node.parent, node.arm) {
            continue;
        }
        for binding in node
            .bindings
            .iter()
            .map(|id| plan.binding(id))
            .filter(props::dataset)
        {
            let scope = props::site_scope(plan, node.parent, node.arm);
            let diagnostic = |why: String| {
                let mut diagnostic = refusal(
                    STATIC,
                    why,
                    format!("Make the value constant here or remove {route:?} from web.url_states"),
                );
                diagnostic.range = provenance::range(map, site, app).ok();
                Box::new(diagnostic)
            };
            let words =
                crate::expr::dataset::snapshot_words(plan, binding.expr, scope).map_err(|why| {
                    diagnostic(format!(
                        "Data attributes on snapshot route {route:?}: {why}"
                    ))
                })?;
            if !words.is_empty() {
                let words = words
                    .iter()
                    .map(|word| format!("{word:?}"))
                    .collect::<Vec<_>>();
                return Err(diagnostic(format!(
                    "{} on snapshot route {route:?} must be constant",
                    words.join(", "),
                )));
            }
        }
    }
    Ok(())
}

pub(crate) fn omit_native_hatch_props(plan: &mut exact_plan::Plan) {
    use crate::projection::props;
    use exact_kernel_style::PropId;
    use exact_plan::BindingKind;

    if plan.hatches.is_empty() {
        return;
    }
    let mut omitted = Vec::new();
    for node in plan.nodes.iter() {
        let hatch = node
            .bindings
            .iter()
            .map(|id| plan.binding(id))
            .find(props::hatch);
        if let Some(hatch) = hatch.filter(|h| {
            props::hatch_word(plan, h.expr).is_some_and(|word| !plan.handles_hatch(word, "web"))
        }) {
            for id in node.bindings.iter() {
                let binding = plan.binding(id);
                if binding.kind == BindingKind::Prop && binding.id == PropId::NativeViewProps as u16
                {
                    omitted.push((id, hatch));
                }
            }
        }
    }
    for (id, hatch) in omitted {
        // Keep binding indices stable for the source map and the other rows on the node.
        plan.bindings.to_mut()[id.0 as usize] = hatch;
    }
}

fn authored_hatches(
    plan: &Plan,
    manifest: &serde_json::Value,
    map: &contract::SourceMap,
    app: &Path,
    census: &mut crate::census::Census,
) {
    use crate::projection::props;
    for (site, node) in plan.view_nodes() {
        for binding in node
            .bindings
            .iter()
            .map(|id| plan.binding(id))
            .filter(props::hatch)
        {
            let word = props::hatch_word(plan, binding.expr);
            let (message, fix) = match word {
                Some(word) if plan.handles_hatch(word, "web") => {
                    let hosts = manifest["hatches"]
                        .get(word)
                        .and_then(serde_json::Value::as_array)
                        .map(|rows| {
                            rows.iter()
                                .filter_map(serde_json::Value::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_else(|| "all app hosts, including web".into());
                    (
                        format!("Hatch {word:?} declares adapters for {hosts}; the static web publisher has no web adapter"),
                        "Remove web from this hatch's manifest hosts to publish the authored element, or use a web host with its adapter",
                    )
                }
                Some(_) => continue,
                None => (
                    "A hatch needs its literal manifest word".into(),
                    "Use a manifest hatch word as a literal",
                ),
            };
            let mut diagnostic = refusal(STATIC, message, fix);
            diagnostic.range = provenance::range(map, site, app).ok();
            census.refusals.insert(
                (format!("node:{site}"), diagnostic.message.clone(), None),
                diagnostic,
            );
        }
    }
}

pub(crate) fn admit(
    plan: &Plan,
    manifest: &serde_json::Value,
    map: &contract::SourceMap,
    app: &Path,
    snapshot: bool,
    style_candidate: bool,
    census: &mut crate::census::Census,
) -> Result<(), Box<Diagnostic>> {
    authored_hatches(plan, manifest, map, app, census);
    crate::projection::styles::control_paint(plan, census)
        .map_err(|(site, why)| reject(&why, Some(Source::Node(site)), map, app))?;
    if let Err((name, why)) =
        crate::resource::sources::viewport_admit(plan, census.fragment.is_some())
    {
        let mut diagnostic = reject(&why, Some(Source::Declaration(plan.str(name))), map, app);
        diagnostic.message = why;
        return Err(diagnostic.into());
    }
    let live = crate::resource::live(plan, snapshot);
    if !live && (snapshot || !style_candidate) {
        admit_static(plan, map, app, census)?;
    }
    let unsupported_surface = plan.view_nodes().find_map(|(id, n)| {
        (n.surface.is_some()
            && ((snapshot || census.fragment.is_some())
                || (!plan.facts.drawings.admits(plan, &n) && !plan.facts.worlds.admits(plan, &n))))
        .then_some(id)
    });
    let standalone = !snapshot && census.fragment.is_none() && census.embed.is_none();
    let mut missing_resource = None;
    let mut delivery = None;
    if live {
        for row in &plan.resources {
            let source = plan.str(row.source);
            if crate::resource::sources::platform(plan, row)
                || crate::world::resource(plan, row)
                || crate::modules::resource(plan, row)
                || crate::app_data::esm::resource(plan, row)
                || plan.fetch_named(source).is_some()
            {
                continue;
            }
            let name = plan.str(row.name);
            if source == exact_plan_analysis::delivery::SOURCE {
                delivery.get_or_insert(name);
                continue;
            }
            missing_resource.get_or_insert(name);
        }
    }
    let requirements = [
        (
            !standalone && crate::commands::selected(plan).root_font,
            "setRootFontSize on a live standalone document",
            None,
        ),
        (
            !standalone && crate::commands::selected(plan).scheme,
            "setScheme on a live standalone document",
            None,
        ),
        (
            missing_resource.is_some(),
            "a resource answer or refresh",
            missing_resource.map(Source::Declaration),
        ),
        (
            clock::requirement(plan, snapshot).is_some(),
            clock::requirement(plan, snapshot).unwrap_or("a timer"),
            None,
        ),
        (!plan.sequences.is_empty(), "a sequence clock", None),
        (
            !plan.module_events.is_empty() && !plan.facts.modules.enabled(),
            "a module event",
            None,
        ),
        (
            unsupported_surface.is_some(),
            "a drawing surface",
            unsupported_surface.map(Source::Node),
        ),
        (
            !plan.faces.is_empty() && (census.fragment.is_some() || census.embed.is_some()),
            "an external font in an embedded document",
            None,
        ),
        (
            !plan.keyframes.is_empty() && census.fragment.is_some(),
            "standalone document scope for CSS keyframes",
            None,
        ),
    ];
    for (needed, requirement, source) in requirements {
        if needed {
            let d = reject(requirement, source, map, app);
            census
                .refusals
                .insert(("plan:requirement".into(), d.message.clone(), None), d);
        }
    }
    if let Some(name) = delivery {
        let mut diagnostic = refusal(
            STATIC,
            format!("The web target does not support `exactDelivery()` for resource `{name}`"),
            format!("Remove `{name}` and its reads from the web app, or build for a native host"),
        );
        match provenance::declared(map, name, app) {
            Ok(range) => diagnostic.range = range,
            Err(error) => diagnostic.message.push_str(&format!(". {error}")),
        }
        return Err(diagnostic.into());
    }
    if crate::routes::enabled(plan) && !snapshot {
        crate::routes::admit(plan)
    } else {
        crate::url_inputs::admit(plan, map, app, snapshot)
    }
}

/// Whether the document changes without navigation input, so every route keeps the live
/// session: a clock ticks, or the account's login can change.
pub(crate) fn live(plan: &Plan) -> bool {
    clock::enabled(plan) || auth::declared(plan)
}

pub(crate) fn account_sources(
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    app: &Path,
    manifest: &serde_json::Value,
) -> Result<(), Box<Diagnostic>> {
    // Without an account operation the page carries no account runtime and sends no cookie.
    let Some(name) = plan.account_call() else {
        return Ok(());
    };
    if matches!(contract::web_auth(manifest), Ok(Some(_))) {
        // The runtime sets the login generation itself, on requests whose answers it can check
        // (LLP 1172.009 E5).
        if plan.fetches.iter().any(|f| {
            plan.fetch_parts(f.headers)
                .any(|(name, _)| name.eq_ignore_ascii_case("Exact-Login"))
        }) {
            return Err(refusal(
                STATIC,
                "the `Exact-Login` header is reserved: `auth.web` sets it on every request to the page's origin",
                "Remove the `Exact-Login` header from the source",
            )
            .into());
        }
        if manifest
            .get("event_streams")
            .and_then(serde_json::Value::as_object)
            .is_some_and(|streams| !streams.is_empty())
        {
            return Err(refusal(
                STATIC,
                "`event_streams` cannot confirm `Exact-Login`, which `auth.web` requires of every answer",
                "Remove `event_streams`, or read the same data through a declared HTTP source",
            )
            .into());
        }
        return Ok(());
    }
    let range = plan
        .resources
        .iter()
        .find(|r| plan.str(r.source) == name)
        .and_then(|r| {
            provenance::declared(map, plan.str(r.name), app)
                .ok()
                .flatten()
        });
    Err(account_refusal(&format!("`{name}`"), range).into())
}

pub(crate) fn account_refusal(name: &str, range: Option<exact_diag::Range>) -> Diagnostic {
    let mut diagnostic = refusal(
        STATIC,
        format!("{name}: account sign-in is not yet supported on the web target"),
        contract::WEB_FIX,
    );
    diagnostic.range = range;
    diagnostic
}

pub(crate) fn admit_static(
    plan: &Plan,
    map: &contract::SourceMap,
    app: &Path,
    census: &mut crate::census::Census,
) -> Result<(), Box<Diagnostic>> {
    for (site, node) in plan.view_nodes() {
        let active = !node.handlers.is_empty()
            || node.bindings.iter().map(|id| plan.binding(id)).any(|b| {
                !crate::projection::props::inert_binding(&b)
                    && !crate::projection::props::dataset(&b)
                    && !crate::bindings::fixed_style(plan, &b)
                    && crate::active::reads_state(plan, b.expr)
            });
        if active
            && repeated(plan, node.parent, node.arm)
            && !crate::bindings::dead_length_site(plan, &node)
        {
            let d = refusal(
                crate::diagnostic::REPEATED,
                format!("Node {site} is an active site inside a repeated region"),
                "Move the active site outside the loop, or add per-instance active lowering",
            )
            .range(provenance::range(map, site, app).map_err(|e| reject(&e, None, map, app))?);
            census
                .refusals
                .insert((format!("node:{site}"), d.message.clone(), None), d);
        }
    }
    if crate::active::changing_regions(plan) {
        let d = reject("mutable region structure", None, map, app);
        census
            .refusals
            .insert(("plan:region".into(), d.message.clone(), None), d);
    }
    for resource in &plan.resources {
        if crate::active::resource_inputs(plan, resource)
            .any(|code| crate::active::depends(plan, code))
        {
            let d = reject(
                "a resource with writable inputs",
                Some(Source::Declaration(plan.str(resource.name))),
                map,
                app,
            );
            census
                .refusals
                .insert(("plan:resource".into(), d.message.clone(), None), d);
        }
    }
    Ok(())
}

fn reject(
    requirement: &str,
    source: Option<Source<'_>>,
    map: &contract::SourceMap,
    app: &Path,
) -> Diagnostic {
    let (owner, range) = match source {
        Some(Source::Node(node)) => (
            format!("Node {node}"),
            provenance::range(map, node, app).map(Some),
        ),
        Some(Source::Declaration(name)) => (
            format!("Declaration {name}"),
            provenance::declared(map, name, app),
        ),
        None => ("Plan".into(), Ok(None)),
    };
    let mut d = refusal(STATIC, format!("{owner} needs {requirement}"),
        "Remove the named requirement, or build this route with an emitter that supports active regions")
        .expected("A route whose complete state settles at build time")
        .actual(requirement);
    match range {
        Ok(range) => d.range = range,
        Err(e) => d.message.push_str(&format!("; {e}")),
    }
    d
}

// A loop may enclose ordinary nodes and conditional regions before the active site.
pub(crate) fn repeated(
    plan: &Plan,
    parent: Option<exact_plan::NodesId>,
    arm: Option<exact_plan::ArmsId>,
) -> bool {
    parent.is_some_and(|id| {
        let node = plan.node(id);
        repeated(plan, node.parent, node.arm)
    }) || arm.is_some_and(|id| {
        let region = &plan.regions[plan.arms[id.0 as usize].region.0 as usize];
        region.kind == exact_plan::RegionKind::Each || repeated(plan, region.parent, region.arm)
    })
}

#[cfg(test)]
#[path = "../tests/support/hatch-plan.rs"]
mod hatch_plan_tests;
