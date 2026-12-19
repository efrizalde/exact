//! Cohesive owned state groups for [`CoreEngine`].
//!
//! Each group owns one concern and exposes focused methods borrowing only its own fields,
//! preserving zero-indirection layout and compile-time `DATA`/`EDITS`/`ROUTES`/`SELECT`
//! elimination in `#![no_std]` products.

use super::*;

/// Boxed layout environment and fold state owned by `WindowState` (`LLP 1245.000` S1).
/// Allocated lazily on non-default regions/fold/keyboard so `apps/hello` pays `+0 B`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct BoxedEnv {
    pub(super) chain: Option<alloc::rc::Rc<[exact_core_plan::NativeBand]>>,
    pub(super) keyboard_reported: bool,
    pub(super) announced_keyboard: f32,
    pub(super) preferences: u32,
    pub(super) env: exact_core::layout_seam::LayoutEnv,
    pub(super) font: f32,
}

/// A stale receipt leaves the in-flight batch for its own presenter.
#[cfg(not(exact_core_no_std))]
pub(super) fn take_commands<T>(
    flight: &mut Option<(exact_scene::Acknowledgement, Vec<T>)>,
    shown: exact_scene::Acknowledgement,
) -> Vec<T> {
    flight
        .take_if(|(ack, _)| *ack == shown)
        .map(|(_, commands)| commands)
        .unwrap_or_default()
}

/// Ordered host command delivered after revision apply (`LLP 1258.001` D3).
/// A field name becomes a node only after the turn has projected its scene.
#[cfg(not(exact_core_no_std))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareRequest<Id> {
    pub origin: Option<u32>,
    pub title: String,
    pub text: String,
    pub url: Option<String>,
    pub pictures: Vec<Id>,
}

#[cfg(not(exact_core_no_std))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextReplacement {
    pub text: String,
    pub range: Option<[u32; 2]>,
    pub selection: ReplacementSelection,
}

#[cfg(not(exact_core_no_std))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ReplacementSelection {
    Preserve = 0,
    Select = 1,
    Start = 2,
    End = 3,
}

#[cfg(not(exact_core_no_std))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostCommand<Id = u32, Target = u32> {
    SetScheme(u8),
    Focus(Id),
    SelectText(Id),
    ReplaceText(Id, Box<TextReplacement>),
    TextRange(Id, Box<TextRange>),
    RemoveAllRanges,
    Blur,
    FocusWindow,
    HideWindow,
    SetWindowOpacity(u32),
    SetPageZoom(u64),
    ExitFullscreen,
    /// Top, right, bottom and left in layout units for the following aligned reveal.
    RevealInsets(Target, [i32; 4]),
    Reveal(Target, RevealPosition),
    /// A refused request still occupies its place in the ordered drain.
    Share(Option<Box<ShareRequest<Id>>>),
    /// Named scroll view and signed x/y distances as finite float bits.
    ScrollBy(Id, [u32; 2]),
    /// The authored URL. The host checks it, since only the host knows its schemes.
    OpenUrl(String),
}

#[cfg(not(exact_core_no_std))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeMode {
    None,
    Forward,
    Backward,
}

#[cfg(not(exact_core_no_std))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextRange {
    pub offsets: [u32; 2],
    pub mode: RangeMode,
    pub generation: u32,
    pub revision: u64,
}

#[cfg(not(exact_core_no_std))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealPosition {
    Align { block: u8, inline: u8, smooth: bool },
    Offset(u32),
}

#[cfg(not(exact_core_no_std))]
pub(super) enum RevealTarget {
    Element(String),
    Row(exact_core::SlotId),
}

#[cfg(not(exact_core_no_std))]
pub(super) type PendingHostCommand = HostCommand<String, RevealTarget>;

