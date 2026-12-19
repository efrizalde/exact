//! The core engine over a plan with an origin collection (LLP 1172.026.006 §9, patch 3):
//! up to eight admitted edits folded over one acknowledged window, one posted at a time,
//! over [`CoreEngine`].
//!
//! A host whose delivered plan is a collection envelope names [`Collecting`]; any other
//! names nothing here. The engine decodes the envelope with the port admitted, gives the
//! inner plan one root slot holding the presented window and points the declared repeat's
//! subject at it, and attaches [`hook::OriginHook`] to [`CoreEngine`] as an [`ActionHook`].
//! Work for the origin port leaves through [`Collections`] with a capability minted for that
//! one open, edit or read; answers return through [`Collections::deliver_collection`].
//!
//! This engine owns the collection's edit decision at each recorded turn's boundary: an
//! accepted turn admits one edit holding every point its commits kept, any other discards
//! them. What is owed is published after the public entry that recorded an accepted turn has
//! returned, as a public turn of its own caused by the latest delivery whose projection it
//! carries.
#![forbid(unsafe_code)]

use exact_collection_api::{self as records, Cut, Row};
use exact_collection_door::{
    collection_id, CollectionKind, CollectionOp, CollectionReply, CollectionWork, Collections,
    Edit, EditDelivery, EditReply, OperationId, OriginHead, OriginRefusal, ReplaceRefusal, Write,
};
#[cfg(not(target_os = "android"))]
pub use exact_core_engine::RowPairConfig;
use exact_core_engine::{Capability as CoreCapability, CoreEngine};
use exact_core_plan::Links;
use exact_data_seam::{FailureKind as RunnerFailure, Outcome, Response};
use exact_engine_api::reply_authority::{ReplyEpoch, ReplyStamp};
use exact_engine_api::*;
use exact_origin_state::{
    time, DrawRefusal, Field, Head, Op, OriginAnswer, OriginCounts, OriginState, OriginWork, Point,
    PortRefusal, ProjectedOrderLinks, RecordedDraw, WindowLinks, RECOVERY,
};
use exact_plan::collection::{Admission, CollectionPlan, Declaration, SERVED};
use exact_plan::{Code, Opcode, Plan, SlotsId, SlotsRow, TypeKind, TypesId, TypesRow, Value};
use std::cell::{Ref, RefCell, RefMut};
use std::collections::BTreeMap;
use std::rc::Rc;

pub use catalog::{catalog, descriptor, shape_id};
pub use exact_origin_state::Draws;
pub use exact_plan::collection::notebook_write_stamps;
pub use links::{
    development_plan, reads_elapsed_clock, reads_wall_clock, ClockEntries, CollectionLinks,
    SelectedCollection,
};
pub use paged::{PageCounts, PageLoop, PageSlot, PagingLinks};
pub use served::{ServedCounts, SourceCapability};

mod catalog;
mod development;
#[cfg(test)]
mod development_tests;
mod hook;
mod links;
#[cfg(test)]
mod measure_tests;
mod paged;
mod served;
#[cfg(test)]
mod served_outcome_tests;
#[cfg(test)]
mod served_tests;
#[cfg(test)]
mod set_places_tests;
mod styled;

/// Adapt a plain [`Platform`] text measurer to [`StyledPlatform`] for [`CoreEngine`].
pub struct PlainPlatform(pub Box<dyn Platform>);

impl StyledPlatform for PlainPlatform {
    fn measure(&self, request: &exact_scene::text::Measurement<'_>) -> Metrics {
        let mut text = String::new();
        let mut size = 16.0_f32;
        for (i, run) in request.runs.iter().enumerate() {
            if i == 0 {
                size = run.style.font_size;
            }
            text.push_str(&run.text);
        }
        let width = match request.width {
            exact_scene::text::AxisOffer::Definite(w) => w,
            exact_scene::text::AxisOffer::MinContent => 0.0,
            exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
        };
        self.0.measure(&text, size, width)
    }
}

pub(crate) fn http(reply: Reply) -> Result<Outcome, String> {
    let kind = |kind| match kind {
        FailureKind::Network => RunnerFailure::Network,
        FailureKind::Timeout => RunnerFailure::Timeout,
        FailureKind::Refused => RunnerFailure::Refused,
        FailureKind::Status | FailureKind::Decode => RunnerFailure::Unsupported,
    };
    Ok(match reply {
        Reply::Response {
            status,
            headers,
            body,
        } => Outcome::Response(Response {
            status,
            headers,
            body,
        }),
        Reply::Failed { kind: k, message } => Outcome::Failed {
            kind: kind(k),
            message,
        },
        Reply::Called(_) => return Err("an app call's answer was delivered to HTTP work".into()),
        Reply::Durable(_) => {
            return Err("a durable completion was delivered to HTTP work".into());
        }
        #[cfg(exact_canvas_draw)]
        Reply::Drawn(_) => return Err("a canvas draw answer was delivered to HTTP work".into()),
    })
}

/// Each set site's field places, by site: `read` once for each distinct argument however
/// many set sites share it, as admission reads it. A plan with no set allocates none.
fn set_places(
    sites: &[exact_plan::collection::WriteSite],
    mut read: impl FnMut(&exact_plan::collection::WriteSite) -> Option<Vec<u32>>,
) -> BTreeMap<usize, Vec<u32>> {
    let set = exact_plan::collection::Operation::Set;
    let mut read_at = BTreeMap::new();
    let mut places = BTreeMap::new();
    for (at, site) in sites.iter().enumerate().filter(|(_, s)| s.operation == set) {
        let read = read_at
            .entry(site.argument.offset)
            .or_insert_with(|| read(site));
        if let Some(read) = read {
            places.insert(at, read.clone());
        }
    }
    places
}

