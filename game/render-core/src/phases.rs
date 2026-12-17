//! What a producer declares beside its looks (LLP 1183.007 L3, L7): depth passes
//! fitted at each frame of a lit view and run ahead of its scene pass
//! ([`crate::Registrar::depth_passes`]), and the blended phase that ends each
//! pass of a scheduled frame ([`crate::Registrar::back_to_front`]). Each is
//! reached only through what its declaration installs ([`admit_depth`],
//! [`admit_blended`]): a page that declares one links that one alone.
//!
//! The blended phase draws every producer's deferred records one at a time,
//! farthest first by one key: the depth of the origin of the record's pose
//! through the pass's camera at the frame's phase. Ties keep the order the
//! producers drew them in. A pane larger than the distance between two origins,
//! or an emitter that spans a pane, can be ordered wrongly: split it, or give
//! it a layer of its own where one exists. The order is kept until the camera,
//! a record of its producers or its place, or a deferred record's pose changes,
//! and, while one of those poses is between two ticks, until the phase does;
//! a producer's revision that wraps drops every order kept under it.

use crate::frame::Plan;
use crate::gpu::Writer;
use crate::poses::{Scope, ViewKey};
use crate::producer::{Fitted, FrameAt, Registered, Role};
use crate::{PassTarget, RenderFault, Renderer, ScheduledPass};
use exact_game_core::data::KeyMap;
use exact_game_core::math::Lerp;
use exact_game_core::{Sim, Tick, View};
use exact_gpu_device::{Frame, PresentTarget};

pub(crate) type Admit = fn(&mut Renderer, &Registered);
pub(crate) type Draw =
    fn(&mut Renderer, &Sim, &View, f32, PresentTarget, &[ScheduledPass]) -> Frame;

// An override names the encoded pass and its depth. With no depth reader,
// reuse the prepass when present or leave the attachment out entirely.
pub(crate) fn resolved_post_depth(
    renderer: &mut Renderer,
    passes: &[ScheduledPass],
    plans: &[Vec<Plan>],
) -> Option<(usize, Option<PassTarget>)> {
    let encoded_at = passes.iter().rposition(|pass| pass.encoded_only)?;
    let encoded = &passes[encoded_at];
    let scene = encoded.depth_from?;
    if let Some(depth) = scene_post_depth(renderer, passes, plans, encoded_at, scene) {
        return Some((encoded_at, Some(depth)));
    }
    let PassTarget::Linear(name, size) = scene else {
        return None;
    };
    let depth = PassTarget::Depth("post.depth", size);
    let found = passes[..encoded_at]
        .iter()
        .any(|p| p.name == "post.depth" && p.role == Role::DepthOnly && p.target == depth);
    // Only the built-in overlay may omit depth. Custom passes keep their attachments.
    if !found
        && (name != "post.scene"
            || encoded.name != "post.encoded"
            || (encoded.target != PassTarget::View
                && !matches!(encoded.target, PassTarget::Color("post.scaled", extent) if extent == size)))
    {
        return None;
    }
    let after_uses_depth = passes[encoded_at + 1..].iter().any(|pass| {
        !pass.color_only && {
            let src = pass.depth_from.unwrap_or(pass.target);
            src == scene || src == depth
        }
    });
    let idle = !after_uses_depth && !encoded.reads.contains(&"post.depth");
    (idle && !encodes(renderer, encoded)).then_some((encoded_at, found.then_some(depth)))
}

/// What the depth choice keeps across frames, in the multisampling that alone
/// makes it: whether each producer's module only rasterizes depth, and whether
/// a registered producer can draw in the encoded pass, under all that answer
/// depends on: the producers (only ever added), the fault on pass names, and
/// what of the pass planning reads. A frame under the same key asks no
/// producer again. `probes` counts the pipelines asked, in development builds.
#[derive(Default)]
pub(crate) struct DepthKept {
    coverage: KeyMap<u32, bool>,
    encodes: Option<(EncodedPassKey, bool)>,
    #[cfg(debug_assertions)]
    pub(crate) probes: u64,
}

/// All that whether a producer can draw in the encoded pass depends on.
#[derive(Clone, Copy, PartialEq, Eq)]
struct EncodedPassKey {
    producers: usize,
    all: bool,
    name: &'static str,
    role: Role,
    linear: bool,
    posted: bool,
}

