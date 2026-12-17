//! Format-6 Contract sessions at the engine boundary.
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
pub(crate) mod no_std_prelude {
    pub use alloc::{
        borrow::ToOwned,
        boxed::Box,
        format,
        string::{String, ToString},
        vec,
        vec::Vec,
    };
}
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use no_std_prelude::*;

#[cfg(not(exact_core_no_std))]
pub mod app;
#[cfg(not(exact_core_no_std))]
pub use app::{ExactApp, NavSnapshot, WindowWaker, NAV_SNAPSHOT_SCHEMA};
mod border;
pub use border::inset_rgba;
mod carried;
#[cfg(not(exact_core_no_std))]
mod clock_arm;
mod covered;
mod data;
pub use data::{Capability, DataPath};

/// The source declared by the live owner of a one-shot HTTP capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpOwner<'a> {
    Resource(&'a str),
    Mutation(&'a str),
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<true, EDITS, ROUTES, SELECT>
{
    fn live_http(&self, cap: &Capability) -> Option<HttpOwner<'_>> {
        self.check_reply_admitted(cap).ok()?;
        let session = self.session.as_ref()?;
        if !session.is_http(cap.record) {
            return None;
        }
        let target = session.work_target(cap.record)?;
        let mutation = matches!(target, exact_core_plan::WorkTarget::Mutation { .. });
        let (name, _) = session.work_source(target);
        Some(if mutation {
            HttpOwner::Mutation(name)
        } else {
            HttpOwner::Resource(name)
        })
    }
}
#[cfg(all(
    feature = "development",
    not(exact_core_no_std),
    not(exact_core_product)
))]
mod canonical;
#[cfg(all(
    feature = "development",
    not(exact_core_no_std),
    not(exact_core_product)
))]
pub use canonical::{CanonicalCore, CanonicalCoreOptions};
#[cfg(all(feature = "ssr", not(exact_core_no_std), not(exact_core_product)))]
pub mod style_snapshot;
#[cfg(all(feature = "ssr", not(exact_core_no_std), not(exact_core_product)))]
pub use style_snapshot::{
    project_static_snapshot, project_static_snapshot_at, project_static_snapshot_indexed,
    DevStyleSnapshot, PlanIndex, SsrCollection, SsrCollectionRow, SsrEvalOutcome, SsrInstanceStep,
    SsrNode, SsrViewId,
};
#[cfg(all(
    feature = "development",
    not(exact_core_no_std),
    not(exact_core_product)
))]
mod development;
#[cfg(all(exact_native, not(exact_core_no_std)))]
mod dialogs;
#[cfg(not(exact_core_no_std))]
pub use clock_arm::PostedInputs;
#[cfg(all(
    feature = "development",
    not(exact_core_no_std),
    not(exact_core_product)
))]
pub use development::{Compiled, Declaration, Detail, Exclusion, Place, SelectionMount};
#[cfg(not(exact_core_no_std))]
pub use exact_core_plan::{
    app_sources, back_guards_required, deferred_evaluation_order, derive_evaluation_order,
    dialog_commands_required, has_app_sources, never_wakes, resource_evaluation_order, ActionHook,
};
pub use exact_engine_api::DEFAULT_VIEWPORT;
#[cfg(all(exact_canvas_draw, feature = "canvas-draw", not(exact_core_no_std)))]
mod draw_records;
#[cfg(all(exact_canvas_draw, feature = "canvas-draw", not(exact_core_no_std)))]
mod draw_resources;
#[cfg(all(exact_canvas_draw, feature = "canvas-draw", not(exact_core_no_std)))]
mod drawing;
#[cfg(all(exact_canvas_draw, feature = "canvas-draw", not(exact_core_no_std)))]
pub use drawing::{
    requires_draws, CanvasBinding, CoreDrawing, DrawingCapability, DrawingPresentation,
};
#[cfg(feature = "ibex-carrier")]
pub mod ibex_carrier;
#[cfg(not(exact_core_no_std))]
mod image_sizes;
#[cfg(not(exact_core_no_std))]
pub use image_sizes::{ImageNodeRow, VectorNodeRow};
#[cfg(all(not(exact_core_no_std), feature = "typed-drag"))]
pub mod drag;
#[cfg(any(exact_native, all(feature = "form-controls", not(exact_core_no_std))))]
pub mod forms;
#[cfg(not(exact_core_no_std))]
mod host_commands;
mod input;
mod journal;
#[cfg(not(exact_core_no_std))]
mod lifecycle;
#[cfg(not(exact_core_no_std))]
pub use lifecycle::{CoreLifecycle, Lifecycle, LifecycleDialogs, LifecyclePublisher};
#[cfg(exact_native)]
mod native;
#[cfg(not(exact_core_no_std))]
mod origin_hooks;
mod publication;
mod publish;
#[cfg(not(exact_native))]
mod publisher;
mod refusal;
#[cfg(any(exact_native, not(exact_core_no_std)))]
mod reorder;
#[cfg(any(exact_native, not(exact_core_no_std)))]
mod transfer;
#[cfg(all(feature = "development", not(exact_core_no_std)))]
pub use carried::Offered;
#[cfg(not(exact_core_no_std))]
pub use reorder::ReorderPart;
#[cfg_attr(exact_core_no_std, path = "stacking_absent.rs")]
mod stacking;
mod state;
#[cfg(exact_native)]
mod tab_bar;
mod viewport;
#[cfg(any(exact_wakelock, feature = "development"))]
mod wake;
pub use refusal::ActionRefusal;
use state::*;
pub use viewport::KeyboardPolicy;
use viewport::{after, layout_refusal, release_room, sample};
mod routing;
pub use routing::checked as session_routes;
#[cfg(not(exact_core_no_std))]
mod sites;
#[cfg(not(exact_core_no_std))]
mod submit;
#[cfg(all(exact_native, not(exact_core_no_std)))]
pub use submit::ExternalHrefOutcome;
#[cfg(not(exact_core_no_std))]
mod terminal_companion;
#[cfg(not(exact_core_no_std))]
pub mod terminal_height;
#[cfg(not(exact_core_no_std))]
pub mod terminal_menus;
#[cfg(not(exact_core_no_std))]
mod terminal_reload;
#[cfg(not(exact_core_no_std))]
pub use exact_core_plan::CarryReport;
#[cfg(not(exact_core_no_std))]
pub use terminal_companion::{
    DesktopCommand, FieldPreferences, ParagraphFacts, SnapFacts, TerminalCompanion,
    TerminalNodeMeta, TerminalSurfaceSample,
};