/// What the session needs to reach its origin: the app's ID, the writer epoch and the
/// source of the 16-byte draws for made keys.
pub struct Origin {
    pub app_id: String,
    pub epoch: u64,
    pub draws: Draws,
}

/// A capability of this engine's one-shot work: the inner engine's, or a served
/// collection's request, which this engine mints and answers itself.
#[derive(Clone, Debug)]
pub enum Capability {
    Engine(CoreCapability),
    Source(SourceCapability),
}

/// A capability for one collection operation, minted when the work is taken.
#[derive(Clone, Debug)]
pub struct CollectionCapability {
    ticket: Ticket,
    session: u64,
    generation: u64,
    owner: u64,
    stamp: ReplyStamp,
    kind: CollectionKind,
}

impl CollectionCapability {
    /// The operation this capability was minted for.
    pub fn kind(&self) -> CollectionKind {
        self.kind
    }
}

/// Collection tickets are numbered apart from the engine's request tickets, so a turn
/// record's `Deliver` names one work item.
const FIRST_TICKET: Ticket = 1 << 48;
const OWNER: u64 = 1;

/// One issued capability: its kind, an edit's operation, a read's demand, and whether an
/// answer spent it.
#[derive(Clone, Copy)]
struct Issued {
    kind: CollectionKind,
    op: Option<OperationId>,
    read: u64,
    spent: bool,
}

struct Door {
    epoch: ReplyEpoch,
    next: Ticket,
    issued: BTreeMap<Ticket, Issued>,
}

struct Pending {
    declaration: Declaration,
    window: SlotsId,
    key_index: usize,
    window_links: Option<&'static WindowLinks>,
    projected: Option<(usize, bool, &'static ProjectedOrderLinks)>,
    paging: Option<&'static exact_origin_state::PageLinks>,
    capture: hook::CaptureFn,
    sets: BTreeMap<usize, Vec<u32>>,
    epoch: u64,
    draws: Draws,
}

/// The core engine over a collection plan.
pub struct Collecting {
    engine: CoreEngine,
    hook: Option<Rc<RefCell<hook::OriginHook>>>,
    session: u64,
    door: Door,
    app_id: String,
    collection: records::CollectionId,
    shape: u32,
    pending: Option<Pending>,
    viewport: Viewport,
    fields: Vec<RowField>,
    check_window: Option<links::CheckWindow>,
    /// A served collection's source; none for an origin collection, which pays a pointer.
    served: Option<Box<served::Served>>,
}

/// The shape version rows carry in this slice's descriptor.
const SHAPE_VERSION: u32 = 1;

impl Collecting {
    /// Enable or disable opt-in virtualized list row replacement pairs on the inner engine
    /// (`LLP 1251.000`).
    #[cfg(not(target_os = "android"))]
    pub fn set_row_pairs(&mut self, config: Option<RowPairConfig>) {
        self.engine.set_row_pairs(config);
    }

    /// Open an ascending primary-key origin or a flat served collection with
    /// [`CollectionLinks::FLAT`]: a declaration that needs another entry is refused by name,
    /// and [`Collecting::new_selected`] opens it with the links its build emitted.
    #[cfg(not(exact_core_product))]
    pub fn new(
        envelope: &[u8],
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
        origin: Origin,
    ) -> Result<Self, String> {
        Self::new_selected(
            envelope,
            session,
            host,
            viewport,
            CollectionLinks::FLAT,
            origin,
        )
    }

    /// Open with the collection entries emitted for this product's plan.
    #[cfg(not(exact_core_product))]
    pub fn new_selected(
        envelope: &[u8],
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
        collection: CollectionLinks,
        origin: Origin,
    ) -> Result<Self, String> {
        let plan = collection
            .decode(envelope, Admission::Open)
            .map_err(|e| e.to_string())?;
        Self::from_selected(collection.select(plan)?, session, host, viewport, origin)
    }

    /// Open with explicit Core links and collection entries.
    pub fn new_with_links(
        envelope: &[u8],
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
        links: Links,
        collection: CollectionLinks,
        origin: Origin,
    ) -> Result<Self, String> {
        Self::from_styled_selected(
            envelope,
            session,
            Box::new(PlainPlatform(host)),
            viewport,
            links,
            collection,
            origin,
        )
    }

    /// Open an account-partitioned collection with dynamic Core links and account sources.
    #[cfg(not(exact_core_product))]
    pub fn opened_with_accounts(
        selection: SelectedCollection,
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
        origin: Origin,
    ) -> Result<Self, String> {
        Self::opened_selected(selection, session, viewport, origin, |plan, _| {
            let inputs = exact_core_engine::HostInputs {
                viewport,
                platform: Box::new(PlainPlatform(host)),
                column: exact_core_plan::StyleColumn::Web,
            };
            CoreEngine::new_with_accounts(plan, session, inputs)
        })
    }

    /// Open a checked collection selection with dynamic Core links.
    #[cfg(not(exact_core_product))]
    pub fn from_selected(
        selection: SelectedCollection,
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
        origin: Origin,
    ) -> Result<Self, String> {
        Self::from_styled_dynamic(
            selection,
            session,
            Box::new(PlainPlatform(host)),
            viewport,
            origin,
        )
    }

    /// [`Collecting::new`] for a development host, which loads any admitted plan: the inner
    /// engine built by `inner` from the plan it runs and the collection plan that holds it,
    /// with the app's map, and the collection entries resolved from the plan as it loads.
    pub fn opened(
        envelope: &[u8],
        session: u64,
        viewport: Viewport,
        origin: Origin,
        inner: impl FnOnce(Plan, &CollectionPlan) -> Result<CoreEngine, String>,
    ) -> Result<Self, String> {
        let opened = development_plan(envelope, Admission::Open).map_err(|e| e.to_string())?;
        let links = CollectionLinks::for_admitted_plan(&opened);
        links.check(&opened)?;
        Self::open_checked(&opened, links, session, viewport, origin, inner)
    }