fn encodes(renderer: &mut Renderer, encoded: &ScheduledPass) -> bool {
    let all = renderer.fault(RenderFault::PassNamesIgnored);
    let rescan = renderer.fault(RenderFault::EncodedPassRescanned);
    let filter = renderer.post.and_then(|(_, hooks)| hooks.filter);
    let (slots, kept) = (&renderer.slots, renderer.gpu.kept());
    let (name, role, posted) = (encoded.name, encoded.role, encoded.post.is_some());
    let linear = matches!(encoded.target, PassTarget::Linear(..));
    let key = EncodedPassKey {
        producers: slots.len(),
        all,
        name,
        role,
        linear,
        posted,
    };
    if let Some((_, drawable)) = kept.encodes.filter(|(at, _)| *at == key && !rescan) {
        return drawable;
    }
    // What planning collects in the pass: a pipeline the target filter maps to
    // one of the pass's role, of a producer that draws the pass.
    let drawable = slots.iter().any(|slot| {
        let registered = &slot.registered;
        registered.draws(encoded, all)
            && (0..registered.pipelines.len() as u32).any(|id| {
                #[cfg(debug_assertions)]
                {
                    kept.probes += 1;
                }
                filter
                    .map_or(Some(id), |filter| filter(registered, id, encoded))
                    .is_some_and(|id| registered.pipelines[id as usize].role == encoded.role)
            })
    });
    kept.encodes = Some((key, drawable));
    drawable
}

fn scene_post_depth(
    renderer: &mut Renderer,
    passes: &[ScheduledPass],
    plans: &[Vec<Plan>],
    encoded_at: usize,
    scene: PassTarget,
) -> Option<PassTarget> {
    let encoded = &passes[encoded_at];
    let tail = &passes[encoded_at + 1..];
    let passes = &passes[..encoded_at];
    let source = |pass: &ScheduledPass| pass.depth_from.unwrap_or(pass.target);
    let colour_at = passes
        .iter()
        .rposition(|pass| pass.target == scene && !pass.color_only && pass.depth_from.is_none())?;
    let colour = &passes[colour_at];
    let prepass_at = colour_at.checked_sub(1)?;
    let prepass = &passes[prepass_at];
    let depth = source(prepass);
    let matches_prepass = |pass: &ScheduledPass| {
        pass.name == "post.depth"
            && pass.role == Role::DepthOnly
            && pass.camera == colour.camera
            && pass.reads == colour.reads
    };
    if colour.name != "post.scene"
        || colour.post.is_some()
        || colour.encoded_only
        || colour.clear_color.is_none()
        || !colour.clear_depth
        || !matches_prepass(prepass)
        || !matches!((prepass.target, scene),
            (PassTarget::Depth("post.depth", a), PassTarget::Linear("post.scene", b)) if a == b)
    {
        return None;
    }
    let PassTarget::Depth(depth_name, _) = depth else {
        return None;
    };
    if encoded.reads.contains(&depth_name) {
        return None;
    }
    let depth_passes = |pass: &&ScheduledPass| !pass.color_only && source(pass) == depth;
    let prepasses = passes[..=prepass_at]
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, pass)| depth_passes(pass));
    let scene_depth_is_shared = passes
        .iter()
        .enumerate()
        .any(|(n, pass)| n != colour_at && !pass.color_only && source(pass) == scene);
    let prepass_was_reused = passes[colour_at + 1..]
        .iter()
        .any(|pass| depth_passes(&pass));
    let tail_uses_depth = tail.iter().any(|pass| {
        !pass.color_only && {
            let src = source(pass);
            src == scene || src == depth
        }
    });
    if scene_depth_is_shared || prepass_was_reused || tail_uses_depth {
        return None;
    }
    // A prepass before a pass that rewrites a texture the scene reads was drawn
    // through that texture's earlier matrix, so its depth may not be the scene's.
    let rewrites_read = |pass: &ScheduledPass| {
        let drawn = match pass.target {
            PassTarget::Color(name, _) | PassTarget::Linear(name, _) => Some(name),
            _ => None,
        };
        let depth = match source(pass) {
            PassTarget::Depth(name, _) if !pass.color_only => Some(name),
            _ => None,
        };
        drawn
            .into_iter()
            .chain(depth)
            .any(|name| colour.reads.contains(&name))
    };
    let mut rewritten = false;
    for (at, prepass) in prepasses {
        rewritten |= passes[at + 1..colour_at].iter().any(rewrites_read);
        if rewritten
            || !matches_prepass(prepass)
            || !same_depth_draws(renderer, &plans[at], &plans[colour_at])
        {
            return None;
        }
        if prepass.clear_depth {
            return Some(depth);
        }
    }
    None
}

