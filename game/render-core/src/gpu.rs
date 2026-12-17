//! The device resources of one generation, and the commands that make, grow and
//! fill them. Nothing here calls a GPU library: every effect is a command appended
//! to a frame.

#[path = "buffers.rs"]
pub(crate) mod buffers;
mod emit;
mod msaa;
mod named;
mod pipelines;
#[path = "zero_base.rs"]
mod zero_base;

pub(crate) use emit::Emit;
pub(crate) use msaa::Msaa;

pub(crate) use crate::frame::{extent, whole, Writer};
use crate::layers::{self, LayerWrite};
use crate::mirror::{self, Mirror};
use crate::pixel::PixelHook;
use crate::poses::{self, Poses};
use crate::producer::{Registered, Sampled};
use crate::records;
use crate::renderer::{RenderFault, Slot};
use exact_game_core::data::{KeyMap, OrderedMap, PackKey};
use exact_gpu_device::*;
use std::any::Any;
#[cfg(debug_assertions)]
use std::cell::Cell;

/// The renderer allocates every handle it makes from this index (`1 << 20`) up,
/// in each kind.
///
/// Hosts should keep fixed/long-lived handles (such as render targets and
/// static bind groups) below `HANDLE_BASE`, and if a host ever allocates
/// monotonically growing per-frame handles (remembering that
/// `exact_gpu_device::Command::Destroy` permanently retires indices and never
/// allows modulo wraparound), allocate either from a disjoint high range
/// (e.g. `0x4000_0000..`) or—better—keep persistent bind groups alive across
/// frames and only recreate them on resize.
pub const HANDLE_BASE: u32 = 1 << 20;

/// The default format of a view's single-sample render target. A host can
/// select another encoded format with [`crate::Renderer::set_target_format`].
pub const TARGET_FORMAT: Format = Format::Rgba8Unorm;

/// The format of a target that carries linear light from one pass to the next
/// ([`crate::PassTarget::Linear`]): renderable, blendable and filterable on every
/// WebGPU device, and keeping values above one and below an 8-bit level.
pub const LINEAR_FORMAT: Format = Format::Rgba16Float;

/// How many textures of earlier passes one pass may read.
pub const MAX_READS: usize = 4;

/// The bytes of a pass's uniforms: its camera's matrix, its target's size, the
/// phase, the first slot of the pose buffer's second range, and the matrix each
/// texture it reads was drawn through.
pub(crate) const GLOBALS_BYTES: u64 = 80 + 64 * MAX_READS as u64;

/// What the core's group and every producer share.
struct Base {
    layout: Handle<BindGroupLayout>,
    globals: Handle<Buffer>,
    /// The two generations of poses, and the slots each holds of the two ranges.
    pose: Option<[Handle<Buffer>; 2]>,
    capacity: (u32, u32),
}

#[derive(Clone, Copy)]
struct MadePipeline {
    handle: Handle<RenderPipeline>,
    inputs: Option<Handle<BindGroupLayout>>,
}

/// Registration selects the upload function so single-level games omit mip commands.
type MakeImage = fn(&mut Gpu, &mut Writer, &Image) -> (Handle<Texture>, Handle<TextureView>);

pub(crate) struct Image {
    pub binding: u32,
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
    pub levels: u32,
    pub make: MakeImage,
}

impl Image {
    /// The command uses a u32 range and the frame's Vec uses signed pointer offsets.
    pub fn fits(offset: usize, length: usize) -> bool {
        let limit = (u32::MAX as usize).min(isize::MAX as usize);
        offset.checked_add(length).is_some_and(|end| end <= limit)
    }
}