    /// Open with the admitted plan and selection already checked before durable startup.
    pub fn opened_selected(
        selection: SelectedCollection,
        session: u64,
        viewport: Viewport,
        origin: Origin,
        inner: impl FnOnce(Plan, &CollectionPlan) -> Result<CoreEngine, String>,
    ) -> Result<Self, String> {
        Self::open_checked(
            selection.plan(),
            selection.links,
            session,
            viewport,
            origin,
            inner,
        )
    }

    fn open_checked(
        opened: &CollectionPlan,
        links: CollectionLinks,
        session: u64,
        viewport: Viewport,
        origin: Origin,
        inner: impl FnOnce(Plan, &CollectionPlan) -> Result<CoreEngine, String>,
    ) -> Result<Self, String> {
        let declaration = opened.declaration().clone();
        let mut plan = opened.plan().clone();
        let fields = row_fields(&plan, &declaration)?;
        let shape = shape_id(opened)?;
        let first = plan.type_(declaration.shape).fields.start;
        let key_index = (declaration.key.0 - first) as usize;
        let projected =
            opened
                .projected_order()
                .zip(links.projected)
                .map(|((field, descending), links)| {
                    ((field.0 - first) as usize, descending, links.runner)
                });
        let sets = set_places(&declaration.sites, |site| opened.set_fields(site));
        let window = feed_window(&mut plan, &declaration)?;
        let collection = collection_id(&origin.app_id, &declaration.name)
            .map_err(|e| format!("collection {:?}: {e:?}", declaration.name))?;
        let served = match declaration.authority {
            SERVED => {
                let parts = catalog::Parts::new(opened, &origin.app_id)?;
                Some(Box::new(served::Served::new(opened, &parts, shape, links)?))
            }
            _ => None,
        };
        let engine = inner(plan, opened)?;
        if engine.session() != session {
            let built = engine.session();
            return Err(format!(
                "the inner engine runs session {built}, not {session}"
            ));
        }
        Ok(Self {
            engine,
            hook: None,
            session,
            door: Door {
                epoch: ReplyEpoch::default(),
                next: FIRST_TICKET,
                issued: BTreeMap::new(),
            },
            app_id: origin.app_id,
            collection,
            shape,
            fields,
            check_window: links.ranked.map(|ranked| ranked.check_window),
            served,
            pending: Some(Pending {
                declaration,
                window,
                key_index,
                window_links: links.window,
                projected,
                paging: links.paging.map(|paging| paging.runner),
                capture: links.capture_fn(),
                sets,
                epoch: origin.epoch,
                draws: origin.draws,
            }),
            viewport,
        })
    }

    /// Keep the collection window in sync with an authored viewport change.
    #[cfg(feature = "development")]
    pub fn resize_with_insets(&mut self, viewport: Viewport, insets: SafeAreaInsets) -> Verdict {
        self.resize_using(viewport, |engine, size| {
            engine.resize_with_insets(size, insets)
        })
    }

    fn resize_using(
        &mut self,
        viewport: Viewport,
        apply: impl FnOnce(&mut CoreEngine, Viewport) -> Verdict,
    ) -> Verdict {
        while self.engine.posted_len() > 0 {
            let _ = self.run();
        }
        let before = self.engine.next_turn_index();
        let verdict = apply(&mut self.engine, viewport);
        self.after_turns(before);
        if verdict == Verdict::Accepted {
            self.viewport = viewport;
            if let Some(hook_rc) = self.hook.as_ref() {
                let mut hook = hook_rc.borrow_mut();
                let due = hook.state.set_viewport(viewport.height as f64);
                hook.due |= due;
            }
        }
        self.publish_owed();
        verdict
    }

    fn state(&self) -> Option<Ref<'_, OriginState>> {
        let hook = self.hook.as_ref()?;
        Some(Ref::map(hook.borrow(), |h| &h.state))
    }

