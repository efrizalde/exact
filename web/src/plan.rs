//! A plan with the facts projection reads from all of it. Each expression
//! lowered reads them, so each is computed once per plan, not once per read.

use exact_core_engine::{project_static_snapshot_indexed, DevStyleSnapshot, PlanIndex};
use exact_core_route::Routes;
use exact_plan::{HandlersId, HandlersRow, TimersRow};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap},
    ops::Deref,
    rc::Rc,
    sync::Arc,
};

pub(crate) struct Plan<'p> {
    plan: &'p exact_plan::Plan,
    pub(crate) idref_sources: Option<&'p contract::SourceMap>,
    pub(crate) router_cache: Option<&'p RouterCache>,
    pub(crate) timers: Timers<'p>,
    pub(crate) locations: Option<&'p dyn crate::routes::LocationLookup>,
    pub(crate) facts: Facts,
}

#[derive(Clone, Copy)]
pub(crate) struct Timers<'p> {
    rows: &'p [TimersRow],
    selected: Option<&'p [usize]>,
}

impl<'p> Timers<'p> {
    pub(crate) fn iter(&self) -> impl Iterator<Item = &'p TimersRow> + '_ {
        self.into_iter()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.selected
            .map_or(self.rows.is_empty(), <[usize]>::is_empty)
    }
}

impl std::ops::Index<usize> for Timers<'_> {
    type Output = TimersRow;

    fn index(&self, index: usize) -> &TimersRow {
        &self.rows[self.selected.map_or(index, |ids| ids[index])]
    }
}

pub(crate) enum TimerIter<'p> {
    All(std::slice::Iter<'p, TimersRow>),
    Selected(&'p [TimersRow], std::slice::Iter<'p, usize>),
}

impl<'p> Iterator for TimerIter<'p> {
    type Item = &'p TimersRow;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::All(rows) => rows.next(),
            Self::Selected(rows, ids) => ids.next().map(|&id| &rows[id]),
        }
    }
}

impl<'p> IntoIterator for &Timers<'p> {
    type Item = &'p TimersRow;
    type IntoIter = TimerIter<'p>;

    fn into_iter(self) -> Self::IntoIter {
        match self.selected {
            Some(ids) => TimerIter::Selected(self.rows, ids.iter()),
            None => TimerIter::All(self.rows.iter()),
        }
    }
}

#[derive(Default)]
pub(crate) struct RouterCache {
    key: Option<[u8; 32]>,
    routes: OnceCell<Result<Option<Rc<Routes>>, String>>,
}

impl RouterCache {
    pub(crate) fn for_publication(&mut self, key: [u8; 32]) -> &Self {
        if self.key != Some(key) {
            self.key = Some(key);
            self.routes.take();
        }
        self
    }
}

type Children = (Vec<usize>, Vec<usize>, Vec<usize>, Vec<usize>);
type ChildrenIndex = BTreeMap<(Option<u32>, Option<u32>), Children>;

