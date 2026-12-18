use crate::plan::Plan;
use crate::{
    active,
    diagnostic::{refusal, STATIC},
};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(all(test, debug_assertions))]
#[derive(Default)]
pub(crate) struct RouterWork {
    pub(crate) metadata: std::sync::atomic::AtomicUsize,
    pub(crate) table_checks: std::sync::atomic::AtomicUsize,
    pub(crate) launch_visits: std::sync::atomic::AtomicUsize,
}

#[cfg(all(test, debug_assertions))]
impl RouterWork {
    pub(crate) fn counts(&self) -> (usize, usize, usize) {
        use std::sync::atomic::Ordering::Relaxed;
        (
            self.metadata.load(Relaxed),
            self.table_checks.load(Relaxed),
            self.launch_visits.load(Relaxed),
        )
    }
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct PublicationWork {
    pub(crate) location_checks: std::cell::Cell<usize>,
    pub(crate) rebuild_location_table: bool,
    pub(crate) location_validation_visits: std::cell::Cell<usize>,
    pub(crate) location_lookup_visits: std::cell::Cell<usize>,
    pub(crate) scan_name_guards: bool,
    pub(crate) scan_route_siblings: bool,
    pub(crate) share_by_shells: bool,
    pub(crate) restrict_kept_documents: bool,
    pub(crate) count_publication_handlers: bool,
    pub(crate) route_candidates: std::cell::Cell<usize>,
    pub(crate) inline_timer_tables: bool,
    pub(crate) name_guard_evaluations: std::cell::Cell<usize>,
    pub(crate) name_guard_selections: std::cell::Cell<usize>,
    pub(crate) rebuild_router: bool,
    pub(crate) rebuild_evaluation_router: bool,
    #[cfg(debug_assertions)]
    pub(crate) routing: Option<std::sync::Arc<RouterWork>>,
    pub(crate) copied_route_rows: std::cell::Cell<usize>,
    pub(crate) timer_guard_reads: std::cell::RefCell<std::collections::BTreeMap<String, usize>>,
    pub(crate) activation_bytes: std::cell::Cell<usize>,
    pub(crate) url_bytes: std::cell::Cell<usize>,
    pub(crate) url_writes: std::cell::Cell<usize>,
    pub(crate) max_single_write_bytes: std::cell::Cell<usize>,
    /// Seed: the data split excludes apps with resources or mutations again.
    pub(crate) exclude_data_regions: bool,
    /// Seed: a data split import map omits a module's integrity.
    pub(crate) omit_data_integrity: bool,
    /// Seed: a data split route module evaluates text.
    pub(crate) evaluate_in_data_module: bool,
    /// Seed: each data split route module carries the shared library again.
    pub(crate) duplicate_data_runtime: bool,
    /// Seed: the data split leaves every route's view in the shared library.
    pub(crate) keep_data_views: bool,
    /// Seed: the data split counts documents, not authored routes, as what it shares.
    pub(crate) count_data_documents: bool,
    /// Seed: disable ActivationCache to verify byte-identical cached vs uncached parity.
    pub(crate) disable_activation_cache: bool,
    /// Seed: the data split admits a read whose request reads only local state.
    pub(crate) admit_local_reads: bool,
    /// Seed: a view's comparison of any value with a route's name selects that route.
    pub(crate) any_route_test: bool,
    /// Seed: the data split moves only the first arm a route selects.
    pub(crate) one_data_arm: bool,
    /// Seed: the `notfound` route the compiler wrote counts as an authored route.
    pub(crate) count_written_notfound: bool,
    /// Seed: a stack view's route test reads its entry only from the `each` it stands in.
    pub(crate) item_frame_zero: bool,
}

#[cfg(test)]
impl PublicationWork {
    pub(crate) fn record_timer_guard(&self, entry: &str) {
        *self
            .timer_guard_reads
            .borrow_mut()
            .entry(entry.into())
            .or_default() += 1;
    }