/// One producer's resources.
struct Made {
    layout: Handle<BindGroupLayout>,
    pipelines: Vec<MadePipeline>,
    textures: Vec<(u32, Handle<Texture>, Handle<TextureView>)>,
    samplers: Vec<(u32, Handle<Sampler>)>,
    input_sampler: Option<Handle<Sampler>>,
    /// Each geometry's vertex buffer, and its index buffer when it has one, with
    /// their sizes in bytes.
    geometry: Vec<(Sized, Option<IndexBuffer>)>,
    /// Records, the draw order and payloads: each buffer, and its capacity in
    /// elements.
    buffers: [Option<(Handle<Buffer>, u32)>; 3],
    /// The core's group with each generation as the tick now, and the producer's.
    groups: Option<([Handle<BindGroup>; 2], Handle<BindGroup>)>,
    inputs: Option<Box<KeyMap<u32, KeyMap<u32, Inputs>>>>,
    extra: Option<Box<buffers::Buffers>>,
}

impl Made {
    #[inline(always)]
    fn bindings(&self, payload: Handle<Buffer>, bytes: u64, extra: usize) -> Vec<Binding> {
        let count = 1 + extra + self.textures.len() + self.samplers.len();
        let mut entries = Vec::with_capacity(count);
        entries.push(whole(0, payload, bytes));
        entries
    }
}

type Inputs = (Handle<BindGroup>, Vec<Handle<TextureView>>);
/// A lazy pipeline's layout, shader and whether it omits depth, until a frame
/// draws a batch on it.
type PendingPipeline = (Handle<PipelineLayout>, Handle<ShaderModule>, bool);

/// A buffer, and its size in bytes.
type Sized = (Handle<Buffer>, u64);
type IndexBuffer = (Handle<Buffer>, IndexFormat, u64);

/// What a frame presents to: a surface keeps its place across the textures it is
/// given; a texture presented without one is known by its index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TargetKey {
    Surface(u32),
    Texture(u32),
}
#[rustfmt::skip] impl PackKey for TargetKey { #[inline(always)] fn pack(self) -> u64 { match self { Self::Surface(i) => i as u64, Self::Texture(i) => (1 << 32) | i as u64 } } #[inline(always)] fn unpack(r: u64) -> Self { if r >> 32 == 0 { Self::Surface(r as u32) } else { Self::Texture(r as u32) } } }

struct Target {
    texture: Handle<Texture>,
    view: Handle<TextureView>,
    pixels: [u32; 2],
}

/// A texture a schedule named and the renderer made.
struct Named {
    texture: Handle<Texture>,
    view: Handle<TextureView>,
    size: [u32; 2],
    format: Format,
    attachment: Option<(Handle<Texture>, Handle<TextureView>)>,
}

type Attachment = (Handle<Texture>, Handle<TextureView>);

struct Attachments {
    /// Counts for view targets and named colour targets, respectively.
    users: [usize; 2],
    depth: Option<Attachment>,
}

/// Alternate pipeline tables by sample count and whether the pass omits depth.
struct PipelineVariants {
    shader: Handle<ShaderModule>,
    plain: Handle<PipelineLayout>,
    tables: [Option<Vec<MadePipeline>>; 4],
}

type VariantSlots = Vec<Option<Box<PipelineVariants>>>;
#[derive(Default)]
struct NamedTargets {
    views: KeyMap<u32, OrderedMap<&'static str, Named>>,
    release: Option<fn(&mut Gpu, &mut Writer, u32)>,
}