#[derive(Default)]
pub(crate) struct Facts {
    pub(crate) replies: crate::live_replies::Replies,
    pub(crate) early_input: OnceCell<std::rc::Rc<crate::control::admission::Admission>>,
    pub(crate) drawings: crate::drawing::Drawings,
    pub(crate) worlds: crate::world::Worlds,
    pub(crate) tooltips: crate::tooltip::Policy,
    pub(crate) mounted_refs: bool,
    pub(crate) shortcuts: Option<crate::shortcuts::Policy>,
    pub(crate) modules: crate::modules::Modules,
    pub(crate) app_module: crate::app_data::esm::AppModule,
    pub(crate) motion: crate::motion::Motion,
    pub(crate) media: crate::media::Media,
    pub(crate) development: bool,
    pub(crate) id_declarations: OnceCell<crate::projection::props::idref::Declarations>,
    pub(crate) dialog_copies:
        OnceCell<std::rc::Rc<[crate::projection::props::idref::ComponentCopy]>>,
    pub(crate) part_rules: RefCell<BTreeSet<String>>,
    pub(crate) dialog_row_ids: RefCell<BTreeMap<usize, String>>,
    pub(crate) dialog_row_handlers: RefCell<BTreeSet<u32>>,
    pub(crate) scoped_dialog: Cell<bool>,
    pub(crate) unscoped_dialog: Cell<bool>,
    pub(crate) authored_tab_keys: BTreeSet<u32>,
    pub(crate) action_clock: OnceCell<bool>,
    pub(crate) wall_fields: OnceCell<BTreeSet<String>>,
    pub(crate) viewport_bake: BTreeMap<u32, (exact_plan::Value, bool)>,
    pub(crate) derive_cache: Cell<bool>,
    pub(crate) derive_facts: OnceCell<crate::expr::DeriveFacts>,
    pub(crate) snapshot_index: OnceCell<Rc<PlanIndex>>,
    #[cfg(test)]
    pub(crate) inline_finite_conditions_seed: Cell<bool>,
    pub(crate) shapes: OnceCell<crate::shapes::Shapes>,
    pub(crate) expr_helpers: Cell<crate::expr::Helpers>,
    pub(crate) expr_finite: Cell<bool>,
    pub(crate) list_maximum: Cell<bool>,
    pub(crate) flat_view: Cell<bool>,
    pub(crate) outer_item_reads: RefCell<BTreeSet<(exact_plan::RegionsId, exact_plan::RegionsId)>>,
    pub(crate) route_inputs: BTreeSet<usize>,
    pub(crate) visit_restored_slots: RefCell<Vec<u32>>,
    pub(crate) view_each: Cell<bool>,
    pub(crate) row_labels:
        OnceCell<BTreeMap<exact_plan::NodesId, crate::resource::range_rows::ButtonLabel>>,
    pub(crate) compared_rows: RefCell<BTreeMap<usize, Vec<usize>>>,
    pub(crate) display_rows: RefCell<BTreeSet<usize>>,
    pub(crate) filtered_rows: Cell<bool>,
    pub(crate) range_selection: Cell<bool>,
    pub(crate) fixed_text_range: Cell<bool>,
    // Whether a fixed button range reads state, absent without such ranges.
    pub(crate) fixed_buttons: Cell<Option<bool>>,
    pub(crate) range_prior: Cell<bool>,
    pub(crate) filtered_text: Cell<bool>,
    pub(crate) covered_regions: Cell<bool>,
    pub(crate) member_collection: Cell<bool>,
    pub(crate) member_version: Cell<bool>,
    pub(crate) visit_resource_inputs: Cell<bool>,
    pub(crate) binding_instances: OnceCell<bool>,
    pub(crate) leaf_slots: OnceCell<BTreeSet<u32>>,
    pub(crate) binding_graph: Cell<bool>,
    pub(crate) passive_lists: OnceCell<bool>,
    pub(crate) hatch_bindings: OnceCell<Vec<usize>>,
    pub(crate) derive_functions: RefCell<BTreeMap<u32, String>>,
    children: Rc<OnceCell<ChildrenIndex>>,
    baked_arms: Rc<OnceCell<BTreeMap<exact_plan::RegionsId, usize>>>,
    route_table: Rc<OnceCell<exact_route::Table>>,
    route_index: OnceCell<exact_route::PatternIndex>,
    #[cfg(test)]
    pub(crate) route_index_work: Cell<u64>,
    #[cfg(test)]
    pub(crate) scan_route_patterns: bool,
    #[cfg(test)]
    pub(crate) publication_work: std::rc::Rc<crate::census::PublicationWork>,
    /// Guard membership is invariant across route documents.
    pub(crate) name_guards: std::rc::Rc<OnceCell<crate::regions::NameGuards>>,
    pub(crate) route_handlers: OnceCell<usize>,
    /// A route-name-only guard's selected arm; URL parameters stay live.
    pub(crate) route_arms: Option<std::collections::BTreeMap<u32, usize>>,
    /// A cold document needs URL reads, but has not activated the navigation session.
    pub(crate) cold_region: Option<ColdRegion>,
    pub(crate) route_href: Cell<bool>,
    pub(crate) fragment_href: Cell<bool>,
    pub(crate) route_encode: Cell<bool>,
    pub(crate) embed_non_doc: Cell<bool>,
    pub(crate) href_writes: OnceCell<BTreeMap<u32, Vec<exact_plan::Code>>>,
    /// Slots the page reads or writes, in id order (`resource::slots`).
    pub(crate) slots: OnceCell<Vec<u32>>,
    /// Slots a handler's action writes (`active::writable`).
    pub(crate) writable: OnceCell<BTreeSet<u32>>,
    pub(crate) changing_slots: OnceCell<BTreeSet<u32>>,
    pub(crate) length_stops: OnceCell<crate::bindings::stops::Stops>,
    pub(crate) color_literals: RefCell<BTreeMap<u32, crate::option_color::Literals>>,
    pub(crate) fixed_values: RefCell<BTreeMap<(u32, u32), Option<exact_plan::Value>>>,
    pub(crate) bodies: Cell<crate::active::Bodies>,
    pub(crate) slot_reads: RefCell<BTreeMap<(u32, u32), BTreeSet<u32>>>,
    pub(crate) derive_checks: OnceCell<Vec<crate::derive::BodyChecks>>,
    pub(crate) validation_writes: OnceCell<BTreeSet<u32>>,
    /// Whether any reachable code does arithmetic (`resource::guarded`).
    pub(crate) guarded: OnceCell<bool>,
    pub(crate) effects: Rc<RefCell<HashMap<exact_plan::Code, crate::derive::Effects>>>,
    pub(crate) app_id: Option<String>,
    pub(crate) commands: OnceCell<crate::commands::Selection>,
    pub(crate) controlled: OnceCell<bool>,
    pub(crate) direct_form: OnceCell<bool>,
    mouse_record: OnceCell<bool>,
    pub(crate) derive_transaction: OnceCell<bool>,
    pub(crate) dynamic_setter: Cell<bool>,
    pub(crate) changing_mode: OnceCell<bool>,
    pub(crate) mode_literals: RefCell<BTreeMap<(u32, u32), Option<String>>>,
    pub(crate) mode_tuples: RefCell<BTreeMap<u32, crate::mode::Tuples>>,
    pub(crate) window_pins: OnceCell<bool>,
    pub(crate) list_windows: OnceCell<BTreeMap<usize, crate::list_window::Window>>,
    pub(crate) window_regions: OnceCell<BTreeSet<usize>>,
    pub(crate) outlet_key: OnceCell<Option<exact_plan::Code>>,
    pub(crate) ink_boundaries: OnceCell<Result<Vec<crate::mode::Ink>, String>>,
    pub(crate) live_style_choice: bool,
    pub(crate) live_length: bool,
    pub(crate) dead_length_arms: Rc<OnceCell<BTreeSet<exact_plan::ArmsId>>>,
    pub(crate) height_drag: OnceCell<crate::height_drag::Checked>,
    pub(crate) has_press_haptic: OnceCell<bool>,
    pub(crate) emitted_press_haptic: Cell<bool>,
    pub(crate) transition_css: Cell<bool>,
    pub(crate) local_insets: Cell<u32>,
    pub(crate) container_units: Cell<bool>,
    pub(crate) transactional: OnceCell<bool>,
    pub(crate) keyed_resources: OnceCell<bool>,
    pub(crate) bound_split: OnceCell<bool>,
    pub(crate) joined: OnceCell<bool>,
    pub(crate) has_tabpanel: OnceCell<bool>,
    pub(crate) scroll_retention: OnceCell<bool>,
    pub(crate) indexed: Rc<OnceCell<bool>>,
    pub(crate) url_input: Rc<[OnceCell<Option<crate::url_inputs::Input>>; 2]>,
    viewport_reads: Rc<OnceCell<exact_plan_analysis::viewport_reads::Reads>>,
    pub(crate) route_options: crate::routes::codec::Options,
    pub(crate) url_prelude: OnceCell<String>,
    /// Single-session transactional route-template splitting.
    pub(crate) tx_split: bool,
    /// Unified release single-session optimization predicate.
    pub(crate) release_single_session: bool,
    /// Build-time folded pure computed root derives.
    pub(crate) tx_constant_derives: ConstantDerives,
    /// Build-time decoded local `assets/*` image pixel dimensions.
    pub(crate) asset_dims: std::rc::Rc<BTreeMap<String, (u32, u32)>>,
    /// Build-time content-hashed URLs for collected local `assets/*` files (`LLP 1240.006` D1).
    pub(crate) asset_urls: std::rc::Rc<BTreeMap<String, String>>,
}