fn same_depth_draws(renderer: &mut Renderer, prepass: &[Plan], scene: &[Plan]) -> bool {
    let dry = renderer.fault(RenderFault::DepthOnlyDry);
    let slots = &renderer.slots;
    let writes = |producer: usize, batch: &crate::producer::CheckedBatch| {
        batch.emits()
            && slots[producer].registered.pipelines[batch.pipeline as usize].writes_depth(dry)
    };
    let mut a = prepass
        .iter()
        .flat_map(|plan| plan.batches.iter().map(|batch| (plan.producer, batch)))
        .filter(|&(producer, batch)| writes(producer, batch));
    let mut b = scene
        .iter()
        .flat_map(|plan| plan.batches.iter().map(|batch| (plan.producer, batch)))
        .filter(|&(producer, batch)| writes(producer, batch));
    loop {
        let (i, a, b) = match (a.next(), b.next()) {
            (None, None) => return true,
            (Some((i, a)), Some((j, b))) if i == j => (i, a, b),
            _ => return false,
        };
        let slot = &slots[i];
        let x = &slot.registered.pipelines[a.pipeline as usize];
        let y = &slot.registered.pipelines[b.pipeline as usize];
        if a.scope != b.scope
            || a.geometry != b.geometry
            || a.indexed != b.indexed
            || a.range != b.range
            || a.spans != b.spans
            || x.vertex != y.vertex
            || x.layout != y.layout
            || x.procedural != y.procedural
            || x.bias != y.bias
            || x.cull_mode() != y.cull_mode()
            || !x.samples.is_empty()
            || !y.samples.is_empty()
        {
            return false;
        }
        let coverage = &mut renderer.gpu.kept().coverage;
        if !coverage.contains_key(i as u32) {
            // These WGSL tokens are required for a fragment to discard, override
            // raster depth, or change sample coverage. A module that uses them
            // anywhere keeps the scene's attachment.
            let raster_only = raster_only(&slot.shader.text);
            coverage.set(i as u32, raster_only);
        }
        if !coverage.get(i as u32).copied().unwrap() {
            return false;
        }
    }
}

#[cfg(exact_baked_shaders)]
fn raster_only(_source: &str) -> bool {
    false
}

#[cfg(not(exact_baked_shaders))]
fn raster_only(source: &str) -> bool {
    let mut tokens = crate::snippet::tokens(source).map(|(start, end)| &source[start..end]);
    while let Some(token) = tokens.next() {
        if token == "discard"
            || token == "@"
                && tokens.next() == Some("builtin")
                && tokens.next() == Some("(")
                && matches!(tokens.next(), Some("frag_depth" | "sample_mask"))
        {
            return false;
        }
    }
    true
}

/// Installed by the producer that declares depth passes: its slot, and a post
/// producer's frame through its schedule with the depth passes merged.
pub(crate) fn admit_depth(r: &mut Renderer, _: &Registered) {
    assert!(
        r.depth.is_none(),
        "one producer of a renderer declares depth passes"
    );
    r.depth = Some(r.slots.len());
    r.merged = Some(|r, sim, view, phase, target, passes| {
        let merged = merge(r, view, phase, passes);
        let passes = merged.as_deref().unwrap_or(passes);
        (r.post.expect("a post producer").1.draw)(r, sim, view, phase, target, passes)
    });
}

/// Installed by a producer that declares the blended phase.
pub(crate) fn admit_blended(r: &mut Renderer, _: &Registered) {
    if r.blended.is_none() {
        let draw: Phase = |r, w, at, samples, plans| {
            let (draw, mut kept) = r.blended.take().expect("a blended phase");
            kept.draw(r, w, at, samples, plans);
            r.blended = Some((draw, kept));
        };
        r.blended = Some((draw, Box::new(Kept::default())));
    }
}

