//! Selected Canvas 2D engine wrapper over [`CoreEngine`].
#![cfg(all(exact_canvas_draw, feature = "canvas-draw", not(exact_core_no_std)))]

pub use super::draw_records::CanvasBinding;
use super::draw_records::{CanvasKey, DrawRecords};
#[cfg(exact_app_calls)]
use super::draw_resources::Resources;
use super::*;
use std::collections::BTreeSet;

/// Inert until the owner commits the verified drawing release.
pub struct DrawingPresentation<const DATA: bool, const SELECT: u32> {
    session: u64,
    edit: exact_core_plan::presentation::literals::Edit,
    admitted: Admitted<DATA, SELECT>,
    sites: publication::Sites<SELECT>,
}

/// Authority for HTTP, app calls, or a Canvas 2D draw on [`CoreDrawing`].
#[derive(Clone, Debug)]
pub struct DrawingCapability(pub(super) Door);

#[derive(Clone, Debug)]
pub(super) enum Door {
    Ordinary(Capability, DrawStamp),
    Draw(DrawIdentity),
}

/// Select at build time from the plan's surface rows and the data module's drawer roster.
pub fn requires_draws(plan: &Plan, drawers: &[&str]) -> bool {
    plan.surfaces
        .iter()
        .any(|surface| drawers.contains(&plan.str(surface.name)))
}

struct SceneHead {
    header: exact_scene::Header,
    roots: Vec<Node>,
}

#[derive(Clone, Copy)]
struct PublicationStamp {
    outer: u64,
    inner: u64,
}

#[derive(Clone, Copy)]
struct Flight {
    stamp: PublicationStamp,
    scene: Option<Acknowledgement>,
}

pub struct CoreDrawing<
    const DATA: bool = true,
    const EDITS: bool = true,
    const ROUTES: bool = true,
    const SELECT: u32 = { u32::MAX },