    fn state_mut(&self) -> Option<RefMut<'_, OriginState>> {
        let hook = self.hook.as_ref()?;
        Some(RefMut::map(hook.borrow_mut(), |h| &mut h.state))
    }

    /// Whether the underlying engine has an open session.
    pub fn is_open(&self) -> bool {
        self.engine.is_open()
    }

    /// Current committed elapsed session clock in milliseconds.
    pub fn now_ms(&self) -> f64 {
        self.engine.now_ms()
    }

    /// Current wall-clock host facts (`epoch_at_zero`, `utc_offset`).
    pub fn wall_time(&self) -> time::WallTime {
        let (epoch_at_zero, utc_offset) = self.engine.wall_time();
        time::WallTime {
            epoch_at_zero,
            utc_offset,
        }
    }

    /// Sample elapsed time without advancing the session or firing an armed timer.
    pub fn sample_elapsed(&mut self) -> f64 {
        self.engine.read_live_now().unwrap_or_else(|| self.now_ms())
    }

    /// Publish one desktop wall sample without changing the elapsed clock or launch seed.
    pub fn refresh_wall_clock(&mut self, sample: &time::WallSample) -> Verdict {
        self.turn(|engine| {
            engine.update_host_facts(|facts| {
                facts.epoch_at_zero = sample.time.epoch_at_zero;
                facts.utc_offset = sample.time.utc_offset;
                facts.time_zone.clone_from(&sample.zone);
            })
        })
    }

    /// Read a committed root slot value by name.
    pub fn slot(&self, name: &str) -> Option<&Value> {
        self.engine.slot_by_name(name)
    }

    /// Read a committed root derive value by name.
    pub fn derive(&self, name: &str) -> Option<&Value> {
        self.engine.derive_by_name(name)
    }

    /// Read a settled scalar resource value by name.
    pub fn resource(&self, name: &str) -> Option<&Value> {
        self.engine.resource_by_name(name)
    }

    /// Return `(resource_name, failure_message)` for every failed resource.
    pub fn failed_resources(&self) -> Vec<(String, String)> {
        self.engine.failed_resources()
    }

    /// Active 32-hex account header seal when account mode is enabled.
    pub fn account_seal(&self) -> Option<&str> {
        self.engine.account_seal()
    }

    /// Format a sealed secret handle for `name` using this engine's account seal.
    pub fn sealed_handle(&self, name: &str) -> Option<String> {
        self.engine
            .account_seal()
            .map(|seal| format!("\u{1}{seal}{name}\u{1}"))
    }

    /// Return the next armed timer deadline `(at_ms, tolerance_ms)` if any.
    pub fn timer_deadline(&self) -> Option<(f64, f64)> {
        self.engine.deadline().map(|d| (d.at_ms, d.tolerance_ms))
    }

    /// Every draw consumed so far, in order, with its turn and placement.
    pub fn draws(&self) -> Vec<RecordedDraw> {
        self.state().map(|s| s.draws()).unwrap_or_default()
    }

    /// The replay refusal that stopped a turn, if one did.
    pub fn draw_refusal(&self) -> Option<DrawRefusal> {
        self.state().and_then(|s| s.draw_refusal())
    }

    /// A replay ends with no recorded draw left over.
    pub fn finish_replay(&self) -> Result<(), DrawRefusal> {
        match self.state() {
            Some(s) => s.finish_replay(),
            None => Ok(()),
        }
    }

    /// The settled head.
    pub fn head(&self) -> Option<Head> {
        self.state().and_then(|s| s.head())
    }

    /// Development counts of the collection's work.
    pub fn counts(&self) -> OriginCounts {
        self.state().map(|s| s.counts()).unwrap_or_default()
    }

    /// The admitted edits that have no outcome: posted and unanswered, or waiting to be
    /// posted behind one that is.
    pub fn unsaved(&self) -> usize {
        self.state().map_or(0, |s| s.waiting())
    }

    /// The admitted edits that were posted and answered without an outcome, which the
    /// port may have applied: part of [`Collecting::unsaved`].
    pub fn unconfirmed(&self) -> usize {
        self.state().map_or(0, |s| s.unconfirmed())
    }

    /// The edits the port refused whose rollback no turn that stood has published: the
    /// screen may still show them as made. Not part of [`Collecting::unsaved`].
    pub fn rollbacks_owed(&self) -> usize {
        self.state().map_or(0, |s| s.rollbacks_owed())
    }

    /// Replaces refused with their rows unstored whose failure no publication that stood
    /// has shown: the close counts each among the replies not known stored.
    pub fn unshown_refusals(&self) -> usize {
        self.state().map_or(0, |s| s.unshown_refusals())
    }

    /// The first window's row limit.
    pub fn window_limit(&self) -> Option<usize> {
        self.state().map(|s| s.limit())
    }

    /// Lend the open origin engine the release host's sample of elapsed time.
    pub fn live_clock(&mut self, sample: Box<dyn FnMut() -> f64>) -> Verdict {
        self.engine.lend_uncaptured_clock(sample)
    }

    /// Settle every timer due by `cutoff_ms` on the live clock independently of its current
    /// reading, preserving the first refusal, then publish what its turns left owed.
    pub fn clock_to(&mut self, cutoff_ms: f64) -> Verdict {
        self.turn(|engine| engine.clock_to(cutoff_ms))
    }

    fn dispatch<T>(&mut self, input: impl FnOnce(&mut CoreEngine) -> T) -> T {
        while self.engine.posted_len() > 0 {
            let _ = self.run();
        }
        self.turn(input)
    }

    fn turn<T>(&mut self, input: impl FnOnce(&mut CoreEngine) -> T) -> T {
        let before = self.engine.next_turn_index();
        let answer = input(&mut self.engine);
        self.after_turns(before);
        self.publish_owed();
        answer
    }

    /// Whether `reply` to `capability`'s work fits what is outstanding, as the door checks
    /// it before spending the capability.
    pub fn fits(
        &self,
        capability: &CollectionCapability,
        reply: CollectionReply,
    ) -> Result<(), &'static str> {
        let read = self
            .door
            .issued
            .get(&capability.ticket)
            .map_or(0, |i| i.read);
        let answer = self.answer(reply, read)?;
        match self.state() {
            Some(s) => s.fits(&answer),
            None => Err("the session is not open"),
        }
    }

    /// The collection's open, minted by this engine's door for a host that opens the
    /// collection before the app opens, so that a store refusing it refuses the start.
    pub fn opening(&mut self) -> Option<CollectionWork<CollectionCapability>> {
        let name = self.pending.as_ref()?.declaration.name.clone();
        let app_id = self.app_id.clone();
        let capability = self.mint(CollectionKind::Open, None, 0);
        let op = CollectionOp::Open { app_id, name };
        Some(CollectionWork { capability, op })
    }

    /// The shape and version this engine's rows carry.
    pub fn shape(&self) -> (u32, u32) {
        (self.shape, SHAPE_VERSION)
    }

    fn value(&self, row: &Row) -> Result<Value, &'static str> {
        let served_order = self.check_window.is_some();
        row_value((self.shape, &self.fields, served_order), row)
    }

    fn mint(
        &mut self,
        kind: CollectionKind,
        op: Option<OperationId>,
        read: u64,
    ) -> CollectionCapability {
        let ticket = self.door.next;
        self.door.next += 1;
        let (info, stamp) = self.door.epoch.issue_for_owner(self.session, ticket, OWNER);
        let issued = Issued {
            kind,
            op,
            read,
            spent: false,
        };
        self.door.issued.insert(ticket, issued);
        CollectionCapability {
            ticket,
            session: info.session,
            generation: info.generation,
            owner: info.owner,
            stamp,
            kind,
        }
    }

    /// Conclude any recorded engine turns on [`OriginState`] since `before`, marking owed
    /// publications due when needed.
    pub(crate) fn after_turns(&mut self, before: u64) {
        let Some(hook_rc) = self.hook.clone() else {
            return;
        };
        let turns = self.engine.turns(before);
        let mut logs = Vec::new();
        {
            let mut hook = hook_rc.borrow_mut();
            for turn in &turns {
                let reply_landed = matches!(
                    (&turn.cause, turn.verdict),
                    (Cause::Deliver(_), Verdict::Accepted | Verdict::ReplyRefused)
                );
                let accepted = turn.verdict == Verdict::Accepted || reply_landed;
                let wrote = !turn.writes.is_empty() || reply_landed;
                let due =
                    hook.state
                        .turn_ended_pure(self.engine.plan(), accepted, wrote, &mut logs);
                hook.due |= due;
            }
        }
        for line in logs {
            self.engine.push_log(line);
        }
    }

    /// Publish what is owed, once, after a public entry whose turn left it due.
    pub(crate) fn publish_owed(&mut self) {
        let Some(hook_rc) = self.hook.clone() else {
            return;
        };
        let (cause, due) = {
            let mut hook = hook_rc.borrow_mut();
            let due = std::mem::take(&mut hook.due);
            (hook.owed_by, due)
        };
        if due {
            let _ = self.publish_owed_core(cause, "collection projection published", None, true);
        }
    }

    fn publish_owed_core(
        &mut self,
        ticket: Ticket,
        what: &str,
        journal: Option<String>,
        mark_refused: bool,
    ) -> Verdict {
        let Some(hook_rc) = self.hook.clone() else {
            return Verdict::Ended;
        };
        let owed = hook_rc.borrow_mut().state.begin_publish();
        let owed_backup = owed.clone();
        let mut lines = Vec::new();
        if let Some(line) = journal {
            lines.push(line);
        }
        let verdict = self.engine.apply_origin_writes(ticket, owed, lines, || {
            hook_rc
                .borrow_mut()
                .state
                .conclude_publish(owed_backup.clone(), false, mark_refused)
        });
        if verdict == Verdict::Accepted {
            let _ = hook_rc
                .borrow_mut()
                .state
                .conclude_publish(owed_backup, true, mark_refused);
            self.engine.push_log(what.to_owned());
        } else {
            self.engine.push_log(format!("{what} refused"));
        }
        verdict
    }

    /// Whether a reply under `capability` is admitted, checked as its delivery checks it.
    pub fn admit(&self, capability: &Capability) -> Result<(), Verdict> {
        match capability {
            Capability::Engine(capability) => self.engine.admits_reply(capability),
            Capability::Source(capability) => self.admit_served(capability),
        }
    }

    fn deliver_origin(&mut self, ticket: Ticket, answer: OriginAnswer) -> Verdict {
        let Some(hook_rc) = self.hook.clone() else {
            return Verdict::Ended;
        };
        let current_slot = hook_rc.borrow().state.declaration().current;
        let current_name = self
            .engine
            .plan()
            .str(self.engine.plan().slot(current_slot).name);
        let shown_current = matches!(
            self.engine.slot_by_name(current_name),
            Some(Value::Bool(true))
        );
        let (should_publish, journal, what) = {
            let mut hook = hook_rc.borrow_mut();
            hook.owed_by = ticket;
            hook.due = false;
            hook.state.apply_answer_pure(answer, shown_current)
        };
        if !should_publish {
            return Verdict::Accepted;
        }
        self.publish_owed_core(ticket, what, journal, false)
    }

    fn port_op(&self, work: OriginWork) -> CollectionOp {
        let name = || {
            self.state()
                .map(|s| s.declaration().name.clone())
                .unwrap_or_default()
        };
        match work {
            OriginWork::Open => CollectionOp::Open {
                app_id: self.app_id.clone(),
                name: name(),
            },
            OriginWork::Read { limit, .. } => CollectionOp::Read {
                from: Cut::Low,
                limit,
            },
            OriginWork::Edit {
                op,
                expected,
                points,
            } => CollectionOp::Edit(Edit {
                collection: self.collection,
                op: port_op_id(op),
                expected_head: port_head(expected),
                writes: (points.iter())
                    .map(|point| port_write(self.shape, point))
                    .collect(),
            }),
        }
    }

    fn answer(&self, reply: CollectionReply, read: u64) -> Result<OriginAnswer, &'static str> {
        Ok(match reply {
            CollectionReply::Opened(result) => OriginAnswer::Opened(
                result
                    .map(runner_head)
                    .map_err(|why| port_refusal("collection-open", why)),
            ),
            CollectionReply::Edited(EditDelivery::Answer(EditReply::Committed { op, head })) => {
                OriginAnswer::Committed {
                    op: runner_op(op),
                    head: runner_head(head),
                }
            }
            CollectionReply::Edited(EditDelivery::Answer(EditReply::Refused { op, why })) => {
                OriginAnswer::Refused {
                    op: runner_op(op),
                    why: port_refusal("collection-edit", why),
                }
            }
            CollectionReply::Edited(EditDelivery::Reconcile { op }) => {
                OriginAnswer::Reconcile { op: runner_op(op) }
            }
            CollectionReply::Read(Err(why)) => OriginAnswer::Window {
                read,
                rows: Err(port_refusal("collection-window", why)),
            },
            CollectionReply::Replaced(Err(ReplaceRefusal::Port(
                why @ (OriginRefusal::RecoveryRequired
                | OriginRefusal::Store(
                    records::origin::StoreWhy::OpenAsCurrentWriter
                    | records::origin::StoreWhy::ReopenStore,
                )),
            ))) => OriginAnswer::Served(Err(port_refusal(RECOVERY, why))),
            CollectionReply::Replaced(result) => {
                OriginAnswer::Served(result.map(runner_head).map_err(|why| {
                    let reason = format!("{why:?}");
                    let reason = reason.split(['(', ' ', '{']).next().unwrap_or_default();
                    refusal("collection-served", &why.to_string(), reason)
                }))
            }
            CollectionReply::Paged(result) => {
                let page = (self.served.as_ref()).and_then(|served| served.paging.as_ref());
                let page = page.ok_or("a page answers no paged collection")?;
                let shape = (self.shape, &self.fields[..], self.check_window.is_some());
                return (page.links.answer)(page, *result, shape);
            }
            CollectionReply::Read(Ok(ref window))
                if self.check_window.is_some_and(|check| {
                    let served = self.served.as_ref().expect("checked served links");
                    !check(&served.convert, self.collection, &window.rows)
                }) =>
            {
                return Err(
                    "read the served window with increasing positions and distinct row identities",
                );
            }
            CollectionReply::Read(Ok(window)) if window.rows.iter().any(served::inexact) => {
                OriginAnswer::Window {
                    read,
                    rows: Err(refusal(
                        "collection-window",
                        "a stored key is a number past 2^53 - 1, which no row shows exactly; \
                         serve the collection again to replace its rows",
                        "InexactNumber",
                    )),
                }
            }
            CollectionReply::Read(Ok(window)) => OriginAnswer::Window {
                read,
                rows: Ok((
                    runner_head(window.head),
                    (window.rows.iter())
                        .map(|presented| self.value(&presented.row))
                        .collect::<Result<Vec<_>, _>>()?,
                )),
            },
        })
    }

    /// Open with account-keyed `keep` answers (`LLP 1172.009` step 3) without linking any auth crate.
    pub fn open_kept_for_account(
        &mut self,
        url: &str,
        account_key: &str,
        kept: &[u8],
    ) -> Result<String, Refusal> {
        self.open_selected_with(url, |engine, url| {
            engine.open_kept_for_account(url, account_key, kept)
        })
    }

    /// Take the updated `EXKP` kept-answers image when any declared `keep` resource changed.
    pub fn take_kept(&mut self) -> Option<Vec<u8>> {
        self.engine.take_kept()
    }

    fn open_selected(&mut self, url: &str) -> Result<String, Refusal> {
        self.open_selected_with(url, |engine, url| engine.open(url))
    }

    fn open_selected_with(
        &mut self,
        url: &str,
        open_fn: impl FnOnce(&mut CoreEngine, &str) -> Result<String, Refusal>,
    ) -> Result<String, Refusal> {
        if !self.engine.is_open() {
            self.engine.set_boot_clock(time::launch_clock());
            let wall = time::launch_time();
            let place = time::launch_place();
            if wall != Default::default() || place.is_some() {
                self.engine.update_host_facts(|facts| {
                    facts.epoch_at_zero = wall.epoch_at_zero;
                    facts.utc_offset = wall.utc_offset;
                    if let Some(p) = place {
                        facts.locale = p.locale;
                        facts.format_locale = p.format_locale;
                        facts.time_zone = p.time_zone;
                        facts.seed = p.seed;
                    }
                });
            }
        }
        let opened = self.turn(|engine| open_fn(engine, url))?;
        if let Some(pending) = self.pending.take() {
            let height = self.viewport.height as f64;
            let state = OriginState::new(
                pending.declaration,
                pending.window,
                pending.key_index,
                pending.sets,
                height,
                pending.epoch,
                pending.draws,
            )
            .with_window_links(pending.window_links)
            .with_projected_order(pending.projected)
            .with_paging(pending.paging);
            let hook = hook::OriginHook::new(self.engine.plan(), state, pending.capture).map_err(
                |detail| Refusal {
                    reason: exact_location::Reason::Table,
                    detail,
                    fix: "check the collection write argument bytecode",
                },
            )?;
            let hook_rc = Rc::new(RefCell::new(hook));
            self.engine.set_action_hook(Some(hook_rc.clone()));
            self.hook = Some(hook_rc);
            self.ask_served();
        }
        Ok(opened)
    }
}