use alloc::collections::VecDeque;
use exact_core::layout_seam::{Constraints, LayoutRefusalKey, LayoutRetirement, SessionInputs};
use exact_core::style_ir::BodyFont;
use exact_core::{CoreFault, CoreVerdict, RefusalCause};
use exact_core_plan::{Admitted, IntoPlan, Links, Session};
use exact_engine_api::*;
use exact_location::Reason;
use exact_plan::Plan;
#[cfg(exact_native)]
use exact_scene::Producer;
use exact_scene::{Kind, Target};

const QUEUE_BOUND: usize = 16;

/// The revision builder. A native product holds platform composition text in the tables it
/// publishes, so it compares whole projections; every other builds each revision from the
/// rows its turn changed.
#[cfg(exact_native)]
type Scene = Producer;
#[cfg(not(exact_native))]
type Scene = publisher::Publisher;

/// Whether a product's plan, by its links, can create, remove or move nodes after boot or
/// change its route: the engine's `EDITS` selection.
pub const fn edits(links: &Links) -> bool {
    links.regions.is_some() || links.routes.is_some()
}

/// Whether a product's plan, by its links, declares a router: the engine's `ROUTES`
/// selection. A plan with a region and no router can move nodes but never changes its route.
pub const fn routes(links: &Links) -> bool {
    links.routes.is_some()
}

/// The core's scene, layout and demand work counters.
pub type Counters = (
    exact_core::scene_delta::CoreCounters,
    exact_core::layout_seam::LayoutCounters,
    exact_core::demand::DemandCounters,
);

struct QueuedInput {
    arrival_ms: Option<f64>,
    event: Event,
    #[cfg(exact_native)]
    secure: bool,
    #[cfg(not(exact_core_no_std))]
    captured: bool,
    #[cfg(not(exact_core_no_std))]
    wake: Option<(ArmedDeadline, f64)>,
    #[cfg(not(exact_core_no_std))]
    arrival: Option<Arrival>,
    #[cfg(not(exact_core_no_std))]
    order: clock_arm::PostedOrder,
}

/// `DATA` is the product's source selection, fixed at compile time: a product without
/// sources instantiates no source, fetch or reply code through any entry. `EDITS` is
/// whether the plan can create, remove or move a node after boot or change its route (it
/// has a region or a router, [`edits`]): a product without links no structural revision
/// builder and no index of keyed rows, and publishes rows updated in place alone from the
/// delta. `ROUTES` is whether the plan declares a router ([`routes`]): a product without
/// links no route code, whatever regions it has.
pub struct CoreEngine<
    const DATA: bool = true,
    const EDITS: bool = true,
    const ROUTES: bool = true,
    const SELECT: u32 = { u32::MAX },
> {
    /// The compiler publication. After a design edit, string IDs held by the
    /// running session must be resolved in that session's own plan.
    plan: exact_core_plan::PlanRef,
    links: Links,
    /// The plan as construction admitted it under `links`, which open boots.
    admitted: Admitted<DATA, SELECT>,
    session: Option<Session<DATA, SELECT>>,
    #[cfg(all(not(exact_core_no_std), feature = "typed-drag"))]
    drag_owner: Option<drag::Owner>,
    /// The release queue of a session a launch booted and the routes table refused.
    closed: Option<LayoutRetirement>,
    /// True once `retire_step` has begun closing this engine.
    retired: bool,
    url: String,
    queue: VecDeque<QueuedInput>,
    #[cfg(exact_back_fence_active)]
    back_fences: (u64, Vec<(u64, Option<u64>)>, Verdict),
    #[cfg(not(exact_core_no_std))]
    receiver: submit::Receiver,
    reply_epoch: Option<reply_authority::ReplyEpoch>,
    window: WindowState,
    host: HostConfig,
    log: TurnLog,
    timing: ClockState,
    view: PublicationState<SELECT>,
    kept: Option<Box<KeptStore>>,
    /// The mounted wake holders and the result committed with them (LLP 1172.008.001).
    #[cfg(any(exact_wakelock, feature = "development"))]
    wake: wake::Holders,
    #[cfg(not(exact_core_no_std))]
    calls: CallMetrics,
    #[cfg(all(feature = "app-modules", not(exact_core_no_std)))]
    module_samples: std::collections::BTreeMap<usize, (u64, u64)>,
    #[cfg(not(exact_core_no_std))]
    inspect: InspectionState,
    #[cfg(test)]
    tests: TestState,
}

pub use data::SurfaceMessage;
#[cfg(not(exact_core_no_std))]
pub use state::{HostCommand, RevealPosition, ShareRequest};

/// Opt-in virtualized list row-pair matcher callback (`LLP 1251.000`, P9).
/// Installed only by Apple list constructors so `CoreEngine` never statically references
/// `exact_scene::row_pairs::collect_from_revision` or looks up rows in non-list builds.
#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy)]
pub struct RowPairConfig {
    pub collect: fn(
        &exact_scene::Tables,
        Option<&exact_core::scene_names::PublishedRows>,
        &exact_core::scene_names::NodeNumbers,
        &[u32],
        &exact_scene::Revision,
    ) -> Vec<exact_scene::Replace>,
}

/// Default Apple list row-pair collector (`LLP 1251.000`).
/// Kept out of `CoreEngine` publication paths and referenced only through `RowPairConfig`
/// from Apple list entry points so `-dead_strip` eliminates both the matcher and row
/// lookups from `apps/hello` and `apps/notes` (`P9`).
#[cfg(not(target_os = "android"))]
pub fn collect_core_row_pairs(
    held: &exact_scene::Tables,
    held_rows: Option<&exact_core::scene_names::PublishedRows>,
    held_numbers: &exact_core::scene_names::NodeNumbers,
    list_parents: &[u32],
    rev: &exact_scene::Revision,
) -> Vec<exact_scene::Replace> {
    let Some(rows) = held_rows else {
        return exact_scene::row_pairs::collect_from_revision(held, rev, list_parents, None);
    };
    exact_scene::row_pairs::collect_indexed(held, rev, list_parents, &|number| {
        rows.index(held_numbers.id(number)?)
    })
}