pub(crate) struct Gpu {
    /// The pixel clear's key, where the session installed keys.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) pixel_key: Option<exact_gpu_device::ShaderKey>,
    pub(crate) globals_bytes: u64,
    pub(crate) target_format: Format,
    generation: u32,
    /// The newest generation the renderer has held, which a rebuild to an
    /// earlier one keeps.
    newest: u32,
    /// Layer writes asked for and not yet written whole, in the order asked.
    pub writes: Vec<LayerWrite>,
    pub external: bool,
    /// Writes rows of layers into a frame, once a producer's array is made.
    pub layer_write: Option<fn(&mut crate::Renderer, &mut Writer)>,
    /// The bytes a frame writes into layers, at most.
    pub bound: u32,
    /// Bytes frames of this generation wrote into layers, in development builds.
    #[cfg(debug_assertions)]
    pub layer_bytes: u64,
    next: u32,
    /// The seeded faults a pipeline is made with.
    pub faults: u128,
    base: Option<Base>,
    made: Vec<Made>,
    /// Bounded by targets in the renderer's declared pass schedule.
    targets: KeyMap<TargetKey, Target>,
    /// Bounded by pixel sizes among the renderer's attached targets.
    attachments: KeyMap<[u32; 2], Attachments>,
    #[cfg(debug_assertions)]
    pub(crate) attachment_size_visits: u64,
    /// Bounded by the named pass targets declared in the renderer's pass schedule.
    named: Option<Box<NamedTargets>>,
    /// Alternate pipelines supply their drop glue only where a pass uses them.
    variants: Option<Box<dyn Any + Send>>,
    /// Each producer's lazy pipelines no frame has drawn, by pipeline index, and
    /// how many wait: bounded by the lazy pipelines producers registered.
    lazy: Vec<Vec<Option<PendingPipeline>>>,
    lazy_left: usize,
    pub(crate) eager_pipelines: bool,
    #[cfg(debug_assertions)]
    lazy_visits: u64,
    pub(crate) transient: bool,
    pub(crate) has_lit_post: bool,
    msaa: Option<Box<Msaa>>,
    pub(crate) zero_base: zero_base::ZeroBase,
    #[cfg(debug_assertions)]
    named_made: u64,
    #[cfg(debug_assertions)]
    named_released: u64,
    #[cfg(debug_assertions)]
    named_visited: Cell<u64>,
    #[cfg(debug_assertions)]
    pub(crate) sampling_lookup_comparisons: Cell<u64>,
    #[cfg(debug_assertions)]
    pub(crate) sampling_bind_comparisons: Cell<u64>,
}

#[inline(never)]
pub(crate) fn bind_fragment(entries: &mut Vec<BindingLayout>, binding: u32, kind: BindingKind) {
    entries.push(BindingLayout {
        binding,
        visibility: Stages::Fragment,
        kind,
    });
}

fn storage(binding: u32, visibility: Stages) -> BindingLayout {
    BindingLayout {
        binding,
        visibility,
        kind: BindingKind::StorageRead,
    }
}

impl Gpu {
    /// The resources of `generation` after this one's device was lost: in its
    /// target format, and keeping the newest generation either held.
    pub(crate) fn after(&self, generation: u32, transient: bool) -> Gpu {
        let mut gpu = Gpu::new(generation, transient, self.target_format);
        gpu.newest = self.newest.max(generation);
        gpu.eager_pipelines = self.eager_pipelines;
        gpu.zero_base.prepare = self.zero_base.prepare;
        gpu
    }

    pub fn new(generation: u32, transient: bool, target_format: Format) -> Gpu {
        Gpu {
            #[cfg(not(target_arch = "wasm32"))]
            pixel_key: None,
            globals_bytes: GLOBALS_BYTES,
            target_format,
            generation,
            newest: generation,
            writes: Vec::new(),
            external: false,
            layer_write: None,
            bound: layers::LAYER_BYTES,
            #[cfg(debug_assertions)]
            layer_bytes: 0,
            next: HANDLE_BASE,
            faults: 0,
            base: None,
            made: Vec::new(),
            targets: KeyMap::new(),
            attachments: KeyMap::new(),
            #[cfg(debug_assertions)]
            attachment_size_visits: 0,
            named: None,
            variants: None,
            lazy: Vec::new(),
            lazy_left: 0,
            eager_pipelines: false,
            #[cfg(debug_assertions)]
            lazy_visits: 0,
            transient,
            has_lit_post: false,
            msaa: None,
            zero_base: zero_base::ZeroBase::for_target(),
            #[cfg(debug_assertions)]
            named_made: 0,
            #[cfg(debug_assertions)]
            named_released: 0,
            #[cfg(debug_assertions)]
            named_visited: Cell::new(0),
            #[cfg(debug_assertions)]
            sampling_lookup_comparisons: Cell::new(0),
            #[cfg(debug_assertions)]
            sampling_bind_comparisons: Cell::new(0),
        }
    }