> {
    core: CoreEngine<DATA, EDITS, ROUTES, SELECT>,
    drawers: BTreeSet<String>,
    incarnation: DrawIncarnation,
    scale: f64,
    platform_accent: Option<u32>,
    draws: DrawRecords,
    scene: Option<SceneHead>,
    issued: u64,
    shown: Option<PublicationStamp>,
    #[cfg(exact_native)]
    previous: Option<PublicationStamp>,
    flight: Option<Flight>,
    whole: bool,
    #[cfg(exact_app_calls)]
    resources: Resources,
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> core::ops::Deref
    for CoreDrawing<DATA, EDITS, ROUTES, SELECT>
{
    type Target = CoreEngine<DATA, EDITS, ROUTES, SELECT>;

    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> core::ops::DerefMut
    for CoreDrawing<DATA, EDITS, ROUTES, SELECT>
{
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}

fn check_scale(scale: f64) -> Result<(), String> {
    if !scale.is_finite() || scale <= 0. {
        return Err("supply a positive finite Canvas 2D scale".into());
    }
    Ok(())
}

fn draw_ticket(identity: &DrawIdentity) -> Ticket {
    u64::MAX - identity.version
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreDrawing<DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    /// Check the complete candidate without disturbing the current frame or its work.
    pub fn prepare_presentation(
        &self,
        plan: Plan,
    ) -> Result<DrawingPresentation<DATA, SELECT>, String> {
        let shared = exact_core_plan::PlanRef::new(plan);
        let admitted = Admitted::<DATA, SELECT>::new(shared.clone(), self.core.links)?;
        let sites = publication::Sites::new(shared.clone(), admitted.used(), self.core.links)?;
        let edit = exact_core_plan::presentation::literals::Edit::prepare::<SELECT>(
            self.core.plan.clone(),
            shared,
            self.core.links,
        )?;
        Ok(DrawingPresentation {
            session: self.core.session_id(),
            edit,
            admitted,
            sites,
        })
    }

    /// Retain service capabilities and retire every pre-edit drawing version.
    pub fn apply_presentation(
        &mut self,
        prepared: DrawingPresentation<DATA, SELECT>,
    ) -> Result<(), String> {
        let DrawingPresentation {
            session,
            edit,
            admitted,
            mut sites,
        } = prepared;
        if session != self.core.session_id() || self.flight.is_some() {
            return Err("Apply a drawing edit to its owner after the current frame.".into());
        }
        let core = &mut self.core;
        core.session
            .as_mut()
            .ok_or("Open the drawing first.")?
            .apply_presentation(edit, core.links, &core.view.sites.roots)?;
        sites.back_guards = core.view.sites.back_guards;
        sites.drawn_bars = core.view.sites.drawn_bars;
        #[cfg(exact_canvas_images)]
        {
            sites.portable_symbols = core.view.sites.portable_symbols;
        }
        sites.roots = core::mem::take(&mut core.view.sites.roots);
        core.plan = sites.plan.clone();
        core.admitted = admitted;
        core.view.sites = sites;
        core.view.last = None;
        core.view.status.changed(true);
        self.draws.rescale();
        self.committed_inputs();
        Ok(())
    }

    /// Replace the backing pixels without changing layout or withdrawing a frame in flight.
    pub fn set_backing_scale(&mut self, scale: f64) -> Result<(), String> {
        check_scale(scale)?;
        if self.scale != scale {
            self.scale = scale;
            self.draws.rescale();
        }
        Ok(())
    }

    /// Borrow the underlying [`CoreEngine`] (matches `Drawing::calling`).
    pub fn calling(&self) -> &CoreEngine<DATA, EDITS, ROUTES, SELECT> {
        &self.core
    }

    /// Attach the Canvas 2D draw door before boot for a plan naming at least one drawer.
    pub fn new(
        core: CoreEngine<DATA, EDITS, ROUTES, SELECT>,
        incarnation: DrawIncarnation,
        drawers: &[&str],
        scale: f64,
    ) -> Result<Self, String> {
        if core.view.scene.session() != incarnation.session() {
            return Err(
                "take the drawing incarnation from the session that owns this engine".into(),
            );
        }
        if core.session.is_some() || !requires_draws(&core.plan, drawers) {
            return Err(
                "select Canvas 2D before boot, for a plan that names a registered drawer".into(),
            );
        }
        check_scale(scale)?;
        #[cfg(exact_app_calls)]
        let resources = Resources::new(&core.plan, drawers);
        Ok(Self {
            core,
            drawers: drawers.iter().map(|name| (*name).to_owned()).collect(),
            incarnation,
            scale,
            platform_accent: None,
            draws: DrawRecords::default(),
            scene: None,
            issued: 0,
            shown: None,
            #[cfg(exact_native)]
            previous: None,
            flight: None,
            whole: false,
            #[cfg(exact_app_calls)]
            resources,
        })
    }

    /// Follow the window's appearance unless the app asks for a scheme.
    pub fn set_platform_dark(&mut self, dark: bool) -> Result<bool, String> {
        self.set_platform_appearance(dark, self.platform_accent)
    }

    /// The desktop accent is read by views that reset their accent to auto.
    pub fn set_platform_appearance(
        &mut self,
        dark: bool,
        accent: Option<u32>,
    ) -> Result<bool, String> {
        let changed = self.core.set_platform_dark(dark) || self.platform_accent != accent;
        self.platform_accent = accent;
        if changed {
            self.committed_inputs();
        }
        Ok(changed)
    }

    pub fn draw_surface(&self, node: Node) -> Option<&str> {
        self.draws.surface_by_node(node)
    }

    pub fn draw_queue_room(&mut self, room: usize) {
        self.draws.queue_room(room);
    }

    #[cfg(exact_canvas_images)]
    pub fn waiting_on_canvas_mount(&self) -> bool {
        self.draws.mounting() && self.core.has_image_nodes()
    }

    pub fn drawing_only(&self) -> bool {
        self.flight.is_some_and(|flight| flight.scene.is_none())
    }

    /// Terminal image sizes describe the acknowledged drawing revision.
    /// A draw alone can advance it without changing the core scene.
    pub fn terminal_image_sizes(&mut self, sizes: &[exact_image_api::ImageSize]) -> Verdict {
        let Some(shown) = self.shown else {
            return Verdict::Dropped;
        };
        if sizes.iter().any(|size| size.revision != shown.outer) {
            return Verdict::Dropped;
        }
        let verdict = self.core.image_sizes_for_scene(
            self.core.view.scene.session(),
            shown.outer,
            self.scene_generation(),
            sizes,
        );
        if verdict == Verdict::Accepted {
            self.committed_inputs();
        }
        verdict
    }

    #[cfg(exact_canvas_images)]
    pub fn image_sizes(
        &mut self,
        snapshot: &exact_scene::Snapshot,
        sizes: &[exact_scene::NaturalImageSize],
        arena: &[u8],
    ) -> Verdict {
        let Some(shown) = self.shown else {
            return Verdict::Dropped;
        };
        if snapshot.header.session != self.core.view.scene.session() {
            return Verdict::WrongSession;
        }
        if snapshot.header.revision != shown.outer {
            return Verdict::Dropped;
        }
        let verdict = self.core.image_sizes_raw(snapshot, sizes, arena);
        if verdict == Verdict::Accepted {
            self.committed_inputs();
        }
        verdict
    }

    #[cfg(exact_native)]
    pub fn acknowledge_canvas_dialogs(
        &mut self,
        shown: &CanvasAcknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        self.settle_canvas(shown, |core, stamp| core.acknowledge_dialogs(stamp))
    }

    #[cfg(exact_native)]
    #[doc(hidden)]
    pub fn finish_journal_replay(&mut self) -> bool {
        if !self.core.finish_journal_replay() {
            return false;
        }
        self.flight = None;
        self.shown = None;
        self.previous = None;
        self.draws.repaint();
        true
    }

    fn scene_generation(&self) -> u32 {
        #[cfg(exact_native)]
        if let Some(scene) = &self.scene {
            return scene.header.generation;
        }
        1
    }

    fn check_ack(&self, shown: Acknowledgement) -> Result<Flight, Verdict> {
        if shown.session != self.core.view.scene.session() {
            return Err(Verdict::WrongSession);
        }
        if shown.generation != self.scene_generation() {
            return Err(Verdict::StaleGeneration);
        }
        self.flight
            .filter(|flight| shown.revision == flight.stamp.outer)
            .ok_or(Verdict::OutOfOrder)
    }

    fn settle_canvas<T: Default>(
        &mut self,
        shown: &CanvasAcknowledgement,
        settle: impl FnOnce(
            &mut CoreEngine<DATA, EDITS, ROUTES, SELECT>,
            Acknowledgement,
        ) -> Result<T, Verdict>,
    ) -> Result<T, Verdict> {
        let shown = shown.for_incarnation(&self.incarnation)?;
        if shown.session == self.core.view.scene.session()
            && shown.generation == self.scene_generation()
            && self
                .shown
                .is_some_and(|stamp| shown.revision == stamp.outer)
        {
            return Ok(T::default());
        }
        let flight = self.check_ack(shown)?;
        let result = flight
            .scene
            .map_or_else(|| Ok(T::default()), |scene| settle(&mut self.core, scene))?;
        self.flight = None;
        #[cfg(exact_native)]
        {
            self.previous = self.shown;
        }
        self.shown = Some(flight.stamp);
        Ok(result)
    }

    fn bindings(&self, names: &BTreeSet<String>) -> Vec<CanvasBinding> {
        let Some(session) = self.core.session.as_ref() else {
            return Vec::new();
        };
        let evaluated = session.evaluate_canvas_surfaces(&self.core.view.sites.roots, names);
        let reader = session.reader();
        let mut live = Vec::with_capacity(evaluated.len());
        for (slot, name, names, values) in evaluated {
            if let Some(node) = self
                .core
                .view
                .numbers
                .held(slot)
                .or_else(|| reader.number(slot))
            {
                let Some(generation) = self.core.node_generation(node) else {
                    continue;
                };
                live.push(CanvasBinding {
                    node,
                    generation,
                    name,
                    names,
                    values,
                });
            }
        }
        live
    }

    fn committed_inputs(&mut self) {
        let Some(session) = self.core.session.as_ref() else {
            return;
        };
        let now_ms = session.now();
        let live = self.bindings(&self.drawers);
        self.draws.observe(live, now_ms);
        #[cfg(exact_app_calls)]
        self.draws.wake(std::mem::take(&mut self.resources.ready));
    }

    fn drawing_inputs_for(
        engine: &CoreEngine<DATA, EDITS, ROUTES, SELECT>,
        key: CanvasKey,
        system_accent: Option<u32>,
    ) -> Option<(DrawBox, DrawEnvironment)> {
        let session = engine.session.as_ref()?;
        let slot = session.shown_target(&engine.view.numbers, key.0, key.1)?;
        let core = session.core();
        let row = session.reader().get(slot)?;
        let layout = row.layout?;
        let [_, _, width, height] = core.host_frame(&row);
        let content = DrawBox {
            x: 0.,
            y: 0.,
            width,
            height,
        };
        use exact_core_plan::paint::ScopeColor;
        let role = layout.text.role_ink()
            && engine.links.style_column == Some(exact_core_plan::StyleColumn::Neutral);
        let mut scheme = None;
        let mut accent = ScopeColor::Inherit;
        let styles = session.style_reader();
        if styles.has_canvas_colour_scopes() && (layout.text.paired_ink() || role) {
            // Read the current ancestors here as well as when issuing the request.
            // A style-only turn can retire a reply before the next scene is taken.
            let mut at = Some(slot);
            while let Some(id) = at {
                let ancestor = session.reader().get(id)?;
                let [_, _, w, h] = core.host_frame(&ancestor);
                if let Some(scope) = engine
                    .view
                    .sites
                    .site(core, id)
                    .and_then(|(_, site)| styles.paint(site.declaration, &ancestor, [w, h]))
                    .and_then(|paint| paint.colour_scope())
                {
                    scheme = scheme.or(scope.dark);
                    if accent == ScopeColor::Inherit {
                        accent = scope.accent;
                    }
                    if scheme.is_some() && (!role || accent != ScopeColor::Inherit) {
                        break;
                    }
                }
                at = ancestor.layout.and_then(|l| l.parent);
            }
        }
        let dark = scheme.unwrap_or_else(|| engine.platform_dark());
        let colour = if role {
            #[cfg(any(target_os = "ios", exact_no_scene_colours))]
            {
                let _ = system_accent;
                None
            }
            #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
            {
                let accent = match accent {
                    ScopeColor::Pair(pair) => Some(pair[usize::from(dark)]),
                    ScopeColor::Auto => system_accent,
                    ScopeColor::Inherit => None,
                };
                let role = exact_scene::ColourRole::of(layout.color)?;
                TerminalCompanion::neutral_role(role, dark, accent).map(u32::to_be_bytes)
            }
        } else if layout.text.paired_ink() {
            let rgba = if dark { layout.dark } else { layout.color };
            Some(rgba.to_be_bytes())
        } else if layout.text.colour() {
            Some(layout.color.to_be_bytes())
        } else {
            None
        };
        let p3 = engine
            .view
            .sites
            .site(core, slot)
            .and_then(|(_, site)| engine.plan.nodes.get(site.declaration as usize))
            .is_some_and(|node| {
                node.bindings.iter().any(|b_id| {
                    let b = engine.plan.binding(b_id);
                    if b.kind != exact_plan::BindingKind::Prop
                        || b.id != exact_core_plan::vocab::PropId::ColorSpace as u16
                    {
                        return false;
                    }
                    let [op, b0, b1, b2, b3, ret] =
                        engine.plan.read_code(engine.plan.code(b.expr)).0
                    else {
                        return false;
                    };
                    *op == exact_plan::Opcode::Str as u8
                        && *ret == exact_plan::Opcode::Return as u8
                        && engine
                            .plan
                            .str(exact_plan::StrId(u32::from_le_bytes([*b0, *b1, *b2, *b3])))
                            == "display-p3"
                })
            });
        let environment = DrawEnvironment {
            current_color: colour,
            rtl: layout.direction == exact_core_plan::Direction::Rtl,
            p3,
        };
        Some((content, environment))
    }

    fn refresh(&mut self) {
        if self.core.session.is_none() {
            return;
        }
        self.committed_inputs();
        let core = &self.core;
        self.draws.laid_out(core.platform_dark(), |key| {
            Self::drawing_inputs_for(core, key, self.platform_accent)
        });
    }

    fn draw_reply(&mut self, identity: &DrawIdentity, reply: Reply) -> Verdict {
        let ticket = draw_ticket(identity);
        if identity.session != self.core.view.scene.session() {
            return self
                .core
                .record_external_delivery(ticket, Verdict::WrongSession);
        }
        if identity.incarnation != *self.incarnation.stamp() {
            return self
                .core
                .record_external_delivery(ticket, Verdict::StaleGeneration);
        }
        let key = (identity.node, identity.generation);
        if let Err(verdict) = self.draws.check(key, identity.version) {
            return self.core.record_external_delivery(ticket, verdict);
        }
        let inputs = Self::drawing_inputs_for(&self.core, key, self.platform_accent);
        if let Err(verdict) = self.draws.check_layout(key, inputs) {
            return self.core.record_external_delivery(ticket, verdict);
        }
        #[cfg(exact_app_calls)]
        if let Err(verdict) = self.draws.check_resources(key, &self.resources) {
            return self.core.record_external_delivery(ticket, verdict);
        }
        let verdict = self.draws.deliver_checked(key, reply);
        self.core.record_external_delivery(ticket, verdict)
    }

    fn update_viewport(
        &mut self,
        update: impl FnOnce(&mut CoreEngine<DATA, EDITS, ROUTES, SELECT>) -> Verdict,
    ) -> Verdict {
        if let Err(verdict) = self.drain_events() {
            return verdict;
        }
        let verdict = update(&mut self.core);
        if verdict == Verdict::Accepted {
            self.committed_inputs();
        }
        verdict
    }

    fn drain_events(&mut self) -> Result<(), Verdict> {
        loop {
            let verdict = self.run();
            if verdict == Verdict::Idle {
                return Ok(());
            }
            if matches!(
                verdict,
                Verdict::Suspended | Verdict::QueueFull | Verdict::CommitRefused
            ) {
                return Err(verdict);
            }
        }
    }

    #[cfg(debug_assertions)]
    pub fn draw_counts(&self) -> [usize; 7] {
        self.draws.counts
    }

    #[cfg(debug_assertions)]
    pub fn draw_visits(&self) -> [usize; 3] {
        self.draws.visits
    }

    #[cfg(debug_assertions)]
    pub fn seed_retained_draw_scan(&mut self) {
        self.draws.seed_scan = true;
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> Engine
    for CoreDrawing<DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    type Capability = DrawingCapability;

    fn info(capability: &Self::Capability) -> CapabilityInfo {
        match &capability.0 {
            Door::Ordinary(cap, _) => CoreEngine::<DATA, EDITS, ROUTES, SELECT>::info(cap),
            Door::Draw(identity) => CapabilityInfo {
                ticket: draw_ticket(identity),
                session: identity.session,
                generation: u64::from(identity.generation),
                owner: u64::from(identity.node),
                kind: exact_engine_api::Kind::OneShot,
            },
        }
    }

    fn post(&mut self, event: Event) -> Verdict {
        self.core.post(event)
    }

    fn post_worker(&mut self, event: Event, arrival: Option<Arrival>) -> Result<Verdict, Event> {
        self.core.post_worker(event, arrival)
    }

    fn run(&mut self) -> Verdict {
        let translate = |outer: u64| {
            self.shown
                .filter(|s| s.outer == outer)
                .or_else(|| self.flight.map(|f| f.stamp).filter(|s| s.outer == outer))
                .map(|s| s.inner)
        };
        let session = self.core.view.scene.session();
        let generation = self.scene_generation();
        if let Some(front) = self.core.queue.front_mut() {
            match &mut front.event {
                Event::Shown {
                    revision, input, ..
                } => {
                    let inner = translate(*revision);
                    #[cfg(exact_native)]
                    let inner = if let Event::Submit { target } = input.as_mut() {
                        // Text and Return can share a stamp even after the host displays the text.
                        let previous = self.previous.filter(|s| s.outer == *revision);
                        let stamp = inner.or_else(|| previous.map(|s| s.inner));
                        let Some(inner) = stamp.filter(|_| target.revision == *revision) else {
                            self.core.queue.pop_front();
                            #[cfg(exact_back_fence_active)]
                            let _ = self.core.advance_back_fence_on_pop();
                            return Verdict::Dropped;
                        };
                        target.revision = inner;
                        Some(inner)
                    } else {
                        inner
                    };
                    if let Some(inner) = inner {
                        *revision = inner;
                        #[cfg(exact_native)]
                        if let Event::Native { target, .. } = input.as_mut() {
                            if translate(target.revision) == Some(inner) {
                                target.revision = inner;
                            }
                        }
                    }
                }
                Event::Observed { record, .. }
                    if record.session == session && record.generation == generation =>
                {
                    if let Some(inner) = translate(record.revision) {
                        record.revision = inner;
                    }
                }
                #[cfg(exact_native)]
                Event::Native { target, .. } => {
                    if let Some(inner) = translate(target.revision) {
                        target.revision = inner;
                    }
                }
                _ => {}
            }
        }
        let verdict = self.core.run();
        if verdict == Verdict::Accepted {
            self.committed_inputs();
        }
        verdict
    }

    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        self.drain_events()?;
        self.core.sync(question)
    }

    fn deliver(&mut self, capability: &Self::Capability, reply: Reply) -> Verdict {
        match &capability.0 {
            Door::Draw(identity) => self.draw_reply(identity, reply),
            Door::Ordinary(cap, incarnation) => {
                if cap.info().session == self.core.view.scene.session()
                    && incarnation != self.incarnation.stamp()
                {
                    return self
                        .core
                        .record_external_delivery(cap.info().ticket, Verdict::StaleGeneration);
                }
                let verdict = self.core.deliver(cap, reply);
                #[cfg(exact_app_calls)]
                self.resources.settled(cap.info().ticket);
                self.committed_inputs();
                verdict
            }
        }
    }

    fn take_work(&mut self) -> Vec<Work<Self::Capability>> {
        self.core
            .take_work()
            .into_iter()
            .map(|work| {
                #[cfg(exact_app_calls)]
                self.resources
                    .issued(work.capability.info().ticket, &work.target);
                Work {
                    capability: DrawingCapability(Door::Ordinary(
                        work.capability,
                        self.incarnation.stamp().clone(),
                    )),
                    target: work.target,
                    method: work.method,
                    url: work.url,
                    headers: work.headers,
                    body: work.body,
                    forced: work.forced,
                    cacheable: work.cacheable,
                }
            })
            .collect()
    }

    fn take_cancelled(&mut self) -> Vec<Ticket> {
        let cancelled = self.core.take_cancelled();
        #[cfg(exact_app_calls)]
        if !cancelled.is_empty() {
            for &ticket in &cancelled {
                self.resources.settled(ticket);
            }
            self.draws.wake(std::mem::take(&mut self.resources.ready));
        }
        cancelled
    }

    fn resize(&mut self, viewport: Viewport) -> Verdict {
        self.update_viewport(|core| core.resize(viewport))
    }

    fn acknowledge(&mut self, _: Acknowledgement) -> Verdict {
        Verdict::StaleGeneration
    }

    fn refuse(&mut self, _: Acknowledgement) -> Verdict {
        Verdict::StaleGeneration
    }

    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        Err(
            "take the Canvas 2D engine's scene and drawings together with take_canvas_revision"
                .into(),
        )
    }

    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        let canonical = self.core.open(url)?;
        self.committed_inputs();
        Ok(canonical)
    }

    fn url(&self) -> String {
        self.core.url()
    }

    fn turns(&self, from: u64) -> Vec<Turn> {
        self.core.turns(from)
    }

    fn next_turn_index(&self) -> u64 {
        self.core.next_turn_index()
    }

    fn forget_turns(&mut self, before: u64) {
        self.core.forget_turns(before);
    }
}

