use crate::{
    diagnostic::{refusal, STATIC},
    provenance,
};
use exact_core_engine::{project_static_snapshot_at, DevStyleSnapshot, SsrInstanceStep, SsrNode};
use exact_diag::{Diagnostic, Range};
use exact_kernel_style::{NodeType, PropId, StyleId};
use exact_plan::{ArmsId, NodesId};
use std::{collections::BTreeMap, path::Path};
#[cfg(test)]
#[path = "length_writer_tests.rs"]
mod length_writer_tests;
#[path = "nodes.rs"]
pub(crate) mod nodes;
#[cfg(test)]
#[path = "nodes_tests.rs"]
mod nodes_tests;
#[path = "props.rs"]
pub(crate) mod props;
#[path = "styles.rs"]
pub(crate) mod styles;
#[cfg(test)]
#[path = "styles_tests.rs"]
mod styles_tests;
pub(crate) use crate::sanitize::escape;

#[derive(Default)]
pub(crate) struct Page {
    pub html: String,
    pub root_mode: String,
    pub host_head: String,
    pub app_head: String,
    pub activation: String,
    pub activation_view: Option<std::ops::Range<usize>>,
    /// A route module binds its root through `regionScript` instead of `document.currentScript`.
    pub activation_module: bool,
    pub edit_activation: Option<String>,
    pub region_edits: Vec<crate::regions::Edit>,
    pub(crate) region_draft: Option<crate::regions::Draft>,
    pub request_head: crate::routes::requests::Launch,
    pub initial_read: bool,
    pub startup_boundary: bool,
    pub shape_data: String,
    pub control_needs: crate::control::Needs,
    pub(crate) cold_control: Option<bool>,
    pub(crate) cold: crate::control::ColdControls,
    cold_unread: Vec<u32>,
    selected_options: std::collections::BTreeSet<u32>,
    pub(crate) inline_press: bool,
    pub(crate) rebind_controls: bool,
    pub control_hooks: Option<crate::control::Hooks>,
    pub(crate) view_helpers: crate::expr::Helpers,
    pub viewport_activation: bool,
    pub(crate) has_inline_script: bool,
    pub(crate) press_haptic: bool,
    pub(crate) window_baked: bool,
    pub viewport_reads: Option<exact_plan_analysis::viewport_reads::Reads>,
    pub root_height: bool,
    pub drag_style: String,
    pub covered: bool,
    pub split_style: String,
    pub grouped_style: String,
    pub part_style: String,
    pub animation_style: String,
    pub paired_paint: bool,
    pub destructive_ink: bool,
    pub head: exact_plan_kernel_helpers::head::Head,
    pub hero_preloads: Vec<String>,
    pub elements: BTreeMap<String, Range>,
    pub region_links: Vec<String>,
    pub(crate) deferred_href: bool,
    /// The activation resolves an href through the routing table at run time.
    pub(crate) route_href: bool,
    pub region_sites: BTreeMap<NodesId, bool>,
    active: crate::active::Active,
}

impl Page {
    fn region_site(&mut self, site: NodesId) {
        self.region_sites
            .entry(site)
            .and_modify(|unique| *unique = false)
            .or_insert(true);
    }

    pub(crate) fn shift_activation_view(&mut self, prefix: usize) {
        if let Some(view) = &mut self.activation_view {
            *view = view.start + prefix..view.end + prefix;
        }
        for edit in &mut self.region_edits {
            edit.shift(0, prefix);
        }
    }
}

pub(crate) fn record_region_link(links: &mut Vec<String>, href: &str) {
    if href.starts_with('/') && !href.starts_with("//") {
        links.push(href.split('#').next().unwrap().into());
    }
}

struct Context<'a> {
    row_markup: Option<&'a crate::markup::row::Bake>,
    plan: &'a crate::plan::Plan<'a>,
    ranges: provenance::NodeRanges<'a>,
    app: &'a Path,
    routes: &'a [(String, String)],
    census: &'a mut crate::census::Census,
    live: bool,
    split: bool,
    split_root: Option<String>,
    outlet: ColdOutlet<'a>,
    ids: props::MountedIds,
}

#[derive(Clone, Copy)]
enum ColdOutlet<'a> {
    Absent,
    Known(&'a str),
    Request(Option<exact_plan::NodesId>),
}

impl ColdOutlet<'_> {
    fn covers(
        self,
        plan: &crate::plan::Plan,
        site: NodesId,
        value: Option<&str>,
        shared: bool,
    ) -> bool {
        match self {
            Self::Absent => false,
            Self::Known(key) => value != Some(key) || shared && !pattern_key_is_stable(plan, site),
            Self::Request(outlet) => {
                let same_key = |root| {
                    let key = |node: NodesId| {
                        props::binding(plan, node.0 as usize, PropId::NavigationKey)
                    };
                    let (a, b) = (key(root)?, key(site)?);
                    let same_scope = enclosing_arm(plan, root) == enclosing_arm(plan, site);
                    Some(same_scope && plan.code(a.expr) == plan.code(b.expr))
                };
                !outlet.and_then(same_key).unwrap_or(false)
            }
        }
    }
}

pub(crate) fn enclosing_arm(plan: &crate::plan::Plan, mut node: NodesId) -> Option<ArmsId> {
    loop {
        let row = plan.node(node);
        if row.arm.is_some() {
            return row.arm;
        }
        node = row.parent?;
    }
}

pub(crate) fn enclosing_region_arm(
    plan: &crate::plan::Plan,
    region: &exact_plan::RegionsRow,
) -> Option<ArmsId> {
    region
        .arm
        .or_else(|| region.parent.and_then(|node| enclosing_arm(plan, node)))
}

#[derive(Clone, Copy)]
enum RouteRow {
    Tab,
    Visit,
}

// Only the router's own tab and visit rows have a stable identity on a shared document.
fn cold_route_row(
    plan: &crate::plan::Plan,
    mut arm: Option<ArmsId>,
    depth: u64,
) -> Option<RouteRow> {
    use exact_plan::{Opcode, RegionKind, Stdlib};
    let enclosing = |region| enclosing_region_arm(plan, region);
    for _ in 0..depth {
        arm = enclosing(plan.region(plan.arm(arm?).region));
    }
    let region = plan.region(plan.arm(arm?).region);
    if region.kind != RegionKind::Each {
        return None;
    }
    let code = exact_plan::bytecode::instructions(plan.code(region.subject))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let [load, read, end] = code.as_slice() else {
        return None;
    };
    if end.op != Opcode::Return {
        return None;
    }
    let router = load.op == Opcode::LoadSlot
        && plan
            .router
            .is_some_and(|slot| u64::from(slot.0) == load.args[0]);
    match (router, load.op, read.op, read.args[0]) {
        (true, _, Opcode::Call, call) if call == Stdlib::Stack as u64 => Some(RouteRow::Visit),
        (true, _, Opcode::Field, 1) => Some(RouteRow::Tab),
        (_, Opcode::LoadItem, Opcode::Field, 1)
            if matches!(
                cold_route_row(plan, enclosing(region), load.args[0]),
                Some(RouteRow::Tab)
            ) =>
        {
            Some(RouteRow::Visit)
        }
        _ => None,
    }
}

