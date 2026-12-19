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

// Core methods reached through DerefMut can commit changes outside run().
#[derive(Clone, Copy, PartialEq)]
struct CoreStamp {
    plan: usize,
    clocks: (
        exact_core::journal::Revision,
        exact_core::journal::DedupStamp,
    ),
    epoch: u64,
    turn: u64,
    time: u64,
    font: u32,
    dark: bool,
    accent: Option<u32>,
    viewport: exact_core::layout_seam::Constraints,
    insets: [i32; 4],
}

#[derive(Default)]
struct ObserveCache {
    tracked: Vec<(exact_core::SlotId, u32, u32)>,
    arg_values: Vec<Option<exact_plan::Value>>,
    observed: Option<CoreStamp>,
    laid_out: bool,
}

struct SurfacePlanCache {
    canvas_decls: Vec<u32>,
    arg_dep_slots: Option<Vec<exact_plan::SlotsId>>,
}

impl SurfacePlanCache {
    fn new(plan: &Plan, drawers: &BTreeSet<String>) -> Self {
        use exact_core_plan::vocab::NodeType;
        let (mut canvas_decls, mut in_component) = (Vec::new(), false);
        for (idx, node) in plan.nodes.iter().enumerate() {
            if node.node_type != NodeType::Canvas as u8
                || !node
                    .surface
                    .is_some_and(|sid| drawers.contains(plan.str(plan.surface(sid).name)))
            {
                continue;
            }
            canvas_decls.push(idx as u32);
            let mut cur = Some(exact_plan::NodesId(idx as u32));
            while let Some(id) = cur.filter(|_| !in_component) {
                let n = plan.node(id);
                in_component |= n
                    .arm
                    .is_some_and(|a| plan.is_component_region(plan.arm(a).region));
                cur = n.parent;
            }
        }
        Self {
            canvas_decls,
            arg_dep_slots: Self::collect_arg_deps(plan, drawers, in_component),
        }
    }