    pub(crate) fn fault(&self, fault: RenderFault) -> bool {
        cfg!(debug_assertions) && self.faults & (1 << fault as u32) != 0
    }

    /// Arrays follow the immutable images in the producer's texture bindings.
    pub(crate) fn array(&self, write: &LayerWrite, registered: &Registered) -> Handle<Texture> {
        let index = registered.textures.len() + write.array as usize;
        self.made[write.slot as usize].textures[index].1
    }

    pub(crate) fn handle<K>(&mut self) -> Handle<K> {
        let handle = Handle::new(self.next, self.generation);
        self.next += 1;
        handle
    }

    #[inline(never)]
    pub(crate) fn buffer(
        &mut self,
        w: &mut Writer,
        size: u64,
        usage: BufferUsage,
    ) -> Handle<Buffer> {
        let handle = self.handle();
        let usage = usage | BufferUsage::COPY_DST;
        w.push(Command::CreateBuffer(handle, BufferDesc { size, usage }));
        handle
    }

    #[inline(never)]
    fn make_texture(
        &mut self,
        w: &mut Writer,
        size: [u32; 2],
        format: Format,
        usage: TextureUsage,
    ) -> (Handle<Texture>, Handle<TextureView>) {
        self.make_texture_sampled::<false>(w, size, format, usage, SampleCount::One, 1)
    }

    #[inline(never)]
    fn make_texture_sampled<const MIPS: bool>(
        &mut self,
        w: &mut Writer,
        size: [u32; 2],
        format: Format,
        usage: TextureUsage,
        samples: SampleCount,
        levels: u32,
    ) -> (Handle<Texture>, Handle<TextureView>) {
        let desc = TextureDesc {
            size: extent(size),
            format,
            usage,
            samples,
            layers: 0,
        };
        self.texture_with_view::<MIPS>(w, desc, levels)
    }

    #[inline(always)]
    pub(crate) fn texture_with_view<const MIPS: bool>(
        &mut self,
        w: &mut Writer,
        desc: TextureDesc,
        levels: u32,
    ) -> (Handle<Texture>, Handle<TextureView>) {
        let texture = self.handle();
        w.push(if !MIPS || levels == 1 {
            Command::CreateTexture(texture, desc)
        } else {
            Command::CreateMipTexture(texture, desc, levels)
        });
        (texture, self.full_view(w, texture))
    }

    #[inline(never)]
    fn full_view(&mut self, w: &mut Writer, texture: Handle<Texture>) -> Handle<TextureView> {
        let view = self.handle();
        w.push(Command::CreateTextureView(view, texture));
        view
    }

    pub(crate) fn immutable<const MIPS: bool>(
        &mut self,
        w: &mut Writer,
        image: &Image,
    ) -> (Handle<Texture>, Handle<TextureView>) {
        let levels = if MIPS { image.levels } else { 1 };
        let [mut width, mut height] = image.size;
        if MIPS && !Image::fits(w.bytes.len(), image.rgba.len()) {
            crate::refusal::mip_texture(image.binding, width, height, levels as usize);
        }
        let (texture, view) = self.make_texture_sampled::<MIPS>(
            w,
            image.size,
            Format::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_DST,
            SampleCount::One,
            levels,
        );
        let mut bytes = w.arena(&image.rgba);
        w.written += image.rgba.len() as u64;
        for mip in 0..levels {
            let region = Rect {
                x: 0,
                y: 0,
                width,
                height,
            };
            let pitch = width * 4;
            if MIPS {
                bytes.length = pitch * height;
            }
            w.push(if mip == 0 {
                Command::WriteTexture(texture, region, bytes, pitch, 0)
            } else {
                Command::WriteTextureMip(texture, region, bytes, pitch, 0, mip)
            });
            if MIPS {
                bytes.offset += bytes.length;
                [width, height] = crate::producer::next_mip([width, height]);
            }
        }
        (texture, view)
    }