fn pattern_key_is_stable(plan: &crate::plan::Plan, site: NodesId) -> bool {
    use exact_plan::{Opcode as O, Stdlib as F};
    let Some(key) = props::binding(plan, site.0 as usize, PropId::NavigationKey) else {
        return true;
    };
    let code = crate::active::walk(plan, vec![key.expr]);
    let arm = enclosing_arm(plan, site);
    code.iter().enumerate().all(|(i, op)| {
        let next = code.get(i + 1);
        let field = next.filter(|op| op.op == O::Field).map(|op| op.args[0]);
        match op.op {
            O::Call
                if matches!(
                    F::from_wire(op.args[0] as u8),
                    Some(F::SearchParam | F::Fragment)
                ) =>
            {
                false
            }
            O::Call if op.args[0] == F::Top as u64 => matches!(field, Some(0 | 1 | 3)),
            O::LoadSlot => {
                plan.router
                    .is_some_and(|slot| u64::from(slot.0) == op.args[0])
                    && (field == Some(0)
                        || next.is_some_and(|op| op.op == O::Call && op.args[0] == F::Top as u64))
            }
            O::LoadItem => match cold_route_row(plan, arm, op.args[0]) {
                Some(RouteRow::Tab) => field == Some(0),
                Some(RouteRow::Visit) => matches!(field, Some(0 | 1 | 3)),
                None => false,
            },
            O::LoadBound | O::LoadIndex | O::LoadLocal | O::LoadParam | O::LoadResource => false,
            _ => true,
        }
    })
}

#[cfg(test)]
pub(crate) fn project(
    runner: &DevStyleSnapshot,
    map: &contract::SourceMap,
    app: &Path,
    routes: &[(String, String)],
    census: &mut crate::census::Census,
    live: bool,
    style_candidate: bool,
) -> Result<Page, Box<Diagnostic>> {
    project_plan(
        crate::plan::Plan::new(runner.plan()),
        runner,
        map,
        app,
        routes,
        census,
        (live, style_candidate),
    )
}