/// A stored row as the window shows it, read by the collection's row shape, its field
/// kinds and whether it is in served order; a row of another shape or kind is refused.
pub(crate) fn row_value(
    (shape, fields, served_order): (u32, &[RowField], bool),
    row: &Row,
) -> Result<Value, &'static str> {
    let bad = || "a row of another shape";
    let expected_len = fields.len() + usize::from(served_order);
    if (row.shape, row.version) != (shape, SHAPE_VERSION)
        || row.fields.len() != expected_len
        || (served_order && !matches!(row.fields.last(), Some(records::Value::Unsigned(_))))
    {
        return Err(bad());
    }
    let fields = row.fields[..fields.len()]
        .iter()
        .zip(fields)
        .map(|(field, kind)| match (field, kind.kind) {
            (records::Value::Null, _) if kind.optional => Ok(Value::Option(None)),
            (field, scalar) => {
                let value = match (field, scalar) {
                    (records::Value::Number(n), TypeKind::Number) => Value::Number(*n),
                    (records::Value::Signed(n), TypeKind::Number) => Value::Number(*n as f64),
                    (records::Value::Boolean(b), TypeKind::Bool) => Value::Bool(*b),
                    (records::Value::Text(s), TypeKind::String) => Value::str(s),
                    _ => return Err(bad()),
                };
                Ok(match kind.optional {
                    true => Value::some(value),
                    false => value,
                })
            }
        })
        .collect::<Result<_, _>>()?;
    Ok(Value::record(fields))
}