    fn collect_arg_deps(
        plan: &Plan,
        drawers: &BTreeSet<String>,
        in_component: bool,
    ) -> Option<Vec<exact_plan::SlotsId>> {
        use exact_plan::{bytecode::instructions, Opcode as Op, SlotsId, Stdlib as S};
        let mut deps = Vec::new();
        let mut seen = BTreeSet::new();
        let mut stack: Vec<_> = plan
            .surfaces
            .iter()
            .filter(|s| drawers.contains(plan.str(s.name)))
            .flat_map(|s| s.args.iter().map(|id| plan.surface_arg(id).expr))
            .collect();
        while let Some(code) = stack.pop() {
            for op in instructions(&plan.code_at(code)) {
                let inst = op.ok()?;
                match inst.op {
                    Op::LoadSlot => {
                        let sid = SlotsId(inst.args[0] as u32);
                        if plan.slots.get(sid.0 as usize)?.owner.is_some() {
                            return None;
                        }
                        deps.push(sid);
                    }
                    Op::LoadDerive => {
                        let idx = inst.args[0] as usize;
                        let row = plan.derives.get(idx)?;
                        if in_component || row.owner.is_some() {
                            return None;
                        }
                        if seen.insert(idx) {
                            stack.push(row.body);
                        }
                    }
                    Op::Call => match S::from_wire(inst.args[0] as u8)? {
                        S::Length | S::IsEmpty | S::ToString | S::ToFixed => {}
                        S::Floor | S::Ceil | S::Round | S::Max | S::Min => {}
                        _ => return None,
                    },
                    Op::Number | Op::Bool | Op::Str | Op::None | Op::Unit | Op::Some => {}
                    Op::Field | Op::Record | Op::List | Op::Concat | Op::Return => {}
                    Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Neg | Op::Not => {}
                    Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge => {}
                    Op::Jump | Op::JumpIfFalse => {}
                    _ => return None,
                }
            }
        }
        deps.sort_unstable();
        deps.dedup();
        Some(deps)
    }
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
    surface_cache: SurfacePlanCache,
    observe: ObserveCache,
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
        let session = self.core.session_id();
        Ok(DrawingPresentation {
            session,
            edit,
            admitted,
            sites,
        })
    }

    /// Retain service capabilities and retire every pre-edit drawing version.
    pub fn apply_presentation(
        &mut self,
        mut prepared: DrawingPresentation<DATA, SELECT>,
    ) -> Result<(), String> {
        if prepared.session != self.core.session_id() || self.flight.is_some() {
            return Err("Apply a drawing edit to its owner after the current frame.".into());
        }
        let core = &mut self.core;
        core.session
            .as_mut()
            .ok_or("Open the drawing first.")?
            .apply_presentation(prepared.edit, core.links, &core.view.sites.roots)?;
        prepared.sites.back_guards = core.view.sites.back_guards;
        prepared.sites.drawn_bars = core.view.sites.drawn_bars;
        #[cfg(exact_canvas_images)]
        {
            prepared.sites.portable_symbols = core.view.sites.portable_symbols;
        }
        prepared.sites.roots = core::mem::take(&mut core.view.sites.roots);
        core.plan = prepared.sites.plan.clone();
        core.admitted = prepared.admitted;
        core.view.sites = prepared.sites;
        core.view.last = None;
        core.view.status.changed(true);
        self.surface_cache = SurfacePlanCache::new(&core.plan, &self.drawers);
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
        let drawers: BTreeSet<String> = drawers.iter().map(|&n| n.to_owned()).collect();
        let surface_cache = SurfacePlanCache::new(&core.plan, &drawers);
        Ok(Self {
            core,
            drawers,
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
            surface_cache,
            observe: ObserveCache::default(),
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

    fn after_verdict(&mut self, verdict: Verdict) -> Verdict {
        if verdict == Verdict::Accepted {
            self.committed_inputs();
        }
        verdict
    }

    /// Terminal image sizes describe the acknowledged drawing revision.
    /// A draw alone can advance it without changing the core scene.
    pub fn terminal_image_sizes(&mut self, sizes: &[exact_image_api::ImageSize]) -> Verdict {
        let Some(shown) = self
            .shown
            .filter(|s| sizes.iter().all(|size| size.revision == s.outer))
        else {
            return Verdict::Dropped;
        };
        let verdict = self.core.image_sizes_for_scene(
            self.core.view.scene.session(),
            shown.outer,
            self.scene_generation(),
            sizes,
        );
        self.after_verdict(verdict)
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
        self.after_verdict(verdict)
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
        self.observe.observed = None;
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
            Err(Verdict::WrongSession)
        } else if shown.generation != self.scene_generation() {
            Err(Verdict::StaleGeneration)
        } else {
            self.flight
                .filter(|flight| shown.revision == flight.stamp.outer)
                .ok_or(Verdict::OutOfOrder)
        }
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
        let same = shown.session == self.core.view.scene.session()
            && shown.generation == self.scene_generation();
        if same && self.shown.is_some_and(|s| shown.revision == s.outer) {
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

    fn current_stamp(&self) -> Option<CoreStamp> {
        let session = self.core.session.as_ref()?;
        let core = session.core();
        Some(CoreStamp {
            plan: alloc::sync::Arc::as_ptr(&self.core.plan) as usize,
            clocks: core.clocks(),
            epoch: core.reader().epoch(),
            turn: self.core.next_turn_index(),
            time: session.now().to_bits(),
            font: core.body_font().points().to_bits(),
            dark: self.core.platform_dark(),
            accent: self.platform_accent,
            viewport: self.core.window.viewport,
            insets: self.core.window.insets,
        })
    }

    fn evaluate_bindings(
        &self,
        names: &BTreeSet<String>,
        mut on_live: impl FnMut(exact_core::SlotId, u32, u32),
    ) -> (Vec<CanvasBinding>, bool) {
        let Some(session) = self.core.session.as_ref() else {
            return (Vec::new(), false);
        };
        let evaluated = session.evaluate_canvas_surfaces(&self.core.view.sites.roots, names);
        let reader = session.reader();
        let mut live = Vec::with_capacity(evaluated.len());
        let mut unnumbered = false;
        for (slot, name, names, values) in evaluated {
            let held = self.core.view.numbers.held(slot);
            unnumbered |= held.is_none();
            let Some(node) = held.or_else(|| reader.number(slot)) else {
                continue;
            };
            let Some(generation) = self.core.node_generation(node) else {
                unnumbered = true;
                continue;
            };
            on_live(slot, node, generation);
            live.push(CanvasBinding {
                node,
                generation,
                name,
                names,
                values,
            });
        }
        (live, unnumbered)
    }

    fn wake_ready(&mut self) {
        #[cfg(exact_app_calls)]
        if !self.resources.ready.is_empty() {
            self.draws.wake(std::mem::take(&mut self.resources.ready));
        }
    }

    fn wrap_ordinary(&mut self, cap: Capability, target: &str) -> DrawingCapability {
        #[cfg(exact_app_calls)]
        self.resources.issued(cap.info().ticket, target);
        #[cfg(not(exact_app_calls))]
        let _ = target;
        DrawingCapability(Door::Ordinary(cap, self.incarnation.stamp().clone()))
    }

    fn committed_inputs(&mut self) {
        self.observe.laid_out = false;
        let Some(session) = self.core.session.as_ref() else {
            self.observe.observed = None;
            return;
        };
        let now_ms = session.now();
        self.observe.arg_values.clear();
        if let Some(deps) = &self.surface_cache.arg_dep_slots {
            self.observe
                .arg_values
                .extend(deps.iter().map(|&sid| session.slot(sid).cloned()));
        }
        let mut tracked = core::mem::take(&mut self.observe.tracked);
        tracked.clear();
        let (live, unnumbered) = self.evaluate_bindings(&self.drawers, |s, n, g| {
            tracked.push((s, n, g));
        });
        self.observe.tracked = tracked;
        self.draws.observe(live, now_ms);
        self.wake_ready();
        // Revisit a recycled slot once publication installs its host number.
        self.observe.observed = if unnumbered {
            None
        } else {
            self.current_stamp()
        };
    }

    fn try_skip_observe_after_run(&self) -> bool {
        let (Some(deps), Some(session)) = (
            &self.surface_cache.arg_dep_slots,
            self.core.session.as_ref(),
        ) else {
            return false;
        };
        if deps.len() != self.observe.arg_values.len()
            || deps
                .iter()
                .zip(&self.observe.arg_values)
                .any(|(&sid, prev)| session.slot(sid) != prev.as_ref())
        {
            return false;
        }
        let (core, sites, decls) = (
            session.core(),
            &self.core.view.sites,
            &self.surface_cache.canvas_decls,
        );
        use exact_core::scene_delta::PendingItem;
        let clean = core.visit_pending(|item| match item {
            PendingItem::Created(row) => sites
                .site(core, row.id)
                .is_some_and(|(_, s)| decls.binary_search(&s.declaration).is_err()),
            PendingItem::Removed(id) => !self.observe.tracked.iter().any(|&(slot, ..)| slot == id),
            PendingItem::Updated(_) | PendingItem::Parent(_) => true,
        });
        if clean != Some(true) {
            return false;
        }
        let (reader, numbers) = (session.reader(), &self.core.view.numbers);
        self.observe.tracked.iter().all(|&(slot, node, gen)| {
            numbers.held(slot).or_else(|| reader.number(slot)) == Some(node)
                && self.core.node_generation(node) == Some(gen)
        })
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
        use exact_core_plan::paint::ScopeColor;
        let role = layout.text.role_ink()
            && engine.links.style_column == Some(exact_core_plan::StyleColumn::Neutral);
        let (mut scheme, mut accent) = (None, ScopeColor::Inherit);
        let styles = session.style_reader();
        if styles.has_canvas_colour_scopes() && (layout.text.paired_ink() || role) {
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
        let current_color = if role {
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
                TerminalCompanion::neutral_role(
                    exact_scene::ColourRole::of(layout.color)?,
                    dark,
                    accent,
                )
                .map(u32::to_be_bytes)
            }
        } else if layout.text.paired_ink() {
            Some(if dark { layout.dark } else { layout.color }.to_be_bytes())
        } else if layout.text.colour() {
            Some(layout.color.to_be_bytes())
        } else {
            None
        };
        let p3 = engine
            .view
            .sites
            .site(core, slot)
            .and_then(|(_, s)| engine.plan.nodes.get(s.declaration as usize))
            .is_some_and(|node| {
                use exact_core_plan::vocab::PropId;
                use exact_plan::{BindingKind, Opcode, StrId};
                let plan = &engine.plan;
                node.bindings.iter().any(|b_id| {
                    let b = plan.binding(b_id);
                    if b.kind != BindingKind::Prop || b.id != PropId::ColorSpace as u16 {
                        return false;
                    }
                    let [op, b0, b1, b2, b3, ret] = *plan.read_code_at(b.expr).0 else {
                        return false;
                    };
                    op == Opcode::Str as u8
                        && ret == Opcode::Return as u8
                        && plan.str(StrId(u32::from_le_bytes([b0, b1, b2, b3]))) == "display-p3"
                })
            });
        let rtl = layout.direction == exact_core_plan::Direction::Rtl;
        Some((
            DrawBox {
                x: 0.,
                y: 0.,
                width,
                height,
            },
            DrawEnvironment {
                current_color,
                rtl,
                p3,
            },
        ))
    }

    fn refresh(&mut self) {
        let Some(stamp) = self.current_stamp() else {
            return;
        };
        if self.observe.observed != Some(stamp) {
            self.committed_inputs();
        } else {
            self.wake_ready();
        }
        #[cfg(debug_assertions)]
        let force_layout = self.draws.seed_scan;
        #[cfg(not(debug_assertions))]
        let force_layout = false;
        if force_layout || !self.observe.laid_out {
            let core = &self.core;
            self.draws.laid_out(core.platform_dark(), |key| {
                Self::drawing_inputs_for(core, key, self.platform_accent)
            });
            self.observe.laid_out = true;
        }
    }

    fn draw_reply(&mut self, identity: &DrawIdentity, reply: Reply) -> Verdict {
        let key = (identity.node, identity.generation);
        let verdict = if identity.session != self.core.view.scene.session() {
            Verdict::WrongSession
        } else if identity.incarnation != *self.incarnation.stamp() {
            Verdict::StaleGeneration
        } else if let Err(verdict) = self.check_draw_reply(key, identity.version) {
            verdict
        } else {
            self.draws.deliver_checked(key, reply)
        };
        self.core
            .record_external_delivery(u64::MAX - identity.version, verdict)
    }

    fn check_draw_reply(&mut self, key: CanvasKey, version: u64) -> Result<(), Verdict> {
        self.draws.check(key, version)?;
        let inputs = Self::drawing_inputs_for(&self.core, key, self.platform_accent);
        self.draws.check_layout(key, inputs)?;
        #[cfg(exact_app_calls)]
        self.draws.check_resources(key, &self.resources)?;
        Ok(())
    }

    fn update_viewport(
        &mut self,
        update: impl FnOnce(&mut CoreEngine<DATA, EDITS, ROUTES, SELECT>) -> Verdict,
    ) -> Verdict {
        if let Err(verdict) = self.drain_events() {
            return verdict;
        }
        let verdict = update(&mut self.core);
        self.after_verdict(verdict)
    }

    fn drain_events(&mut self) -> Result<(), Verdict> {
        loop {
            match self.run() {
                Verdict::Idle => return Ok(()),
                v @ (Verdict::Suspended | Verdict::QueueFull | Verdict::CommitRefused) => {
                    return Err(v);
                }
                _ => {}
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
        let (next, _) = self.evaluate_bindings(providers, |_, _, _| {});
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

    fn record_scene(&mut self, scene: &Revision) -> Acknowledgement {
        let h = scene.header;
        self.scene = Some(SceneHead {
            header: h,
            roots: scene.children[..h.roots as usize].to_vec(),
        });
        Acknowledgement::new(h.session, h.revision, h.generation)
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
                let ack = self.record_scene(&scene);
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
            let scene_ack = core.as_ref().map(|scene| self.record_scene(scene));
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
            scene.header.base = self.shown.map_or(0, |s| s.outer);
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
        let stamp = PublicationStamp {
            outer: revision,
            inner,
        };
        self.flight = Some(Flight {
            stamp,
            scene: scene_ack,
        });
        let h = scene.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        Ok(Some(CanvasPublication {
            scene,
            drawings,
            acknowledgement: CanvasAcknowledgement::new(&self.incarnation, ack),
        }))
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
                ticket: u64::MAX - identity.version,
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
                    revision,
                    #[cfg(exact_native)]
                    input,
                    ..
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
        let clean_before =
            self.observe.observed.is_some() && self.observe.observed == self.current_stamp();
        let verdict = self.core.run();
        if verdict == Verdict::Accepted {
            if clean_before && self.try_skip_observe_after_run() {
                self.wake_ready();
                self.observe.observed = self.current_stamp();
                self.observe.laid_out = false;
            } else {
                self.committed_inputs();
            }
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
            .map(|work| Work {
                capability: self.wrap_ordinary(work.capability, &work.target),
                target: work.target,
                method: work.method,
                url: work.url,
                headers: work.headers,
                body: work.body,
                forced: work.forced,
                cacheable: work.cacheable,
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
        let flight = match shown
            .for_incarnation(&self.incarnation)
            .and_then(|s| self.check_ack(s))
        {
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
        self.observe.laid_out = false;
        self.draws.repaint();
        Verdict::Accepted
    }

    fn take_canvas_revision(&mut self) -> Result<Option<CanvasPublication>, String> {
        self.publish_canvas(false, Engine::take_revision)
    }
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32> Calls
    for CoreDrawing<true, EDITS, ROUTES, SELECT>
{
    fn take_calls(&mut self) -> Vec<Call<Self::Capability>> {
        self.core
            .take_calls()
            .into_iter()
            .map(|call| Call {
                capability: self.wrap_ordinary(call.capability, &call.target),
                target: call.target,
                source: call.source,
                args: call.args,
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
        self.after_verdict(verdict)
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