/// The passes a lit view's frame runs: its schedule, with the declared depth
/// passes ahead of its scene pass, each from the camera its producer fitted to
/// the view's camera at `phase`, and read by the scene pass. `None` when the
/// view has no float scene or the producer fitted no pass.
fn merge(
    r: &mut Renderer,
    view: &View,
    phase: f32,
    passes: &[ScheduledPass],
) -> Option<Vec<ScheduledPass>> {
    let slot = r.depth?;
    let linear =
        |p: &ScheduledPass| p.role == Role::Color && matches!(p.target, PassTarget::Linear(..));
    let scene = passes.iter().position(linear)?;
    let id = r.id(view);
    let seat = r.seats.get(ViewKey(id))?;
    let camera = crate::view::camera_at(&seat.camera?, seat.before.as_ref(), phase);
    let at = FrameAt {
        view: id,
        camera,
        pixels: seat.pixels,
        tick: r.tick,
        phase,
    };
    let depth = r.slots[slot]
        .registered
        .depth
        .expect("declared depth passes");
    let count = depth.names.len();
    let mut cameras = [None; crate::gpu::MAX_READS];
    let mut tiles = Vec::new();
    let mut fitted = Fitted {
        cameras: &mut cameras[..count],
        tiles: &mut tiles,
        names: depth.names,
        sizes: &depth.sizes[..count],
        tiled: &depth.tiled[..count],
    };
    r.slots[slot].producer.fit(&at, &mut fitted);
    let non_tiled = depth.tiled[..count].iter().take_while(|&&t| !t).count();
    let any_tiled = non_tiled < count;
    let non_tiled_fitted = cameras[..non_tiled].iter().filter(|c| c.is_some()).count();
    if !any_tiled && non_tiled_fitted == 0 {
        return None;
    }
    assert!(
        (non_tiled_fitted == 0 || non_tiled_fitted == non_tiled) && passes[scene].reads.is_empty(),
        "a producer fits every non-tiled depth pass it declared or none, and a scene pass with depth passes reads no other"
    );
    let clear_every_tile = r.fault(RenderFault::AtlasClearsEveryTile);
    let mut merged = passes[..scene].to_vec();
    if non_tiled_fitted > 0 {
        for (i, camera) in cameras.iter().enumerate().take(non_tiled) {
            let name = depth.names[i];
            merged.push(
                ScheduledPass::depth_only()
                    .named(name)
                    .target(PassTarget::Depth(name, depth.sizes[i]))
                    .camera(camera.unwrap()),
            );
        }
    }
    for i in non_tiled..count {
        let name = depth.names[i];
        let target = PassTarget::Depth(name, depth.sizes[i]);
        let mut emitted = 0usize;
        for tile in tiles.iter().filter(|t| t.target == i) {
            merged.push(
                ScheduledPass::depth_only()
                    .named(name)
                    .target(target)
                    .clear(None, emitted == 0 || clear_every_tile)
                    .camera(tile.camera)
                    .tile(tile.rect),
            );
            emitted += 1;
        }
        if emitted == 0 {
            merged.push(
                ScheduledPass::depth_only()
                    .named(name)
                    .target(target)
                    .clear(None, true)
                    .clear_only(),
            );
        }
    }
    let reads = if non_tiled_fitted > 0 {
        depth.names
    } else {
        &depth.names[non_tiled..]
    };
    merged.push(passes[scene].reads(reads));
    merged.extend_from_slice(&passes[scene + 1..]);
    Some(merged)
}

impl Renderer {
    /// As [`Renderer::frame_scheduled`], also merging any producer-declared
    /// depth passes (such as sun cascades) ahead of the first linear colour
    /// pass while preserving each pass's explicit camera matrix.
    ///
    /// # Panics
    /// As [`Renderer::frame_scheduled`]; and when a producer fits only a subset
    /// of its declared depth passes or the first linear colour pass already
    /// declares `reads` while depth passes are fitted.
    pub fn frame_lit_scheduled(
        &mut self,
        sim: &Sim,
        view: &View,
        phase: f32,
        target: PresentTarget,
        passes: &[ScheduledPass],
    ) -> Frame {
        if !(0.0..=1.0).contains(&phase) {
            crate::refusal::frame_phase(phase);
        }
        view.check_scene(
            self.post.is_some_and(|(_, hooks)| hooks.filter.is_some()),
            crate::refusal::lit_missing,
        );
        let _ = self.seat(sim, view);
        let merged = if self.fault(RenderFault::ScheduledSkipsDepthMerge) {
            None
        } else {
            merge(self, view, phase, passes)
        };
        let passes = merged.as_deref().unwrap_or(passes);
        self.frame_scheduled(sim, view, phase, target, passes)
    }