pub(crate) fn project_plan<'p>(
    mut plan: crate::plan::Plan<'p>,
    runner: &'p DevStyleSnapshot,
    map: &'p contract::SourceMap,
    app: &Path,
    routes: &[(String, String)],
    census: &mut crate::census::Census,
    (live, style_candidate): (bool, bool),
) -> Result<Page, Box<Diagnostic>> {
    plan.idref_sources = Some(map);
    // The handler census compares this document's records with what it emits.
    census.document_handlers.clear();
    #[cfg(test)]
    census.observe_routes(&mut plan);
    plan.facts.development = census.development;
    plan.facts.drawings = census.drawings.clone();
    plan.facts.worlds = census.worlds.clone();
    plan.facts.mounted_refs = census.mounted_refs;
    plan.facts.tooltips = census.tooltips;
    plan.facts.shortcuts.clone_from(&census.shortcuts);
    plan.facts.modules = census.modules.clone();
    plan.facts.motion = census.motion.clone();
    plan.facts.media = census.media.clone();
    plan.facts
        .authored_tab_keys
        .clone_from(&census.authored_tab_keys);
    plan.facts.viewport_bake = plan
        .resources
        .iter()
        .filter(|row| crate::resource::sources::platform(&plan, row))
        .filter_map(|row| {
            runner.resource(plan.str(row.name)).map(|value| {
                (
                    row.name.0,
                    (
                        value.clone(),
                        !runner.resource_is_placeholder(plan.str(row.name)),
                    ),
                )
            })
        })
        .collect();
    if style_candidate {
        plan.facts.live_style_choice = runner
            .roots()
            .iter()
            .any(|root| mounted_live_style_choice(runner.view_node(*root).unwrap(), runner, &plan));
        plan.facts.live_length = crate::bindings::reachable_length(&plan);
    }
    census.live_style |= plan.facts.local_style_turn();
    let live = live || plan.facts.local_style_turn();
    if live {
        crate::commands::prove_row_ids(&plan);
    }
    let plan = &plan;
    if census.development {
        (census.sites, census.selections) =
            provenance::sites(plan, map, app, census.session_selection).map_err(unsupported)?;
    }
    let mut page = Page {
        cold_control: Some(false),
        head: runner.head(),
        root_mode: crate::window_mode::initial(plan, runner),
        host_head: crate::commands::scheme_head(census.scheme_cookie.as_ref()),
        ..Page::default()
    };
    page.cold.routed = plan.router.is_some();
    census.layout_defaults = styles::LayoutDefaults::default();
    census.editable_button_layout = false;
    census.root_height = false;
    census.local_insets = 0;
    census.paired_paint = false;
    census.unreachable_destructive.clear();
    census.mounted_shadows.clear();
    if crate::resource::sources::platforms(plan) {
        page.viewport_reads = Some(painted_viewport_reads(plan, runner).map_err(unsupported)?);
    }
    let literal_mode = if !live && census.fragment.is_none() {
        crate::window_mode::bare(plan)
    } else {
        None
    };
    census.literal_window = literal_mode;
    let covers = live
        && census.fragment.is_none()
        && !census.defer_cover
        && plan.router.is_some()
        && crate::routes::joined(plan);
    let split = crate::routes::split::active(plan, census);
    if split {
        page.covered = true;
    }
    let row_markup = census.row_markup.clone();
    fn collect_ids(node: SsrNode<'_>, names: &mut Vec<String>) {
        if let Some(id) = node.props.str(PropId::Id) {
            names.push(id.into());
        }
        for child in node.child_nodes() {
            collect_ids(child, names);
        }
    }
    let mut ids = props::MountedIds::default();
    for root in runner.roots() {
        collect_ids(runner.view_node(root).unwrap(), &mut ids.names);
    }
    let mut context = Context {
        row_markup: row_markup.as_deref(),
        plan,
        ranges: provenance::NodeRanges::new(map),
        app,
        routes,
        census,
        live,
        split,
        split_root: split
            .then(|| crate::routes::split::cold_root(plan, runner))
            .flatten(),
        outlet: ColdOutlet::Absent,
        ids,
    };
    for (index, root) in runner.roots().iter().enumerate() {
        let node = runner.view_node(*root).expect("A snapshot root exists");
        let key = node.props.str(PropId::NavigationKey);
        context.outlet = match key
            .filter(|_| (covers || split) && node.props.str(PropId::NavigationBack).is_some())
        {
            Some(key) if context.census.pattern_cover => {
                let site = runner.view_site(node.id);
                if site.is_some_and(|site| pattern_key_is_stable(plan, site)) {
                    ColdOutlet::Known(key)
                } else {
                    ColdOutlet::Request(site)
                }
            }
            Some(key) => ColdOutlet::Known(key),
            None => ColdOutlet::Absent,
        };
        let collect_links = context.census.split_regions;
        emit(
            node,
            &index.to_string(),
            runner,
            &mut page,
            &mut context,
            collect_links,
            true,
        )?;
    }
    if crate::control::admission::outside(plan) {
        page.cold_control = Some(false);
        page.cold = crate::control::ColdControls {
            routed: page.cold.routed,
            discrete: page.cold.discrete,
            mounted_reader: page.cold.mounted_reader,
            mounted: page.cold.mounted,
            ..Default::default()
        };
    } else {
        let fragment = context.census.fragment.is_some();
        let facts = crate::control::Hooks::for_plan(plan, plan, false, fragment);
        page.cold.cut(plan, &facts);
    }
    // A page with web sign-in is refused live or baked, so no page settled at build publishes
    // an account value without the account runtime.
    let auth = crate::admission::auth::refusal(plan, context.census, live);
    if let Some(why) = auth {
        context.census.refuse("plan:script", why);
    }
    if live {
        let (ink, unreachable) = props::destructive::live(plan, runner);
        page.destructive_ink |= ink;
        context.census.unreachable_destructive = unreachable;
        if context.census.route_launch && !plan.resources.is_empty() {
            let set = exact_plan::launch_set::LaunchSet::derive(plan);
            let keep_headers = !crate::web_keep::eligible_indices(plan, context.census).is_empty();
            page.request_head = crate::routes::requests::document(plan, runner, &set, keep_headers)
                .map_err(unsupported)?;
            page.initial_read = crate::routes::requests::initial_read(plan, runner, &set);
        }
        if !context.census.emitted_live || context.census.refusals.is_empty() {
            context.census.emitted_live = true;
            if auth.is_none() {
                let result =
                    crate::activation_cache::ActivationCache::run(plan, &mut page, context.census);
                context.census.take("plan:script", result, ());
            }
        }
        page.root_height |= context.census.root_height;
        page.paired_paint |= context.census.paired_paint;
        if context.census.refusals.is_empty() && !page.activation.is_empty() {
            page.activation =
                crate::viewport_list::finish(plan, std::mem::take(&mut page.activation))
                    .map_err(unsupported)?;
            crate::control::activate(plan, &mut page).map_err(unsupported)?;
            let before = page.activation.len();
            let prefix = nodes::runtime(plan, &mut page.activation, context.census.development)
                .map_err(unsupported)?;
            page.shift_activation_view(prefix);
            if let Some(view) = &page.activation_view {
                let suffix = page.activation.len() - before - prefix;
                for edit in &mut page.region_edits {
                    edit.shift(view.end, suffix);
                }
            }
            if plan.facts.development && crate::resource::sources::platforms(plan) {
                page.activation = crate::turn_work::rows(&page.activation).map_err(unsupported)?;
            }
            crate::markup::row::finish(context.census, &mut page);
        }
    } else if literal_mode.is_none() {
        page.activation = page
            .active
            .script(plan, page.cold, context.census)
            .map_err(unsupported)?;
    }
    let before = page.html.len();
    crate::control::cold_doors(
        &mut page.html,
        page.cold,
        &page.cold_unread,
        !page.activation.is_empty() || page.inline_press,
        crate::control::retain_focus(plan),
    );
    // The cold doors write only scripts.
    page.has_inline_script |= page.html.len() > before;
    if !page.shape_data.is_empty() {
        page.html.push_str(&page.shape_data);
    }
    if plan
        .facts
        .part_rules
        .borrow()
        .iter()
        .any(|rule| rule.starts_with("input[data-exact-slider-fill="))
    {
        page.html.push_str("<script>");
        page.html.push_str(include_str!("slider.js"));
        page.html.push_str("</script>");
        page.has_inline_script = true;
    }
    if plan.view_nodes().any(|(site, _)| {
        props::literal(plan, site, PropId::AccessibilityRole).as_deref() == Some("tooltip")
            && props::literal(plan, site, PropId::Popover).as_deref() == Some("manual")
    }) {
        plan.facts.tooltips.publish(plan, &mut page);
    }
    page.press_haptic = plan.facts.emitted_press_haptic.get();
    if page.press_haptic && context.census.embed.is_none() {
        crate::press_haptic::publish(&mut page);
    }
    if let Some(policy) = &plan.facts.shortcuts {
        crate::shortcuts::publish(policy, &mut page);
    }
    page.html.push_str(&page.activation);
    page.control_needs = crate::control::needs(plan, map, context.app);
    page.animation_style = crate::keyframes::stylesheet(plan);
    page.part_style = plan.facts.part_rules.borrow().iter().cloned().collect();
    if crate::commands::popovers(plan, false) {
        page.part_style
            .push_str("[popover]:not(:popover-open):not(dialog[open]){display:none!important}");
    }
    if context.census.embed.is_none() && context.census.fragment.is_none() {
        page.part_style
            .push_str(crate::routes::split::sheet_style(plan));
    }
    context.census.local_insets |= plan.facts.local_insets.get();
    if split {
        page.split_style = crate::routes::split::style_for(plan, context.census.embed.is_some());
    }
    Ok(page)
}