/// Content-hashed, reference-counted map of folded constant root derives (`O(1)` clone and key).
#[derive(Clone, Default)]
pub(crate) struct ConstantDerives {
    map: Rc<BTreeMap<u32, String>>,
    hash: [u8; 32],
}

impl ConstantDerives {
    pub(crate) fn new(map: BTreeMap<u32, String>) -> Self {
        use sha2::{Digest, Sha256};
        if map.is_empty() {
            return Self::default();
        }
        let mut h = Sha256::new();
        for (&id, lit) in &map {
            h.update(id.to_le_bytes());
            h.update((lit.len() as u64).to_le_bytes());
            h.update(lit.as_bytes());
        }
        Self {
            map: Rc::new(map),
            hash: h.finalize().into(),
        }
    }

    pub(crate) fn hash(&self) -> [u8; 32] {
        self.hash
    }
}

impl Deref for ConstantDerives {
    type Target = BTreeMap<u32, String>;

    fn deref(&self) -> &Self::Target {
        &self.map
    }
}

impl Facts {
    pub(crate) fn copy_to_selection(&self, target: &mut Self, development: bool) {
        target.development = development;
        target.route_options.clone_from(&self.route_options);
        target.mounted_refs = self.mounted_refs;
        target.replies.clone_from(&self.replies);
        target.embed_non_doc.set(self.embed_non_doc.get());
        target.drawings = self.drawings.clone();
        target.worlds = self.worlds.clone();
        target.modules = self.modules.clone();
        target.app_module = self.app_module.clone();
        target.motion = self.motion.clone();
        target.live_style_choice = self.live_style_choice;
        target.viewport_bake = self.viewport_bake.clone();
        target.route_arms = self.route_arms.clone();
        target.authored_tab_keys = self.authored_tab_keys.clone();
        target.cold_region = self.cold_region.clone();
        target.tx_split = self.tx_split;
        target.release_single_session = self.release_single_session;
        target.tx_constant_derives = self.tx_constant_derives.clone();
        target.asset_dims = self.asset_dims.clone();
        target.asset_urls = self.asset_urls.clone();
    }