    pub(crate) fn record_url_write(&self, source: &str) {
        let bytes = source.len();
        self.url_bytes.set(self.url_bytes.get() + bytes);
        self.url_writes.set(self.url_writes.get() + 1);
        self.max_single_write_bytes
            .set(self.max_single_write_bytes.get().max(bytes));
    }
}

type CommandSite = (exact_plan::ActionsId, usize);

#[derive(Default)]
pub(crate) struct Census {
    /// Optional session-owned compiler context (for overlays & Layer 1 incremental cache, `LLP 1243.003`).
    pub(crate) compile_session: Option<contract::CompileSession>,
    pub(crate) additional_refusals: Vec<exact_diag::Diagnostic>,
    pub(crate) agent_manifest: bool,
    pub(crate) drawings: crate::drawing::Drawings,
    pub(crate) worlds: crate::world::Worlds,
    pub(crate) tooltips: crate::tooltip::Policy,
    pub(crate) shortcuts: Option<crate::shortcuts::Policy>,
    pub(crate) modules: crate::modules::Modules,
    pub(crate) motion: crate::motion::Motion,
    pub(crate) media: crate::media::Media,
    pub(crate) length_stops: crate::bindings::stops::Stops,
    pub(crate) authored_tab_keys: BTreeSet<u32>,
    pub control_paint: BTreeMap<usize, String>,
    pub layout_defaults: crate::projection::styles::LayoutDefaults,
    pub editable_button_layout: bool,
    pub input: bool,
    pub(crate) shared_buttons: BTreeSet<usize>,
    pub(crate) view_functions: crate::shapes::ViewFunctions,
    pub(crate) emitted_component_defs: BTreeSet<u32>,
    pub(crate) member_tables: Option<String>,
    pub(crate) literal_regions: bool,
    pub(crate) region_view_code: String,
    pub(crate) row_markup: Option<std::rc::Rc<crate::markup::row::Bake>>,
    pub(crate) row_tables: BTreeSet<u32>,
    pub events_multiple: bool,
    pub(crate) list_windows: crate::list_window::Selection,
    pub(crate) activation_cache:
        Option<std::rc::Rc<std::cell::RefCell<crate::activation_cache::ActivationCache>>>,
    pub regions: Option<serde_json::Value>,
    pub split_regions: bool,
    pub(crate) tx_split: bool,
    /// Every document's activation runs as a route module its inline boot opens
    /// (LLP 1191 D2.3, the data split).
    pub(crate) data_regions: bool,
    /// Each conditional the view emitted that selects a route by name, as its test's text and
    /// the arm it calls, with the route: what alone the data split moves a view by.
    pub(crate) route_selectors: BTreeMap<(String, String), String>,
    pub(crate) shared_region_url: bool,
    pub(crate) region_template: bool,
    #[cfg(test)]
    pub(crate) publication_work: std::rc::Rc<PublicationWork>,
    #[cfg(test)]
    pub(crate) scan_route_patterns: bool,
    pub(crate) defer_route_links: bool,
    pub(crate) deferred_route_hrefs: BTreeSet<exact_plan::NodesId>,
    pub route_launch: bool,
    pub defer_cover: bool,
    pub pattern_cover: bool,
    pub development: bool,
    pub(crate) session_selection: bool,
    pub(crate) visit_excluded: crate::visit_writes::Excluded,
    pub emitted_live: bool,
    pub live_style: bool,
    pub refusals: BTreeMap<(String, String, Option<CommandSite>), exact_diag::Diagnostic>,
    pub native: bool,
    pub fragment_mode: Option<String>,
    pub title: String,
    pub app_id: Option<String>,
    pub(crate) mounted_refs: bool,
    pub(crate) settings: Option<crate::web_persist::Settings>,
    /// The manifest's `auth.web`, with its issuer, for a page with web sign-in (`auth.rs`).
    pub(crate) web_auth: Option<contract::WebAuth>,
    pub webpage_origin: Option<String>,
    pub scheme_cookie: Option<crate::commands::SchemeCookie>,
    pub sites: Vec<serde_json::Value>,
    pub selections: crate::provenance::Selections,
    pub styles: BTreeMap<usize, String>,
    pub root_height: bool,
    pub local_insets: u32,
    pub paired_paint: bool,
    pub(crate) unreachable_destructive: BTreeSet<exact_plan::NodesId>,
    pub mounted_shadows: BTreeSet<usize>,
    pub literal_window: Option<u32>,
    pub(crate) pointer: crate::viewport_pointer::Sheet,
    pub(crate) css_sheet: crate::css_sheet::Sheet,
    pub(crate) css_sheet_used: Option<BTreeSet<usize>>,
    pub mode_css: BTreeMap<(String, usize), String>,
    pub ink_order: &'static str,
    pub mode_children: bool,
    pub fragment: Option<String>,
    pub embed: Option<crate::route_embed::EmbedBuild>,
    pub edit_mode_css: BTreeMap<String, String>,
    pub edit_sheets: BTreeMap<String, String>,
    pub paired_documents: BTreeSet<String>,
    pub edit_scheme: &'static str,
    pub edit_only: bool,
    pub keep_omitted_style_reader: bool,
    pub edit_environment: String,
    pub shadow_edit: Option<ShadowEdit>,
    pub paint: Option<crate::paint_edit::Preparation>,
    pub edit_scripts: Option<crate::tokens::EditScripts>,
    pub asset_cache: Option<std::sync::Arc<crate::assets::Cache>>,
    #[cfg(test)]
    pub asset_work: (usize, usize),
    /// Some documents of this publication are static and others live, so an item may be markup in one and script in another.
    pub mixed: bool,
    expected: BTreeSet<String>,
    pub emitted_handlers: usize,
    pub emitted: BTreeMap<String, BTreeSet<&'static str>>,
    /// The handler records of the document being projected; `emitted` holds every document's.
    pub document_handlers: BTreeMap<String, BTreeSet<&'static str>>,
    #[cfg(test)]
    pub omit: Option<String>,
    #[cfg(test)]
    pub first_expression_refusal: bool,
    #[cfg(test)]
    pub omitted_records: usize,
    #[cfg(test)]
    pub seed_release_omissions: bool,
    #[cfg(test)]
    pub route_cases: Vec<(String, String)>,
}
#[derive(Default)]
pub(crate) struct ShadowEdit {
    pub used: bool,
    pub alternatives: BTreeMap<u32, String>,
}

impl Census {
    pub(crate) fn read_settings(
        &mut self,
        manifest: &serde_json::Value,
        plan: &Plan,
    ) -> Result<(), Box<exact_diag::Diagnostic>> {
        use crate::{diagnostic::INPUT, shortcuts, tooltip, web_persist};
        self.mounted_refs = manifest["web_mounted_references"] == true;
        self.settings = web_persist::Settings::read(manifest, plan).map_err(|why| {
            refusal(
                INPUT,
                why,
                "Declare root persisted states in web_settings.slots in app.json",
            )
        })?;
        self.tooltips = tooltip::Policy::from_manifest(manifest)?;
        self.shortcuts = shortcuts::read(manifest, plan).map_err(|why| {
            refusal(
                INPUT,
                why,
                "Declare web_shortcuts with optional in_editors and repeat chord lists",
            )
        })?;
        Ok(())
    }