    /// Returns the unjittered world-to-clip matrix for `view` at `phase`,
    /// matching what [`Renderer::frame`] uses for `PassCamera::View`.
    ///
    /// # Panics
    /// When the simulation presented or the view ran since the last sync, when
    /// `phase` is outside `0..=1`, or when the view has no size or no camera.
    pub fn view_matrix(&self, sim: &Sim, view: &View, phase: f32) -> [f32; 16] {
        if !(0.0..=1.0).contains(&phase) {
            crate::refusal::frame_phase(phase);
        }
        let (_, facts) = self.seat(sim, view);
        *self.view_math(&facts, phase).matrix()
    }

    /// Returns the device [`exact_gpu_device::TextureView`] handle of a named
    /// pass target created for `view` during a prior scheduled frame.
    pub fn pass_target_view(
        &self,
        view: exact_game_core::ViewId,
        name: &'static str,
    ) -> Option<exact_gpu_device::Handle<exact_gpu_device::TextureView>> {
        self.gpu.texture_view(view.0, name)
    }
}

/// A pass as a frame draws it: the view, the pass's place in the schedule, its
/// camera, the frame's phase and the generation drawn.
pub(crate) type At<'a> = (u32, usize, &'a [f32; 16], f32, usize);

/// What draws a pass's batches with its blended phase.
pub(crate) type Phase = fn(&mut Renderer, &mut Writer, At<'_>, Option<usize>, &[Plan]);

/// The blended phase, as the renderer holds it.
pub(crate) trait Blended {
    /// Draws a pass's batches: those not deferred in the order planned, then
    /// each record of the deferred ones, one draw each, in the phase's order.
    fn draw(
        &mut self,
        r: &mut Renderer,
        w: &mut Writer,
        at: At<'_>,
        samples: Option<usize>,
        plans: &[Plan],
    );
    /// Counts scheduled pane draws in an unfiltered pass.
    fn count(&self, slot: &crate::renderer::Slot, pass: &mut crate::Pass<'_>);
    /// Drops the orders kept for a view, and says how many orders it visited;
    /// `walk` visits every view's (a seeded fault).
    fn forget(&mut self, view: u32, walk: bool) -> u64;
    /// Records visited to order them, the sorts, the orders kept, the batches
    /// compared, spans visited and allocations made to find whether an order
    /// holds, and the orders visited to drop those under a wrapped revision.
    #[cfg(debug_assertions)]
    fn work(&self) -> [u64; 7];
}

/// A deferred batch as an order was found from it: its producer, pipeline,
/// geometry and range, scope, the first instance of its spans and the end of
/// their last, and the producer's revision. While the revision holds, the
/// producer's lists do, and the records a batch draws are one run of its
/// scope's list: the run's ends are its spans.
type Deferred = (usize, (u32, u32, (u32, u32, i32)), Scope, (u32, u32), u64);

/// The order one pass of one view drew its deferred records in, and what it
/// was found from.
struct Order {
    pass: usize,
    matrix: [f32; 16],
    batches: Vec<Deferred>,
    /// While a pose was between two ticks, the tick and phase it holds at.
    moving: Option<(Tick, f32)>,
    /// Each record's batch and instance, farthest first.
    drawn: Vec<(u32, u32)>,
}

#[derive(Default)]
struct Kept {
    /// Each view's orders, one for each pass that drew deferred records.
    orders: KeyMap<u32, Vec<Order>>,
    /// Each producer's highest revision a kept order may have been found at:
    /// a revision below it has wrapped.
    high: Vec<u64>,
    /// The pass's deferred batches, each as its plan and place in it; kept
    /// from frame to frame for its room.
    deferred: Vec<(u32, u32)>,
    /// As `Blended::work` returns it, but for the orders kept.
    #[cfg(debug_assertions)]
    work: [u64; 6],
}

fn deferred(r: &Renderer, plans: &[Plan], (p, b): (u32, u32)) -> Deferred {
    let (plan, batch) = (&plans[p as usize], &plans[p as usize].batches[b as usize]);
    let drawn = (batch.pipeline, batch.geometry, batch.range);
    let ends = batch.spans.first().zip(batch.spans.last());
    let ends = ends.map_or((0, 0), |(first, last)| (first.0, last.1));
    let revision = r.slots[plan.producer].store.revision;
    (plan.producer, drawn, batch.scope, ends, revision)
}

impl Blended for Kept {
    fn count(&self, slot: &crate::renderer::Slot, pass: &mut crate::Pass<'_>) {
        pass.count_batches(slot, true, |_| {});
    }

    fn draw(
        &mut self,
        r: &mut Renderer,
        w: &mut Writer,
        at: At<'_>,
        samples: Option<usize>,
        plans: &[Plan],
    ) {
        let (view, pass, _, _, now) = at;
        for plan in plans {
            let mut emit = r.gpu.emit(w, view, plan.producer, now, samples);
            for batch in plan.batches.iter().filter(|batch| !batch.deferred) {
                emit.batch::<false>(
                    batch.pipeline,
                    batch.geometry,
                    batch.indexed,
                    batch.range,
                    &batch.spans,
                );
                r.counters.draws += batch.draws(false);
            }
        }
        #[cfg(debug_assertions)]
        let room = self.deferred.capacity();
        self.deferred.clear();
        for (p, plan) in plans.iter().enumerate() {
            let deferred = plan.batches.iter().enumerate().filter(|(_, b)| b.deferred);
            (self.deferred).extend(deferred.map(|(b, _)| (p as u32, b as u32)));
        }
        #[cfg(debug_assertions)]
        {
            self.work[4] += u64::from(self.deferred.capacity() != room);
        }
        if self.deferred.is_empty() {
            if let Some(orders) = self.orders.get_mut(view) {
                orders.retain(|order| order.pass != pass);
            }
            return;
        }
        // A revision below the highest an order was found at has wrapped: every
        // view's orders under that producer go, whatever revision found each.
        let revision = |p: usize| r.slots.get(p).map_or(0, |slot| slot.store.revision);
        let across = r.fault(RenderFault::BlendedKeptAcrossWrap);
        let wraps = self.high.iter().enumerate().any(|(p, &h)| revision(p) < h);
        if !across && (wraps || r.fault(RenderFault::BlendedWrapEachFrame)) {
            let wrapped = |o: &Order| o.batches.iter().any(|d| revision(d.0) < self.high[d.0]);
            #[cfg(debug_assertions)]
            let walked = &mut self.work[5];
            (self.orders).for_each_mut(|_, orders| {
                #[cfg(debug_assertions)]
                {
                    *walked += orders.len() as u64;
                }
                orders.retain(|o| !wrapped(o));
            });
            for (p, high) in self.high.iter_mut().enumerate() {
                *high = (*high).min(revision(p));
            }
        }
        if !self.orders.contains_key(view) {
            self.orders.set(view, Vec::new());
        }
        let orders = self.orders.get_mut(view).expect("set above");
        let found = orders.iter().position(|o| o.pass == pass);
        let again = r.fault(RenderFault::BlendedEachFrame);
        let kept = found.filter(|n| !again && self.holds(*n, r, at, plans));
        let n = match kept {
            Some(n) => n,
            None => {
                let order = self.order(r, at, plans);
                for d in &order.batches {
                    self.high.resize(self.high.len().max(d.0 + 1), 0);
                    self.high[d.0] = self.high[d.0].max(d.4);
                }
                let orders = self.orders.get_mut(view).expect("set above");
                if let Some(n) = found {
                    orders.swap_remove(n);
                }
                orders.push(order);
                orders.len() - 1
            }
        };
        let drawn = &self.orders.get(view).expect("set above")[n].drawn;
        let batch = |b: u32| {
            let (p, b) = self.deferred[b as usize];
            let plan = &plans[p as usize];
            (plan.producer, &plan.batches[b as usize])
        };
        let mut at = 0;
        while at < drawn.len() {
            let producer = batch(drawn[at].0).0;
            let mut emit = r.gpu.emit(w, view, producer, now, samples);
            while at < drawn.len() && batch(drawn[at].0).0 == producer {
                let (b, instance) = drawn[at];
                let checked = batch(b).1;
                let span = [(instance, instance + 1)];
                emit.batch::<false>(
                    checked.pipeline,
                    checked.geometry,
                    checked.indexed,
                    checked.range,
                    &span,
                );
                r.counters.draws += 1;
                at += 1;
            }
        }
    }

    fn forget(&mut self, view: u32, walk: bool) -> u64 {
        let mut visits = 0;
        if walk {
            self.orders
                .for_each_mut(|_, orders| visits += orders.len() as u64);
        }
        let orders = self.orders.remove(view).unwrap_or_default();
        visits.max(orders.len() as u64)
    }

    #[cfg(debug_assertions)]
    fn work(&self) -> [u64; 7] {
        let [ordered, sorts, compared, spans, made, walked] = self.work;
        let kept = self.orders.values().map(|orders| orders.len() as u64).sum();
        [ordered, sorts, kept, compared, spans, made, walked]
    }
}

pub(crate) type SpatialSort = fn(&mut Renderer, &[Plan], &[(u32, u32)], &mut [(u32, u32, u32)]);

pub(crate) fn spatial_sort(
    r: &mut Renderer,
    plans: &[Plan],
    deferred: &[(u32, u32)],
    drawn: &mut [(u32, u32, u32)],
) {
    let by_storage = r.fault(RenderFault::BlendedStorageTie);
    exact_game_core::data::shared_sort_by_with(drawn, &mut r.sort, |a, b| {
        (a.0, a.1).cmp(&(b.0, b.1)).then_with(|| {
            let p = deferred[a.1 as usize].0;
            let store = &r.slots[plans[p as usize].producer].store;
            if !by_storage && store.spatial().is_some() {
                store.semantic(a.2).cmp(&store.semantic(b.2))
            } else {
                std::cmp::Ordering::Equal
            }
        })
    });
}

impl Kept {
    /// Whether the order kept at `n` holds for a pass drawn at `at`: by the
    /// batches' descriptors, not their spans.
    fn holds(&mut self, n: usize, r: &Renderer, at: At<'_>, plans: &[Plan]) -> bool {
        let (_, _, matrix, phase, _) = at;
        #[cfg(debug_assertions)]
        {
            let cloned = r.fault(RenderFault::BlendedSpansCloned);
            for &(p, b) in self.deferred.iter().filter(|_| cloned) {
                self.work[3] += plans[p as usize].batches[b as usize].spans.clone().len() as u64;
                self.work[4] += 1;
            }
            self.work[2] += self.deferred.len() as u64;
        }
        let order = &self.orders.get(at.0).expect("the view's orders")[n];
        let now = self.deferred.iter().map(|&d| deferred(r, plans, d));
        order.matrix == *matrix
            && order.moving.is_none_or(|at| at == (r.tick, phase))
            && now.eq(order.batches.iter().copied())
    }

    /// The deferred records' order: by where each pose's origin lands in depth
    /// through `matrix` at `phase` (reversed depth: farther is lower).
    fn order(&mut self, r: &mut Renderer, at: At<'_>, plans: &[Plan]) -> Order {
        let (_, pass, matrix, phase, _) = at;
        let (mut drawn, mut moving) = (Vec::new(), false);
        for (b, &(p, i)) in self.deferred.iter().enumerate() {
            let plan = &plans[p as usize];
            let batch = &plan.batches[i as usize];
            for instance in batch.ranges().flatten() {
                let slot = r.slots[plan.producer].store.watch(instance);
                let (before, after) = r.poses.pair(slot);
                moving |= before.translation != after.translation;
                let p = before.translation.lerp(after.translation, phase);
                let row = |r: usize| {
                    matrix[r] * p.x + matrix[4 + r] * p.y + matrix[8 + r] * p.z + matrix[12 + r]
                };
                let (depth, w) = (row(2), row(3));
                // Behind a perspective camera is farthest; an order of the bits
                // that is the order of the numbers.
                let bits = if w > 0.0 {
                    (depth / w).to_bits()
                } else {
                    f32::MIN.to_bits()
                };
                let key = bits ^ if bits >> 31 == 0 { 1 << 31 } else { u32::MAX };
                drawn.push((key, b as u32, instance));
                #[cfg(debug_assertions)]
                {
                    self.work[0] += 1;
                }
            }
        }
        if !r.fault(RenderFault::BlendedUnsorted) {
            if let Some(hooks) = r.culling {
                (hooks.sort)(r, plans, &self.deferred, &mut drawn);
            } else {
                exact_game_core::data::shared_sort_by_key_with(&mut drawn, &mut r.sort, |d| {
                    d.0 as u64
                });
            }
            #[cfg(debug_assertions)]
            {
                self.work[1] += 1;
            }
        }
        Order {
            pass,
            matrix: *matrix,
            batches: self
                .deferred
                .iter()
                .map(|&d| deferred(r, plans, d))
                .collect(),
            moving: moving.then_some((r.tick, phase)),
            drawn: drawn.into_iter().map(|(_, b, i)| (b, i)).collect(),
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/blended_depth.rs"]
mod depth_tests;