    pub(crate) fn local_style_turn(&self) -> bool {
        self.live_style_choice || self.live_length
    }
}

#[derive(Clone)]
pub(crate) struct ColdRegion {
    pub(crate) prelude: String,
    pub(crate) has_url: bool,
    pub(crate) module_url: bool,
    pub(crate) slots: Vec<u32>,
}

impl<'p> Plan<'p> {
    pub(crate) fn new(plan: &'p exact_plan::Plan) -> Self {
        Plan {
            plan,
            idref_sources: None,
            router_cache: None,
            timers: Timers {
                rows: &plan.timers,
                selected: None,
            },
            locations: None,
            facts: Facts::default(),
        }
    }

    /// Index reads depend on the underlying bytecode, even in an isolated ID proof.
    pub(crate) fn unselected(&self) -> Plan<'p> {
        let mut plan = Plan::new(self.plan);
        plan.facts.effects.clone_from(&self.facts.effects);
        plan.facts.indexed.clone_from(&self.facts.indexed);
        plan.facts.url_input.clone_from(&self.facts.url_input);
        plan.facts
            .viewport_reads
            .clone_from(&self.facts.viewport_reads);
        plan
    }

    pub(crate) fn selection(&self) -> Plan<'p> {
        let mut plan = self.unselected();
        plan.facts.replies.clone_from(&self.facts.replies);
        plan.router_cache = self.router_cache;
        plan.timers = self.timers;
        plan.locations = self.locations;
        plan.facts.name_guards.clone_from(&self.facts.name_guards);
        plan.facts.children.clone_from(&self.facts.children);
        plan.facts.baked_arms.clone_from(&self.facts.baked_arms);
        plan.facts.route_options = self.facts.route_options.clone();
        plan.facts.route_table.clone_from(&self.facts.route_table);
        plan.facts
            .dead_length_arms
            .clone_from(&self.facts.dead_length_arms);
        plan.facts.route_inputs.clone_from(&self.facts.route_inputs);
        plan.facts.asset_dims.clone_from(&self.facts.asset_dims);
        plan.facts.asset_urls.clone_from(&self.facts.asset_urls);
        plan.facts.app_module.clone_from(&self.facts.app_module);
        #[cfg(test)]
        plan.facts
            .publication_work
            .clone_from(&self.facts.publication_work);
        plan
    }

    pub(crate) fn for_projection<'a>(source: &Plan<'a>, booted: &'a exact_plan::Plan) -> Plan<'a> {
        let mut out = Plan::new(booted);
        out.facts.replies.clone_from(&source.facts.replies);
        out.facts.asset_dims.clone_from(&source.facts.asset_dims);
        out.facts.asset_urls.clone_from(&source.facts.asset_urls);
        out.facts.app_module.clone_from(&source.facts.app_module);
        out.facts.children.clone_from(&source.facts.children);
        out.facts.baked_arms.clone_from(&source.facts.baked_arms);
        out.facts.route_options = source.facts.route_options.clone();
        out.facts.route_table.clone_from(&source.facts.route_table);
        out.facts
            .dead_length_arms
            .clone_from(&source.facts.dead_length_arms);
        out.facts.tx_split = source.facts.tx_split;
        out.facts.release_single_session = source.facts.release_single_session;
        out.facts
            .tx_constant_derives
            .clone_from(&source.facts.tx_constant_derives);
        out.locations = source.locations;
        out
    }

    pub(crate) fn select_timers<'a>(&'a self, ids: &'a [usize]) -> Plan<'a> {
        let mut plan = self.selection();
        plan.timers.selected = Some(ids);
        plan
    }

    pub(crate) fn takes_mouse_record(&self) -> bool {
        *self
            .facts
            .mouse_record
            .get_or_init(|| self.plan.takes_mouse_record())
    }

    pub(crate) fn handler(&self, id: HandlersId) -> std::borrow::Cow<'_, HandlersRow> {
        let index = id.0 as usize;
        let row = &self.handlers[index];
        if self.facts.route_inputs.contains(&index) {
            std::borrow::Cow::Owned(HandlersRow {
                event: exact_plan::EventKind::Press,
                ..row.clone()
            })
        } else {
            std::borrow::Cow::Borrowed(row)
        }
    }

    fn cached_routes(&self, cache: &RouterCache) -> Result<Option<Rc<Routes>>, String> {
        cache
            .routes
            .get_or_init(|| {
                if self.router.is_none() {
                    return Ok(None);
                }
                #[cfg(all(test, debug_assertions))]
                if let Some(work) = &self.facts.publication_work.routing {
                    use std::sync::atomic::Ordering::Relaxed;
                    work.metadata.fetch_add(1, Relaxed);
                    work.table_checks.fetch_add(1, Relaxed);
                }
                Routes::with_index(self.plan, true).map(|r| Some(Rc::new(r)))
            })
            .clone()
    }

    pub(crate) fn viewport_reads(&self) -> &exact_plan_analysis::viewport_reads::Reads {
        self.facts
            .viewport_reads
            .get_or_init(|| exact_plan_analysis::viewport_reads::Reads::of(self))
    }

    pub(crate) fn evaluation_router(&self) -> Result<Option<Rc<Routes>>, String> {
        #[cfg(test)]
        if self.facts.publication_work.rebuild_evaluation_router {
            return self.cached_routes(&RouterCache::default());
        }
        match self.router_cache {
            Some(cache) => self.cached_routes(cache),
            None => self
                .router
                .is_some()
                .then(|| Routes::new(self.plan).map(Rc::new))
                .transpose(),
        }
    }

    pub(crate) fn boot(&self, url: &str) -> Result<DevStyleSnapshot, Box<exact_diag::Diagnostic>> {
        let fresh = RouterCache::default();
        let cache = self.router_cache.unwrap_or(&fresh);
        let index = &self.facts.snapshot_index;
        #[cfg(test)]
        let fresh_index = OnceCell::new();
        #[cfg(test)]
        let (cache, index) = if self.facts.publication_work.rebuild_router {
            (&fresh, &fresh_index)
        } else {
            (cache, index)
        };
        let unsupported = |error| {
            Box::new(crate::projection::unsupported(format!(
                "Static settlement failed: {error}"
            )))
        };
        let routes = self.cached_routes(cache).map_err(unsupported)?;
        #[cfg(all(test, debug_assertions))]
        if let Some(work) = &self.facts.publication_work.routing {
            work.launch_visits
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let index = index.get_or_init(|| {
            #[cfg(test)]
            {
                let rows = &self.facts.publication_work.copied_route_rows;
                rows.set(rows.get() + self.routes.len());
            }
            Rc::new(PlanIndex::new(Arc::new(self.plan.clone())))
        });
        project_static_snapshot_indexed(index, url, routes, &[]).map_err(unsupported)
    }

    pub(crate) fn route_table(&self) -> &exact_route::Table {
        self.facts
            .route_table
            .get_or_init(|| exact_core_route::route_table(self.plan))
    }

    fn count_route_node(&self) {
        #[cfg(test)]
        self.facts
            .route_index_work
            .set(self.facts.route_index_work.get() + 1);
    }

    pub(crate) fn route_index(&self) -> &exact_route::PatternIndex {
        self.facts
            .route_index
            .get_or_init(|| self.route_table().pattern_index(|| self.count_route_node()))
    }

    pub(crate) fn route_pattern(&self, url: &str) -> Option<usize> {
        #[cfg(test)]
        if self.facts.scan_route_patterns {
            return self.scan_route_patterns(url);
        }
        self.route_index().lookup(url, || self.count_route_node())
    }

    #[cfg(test)]
    fn scan_route_patterns(&self, url: &str) -> Option<usize> {
        let url = exact_route::canonical(url);
        let path = url.split('?').next().unwrap();
        if path != "/" && path.ends_with('/') {
            return None;
        }
        let segments = |path: &str| {
            if path == "/" {
                0
            } else {
                path[1..].split('/').count()
            }
        };
        self.routes.iter().position(|row| {
            self.count_route_node();
            if row.notfound {
                return false;
            }
            let pattern = exact_route::canonical(self.str(row.pattern));
            segments(&pattern) == segments(path)
                && pattern[1..]
                    .split('/')
                    .zip(path[1..].split('/'))
                    .all(|(part, input)| {
                        if part.starts_with(':') {
                            !input.is_empty()
                        } else {
                            part == input
                        }
                    })
        })
    }

    pub(crate) fn baked_arms(&self) -> &BTreeMap<exact_plan::RegionsId, usize> {
        self.facts.baked_arms.get_or_init(|| {
            self.regions
                .iter()
                .enumerate()
                .filter(|(_, region)| region.kind == exact_plan::RegionKind::When)
                .filter_map(|(id, region)| {
                    crate::baked_arms::browser_branch(self, region.subject)
                        .map(|branch| (exact_plan::RegionsId(id as u32), branch))
                })
                .collect()
        })
    }

    /// The arm a settled route selection takes in a region: its recorded arm, or the false
    /// arm of an indexed route-name guard that a sparse selection leaves out. Baked app-data
    /// arms stay separate, so a selection never changes which sites the plan reaches.
    pub(crate) fn route_arm(&self, region: u32) -> Option<usize> {
        let arms = self.facts.route_arms.as_ref()?;
        arms.get(&region)
            .copied()
            .or_else(|| crate::regions::unmatched_name_guard(self, region).then_some(1))
    }

    pub(crate) fn baked_arm(&self, arm: exact_plan::ArmsId) -> bool {
        let region = self.arm(arm).region;
        self.baked_arms()
            .get(&region)
            .is_none_or(|&index| self.region(region).arms.iter().nth(index) == Some(arm))
    }

    pub(crate) fn baked_site(&self, node: &exact_plan::NodesRow) -> bool {
        self.baked_path(node.parent, node.arm)
    }

    pub(crate) fn baked_path(
        &self,
        mut parent: Option<exact_plan::NodesId>,
        mut arm: Option<exact_plan::ArmsId>,
    ) -> bool {
        if self.baked_arms().is_empty() {
            return true;
        }
        loop {
            if let Some(id) = parent {
                let node = self.node(id);
                (parent, arm) = (node.parent, node.arm);
            } else if let Some(id) = arm {
                if !self.baked_arm(id) {
                    return false;
                }
                let region = self.region(self.arm(id).region);
                (parent, arm) = (region.parent, region.arm);
            } else {
                return true;
            }
        }
    }

    pub(crate) fn view_nodes(&self) -> impl Iterator<Item = (usize, exact_plan::NodesRow)> + '_ {
        self.nodes
            .iter()
            .enumerate()
            .filter(move |(_, node)| self.baked_site(node))
    }

    pub(crate) fn view_bindings(&self) -> impl Iterator<Item = exact_plan::BindingsRow> + '_ {
        self.view_nodes()
            .flat_map(move |(_, node)| node.bindings.iter().map(move |id| self.binding(id)))
    }

    pub(crate) fn view_handlers(
        &self,
    ) -> impl Iterator<Item = std::borrow::Cow<'_, HandlersRow>> + '_ {
        self.view_nodes()
            .flat_map(move |(_, node)| node.handlers.iter().map(move |id| self.handler(id)))
    }
    pub(crate) fn children_all(
        &self,
        parent: Option<exact_plan::NodesId>,
        arm: Option<exact_plan::ArmsId>,
    ) -> (&[usize], &[usize], &[usize], &[usize]) {
        if arm.is_some_and(|id| !self.baked_arm(id)) {
            return (&[], &[], &[], &[]);
        }
        self.facts
            .children
            .get_or_init(|| {
                let mut index = ChildrenIndex::new();
                for (i, n) in self.nodes.iter().enumerate() {
                    index
                        .entry((n.parent.map(|p| p.0), n.arm.map(|a| a.0)))
                        .or_default()
                        .0
                        .push(i);
                }
                for (i, r) in self.regions.iter().enumerate() {
                    if self.is_component_region(exact_plan::RegionsId(i as u32)) {
                        continue;
                    }
                    index
                        .entry((r.parent.map(|p| p.0), r.arm.map(|a| a.0)))
                        .or_default()
                        .1
                        .push(i);
                }
                for (i, u) in self.component_uses.iter().enumerate() {
                    index
                        .entry((u.parent.map(|p| p.0), u.arm.map(|a| a.0)))
                        .or_default()
                        .2
                        .push(i);
                }
                for (i, sl) in self.component_slots.iter().enumerate() {
                    index
                        .entry((sl.parent.map(|p| p.0), sl.arm.map(|a| a.0)))
                        .or_default()
                        .3
                        .push(i);
                }
                index
            })
            .get(&(parent.map(|p| p.0), arm.map(|a| a.0)))
            .map_or(
                (&[][..], &[][..], &[][..], &[][..]),
                |(nodes, regions, uses, slots)| {
                    (
                        nodes.as_slice(),
                        regions.as_slice(),
                        uses.as_slice(),
                        slots.as_slice(),
                    )
                },
            )
    }
    pub(crate) fn children(
        &self,
        parent: Option<exact_plan::NodesId>,
        arm: Option<exact_plan::ArmsId>,
    ) -> (&[usize], &[usize]) {
        let (nodes, regions, _, _) = self.children_all(parent, arm);
        (nodes, regions)
    }
    pub(crate) fn uses_at(
        &self,
        parent: Option<exact_plan::NodesId>,
        arm: Option<exact_plan::ArmsId>,
    ) -> impl Iterator<Item = (usize, &exact_plan::ComponentUsesRow)> {
        self.children_all(parent, arm)
            .2
            .iter()
            .map(|i| (*i, &self.component_uses[*i]))
    }
    pub(crate) fn slots_at(
        &self,
        parent: Option<exact_plan::NodesId>,
        arm: Option<exact_plan::ArmsId>,
    ) -> impl Iterator<Item = (usize, &exact_plan::ComponentSlotsRow)> {
        self.children_all(parent, arm)
            .3
            .iter()
            .map(|i| (*i, &self.component_slots[*i]))
    }
    pub(crate) fn nodes_at(
        &self,
        parent: Option<exact_plan::NodesId>,
        arm: Option<exact_plan::ArmsId>,
    ) -> impl Iterator<Item = (usize, exact_plan::NodesRow)> + '_ {
        self.children(parent, arm)
            .0
            .iter()
            .map(|i| (*i, self.node(exact_plan::NodesId(*i as u32))))
    }
    pub(crate) fn regions_at(
        &self,
        parent: Option<exact_plan::NodesId>,
        arm: Option<exact_plan::ArmsId>,
    ) -> impl Iterator<Item = (usize, &exact_plan::RegionsRow)> {
        self.children(parent, arm)
            .1
            .iter()
            .map(|i| (*i, &self.regions[*i]))
    }
}

impl Deref for Plan<'_> {
    type Target = exact_plan::Plan;
    fn deref(&self) -> &exact_plan::Plan {
        self.plan
    }
}