fn refusal(code: &'static str, message: &str, reason: &str) -> PortRefusal {
    PortRefusal {
        code,
        message: message.into(),
        reason: reason.into(),
    }
}

fn port_refusal(code: &'static str, why: OriginRefusal) -> PortRefusal {
    let reason = format!("{why:?}");
    let reason = reason.split(['(', ' ', '{']).next().unwrap_or_default();
    refusal(code, &why.to_string(), reason)
}

/// The number of the field at `place` in a row of a shape compiled from Contract: its
/// place plus one, counting every declared field.
pub const fn field_number(place: u32) -> u32 {
    place + 1
}

/// A captured point of shape `shape` as the port takes it.
pub fn port_write(shape: u32, point: &Point) -> Write {
    let key = |key: &String| vec![records::Value::Text(key.clone())];
    let row = |fields: &[Field]| Row {
        shape,
        version: SHAPE_VERSION,
        fields: fields.iter().map(port_value).collect(),
    };
    match point {
        Point::Add(fields) => Write::Add(row(fields)),
        Point::Put(fields) => Write::Put(row(fields)),
        Point::Set { key: k, fields } => Write::Set {
            key: key(k),
            fields: (fields.iter())
                .map(|(place, value)| (field_number(*place), port_value(value)))
                .collect(),
        },
        Point::Remove(k) => Write::Remove(key(k)),
    }
}