/// Viewport constraints, split geometry, window identity, and outbound window/surface queues.
pub(super) struct WindowState {
    pub(super) viewport: Constraints,
    pub(super) env: Option<Box<BoxedEnv>>,
    pub(super) rooted: bool,
    pub(super) back_to_first_tab: bool,
    pub(super) webpage_origin: Option<String>,
    pub(super) intents: Vec<WindowIntent>,
    pub(super) surface_messages: Vec<SurfaceMessage>,
    #[cfg(not(exact_core_no_std))]
    pub(super) app: Option<alloc::sync::Arc<app::ExactApp>>,
    #[cfg(not(exact_core_no_std))]
    pub(super) seen_auth_epoch: u64,
    #[cfg(not(exact_core_no_std))]
    pub(super) is_primary: bool,
    /// Single-window app-level color-scheme preference (`0=system, 1=light, 2=dark`) when not
    /// attached to a shared `ExactApp` (`LLP 1258.001` D3).
    #[cfg(not(exact_core_no_std))]
    pub(super) local_app_scheme: u8,
    /// Host commands in action order, before field names resolve.
    #[cfg(not(exact_core_no_std))]
    pub(super) pending_host_commands: Vec<PendingHostCommand>,
    /// Ordered resolved host commands waiting to be delivered on revision acknowledgement or command-only drain.
    #[cfg(not(exact_core_no_std))]
    pub(super) resolved_host_commands: Vec<HostCommand>,
    #[cfg(not(exact_core_no_std))]
    pub(super) in_flight_host_commands: Option<(exact_scene::Acknowledgement, Vec<HostCommand>)>,
    pub(super) points: Option<[f32; 2]>,
    pub(super) insets: [i32; 4],
    /// The host's body font, which the session's roots are styled at.
    pub(super) body: BodyFont,
    #[cfg(exact_material_type)]
    pub(super) next_font: Option<BodyFont>,
}

impl WindowState {
    // An element reveal can cancel a measured end without changing the scene.
    #[cfg(all(exact_native, exact_host_appkit, not(exact_core_no_std)))]
    pub(super) fn reveals_element(&self) -> bool {
        self.pending_host_commands
            .iter()
            .any(|command| matches!(command, HostCommand::Reveal(RevealTarget::Element(_), _)))
    }