fn painted_viewport_reads(
    plan: &crate::plan::Plan,
    runner: &DevStyleSnapshot,
) -> Result<exact_plan_analysis::viewport_reads::Reads, String> {
    use std::collections::BTreeSet;

    let mut sites = BTreeSet::new();
    let mut arms = BTreeSet::new();
    for (_, site, path) in runner.view_sites_all() {
        sites.insert(site);
        arms.extend(path.into_iter().filter_map(|step| match step {
            SsrInstanceStep::Row { region, .. } => plan.region(region).arms.iter().next(),
            SsrInstanceStep::Arm { region, arm } => {
                arm.and_then(|index| plan.region(region).arms.iter().nth(index))
            }
        }));
    }
    for &(region, idx, _) in runner.active_regions() {
        if let Some(arm) = plan.region(region).arms.iter().nth(idx) {
            arms.insert(arm);
        }
    }
    let mut codes = Vec::new();
    let mut handlers = Vec::new();
    for site in &sites {
        let node = plan.node(*site);
        codes.extend(node.bindings.iter().map(|id| plan.binding(id).expr));
        for id in node.handlers.iter() {
            handlers.push(id);
            let handler = plan.handler(id);
            codes.push(plan.action(handler.action).body);
            codes.extend(handler.args.iter().map(|id| plan.arg(id).expr));
        }
    }
    // The subject still decides membership for an empty list at a mounted site.
    for region in &plan.regions {
        if region.parent.is_none_or(|site| sites.contains(&site))
            && region.arm.is_none_or(|arm| arms.contains(&arm))
        {
            codes.push(region.subject);
            if region.arms.iter().any(|arm| arms.contains(&arm)) {
                codes.push(region.key);
            }
        }
    }
    viewport_inputs(plan, &mut codes);
    Ok(exact_plan_analysis::viewport_reads::Reads::of_codes(
        plan, &codes, &handlers,
    ))
}

fn viewport_inputs(plan: &crate::plan::Plan, codes: &mut Vec<exact_plan::Code>) {
    use exact_plan::{Opcode, Operand};
    use std::collections::BTreeSet;

    let mut slots = BTreeSet::new();
    let mut resources = BTreeSet::new();
    let mut start = 0;
    while start < codes.len() {
        let reached = crate::active::walk(plan, codes[start..].to_vec());
        start = codes.len();
        for i in reached {
            if i.op == Opcode::LoadSlot && slots.insert(i.args[0]) {
                codes.push(plan.slots[i.args[0] as usize].init);
            }
            for (operand, id) in i.op.operands().iter().zip(i.args) {
                if *operand == Operand::Idx("resources") && resources.insert(id) {
                    codes.extend(
                        plan.resources[id as usize]
                            .gate
                            .iter()
                            .map(|a| plan.arg(a).expr),
                    );
                }
            }
        }
    }
}

fn mounted_live_style_choice(
    node: SsrNode<'_>,
    runner: &DevStyleSnapshot,
    plan: &crate::plan::Plan,
) -> bool {
    if node.node_type == NodeType::Head
        || node.node_type == NodeType::List && node.props.bool(PropId::Virtualized) == Some(true)
    {
        // The live projection omits head nodes and substitutes a window mount for the list.
        return false;
    }
    runner.view_site(node.id).is_some_and(|site| {
        plan.node(site)
            .bindings
            .iter()
            .any(|id| crate::bindings::styles::live_choice(plan, &plan.binding(id)))
    }) || node
        .child_nodes()
        .any(|child| mounted_live_style_choice(child, runner, plan))
}

fn emit(
    node: SsrNode<'_>,
    path: &str,
    runner: &DevStyleSnapshot,
    page: &mut Page,
    context: &mut Context<'_>,
    collect_links: bool,
    interactive: bool,
) -> Result<(), Box<Diagnostic>> {
    match emit_checked(
        node,
        path,
        runner,
        page,
        context,
        collect_links,
        interactive,
    ) {
        Ok(()) => Ok(()),
        Err(d) => {
            if let Some(site) = runner.view_site(node.id) {
                let site = site.0;
                let message = d
                    .message
                    .strip_prefix(&format!("Node {site} needs "))
                    .unwrap_or(&d.message);
                context.census.refuse(format!("node:{site}"), message);
            } else {
                let parent = |node: &SsrNode<'_>| node.parent.and_then(|id| runner.view_node(id));
                let site = std::iter::successors(parent(&node), parent)
                    .find_map(|ancestor| runner.view_site(ancestor.id));
                context.census.refuse_unmapped_node(site, *d);
            }
            for (index, child) in node.child_nodes().enumerate() {
                emit(
                    child,
                    &format!("{path}/{index}"),
                    runner,
                    page,
                    context,
                    collect_links,
                    interactive,
                )?;
            }
            Ok(())
        }
    }
}

