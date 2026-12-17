//! Frames: one view's schedule of passes as device commands, the look report of
//! the same view with no device, and what is kept of the last frame drawn.

mod plan;
mod report;

use crate::gpu::{self, Gpu, TargetKey};
use crate::mirror::Mirror;
use crate::poses::{Scope, ScopeKey, ViewKey};
use crate::producer::{CheckedBatch, Role};
use crate::renderer::{RenderFault, Renderer, Seat};
pub use crate::schedule::{PassCamera, PassTarget, ScheduledPass, SCHEDULE};
use crate::view::ViewMath;
use exact_game_core::{Camera, Sim, Tick, View, ViewId};
use exact_gpu_device::{
    Binding, BindingResource, Buffer, ByteRange, ColorAttachment, ColorLoad, Command,
    DepthAttachment, DepthLoad, Format, Frame, Handle, Kind, PassDesc, PresentTarget, Rect,
    SampleCount, Scalar, Store as Keep, Texture, Viewport,
};
pub(crate) use plan::Plan;
use plan::{check_colour_reads, depth_ops, has_draws};
pub use report::{EffectReport, LookReport, ParameterReport, Totals};
use std::borrow::Cow;

/// A frame being written.
#[derive(Default)]
pub(crate) struct Writer {
    pub commands: Vec<Command>,
    pub bytes: Vec<u8>,
    /// Bytes written to buffers and textures.
    pub written: u64,
}

impl Writer {
    #[inline(never)]
    pub fn push(&mut self, command: Command) {
        self.commands.push(command);
    }

    pub(crate) fn arena(&mut self, data: &[u8]) -> ByteRange {
        let offset = u32::try_from(self.bytes.len()).expect("a frame's bytes fit 4 GiB");
        self.bytes.extend_from_slice(data);
        let length = data.len() as u32;
        ByteRange { offset, length }
    }

    /// Writes bytes into a buffer at a byte offset.
    #[inline]
    pub fn write(&mut self, buffer: Handle<Buffer>, offset: u64, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let bytes = self.arena(data);
        self.written += data.len() as u64;
        self.commands.push(Command::WriteBuffer {
            buffer,
            offset,
            bytes,
        });
    }

    /// Writes the runs of a mirror that were marked, where the mirror's first
    /// element is the buffer's element `base`.
    pub(crate) fn upload(&mut self, buffer: Handle<Buffer>, base: u32, mirror: &mut Mirror) {
        let stride = mirror.stride() as u64;
        mirror.drain(|start, bytes| {
            let offset = (base + start) as u64 * stride;
            self.write(buffer, offset, bytes);
        });
    }

    pub(crate) fn destroy<K>(&mut self, kind: Kind, handle: Handle<K>) {
        let handle = Handle::new(handle.index, handle.generation);
        self.push(Command::Destroy(kind, handle));
    }
}

pub(crate) fn whole(binding: u32, buffer: Handle<Buffer>, bytes: u64) -> Binding {
    Binding {
        binding,
        resource: BindingResource::Buffer(buffer, 0, bytes),
    }
}

pub(crate) fn extent([width, height]: [u32; 2]) -> exact_gpu_device::Size {
    exact_gpu_device::Size { width, height }
}

impl Gpu {
    /// What a target is known by, and its texture.
    pub fn key(target: &PresentTarget) -> (TargetKey, Handle<Texture>) {
        match target {
            PresentTarget::Surface { surface, texture } => {
                (TargetKey::Surface(surface.0), *texture)
            }
            PresentTarget::SharedTexture(texture) => (TargetKey::Texture(texture.index), *texture),
            PresentTarget::CompletedImage(image) => {
                (TargetKey::Texture(image.texture.index), image.texture)
            }
        }
    }
}

pub(crate) struct PlainFrame {
    pub draw: fn(&mut Renderer, &Sim, &View, f32, PresentTarget) -> Frame,
    pub upload: fn(&mut Renderer, &mut Writer),
}

pub(crate) const PLAIN: PlainFrame = PlainFrame {
    draw: Renderer::draw_plain,
    upload: Renderer::prepare_upload::<false>,
};

/// The last frame drawn for a view.
pub(crate) struct Stamp {
    /// The renderer's epoch and the view's when it was drawn.
    epochs: (u64, u64),
    /// Whether a frame at a later phase would be the same picture.
    settled: bool,
    target: TargetKey,
}

