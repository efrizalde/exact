//! Single-session transactional route-template splitting, validation-safe derive pruning,
//! and constant-derive folding.
use crate::{
    active, census::Census, chunk_api, native_route::SplitOutcome, plan::Plan, regions, resource,
    routes, tab_keys,
};
use exact_core_engine::DevStyleSnapshot;
use exact_plan::{EventKind, Opcode, Operand, Stdlib, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const TX_BOOT_MARK: &str = "/*tx.region.boot*/";
pub(crate) const TX_VAL_MARK: &str = "/*tx.region.val*/";

#[derive(Clone)]
pub(crate) struct TxDoc {
    pub url: String,
    pub file: String,
    pub route_name: String,
    pub has_inline_tabs: bool,
    pub has_reactive_each: bool,
    pub has_cold_handlers: bool,
}

impl TxDoc {
    pub(crate) fn record(
        docs: &mut Vec<Self>,
        tx_route: Option<(String, bool, bool)>,
        activation: &str,
        url: &str,
        file: &str,
        has_inline_tabs: bool,
    ) {
        if let Some((route_name, has_reactive_each, has_cold_handlers)) = tx_route {
            if activation.contains(TX_BOOT_MARK) {
                docs.push(Self {
                    url: url.to_owned(),
                    file: file.to_owned(),
                    route_name,
                    has_inline_tabs,
                    has_reactive_each,
                    has_cold_handlers,
                });
            }
        }
    }

    pub(crate) fn init_plan_route(
        plan: &Plan,
        runner: &DevStyleSnapshot,
        url: &str,
        arms: &BTreeMap<u32, usize>,
        proj: &mut Plan,
        tx_cache: &mut crate::activation_cache::TxRouteCache,
    ) -> Option<(String, bool, bool)> {
        crate::control::admission::hand(plan, proj);
        proj.facts.route_arms = Some(arms.clone());
        proj.facts.name_guards.clone_from(&plan.facts.name_guards);
        proj.facts.tx_split = true;
        proj.facts.release_single_session = true;
        let f =
            tx_cache.get_or_compute(true, Some(arms), || crate::activation_cache::TxRouteFacts {
                constant_derives: constant_derives(proj, runner),
                has_reactive_each: crate::tx_opt::has_reactive_each(proj),
                has_cold_handlers: crate::tx_opt::has_cold_interactive_handlers(proj),
            });
        proj.facts.tx_constant_derives = f.constant_derives;
        let i = plan
            .route_pattern(url)
            .or_else(|| plan.route_index().fallback())?;
        Some((
            plan.str(plan.routes[i].name).to_owned(),
            f.has_reactive_each,
            f.has_cold_handlers,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_projection_plan<'a>(
        tx_split: bool,
        release_single_session: bool,
        plan: &Plan<'a>,
        runner: &DevStyleSnapshot,
        url: &str,
        live_page: bool,
        activates: bool,
        base_live: bool,
        development: bool,
        census: &Census,
        has_region_scripts: bool,
        route_arms: &mut Option<BTreeMap<u32, usize>>,
        tx_cache: &mut crate::activation_cache::TxRouteCache,
        projection_plan: &mut Plan<'a>,
        own_selection: &mut bool,
    ) -> Option<(String, bool, bool)> {
        projection_plan.facts.release_single_session = release_single_session;
        if tx_split && !census.native && activates && base_live {
            *own_selection = true;
            let arms = route_arms.get_or_insert_with(|| regions::selection(plan, runner));
            return Self::init_plan_route(plan, runner, url, arms, projection_plan, tx_cache);
        }
        if release_single_session && !census.native && activates && base_live {
            projection_plan.facts.tx_constant_derives = tx_cache
                .get_or_compute(false, None, || crate::activation_cache::TxRouteFacts {
                    constant_derives: constant_derives(plan, runner),
                    has_reactive_each: false,
                    has_cold_handlers: false,
                })
                .constant_derives;
        }
        let arms = (census.shared_region_url && has_region_scripts)
            .then(|| regions::own_selection(plan, runner))
            .flatten()
            .or_else(|| crate::static_pages::live_route_arms(plan, runner, live_page, development));
        *own_selection = arms.is_some();
        if let Some(arms) = arms {
            crate::control::admission::hand(plan, projection_plan);
            projection_plan.facts.route_arms = Some(arms);
            projection_plan
                .facts
                .name_guards
                .clone_from(&plan.facts.name_guards);
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_splits(
        plan: &Plan,
        literal_regions: bool,
        tx_split: bool,
        routes: &[(String, String)],
        region_links: &BTreeMap<String, Vec<String>>,
        region_scripts: &BTreeMap<String, regions::Document>,
        tx_docs: &[Self],
        data_activations: &BTreeMap<String, std::ops::Range<usize>>,
        all_tabs: &crate::tab_keys::Selection,
        tabs_by_document: &mut BTreeMap<String, tab_keys::Script>,
        document_files: &mut BTreeSet<String>,
        files: &mut BTreeMap<String, Vec<u8>>,
        census: &mut Census,
        import_map: &mut crate::chunk_api::ImportMap,
    ) -> Result<crate::native_route::SplitOutcome, Box<exact_diag::Diagnostic>> {
        use crate::diagnostic::{self, refusal};
        let mut split = crate::native_route::SplitOutcome::default();
        if census.split_regions {
            split = regions::split(
                plan,
                literal_regions,
                routes,
                region_links,
                region_scripts,
                files,
                census,
                import_map,
            )
            .map_err(|why| {
                refusal(
                    diagnostic::STATIC,
                    why,
                    "Restore the region emission boundary",
                )
            })?;
            if let Some(script) = all_tabs.script {
                tabs_by_document
                    .extend(split.shells.iter().map(|(_, file)| (file.clone(), script)));
            }
            document_files.extend(split.shells.iter().map(|(_, file)| file.clone()));
        } else if tx_split && !tx_docs.is_empty() {
            split = split_tx(plan, routes, tx_docs, files, census, import_map, all_tabs).map_err(
                |why| {
                    refusal(
                        diagnostic::STATIC,
                        why,
                        "Restore the transactional region split boundary",
                    )
                },
            )?;
        }
        if census.data_regions {
            split = regions::data_split::split(
                plan,
                routes,
                data_activations,
                files,
                census,
                import_map,
            )
            .map_err(|why| refusal(diagnostic::STATIC, why, "Restore the data split boundary"))?;
        }
        Ok(split)
    }
}

pub(crate) fn check_eligible(
    plan: &Plan,
    options: &crate::Build,
    census: &Census,
    snapshot: bool,
    literal_regions: bool,
    request_regions: bool,
) -> bool {
    eligible(
        plan,
        options.development,
        options.fragment.is_some(),
        census.embed.is_some(),
        snapshot,
        census.edit_only,
        literal_regions,
        request_regions,
    )
}

/// Whether `plan` qualifies for single-session transactional route-template splitting.
///
/// Refuses plans with guards, redirects, tabbed/split/windowed/drawn/visit-state routers,
/// or any non-link action (button, timer, `mutation.then`, module event, tool, sequence)
/// that writes the router slot or invokes a router navigation verb, guaranteeing that every
/// route transition enters exclusively through the async-aware `<a href>` or History handler.
pub(crate) fn eligible(
    plan: &Plan,
    development: bool,
    fragment: bool,
    embed: bool,
    snapshot: bool,
    edit_only: bool,
    literal_regions: bool,
    request_regions: bool,
) -> bool {
    if plan.facts.replies.enabled()
        || development
        || fragment
        || embed
        || snapshot
        || edit_only
        || literal_regions
        || request_regions
    {
        return false;
    }
    let Some(router) = plan.router else {
        return false;
    };
    if plan.routes.len() < 2
        || routes::split::selected(plan)
        || routes::visit_state(plan)
        || plan.facts.drawings.enabled()
        || crate::window_mode::enabled(plan)
        || !plan.route_guards.is_empty()
        || !plan.redirects.is_empty()
        || plan.slots.iter().any(|s| s.owner.is_some())
        || plan.strings.iter().any(|s| s.contains(TX_BOOT_MARK))
    {
        return false;
    }
    if !routes::stateful(plan) || !routes::input(plan) {
        return false;
    }
    if regions::guarded_frames_pub(plan) || !regions::has_multi_route_guards(plan) {
        return false;
    }
    // P9: only pay for the verifiedRegion + importmap loader when route-guarded subtrees
    // have enough weight that splitting saves bytes over inline emission.
    if !worth_splitting(plan) {
        return false;
    }
    // Verify every `Navigate` handler forwards the clicked URL without arbitrary redirects.
    for h in &plan.handlers {
        if h.event == EventKind::Navigate && !regions::forwards_link(plan, h) {
            return false;
        }
    }
    // Closed non-link transition check: refuse if any non-Navigate handler, timer,
    // mutation.then, module event, tool, or sequence can mutate the router slot.
    let mut non_link_actions: BTreeSet<u32> = BTreeSet::new();
    for h in &plan.handlers {
        if h.event != EventKind::Navigate {
            non_link_actions.insert(h.action.0);
        }
    }
    non_link_actions.extend(plan.timers.iter().map(|t| t.action.0));
    non_link_actions.extend(plan.mutations.iter().filter_map(|m| m.then).map(|a| a.0));
    non_link_actions.extend(plan.module_events.iter().map(|e| e.action.0));
    non_link_actions.extend(plan.tools.iter().map(|t| t.action.0));
    non_link_actions.extend(plan.sequences.iter().filter_map(|s| s.ended).map(|a| a.0));
    for aid in non_link_actions {
        let action = &plan.actions[aid as usize];
        if action.writes.iter().any(|w| plan.write(w).slot == router) {
            return false;
        }
        if active::walk(plan, vec![action.body]).iter().any(|ins| {
            (ins.op == Opcode::StoreSlot && ins.args[0] as u32 == router.0)
                || (ins.op == Opcode::Call
                    && matches!(
                        Stdlib::from_wire(ins.args[0] as u8),
                        Some(
                            Stdlib::Push
                                | Stdlib::Replace
                                | Stdlib::Go
                                | Stdlib::Back
                                | Stdlib::Reset
                                | Stdlib::Open
                                | Stdlib::Select
                        )
                    ))
        }) {
            return false;
        }
    }
    true
}

fn worth_splitting(plan: &Plan) -> bool {
    let guard_regions = regions::route_guard_regions(plan);
    let mut weights = Vec::new();
    let mut codes = Vec::new();
    for rid in guard_regions {
        let mut guarded_arms = BTreeSet::new();
        for arm in plan.region(exact_plan::RegionsId(rid)).arms.iter() {
            guarded_arms.insert(arm.0);
        }
        let mut guarded_nodes = BTreeSet::new();
        let mut changed = true;
        while changed {
            changed = false;
            for (nid, node) in plan.nodes.iter().enumerate() {
                let inside = node.arm.is_some_and(|a| guarded_arms.contains(&a.0))
                    || node.parent.is_some_and(|p| guarded_nodes.contains(&p.0));
                if inside && guarded_nodes.insert(nid as u32) {
                    changed = true;
                }
            }
            for region in &plan.regions {
                let inside = region.arm.is_some_and(|a| guarded_arms.contains(&a.0))
                    || region.parent.is_some_and(|p| guarded_nodes.contains(&p.0));
                if inside {
                    for arm in region.arms.iter() {
                        if guarded_arms.insert(arm.0) {
                            changed = true;
                        }
                    }
                }
            }
        }
        let code_weight = |code: exact_plan::Code| -> usize {
            let mut n = code.len as usize;
            for ins in active::walk(plan, vec![code]) {
                if ins.op == Opcode::Str {
                    n += plan.str(exact_plan::StrId(ins.args[0] as u32)).len();
                }
            }
            n
        };
        let mut weight = guarded_nodes.len();
        let mut code_bytes = 0usize;
        let mut seen_derives = BTreeSet::new();
        for &nid in &guarded_nodes {
            let node = plan.node(exact_plan::NodesId(nid));
            weight += node.bindings.len as usize + node.handlers.len as usize;
            for bid in node.bindings.iter() {
                let b = plan.binding(bid);
                code_bytes += code_weight(b.expr);
                for did in active::access(plan, b.expr, Opcode::LoadDerive) {
                    if seen_derives.insert(did) {
                        code_bytes += code_weight(plan.derives[did as usize].body);
                    }
                }
            }
        }
        for region in &plan.regions {
            if region.arm.is_some_and(|a| guarded_arms.contains(&a.0))
                || region.parent.is_some_and(|p| guarded_nodes.contains(&p.0))
            {
                for expr in [region.subject, region.key] {
                    code_bytes += code_weight(expr);
                    for did in active::access(plan, expr, Opcode::LoadDerive) {
                        if seen_derives.insert(did) {
                            code_bytes += code_weight(plan.derives[did as usize].body);
                        }
                    }
                }
            }
        }
        weights.push(weight);
        codes.push(code_bytes);
    }
    let total_w: usize = weights.iter().sum();
    let max_w = weights.iter().copied().max().unwrap_or(0);
    let max_c = codes.iter().copied().max().unwrap_or(0);
    let pruned_w = total_w - max_w;
    // P9: splitting pays ~500 B Brotli of incompressible SRI digests + loader per cold document;
    // split only when at least one route carries substantial data/code or sibling subtrees are large.
    pruned_w >= 80 || max_c >= 1200
}

/// Evaluate pure computed root derives at build time and return those whose serialized
/// constant JS value is strictly smaller than their transitive pure derive dependencies
/// (e.g., `featuredMenu = menuItems.filter(...)` pruning the full catalog from `/`).
pub(crate) fn constant_derives(
    plan: &Plan,
    runner: &DevStyleSnapshot,
) -> crate::plan::ConstantDerives {
    let mut pure = BTreeSet::new();
    for (i, d) in plan.derives.iter().enumerate() {
        if d.owner.is_some() || d.unsettled || crate::derive::validation_candidate(plan, d.body) {
            continue;
        }
        let ops = active::walk(plan, vec![d.body]);
        let is_pure = ops.iter().all(|ins| {
            !ins.op.operands().contains(&Operand::Idx("resources"))
                && !matches!(
                    ins.op,
                    Opcode::LoadSlot
                        | Opcode::PendingMutation
                        | Opcode::FailedMutation
                        | Opcode::FailureMutation
                        | Opcode::LoadParam
                        | Opcode::LoadItem
                        | Opcode::LoadBound
                )
                && !(ins.op == Opcode::Call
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
                    ))
        });
        if is_pure {
            pure.insert(i as u32);
        }
    }
    let mut serialized: BTreeMap<u32, String> = BTreeMap::new();
    for &id in &pure {
        let name = plan.str(plan.derives[id as usize].name);
        if let Some(val) = runner.derive(name).as_ref().and_then(js_value) {
            serialized.insert(id, val);
        }
    }
    let mut folded = BTreeMap::new();
    for &id in &pure {
        let Some(lit) = serialized.get(&id) else {
            continue;
        };
        let d = &plan.derives[id as usize];
        // Only fold computed pure derives (ones calling another derive or running Map/Filter)
        // when the folded constant is strictly smaller than its pure derive dependencies.
        let ops = active::walk(plan, vec![d.body]);
        let deps: BTreeSet<u32> = ops
            .iter()
            .filter(|i| i.op == Opcode::LoadDerive)
            .map(|i| i.args[0] as u32)
            .filter(|&dep| dep != id)
            .collect();
        if deps.is_empty() {
            if lit.len() >= 512 {
                folded.insert(id, lit.clone());
            }
            continue;
        }
        let dep_bytes: usize = deps
            .iter()
            .filter_map(|dep| serialized.get(dep).map(String::len))
            .sum();
        if dep_bytes > 0 && lit.len() + 32 < dep_bytes {
            folded.insert(id, lit.clone());
        }
    }
    crate::tx_opt::prune_constant_record_fields(plan, runner, &mut folded, js_value);
    crate::plan::ConstantDerives::new(folded)
}

fn js_value(v: &Value) -> Option<String> {
    match v {
        Value::Unit => Some("undefined".into()),
        Value::Bool(b) => Some(if *b { "true" } else { "false" }.into()),
        Value::Number(n) => {
            if !n.is_finite() {
                return None;
            }
            if *n == 0.0 && n.is_sign_negative() {
                Some("-0".into())
            } else {
                Some(exact_core_eval::format_number(*n))
            }
        }
        exact_plan::str_value!() => Some(resource::quote(v.text())),
        Value::Option(None) => Some("null".into()),
        Value::Option(Some(inner)) => js_value(inner),
        Value::List(items) | Value::Record(items) => {
            let mut out = String::from("[");
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                out.push_str(&js_value(item)?);
            }
            out.push(']');
            Some(out)
        }
    }
}

/// Build shared SRI-verified sibling route template ES modules and patch every
/// single-session transactional cold document with its import map & lazy loader.
pub(crate) fn split_tx(
    plan: &Plan,
    documents: &[(String, String)],
    tx_docs: &[TxDoc],
    files: &mut BTreeMap<String, Vec<u8>>,
    census: &mut Census,
    import_map: &mut chunk_api::ImportMap,
    all_tabs: &tab_keys::Selection,
) -> Result<SplitOutcome, String> {
    let mut outcome = SplitOutcome::default();
    if tx_docs.is_empty() {
        return Ok(outcome);
    }

    // 1. Collect one concrete sample URL per declared route.
    let fallback = plan.route_index().fallback();
    let mut samples = vec![None; plan.routes.len()];
    for (url, file) in documents {
        if let Some(route) = plan.route_pattern(url).or(fallback) {
            samples[route].get_or_insert((url.as_str(), file.as_str()));
        }
    }

    let defer_nav = tx_docs.iter().all(|doc| {
        files
            .get(&doc.file)
            .and_then(|b| std::str::from_utf8(b).ok())
            .is_some_and(|h| h.contains(crate::tx_opt::TX_COLD_NAV_MARK))
    });

    // 2. Intersect top-level session bindings across all cold transactional documents so
    // shared template modules reference only names present in every cold session.
    let mut common_bound: Option<BTreeSet<String>> = None;
    let mut any_written: BTreeSet<String> = BTreeSet::new();
    let mut seen_route_shapes: BTreeSet<(&str, bool, bool, bool)> = BTreeSet::new();
    for doc in tx_docs {
        if !seen_route_shapes.insert((
            doc.route_name.as_str(),
            doc.has_inline_tabs,
            doc.has_reactive_each,
            doc.has_cold_handlers,
        )) {
            continue;
        }
        let html = std::str::from_utf8(files.get(&doc.file).ok_or("Missing tx document")?)
            .map_err(|e| e.to_string())?;
        let script = extract_tx_script(html)?;
        let probe = script
            .replacen(
                TX_BOOT_MARK,
                "let regionViews,regionLoads,regionNavSeq,regionLoad,regionContext,regionEnsureCss,regionValidators,regionRegisterValidators,regionRegisterMutations,regionUrlMap,regionNavPath,loadNav;",
                1,
            )
            .replacen(crate::tx_opt::TX_COLD_NAV_MARK, "{}", 1);
        let wrapped = format!("function _s(){{{probe}}}");
        let (bound, written) = chunk_api::session_names(&wrapped)?;
        any_written.extend(written);
        common_bound = Some(match common_bound {
            None => bound,
            Some(prev) => prev.intersection(&bound).cloned().collect(),
        });
    }
    if defer_nav {
        for name in [
            "nav",
            "published",
            "traversing",
            "publishing",
            "record",
            "writing",
            "routeMove",
            "routeHref",
            "routeCommitFn",
            "routeScrollRestore",
            "regionNavSeq",
        ] {
            any_written.insert(name.to_owned());
        }
    }
    let common_bound = common_bound.unwrap_or_default();
    let canonical_session = build_canonical_session(&common_bound, &any_written);

    // 3. Emit one template expression per route (including proved static routes so live
    // sessions can SPA-navigate into them with live root state intact).
    let (derives_flag, bindings_flag) = crate::bindings::selection(plan);
    let binding_graph =
        bindings_flag || resource::sources::platforms(plan) || crate::mode::retained(plan);
    let instances = crate::bindings::scoped(plan) || routes::expanded(plan);
    let flat = !plan.regions.is_empty();
    let reached_len = resource::slots(plan).len();

    let mut any_hoisted_mutations = false;
    let mut any_dynamic_validators = false;
    let mut raw_templates = BTreeMap::new();
    for (route_row, sample) in plan.routes.iter().zip(samples) {
        let name = plan.str(route_row.name).to_string();
        let Some((sample_url, _)) = sample else {
            continue;
        };
        let runner = plan.boot(sample_url).map_err(|d| d.message)?;
        let arms = regions::selection(plan, &runner);
        let tabs = tab_keys::select_arms(plan, arms.clone());
        let mut selected_plan = plan.selection();
        selected_plan.facts.route_arms = Some(arms);
        selected_plan.facts.tx_split = true;
        selected_plan.facts.release_single_session = true;
        selected_plan.facts.authored_tab_keys = tabs.authored.clone();
        selected_plan.facts.derive_cache.set(derives_flag);
        selected_plan.facts.binding_graph.set(binding_graph);
        selected_plan.facts.flat_view.set(flat);
        selected_plan.facts.tx_constant_derives = constant_derives(&selected_plan, &runner);
        selected_plan
            .facts
            .length_stops
            .get_or_init(|| census.length_stops.clone());

        let mut local = Census::default();
        local.length_stops = census.length_stops.clone();
        local.row_markup.clone_from(&census.row_markup);
        local.scheme_cookie = census.scheme_cookie.clone();
        local.region_template = true;
        local.mixed = true;
        local.member_tables = Some(String::new());
        local.css_sheet = std::mem::take(&mut census.css_sheet);
        local.css_sheet_used = Some(BTreeSet::new());

        let emitted = (|| -> Result<String, String> {
            let shapes = selected_plan
                .facts
                .shapes
                .get_or_init(|| crate::shapes::Shapes::select(&selected_plan, &mut local));
            let view_expr = resource::view(&selected_plan, None, None, &mut local, instances)?;
            if !local.refusals.is_empty() {
                return Err(format!("Route {name} template: {:?}", local.refusals));
            }
            // ensure every route-active validator not universally present in
            // all cold documents is emitted and registered permanently before commit.
            let mut reg_vals = Vec::new();
            for vid in crate::derive::route_validators(&selected_plan) {
                let dname = format!("d{vid}");
                if !common_bound.contains(&dname) {
                    crate::derive::call(&selected_plan, vid, &crate::expr::Scope::default())?;
                    reg_vals.push(format!("()=>d{vid}('')"));
                }
            }
            let val_install = if reg_vals.is_empty() {
                String::new()
            } else {
                any_dynamic_validators = true;
                format!("regionRegisterValidators([{}]);", reg_vals.join(","))
            };
            let mut_install =
                crate::tx_opt::emit_sibling_mutation_registration(&selected_plan, &mut local)?;
            if !mut_install.is_empty() {
                any_hoisted_mutations = true;
            }
            let helpers = selected_plan
                .facts
                .expr_helpers
                .get()
                .definitions(false, false)?;
            let derives = selected_plan
                .facts
                .derive_functions
                .borrow()
                .values()
                .cloned()
                .collect::<String>();
            let view_code = shapes.runtime(reached_len, true) + &local.view_functions.take();
            let row_tables = crate::markup::row::tables(&mut local);
            let tables = local.member_tables.as_deref().unwrap_or_default();
            let css_pairs = local
                .css_sheet
                .rules_pairs(local.css_sheet_used.as_ref().unwrap());
            let css_install = if css_pairs.is_empty() {
                String::new()
            } else {
                format!(
                    "regionEnsureCss({});",
                    serde_json::to_string(&css_pairs).unwrap()
                )
            };
            let tab_install = tabs
                .script
                .and(all_tabs.script)
                .map(tab_keys::idempotent_inline_install)
                .unwrap_or_default();
            Ok(format!(
                "(()=>{{{css_install}{tab_install}{tables}{row_tables}{helpers}{derives}{val_install}{mut_install}{view_code}return ()=>({view_expr});}})()"
            ))
        })();
        census.css_sheet = std::mem::take(&mut local.css_sheet);
        for (key, classes) in local.emitted {
            census.emitted.entry(key).or_default().extend(classes);
        }
        raw_templates.insert(name, emitted?);
    }

    const NAV_MODULE_KEY: &str = "__tx_nav__";
    if defer_nav {
        raw_templates.insert(
            NAV_MODULE_KEY.to_owned(),
            crate::tx_opt::build_nav_module(plan)?,
        );
    }

    // 4. Close every template (plus optional deferred nav module) over the common session
    // context and hash into regions/<hash>.js.
    let (mut closed_modules, context_literal) =
        chunk_api::close_templates(&raw_templates, &canonical_session)?;
    const SESSION_HELPERS: &[&str] = &[
        "kept",
        "derived",
        "region",
        "each",
        "controlRow",
        "controlEditor",
        "controlPublish",
        "regionEnsureCss",
        "regionRegisterValidators",
        "regionRegisterMutations",
        "act",
        "routeHref",
        "routeMove",
    ];
    for (name, module_source) in &closed_modules {
        let missing = chunk_api::missing_session_helpers(module_source, SESSION_HELPERS)?;
        if !missing.is_empty() {
            return Err(format!(
                "Split route {name} calls session helper(s) {:?} absent from a cold document",
                missing
            ));
        }
    }
    let nav_path = if let Some(nav_src) = closed_modules.remove(NAV_MODULE_KEY) {
        let path = format!("regions/{}.js", chunk_api::digest(nav_src.as_bytes()));
        files.insert(path.clone(), nav_src.into_bytes());
        Some(path)
    } else {
        None
    };
    let url_map_json = if defer_nav {
        crate::tx_opt::literal_url_map_json(plan)
    } else {
        String::new()
    };
    let mut template_paths: BTreeMap<String, String> = BTreeMap::new();
    for (name, module_source) in closed_modules {
        let path = format!("regions/{}.js", chunk_api::digest(module_source.as_bytes()));
        files.insert(path.clone(), module_source.into_bytes());
        template_paths.insert(name, path);
    }

    // 5. Patch every cold transactional document with its inline boot loader and SRI import map.
    let verify_js: String = include_str!("region-verified.js")
        .lines()
        .map(str::trim)
        .collect();
    let mut entries = BTreeMap::new();
    for doc in tx_docs {
        let html_bytes = files.get(&doc.file).ok_or("Missing tx document")?;
        let html = std::str::from_utf8(html_bytes).map_err(|e| e.to_string())?;
        let doc_has_keep = html.contains(",keep:1}");
        let mut sibling_paths = BTreeMap::new();
        let mut integrity = BTreeMap::new();
        for (route_name, path) in &template_paths {
            // 1177.022 I2: include the cold route's own constructible
            // template only when the cold document uses keep:1 elision so first departure
            // loads it in parallel before committing (offline-safe Back).
            if !doc_has_keep && route_name == &doc.route_name {
                continue;
            }
            sibling_paths.insert(route_name.as_str(), path.as_str());
            integrity.insert(format!("/{path}"), regions::sri_of(path));
        }
        if let Some(np) = &nav_path {
            integrity.insert(format!("/{np}"), regions::sri_of(np));
        }
        let preinstalled_css = extract_inlined_classes(html);
        let paths_json =
            crate::sanitize::escape_inline_script(&serde_json::to_string(&sibling_paths).unwrap());
        let css_json = serde_json::to_string(&preinstalled_css).unwrap();
        let route_lit = resource::quote(&doc.route_name);
        let tabs_flag = if doc.has_inline_tabs {
            "r._exactTabs=1;"
        } else {
            ""
        };
        let nav_shim = if let Some(np) = &nav_path {
            format!(
                "const regionUrlMap={url_map_json},regionNavPath={};\
const loadNav=()=>navMod?Promise.resolve(navMod):(navLoad??=loadRegion(regionNavPath).then(m=>(navMod=m.default(regionContext()))).catch(e=>{{navLoad=null;throw e;}}));",
                resource::quote(np)
            )
        } else {
            String::new()
        };
        let val_decl = if any_dynamic_validators {
            ",regionValidators=[];function regionRegisterValidators(list){for(const fn of list)if(!regionValidators.includes(fn))regionValidators.push(fn);}"
        } else {
            ";"
        };
        let mut_decl = if any_hoisted_mutations {
            "function regionRegisterMutations(srcs,muts){for(const[s,req]of srcs)if(!sources[s])sources[s]=req;for(const[m,dec,th]of muts)if(!mutations[m].decode){mutations[m].decode=dec;mutations[m].then=th;}}"
        } else {
            ""
        };
        let load_fn = if doc_has_keep {
            format!(
                "const coldRoute={route_lit};let coldReady=false,regionNavSeq=0,regionScope;\
const regionContext=()=>regionScope??={context_literal};\
{nav_shim}\
function regionLoad(name){{const tasks=[];if(!coldReady&&name!==coldRoute){{if(!regionLoads.has(coldRoute)){{const cp=regionPaths[coldRoute];if(cp)regionLoads.set(coldRoute,loadRegion(cp).then(m=>{{const f=m.default(regionContext());regionViews.set(coldRoute,f);coldReady=true;return f;}}).finally(()=>regionLoads.delete(coldRoute)));}}if(regionLoads.has(coldRoute))tasks.push(regionLoads.get(coldRoute));}}if(!regionViews.has(name)){{if(!regionLoads.has(name)){{const p=regionPaths[name];if(!p)return Promise.reject(Error('Unknown region: '+name));regionLoads.set(name,loadRegion(p).then(m=>{{const f=m.default(regionContext());regionViews.set(name,f);return f;}}).finally(()=>regionLoads.delete(name)));}}tasks.push(regionLoads.get(name));}}return tasks.length?Promise.all(tasks):undefined;}}"
            )
        } else {
            format!(
                "let regionNavSeq=0,regionScope;\
const regionContext=()=>regionScope??={context_literal};\
{nav_shim}\
function regionLoad(name){{if(regionViews.has(name))return;if(!regionLoads.has(name)){{const p=regionPaths[name];if(!p)return Promise.reject(Error('Unknown region: '+name));regionLoads.set(name,loadRegion(p).then(m=>{{const f=m.default(regionContext());regionViews.set(name,f);return f;}}).finally(()=>regionLoads.delete(name)));}}return regionLoads.get(name);}}"
            )
        };
        let boot_shim = format!(
            "{tabs_flag}const regionPaths={paths_json},regionCss=new Set({css_json}){val_decl}{mut_decl}\
function regionEnsureCss(rows){{let a='';for(const[k,v]of rows)if(!regionCss.has(k)){{regionCss.add(k);a+='.'+k+'{{'+v+'}}';}}if(a){{const s=document.createElement('style');s.textContent=a;document.head.appendChild(s);}}}}\
{verify_js}\
const regionIntegrity=()=>{{const m=document.querySelector('script[type=\"importmap\"]');return m?JSON.parse(m.textContent).integrity:null;}};\
const loadRegion=path=>{{const i=regionIntegrity()?.['/'+path];if(!i)return Promise.reject(Error('Region integrity check failed: '+path));return verifiedRegion(path,i);}};\
const regionViews=new Map([[{route_lit},coldView]]),regionLoads=new Map();\
{load_fn}"
        );
        let mut patched = html.replacen(TX_BOOT_MARK, &boot_shim, 1).replace(
            TX_VAL_MARK,
            if any_dynamic_validators {
                "for(const v of regionValidators)v('');"
            } else {
                ""
            },
        );
        if defer_nav {
            let init_expr = crate::tx_opt::cold_nav_init(plan, &doc.route_name, &doc.url)?;
            patched = patched.replacen(crate::tx_opt::TX_COLD_NAV_MARK, &init_expr, 1);
        }
        if patched.contains(TX_BOOT_MARK) {
            return Err(format!("Duplicate tx boot marker in {}", doc.file));
        }
        let mut boot_module = None;
        if let Some(deferred) =
            crate::tx_wake::maybe_defer_boot(plan, defer_nav, doc, &patched, &integrity, files)?
        {
            patched = deferred.html;
            integrity = deferred.integrity;
            boot_module = Some(deferred.boot_path);
        }
        let final_html = if !integrity.is_empty() {
            let (map_markup, map_digest) = regions::import_map_markup(&integrity);
            // place <script type="importmap"> in <head> so it never
            // sits inside document.body.children when cold adopt(r, view()) runs.
            let insert_at = patched
                .rfind("</head>")
                .or_else(|| patched.rfind("<script>(()=>{"))
                .ok_or_else(|| format!("Missing </head> or inline script in {}", doc.file))?;
            let mut out = String::with_capacity(patched.len() + map_markup.len());
            out.push_str(&patched[..insert_at]);
            out.push_str(&map_markup);
            out.push_str(&patched[insert_at..]);
            import_map.insert(
                doc.file.clone(),
                (insert_at..insert_at + map_markup.len(), map_digest),
            );
            out
        } else {
            patched
        };
        files.insert(doc.file.clone(), final_html.into_bytes());
        outcome.scripted.push(doc.file.clone());
        if let Some(tpl) = template_paths.get(&doc.route_name) {
            let mut entry = serde_json::json!({
                "template": format!("/{tpl}"),
                "route": doc.route_name,
                "single_session": true,
            });
            if let Some(bp) = boot_module {
                entry["boot"] = format!("/{bp}").into();
            }
            entries.insert(doc.file.clone(), entry);
        }
    }

    outcome.verified_template_modules = true;
    let urls: BTreeMap<_, _> = template_paths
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
        "entries": entries,
        "single_session": true,
    }));
    Ok(outcome)
}