#[cfg(not(target_os = "android"))]
impl RowPairConfig {
    pub const DEFAULT: Self = Self {
        collect: collect_core_row_pairs,
    };
}

#[cfg(not(target_os = "android"))]
impl core::fmt::Debug for RowPairConfig {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("RowPairConfig(..)")
    }
}

/// What a host supplies at construction: its viewport, the styled text measurement the
/// platform engine also receives, and the kernel text-style column its platform shows.
pub struct HostInputs {
    pub viewport: Viewport,
    pub platform: Box<dyn exact_scene::text::StyledPlatform>,
    pub column: exact_core_plan::StyleColumn,
}

impl CoreEngine {
    /// A delivered plan gets its evaluator and launch roots from the dynamic reader.
    #[cfg(all(not(exact_core_no_std), not(exact_core_product)))]
    pub fn new(plan: impl IntoPlan, id: u64, host: HostInputs) -> Result<Self, String> {
        Self::new_with_mask(plan, id, host, !0)
    }

    /// Like [`CoreEngine::new`], masking dynamic link property flags (e.g. stripping
    /// `exact_core_plan::IMAGES` when a host builds without image encoding).
    #[cfg(all(not(exact_core_no_std), not(exact_core_product)))]
    pub fn new_with_mask(
        plan: impl IntoPlan,
        id: u64,
        host: HostInputs,
        allow_mask: u32,
    ) -> Result<Self, String> {
        use exact_core_plan::{tabs, TABS};
        let plan = plan.into_plan();
        let links = exact_core_link::dynamic(host.column);
        // Whether it declares a tab is its routes' to say, once.
        let property_mask = (links.property_mask & allow_mask) & !TABS | tabs(&plan);
        let links = Links {
            property_mask,
            ..links
        };
        Self::selected(plan, id, host, links)
    }