    pub(super) fn new(viewport: Constraints, body: BodyFont, points: Option<[f32; 2]>) -> Self {
        Self {
            viewport,
            env: None,
            rooted: false,
            back_to_first_tab: false,
            webpage_origin: None,
            intents: Vec::new(),
            surface_messages: Vec::new(),
            #[cfg(not(exact_core_no_std))]
            app: None,
            #[cfg(not(exact_core_no_std))]
            seen_auth_epoch: 0,
            #[cfg(not(exact_core_no_std))]
            is_primary: true,
            #[cfg(not(exact_core_no_std))]
            local_app_scheme: 0,
            #[cfg(not(exact_core_no_std))]
            pending_host_commands: Vec::new(),
            #[cfg(not(exact_core_no_std))]
            resolved_host_commands: Vec::new(),
            #[cfg(not(exact_core_no_std))]
            in_flight_host_commands: None,
            points,
            insets: [0; 4],
            body,
            #[cfg(exact_material_type)]
            next_font: None,
        }
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn sibling(&self) -> Self {
        Self {
            viewport: self.viewport,
            // A sibling has its own native view hierarchy from the first frame.
            env: self.env.as_deref().map(|env| {
                Box::new(BoxedEnv {
                    chain: None,
                    keyboard_reported: false,
                    ..*env
                })
            }),
            rooted: self.rooted,
            back_to_first_tab: self.back_to_first_tab,
            webpage_origin: self.webpage_origin.clone(),
            intents: Vec::new(),
            surface_messages: Vec::new(),
            app: self.app.clone(),
            seen_auth_epoch: self.seen_auth_epoch,
            is_primary: self.is_primary,
            local_app_scheme: self.local_app_scheme,
            pending_host_commands: Vec::new(),
            resolved_host_commands: Vec::new(),
            in_flight_host_commands: None,
            points: self.points,
            insets: self.insets,
            body: self.body,
            #[cfg(exact_material_type)]
            next_font: None,
        }
    }

    pub(super) fn layout_env(&self) -> exact_core::layout_seam::LayoutEnv {
        if let Some(boxed) = self.env.as_deref() {
            boxed.env
        } else {
            let vp = self.points.unwrap_or([
                self.viewport.width as f32 / 64.0,
                self.viewport.height as f32 / 64.0,
            ]);
            exact_core::layout_seam::LayoutEnv {
                safe_area: [
                    self.insets[0] as f32 / 64.0,
                    self.insets[1] as f32 / 64.0,
                    self.insets[2] as f32 / 64.0,
                    self.insets[3] as f32 / 64.0,
                ],
                viewport: vp,
                ..exact_core::layout_seam::LayoutEnv::default()
            }
        }
    }

    pub(super) fn preferences(&self) -> u32 {
        self.env.as_deref().map_or(0, |b| b.preferences)
    }

    pub(super) fn font_points(&self) -> f32 {
        self.env
            .as_deref()
            .map_or_else(|| self.body.points(), |b| b.font)
    }

    pub(super) fn fold(&self) -> exact_core::layout_seam::ViewportFold {
        self.env
            .as_deref()
            .map_or_else(exact_core::layout_seam::ViewportFold::continuous, |b| {
                b.env.fold
            })
    }

    pub(super) fn split_geometry(&self) -> exact_route::ViewportGeometry {
        self.split_geometry_at(self.viewport)
    }

    pub(super) fn split_geometry_at(&self, viewport: Constraints) -> exact_route::ViewportGeometry {
        routing::viewport_geometry_from_fold(viewport, &self.fold(), self.preferences())
    }
}

/// Opt-in kept-answers state for plans declaring `keep` resources (`LLP 1240.002` D4, `LLP 1240.004` D2).
/// Boxed lazily inside `CoreEngine` so non-`keep` plans allocate zero bytes (`P9`).
#[derive(Default)]
pub(super) struct KeptStore {
    pub(super) image: exact_core_plan::kept::KeptImage,
    pub(super) dirty: bool,
    /// Outbound non-forced launch refresh tickets carrying `If-None-Match` / `If-Modified-Since`
    /// derived from `image`, mapped to `(res_idx, expected_request_key)`.
    pub(super) conditional: alloc::collections::BTreeMap<Ticket, (usize, [u8; 32])>,
}

/// Host measurement, layout driver hooks, style column, and host-supplied facts.
pub(super) struct HostConfig {
    pub(super) facts: Option<Box<exact_core_plan::host_facts::HostFacts>>,
    pub(super) measure: exact_core::layout_seam::MeasurePoints,
    #[cfg(exact_host_appkit)]
    pub(super) text_scale: alloc::rc::Rc<core::cell::Cell<f32>>,
    #[cfg(exact_tier2_text)]
    pub(super) tier2_driver: Option<viewport::Tier2DriverHook>,
    #[cfg(exact_tier2_text)]
    pub(super) tier2_handle: Option<Box<dyn core::any::Any>>,
    /// The kernel text-style table column the host selected.
    pub(super) column: usize,
    #[cfg(not(exact_core_no_std))]
    pub(super) image_intrinsics: alloc::collections::BTreeMap<u32, (u32, (f32, f32))>,
    #[cfg(not(exact_core_no_std))]
    pub(super) platform_dark: bool,
    #[cfg(exact_button_metrics)]
    pub(super) buttons: Option<alloc::rc::Rc<exact_core::layout_seam::ButtonMetrics>>,
    #[cfg(exact_switch_control)]
    pub(super) switch_size: Option<[i32; 2]>,
    pub(super) native_button_sizing: bool,
    pub(super) border_grid: Option<exact_core::style_ir::BorderGrid>,
}

impl HostConfig {
    pub(super) fn new(measure: exact_core::layout_seam::MeasurePoints, column: usize) -> Self {
        Self {
            facts: None,
            measure,
            #[cfg(exact_host_appkit)]
            text_scale: alloc::rc::Rc::new(core::cell::Cell::new(1.)),
            #[cfg(exact_tier2_text)]
            tier2_driver: None,
            #[cfg(exact_tier2_text)]
            tier2_handle: None,
            column,
            #[cfg(not(exact_core_no_std))]
            image_intrinsics: Default::default(),
            #[cfg(not(exact_core_no_std))]
            platform_dark: false,
            #[cfg(exact_button_metrics)]
            buttons: None,
            #[cfg(exact_switch_control)]
            switch_size: None,
            native_button_sizing: false,
            border_grid: None,
        }
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn sibling(&self) -> Self {
        Self {
            facts: self.facts.clone(),
            measure: self.measure.clone(),
            #[cfg(exact_host_appkit)]
            text_scale: alloc::rc::Rc::new(core::cell::Cell::new(self.text_scale.get())),
            #[cfg(exact_tier2_text)]
            tier2_driver: None,
            #[cfg(exact_tier2_text)]
            tier2_handle: None,
            column: self.column,
            image_intrinsics: Default::default(),
            platform_dark: self.platform_dark,
            #[cfg(exact_button_metrics)]
            buttons: self.buttons.clone(),
            #[cfg(exact_switch_control)]
            switch_size: self.switch_size,
            native_button_sizing: self.native_button_sizing,
            border_grid: self.border_grid,
        }
    }

    pub(super) fn session_inputs(
        &mut self,
        scene_session: u64,
        window: &WindowState,
    ) -> SessionInputs {
        let mut inputs =
            SessionInputs::with_column(scene_session, self.column).expect("kernel font column");
        #[cfg(not(exact_host_appkit))]
        {
            inputs.measure = Some(self.measure.clone());
        }
        #[cfg(exact_host_appkit)]
        {
            #[cfg(exact_mac_markdown)]
            {
                inputs.markdown_runs = Some(crate::carried::markdown::runs);
            }
            // Keep cached CoreText advances display independent. Only the
            // layout receipt belongs to this particular window's pixel grid.
            let measure = self.measure.clone();
            let scale = self.text_scale.clone();
            inputs.measure = Some(alloc::rc::Rc::new(move |request| {
                let mut metrics = measure(request);
                let factor = scale.get();
                #[cfg(exact_core_no_std)]
                let ceil = libm::ceilf;
                #[cfg(not(exact_core_no_std))]
                let ceil = f32::ceil;
                metrics[0] = ceil(metrics[0] * factor) / factor;
                metrics
            }));
        }
        inputs.body = window.body;
        inputs.viewport_points = window.points;
        inputs.insets = window.insets;
        inputs.layout_env = window.env.as_deref().map(|b| b.env);
        inputs.viewport_preferences = window.preferences();
        #[cfg(exact_button_metrics)]
        {
            inputs.buttons = self.buttons.clone();
        }
        #[cfg(exact_switch_control)]
        {
            inputs.switch_size = self.switch_size;
        }
        inputs.native_button_sizing = self.native_button_sizing;
        inputs.border_grid = self.border_grid;
        #[cfg(exact_tier2_text)]
        if let Some(hook) = self.tier2_driver.as_mut() {
            hook.apply(&mut inputs);
        }
        inputs
    }
}

/// Recorded turn history, forgetting watermark, and refusal diagnostics.
#[derive(Default)]
pub(super) struct TurnLog {
    /// The turns kept, oldest first; `forgotten` turns before them are dropped.
    pub(super) turns: Vec<Turn>,
    pub(super) forgotten: u64,
    /// Diagnostics by recorded turn index, in commit order.
    pub(super) refused: Vec<(u64, refusal::Reason)>,
    /// The solver's refusal of the last resize, if one refused it.
    pub(super) resize_refused: Option<LayoutRefusalKey>,
}

impl TurnLog {
    pub(super) fn next_index(&self) -> u64 {
        self.forgotten + self.turns.len() as u64
    }