    pub(crate) fn has_omitted_styles(&self) -> bool {
        self.sites
            .iter()
            .any(|site| site["origins"].get("omitted").is_some())
    }

    pub(crate) fn uses_omitted_style_reader(&self) -> bool {
        self.keep_omitted_style_reader || self.has_omitted_styles()
    }

    pub fn design() -> Self {
        Self {
            edit_only: true,
            shadow_edit: Some(ShadowEdit::default()),
            edit_scripts: Some(Default::default()),
            ..Self::default()
        }
    }
    pub fn refuse(&mut self, site: impl Into<String>, message: impl Into<String>) {
        self.refuse_at(site.into(), message.into(), None);
    }
    fn refuse_at(&mut self, site: String, message: String, command: Option<CommandSite>) {
        self.refusals
            .entry((site.clone(), message.clone(), command))
            .or_insert_with(|| {
                refusal(
                    STATIC,
                    message,
                    "Remove the named requirement or add its web lowering",
                )
                .actual(site)
            });
    }
    pub(crate) fn refuse_unmapped_node(
        &mut self,
        ancestor: Option<exact_plan::NodesId>,
        mut diagnostic: exact_diag::Diagnostic,
    ) {
        let owner = ancestor.map_or_else(
            || "node".into(),
            |site| {
                let owner = format!("node:{}", site.0);
                diagnostic.actual = Some(owner.clone());
                owner
            },
        );
        self.refusals
            .entry((owner, diagnostic.message.clone(), None))
            .or_insert(diagnostic);
    }
    pub fn take<T>(
        &mut self,
        site: impl Into<String>,
        result: Result<T, String>,
        placeholder: T,
    ) -> T {
        match result {
            Ok(value) => value,
            Err(why) => {
                self.refuse(site, why);
                placeholder
            }
        }
    }
    pub(crate) fn expression(
        &mut self,
        plan: &Plan,
        code: exact_plan::Code,
        scope: &crate::expr::Scope,
        site: &str,
    ) -> String {
        self.check_expression(plan, code, scope, site, None)
    }