    /// A built plan uses the evaluator and launch roots generated for it.
    pub fn selected(
        plan: impl IntoPlan,
        id: u64,
        host: HostInputs,
        links: Links,
    ) -> Result<Self, String> {
        Self::product(plan, id, host, links)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    // A native reveal owns both the list window seek and the post-apply scroll.
    const HOST_REVEALS: bool = cfg!(all(
        any(exact_host_appkit, target_os = "ios"),
        not(exact_core_no_std)
    )) && SELECT & exact_core_plan::HOST_COMMANDS != 0;

    /// Take the release queue of the open layout session when the product closes,
    /// after that of a launch the routes table refused.
    pub fn take_layout_retirement(&mut self) -> Option<LayoutRetirement> {
        let open = self
            .session
            .as_mut()
            .and_then(Session::take_layout_retirement);
        after(self.closed.take(), open)
    }

    /// A product built with its generated links; `DATA` is whether they select sources.
    pub fn product(
        plan: impl IntoPlan,
        id: u64,
        host: HostInputs,
        links: Links,
    ) -> Result<Self, String> {
        Self::product_with(plan.into_plan(), id, host, links, Admitted::new)
    }

    fn product_with(
        shared: exact_core_plan::PlanRef,
        id: u64,
        host: HostInputs,
        mut links: Links,
        admit: impl FnOnce(exact_core_plan::PlanRef, Links) -> Result<Admitted<DATA, SELECT>, String>,
    ) -> Result<Self, String> {
        // Explicit product metrics can differ from the host's typography.
        links.style_column.get_or_insert(host.column);
        let column = exact_core_plan::vocab::column_index(host.column);
        // A product without a router (`ROUTES` false) links no location check either.
        links.routes = links.routes.filter(|_| ROUTES).map(routing::checked);
        let sample = sample(host.viewport)
            .map_err(LayoutRefusalKey::key)?
            .ok_or("use a representable viewport and body font")?;
        Self::build_shell(
            admit(shared, links)?,
            id,
            |used| {
                let points = (DATA && used.contains_key("resource.exactViewport"))
                    .then_some([host.viewport.width, host.viewport.height]);
                WindowState::new(sample.0, sample.1, points)
            },
            HostConfig::new(viewport::measure_points(host.platform), column),
        )
    }

    pub(crate) fn build_shell(
        admitted: Admitted<DATA, SELECT>,
        id: u64,
        make_window: impl FnOnce(&alloc::collections::BTreeMap<String, usize>) -> WindowState,
        host: HostConfig,
    ) -> Result<Self, String> {
        let (shared, links) = admitted.selection();
        let plan = &*shared;
        let used = admitted.used();
        // The location table refuses a routes table it cannot open, as the current engine's
        // constructor does; a product without a router links neither.
        if links.routes.is_some() && plan.router.is_some() {
            exact_core_route::canonical_url(plan, None).map_err(|e| e.to_string())?;
        }
        // Each construction has its own document generation, so no receipt, observation or
        // wrapped input another construction issued is admitted here.
        let mut epoch = reply_authority::ReplyEpoch::default();
        let generation = epoch.construction(id).stamp.scene_generation()?;
        let scene = Scene::new(id, generation)?;
        // Only a plan that can create, remove or move a node, or change its route, leaves
        // several deltas of nodes behind the shown snapshot: only its product links the fold.
        #[cfg(not(exact_native))]
        let scene = match EDITS || ROUTES {
            true => scene.fold_behind(),
            false => scene,
        };
        let choices = SELECT & links.property_mask;
        if ROUTES && choices & exact_core_plan::TABS == 0 && exact_core_plan::tabs(plan) != 0 {
            return Err("routes.tab: regenerate the product links with its tabs".into());
        }
        let window = make_window(used);
        let reply_epoch = (DATA && exact_core_plan::uses_data(plan, used)).then_some(epoch.clone());
        let sites = publication::Sites::new(shared.clone(), used, links)?;
        Ok(Self {
            plan: shared.clone(),
            links,
            admitted,
            session: None,
            #[cfg(all(not(exact_core_no_std), feature = "typed-drag"))]
            drag_owner: None,
            closed: None,
            retired: false,
            url: String::new(),
            queue: VecDeque::new(),
            #[cfg(exact_back_fence_active)]
            back_fences: (0, Vec::new(), Verdict::Idle),
            #[cfg(not(exact_core_no_std))]
            receiver: submit::Receiver::new(epoch),
            reply_epoch,
            window,
            host,
            log: TurnLog::default(),
            timing: ClockState::default(),
            view: PublicationState::new(scene, generation, sites),
            kept: None,
            #[cfg(any(exact_wakelock, feature = "development"))]
            wake: wake::Holders::of(plan),
            #[cfg(not(exact_core_no_std))]
            calls: CallMetrics::default(),
            #[cfg(all(feature = "app-modules", not(exact_core_no_std)))]
            module_samples: Default::default(),
            #[cfg(not(exact_core_no_std))]
            inspect: InspectionState::default(),
            #[cfg(test)]
            tests: TestState::default(),
        })
    }

    /// Boot under `styles`, admitted with them as a product built with them is.
    #[cfg(test)]
    fn restyle(&mut self, styles: &'static exact_core_plan::StyleUnit) {
        self.links.styles = Some(styles);
        self.admitted = Admitted::new(self.plan.clone(), self.links).expect("the plan is admitted");
    }

    fn enqueue(&mut self, event: Event, _secure: bool, _captured: bool) -> Verdict {
        #[cfg(not(exact_core_no_std))]
        {
            self.push_input(
                event,
                _secure,
                _captured,
                None,
                clock_arm::PostedOrder::Arrival,
            )
        }
        #[cfg(exact_core_no_std)]
        {
            if self.queue.len() == QUEUE_BOUND {
                return Verdict::QueueFull;
            }
            #[cfg(exact_native)]
            let secure = _secure || self.secure(&event);
            let arrival_ms = if DATA
                && self.links.data.is_some_and(|links| links.has_schedule())
                && !matches!(event, Event::Clock { .. })
            {
                self.timing.clock.as_mut().map(|sample| sample())
            } else {
                None
            };
            self.queue.push_back(QueuedInput {
                arrival_ms,
                event,
                #[cfg(exact_native)]
                secure,
            });
            Verdict::Queued
        }
    }

    /// A widget can publish its natural size only for its accepted mount.
    /// Hosts must also check their instance token before forwarding a callback.
    #[cfg(exact_native)]
    pub fn set_native_intrinsic(
        &mut self,
        target: exact_scene::Target,
        size: (f32, f32),
    ) -> Verdict {
        if self.view.status.in_flight()
            || self
                .receiver
                .refused
                .binary_search(&target.revision)
                .is_ok()
        {
            return Verdict::Dropped;
        }
        let Some(id) = self.displayed(target, |scene, t| {
            t.revision != 0
                && t.revision == scene.header.revision
                && scene.item(t.node).is_some_and(|item| {
                    item.node.kind == exact_scene::Kind::NativeView as u32
                        && item.node.generation == t.generation
                })
        }) else {
            return Verdict::Dropped;
        };
        if !(size.0.is_finite() && size.1.is_finite() && size.0 > 0. && size.1 > 0.) {
            return Verdict::AppRefused;
        }
        let Some(session) = &mut self.session else {
            return Verdict::Ended;
        };
        if session.set_intrinsic_size(id, Some(size)).is_err() {
            return Verdict::AppRefused;
        }
        self.view.status.changed(false);
        Verdict::Accepted
    }

    /// Set the display grid before opening this session. Sibling scenes inherit it.
    pub fn set_border_grid(&mut self, grid: exact_core::style_ir::BorderGrid) {
        self.host.border_grid = Some(grid);
    }

    /// Install a host preference store before the first open. A store is
    /// scoped to this engine, never shared implicitly between applications.
    #[cfg(not(exact_core_no_std))]
    pub fn set_root_settings(
        &mut self,
        store: alloc::sync::Arc<dyn exact_core_plan::RootSettings>,
    ) {
        self.admitted.set_root_settings(store);
    }

    /// Opt-in native button caption sizing policy (`LLP 1258.003` D1).
    pub fn set_native_button_sizing(&mut self, enabled: bool) {
        self.host.native_button_sizing = enabled;
        if let Some(session) = self.session.as_mut() {
            session.set_native_button_sizing(enabled);
        }
    }

    /// Configure whether initial `open()` boots via `Router::launch_rooted` (secondary
    /// windows without parent or sibling tab history, `LLP 1212.003` D1).
    pub fn set_rooted(&mut self, rooted: bool) {
        self.window.rooted = rooted;
    }

    /// Boot a secondary window rooted solely at `url` via `Router::launch_rooted`
    /// (`LLP 1212.003` D1).
    pub fn open_rooted(&mut self, url: &str) -> Result<String, Refusal> {
        self.window.rooted = true;
        self.open(url)
    }

    /// Enable dynamic `Entry.backGuarded` computation on route entries (LLP 1212 D3).
    pub fn select_back_guards(&mut self) -> Result<(), String> {
        self.view.sites.back_guards = true;
        Ok(())
    }

    /// Preserve portable symbol roles and `app.forma` `icon|...` tokens in `ImageSource.kind = 2`
    /// for path-drawing hosts instead of collapsing to Apple SF Symbol names (`LLP 1224.000` D2).
    pub fn set_portable_symbols(&mut self, enabled: bool) {
        #[cfg(exact_canvas_images)]
        {
            self.view.sites.portable_symbols = enabled;
        }
        #[cfg(not(exact_canvas_images))]
        {
            let _ = enabled;
        }
    }

    /// Open a session scoped to a signed-in account partition (`LLP 1172.009` step 3),
    /// hydrating from `kept` only if it decodes as an `EXKP` v2 image owned by `account_key`
    /// and recording subsequent live answers under `account_key`.
    /// Passing an empty `account_key` fails closed to an unscoped `open`.
    pub fn open_kept_for_account(
        &mut self,
        url: &str,
        account_key: &str,
        kept: &[u8],
    ) -> Result<String, Refusal> {
        if self.session.is_some() {
            return Err(Refusal {
                reason: Reason::Table,
                detail: "session is already open".into(),
                fix: "call open",
            });
        }
        if !DATA || account_key.is_empty() || !exact_core_plan::kept::has_kept_declared(&self.plan)
        {
            return self.open_with_seed(url, None);
        }
        let decoded = (!kept.is_empty())
            .then(|| {
                exact_core_plan::kept::KeptImage::decode_for_account(
                    &self.plan,
                    kept,
                    Some(account_key),
                )
            })
            .flatten();
        let (canonical, image) = match decoded {
            Some(img) => match self.open_with_seed(url, Some(&img)) {
                Ok(canonical) => (canonical, img),
                Err(_) => (
                    self.open_with_seed(url, None)?,
                    exact_core_plan::kept::KeptImage::for_account(account_key.to_owned()),
                ),
            },
            None => (
                self.open_with_seed(url, None)?,
                exact_core_plan::kept::KeptImage::for_account(account_key.to_owned()),
            ),
        };
        self.kept = Some(Box::new(KeptStore {
            image,
            dirty: false,
            conditional: alloc::collections::BTreeMap::new(),
        }));
        Ok(canonical)
    }

    /// The refusal of the last resize, by the solver's name and with its fix, if it was
    /// refused so: as `open` refuses the same layout at boot.
    pub fn resize_refusal(&self) -> Option<Refusal> {
        self.log.resize_refusal()
    }

    /// The diagnostic key for a recorded action or layout refusal.
    pub fn refusal(&self, turn: u64) -> Option<&'static str> {
        self.log.refusal::<SELECT>(turn)
    }