/// A view as a frame or a report draws it.
pub(crate) struct Facts {
    pixels: [u32; 2],
    scale: f32,
    pixel: Option<crate::producer::PixelView>,
    camera: Camera,
    before: Option<Camera>,
}

impl Renderer {
    /// The scopes a view draws: the world's records, then its own overlay's.
    fn scopes<'a>(&self, current: &'a [Scope]) -> Cow<'a, [Scope]> {
        if self.fault(RenderFault::OverlayOfEveryView) {
            return std::iter::once(None)
                .chain(self.seats.keys().map(|key| Some(key.0)))
                .collect();
        }
        Cow::Borrowed(current)
    }

    /// What was read of a view, refusing a simulation or a view the renderer has
    /// not read up to.
    #[inline(never)]
    pub(crate) fn seat(&self, sim: &Sim, view: &View) -> (&Seat, Facts) {
        let same = self.lifetime.as_ref() == Some(sim.lifetime());
        if !(same && sim.looks().serial() == self.serial) {
            crate::refusal::sim_unsynced();
        }
        let id = self.id(view);
        let seat = self.seats.get(ViewKey(id));
        let read = |seat: &&Seat| {
            seat.tick == Some(sim.tick()) && seat.serial == Some(view.looks().serial())
        };
        let Some(seat) = seat.filter(read) else {
            crate::refusal::view_unsynced(view.id().0);
        };
        let Some(camera) = seat.camera else {
            crate::refusal::view_no_camera();
        };
        let [width, height] = seat.pixels;
        if width == 0 || height == 0 {
            crate::refusal::view_empty(width, height);
        }
        let facts = Facts {
            pixels: seat.pixels,
            scale: seat.scale,
            pixel: self
                .pixel
                .as_ref()
                .filter(|_| seat.has_pixel)
                .map(|pixel| pixel.config(id)),
            camera,
            before: seat.before,
        };
        (seat, facts)
    }

    #[inline(never)]
    pub(crate) fn view_math(&self, facts: &Facts, phase: f32) -> ViewMath {
        match self.pixel.as_ref().zip(facts.pixel) {
            Some((pixel, config)) => pixel.view_math(
                config,
                &facts.camera,
                facts.before.as_ref(),
                facts.pixels,
                phase,
            ),
            None => ViewMath::new::<0>(&facts.camera, facts.before.as_ref(), facts.pixels, phase),
        }
        .mirrored(self.fault(RenderFault::ViewMirrored))
    }

    /// One view's frame at a phase in `0..=1` between the last two presented
    /// ticks, in the fixed schedule: one colour pass, then present. The frame
    /// carries what syncs marked since the last frame, so frames are submitted in
    /// the order they are made.
    ///
    /// The host supplies a render attachment of the view's pixel size in
    /// [`Renderer::target_format`].
    ///
    /// # Panics
    /// When the simulation presented or the view ran since the last sync, when
    /// `phase` is outside `0..=1`, and when the view has no size or no camera.
    pub fn frame(&mut self, sim: &Sim, view: &View, phase: f32, target: PresentTarget) -> Frame {
        if let Some((_, hooks)) = self.post {
            (hooks.frame)(self, sim, view, phase, target)
        } else {
            (self.plain.expect("add the renderer's post producer").draw)(
                self, sim, view, phase, target,
            )
        }
    }

    /// As [`Renderer::frame`], through the passes given, in their order. Each
    /// producer draws in the passes it takes part in ([`crate::Registrar::passes`]).
    /// Once two views are seated, it tracks which views draw each world geometry
    /// ([`Renderer::track_view_geometry`]), so a rewrite wakes only those.
    ///
    /// # Panics
    /// As [`Renderer::frame`]; and when a pass's role and target disagree, a pass
    /// reads a texture no earlier pass drew or the one it draws into, or reads
    /// more than [`crate::MAX_READS`], or declares one target name with different
    /// sizes or kinds. Refusal preserves pending uploads and device resources.
    pub fn frame_scheduled(
        &mut self,
        sim: &Sim,
        view: &View,
        phase: f32,
        target: PresentTarget,
        passes: &[ScheduledPass],
    ) -> Frame {
        self.record_view_geometry();
        if self.seats.len() > 1
            && !self.tracks_view_geometry()
            && !self.fault(RenderFault::TrackingLeftToHost)
        {
            self.track_view_geometry();
        }
        if let Some(draw) = self.post.and_then(|(_, hooks)| hooks.scheduled) {
            return draw(self, sim, view, phase, target, passes);
        }
        self.draw_schedule::<true, false>(sim, view, phase, target, passes)
    }

    fn draw_plain(&mut self, sim: &Sim, view: &View, phase: f32, target: PresentTarget) -> Frame {
        self.frame_with::<false, false, true>(sim, view, phase, target, &SCHEDULE, false)
    }

    pub(crate) fn draw_schedule<const LIT: bool, const MULTI: bool>(
        &mut self,
        sim: &Sim,
        view: &View,
        phase: f32,
        target: PresentTarget,
        passes: &[ScheduledPass],
    ) -> Frame {
        if MULTI {
            self.frame_with::<true, true, false>(sim, view, phase, target, passes, LIT)
        } else {
            self.frame_with::<LIT, false, false>(sim, view, phase, target, passes, LIT)
        }
    }

    fn frame_with<const LIT: bool, const MULTI: bool, const FIXED: bool>(
        &mut self,
        sim: &Sim,
        view: &View,
        phase: f32,
        target: PresentTarget,
        passes: &[ScheduledPass],
        lit: bool,
    ) -> Frame {
        let passes = if FIXED { &SCHEDULE } else { passes };
        if !(0.0..=1.0).contains(&phase) {
            crate::refusal::frame_phase(phase);
        }
        view.check_scene(
            self.post.is_some_and(|(_, hooks)| hooks.filter.is_some()),
            crate::refusal::lit_missing,
        );
        let (id, (seat, facts)) = (self.id(view), self.seat(sim, view));
        let arena = seat.arena;
        let math = self.view_math(&facts, phase);
        let screen_matrix = (!FIXED
            && passes
                .iter()
                .any(|pass| matches!(pass.camera, PassCamera::Screen)))
        .then(|| crate::schedule::screen_matrix(facts.pixels, facts.scale));
        let mut w = self.writer(arena);
        let reserved = w.bytes.capacity();
        if self.fault(RenderFault::PrepareBeforeCheck) {
            self.gpu.prepare::<MULTI>(
                &mut w,
                &mut self.poses,
                &mut self.slots,
                self.pixel.as_deref_mut(),
            );
        }
        let encoded = self.gpu.target_format;
        let configured_samples = self.gpu.samples();
        let current = [None, Some(id)];
        let scopes = self.scopes(&current);
        let mut planned = self.plan::<LIT, MULTI, FIXED>(passes, &scopes, (id, facts.pixels), lit);
        let integer_grid = facts.pixel.filter(|pixel| pixel.integer_scale);
        if let Some((pixel, grid)) = self.pixel.as_ref().zip(integer_grid) {
            pixel.check_viewports(grid, passes, facts.pixels, math.matrix());
        }
        if let Some(hooks) = self.culling {
            (hooks.plan)(self, passes, math.matrix(), &mut planned);
        }
        if !FIXED {
            check_colour_reads(passes, &planned);
        }
        let post_depth = (LIT && lit && self.gpu.has_lit_post)
            .then(|| self.gpu.post_depth())
            .flatten()
            .and_then(|resolve| resolve(self, passes, &planned));
        let depth_source = |at, pass: &ScheduledPass| match post_depth {
            Some((encoded, depth)) if encoded == at => depth,
            _ => (!pass.color_only).then_some(pass.depth_from.unwrap_or(pass.target)),
        };
        #[cfg(debug_assertions)]
        let scan = self.fault(RenderFault::ScanGeometryScopes);
        for slot in &mut self.slots {
            for geometry in &mut slot.registered.geometry {
                #[cfg(debug_assertions)]
                if scan {
                    geometry.scopes.retain(|scope| {
                        self.counters.geometry_scope_probes += 1;
                        !scopes.contains(&scope.0)
                    });
                    continue;
                }
                for &scope in scopes.iter().filter(|scope| scope.is_some()) {
                    #[cfg(debug_assertions)]
                    {
                        self.counters.geometry_scope_probes += 1;
                    }
                    geometry.scopes.remove(ScopeKey(scope));
                }
            }
        }
        for plan in planned.iter().flatten() {
            for batch in plan
                .batches
                .iter()
                .filter(|b| b.emits() && b.geometry != u32::MAX && b.scope.is_some())
            {
                let geometry =
                    &mut self.slots[plan.producer].registered.geometry[batch.geometry as usize];
                geometry.scopes.insert(ScopeKey(batch.scope));
            }
        }
        if self.fault(RenderFault::GeometryUserSet) && !self.tracks_view_geometry() {
            self.track_view_geometry();
        }
        let faults = [
            self.fault(RenderFault::GeometryUsersRebuilt),
            self.fault(RenderFault::GeometryUserSetKept),
        ];
        if let Some(views) = &mut self.world_views {
            views.update(ViewKey(id), &planned, faults, &mut self.counters);
        }
        if let Some((_, hooks)) = self.post {
            (hooks.prepare)(self, &mut w, id, passes);
        }
        self.gpu.prepare::<MULTI>(
            &mut w,
            &mut self.poses,
            &mut self.slots,
            self.pixel.as_deref_mut(),
        );
        if let Some(write) = self.gpu.layer_write {
            write(self, &mut w);
        }
        if let Some(pixel) = &mut self.pixel {
            pixel.prepare_frame(&mut w, &math);
        }
        let producer_moving = self
            .frame_step
            .is_some_and(|step| step(self, Some(&mut w), id, phase));
        let color = self.gpu.target(&mut w, &target, facts.pixels);
        if self.fault(RenderFault::AddressInFrame) {
            w.bytes
                .extend((self as *const Renderer as usize as u64).to_le_bytes());
        }
        let now = self.poses.now();
        if let Some(prepare) = self.gpu.zero_base.prepare {
            prepare(&mut self.gpu, &mut w, &self.slots, &planned, now);
        } else if self.gpu.zero_base.has_groups() {
            self.gpu.zero_base.release_groups(&mut w);
        }
        let mut scene_pixels = facts.pixels;
        // Each texture a pass of this frame drew, and the matrix it drew through.
        let mut drawn: Vec<(&'static str, [f32; 16])> = Vec::new();
        for (n, pass) in passes.iter().enumerate() {
            let (matrix, depth_only, hud_depth_fault, source, depth_ops) = if FIXED {
                (
                    *math.matrix(),
                    false,
                    false,
                    PassTarget::View,
                    Some((
                        DepthLoad::Clear(Scalar::new(0.0)),
                        if self.fault(RenderFault::SharedDepth) {
                            Keep::Store
                        } else {
                            Keep::Discard
                        },
                    )),
                )
            } else {
                let screen = screen_matrix.as_ref().unwrap_or(math.matrix());
                let matrix = if self.fault(RenderFault::PassFromViewCamera)
                    || (matches!(pass.camera, PassCamera::Screen)
                        && self.fault(RenderFault::HudUsesViewCamera))
                {
                    *math.matrix()
                } else {
                    *pass.camera.resolve(math.matrix(), screen)
                };
                let depth_only = pass.role == Role::DepthOnly;
                let hud_depth_fault =
                    pass.name == "post.hud" && self.fault(RenderFault::HudTestsDepth);
                let source = if hud_depth_fault {
                    passes[..n]
                        .iter()
                        .rposition(|p| p.name == "post.scene" && !p.color_only)
                        .map(|i| passes[i].target)
                        .unwrap_or(PassTarget::View)
                } else {
                    depth_source(n, pass).unwrap_or(pass.target)
                };
                let depth_ops = if hud_depth_fault {
                    Some((DepthLoad::Load, Keep::Store))
                } else {
                    depth_ops(
                        passes,
                        n,
                        depth_source,
                        self.fault(RenderFault::SharedDepth)
                            || self.fault(RenderFault::HudTestsDepth),
                    )
                };
                (matrix, depth_only, hud_depth_fault, source, depth_ops)
            };
            let mut clear = pass.clear_color;
            if let Some((pixel, grid)) = self.pixel.as_ref().zip(integer_grid) {
                pixel.adjust_clear(grid, passes, n, &mut clear);
            }
            // A depth chain stays single-sample so every load sees its last store.
            // MSAA only resolves color, and its temporary depth is discarded.
            let pass_msaa = configured_samples != SampleCount::One
                && !depth_only
                && pass.post.is_none()
                && !pass.encoded_only
                && clear.is_some()
                && (!self.gpu.has_lit_post || matches!(pass.target, PassTarget::Linear(..)))
                && depth_ops.as_ref().is_none_or(|(load, store)| {
                    matches!(load, DepthLoad::Clear(_)) && *store == Keep::Discard
                });
            let samples = if pass_msaa {
                configured_samples
            } else {
                SampleCount::One
            };
            let without_depth = !FIXED
                && pass.color_only
                && !hud_depth_fault
                && (!MULTI || matches!(pass.target, PassTarget::View));
            let selection = (samples, without_depth);
            let alternate = (!FIXED && (configured_samples != SampleCount::One || selection.1))
                .then(|| crate::producer::variant_index(selection));
            let size = pass.target.extent(facts.pixels);
            let own_depth = source == pass.target && depth_ops.is_some() && !pass_msaa;
            let (colour, target_depth) = if FIXED {
                (color, own_depth.then(|| self.gpu.depth(&mut w, size)))
            } else {
                match pass.target {
                    PassTarget::View => (color, own_depth.then(|| self.gpu.depth(&mut w, size))),
                    PassTarget::Depth(name, _) => (
                        color,
                        own_depth.then(|| {
                            self.gpu
                                .named(&mut w, id.0, name, size, Format::Depth32Float, true)
                                .1
                                .expect("a named depth target")
                        }),
                    ),
                    PassTarget::Color(name, _) | PassTarget::Linear(name, _) => self.gpu.named(
                        &mut w,
                        id.0,
                        name,
                        size,
                        pass.target.color_format(encoded),
                        own_depth,
                    ),
                }
            };
            let mut globals = [0u8; gpu::GLOBALS_BYTES as usize];
            let mut at = 0usize;
            let mut put_u32 = |word: u32| {
                globals[at..at + 4].copy_from_slice(&word.to_le_bytes());
                at += 4;
            };
            for float in matrix {
                put_u32(float.to_bits());
            }
            // Fractional effects read the scene's viewport. A final presentation
            // pass uses the display's pixel centres.
            if !FIXED && pass.name == "post.scene" {
                scene_pixels = size;
            }
            let globals_size = if pass.post.is_some() {
                if matches!(pass.target, PassTarget::View) {
                    facts.pixels
                } else {
                    scene_pixels
                }
            } else if matches!(pass.camera, PassCamera::Screen) {
                size
            } else if let Some(pixel) = self.pixel.as_ref().filter(|_| facts.pixel.is_some()) {
                // The grid's raster decision, so a depth pass snaps its vertices
                // as the pass that loads its depth does.
                if pixel.raster(passes, n, math.matrix()) {
                    math.virtual_size()
                } else {
                    size
                }
            } else if matches!(pass.target, PassTarget::View) {
                math.virtual_size()
            } else {
                size
            };
            put_u32((globals_size[0] as f32).to_bits());
            put_u32((globals_size[1] as f32).to_bits());
            put_u32(phase.to_bits());
            put_u32(self.gpu.instance_base());
            let mut reads = Vec::new();
            if !FIXED {
                for name in pass.reads {
                    let made = drawn.iter().find(|(made, _)| made == name);
                    let texture = self.gpu.texture(id.0, name);
                    let (_, through) = made.expect("a validated earlier pass");
                    let texture = texture.expect("a prepared texture");
                    if reads.len() < 2 || !self.fault(RenderFault::ReadsTwoMatrices) {
                        for float in through {
                            put_u32(float.to_bits());
                        }
                    }
                    reads.push(texture);
                }
            }
            (self.write_globals)(&mut self.gpu, &mut w, sim.tick(), phase, &globals);

            for plan in &planned[n] {
                let i = plan.producer;
                let slot = &self.slots[i];
                let mut pipelines = Vec::new();
                for batch in &plan.batches {
                    if !batch.spans.is_empty() {
                        // A variant is made, or a lazy pipeline created, only when
                        // a batch draws on it.
                        let p = batch.pipeline;
                        match alternate {
                            Some(_) => self
                                .gpu
                                .prepare_variant::<MULTI>(&mut w, i, p, slot, selection),
                            None => self.gpu.ensure_pipeline(&mut w, i, p, slot),
                        }
                    }
                    if !FIXED
                        && !slot.registered.pipelines[batch.pipeline as usize]
                            .samples
                            .is_empty()
                    {
                        pipelines.push(batch.pipeline);
                    }
                }
                if !FIXED && !pipelines.is_empty() {
                    exact_game_core::data::shared_sort_by_key_with(
                        &mut pipelines,
                        &mut self.sort,
                        |&p| p as u64,
                    );
                    pipelines.dedup();
                    for p in pipelines {
                        self.gpu.inputs::<MULTI>(&mut w, id.0, i, p, &self.slots[i]);
                    }
                }
                for texture in self.gpu.reads(i) {
                    if !reads.contains(&texture) {
                        reads.push(texture);
                    }
                }
            }
            let colors = if depth_only {
                Vec::new()
            } else {
                let (view, resolve, store) = if pass_msaa {
                    let format = pass.target.color_format(encoded);
                    let msaa = self.gpu.msaa_attachment(&mut w, id.0, size, format);
                    (msaa, Some(colour), Keep::Discard)
                } else {
                    (colour, None, Keep::Store)
                };
                vec![ColorAttachment {
                    view,
                    resolve,
                    load: clear.map_or(ColorLoad::Load, |rgba| {
                        ColorLoad::Clear(rgba.map(Scalar::new))
                    }),
                    store,
                }]
            };
            let records_depth = !FIXED
                && matches!(source, PassTarget::Depth(..))
                && depth_ops.as_ref().is_some_and(|(load, store)| {
                    *store == Keep::Store
                        && (matches!(load, DepthLoad::Clear(_))
                            || planned[n].iter().any(|plan| {
                                plan.batches.iter().any(|batch| {
                                    let pipeline = &self.slots[plan.producer].registered.pipelines
                                        [batch.pipeline as usize];
                                    batch.emits()
                                        && pipeline
                                            .writes_depth(self.fault(RenderFault::DepthOnlyDry))
                                })
                            }))
                });
            let depth = depth_ops.map(|(load, store)| {
                if pass_msaa {
                    return DepthAttachment {
                        view: self
                            .gpu
                            .msaa_attachment(&mut w, id.0, size, Format::Depth32Float),
                        load,
                        store,
                    };
                }
                let view = if let Some(depth) = target_depth.filter(|_| source == pass.target) {
                    depth
                } else if FIXED {
                    self.gpu.depth(&mut w, size)
                } else {
                    match source {
                        PassTarget::Color(name, _)
                        | PassTarget::Linear(name, _)
                        | PassTarget::Depth(name, _) => {
                            let format = match source {
                                PassTarget::Depth(..) => Format::Depth32Float,
                                _ => source.color_format(encoded),
                            };
                            self.gpu
                                .named(&mut w, id.0, name, size, format, true)
                                .1
                                .expect("a pass loading depth has an attachment")
                        }
                        PassTarget::View => self.gpu.depth(&mut w, size),
                    }
                };
                DepthAttachment { view, load, store }
            });
            let desc = PassDesc {
                colors,
                depth,
                reads,
                pass: n as u32,
            };
            if let Some([x, y, width, height]) = pass.tile.filter(|_| !FIXED) {
                w.push(Command::BeginRenderPass(desc));
                if !self.fault(RenderFault::TileViewportSkipped) {
                    w.push(Command::SetViewport(Viewport {
                        x: Scalar::new(x as f32),
                        y: Scalar::new(y as f32),
                        width: Scalar::new(width as f32),
                        height: Scalar::new(height as f32),
                        min_depth: Scalar::new(0.0),
                        max_depth: Scalar::new(1.0),
                    }));
                    w.push(Command::SetScissor(Rect {
                        x,
                        y,
                        width,
                        height,
                    }));
                }
            } else if let Some((pixel, grid)) = self.pixel.as_mut().zip(integer_grid) {
                pixel.begin_pass(
                    grid,
                    &mut self.gpu,
                    &mut w,
                    size,
                    (passes, n, math.matrix()),
                    (desc, samples),
                );
            } else {
                w.push(Command::BeginRenderPass(desc));
            }
            // A blended phase is a scheduled frame's: an ordinary frame draws
            // every batch in its order.
            let has_clips = planned[n]
                .iter()
                .any(|plan| plan.batches.iter().any(|batch| !batch.clips.is_empty()));
            if let Some(draw) = self
                .blended
                .as_ref()
                .filter(|_| LIT && lit && !has_clips && !matches!(pass.camera, PassCamera::Screen))
                .map(|b| b.0)
            {
                draw(
                    self,
                    &mut w,
                    (id.0, n, &matrix, phase, now),
                    alternate,
                    &planned[n],
                );
            } else {
                let bounds = pass.tile.unwrap_or([0, 0, size[0], size[1]]);
                let full = Rect {
                    x: bounds[0],
                    y: bounds[1],
                    width: bounds[2],
                    height: bounds[3],
                };
                let ignore_clip = self.fault(RenderFault::HudIgnoresClip);
                for plan in &planned[n] {
                    let store = &self.slots[plan.producer].store;
                    let clip_hooks = store.clip_hooks;
                    let mut emit = self.gpu.emit(&mut w, id.0, plan.producer, now, alternate);
                    let mut current_clip = 0u16;
                    for batch in &plan.batches {
                        if let Some(hooks) = clip_hooks.filter(|_| !batch.clips.is_empty()) {
                            let draw = if FIXED {
                                hooks.draw_fixed
                            } else {
                                hooks.draw_dynamic
                            };
                            let drawn = draw(
                                &mut emit,
                                store,
                                batch,
                                bounds,
                                facts.scale,
                                &full,
                                &mut current_clip,
                                ignore_clip,
                            );
                            self.counters.draws += drawn;
                        } else {
                            if current_clip != 0 {
                                if let Some(hooks) = clip_hooks {
                                    (hooks.reset_scissor)(&mut emit, &full);
                                }
                                current_clip = 0;
                            }
                            emit.batch::<FIXED>(
                                batch.pipeline,
                                batch.geometry,
                                batch.indexed,
                                batch.range,
                                &batch.spans,
                            );
                            self.counters.draws += batch.spans.len() as u64;
                        }
                    }
                    if current_clip != 0 {
                        if let Some(hooks) = clip_hooks {
                            (hooks.reset_scissor)(&mut emit, &full);
                        }
                    }
                }
            }
            w.push(Command::EndRenderPass);
            self.counters.passes += 1;
            if !FIXED {
                let mut record = |name| {
                    if let Some((_, last)) = drawn.iter_mut().find(|(made, _)| *made == name) {
                        *last = matrix;
                    } else {
                        drawn.push((name, matrix));
                    }
                };
                if let PassTarget::Color(name, _) | PassTarget::Linear(name, _) = pass.target {
                    if pass.clear_color.is_some() || has_draws(&planned[n]) {
                        record(name);
                    }
                }
                if let PassTarget::Depth(name, _) = source {
                    if records_depth {
                        record(name);
                    }
                }
            }
        }
        if !FIXED {
            self.gpu.enable_named_retirement();
        }
        let key = Gpu::key(&target).0;
        w.push(Command::Present { target });
        self.counters.frame_bytes += w.written;
        let post_moving = self
            .post
            .is_some_and(|(post, _)| self.slots[post].producer.view_moving(id));
        let moving =
            self.poses.moving() || facts.before.is_some_and(|b| b != facts.camera) || post_moving;
        let epoch = self.epoch;
        let seat = self
            .seats
            .get_mut(ViewKey(id))
            .expect("a view that was read");
        seat.stamp = Some(Stamp {
            epochs: (epoch, seat.epoch),
            settled: !producer_moving && (phase >= 1.0 || !moving),
            target: key,
        });
        seat.arena = w.bytes.len();
        if self.fault(RenderFault::ArenaShared) {
            let arena = w.bytes.len();
            self.seats.for_each_mut(|_, seat| seat.arena = arena);
        }
        self.counters.arenas_grown += u64::from(w.bytes.capacity() != reserved);
        Frame {
            commands: w.commands,
            bytes: w.bytes,
        }
    }

    /// A writer whose byte arena holds `reserve`, what the view's last frame
    /// wrote, so a steady frame never reallocates it.
    fn writer(&self, reserve: usize) -> Writer {
        let reserve = match self.fault(RenderFault::ArenaUnreserved) {
            true => 0,
            false => reserve,
        };
        Writer {
            bytes: Vec::with_capacity(reserve),
            ..Writer::default()
        }
    }
}

#[cfg(test)]
#[test]
fn single_sample_pipelines_keep_only_the_binding_handles() {
    let (pipeline, producer) = gpu::pipeline_sizes();
    assert_eq!(pipeline, 20);
    if cfg!(target_pointer_width = "64") {
        assert_eq!(producer, 208);
    }
    eprintln!("MadePipeline {pipeline} B, Made {producer} B");
}