    pub(crate) fn action_expression(
        &mut self,
        plan: &Plan,
        action: exact_plan::ActionsId,
        scope: &crate::expr::Scope,
        site: &str,
    ) -> String {
        self.check_expression(plan, plan.action(action).body, scope, site, Some(action))
    }

    fn check_expression(
        &mut self,
        plan: &Plan,
        code: exact_plan::Code,
        scope: &crate::expr::Scope,
        site: &str,
        action: Option<exact_plan::ActionsId>,
    ) -> String {
        let (value, errors) = crate::expr::collect_with_sites(plan, code, scope);
        #[cfg(test)]
        let errors = if self.first_expression_refusal {
            errors.into_iter().take(1).collect()
        } else {
            errors
        };
        for error in errors {
            self.refuse_at(site.into(), error.message, action.zip(error.command_pc));
        }
        value
    }

    pub fn diagnostics(
        &self,
        plan: &Plan,
        map: &contract::SourceMap,
        app: &std::path::Path,
    ) -> Vec<exact_diag::Diagnostic> {
        let mut binding_nodes = None;
        self.refusals
            .iter()
            .map(|((site, _, command), d)| {
                let mut d = d.clone();
                let (kind, id) = site.split_once(':').unwrap_or((site, ""));
                let id = id.split(':').next().and_then(|id| id.parse::<usize>().ok());
                let node = id.and_then(|id| match kind {
                    "node" => Some(id),
                    "binding" => {
                        let owners = binding_nodes.get_or_insert_with(|| {
                            let mut owners = vec![None; plan.bindings.len()];
                            for (index, node) in plan.nodes.iter().enumerate() {
                                for binding in node.bindings.iter() {
                                    owners[binding.0 as usize].get_or_insert(index);
                                }
                            }
                            owners
                        });
                        owners.get(id).copied().flatten()
                    }
                    "handler" => plan
                        .nodes
                        .iter()
                        .position(|n| n.handlers.iter().any(|h| h.0 as usize == id)),
                    _ => None,
                });
                d.range = d.range.or_else(|| {
                    command.and_then(|(action, pc)| crate::provenance::command(map, action, pc, app))
                });
                if kind == "binding" {
                    if let Some(bid) = id.filter(|&i| i < plan.bindings.len()) {
                        let b = plan.binding(exact_plan::BindingsId(bid as u32));
                        let (kind, fallback) = match b.kind {
                            exact_plan::BindingKind::Style => (
                                "style",
                                exact_kernel_style::StyleId::from_bit(u32::from(b.id))
                                    .map(|s| s.name().replace('_', "-")),
                            ),
                            exact_plan::BindingKind::Prop => (
                                "prop",
                                exact_kernel_style::PropId::from_wire(b.id).map(|p| p.name().to_owned()),
                            ),
                        };
                        let authored = node.and_then(|node| crate::provenance::binding(map, node, &b, app));
                        let name = if let Some((name, range)) = authored {
                            d.range.get_or_insert(range);
                            Some(name)
                        } else {
                            fallback.as_deref()
                        };
                        if let Some(name) = name {
                            d.actual = Some(format!("{kind} `{name}` ({site})"));
                        }
                        if b.kind == exact_plan::BindingKind::Style
                            && d.message
                                .contains("replace the unbounded result with literal arms")
                            && active::walk(plan, vec![b.expr]).iter().any(|i| i.op == exact_plan::Opcode::LoadResource)
                        {
                            d.fixes.push(exact_diag::Fix::command(
                                "Move style values out of `app.ts`/resources into a Contract `derive` with literal arms or theme tokens",
                                exact_diag::Applicability::None,
                                ["exact", "--static-web", "build", "APP", "--out", "DIRECTORY"],
                            ));
                        }
                    }
                }
                d.range = d
                    .range
                    .or_else(|| node.and_then(|n| crate::provenance::range(map, n, app).ok()))
                    .or_else(|| {
                        id.and_then(|i| match kind {
                            "mutation" => plan.mutations[i].then.and_then(|id| {
                                crate::provenance::declared(
                                    map,
                                    plan.str(plan.action(id).name),
                                    app,
                                )
                                .ok()
                                .flatten()
                            }),
                            "slot" => {
                                crate::provenance::declared(map, plan.str(plan.slots[i].name), app)
                                    .ok()
                                    .flatten()
                            }
                            _ => None,
                        })
                    });
                d
            })
            .collect()
    }
    pub(crate) fn shared_press(&mut self, site: usize, press: &str) -> String {
        self.shared_buttons.insert(site);
        self.view_functions.constant(press, None)
    }
    pub fn one_handler(count: u32) -> Result<(), String> {
        if count > 1 {
            Err("one handler per node is required".into())
        } else {
            Ok(())
        }
    }
    pub fn handler_count(&self, plan: &Plan, count: usize) -> Result<(), String> {
        let recorded = self
            .document_handlers
            .values()
            .filter(|classes| !classes.contains("build"))
            .count();
        #[cfg(test)]
        let recorded = match self.publication_work.count_publication_handlers {
            true => (self.emitted.iter())
                .filter(|(k, classes)| k.starts_with("handler ") && !classes.contains("build"))
                .count(),
            false => recorded,
        };
        let planned = if plan.facts.route_arms.is_some() || !plan.baked_arms().is_empty() {
            crate::regions::handler_count(plan)
        } else {
            plan.handlers.len()
        };
        let dead = if crate::bindings::dead_length_arms(plan).is_empty() {
            0
        } else {
            plan.nodes
                .iter()
                .filter(|n| {
                    crate::bindings::dead_length_site(plan, n)
                        && crate::regions::included(plan, n.parent, n.arm)
                })
                .flat_map(|n| n.handlers.iter())
                .filter(|id| {
                    plan.facts.cold_region.is_none()
                        || plan.handler(*id).event != exact_plan::EventKind::Navigate
                })
                .count()
        };
        let planned = planned - dead;
        if count == recorded && count == planned {
            Ok(())
        } else {
            Err(format!(
                "Handler census: {count} emitted, {recorded} recorded, {planned} planned"
            ))
        }
    }