    /// The mounted handler and its original refusal, for a host to display.
    pub fn action_refusal(&self, turn: u64) -> Option<&ActionRefusal> {
        self.log.action_refusal(turn)
    }

    /// The index the next recorded turn takes.
    fn recorded(&self) -> u64 {
        self.log.next_index()
    }

    fn record(&mut self, cause: Cause, verdict: Verdict, writes: Vec<Write>) {
        self.record_with_arrival(cause, verdict, writes, None);
    }

    /// Sample Unix milliseconds and minutes east of UTC at the first elapsed
    /// reading. The same sample can supply the device's time zone and locale.
    #[cfg(any(exact_wall_clock, feature = "development"))]
    pub fn set_wall_clock(&mut self, sample: WallClock) {
        if DATA && self.admitted.used().contains_key("resource.exactTime") {
            self.timing.wall_clock = Some(sample);
        }
    }

    fn open_with_seed(
        &mut self,
        url: &str,
        kept_seed: Option<&exact_core_plan::kept::KeptImage>,
    ) -> Result<String, Refusal> {
        // Boot refuses a router the product does not link (`ROUTES` false), so such a
        // product opens no route and links no route code.
        let routed = ROUTES && self.plan.router.is_some();
        let canonical = match (routed, url) {
            (true, _) => exact_core_route::canonical_url(&self.plan, Some(url))?,
            (false, "/") => url.into(),
            _ => {
                return Err(Refusal {
                    reason: Reason::UnknownRoute,
                    detail: url.into(),
                    fix: "open / for a plan without routes",
                })
            }
        };
        if self.session.is_some() {
            if routed {
                let mut writes = Vec::new();
                let root = self.view.sites.roots.first().copied();
                let handler = root.and_then(|id| {
                    let s = self.session.as_ref()?;
                    let reader = s.reader();
                    reader.ancestor(id, |i| {
                        s.handler(i, exact_plan::EventKind::Navigate).is_some()
                    })
                });
                let verdict = if let Some(id) = handler {
                    self.deliver_action(
                        id,
                        exact_plan::EventKind::Navigate,
                        Some(exact_plan::Value::str(canonical.as_str())),
                        &mut writes,
                    )
                } else {
                    self.go(&canonical, &mut writes)
                };
                let turn = self.recorded();
                self.record(Cause::Open(canonical), verdict, writes);
                if verdict != Verdict::Accepted {
                    let refused = self.refusal(turn).and_then(LayoutRefusalKey::named);
                    return Err(refused.map_or_else(
                        || Refusal {
                            reason: Reason::Table,
                            detail: format!("{verdict:?}"),
                            fix: verdict.fix(),
                        },
                        layout_refusal,
                    ));
                }
            }
            return Ok(self.url.clone());
        }
        let inputs = self
            .host
            .session_inputs(self.view.scene.session(), &self.window);
        let launch_rooted =
            (ROUTES && self.window.rooted).then_some(exact_core_plan::LAUNCH_ROOTED);
        let split_geom = self.window.split_geometry();
        #[cfg(not(exact_core_no_std))]
        let boot_now = self
            .timing
            .arm
            .before_open
            .as_mut()
            .map_or(self.timing.boot_clock, |clock| {
                clock_arm::clamp_clock(clock(), self.timing.boot_clock)
            });
        #[cfg(exact_core_no_std)]
        let boot_now = self.timing.boot_clock;
        #[cfg(any(exact_wall_clock, feature = "development"))]
        if let Some(sample) = self.timing.wall_clock {
            let facts = self.host.facts.get_or_insert_with(Default::default);
            let (epoch, offset) = sample(facts).map_err(|detail| Refusal {
                reason: Reason::Missing,
                detail: detail.into(),
                fix: "check the device date and time zone and reopen",
            })?;
            facts.epoch_at_zero = epoch - boot_now;
            facts.utc_offset = offset;
        }
        let opened = self.admitted.boot_with_kept(
            inputs,
            self.window.viewport,
            &canonical,
            boot_now,
            launch_rooted,
            split_geom,
            self.host.facts.as_deref().cloned(),
            kept_seed,
        );
        let mut session = opened.map_err(|detail| {
            let cause = Cause::Open(canonical.clone());
            self.record(cause, Verdict::CommitRefused, Vec::new());
            match LayoutRefusalKey::named(&detail) {
                Some(key) => layout_refusal(key),
                None => Refusal {
                    reason: Reason::Table,
                    detail,
                    fix: "repair the plan or launch URL, or regenerate its evaluator links",
                },
            }
        })?;
        // A launch the table spells is installed; one it refuses is refused before the
        // session is, so a host is never told a URL the table did not give.
        let Some((canonical, entries)) = routing::projection::<DATA, ROUTES, SELECT>(
            &self.plan,
            &session,
            self.window.split_geometry(),
        ) else {
            // The refused session's layout is the closing host's to release in steps.
            self.closed = after(self.closed.take(), session.take_layout_retirement());
            self.record(
                Cause::Open(canonical.clone()),
                Verdict::CommitRefused,
                Vec::new(),
            );
            return Err(Refusal {
                reason: Reason::Table,
                detail: format!("{canonical} launches at a location the table refuses"),
                fix: "open a URL the routes table spells",
            });
        };
        let writes = journal::initial_writes(&self.plan, &session);
        // A product without a router holds no entry, so it has none to replace.
        self.view.entries = entries;
        if ROUTES {
            self.view.covered.clear();
            #[cfg(exact_native)]
            self.view.covered_headers.clear();
        }
        #[cfg(any(exact_wakelock, feature = "development"))]
        self.wake.open();
        self.session = Some(session);
        #[cfg(all(not(exact_core_no_std), feature = "typed-drag"))]
        {
            self.drag_owner = Some(drag::Owner::default());
        }
        #[cfg(not(exact_core_no_std))]
        {
            self.host.image_intrinsics.clear();
            self.calls.reset();
            #[cfg(all(feature = "development", not(exact_core_product)))]
            if let Some(dev) = &mut self.inspect.dev {
                dev.focused_field = None;
                dev.tracks_context = false;
                dev.open_menu = None;
            }
            #[cfg(feature = "app-modules")]
            self.module_samples.clear();
        }
        #[cfg(all(exact_native, not(exact_core_no_std)))]
        self.sync_dialog_open();
        #[cfg(not(exact_core_no_std))]
        self.install_before_open_clock();
        self.url = canonical.clone();
        self.sync_window_target();
        self.view.status.changed(false);
        self.record(Cause::Open(canonical.clone()), Verdict::Accepted, writes);
        Ok(canonical)
    }