#[cfg(exact_native)]
impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> InsetViewport
    for CoreDrawing<DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    fn resize_with_insets(&mut self, viewport: Viewport, insets: SafeAreaInsets) -> Verdict {
        self.update_viewport(|core| core.resize_with_insets(viewport, insets))
    }

    fn resize_with_window_insets(
        &mut self,
        viewport: Viewport,
        insets: SafeAreaInsets,
        window: exact_engine_api::WindowInsets,
    ) -> Verdict {
        self.update_viewport(|core| core.resize_with_window_insets(viewport, insets, window))
    }
}

#[cfg(exact_native)]
impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    exact_engine_api::EnvViewport for CoreDrawing<DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    fn resize_with_sample(&mut self, sample: exact_engine_api::ViewportSample) -> Verdict {
        self.resize_placed(sample, 0.)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreDrawing<DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    /// Apply native placement before drawing the committed frame.
    pub fn resize_placed(&mut self, sample: exact_engine_api::ViewportSample, gap: f32) -> Verdict {
        self.update_viewport(|core| core.resize_placed(sample, gap))
    }

    pub fn resize_placed_chain(
        &mut self,
        sample: exact_engine_api::ViewportSample,
        gap: f32,
        bands: &[exact_core_plan::NativeBand],
    ) -> Verdict {
        self.update_viewport(|core| core.resize_placed_chain(sample, gap, bands))
    }

    pub fn keyboard_settled(&mut self, height: f32) -> Verdict {
        self.update_viewport(|core| core.keyboard_settled(height))
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> Draws
    for CoreDrawing<DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    fn take_draws(&mut self) -> Result<Vec<DrawRequest<Self::Capability>>, String> {
        self.refresh();
        let Some(session) = &self.core.session else {
            return Ok(vec![]);
        };
        self.draws.take(
            self.core.view.scene.session(),
            self.incarnation.stamp(),
            self.scale,
            session.now(),
            #[cfg(exact_app_calls)]
            &self.resources,
        )
    }

    fn take_draw_retirements(&mut self) -> Vec<u64> {
        self.draws.retirements()
    }

    fn draw_failure(&self, node: Node) -> Option<&DrawFailure> {
        self.draws.failure_by_node(node)
    }

    fn acknowledge_canvas(&mut self, shown: &CanvasAcknowledgement) -> Verdict {
        self.settle_canvas(shown, |core, stamp| match core.acknowledge(stamp) {
            Verdict::Accepted => Ok(()),
            v => Err(v),
        })
        .map_or_else(|verdict| verdict, |()| Verdict::Accepted)
    }

    fn refuse_canvas(&mut self, shown: &CanvasAcknowledgement) -> Verdict {
        let shown = match shown.for_incarnation(&self.incarnation) {
            Ok(shown) => shown,
            Err(verdict) => return verdict,
        };
        let flight = match self.check_ack(shown) {
            Ok(flight) => flight,
            Err(verdict) => return verdict,
        };
        if let Some(scene) = flight.scene {
            let verdict = self.core.refuse(scene);
            if verdict != Verdict::Accepted {
                return verdict;
            }
        } else {
            self.whole = true;
        }
        self.flight = None;
        self.draws.repaint();
        Verdict::Accepted
    }

    fn take_canvas_revision(&mut self) -> Result<Option<CanvasPublication>, String> {
        self.publish_canvas(false, Engine::take_revision)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreDrawing<DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    /// Keep the sparse display metadata in step with the outer canvas revision.
    /// Pass the last companion back on each call, including after a drawing-only frame.
    pub fn take_canvas_with_display(
        &mut self,
        display: &mut TerminalCompanion,
    ) -> Result<Option<CanvasPublication>, String> {
        self.publish_display(display, false)
    }

    /// Publish mounted surfaces managed by the host alongside the display and draw lists.
    /// Pass the same provider names and last bindings from the first frame onward.
    /// Resolve child IDs and generations from this publication's scene after applying it.
    pub fn take_canvas_with_bindings(
        &mut self,
        display: &mut TerminalCompanion,
        providers: &BTreeSet<String>,
        bindings: &mut Vec<CanvasBinding>,
    ) -> Result<Option<CanvasPublication>, String> {
        if self.flight.is_some() {
            return Ok(None);
        }
        if !providers.is_disjoint(&self.drawers) {
            return Err("a canvas surface cannot have both a drawer and a host provider".into());
        }
        let next = self.bindings(providers);
        let frame = self.publish_display(display, next != *bindings)?;
        if frame.is_some() {
            *bindings = next;
        }
        Ok(frame)
    }

    fn publish_display(
        &mut self,
        display: &mut TerminalCompanion,
        bindings_changed: bool,
    ) -> Result<Option<CanvasPublication>, String> {
        let whole = self.whole;
        let frame = self.publish_canvas(bindings_changed, |core| {
            Ok(core
                .take_revision_with_display(Some(display))?
                .map(|(scene, next)| {
                    *display = next;
                    scene
                }))
        })?;
        if let Some(frame) = &frame {
            let revision = frame.scene.header.revision;
            if whole {
                *display = self.core.extract_terminal_companion::<true>(revision);
            } else {
                display.revision = revision;
            }
        }
        Ok(frame)
    }

    fn publish_canvas(
        &mut self,
        bindings_changed: bool,
        take: impl FnOnce(
            &mut CoreEngine<DATA, EDITS, ROUTES, SELECT>,
        ) -> Result<Option<Revision>, String>,
    ) -> Result<Option<CanvasPublication>, String> {
        if self.flight.is_some() {
            return Ok(None);
        }
        self.refresh();
        if self.draws.waiting_for_scale() {
            return Ok(None);
        }
        #[cfg(exact_canvas_images)]
        if self.waiting_on_canvas_mount() {
            return Ok(None);
        }
        let revision = self
            .issued
            .checked_add(1)
            .ok_or("canvas revisions exhausted; reopen the session")?;
        let (mut scene, scene_ack) = if self.whole {
            if let Some(scene) = self.core.take_whole_revision()? {
                let h = scene.header;
                self.scene = Some(SceneHead {
                    header: h,
                    roots: scene.children[..h.roots as usize].to_vec(),
                });
                let ack = Acknowledgement::new(h.session, h.revision, h.generation);
                (scene, Some(ack))
            } else {
                let tables = self
                    .core
                    .project_tables()?
                    .ok_or("open the app before republishing")?;
                let Some(scene) =
                    exact_scene::Producer::new(self.core.view.scene.session(), 1)?.next(tables)?
                else {
                    return Ok(None);
                };
                (scene, None)
            }
        } else {
            let core = take(&mut self.core)?;
            let scene_ack = core.as_ref().map(|scene| {
                let h = scene.header;
                self.scene = Some(SceneHead {
                    header: h,
                    roots: scene.children[..h.roots as usize].to_vec(),
                });
                Acknowledgement::new(h.session, h.revision, h.generation)
            });
            let scene = match core {
                Some(scene) => scene,
                None if bindings_changed || self.draws.ready() => {
                    let last = self
                        .scene
                        .as_ref()
                        .ok_or("publish the canvas nodes before their lists")?;
                    Revision {
                        header: exact_scene::Header {
                            whole: 0,
                            tables: 0,
                            ..last.header
                        },
                        children: last.roots.clone(),
                        ..Revision::default()
                    }
                }
                None => return Ok(None),
            };
            (scene, scene_ack)
        };
        self.whole = false;
        scene.header.revision = revision;
        scene.header.generation = self.scene_generation();
        if scene.header.whole == 0 {
            scene.header.base = self.shown.map_or(0, |stamp| stamp.outer);
        }
        let drawings = self.draws.publish(
            self.core.view.scene.session(),
            self.incarnation.stamp(),
            self.scale,
            revision,
        );
        self.issued = revision;
        let inner = self
            .scene
            .as_ref()
            .expect("published the core scene")
            .header
            .revision;
        self.flight = Some(Flight {
            stamp: PublicationStamp {
                outer: revision,
                inner,
            },
            scene: scene_ack,
        });
        let h = scene.header;
        Ok(Some(CanvasPublication {
            scene,
            drawings,
            acknowledgement: CanvasAcknowledgement::new(
                &self.incarnation,
                Acknowledgement::new(h.session, h.revision, h.generation),
            ),
        }))
    }
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32> Calls
    for CoreDrawing<true, EDITS, ROUTES, SELECT>
{
    fn take_calls(&mut self) -> Vec<Call<Self::Capability>> {
        self.core
            .take_calls()
            .into_iter()
            .map(|call| {
                #[cfg(exact_app_calls)]
                self.resources
                    .issued(call.capability.info().ticket, &call.target);
                Call {
                    capability: DrawingCapability(Door::Ordinary(
                        call.capability,
                        self.incarnation.stamp().clone(),
                    )),
                    target: call.target,
                    source: call.source,
                    args: call.args,
                }
            })
            .collect()
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> Deadlines
    for CoreDrawing<DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    fn live_clock(&mut self, now_ms: Box<dyn FnMut() -> f64>) -> Verdict {
        self.core.live_clock(now_ms)
    }

    fn deadline(&self) -> Option<Deadline> {
        self.core.deadline()
    }

    fn armed_deadline(&mut self) -> Option<ArmedDeadline> {
        self.core.armed_deadline()
    }

    fn post_deadline(&mut self, arm: ArmedDeadline, now_ms: f64) -> Verdict {
        self.core.post_deadline(arm, now_ms)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> ShownInputs
    for CoreDrawing<DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    fn shown_identity(&mut self) -> ShownIdentity {
        self.core.shown_identity()
    }

    fn post_shown(
        &mut self,
        shown: ShownIdentity,
        revision: u64,
        generation: u32,
        input: impl Into<ShownInput>,
    ) -> Verdict {
        self.core.post_shown(shown, revision, generation, input)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    lifecycle::CoreLifecycle for CoreDrawing<DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    fn lifecycle_session(&self) -> u64 {
        self.core.session_id()
    }

    fn lifecycle_posted_len(&self) -> usize {
        self.core.posted_len()
    }

    fn lifecycle_clock_selected(&self) -> bool {
        self.core.clock_selected()
    }

    fn lifecycle_queued_wake_owner(&self) -> Option<u64> {
        self.core.queued_wake_owner()
    }

    fn lifecycle_turns_from_mut(&mut self, from: u64) -> &mut [Turn] {
        self.core.turns_from_mut(from)
    }

    fn apply_posted_viewport(&mut self, viewport: Viewport) -> Verdict {
        let verdict = self.core.resize_viewport_posted(viewport);
        if verdict == Verdict::Accepted {
            self.committed_inputs();
        }
        verdict
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> Draws
    for Lifecycle<CoreDrawing<DATA, EDITS, ROUTES, SELECT>>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    fn take_draws(&mut self) -> Result<Vec<DrawRequest<Self::Capability>>, String> {
        if self.is_suspended() {
            return Ok(Vec::new());
        }
        self.engine_mut().take_draws()
    }

    fn take_draw_retirements(&mut self) -> Vec<u64> {
        self.engine_mut().take_draw_retirements()
    }

    fn draw_failure(&self, node: Node) -> Option<&DrawFailure> {
        self.engine().draw_failure(node)
    }

    fn take_canvas_revision(&mut self) -> Result<Option<CanvasPublication>, String> {
        self.engine_mut().take_canvas_revision()
    }

    fn acknowledge_canvas(&mut self, shown: &CanvasAcknowledgement) -> Verdict {
        let verdict = self.engine_mut().acknowledge_canvas(shown);
        if verdict == Verdict::Accepted {
            self.mark_presented();
        }
        verdict
    }

    fn refuse_canvas(&mut self, shown: &CanvasAcknowledgement) -> Verdict {
        self.engine_mut().refuse_canvas(shown)
    }
}

#[cfg(exact_native)]
impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    Lifecycle<CoreDrawing<DATA, EDITS, ROUTES, SELECT>>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    pub fn acknowledge_canvas_dialogs(
        &mut self,
        shown: &CanvasAcknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        let commands = self.engine_mut().acknowledge_canvas_dialogs(shown)?;
        self.mark_presented();
        Ok(commands)
    }
}

#[cfg(all(test, exact_app_calls))]
mod tests {
    use super::*;
    use exact_engine_api::{Calls, Draws, Engine, Event, Metrics, Reply, StyledPlatform, Viewport};

    struct Fixed;
    impl StyledPlatform for Fixed {
        fn measure(&self, _r: &exact_scene::text::Measurement<'_>) -> Metrics {
            Metrics::new(40.0, 16.0, 12.0)
        }
    }

    #[test]
    fn take_cancelled_settles_canvas_resource_and_wakes_draws() {
        let source = "\
type Reading = {
  value: number,
}
component App
  state k = 1
  resource r = readData(k) as shape Reading else empty()
  action bump
    k = k + 1
  view
    column width=200 height=200
      button \"Bump\" press=bump testId=\"bump\"
      canvas surface=chart(r.value) width=120 height=80
";
        let plan = contract::compile(source).unwrap();
        let core = CoreEngine::new(
            plan,
            1,
            HostInputs {
                viewport: Viewport {
                    width: 200.0,
                    height: 200.0,
                    font: 16.0,
                },
                platform: Box::new(Fixed),
                column: exact_core_plan::StyleColumn::Web,
            },
        )
        .unwrap();
        let mut session = exact_engine_api::DrawSession::new(1);
        let mut engine = CoreDrawing::new(core, session.advance(), &["chart"], 1.0).unwrap();
        engine.open("/").unwrap();
        let pub1 = engine
            .take_canvas_revision()
            .unwrap()
            .expect("initial canvas revision");
        assert_eq!(
            engine.acknowledge_canvas(&pub1.acknowledgement),
            Verdict::Accepted
        );

        // First call is issued: Canvas draw waits on resource `r` (pending == 1).
        let calls1 = engine.take_calls();
        assert_eq!(calls1.len(), 1);
        assert!(
            engine.take_draws().unwrap().is_empty(),
            "canvas must wait while resource `r` has an in-flight call"
        );

        // Change resource argument `k` to cancel the first call and issue a replacement.
        let Answered::Node(Some(btn)) = engine
            .sync(Question::Find {
                test_id: "bump".into(),
            })
            .unwrap()
        else {
            panic!("missing bump button");
        };
        assert_eq!(engine.post(Event::Press { node: btn }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let cancelled = engine.take_cancelled();
        assert_eq!(cancelled.len(), 1, "previous ticket must be cancelled");
        let calls2 = engine.take_calls();
        assert_eq!(calls2.len(), 1, "replacement call must be issued");
        assert!(
            engine.take_draws().unwrap().is_empty(),
            "canvas waits for the replacement call"
        );

        // Deliver only the replacement call (cancelled ticket needs no reply).
        assert_eq!(
            engine.deliver(
                &calls2[0].capability,
                Reply::Called(Ok(exact_plan::Value::record(vec![
                    exact_plan::Value::Number(42.0)
                ])
                .to_bytes()))
            ),
            Verdict::Accepted
        );
        let draws = engine.take_draws().unwrap();
        assert_eq!(
            draws.len(),
            1,
            "cancelled ticket must not wedge Canvas draws once replacement settles"
        );
        // Deliver draw list so a drawing-only revision publishes, then refuse it and trigger a
        // simultaneous core scene change before taking the next canvas revision.
        assert_eq!(
            engine.deliver(
                &draws[0].capability,
                Reply::Drawn(Ok(exact_engine_api::DrawList {
                    lists: Vec::new(),
                    wants_frame: false,
                }))
            ),
            Verdict::Accepted
        );
        let pub_draw = engine
            .take_canvas_revision()
            .unwrap()
            .expect("drawing-only revision");
        assert!(engine.drawing_only());
        let identity = &pub_draw.drawings[0].identity;
        let mounted = pub1
            .scene
            .nodes
            .iter()
            .find(|n| n.node == identity.node)
            .unwrap();
        assert_eq!(identity.generation, mounted.generation);
        assert!(mounted.y > 0.);
        let content = pub_draw.drawings[0].content;
        assert_eq!((content.x, content.y), (0., 0.));
        assert_eq!(
            (content.width, content.height),
            (mounted.width, mounted.height)
        );
        assert_eq!(
            engine.refuse_canvas(&pub_draw.acknowledgement),
            Verdict::Accepted
        );
        // Now trigger a core scene change while `self.whole == true`.
        assert_eq!(engine.post(Event::Press { node: btn }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let pub_whole = engine
            .take_canvas_revision()
            .unwrap()
            .expect("whole resync revision after refuse_canvas + core scene change");
        assert_eq!(
            pub_whole.scene.header.whole, 1,
            "refused drawing-only revision + core scene change must publish a whole revision"
        );
        assert_eq!(
            engine.acknowledge_canvas(&pub_whole.acknowledgement),
            Verdict::Accepted
        );
    }
}