fn port_value(field: &Field) -> records::Value {
    match field {
        Field::Text(s) => records::Value::Text(s.clone()),
        Field::Number(n) => records::Value::Number(*n),
        Field::Bool(b) => records::Value::Boolean(*b),
    }
}

fn runner_op(op: OperationId) -> Op {
    Op {
        epoch: op.epoch,
        counter: op.counter,
    }
}

fn port_op_id(op: Op) -> OperationId {
    OperationId {
        epoch: op.epoch,
        counter: op.counter,
    }
}

fn runner_head(head: OriginHead) -> Head {
    Head {
        seq: head.seq,
        last_op: head.last_op.map(runner_op),
    }
}

fn port_head(head: Head) -> OriginHead {
    OriginHead {
        seq: head.seq,
        last_op: head.last_op.map(port_op_id),
    }
}

/// A row field's scalar kind, and whether it is an option of it (a served row's alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RowField {
    pub(crate) kind: TypeKind,
    pub(crate) optional: bool,
}

fn row_fields(plan: &Plan, declaration: &Declaration) -> Result<Vec<RowField>, String> {
    let served = declaration.served.is_some();
    plan.type_(declaration.shape)
        .fields
        .iter()
        .map(|id| {
            let field = plan.field(id);
            match exact_plan::collection::row_field(plan, field.ty, served) {
                Some((kind, optional)) => Ok(RowField { kind, optional }),
                None => Err(format!(
                    "collection {:?}: field {:?} must be a string, number or bool in this slice",
                    declaration.name,
                    plan.str(field.name)
                )),
            }
        })
        .collect()
}

/// Give the plan one root slot that holds the presented window, initialised as the
/// declared repeat's subject was (an empty list), and make that subject load it.
fn feed_window(plan: &mut Plan, declaration: &Declaration) -> Result<SlotsId, String> {
    let list = match plan
        .types
        .iter()
        .position(|t| t.kind == TypeKind::List && t.elem == Some(declaration.shape))
    {
        Some(at) => TypesId(at as u32),
        None => {
            let name = plan.types[declaration.shape.0 as usize].name;
            plan.types.push(TypesRow {
                kind: TypeKind::List,
                elem: Some(declaration.shape),
                fields: Default::default(),
                name,
            });
            TypesId(plan.types.len() as u32 - 1)
        }
    };
    let region = declaration.region.0 as usize;
    let init = plan.regions[region].subject;
    let name = exact_plan::StrId(plan.strings.len() as u32);
    plan.strings.push(declaration.name.clone());
    let slot = SlotsId(plan.slots.len() as u32);
    plan.slots.push(SlotsRow {
        name,
        ty: list,
        init,
        owner: None,
        late: false,
        persist: false,
    });
    let code = plan.code_mut();
    let offset = code.len() as u32;
    code.push(Opcode::LoadSlot as u8);
    code.extend(slot.0.to_le_bytes());
    code.push(Opcode::Return as u8);
    plan.regions[region].subject = Code { offset, len: 6 };
    Ok(slot)
}

impl Engine for Collecting {
    type Capability = Capability;

    fn info(capability: &Capability) -> CapabilityInfo {
        match capability {
            Capability::Engine(capability) => <CoreEngine as Engine>::info(capability),
            Capability::Source(capability) => capability.info(),
        }
    }

    fn post(&mut self, event: Event) -> Verdict {
        let scroll = matches!(event, Event::Scroll { .. });
        let verdict = self.engine.post(event);
        if scroll && matches!(verdict, Verdict::Accepted | Verdict::Queued) {
            if let Some(mut state) = self.state_mut() {
                state.take_owed_read();
            }
        }
        verdict
    }