    /// The first slot of the pose buffer's second range.
    pub fn instance_base(&self) -> u32 {
        self.base.as_ref().map_or(0, |base| base.capacity.0)
    }

    /// Makes what does not exist yet and what a table outgrew, then writes every
    /// run a sync marked.
    #[inline(never)]
    pub fn prepare<const MULTI: bool>(
        &mut self,
        w: &mut Writer,
        poses: &mut Poses,
        slots: &mut [Slot],
        mut pixel: Option<&mut dyn PixelHook>,
    ) {
        self.external = false;
        if self.base.is_none() {
            let layout = self.handle();
            let entries = vec![
                BindingLayout {
                    binding: 0,
                    visibility: Stages::VertexFragment,
                    kind: BindingKind::Uniform,
                },
                storage(1, Stages::Vertex),
                storage(2, Stages::Vertex),
                storage(3, Stages::Vertex),
                storage(4, Stages::Vertex),
            ];
            w.push(Command::CreateBindGroupLayout(layout, entries));
            let globals = self.buffer(w, self.globals_bytes, BufferUsage::UNIFORM);
            self.base = Some(Base {
                layout,
                globals,
                pose: None,
                capacity: (0, 0),
            });
        }
        // A record of an entity that has no pose yet reads the identity.
        let mut max_entities = 0;
        for slot in slots.iter() {
            max_entities = max_entities.max(slot.store.entities());
        }
        poses.cover(max_entities);
        let (entities, instances) = poses.lens();
        let base = self.base.as_ref().expect("made above");
        let (layout, globals, old) = (base.layout, base.globals, base.pose);
        // A buffer grows and never shrinks.
        let want = (
            mirror::capacity(entities).max(base.capacity.0),
            mirror::capacity(instances).max(base.capacity.1),
        );
        let pose_bytes = (want.0 + want.1) as u64 * poses::POSE_BYTES as u64;
        let regrown = old.is_none() || base.capacity != want;
        let pose = if regrown {
            if let Some(old) = old {
                w.destroy(Kind::Buffer, old[0]);
                w.destroy(Kind::Buffer, old[1]);
            }
            let pose = [
                self.buffer(w, pose_bytes, BufferUsage::STORAGE),
                self.buffer(w, pose_bytes, BufferUsage::STORAGE),
            ];
            let base = self.base.as_mut().expect("made above");
            (base.pose, base.capacity) = (Some(pose), want);
            for generation in 0..2 {
                let [entities, instances] = poses.mirrors(generation);
                entities.mark_all();
                instances.mark_all();
            }
            pose
        } else {
            old.expect("nonzero capacity has pose buffers")
        };
        for (i, slot) in slots.iter_mut().enumerate() {
            if self.made.len() == i {
                let made = self.make::<MULTI>(w, layout, slot, pixel.as_deref_mut());
                self.made.push(made);
            }
            let store = &mut slot.store;
            let wants = [store.high(), store.ordered(), store.payloads.high()];
            let mut mirrors = [
                &mut store.records,
                &mut store.order,
                &mut store.payloads.mirror,
            ];
            debug_assert_eq!(mirrors[0].stride(), records::RECORD_BYTES);
            let mut bindings = [(Handle::new(0, 0), 0); 3];
            let mut grown = false;
            for (b, mirror) in mirrors.iter_mut().enumerate() {
                let have = self.made[i].buffers[b];
                let stride = mirror.stride() as u64;
                // Between frames a table can outgrow its buffer and shrink back
                // before upload. Drop retired rows even when reusing the buffer.
                if !self.fault(RenderFault::RetainedMirrorTails) {
                    mirror.truncate(wants[b]);
                }
                let (buffer, capacity) = match have {
                    Some(pair) if pair.1 >= wants[b] => pair,
                    _ => {
                        if let Some((old, _)) = have {
                            w.destroy(Kind::Buffer, old);
                        }
                        let capacity = mirror::capacity(wants[b]);
                        let buffer = self.buffer(w, stride * capacity as u64, BufferUsage::STORAGE);
                        self.made[i].buffers[b] = Some((buffer, capacity));
                        mirror.mark_all();
                        grown = true;
                        (buffer, capacity)
                    }
                };
                bindings[b] = (buffer, stride * capacity as u64);
                if self.fault(RenderFault::FrameWhole) {
                    mirror.mark_all();
                }
                if b == 2 && have.is_some() && self.fault(RenderFault::PayloadNotUploaded) {
                    mirror.drain(|_, _| {});
                }
                w.upload(buffer, 0, mirror);
            }
            if grown || regrown {
                let [records, order, payload] = bindings;
                if let Some((core, own)) = self.made[i].groups.take() {
                    w.destroy(Kind::BindGroup, core[0]);
                    w.destroy(Kind::BindGroup, core[1]);
                    if self.made[i].extra.is_none() {
                        w.destroy(Kind::BindGroup, own);
                    }
                }
                let own = if self.made[i].extra.is_none() {
                    let entries =
                        self.made[i].bindings(payload.0, payload.1, usize::from(pixel.is_some()));
                    self.group(w, i, entries, pixel.as_deref())
                } else {
                    Handle::new(0, 0)
                };
                // Group `g` reads generation `g` as the tick now.
                let mut core = [Handle::new(0, 0); 2];
                for (now, slot_group) in core.iter_mut().enumerate() {
                    let group = self.handle();
                    let entries = vec![
                        whole(0, globals, self.globals_bytes),
                        whole(1, pose[now ^ 1], pose_bytes),
                        whole(2, pose[now], pose_bytes),
                        whole(3, records.0, records.1),
                        whole(4, order.0, order.1),
                    ];
                    w.push(Command::CreateBindGroup(group, layout, entries));
                    *slot_group = group;
                }
                self.made[i].groups = Some((core, own));
            }
            for (n, g) in slot.registered.geometry.iter_mut().enumerate() {
                let ((vertex, _), index) = self.made[i].geometry[n];
                w.upload(vertex, 0, &mut g.vertices);
                if let (Some(m), Some((mut buffer, format, _))) = (&mut g.indices, index) {
                    if format == IndexFormat::Uint16 && m.stride() == 4 {
                        w.destroy(Kind::Buffer, buffer);
                        let size = u64::from(g.elements) * 4;
                        buffer = self.buffer(w, size, BufferUsage::INDEX);
                        self.made[i].geometry[n].1 = Some((buffer, IndexFormat::Uint32, size));
                    }
                    w.upload(buffer, 0, m);
                }
            }
        }
        for (generation, buffer) in pose.into_iter().enumerate() {
            let [entities, instances] = poses.mirrors(generation);
            if self.fault(RenderFault::PoseUploadPerRow) {
                entities.drain(|start, bytes| {
                    let (rows, _) = bytes.as_chunks::<{ poses::POSE_BYTES }>();
                    for (i, pose) in rows.iter().enumerate() {
                        let offset = (start as usize + i) * poses::POSE_BYTES;
                        w.write(buffer, offset as u64, pose);
                    }
                });
            } else {
                w.upload(buffer, 0, entities);
            }
            w.upload(buffer, want.0, instances);
        }
    }