    fn record_with_arrival(
        &mut self,
        cause: Cause,
        verdict: Verdict,
        writes: Vec<Write>,
        arrival: Option<Arrival>,
    ) {
        let effects = self.work_events();
        let index = self.recorded();
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        let write_count = writes.len();
        journal::record_with_arrival(
            &mut self.log.turns,
            index,
            &self.url,
            cause,
            verdict,
            writes,
            effects,
            arrival,
        );
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        self.record_dev_detail(index, None, None, write_count);
        #[cfg(not(exact_core_no_std))]
        if matches!(verdict, Verdict::Accepted | Verdict::CommitRefused) {
            self.timing.arm.commit_arrival(arrival);
            self.retire_clock_arm();
        }
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> Engine
    for CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    type Capability = Capability;

    fn info(capability: &Capability) -> CapabilityInfo {
        capability.info()
    }

    fn post(&mut self, event: Event) -> Verdict {
        self.sync_auth_fence();
        #[cfg(not(exact_core_no_std))]
        {
            let is_shown = matches!(&event, Event::Shown { .. });
            #[cfg(exact_native)]
            let is_shown = is_shown || matches!(&event, Event::Native { .. });
            if self.receiver.captured && is_shown {
                return Verdict::WrongSession;
            }
        }
        #[cfg(exact_native)]
        if self.view.sites.submit {
            if matches!(&event, Event::Submit { .. }) {
                return Verdict::WrongSession;
            }
            if matches!(&event, Event::Shown{input,..} if matches!(input.as_ref(), Event::Submit{..}))
            {
                return self.enqueue(event, false, false);
            }
        }
        #[cfg(not(exact_core_no_std))]
        if self.refuses_raw_clock(&event) {
            return Verdict::AppRefused;
        }
        if let Some(refused) = self.refused_at_posting(&event) {
            return refused;
        }
        self.enqueue(event, false, false)
    }

    #[cfg(not(exact_core_no_std))]
    fn post_worker(&mut self, event: Event, arrival: Option<Arrival>) -> Result<Verdict, Event> {
        self.post_worker_input(event, arrival)
    }

    fn run(&mut self) -> Verdict {
        self.sync_auth_fence();
        #[cfg_attr(exact_core_no_std, allow(unused_mut))]
        let Some(mut queued) = self.queue.pop_front() else {
            return Verdict::Idle;
        };
        #[cfg(exact_back_fence_active)]
        let back_fence = self.advance_back_fence_on_pop();
        #[cfg(not(exact_core_no_std))]
        if let Some((arm, end)) = queued.wake {
            return self.fire_deadline(arm, end);
        }
        #[cfg(not(exact_core_no_std))]
        let mut event = match self.admit_shown_input(queued.event, queued.captured) {
            Ok(event) => event,
            Err(verdict) => return verdict,
        };
        #[cfg(exact_core_no_std)]
        let mut event = queued.event;
        if self.session.is_none() && matches!(event, Event::Clock { .. }) {
            return Verdict::Ended;
        }
        #[cfg(not(exact_core_no_std))]
        let due_verdict = if queued.arrival.is_some() {
            self.settle_timed_arrival(&mut queued.arrival, queued.order)
        } else {
            Verdict::Accepted
        };
        #[cfg(exact_core_no_std)]
        let due_verdict = Verdict::Accepted;
        if DATA || const { SELECT & exact_core_plan::TIMERS != 0 } {
            if let Some(arrival) = queued.arrival_ms {
                self.live_due(arrival);
            }
            if let Event::Clock { by_ms } = event {
                if let Some(verdict) = self.clock_due(by_ms) {
                    #[cfg(not(exact_core_no_std))]
                    self.finish_timed_arrival(false);
                    return verdict;
                }
            }
        }
        let input = if let Event::Shown {
            revision,
            generation,
            input,
        } = &mut event
        {
            let node = match **input {
                Event::Press { node } | Event::Text { node, .. } => node,
                _ => {
                    #[cfg(not(exact_core_no_std))]
                    self.finish_timed_arrival(false);
                    return Verdict::Dropped;
                }
            };
            let target = exact_scene::Target::new(*revision, node, *generation);
            if self
                .displayed(target, exact_scene::Snapshot::accepts_target)
                .is_none()
            {
                #[cfg(not(exact_core_no_std))]
                self.finish_timed_arrival(false);
                return Verdict::Dropped;
            }
            input.as_mut()
        } else {
            &mut event
        };
        #[cfg(exact_native)]
        let secure = queued.secure || self.secure(input);
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        let dev_aimed = self.dev_aim_input(input);
        #[cfg(exact_back_fence_active)]
        if let Some(want) = back_fence {
            #[cfg(exact_native)]
            let blocked = self.has_pending_dialog_show();
            #[cfg(not(exact_native))]
            let blocked = false;
            if blocked || (ROUTES && want.is_some_and(|w| self.back_top_visit() != Some(w))) {
                self.back_fences.2 = Verdict::Dropped;
                self.finish_timed_arrival(false);
                return Verdict::Dropped;
            }
        }
        let mut writes = Vec::new();
        let verdict = self.dispatch(input, &mut writes);
        #[cfg(exact_back_fence_active)]
        {
            self.back_fences.2 = verdict;
        }
        #[cfg(not(exact_core_no_std))]
        self.finish_timed_arrival(verdict == Verdict::Accepted);
        #[cfg(exact_native)]
        if secure {
            input::mask(&mut event, &mut writes);
        }
        #[cfg(not(exact_core_no_std))]
        let arrival = queued.arrival;
        #[cfg(exact_core_no_std)]
        let arrival = None;
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        let turn_index = self.recorded();
        self.record_with_arrival(Cause::Event(event), verdict, writes, arrival);
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        if let Some((target, handler, old)) = dev_aimed {
            #[cfg(exact_native)]
            let dev_secure = secure;
            #[cfg(not(exact_native))]
            let dev_secure = false;
            self.patch_dev_detail(turn_index, target, handler, old, dev_secure);
        }
        if due_verdict != Verdict::Accepted {
            due_verdict
        } else {
            verdict
        }
    }

    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        self.drain();
        // The question reads the result the drained turns committed (LLP 1172.008.001 D2).
        #[cfg(any(exact_wakelock, feature = "development"))]
        {
            if question == Question::Wakelock {
                self.session.as_ref().ok_or(Verdict::Ended)?;
                let change = self.wake_change();
                self.refresh_wake(change);
                return Ok(Answered::Wakelock(self.wake.state()));
            }
        }
        let session = self.session.as_ref().ok_or(Verdict::Ended)?;
        match question {
            Question::Find { test_id } => session
                .target(&test_id)
                .map(|id| session.reader().number(id).ok_or(Verdict::AppRefused))
                .transpose()
                .map(Answered::Node),
            Question::Disabled { test_id } => Ok(Answered::Disabled(
                session
                    .target(&test_id)
                    .map(|id| self.view.slot_disabled(&session.reader(), id)),
            )),
            Question::Text { node } => self.texts(node).map(Answered::Texts),
            #[cfg(not(exact_core_no_std))]
            Question::Sources => {
                #[cfg(all(feature = "development", not(exact_core_product)))]
                if self.inspect.dev.is_some() {
                    return Ok(Answered::Texts(self.dev_sources()));
                }
                Ok(Answered::Texts(
                    self.inspect
                        .sites
                        .as_ref()
                        .map_or_else(Vec::new, sites::DevelopmentSites::sources),
                ))
            }
            #[cfg(exact_core_no_std)]
            Question::Sources => Ok(Answered::Texts(Vec::new())),
            #[cfg(not(exact_core_no_std))]
            Question::Site { node } => {
                #[cfg(all(feature = "development", not(exact_core_product)))]
                if self.inspect.dev.is_some() {
                    return self
                        .dev_site(node)
                        .map(Answered::Site)
                        .ok_or(Verdict::AppRefused);
                }
                let id = self
                    .view
                    .numbers
                    .resolve(&session.reader(), node)
                    .ok_or(Verdict::AppRefused)?;
                let (_, site) = self
                    .view
                    .sites
                    .site(session.core(), id)
                    .ok_or(Verdict::AppRefused)?;
                let decl = site.declaration;
                self.inspect
                    .sites
                    .as_mut()
                    .and_then(|sites| sites.node_site(decl))
                    .map(Answered::Site)
                    .ok_or(Verdict::AppRefused)
            }
            #[cfg(exact_core_no_std)]
            Question::Site { .. } => Err(Verdict::AppRefused),
            #[cfg(all(
                feature = "development",
                not(exact_core_no_std),
                not(exact_core_product)
            ))]
            Question::SetToken { name, value } => self.edit_design_token(name, value),
            #[cfg(not(all(
                feature = "development",
                not(exact_core_no_std),
                not(exact_core_product)
            )))]
            Question::SetToken { .. } => Err(Verdict::AppRefused),
            // A product that binds no `wakelock` links no holders to answer from.
            Question::Wakelock => Err(Verdict::AppRefused),
        }
    }

    fn deliver(&mut self, capability: &Capability, reply: Reply) -> Verdict {
        self.sync_auth_fence();
        self.deliver_reply(capability, reply)
    }

    #[cfg(not(exact_core_no_std))]
    fn replay_delivery(
        &mut self,
        capability: &Capability,
        reply: Reply,
        arrival: Option<Arrival>,
    ) -> Verdict {
        self.sync_auth_fence();
        self.replay_delivered(capability, reply, arrival)
    }

    fn take_work(&mut self) -> Vec<Work<Capability>> {
        self.released_http()
    }

    fn take_cancelled(&mut self) -> Vec<Ticket> {
        self.cancelled_work()
    }

    /// Queued input runs first; a refused sample then leaves the viewport and publication.
    fn resize(&mut self, viewport: Viewport) -> Verdict {
        let result = self.resize_viewport::<false>(viewport, None);
        if result == Verdict::Idle {
            Verdict::Accepted
        } else {
            result
        }
    }

    #[cfg(not(exact_core_no_std))]
    fn resize_recorded(&mut self, vp: Viewport, at: Option<Arrival>) -> (Verdict, Option<Arrival>) {
        self.resize_recorded_viewport(vp, at)
    }

    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        self.settle(shown, true)
    }

    fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
        self.settle(shown, false)
    }

    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        // A timer or a data reply can request a distant row without changing
        // any visible state. Mount it before testing whether a scene is due.
        #[cfg(not(exact_core_no_std))]
        if Self::HOST_REVEALS && !self.view.status.in_flight() {
            self.collect_host_commands(None);
        }
        #[cfg(all(exact_native, not(exact_core_no_std)))]
        let dialog_ready = self.has_pending_dialog_commands() && !self.view.status.in_flight();
        #[cfg(not(all(exact_native, not(exact_core_no_std))))]
        let dialog_ready = false;
        let Some(session) = &mut self.session else {
            return Ok(None);
        };
        session.prepare_geometry(&mut self.view.status, || self.window.geometry())?;
        // An answer can retire a list's placement request without changing the core.
        #[cfg(exact_native)]
        let placing = session.placements_moved();
        #[cfg(not(exact_native))]
        let placing = false;
        if !self.view.status.ready(session.core()) && !dialog_ready && !placing {
            #[cfg(test)]
            if self.tests.seed == Seed::BlockedWalk {
                let mut numbers = self.view.numbers.clone();
                let _ = self.view.sites.project::<EDITS>(
                    &session.style_reader(),
                    &self.view.entries,
                    &mut numbers,
                );
            }
            // A turn can change the wake result and nothing the scene shows.
            #[cfg(any(exact_wakelock, feature = "development"))]
            {
                let wake = self.wake_change();
                self.refresh_wake(wake);
            }
            return Ok(None);
        }
        if ROUTES {
            self.expire_inspector();
        }
        #[cfg(exact_native)]
        let moved = self.place_lists();
        // Include rows prepared by list placement before the walk consumes them.
        #[cfg(any(exact_wakelock, feature = "development"))]
        let wake = self.wake_change();
        #[cfg(exact_native)]
        let next = self.walk_native(!moved)?;
        #[cfg(not(exact_native))]
        let next = {
            let next = self.delta(true)?;
            self.freeze_revision(next.as_ref())?;
            next
        };
        #[cfg(any(exact_wakelock, feature = "development"))]
        self.refresh_wake(wake);
        Ok(next)
    }

    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        self.open_with_seed(url, None)
    }

    fn url(&self) -> String {
        self.url.clone()
    }

    fn turns(&self, from: u64) -> Vec<Turn> {
        self.log.since(from)
    }

    fn next_turn_index(&self) -> u64 {
        self.recorded()
    }

    fn forget_turns(&mut self, before: u64) {
        let forgotten = self.log.forget(before);
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        self.forget_dev_details(forgotten);
        #[cfg(not(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        )))]
        let _ = forgotten;
        if let Some(session) = &mut self.session {
            session.forget_outcomes();
        }
    }

    fn retire_step(&mut self) -> bool {
        self.retired = true;
        if self.session.is_some() {
            let retired = self.take_layout_retirement();
            self.session = None;
            self.closed = retired;
            #[cfg(any(exact_wakelock, feature = "development"))]
            self.wake.close();
        }
        if let Some(queue) = self.closed.as_mut() {
            if !queue() {
                return false;
            }
            self.closed = None;
        }
        true
    }
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32> Calls
    for CoreEngine<true, EDITS, ROUTES, SELECT>
{
    fn take_calls(&mut self) -> Vec<Call<Self::Capability>> {
        let calls = self
            .session
            .as_mut()
            .map_or_else(Vec::new, |s| s.take_calls());
        calls
            .into_iter()
            .map(|issued| Call {
                capability: self.capability(issued.capability),
                target: issued.call.target,
                source: issued.call.source,
                args: issued.call.args,
            })
            .collect()
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> Deadlines
    for CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn live_clock(&mut self, clock: Box<dyn FnMut() -> f64>) -> Verdict {
        if self.retired {
            return Verdict::Ended;
        }
        #[cfg(not(exact_core_no_std))]
        {
            return self.lend_clock(clock);
        }
        #[cfg(exact_core_no_std)]
        {
            self.timing.clock = Some(clock);
            Verdict::Accepted
        }
    }

    fn deadline(&self) -> Option<Deadline> {
        self.issued_deadline()
    }

    fn armed_deadline(&mut self) -> Option<ArmedDeadline> {
        #[cfg(not(exact_core_no_std))]
        {
            return self.capture_arm();
        }
        #[cfg(exact_core_no_std)]
        None
    }

    /// Mutation deadlines resume through a posted clock interval or armed deadline wake.
    fn post_deadline(&mut self, arm: ArmedDeadline, now_ms: f64) -> Verdict {
        #[cfg(not(exact_core_no_std))]
        {
            return self.queue_deadline(arm, now_ms);
        }
        #[cfg(exact_core_no_std)]
        {
            let _ = (arm, now_ms);
            Verdict::AppRefused
        }
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> KeptAnswers
    for CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn open_kept(&mut self, url: &str, kept: &[u8]) -> Result<String, Refusal> {
        if self.session.is_some() {
            return Err(Refusal {
                reason: Reason::Table,
                detail: "session is already open".into(),
                fix: "call open",
            });
        }
        if !DATA || kept.is_empty() || !exact_core_plan::kept::has_kept_declared(&self.plan) {
            return self.open_with_seed(url, None);
        }
        let Some(decoded) = exact_core_plan::kept::KeptImage::decode(&self.plan, kept) else {
            return self.open_with_seed(url, None);
        };
        match self.open_with_seed(url, Some(&decoded)) {
            Ok(canonical) => {
                // Keep previously stored entries in memory so subsequent take_kept() preserves
                // other kept resources when a single resource updates, without marking dirty now.
                self.kept = Some(Box::new(KeptStore {
                    image: decoded,
                    dirty: false,
                    conditional: alloc::collections::BTreeMap::new(),
                }));
                Ok(canonical)
            }
            Err(_) => self.open_with_seed(url, None),
        }
    }

    fn take_kept(&mut self) -> Option<Vec<u8>> {
        if !DATA {
            return None;
        }
        let store = self.kept.as_mut()?;
        if !store.dirty {
            return None;
        }
        store.dirty = false;
        Some(store.image.encode())
    }
}

#[cfg(test)]
mod seed_tests;
#[cfg(test)]
pub(crate) use seed_tests::Seed;
#[cfg(test)]
mod failure_tests;
#[cfg(test)]
mod initial_tests;
// The generated sequences seed the structural builder, which the native carrier lacks.
#[cfg(all(test, not(exact_native)))]
mod fuzz_tests;
#[cfg(test)]
mod kept_answers_tests;
#[cfg(test)]
mod kept_tests;
#[cfg(test)]
mod routing_tests;
#[cfg(all(test, debug_assertions))]
mod work_tests;