    fn run(&mut self) -> Verdict {
        self.turn(Engine::run)
    }

    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        self.dispatch(|engine| engine.sync(question))
    }

    fn deliver(&mut self, capability: &Capability, reply: Reply) -> Verdict {
        if let Err(refused) = self.admit(capability) {
            return match capability {
                Capability::Engine(capability) => self.engine.deliver(capability, reply),
                Capability::Source(_) => refused,
            };
        }
        let before = self.engine.next_turn_index();
        let verdict = match capability {
            Capability::Engine(capability) => self.engine.deliver(capability, reply),
            Capability::Source(capability) => self.deliver_served(capability, reply),
        };
        if matches!(capability, Capability::Engine(_)) {
            self.after_turns(before);
        }
        self.publish_owed();
        verdict
    }

    fn take_work(&mut self) -> Vec<Work<Capability>> {
        let work = self.engine.take_work().into_iter();
        work.map(|work| Work {
            capability: Capability::Engine(work.capability),
            target: work.target,
            method: work.method,
            url: work.url,
            headers: work.headers,
            body: work.body,
            forced: work.forced,
            cacheable: work.cacheable,
        })
        .chain(self.take_source_work().map(|work| Work {
            capability: Capability::Source(work.capability),
            target: work.target,
            method: work.method,
            url: work.url,
            headers: work.headers,
            body: work.body,
            forced: work.forced,
            cacheable: work.cacheable,
        }))
        .collect()
    }

    fn take_cancelled(&mut self) -> Vec<Ticket> {
        let mut cancelled = self.engine.take_cancelled();
        cancelled.extend(self.take_served_cancelled());
        cancelled
    }

    fn resize(&mut self, viewport: Viewport) -> Verdict {
        self.resize_using(viewport, Engine::resize)
    }

    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        self.engine.acknowledge(shown)
    }

    fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
        self.engine.refuse(shown)
    }

    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        self.engine.take_revision()
    }

    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        self.open_selected(url)
    }

    fn url(&self) -> String {
        self.engine.url()
    }

    fn turns(&self, from: u64) -> Vec<Turn> {
        self.engine.turns(from)
    }

    fn next_turn_index(&self) -> u64 {
        self.engine.next_turn_index()
    }

    fn forget_turns(&mut self, before: u64) {
        self.engine.forget_turns(before)
    }
}

impl ShownInputs for Collecting {
    fn shown_identity(&mut self) -> ShownIdentity {
        self.engine.shown_identity()
    }

    fn post_shown(
        &mut self,
        identity: ShownIdentity,
        revision: u64,
        generation: u32,
        input: impl Into<ShownInput>,
    ) -> Verdict {
        self.engine
            .post_shown(identity, revision, generation, input)
    }
}

impl Calls for Collecting {
    fn take_calls(&mut self) -> Vec<Call<Capability>> {
        self.engine
            .take_calls()
            .into_iter()
            .map(
                |Call {
                     capability,
                     target,
                     source,
                     args,
                 }| Call {
                    capability: Capability::Engine(capability),
                    target,
                    source,
                    args,
                },
            )
            .collect()
    }
}

impl Collections for Collecting {
    type CollectionCapability = CollectionCapability;

    fn collection_info(capability: &CollectionCapability) -> CapabilityInfo {
        CapabilityInfo {
            ticket: capability.ticket,
            session: capability.session,
            generation: capability.generation,
            owner: capability.owner,
            kind: Kind::OneShot,
        }
    }

    fn take_collection_work(&mut self) -> Vec<CollectionWork<CollectionCapability>> {
        let work = self
            .state_mut()
            .map(|mut s| s.take_work())
            .unwrap_or_default();
        let mut out = Vec::with_capacity(work.len());
        for item in work {
            let read = match item {
                OriginWork::Read { read, .. } => read,
                _ => 0,
            };
            let op = self.port_op(item);
            let id = match &op {
                CollectionOp::Edit(edit) => Some(edit.op),
                _ => None,
            };
            let capability = self.mint(op.kind(), id, read);
            out.push(CollectionWork { capability, op });
        }
        out.extend(self.take_replaces());
        #[cfg(test)]
        self.ask_next_page();
        out
    }

    fn deliver_collection(
        &mut self,
        capability: &CollectionCapability,
        reply: CollectionReply,
    ) -> Verdict {
        if capability.session != self.session {
            return Verdict::WrongSession;
        }
        let construction = Construction {
            session: capability.session,
            generation: capability.generation,
            stamp: capability.stamp,
        };
        if let Err(verdict) =
            self.door
                .epoch
                .check_construction(self.session, &construction, |_| true)
        {
            return verdict;
        }
        let Some(&Issued {
            kind,
            op,
            read,
            spent,
        }) = self.door.issued.get(&capability.ticket)
        else {
            return Verdict::UnknownCapability;
        };
        if capability.owner != OWNER {
            return Verdict::OwnerGone;
        }
        if spent {
            return Verdict::Consumed;
        }
        let answered_op = match &reply {
            CollectionReply::Edited(EditDelivery::Answer(EditReply::Committed { op, .. }))
            | CollectionReply::Edited(EditDelivery::Answer(EditReply::Refused { op, .. }))
            | CollectionReply::Edited(EditDelivery::Reconcile { op }) => Some(*op),
            _ => None,
        };
        if kind != capability.kind || reply.kind() != kind || answered_op != op {
            return Verdict::ReplyRefused;
        }
        if kind == CollectionKind::Read && self.state().is_some_and(|s| s.superseded(read)) {
            self.door
                .issued
                .get_mut(&capability.ticket)
                .expect("checked")
                .spent = true;
            return Verdict::Cancelled;
        }
        let Ok(answer) = self.answer(reply, read) else {
            return Verdict::ReplyRefused;
        };
        if self
            .state()
            .is_some_and(|state| state.fits(&answer).is_err())
        {
            return Verdict::ReplyRefused;
        }
        self.door
            .issued
            .get_mut(&capability.ticket)
            .expect("checked")
            .spent = true;
        if matches!(kind, CollectionKind::Replace | CollectionKind::Page) {
            self.replace_answered();
        }
        let verdict = self.deliver_origin(capability.ticket, answer);
        if kind == CollectionKind::Page {
            self.page_answered();
        }
        verdict
    }
}