    pub(super) fn since(&self, from: u64) -> Vec<Turn> {
        let from = from.saturating_sub(self.forgotten);
        self.turns
            .get(usize::try_from(from).unwrap_or(usize::MAX)..)
            .unwrap_or_default()
            .to_vec()
    }

    pub(super) fn forget(&mut self, before: u64) -> u64 {
        let kept = self.turns.len().saturating_sub(1) as u64;
        let drop = before.saturating_sub(self.forgotten).min(kept);
        self.turns.drain(..drop as usize);
        self.forgotten += drop;
        let forgotten = self.forgotten;
        self.refused.retain(|(at, _)| *at >= forgotten);
        release_room(&mut self.turns);
        release_room(&mut self.refused);
        forgotten
    }

    pub(super) fn reason(&self, turn: u64) -> Option<&refusal::Reason> {
        let index = self
            .refused
            .binary_search_by_key(&turn, |(at, _)| *at)
            .ok()?;
        Some(&self.refused[index].1)
    }

    pub(super) fn refusal<const SELECT: u32>(&self, turn: u64) -> Option<&'static str> {
        self.reason(turn).map(refusal::Reason::key::<SELECT>)
    }

    pub(super) fn action_refusal(&self, turn: u64) -> Option<&ActionRefusal> {
        match self.reason(turn)? {
            refusal::Reason::Action(action) => Some(action),
            refusal::Reason::Named(_) | refusal::Reason::Message(_) => None,
        }
    }