fn extract_tx_script(html: &str) -> Result<&str, String> {
    let mark = html
        .find(TX_BOOT_MARK)
        .ok_or("Missing tx boot marker in cold document")?;
    let start = html[..mark]
        .rfind("<script>(()=>{")
        .ok_or("Missing inline script opener before tx boot marker")?
        + "<script>(()=>{".len();
    let end = html[mark..]
        .find("})();</script>")
        .map(|off| mark + off)
        .ok_or("Missing inline script closer after tx boot marker")?;
    Ok(&html[start..end])
}

fn build_canonical_session(bound: &BTreeSet<String>, written: &BTreeSet<String>) -> String {
    let mut out = String::from("function _s(){");
    for name in bound {
        if written.contains(name) {
            out.push_str(&format!("let {name}=0;{name}=1;"));
        } else {
            out.push_str(&format!("const {name}=0;"));
        }
    }
    out.push('}');
    out
}

/// Extract `.e<id>{` class names already emitted in the cold document's `<style>` block.
fn extract_inlined_classes(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(style_start) = html.find("<style>") else {
        return out;
    };
    let rest = &html[style_start + 7..];
    let Some(style_end) = rest.find("</style>") else {
        return out;
    };
    let css = &rest[..style_end];
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'.' && bytes.get(i + 1) == Some(&b'e') {
            let start = i + 1;
            let mut j = start + 1;
            while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
                j += 1;
            }
            if bytes.get(j) == Some(&b'{') && j > start + 1 {
                out.push(css[start..j].to_owned());
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
#[path = "region_tx_tests.rs"]
mod tests;