    /// Completes a producer's bindings after its payload and optional view buffers.
    #[inline(never)]
    fn group(
        &mut self,
        w: &mut Writer,
        i: usize,
        mut entries: Vec<Binding>,
        pixel: Option<&dyn PixelHook>,
    ) -> Handle<BindGroup> {
        let group = self.handle();
        let made = &self.made[i];
        for &(binding, _, view) in &made.textures {
            entries.push(Binding {
                binding,
                resource: BindingResource::Texture(view),
            });
        }
        for &(binding, sampler) in &made.samplers {
            entries.push(Binding {
                binding,
                resource: BindingResource::Sampler(sampler),
            });
        }
        if let Some(pixel) = pixel {
            pixel.bind_uniform(i, &mut entries);
        }
        w.push(Command::CreateBindGroup(group, made.layout, entries));
        group
    }

    /// Whether preparation has made the first device resources.
    pub(crate) fn made_any(&self) -> bool {
        self.base.is_some()
    }

    /// Creates a shader module: by its key where the session installed keys, its
    /// executor compiling no source, and from its text where it did not. A page's
    /// device compiles source, its wire has no keyed command, and it calls none.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn module(
        &mut self,
        w: &mut Writer,
        shader: Handle<ShaderModule>,
        text: &str,
        key: Option<exact_gpu_device::ShaderKey>,
    ) {
        let requires = Capabilities::default();
        if let Some(key) = key.filter(|_| !self.fault(RenderFault::TextForKeys)) {
            return w.push(Command::CreateBakedShaderModule(shader, key, requires));
        }
        let source = w.arena(text.as_bytes());
        w.push(Command::CreateShaderModule(shader, source, requires));
    }

    fn shader(
        &mut self,
        w: &mut Writer,
        text: &str,
        #[cfg(not(target_arch = "wasm32"))] key: Option<exact_gpu_device::ShaderKey>,
    ) -> Handle<ShaderModule> {
        let shader = self.handle();
        #[cfg(not(target_arch = "wasm32"))]
        self.module(w, shader, text, key);
        #[cfg(target_arch = "wasm32")]
        {
            let source = w.arena(text.as_bytes());
            w.push(Command::CreateShaderModule(
                shader,
                source,
                Capabilities::default(),
            ));
        }
        shader
    }

    /// Writes a pass's uniforms.
    pub fn globals(&mut self, w: &mut Writer, bytes: &[u8]) {
        let globals = self.base.as_ref().expect("prepared").globals;
        w.write(globals, 0, bytes);
    }

    /// The view a frame for `target` draws colour into, made when the target is
    /// new or its texture is another.
    #[inline(never)]
    pub fn target(
        &mut self,
        w: &mut Writer,
        target: &PresentTarget,
        pixels: [u32; 2],
    ) -> Handle<TextureView> {
        let (key, texture) = Gpu::key(target);
        let known = self.targets.get(key);
        if let Some(target) = known.filter(|t| t.texture == texture && t.pixels == pixels) {
            return target.view;
        }
        let old = self.targets.remove(key);
        if let Some(old) = &old {
            w.destroy(Kind::TextureView, old.view);
        }
        let view = self.full_view(w, texture);
        let target = Target {
            texture,
            view,
            pixels,
        };
        self.targets.set(key, target);
        if old.as_ref().is_none_or(|old| old.pixels != pixels) {
            self.add_size(pixels, false);
            if let Some(old) = old {
                self.release_size(w, old.pixels, None);
            }
        }
        view
    }

    /// Destroys what was made for a target: its view, and the depth texture of
    /// its size when nothing else is that size. Gives the target's size.
    pub fn retire(&mut self, w: &mut Writer, target: &PresentTarget) -> Option<[u32; 2]> {
        if self.fault(RenderFault::RetireKeeps) {
            return None;
        }
        let old = self.targets.remove(Gpu::key(target).0)?;
        w.destroy(Kind::TextureView, old.view);
        self.release_size(w, old.pixels, None);
        Some(old.pixels)
    }

    fn add_size(&mut self, size: [u32; 2], named: bool) {
        #[cfg(debug_assertions)]
        {
            self.attachment_size_visits += 1;
        }
        let at = usize::from(named);
        if let Some(row) = self.attachments.get_mut(size) {
            row.users[at] += 1;
        } else {
            let mut users = [0; 2];
            users[at] = 1;
            self.attachments
                .set(size, Attachments { users, depth: None });
        }
    }

    /// Releases a target of `size`: a presentation target's, or a named target
    /// of the view `named` gives.
    fn release_size(&mut self, w: &mut Writer, size: [u32; 2], named: Option<u32>) {
        #[cfg(debug_assertions)]
        {
            self.attachment_size_visits += 1;
        }
        let shared = self.fault(RenderFault::SharedDepth);
        let row = self
            .attachments
            .get_mut(size)
            .expect("a retained attachment size");
        row.users[usize::from(named.is_some())] -= 1;
        let unused = row.users == [0; 2];
        let release_depth = row.users[0] == 0 && (!shared || unused);
        if let Some((texture, view)) = row.depth.filter(|_| release_depth) {
            row.depth = None;
            w.destroy(Kind::TextureView, view);
            w.destroy(Kind::Texture, texture);
        }
        if unused {
            self.attachments.erase(size);
        }
        if let Some(retired) = self.msaa.as_deref().map(|msaa| msaa.ops.retired) {
            retired(self, w, size, named);
        }
    }

    /// The depth view colour of a size is drawn against, made when there is none.
    #[inline(never)]
    pub fn depth(&mut self, w: &mut Writer, pixels: [u32; 2]) -> Handle<TextureView> {
        if let Some((_, view)) = self.attachments.get(pixels).and_then(|size| size.depth) {
            return view;
        }
        let (texture, view) = self.make_texture(
            w,
            pixels,
            Format::Depth32Float,
            TextureUsage::RENDER_ATTACHMENT,
        );
        self.attachments
            .get_mut(pixels)
            .expect("a retained attachment size")
            .depth = Some((texture, view));
        view
    }

    /// The textures a producer's own group holds, which a pass it draws in
    /// declares it reads.
    pub fn reads(&self, i: usize) -> impl Iterator<Item = Handle<Texture>> + '_ {
        self.made[i].textures.iter().map(|(_, texture, _)| *texture)
    }
}