    pub fn want(&mut self, key: String) {
        self.expected.insert(key);
    }
    pub fn record(&mut self, key: String, class: &'static str) {
        if key.starts_with("handler ") {
            let classes = self.document_handlers.entry(key.clone()).or_default();
            classes.insert(class);
        }
        self.emitted.entry(key).or_default().insert(class);
    }
    pub fn drops(&self, _key: &str) -> bool {
        #[cfg(test)]
        return self.omit.as_deref() == Some(_key);
        #[cfg(not(test))]
        false
    }
    pub fn plan(&mut self, plan: &Plan) {
        self.visit_excluded.take();
        for node in plan.nodes.iter() {
            let dead = !plan.baked_site(&node) || crate::bindings::dead_length_site(plan, &node);
            for key in node
                .handlers
                .iter()
                .map(|id| format!("handler {}", id.0))
                .chain(node.bindings.iter().map(|id| format!("binding {}", id.0)))
            {
                if dead && !self.drops(&key) {
                    self.record(key.clone(), "build");
                }
                self.want(key);
            }
        }
        for (id, _) in plan.resources.iter().enumerate() {
            self.want(format!("resource {id}"));
        }
    }
    pub fn finish(&mut self, plan: &Plan, live: bool) -> Result<(), Box<exact_diag::Diagnostic>> {
        for node in plan.nodes.iter() {
            for id in node.bindings.iter() {
                let key = format!("binding {}", id.0);
                if (!live || self.mixed)
                    && !self.emitted.contains_key(&key)
                    && !active::depends(plan, plan.binding(id).expr)
                {
                    self.record(key, "build");
                }
            }
        }
        let failures: Vec<_> = self
            .expected
            .iter()
            .filter(|key| {
                self.emitted.get(*key).is_none_or(|c| {
                    c.len() != 1 && !(self.mixed && c.iter().eq(["markup", "script"].iter()))
                })
            })
            .cloned()
            .collect();
        if failures.is_empty() {
            return Ok(());
        }
        Err(refusal(
            STATIC,
            format!("Unaccounted plan items: {}", failures.join(", ")),
            "Emit or settle every named item, or refuse its unsupported feature before publication",
        )
        .into())
    }
}

#[cfg(test)]
impl Census {
    pub(crate) fn observe_routes(&self, plan: &mut Plan) {
        plan.facts.scan_route_patterns = self.scan_route_patterns;
        plan.facts.publication_work = self.publication_work.clone();
    }
}