    pub(super) fn resize_refusal(&self) -> Option<Refusal> {
        self.resize_refused.map(layout_refusal)
    }
}

#[cfg(any(exact_wall_clock, feature = "development"))]
pub(super) type WallClock =
    fn(&mut exact_core_plan::host_facts::HostFacts) -> Result<(f64, f64), &'static str>;

/// Live clock source, boot timestamp, and armed timer deadline state.
#[derive(Default)]
pub(super) struct ClockState {
    #[cfg(all(
        feature = "development",
        not(exact_core_no_std),
        not(exact_core_product)
    ))]
    pub(super) seek: Option<(f64, usize)>,
    pub(super) clock: Option<Box<dyn FnMut() -> f64>>,
    pub(super) boot_clock: f64,
    #[cfg(any(exact_wall_clock, feature = "development"))]
    pub(super) wall_clock: Option<WallClock>,
    #[cfg(not(exact_core_no_std))]
    pub(super) arm: clock_arm::ClockArm,
}

impl ClockState {
    pub(super) fn cutoff(&self, first: Deadline, by_ms: Option<f64>) -> Option<f64> {
        let end = match (self.authored_seek(), by_ms) {
            (Some((until, _)), _) => until,
            (None, Some(delta)) => first.now_ms + delta,
            (None, None) => first.at_ms.max(first.now_ms),
        };
        (first.now_ms..=exact_core_plan::MAX_CLOCK)
            .contains(&end)
            .then_some(end)
    }

    pub(super) fn authored_seek(&self) -> Option<(f64, usize)> {
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        return self.seek;
        #[cfg(any(not(feature = "development"), exact_core_no_std, exact_core_product))]
        None
    }
}

/// Scene publication, node numbering, projection cache, route entries, and native chrome state.
pub(super) struct PublicationState<const SELECT: u32> {
    pub(super) scene: Scene,
    pub(super) generation: u32,
    pub(super) sites: publication::Sites<SELECT>,
    pub(super) numbers: exact_core::scene_names::NodeNumbers,
    pub(super) last: Option<publication::Projection>,
    /// Live reader epoch used with the last publication and current scroll offsets.
    #[cfg(not(exact_core_no_std))]
    pub(super) frame_epoch: Option<u64>,
    pub(super) entries: routing::Entries,
    pub(super) covered: covered::Covered,
    #[cfg(exact_native)]
    pub(super) covered_headers: alloc::collections::BTreeSet<exact_core::SlotId>,
    pub(super) status: exact_core::HostPublication,
    /// The entries of the scene the producer holds as acknowledged and of the one in
    /// flight, for the development counters.
    #[cfg(exact_native)]
    pub(super) held: (u64, u64),
    #[cfg(exact_native)]
    pub(super) native_decision: exact_scene::NativeDecision,
    #[cfg(exact_native)]
    pub(super) key_receiver_installed: bool,
    /// Whether the host's scroll reports come from a gesture or its deceleration.
    #[cfg(exact_native)]
    pub(super) scroll_live: bool,
    /// Whether the host applies windowed lists' placement requests, and its
    /// points per physical pixel.
    #[cfg(exact_native)]
    pub(super) places_lists: Option<f64>,
    #[cfg(all(exact_native, not(exact_core_no_std)))]
    pub(super) dialogs: dialogs::DialogState,
    /// Opt-in row-pair matcher callback installed only by Apple list sessions (`LLP 1251.000`, P9).
    #[cfg(not(target_os = "android"))]
    pub(super) row_pairs: Option<RowPairConfig>,
}