#[cfg(test)]
pub(crate) fn pipeline_sizes() -> (usize, usize) {
    (size_of::<MadePipeline>(), size_of::<Made>())
}

#[test]
fn seeded_mip_chain_overflow_is_refused_without_allocating_the_pixels() {
    let end = if usize::BITS == 32 {
        i32::MAX as usize
    } else {
        u32::MAX as usize
    };
    assert!(Image::fits(end - 4, 4));
    assert!(!Image::fits(end - 4, 8));
    assert!(!Image::fits(usize::MAX, 4));
}

impl crate::Renderer {
    /// After a lost device: rebuilds in `generation`, as
    /// [`crate::Renderer::rebuild`] does, and fixes `format` as the new
    /// generation's target format, before anything in it is made: a host's new
    /// surface may take another format. The format changes only with the
    /// generation. Refused before anything changes: a format
    /// [`crate::Renderer::set_target_format`] refuses, and a generation no
    /// later than the newest the renderer has held, even after a rebuild to an
    /// earlier one.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn rebuild_for(&mut self, generation: u32, format: Format) -> Result<(), String> {
        if !matches!(format, Format::Rgba8Unorm | Format::Bgra8Unorm) {
            return Err(format!(
                "unsupported game target format {format:?}; fix: use Rgba8Unorm or Bgra8Unorm"
            ));
        }
        if generation <= self.gpu.newest && !self.fault(RenderFault::RetargetInPlace) {
            return Err(format!(
                "generation {generation} is no later than {}; fix: rebuild_for a new generation",
                self.gpu.newest
            ));
        }
        self.rebuild(generation);
        self.gpu.target_format = format;
        self.target_format_fixed = true;
        Ok(())
    }
}