fn emit_checked(
    node: SsrNode<'_>,
    path: &str,
    runner: &DevStyleSnapshot,
    page: &mut Page,
    context: &mut Context<'_>,
    mut collect_links: bool,
    mut interactive: bool,
) -> Result<(), Box<Diagnostic>> {
    let Context {
        row_markup,
        plan,
        ranges,
        app,
        routes,
        census,
        live,
        split,
        split_root,
        outlet,
        ids,
    } = context;
    let site = runner.view_site(node.id).ok_or_else(|| {
        if node.props.str(PropId::ListItemKey).is_some() {
            refusal(
                STATIC,
                "A windowed list row needs its live web projection",
                "Remove virtualized=true to render this as an ordinary list",
            )
        } else {
            unsupported("A node lacks its plan site")
        }
    })?;
    if node.is_root {
        page.root_height |= styles::root_value(node.style);
    }
    if !*live
        && !*split
        && node.props.str(PropId::NavigationKey).is_some()
        && runner.inactive(node.id)
    {
        return Ok(());
    }
    if census.native {
        let row = plan.node(site);
        for key in row
            .bindings
            .iter()
            .map(|b| format!("binding {}", b.0))
            .chain(row.handlers.iter().map(|h| format!("handler {}", h.0)))
        {
            if !census.drops(&key) {
                census.record(key, "markup");
            }
        }
    }
    // The live plan emits the full document list, without the runner's window wrappers.
    let cold_mount = *live
        && node.node_type == NodeType::List
        && node.props.bool(PropId::Virtualized) == Some(true);
    let window = cold_mount
        .then(|| crate::list_window::pitch(plan, site))
        .flatten();
    if cold_mount
        && window.is_none()
        && !(*split && crate::routes::split::pane(plan, site.0 as usize))
    {
        if census.split_regions {
            page.region_site(site);
        }
        page.html
            .push_str(&format!("<div data-k=\"n{}\"></div>", site.0));
        return Ok(());
    }
    let range = ranges.range(site.0 as usize, app).map_err(unsupported)?;
    let needs = |e| unsupported(format!("Node {} needs {e}", site.0)).range(range.clone());
    if node.node_type == NodeType::Head {
        for (id, _) in node.props.iter() {
            if crate::head::field(id).is_none() {
                return Err(unsupported(format!(
                    "head property {} needs its document projection",
                    id.name()
                ))
                .into());
            }
        }
        if !*live {
            for id in plan.node(site).bindings.iter() {
                census.record(format!("binding {}", id.0), "markup");
            }
        }
        return Ok(());
    }
    let drawing = plan.facts.drawings.admits(plan, &plan.node(site));
    let world = plan.facts.worlds.admits(plan, &plan.node(site));
    let native_view = plan.facts.modules.view_tag(plan, &plan.node(site));
    let kind = if drawing || world || native_view.is_some() {
        NodeType::View
    } else {
        node.node_type
    };
    let (tag, namespace) = if crate::preview::managed(plan, &plan.node(site)) {
        ("exact-preview", nodes::HTML)
    } else if let Some(custom_tag) = native_view {
        (custom_tag, nodes::HTML)
    } else {
        nodes::element(plan, kind, node.props).map_err(needs)?
    };
    let tag = match node.is_inline_run() {
        true => nodes::inline_run(tag, node.props.str(PropId::Href).is_some()),
        false => tag,
    };
    let row = row_markup
        .map(|bake| {
            bake.content(
                site.0 as usize,
                node.props.str(PropId::Text).unwrap_or_default(),
            )
        })
        .transpose()
        .map_err(unsupported)?
        .flatten();
    let constant = if row.is_none() {
        crate::static_pages::project_node_markup(
            plan,
            site.0 as usize,
            node.props.str(PropId::Text).unwrap_or_default(),
            *live,
            *row_markup,
        )?
    } else {
        None
    };
    let markup = row.or(constant.as_ref());
    let heading = heading_tag(node.props).map_err(|e| unsupported(e).range(range.clone()))?;
    let tag = heading.as_deref().unwrap_or(tag);
    page.destructive_ink |= tag == "button"
        && node
            .props
            .get(PropId::Destructive)
            .and_then(|value| value.as_bool())
            == Some(true)
        && props::destructive::uses_ink(plan, site.0 as usize);
    let pressable = node.node_type == NodeType::Pressable && tag == "button";
    interactive &= node.props.bool(PropId::Inert) != Some(true);
    let enabled = interactive && node.props.bool(PropId::Disabled) != Some(true);
    let authored = plan.node(site);
    let kind = crate::control::row_kind(plan, site.0 as usize, &authored);
    let reader = authored.handlers.iter().any(|h| {
        matches!(
            plan.handler(h).event,
            exact_plan::EventKind::Input | exact_plan::EventKind::Change
        )
    });
    let text_reader = kind == 2 && matches!(tag, "input" | "textarea") && reader;
    if plan.router.is_some()
        && enabled
        && kind == 1
        && !reader
        && nodes::bound_value(plan, &authored)
    {
        page.cold.unread = true;
        page.cold_unread.push(site.0);
    }
    page.cold.choice_reader |= enabled && kind == 1 && reader;
    page.cold.select_reader |= enabled && kind == 1 && reader && tag == "select";
    page.cold.checked_reader |= enabled
        && kind == 1
        && reader
        && node
            .props
            .str(PropId::Type)
            .is_some_and(|kind| matches!(kind, "checkbox" | "switch"));
    page.cold.calendar_reader |= enabled
        && kind == 1
        && reader
        && matches!(
            node.props.str(PropId::Type),
            Some("date" | "time" | "datetime-local")
        );
    page.cold.range_reader |=
        enabled && kind == 1 && reader && node.props.str(PropId::Type) == Some("range");
    page.cold.mounted_reader |= text_reader;
    page.cold.reader |= enabled && text_reader;
    let control_press = plan.router.is_some() && kind == 1;
    let records_press = enabled
        && (tag == "button" || control_press)
        && plan
            .node(site)
            .handlers
            .iter()
            .any(|h| plan.handler(h).event == exact_plan::EventKind::Press);
    page.cold.press |= records_press;
    page.cold.control_press |= records_press && control_press;
    let reset = if pressable { RESET } else { "" };
    let default_css = nodes::default_css(node.node_type, node.style.mask.has(StyleId::OverflowY));
    let img_auto = crate::img_dims::auto_css(plan, site.0 as usize, tag);
    let prefix = format!("{reset}{default_css}{img_auto}");
    let excluded = if census.development {
        std::collections::BTreeSet::new()
    } else {
        crate::css_sheet::dynamic_style_ids(plan, site.0 as usize, tag, &census.pointer)
    };
    // A static route has no activation that could remount a row in a different document.
    let share = (census.native && census.css_sheet.enabled)
        || crate::css_sheet::can_share_class(plan, site, census);
    let split_prefix = !census.development
        && share
        && !excluded.is_empty()
        && crate::css_sheet::can_hoist_prefix(plan, site.0 as usize, tag, &census.pointer);
    let label = live
        .then(|| crate::resource::range_rows::plain_label(plan, site, tag))
        .flatten();
    let (body_css, dyn_css) = styles(
        &node,
        label.is_some_and(|l| l.native_display),
        site.0,
        plan,
        census,
        census.literal_window.map(|_| runner),
        if split_prefix { Some(&excluded) } else { None },
    );
    let (css, prefix_split) = if census.development {
        (format!("{prefix}{body_css}"), None)
    } else if split_prefix {
        let static_css = crate::css_sheet::normalize_css(&prefix, &body_css, &excluded);
        if !static_css.is_empty() {
            (String::new(), Some((static_css, dyn_css)))
        } else {
            (dyn_css, None)
        }
    } else {
        (
            crate::css_sheet::normalize_css(&prefix, &body_css, &excluded),
            None,
        )
    };
    page.paired_paint |= node
        .style
        .mask
        .iter()
        .any(|id| styles::paired_value(node.style.get(id)));
    if *live && !page.paired_paint {
        census.mounted_shadows.insert(site.0 as usize);
    }
    if *live && matches!(node.node_type, NodeType::Control | NodeType::TextInput) && kind != 0 {
        page.cold_control = Some(true);
        page.cold.mounted = true;
        page.cold.discrete |= kind == 1;
    }
    let mut attrs = if *live {
        if census.split_regions {
            page.region_site(site);
        }
        format!(" data-k=\"n{}\"", site.0)
    } else {
        String::new()
    } + if pressable { " type=\"button\"" } else { "" };
    if tag == "pattern" {
        for id in node
            .style
            .mask
            .iter()
            .filter(|&id| styles::pattern_length(id))
        {
            let value =
                styles::value(node.style, id, styles::Printer::Length, plan).map_err(needs)?;
            attrs.push_str(&format!(" {}=\"{}\"", styles::css_name(id), escape(&value)));
        }
    }
    if *live && crate::mode::has_pin(plan, site) && crate::mode::folded(plan, site).is_none() {
        let tuple = crate::mode::words(plan, runner.view_tuple_at(node.id)).join(" ");
        attrs.push_str(&format!(" data-exact-mode=\"{}\"", escape(&tuple)));
    }
    nodes::input_attributes(plan, site, tag, |name, value| {
        attrs.push_str(&format!(r#" {name}="{value}""#));
    });
    if census.control_paint.contains_key(&(site.0 as usize)) {
        attrs.push_str(&format!(" data-exact-control=\"{}\"", site.0));
    }
    if let Some(name) = census.pointer.marker(site.0) {
        attrs.push_str(&format!(" {name}=\"{}\"", site.0));
    }
    if plan.facts.authored_tab_keys.contains(&site.0) {
        attrs.push_str(" data-exact-key=\"\"");
    }
    let mask = node.style.mask.union(node.style.written);
    if let Some(m) = census
        .layout_defaults
        .mark(tag, heading.is_some(), pressable, mask)
    {
        attrs.push_str(&format!(" data-exact-layout=\"{m}\""));
    }
    if records_press && control_press && !crate::control::admission::outside(plan) {
        crate::control::admission::writer();
        attrs.push_str(" data-control-press");
    }
    if let Some(slot) = crate::control::gesture_values::slots(plan).get(&(site.0 as usize)) {
        page.cold.gesture_values = true;
        attrs.push_str(&format!(" data-gesture-slot=\"{slot}\""));
    }
    if crate::control::readonly(plan, site.0 as usize, &plan.node(site)) {
        attrs.push_str(" readonly");
    }
    let stepped_range = props::stepped_range(plan, site.0 as usize);
    if stepped_range {
        attrs.push_str(&format!(
            " min=\"{}\"",
            exact_kernel_style::Range::of(node.props).min
        ));
    }
    if *split && namespace == nodes::HTML && crate::resource::navigation_shell(plan, site) {
        let top = node.child_nodes().any(|child| {
            let key = child.props.str(PropId::NavigationKey);
            key.is_some()
                && runner
                    .view_site(child.id)
                    .is_some_and(|site| !outlet.covers(plan, site, key, census.pattern_cover))
        });
        attrs.push_str(if top {
            " data-route-top=\"true\""
        } else {
            " data-route-top=\"false\""
        });
        if !top {
            collect_links = false;
            if node.props.bool(PropId::Inert) != Some(true) {
                interactive = false;
                attrs.push_str(" inert");
            }
        }
    }
    let mut region_link = None;
    let mut img_src_at = None;
    for (id, value) in node.props.iter() {
        let key = format!("property {}:{}", site.0, id.name());
        census.want(key.clone());
        if census.drops(&key) {
            continue;
        }
        let result = (|| -> Result<(), Box<Diagnostic>> {
            match id {
                PropId::Min if stepped_range => {}
                PropId::NativeViewModuleName | PropId::NativeViewProps if native_view.is_some() => {
                }
                PropId::ListRows if cold_mount => {}
                PropId::AccessibilityRole
                    if node.node_type == NodeType::TextInput
                        && value.as_str() == Some("textbox") => {}
                PropId::Text
                    if matches!(
                        node.node_type,
                        NodeType::Text | NodeType::SvgText | NodeType::SvgTSpan
                    ) => {}
                PropId::NavigationKey if namespace == nodes::HTML => {
                    use crate::routes::split;
                    let key = value.as_str();
                    let covered = outlet.covers(plan, site, key, census.pattern_cover);
                    let list = (split_root.as_deref() == key)
                        .then(|| split::width(plan, site.0 as usize))
                        .flatten();
                    let decl_info = key
                        .filter(|_| *split && !plan.route_splits.is_empty())
                        .and_then(|k| split::cold_decl_split_info(plan, runner, k));
                    let decl_list = decl_info.and_then(|(spec, _)| spec);
                    if *split && split::pane(plan, site.0 as usize) {
                        attrs.push_str(if covered {
                            " data-route-top=\"false\""
                        } else {
                            " data-route-top=\"true\""
                        });
                        if let Some((w, min_w)) = decl_list {
                            attrs.push_str(&format!(
                                " data-route-list=\"{w}\" data-route-min=\"{min_w}\""
                            ));
                        } else if let Some(width) = list {
                            attrs.push_str(&format!(" data-route-list=\"{width}\""));
                        }
                        if let Some((_, col)) = decl_info {
                            attrs.push_str(&format!(" data-route-col=\"{col}\""));
                        }
                    }
                    split::append_cold_modal_attrs(plan, site.0 as usize, &node, &mut attrs);
                    if covered {
                        page.covered = true;
                        collect_links = false;
                        if (list.is_none() && decl_list.is_none())
                            || split::cold_modal(plan, &node, runner)
                        {
                            if !*split && list.is_none() {
                                attrs.push_str(" data-route-pane");
                            }
                            if node.props.bool(PropId::Inert) != Some(true) {
                                interactive = false;
                                attrs.push_str(" inert");
                            }
                        }
                    }
                }
                PropId::NavigationKey => {}
                PropId::NavigationSplit
                    if *split
                        && crate::routes::split::width(plan, site.0 as usize).is_some()
                        && !crate::routes::split::stack_root(&node, runner) =>
                {
                    return Err(unsupported(
                        "navigationSplit belongs on the stack's root visit pane",
                    )
                    .range(range.clone())
                    .into());
                }
                PropId::NavigationSplit
                    if *split && crate::routes::split::is_placeholder(plan, site.0 as usize) =>
                {
                    attrs.push_str(" data-route-split-empty=\"\"");
                }
                id if *split && crate::routes::split::owns_property(plan, site.0 as usize, id) => {}
                id if crate::routes::split::browser_default(id, || value.as_str()) => {}
                PropId::SemanticTag => {
                    if value.as_str() == Some("remote-surface") {
                        attrs.push_str(" data-exact-surface=\"remote\"");
                    } else if value.as_str() == Some("widget-surface") {
                        attrs.push_str(" data-exact-surface=\"widget\"");
                    }
                }
                PropId::NavigationBack if value.as_str() == Some("") => {}
                PropId::Href if namespace == nodes::HTML => {
                    if tag != "a" {
                        return Err(unsupported("A link handler needs anchor projection")
                            .range(range.clone())
                            .into());
                    }
                    let raw = value.as_str().unwrap_or("");
                    props::href_url(raw).map_err(|why| {
                        unsupported(format!("Unreachable link {raw}: {why}")).range(range.clone())
                    })?;
                    let href = crate::routes::href(plan, raw).map_err(|why| {
                        unsupported(format!("Unreachable link {raw}: {why}")).range(range.clone())
                    })?;
                    let target = href.split('#').next().unwrap();
                    if href.starts_with('/')
                        && !href.starts_with("//")
                        && (!runner.route_matches(target)
                            || (!*live
                                && !census.native
                                && !routes.iter().any(|(url, _)| url == target)))
                    {
                        return Err(unsupported(format!("Unreachable link {href}"))
                            .range(range.clone())
                            .into());
                    }
                    if census.defer_route_links && census.deferred_route_hrefs.contains(&site) {
                        page.deferred_href = true;
                    } else {
                        attrs.push_str(&format!(" href=\"{}\"", escape(&href)));
                    }
                    if collect_links {
                        region_link = Some(href);
                    }
                }
                PropId::Target if tag == "a" && namespace == nodes::HTML => {
                    let raw = value.as_str().unwrap_or("");
                    let win_mode = props::exact_link_window(raw);
                    let needs_noopener = win_mode.is_some() || raw.eq_ignore_ascii_case("_blank");
                    if let Some(mode) = win_mode {
                        attrs.push_str(&format!(" target=\"_blank\" data-route-window=\"{mode}\""));
                    } else {
                        let attr = props::attribute_at(
                            plan,
                            runner,
                            node,
                            id,
                            value,
                            (tag, namespace),
                            ids,
                        )
                        .map_err(needs)?;
                        attrs.push_str(&attr);
                    }
                    if needs_noopener && node.props.str(PropId::Rel).is_none() {
                        attrs.push_str(" rel=\"noopener\"");
                    }
                }
                PropId::Rel if tag == "a" && namespace == nodes::HTML => {
                    let needs_noopener = node.props.str(PropId::Target).is_some_and(|t| {
                        t.eq_ignore_ascii_case("_blank") || props::exact_link_window(t).is_some()
                    });
                    if needs_noopener {
                        let merged = props::merge_noopener(value.as_str());
                        attrs.push_str(&format!(" rel=\"{}\"", escape(&merged)));
                    } else {
                        let attr = props::attribute_at(
                            plan,
                            runner,
                            node,
                            id,
                            value,
                            (tag, namespace),
                            ids,
                        )
                        .map_err(needs)?;
                        attrs.push_str(&attr);
                    }
                }
                PropId::AccessibilityRole
                    if node.node_type == NodeType::Pressable
                        && value.as_str() == Some(if pressable { "button" } else { "link" }) => {}
                PropId::Type
                    if node.node_type == NodeType::Control
                        && matches!(tag, "progress" | "select") => {}
                PropId::Type if node.node_type == NodeType::Control && tag == "button" => {
                    attrs.push_str(" type=\"button\"")
                }
                PropId::AccessibilityRole
                    if node.node_type == NodeType::Control
                        && value.as_str()
                            == Some(if tag == "progress" {
                                "progressbar"
                            } else {
                                "button"
                            }) => {}
                PropId::AccessibilityRole | PropId::AccessibilityHeadingLevel
                    if heading.is_some() => {}
                PropId::FontShorthand if heading.is_some() => {}
                _ => {
                    let attr =
                        props::attribute_at(plan, runner, node, id, value, (tag, namespace), ids)
                            .map_err(needs)?;
                    if id == PropId::Inert && !attr.is_empty() {
                        collect_links = false;
                    }
                    if tag == "img" && id == PropId::ImageSource {
                        img_src_at = Some(attrs.len());
                    }
                    if tag == "img" && id == PropId::Loading {
                        if let Some(pos) = img_src_at {
                            attrs.insert_str(pos, &attr);
                            img_src_at = Some(pos + attr.len());
                        } else {
                            attrs.push_str(&attr);
                        }
                    } else {
                        attrs.push_str(&attr);
                    }
                }
            }
            Ok(())
        })();
        if let Err(d) = result {
            let binding = runner.plan().node(site).bindings.iter().find(|b| {
                let b = runner.plan().binding(*b);
                b.kind == exact_plan::BindingKind::Prop && b.id == id as u16
            });
            let owner = binding.map_or_else(
                || format!("node:{}", site.0),
                |b| format!("binding:{}", b.0),
            );
            let prefix = format!("Node {} needs ", site.0);
            census.refuse(owner, d.message.strip_prefix(&prefix).unwrap_or(&d.message));
        }
        // Document identity and native anchor roles are supplied by the HTML element.
        for binding in plan.node(site).bindings.iter() {
            let b = plan.binding(binding);
            if b.kind == exact_plan::BindingKind::Prop
                && b.id == id as u16
                && !*live
                && !crate::active::reads_state(plan, b.expr)
            {
                census.record(format!("binding {}", binding.0), "markup");
            }
        }
        census.record(key, "markup");
    }
    let literal_press = census
        .literal_window
        .filter(|_| plan.node(site).handlers.len == 1)
        .map(|tuple| crate::window_mode::bare_script(plan, tuple, &page.root_mode));
    if literal_press.is_some() {
        census.record("handler 0".into(), "script");
    } else if !*live
        && !census.native
        && page.active.node(
            plan,
            site,
            tag == "a",
            node.props.str(PropId::Text) == Some(""),
            crate::active::form(plan),
            census,
        )
    {
        attrs.push_str(&format!(" data-{}=\"{}\"", props::ACTIVE_SITE_WORD, site.0));
    }
    if page.selected_options.remove(&node.id) {
        attrs.push_str(" selected");
    }
    if window.is_some() && node.props.str(PropId::AccessibilityRole).is_none() {
        attrs.push_str(" role=\"list\"");
    }
    let in_dialog = tag == "dialog";
    let hero_visible = interactive && !in_dialog;
    let form = crate::active::events::form(plan, &plan.node(site));
    if form {
        if enabled && !crate::control::admission::outside(plan) {
            crate::control::admission::writer();
            page.cold.submit = true;
            attrs.push_str(" data-submit");
        }
        page.html.push_str(&format!(
            "<form novalidate{}>",
            if *live {
                format!(" data-k=\"f{}\"", site.0)
            } else {
                String::new()
            }
        ));
    }
    if census.development {
        page.elements.insert(path.into(), range);
    }
    page.html.push_str(&format!("<{tag}{attrs}"));
    if let Some((static_css, dyn_css)) = prefix_split {
        page.html
            .push_str(&census.css_sheet.html_prefix_attr(&static_css));
        page.html
            .push_str(&styles::html_css(&dyn_css, styles::HtmlCss::Attribute));
        page.html.push('"');
    } else if !css.is_empty() {
        if share && crate::css_sheet::can_hoist_site(plan, site.0 as usize, tag, &census.pointer) {
            page.html.push_str(&census.css_sheet.html_attr(&css));
        } else {
            let css = styles::html_css(&css, styles::HtmlCss::Attribute);
            page.html.push_str(&format!(" style=\"{css}\""));
        }
    }
    page.html.push('>');
    if let Some(href) = region_link.filter(|_| collect_links) {
        record_region_link(&mut page.region_links, &href);
    }
    if hero_visible {
        props::record_hero_preload(plan, site.0 as usize, tag, &node, &mut page.hero_preloads);
    }
    if world {
        page.html.push_str(&crate::world::cold_canvas_html(
            plan,
            &plan.node(site),
            site.0 as usize,
            *live,
        ));
    }
    if tag == "select" {
        let chosen = runner.select_chosen(node.id).map(|choice| choice.view);
        page.selected_options.extend(chosen);
        page.html.push_str(&format!(
            "<option data-k=\"b{}\" data-control-blank role=\"none\" hidden disabled{}></option>",
            site.0,
            if chosen.is_none() { " selected" } else { "" }
        ));
    }
    if node.node_type == NodeType::Image {
        if let Some(source) = node
            .props
            .str(PropId::ImageSource)
            .filter(|s| s.starts_with("symbol:"))
        {
            page.html
                .push_str(&props::symbol(plan, source).map_err(unsupported)?.1);
        }
    }
    if nodes::is_void(tag) {
        if form {
            page.html.push_str("</form>");
        }
        return Ok(());
    }
    if let Some(window) = window {
        let collection = runner
            .collection(node.id)
            .ok_or_else(|| unsupported("A baked window needs its list snapshot"))?;
        let total = collection.count;
        if total == 0 {
            page.html.push_str(&format!("</{tag}>"));
            return Ok(());
        }
        page.html.push_str(&format!(
            "<div data-k=\"window-rail\" style=\"position:relative;overflow-anchor:none;flex:none;height:{}px\">",
            total as f64 * window.pitch
        ));
        let mut occurrences = BTreeMap::new();
        for row in collection
            .rows
            .iter()
            .take_while(|row| row.index < window.cold_count(total))
        {
            page.window_baked = true;
            let index = row.index;
            let child = runner
                .view_node(row.root)
                .ok_or_else(|| unsupported("A baked row needs its authored root"))?;
            let item = runner
                .view_site_path(child.id)
                .and_then(|(_, path)| {
                    path.into_iter().rev().find_map(|step| match step {
                        SsrInstanceStep::Row { key, .. } => Some(key),
                        SsrInstanceStep::Arm { .. } => None,
                    })
                })
                .ok_or_else(|| unsupported("A baked row needs its item key"))?;
            let mut key = String::new();
            exact_plan::value::untyped_json(&item, &mut key);
            let ordinal = occurrences.entry(key.clone()).or_insert(0);
            page.html.push_str(&format!(
                "<div role=\"listitem\" aria-posinset=\"{}\" aria-setsize=\"{total}\" data-window-item=\"{}:{ordinal}\"",
                index + 1, escape(&key),
            ));
            *ordinal += 1;
            if !window.measured {
                page.html.push_str(&format!(
                    " style=\"position:absolute;inset-inline:0;top:{}px\"",
                    index as f64 * window.pitch,
                ));
            }
            page.html.push('>');
            emit(
                child,
                &format!("{path}/{index}"),
                runner,
                page,
                context,
                collect_links,
                interactive,
            )?;
            page.html.push_str("</div>");
        }
        page.html.push_str(&format!("</div></{tag}>"));
        return Ok(());
    }
    if cold_mount {
        page.html.push_str(&format!("</{tag}>"));
        return Ok(());
    }
    if tag == "textarea" {
        crate::control::textarea_markup(&mut page.html, node.props.str(PropId::Value));
    } else if let Some(markup) = markup {
        let links = collect_links.then_some(&mut page.region_links);
        page.html
            .push_str(&markup.html(live.then_some(site.0 as usize), links));
    } else if matches!(
        node.node_type,
        NodeType::Text | NodeType::SvgText | NodeType::SvgTSpan
    ) {
        page.html
            .push_str(&escape(node.props.str(PropId::Text).unwrap_or("")));
    }
    let saved_preloads = in_dialog.then(|| page.hero_preloads.len());
    for (index, child) in node.child_nodes().enumerate() {
        if label.is_some() {
            page.html
                .push_str(&escape(child.props.str(PropId::Text).unwrap_or("")));
            continue;
        }
        emit(
            child,
            &format!("{path}/{index}"),
            runner,
            page,
            context,
            collect_links,
            interactive,
        )?;
    }
    if let Some(len) = saved_preloads {
        page.hero_preloads.truncate(len);
    }
    page.html.push_str(&format!("</{tag}>"));
    if let Some(script) = literal_press {
        page.inline_press |= enabled && !script.is_empty();
        page.has_inline_script |= !script.is_empty();
        page.html.push_str(&script);
    }
    Ok(())
}

pub(crate) fn unsupported(message: impl Into<String>) -> Diagnostic {
    refusal(
        STATIC,
        message,
        "Remove the named feature, or add its static projection to the element table",
    )
}

/// A pressable is the platform's button without its look (LLP 1172.023.000 §1).
pub(crate) const RESET: &str = "background:none;border:0;padding:0;font:inherit;color:inherit;";

pub(crate) use styles::{node_styles as styles, STYLES};

/// Route-scoped `boot` helper forwarded from `projection::styles`.
pub(crate) fn boot(
    plan: exact_plan::Plan,
    route: &str,
) -> Result<DevStyleSnapshot, Box<Diagnostic>> {
    project_static_snapshot_at(&plan, route, None, &[])
        .map_err(|e| unsupported(format!("Static settlement failed: {e}")).into())
}

pub(crate) use nodes::heading_tag;