impl<const SELECT: u32> PublicationState<SELECT> {
    pub(super) fn new(scene: Scene, generation: u32, sites: publication::Sites<SELECT>) -> Self {
        Self {
            scene,
            generation,
            sites,
            numbers: Default::default(),
            last: None,
            #[cfg(not(exact_core_no_std))]
            frame_epoch: None,
            entries: Default::default(),
            covered: Default::default(),
            #[cfg(exact_native)]
            covered_headers: Default::default(),
            status: Default::default(),
            #[cfg(exact_native)]
            held: (0, 0),
            #[cfg(exact_native)]
            native_decision: exact_scene::NativeDecision::default(),
            #[cfg(exact_native)]
            key_receiver_installed: false,
            #[cfg(exact_native)]
            scroll_live: false,
            #[cfg(exact_native)]
            places_lists: None,
            #[cfg(all(exact_native, not(exact_core_no_std)))]
            dialogs: dialogs::DialogState::default(),
            #[cfg(not(target_os = "android"))]
            row_pairs: None,
        }
    }

    pub(super) fn forget_frames(&mut self) {
        #[cfg(not(exact_core_no_std))]
        {
            self.frame_epoch = None;
        }
    }

    /// Whether the pending delta alone can build the revision.
    pub(super) fn delta_allowed(&self, allowed: bool, #[cfg(test)] seed: Seed) -> bool {
        #[cfg(test)]
        let allowed = allowed && seed != Seed::FullProjection;
        #[cfg(exact_native)]
        if self.sites.snap || self.sites.reorder {
            return false;
        }
        allowed && !self.status.recovering()
    }

    // Every routed product keeps the published node-to-visit index. The
    // live navigation key may already describe the next projection.
    pub(super) fn owner_modal_route(
        &self,
        scene: &exact_scene::Snapshot,
        node: u32,
        #[cfg(all(test, not(exact_native)))] reads: &core::cell::Cell<u64>,
    ) -> Option<u32> {
        let entries = scene.rows::<exact_scene::Entry>();
        let matches = |entry: &exact_scene::Entry| {
            #[cfg(all(test, not(exact_native)))]
            reads.set(reads.get() + 1);
            entry.node == node
                && entry.modal_group != 0
                && entry.presentation != exact_scene::Presentation::FullScreen as u32
        };
        let Some(published) = &self.last else {
            // A design replacement can discard the index before the next publication.
            return entries
                .values()
                .find(|(entry, _)| matches(entry))
                .map(|(entry, _)| entry.route);
        };
        let (visit, _) = published.keyed.nodes.get(&node)?;
        let (entry, _) = entries.get(visit)?;
        // Several nodes can declare the same key. Only one hosts the visit.
        matches(entry).then_some(entry.route)
    }

    pub(super) fn is_active_modal_slot(
        &self,
        reader: Option<&exact_core::scene_delta::ReaderProjection>,
        slot: exact_core::SlotId,
    ) -> bool {
        if let Some(node) = self.numbers.held(slot) {
            if self.last.as_ref().is_some_and(|p| {
                p.tables.sides.entries.values().any(|(e, _)| {
                    e.node == node
                        && (e.modal_group != 0
                            || e.presentation == exact_scene::Presentation::Sheet as u32)
                })
            }) {
                return true;
            }
        }
        if let Some(row) = reader.and_then(|r| r.get(slot)) {
            if let Ok(Some(key)) = row
                .properties
                .owned(exact_core::scene_delta::StringProperty::NavigationKey)
            {
                if let Ok(visit) = key.parse::<u64>() {
                    if let Some((e, _)) = self.entries.rows.get(&visit) {
                        if e.modal_group != 0
                            || e.presentation == exact_scene::Presentation::Sheet as u32
                        {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    pub(super) fn slot_inert(
        &self,
        reader: &exact_core::scene_delta::ReaderProjection,
        slot: exact_core::SlotId,
    ) -> bool {
        if SELECT & exact_core_plan::CARRIED == 0 {
            return false;
        }
        let inert = exact_core_plan::vocab::PropId::Inert as u16;
        let mut cur = Some(slot);
        while let Some(id) = cur {
            let Some(row) = reader.get(id) else {
                break;
            };
            if row.properties.flag(inert) == Some(true) {
                return true;
            }
            if self.is_active_modal_slot(Some(reader), id) {
                return false;
            }
            cur = row.layout.and_then(|l| l.parent);
        }
        false
    }

    pub(super) fn slot_disabled(
        &self,
        reader: &exact_core::scene_delta::ReaderProjection,
        slot: exact_core::SlotId,
    ) -> bool {
        if SELECT & exact_core_plan::CARRIED == 0 {
            return false;
        }
        let disabled = exact_core_plan::vocab::PropId::Disabled as u16;
        reader
            .get(slot)
            .is_some_and(|r| r.properties.flag(disabled) == Some(true))
    }

    /// Classify the pending core delta for both native and non-native revision builders.
    #[allow(clippy::type_complexity)]
    pub(super) fn pending_projection<const EDITS: bool>(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        numbers: &exact_core::scene_names::NodeNumbers,
        based: bool,
    ) -> (
        Option<exact_core::scene_delta::PendingChange>,
        bool,
        Option<Vec<(exact_core::SlotId, stacking::Inputs)>>,
    ) {
        let change = based
            .then(|| match EDITS {
                true => core.pending_change(),
                false => {
                    core.pending_updates()
                        .map(|updated| exact_core::scene_delta::PendingChange {
                            updated,
                            ..Default::default()
                        })
                }
            })
            .flatten();
        let keyed = |row: &exact_core::scene_delta::TextNode| {
            let held = numbers.held(row.id);
            let last = self.last.as_ref();
            publication::navigates(row)
                || held.is_some_and(|n| last.is_some_and(|l| l.keyed.holds(n)))
        };
        let structural = EDITS
            && change.as_ref().is_some_and(|c| {
                !(c.created.is_empty() && c.removed.is_empty() && c.parents.is_empty())
                    || self.status.routed()
                    || (self.sites.back_guards
                        && !self.entries.rows.is_empty()
                        && c.updated.iter().any(|r| {
                            r.properties
                                .string(exact_core::scene_delta::StringProperty::Id)
                                .is_some()
                                || r.properties
                                    .string(exact_core::scene_delta::StringProperty::NavigationBack)
                                    .is_some()
                        }))
                    || c.updated.iter().any(keyed)
            });
        let stacking = match (&change, &self.last) {
            (Some(c), Some(last)) if structural => {
                self.sites.structure_keeps_stacking(core, last, c, numbers)
            }
            _ => None,
        };
        (change, structural, stacking)
    }
}

/// Non-`no_std` call refusal log and settlement counters.
#[cfg(not(exact_core_no_std))]
#[derive(Default)]
pub(super) struct CallMetrics {
    pub(super) refusals: alloc::collections::BTreeMap<Ticket, String>,
    pub(super) keep_finished: core::cell::Cell<bool>,
    pub(super) settled: core::cell::Cell<usize>,
    pub(super) ticket_visits: core::cell::Cell<usize>,
}

#[cfg(not(exact_core_no_std))]
impl CallMetrics {
    pub(super) fn reset(&mut self) {
        self.refusals.clear();
        self.settled.set(0);
    }
}

/// Development and origin-provenance inspection state.
#[cfg(not(exact_core_no_std))]
#[derive(Default)]
pub(super) struct InspectionState {
    pub(super) sites: Option<sites::DevelopmentSites>,
    #[cfg(all(feature = "development", not(exact_core_product)))]
    pub(super) dev: Option<Box<development::DevState>>,
}

/// Test-only seeds and differential/coverage instrumentation.
#[cfg(test)]
#[derive(Default)]
pub(super) struct TestState {
    pub(super) policy_scans: core::cell::Cell<u32>,
    pub(super) seed: Seed,
    pub(super) check: Option<(usize, Vec<String>)>,
    /// Entries inspected for input coverage or a controller allocation.
    #[cfg(not(exact_native))]
    pub(super) entries_read: core::cell::Cell<u64>,
    /// The route declarations that coverage has read.
    #[cfg(not(exact_native))]
    pub(super) declarations_read: core::cell::Cell<u64>,
    /// As `check`, of each scroll's coverage.
    pub(super) coverage: core::cell::RefCell<Option<(usize, Vec<String>)>>,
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
