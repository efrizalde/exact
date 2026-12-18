use crate::{
    convert as cv, ffi,
    hazards::{Access, Scope, Stage, shader_stages},
    *,
};
use ash::vk;
use ash::vk::PipelineCreationFeedbackFlags as FeedbackFlags;
use std::{
    collections::HashMap,
    ffi::CString,
    hash::{BuildHasherDefault, Hasher},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct FxHasher(u64);

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517cc1b727220a95);
        }
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(i)).wrapping_mul(0x517cc1b727220a95);
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517cc1b727220a95);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

pub(super) type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;
pub(super) type FxSet<K> = std::collections::HashSet<K, BuildHasherDefault<FxHasher>>;

#[cfg(all(test, feature = "corpus"))]
#[path = "../tests/support/probe_pipeline.rs"]
pub(crate) mod probe;
mod warm;
pub(super) use warm::Launch;
#[cfg(all(test, feature = "corpus"))]
pub(super) use warm::RUN;

pub(super) type Objects = FxMap<(u32, u32), Object>;

pub(super) struct Resources<'a> {
    pub live: &'a Objects,
    pub staged: &'a Objects,
}

impl Resources<'_> {
    pub fn get(&self, kind: Kind, index: u32) -> Option<&Object> {
        let key = (kind as u32, index);
        self.staged.get(&key).or_else(|| self.live.get(&key))
    }
}

macro_rules! resources {
    ($($kind:ident ($name:ident, $ty:ty)),+ $(,)?) => {
        pub(super) enum Object { $($kind(Rc<$ty>)),+ }
        impl Resources<'_> {$(
            pub fn $name(&self, index: u32) -> &Rc<$ty> {
                let object = self.get(Kind::$kind, index).expect("validated resource");
                let Object::$kind(value) = object else { unreachable!("validated resource kind") };
                value
            }
        )+}
    };
}
resources! {
    Buffer(buffer, ffi::Buffer),
    Texture(texture, Texture),
    TextureView(view, View),
    Sampler(sampler, Sampler),
    ShaderModule(shader, Shader),
    BindGroupLayout(group_layout, GroupLayout),
    BindGroup(group, Group),
    PipelineLayout(pipeline_layout, PipelineLayout),
    RenderPipeline(pipeline, Pipeline),
    ComputePipeline(compute_pipeline, ComputeState),
}

pub(super) struct Shader {
    pub artifact: BakedVulkanShader,
    /// The module of each reflected entry, in the reflection's order.
    pub modules: Vec<ffi::Owned<vk::ShaderModule>>,
    /// `OpExecutionMode LocalSize` for each `Stages::Compute` entry, `None` for other stages.
    pub local_sizes: Vec<Option<[u32; 3]>>,
}

pub(super) enum TextureImage {
    Allocated(ffi::Image),
    Transient(ffi::transient::TransientImage),
}

impl TextureImage {
    pub fn raw(&self) -> vk::Image {
        match self {
            Self::Allocated(image) => image.raw(),
            Self::Transient(image) => image.raw(),
        }
    }

    pub fn allocated(&self) -> &ffi::Image {
        match self {
            Self::Allocated(image) => image,
            Self::Transient(_) => unreachable!("transfer on transient attachment"),
        }
    }
}

pub(super) struct Texture {
    pub raw: TextureImage,
    pub desc: TextureDesc,
    pub levels: u32,
}

impl Texture {
    pub fn range(
        &self,
        mip: u32,
        levels: u32,
        layer: u32,
        layers: u32,
    ) -> vk::ImageSubresourceRange {
        vk::ImageSubresourceRange::default()
            .aspect_mask(if self.desc.format == Format::Depth32Float {
                vk::ImageAspectFlags::DEPTH
            } else {
                vk::ImageAspectFlags::COLOR
            })
            .base_mip_level(mip)
            .level_count(levels)
            .base_array_layer(layer)
            .layer_count(layers)
    }

    pub fn new(cx: &Rc<ffi::Context>, desc: &TextureDesc, levels: u32) -> Result<Self, ffi::Error> {
        let usage = cv::texture_usage(desc, cx.platform().is_some());
        let format = cv::format(desc.format);
        let samples = cv::samples(desc.samples);
        let layers = desc.layers.max(1);
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(extent(desc.size))
            .mip_levels(levels)
            .array_layers(layers)
            .samples(samples)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let raw = if desc.usage.contains(TextureUsage::TRANSIENT) {
            TextureImage::Transient(cx.transient_image(&info)?)
        } else {
            TextureImage::Allocated(cx.image(&info)?)
        };
        Ok(Self {
            raw,
            desc: desc.clone(),
            levels,
        })
    }
}

pub(super) fn extent(size: Size) -> vk::Extent3D {
    vk::Extent3D {
        width: size.width,
        height: size.height,
        depth: 1,
    }
}

pub(super) struct View {
    /// The executor's own identity for the view, never reused on the device; a driver may
    /// give separately created views one handle value.
    pub id: legacy::ViewId,
    sampled: Option<ffi::Owned<vk::ImageView>>,
    attachment: Option<ffi::Owned<vk::ImageView>>,
    pub desc: TextureDesc,
    pub base_mip: u32,
    pub mip_count: u32,
    #[cfg(all(test, feature = "surface-tests"))]
    _retained: Option<Rc<Texture>>,
    pub texture_index: u32,
}

impl View {
    fn new(
        cx: &Rc<ffi::Context>,
        texture: Rc<Texture>,
        texture_index: u32,
        id: legacy::ViewId,
        counters: &mut Counters,
    ) -> Result<Self, ffi::Error> {
        let usage = texture.desc.usage;
        let layers = texture.desc.layers;
        let create = |levels, counters: &mut Counters| {
            let info = vk::ImageViewCreateInfo::default()
                .view_type(if layers == 0 {
                    vk::ImageViewType::TYPE_2D
                } else {
                    vk::ImageViewType::TYPE_2D_ARRAY
                })
                .image(texture.raw.raw())
                .format(cv::format(texture.desc.format))
                .subresource_range(texture.range(0, levels, 0, layers.max(1)));
            let view = cx.view(&info)?;
            counters.views(1);
            Ok::<_, ffi::Error>(view)
        };
        let sampled = (usage.contains(TextureUsage::TEXTURE_BINDING)
            || usage.contains(TextureUsage::STORAGE_BINDING))
        .then(|| create(texture.levels, counters))
        .transpose()?;
        let attachment = (usage.contains(TextureUsage::RENDER_ATTACHMENT)
            && (sampled.is_none() || texture.levels > 1))
            .then(|| create(1, counters))
            .transpose()?;
        let mip_count = texture.levels;
        Ok(Self {
            id,
            sampled,
            attachment,
            desc: texture.desc.clone(),
            base_mip: 0,
            mip_count,
            #[cfg(all(test, feature = "surface-tests"))]
            _retained: (cx.trace.borrow().seed == crate::trace::Seed::RetainTexture)
                .then_some(texture),
            texture_index,
        })
    }

    fn new_mip(
        cx: &Rc<ffi::Context>,
        texture: Rc<Texture>,
        texture_index: u32,
        base_mip: u32,
        mip_count: u32,
        id: legacy::ViewId,
        counters: &mut Counters,
    ) -> Result<Self, ffi::Error> {
        let layers = texture.desc.layers;
        let info = vk::ImageViewCreateInfo::default()
            .view_type(if layers == 0 {
                vk::ImageViewType::TYPE_2D
            } else {
                vk::ImageViewType::TYPE_2D_ARRAY
            })
            .image(texture.raw.raw())
            .format(cv::format(texture.desc.format))
            .subresource_range(texture.range(base_mip, mip_count, 0, layers.max(1)));
        let view = cx.view(&info)?;
        counters.views(1);
        Ok(Self {
            id,
            sampled: Some(view),
            attachment: None,
            desc: texture.desc.clone(),
            base_mip,
            mip_count,
            #[cfg(all(test, feature = "surface-tests"))]
            _retained: (cx.trace.borrow().seed == crate::trace::Seed::RetainTexture)
                .then_some(texture),
            texture_index,
        })
    }

    pub fn attachment(&self) -> vk::ImageView {
        self.attachment
            .as_ref()
            .or(self.sampled.as_ref())
            .expect("attachment or shared view")
            .raw
    }

    pub fn mip_size(&self) -> Size {
        Size {
            width: (self.desc.size.width >> self.base_mip).max(1),
            height: (self.desc.size.height >> self.base_mip).max(1),
        }
    }
}

pub(super) struct Sampler {
    raw: ffi::Owned<vk::Sampler>,
    pub compare: bool,
    /// Linear filtering at any level.
    pub linear: bool,
}

impl Sampler {
    fn new(cx: &Rc<ffi::Context>, d: &SamplerDesc, anisotropy: u8) -> Result<Self, ffi::Error> {
        let address = cv::address(d.address);
        let effective = cx.profile.clamp_anisotropy(anisotropy);
        let info = vk::SamplerCreateInfo::default()
            .min_filter(cv::filter(d.min))
            .mag_filter(cv::filter(d.mag))
            .mipmap_mode(cv::mipmap(d.mipmap))
            .max_lod(32.)
            .address_mode_u(address)
            .address_mode_v(address)
            .address_mode_w(address)
            .anisotropy_enable(effective > 1)
            .max_anisotropy(f32::from(effective))
            .compare_enable(d.compare.is_some())
            .compare_op(cv::compare(d.compare.unwrap_or(Compare::Never)));
        Ok(Self {
            raw: cx.sampler(&info)?,
            compare: d.compare.is_some(),
            linear: [d.min, d.mag, d.mipmap].contains(&Filter::Linear),
        })
    }
}

pub(super) struct GroupLayout {
    raw: ffi::Owned<vk::DescriptorSetLayout>,
    entries: BTreeMap<u32, BindingLayout>,
}

impl GroupLayout {
    fn new(cx: &Rc<ffi::Context>, entries: &[BindingLayout]) -> Result<Self, ffi::Error> {
        let slots: Vec<_> = entries
            .iter()
            .map(|e| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(e.binding)
                    .descriptor_type(cv::binding(e.kind))
                    .descriptor_count(1)
                    .stage_flags(cv::stages(e.visibility))
            })
            .collect();
        #[cfg(all(test, feature = "corpus"))]
        if crate::model::matched().layout {
            return Self::flagged(cx, entries, &slots);
        }
        #[cfg(test)]
        crate::model::matched()
            .log(|| format!("set layout: flags none, nothing chained, {slots:?}"));
        let raw = cx.set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&slots))?;
        Ok(Self {
            raw,
            entries: entries.iter().map(|e| (e.binding, e.clone())).collect(),
        })
    }
}

pub(super) struct SampledImage {
    pub texture: u32,
    pub base_mip: u32,
    pub mip_count: u32,
    pub storage: bool,
    pub stages: Stage,
    #[cfg(test)]
    pub format: Format,
    #[cfg(all(test, feature = "surface-tests"))]
    _retained: Option<Rc<View>>,
}

pub(super) struct Group {
    _pool: ffi::Owned<vk::DescriptorPool>,
    pub set: vk::DescriptorSet,
    pub buffers: Vec<(u32, Scope, bool)>,
    pub images: Vec<SampledImage>,
    #[cfg(test)]
    pub linear_sampler: bool,
    #[cfg(all(test, feature = "surface-tests"))]
    _retained_buffers: Vec<Rc<ffi::Buffer>>,
}

impl Group {
    fn new(
        cx: &Rc<ffi::Context>,
        layout: &GroupLayout,
        entries: &[Binding],
        r: &Resources<'_>,
    ) -> Result<Self, ffi::Error> {
        let mut slots = Vec::with_capacity(entries.len());
        let mut counts = BTreeMap::new();
        let mut buffers = Vec::new();
        let mut images = Vec::new();
        #[cfg(test)]
        let mut linear_sampler = false;
        #[cfg(all(test, feature = "surface-tests"))]
        let mut retained_buffers = Vec::new();
        for entry in entries {
            let binding = &layout.entries[&entry.binding];
            let kind = binding.kind;
            let stages = shader_stages(binding.visibility);
            let descriptor_type = cv::binding(kind);
            *counts.entry(descriptor_type.as_raw()).or_insert(0) += 1;
            let descriptor = match entry.resource {
                BindingResource::Buffer(h, offset, size) => {
                    let b = r.buffer(h.index);
                    let info = vk::DescriptorBufferInfo::default()
                        .buffer(b.raw())
                        .offset(offset)
                        .range(size);
                    let (access, write) = match kind {
                        BindingKind::Uniform => (Access::UNIFORM_READ, false),
                        BindingKind::StorageReadWrite => (
                            Access::SHADER_STORAGE_READ | Access::SHADER_STORAGE_WRITE,
                            true,
                        ),
                        _ => (Access::SHADER_STORAGE_READ, false),
                    };
                    buffers.push((h.index, Scope(stages, access), write));
                    #[cfg(all(test, feature = "surface-tests"))]
                    if cx.trace.borrow().seed == crate::trace::Seed::RetainBinding {
                        retained_buffers.push(b.clone());
                    }
                    ffi::Descriptor::Buffer(info)
                }
                BindingResource::Texture(h) => {
                    let view = r.view(h.index);
                    let storage = matches!(
                        kind,
                        BindingKind::StorageTextureWriteRgba16Float
                            | BindingKind::StorageTextureWriteR32Float
                            | BindingKind::StorageTextureWriteRgba8Unorm
                    );
                    let image_layout = if storage {
                        vk::ImageLayout::GENERAL
                    } else {
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
                    };
                    let info = vk::DescriptorImageInfo::default()
                        .image_view(view.sampled.as_ref().expect("validated image view").raw)
                        .image_layout(image_layout);
                    images.push(SampledImage {
                        texture: view.texture_index,
                        base_mip: view.base_mip,
                        mip_count: view.mip_count,
                        storage,
                        stages,
                        #[cfg(test)]
                        format: view.desc.format,
                        #[cfg(all(test, feature = "surface-tests"))]
                        _retained: (cx.trace.borrow().seed == crate::trace::Seed::RetainView)
                            .then(|| view.clone()),
                    });
                    ffi::Descriptor::Image(info)
                }
                BindingResource::Sampler(h) => {
                    let sampler = r.sampler(h.index);
                    #[cfg(test)]
                    {
                        linear_sampler |= !sampler.compare && sampler.linear;
                    }
                    ffi::Descriptor::Image(
                        vk::DescriptorImageInfo::default().sampler(sampler.raw.raw),
                    )
                }
            };
            slots.push((entry.binding, descriptor_type, descriptor));
        }
        let counts: Vec<_> = counts
            .into_iter()
            .map(|(ty, count)| vk::DescriptorPoolSize {
                ty: vk::DescriptorType::from_raw(ty),
                descriptor_count: count,
            })
            .collect();
        let pool = cx.descriptor_pool(
            &vk::DescriptorPoolCreateInfo::default()
                .max_sets(1)
                .pool_sizes(&counts),
        )?;
        let set = cx.descriptor_set(pool.raw, layout.raw.raw, &slots)?;
        Ok(Self {
            _pool: pool,
            set,
            buffers,
            images,
            #[cfg(test)]
            linear_sampler,
            #[cfg(all(test, feature = "surface-tests"))]
            _retained_buffers: retained_buffers,
        })
    }
}

pub(super) struct PipelineLayout {
    pub raw: ffi::Owned<vk::PipelineLayout>,
    groups: Vec<Rc<GroupLayout>>,
}

impl PipelineLayout {
    fn new(cx: &Rc<ffi::Context>, groups: Vec<Rc<GroupLayout>>) -> Result<Self, ffi::Error> {
        let handles: Vec<_> = groups.iter().map(|g| g.raw.raw).collect();
        #[cfg(test)]
        crate::model::matched().log(|| {
            let sets = handles.len();
            format!("pipeline layout: {sets} set layouts, no push constant range")
        });
        let raw =
            cx.pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&handles))?;
        Ok(Self { raw, groups })
    }
}

pub(super) struct Pipeline {
    pub raw: ffi::Owned<vk::Pipeline>,
    pub layout: Rc<PipelineLayout>,
    pub minimums: BTreeMap<(u32, u32), u64>,
    /// Whether a target's blend reads the pass's blend constant.
    pub constant: bool,
}

impl Pipeline {
    pub fn groups(&self) -> usize {
        self.layout.groups.len()
    }
}

pub(super) struct ComputeState {
    pub raw: ffi::Owned<vk::Pipeline>,
    pub layout: Rc<PipelineLayout>,
    pub minimums: BTreeMap<(u32, u32), u64>,
}

impl ComputeState {
    pub fn groups(&self) -> usize {
        self.layout.groups.len()
    }
}

/// LLP 1187 §3: independent pipelines compile together, at most this many at once.
const PIPELINE_BATCH: usize = 8;

/// A pipeline's create record as plain data of its own, which any thread assembles and
/// compiles: it borrows nothing of the frame or the device.
struct Prepared {
    desc: PipelineDesc,
    stages: Vec<(vk::ShaderStageFlags, vk::ShaderModule, CString)>,
    layout: vk::PipelineLayout,
    pass: Option<vk::RenderPass>,
    /// Whether the device reports how it made each pipeline.
    feedback: bool,
    /// What a probe makes this pipeline's record match of the reference's.
    #[cfg(test)]
    matched: crate::model::Matched,
    /// Each stage's words, where a probe makes the stages' modules afresh.
    #[cfg(all(test, feature = "corpus"))]
    fresh: Vec<Vec<u32>>,
}

/// A prepared pipeline that waits for the pipelines beside it.
struct Pending {
    command: u32,
    id: u32,
    job: Prepared,
    layout: Rc<PipelineLayout>,
    minimums: BTreeMap<(u32, u32), u64>,
    /// Whether a target's blend reads the pass's blend constant.
    constant: bool,
}

impl Prepared {
    /// The record, and the least binding sizes its entries reflect.
    fn new(
        frame: &Frame,
        desc: &PipelineDesc,
        shader: &Shader,
        layout: vk::PipelineLayout,
        pass: Option<vk::RenderPass>,
        feedback: bool,
    ) -> Result<(Self, crate::preflight::Minimums), ffi::Error> {
        let mut entries = Vec::new();
        let mut stages = Vec::new();
        for (stage, range) in [
            (Stages::Vertex, Some(desc.vertex_entry)),
            (Stages::Fragment, desc.fragment_entry),
        ] {
            let Some(range) = range else { continue };
            let name = arena(frame, range)?;
            let reflected = &shader.artifact.reflection.entries;
            let index = reflected
                .iter()
                .position(|e| e.stage == stage && e.name.as_bytes() == name)
                .expect("preflight matched the entry");
            entries.push(&reflected[index]);
            stages.push((
                cv::stages(stage),
                shader.modules[index].raw,
                CString::new(name).expect("preflight refused a null byte"),
            ));
        }
        let minimums = crate::preflight::minimums(&entries);
        #[cfg(all(test, feature = "corpus"))]
        let fresh = probe::words(&stages, shader);
        let prepared = Self {
            desc: desc.clone(),
            stages,
            layout,
            pass,
            feedback,
            #[cfg(test)]
            matched: crate::model::matched(),
            #[cfg(all(test, feature = "corpus"))]
            fresh,
        };
        #[cfg(test)]
        prepared.with_record(|info, formats| {
            let depth = desc.depth.as_ref().map(|d| cv::format(d.format));
            crate::model::pipeline(&info, formats, depth)
        });
        Ok((prepared, minimums))
    }

    /// The pipeline, and what the driver reported of its creation.
    fn compile(&self, compiler: &Arc<ffi::Compiler>, dealt: ffi::Dealt) -> Compiled {
        #[cfg(test)]
        let _returned = compiler.turn(dealt.turn);
        #[cfg(test)]
        if dealt.panics {
            panic!("seeded pipeline compilation panic");
        }
        if let Some(e) = dealt.fault {
            return (Err(e.into()), Feedback::default());
        }
        let (made, read) = self.with_record(|info, _| compiler.create(info));
        #[cfg(test)]
        let read = match dealt.feedback {
            Some((whole, stage)) if self.feedback => {
                Feedback::read(whole, &vec![stage; self.stages.len()])
            }
            _ => read,
        };
        (made.map_err(Into::into), read)
    }

    /// Assembles the create record on the calling thread's stack and gives it, with its
    /// target formats, to `create`. Beside the answer is what the driver reported of the
    /// creation.
    fn with_record<T>(
        &self,
        create: impl FnOnce(vk::GraphicsPipelineCreateInfo<'_>, &[vk::Format]) -> T,
    ) -> (T, Feedback) {
        let desc = &self.desc;
        let stages: Vec<_> = self
            .stages
            .iter()
            .map(|(stage, module, name)| {
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(*stage)
                    .module(*module)
                    .name(name)
            })
            .collect();
        let mut bindings = Vec::new();
        let mut attributes = Vec::new();
        for (slot, vertex) in desc.vertices.iter().enumerate() {
            bindings.push(vk::VertexInputBindingDescription {
                binding: slot as u32,
                stride: vertex.stride as u32,
                input_rate: cv::step(vertex.step),
            });
            for a in &vertex.attributes {
                attributes.push(vk::VertexInputAttributeDescription {
                    location: a.location,
                    binding: slot as u32,
                    format: cv::vertex(a.format),
                    offset: a.offset as u32,
                });
            }
        }
        let vertex = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&bindings)
            .vertex_attribute_descriptions(&attributes);
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(cv::topology(desc.topology))
            .primitive_restart_enable(desc.strip_index.is_some());
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let mut raster = vk::PipelineRasterizationStateCreateInfo::default()
            .cull_mode(cv::cull(desc.cull))
            .front_face(cv::front(desc.front))
            .line_width(1.);
        let mut depth = vk::PipelineDepthStencilStateCreateInfo::default();
        if let Some(d) = &desc.depth {
            depth = depth
                .depth_test_enable(d.write || d.compare != Compare::Always)
                .depth_write_enable(d.write)
                .depth_compare_op(cv::compare(d.compare));
            raster = raster
                .depth_bias_enable(d.bias_constant != 0 || d.bias_slope.value() != 0.)
                .depth_bias_constant_factor(d.bias_constant as f32)
                .depth_bias_slope_factor(d.bias_slope.value());
        }
        let sample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(cv::samples(desc.samples));
        #[cfg(test)]
        let every_sample = [u32::MAX; 2];
        #[cfg(test)]
        let sample = if self.matched.states {
            sample.sample_mask(&every_sample)
        } else {
            sample
        };
        let blends: Vec<_> = desc
            .targets
            .iter()
            .map(|t| {
                let mut flags = vk::PipelineColorBlendAttachmentState::default()
                    .color_write_mask(vk::ColorComponentFlags::from_raw(t.write_mask));
                if let Some(b) = &t.blend {
                    flags = flags
                        .blend_enable(true)
                        .src_color_blend_factor(cv::factor(b.color.src))
                        .dst_color_blend_factor(cv::factor(b.color.dst))
                        .color_blend_op(cv::operation(b.color.operation))
                        .src_alpha_blend_factor(cv::factor(b.alpha.src))
                        .dst_alpha_blend_factor(cv::factor(b.alpha.dst))
                        .alpha_blend_op(cv::operation(b.alpha.operation));
                }
                flags
            })
            .collect();
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blends);
        // Only a pipeline that reads the blend constant takes it as dynamic state.
        let constant = reads_constant(desc);
        let states = [
            vk::DynamicState::VIEWPORT,
            vk::DynamicState::SCISSOR,
            vk::DynamicState::BLEND_CONSTANTS,
            #[cfg(test)]
            vk::DynamicState::STENCIL_REFERENCE,
        ];
        let count = 2 + usize::from(constant);
        #[cfg(test)]
        let count = if self.matched.states { 4 } else { count };
        let dynamic =
            vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&states[..count]);
        let formats: Vec<_> = desc.targets.iter().map(|t| cv::format(t.format)).collect();
        let mut rendering = vk::PipelineRenderingCreateInfo::default()
            .color_attachment_formats(&formats)
            .depth_attachment_format(
                desc.depth
                    .as_ref()
                    .map_or(vk::Format::UNDEFINED, |d| cv::format(d.format)),
            );
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&sample)
            .depth_stencil_state(&depth)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(self.layout);
        let info = if let Some(pass) = self.pass {
            info.render_pass(pass)
        } else {
            info.push_next(&mut rendering)
        };
        let mut whole = vk::PipelineCreationFeedback::default();
        let mut parts = vec![vk::PipelineCreationFeedback::default(); stages.len()];
        let mut feedback = vk::PipelineCreationFeedbackCreateInfo::default()
            .pipeline_creation_feedback(&mut whole)
            .pipeline_stage_creation_feedbacks(&mut parts);
        let info = if self.feedback {
            info.push_next(&mut feedback)
        } else {
            info
        };
        #[cfg(test)]
        self.matched.log(|| {
            let entries: Vec<_> = self.stages.iter().map(|(stage, _, name)| (stage, name)).collect();
            format!(
                "pipeline: flags {:?}, stages {entries:?} with no specialization, vertex bindings {bindings:?}, attributes {attributes:?}, {assembly:?}, {viewport:?}, {raster:?}, {sample:?}, {depth:?}, blend attachments {blends:?}, dynamic states {:?}, render pass {:?}, rendering formats {formats:?}, creation feedback chained {}",
                info.flags,
                &states[..count],
                self.pass,
                self.feedback,
            )
        });
        let answer = create(info, &formats);
        if !self.feedback {
            return (answer, Feedback::default());
        }
        let stages: Vec<_> = parts.iter().map(|part| part.flags).collect();
        (answer, Feedback::read(whole.flags, &stages))
    }
}

/// A pipeline or the failure of its creation, and what the driver reported of it.
type Compiled = (Result<ffi::Made, ffi::Error>, Feedback);

/// What the driver reported of one pipeline's creation, where the profile has it report.
#[derive(Clone, Copy, Default)]
struct Feedback {
    reported: bool,
    /// The pipeline's own record says the pipeline cache served it.
    whole: bool,
    /// Every stage's record says the pipeline cache served that stage.
    stages: bool,
}

impl Feedback {
    fn read(whole: FeedbackFlags, stages: &[FeedbackFlags]) -> Self {
        let served = |f: &FeedbackFlags| {
            f.contains(FeedbackFlags::VALID | FeedbackFlags::APPLICATION_PIPELINE_CACHE_HIT)
        };
        Self {
            reported: whole.contains(FeedbackFlags::VALID),
            whole: served(&whole),
            stages: !stages.is_empty() && stages.iter().all(served),
        }
    }
}

fn reads_constant(desc: &PipelineDesc) -> bool {
    desc.targets
        .iter()
        .any(|t| t.blend.as_ref().is_some_and(BlendState::reads_constant))
}

impl<M: Mode> GraphicsQueue<M> {
    /// Makes this frame's objects. A failure names its command; nothing is kept from it.
    pub(super) fn stage(
        &mut self,
        frame: &Frame,
        pass_delta: &mut legacy::Cache,
    ) -> Result<Objects, Unstaged> {
        let mut passes = legacy::Passes {
            live: &self.passes,
            pending: pass_delta,
        };
        use Command::*;
        let mut staged = Objects::default();
        let mut pending = Vec::new();
        let feedback = self.cx.profile.feedback != crate::Path::Legacy;
        for (i, c) in frame.commands.iter().enumerate() {
            let Some((kind, id)) = create_key(c) else {
                continue;
            };
            let fail = |error: ffi::Error| Unstaged {
                command: i as u32,
                lost: error.lost(),
                error,
            };
            let cx = &self.cx;
            // Pipelines wait for those beside them. Any other object but a shader module
            // follows them, so the earliest failure is the one reported.
            let waits = matches!(c, CreateRenderPipeline(..));
            if !(waits || matches!(c, CreateBakedShaderModule(..))) {
                finish_pipelines(
                    cx,
                    &mut self.launch,
                    &mut self.counters,
                    &mut self.cache,
                    &mut pending,
                    &mut staged,
                )?;
            }
            let r = Resources {
                live: &self.objects,
                staged: &staged,
            };
            let object = match c {
                CreateBuffer(_, d) => {
                    let size = d.size.next_multiple_of(4);
                    Object::Buffer(Rc::new(
                        cx.buffer(size, cv::buffer_usage(d), ffi::MemoryLocation::GpuOnly)
                            .map_err(fail)?,
                    ))
                }
                CreateTexture(_, d) => {
                    Object::Texture(Rc::new(Texture::new(cx, d, 1).map_err(fail)?))
                }
                CreateMipTexture(_, d, levels) => {
                    Object::Texture(Rc::new(Texture::new(cx, d, *levels).map_err(fail)?))
                }
                CreateTextureView(_, h) => {
                    self.view_ids += 1;
                    #[cfg(test)]
                    if self.cx.trace.borrow().seed == crate::trace::Seed::AliasedViews {
                        self.view_ids = u64::from(h.index);
                    }
                    let texture = r.texture(h.index).clone();
                    let view = View::new(cx, texture, h.index, self.view_ids, &mut self.counters);
                    Object::TextureView(Rc::new(view.map_err(fail)?))
                }
                CreateTextureViewMip {
                    texture: h,
                    base_mip,
                    mip_count,
                    ..
                } => {
                    self.view_ids += 1;
                    let texture = r.texture(h.index).clone();
                    let view = View::new_mip(
                        cx,
                        texture,
                        h.index,
                        *base_mip,
                        *mip_count,
                        self.view_ids,
                        &mut self.counters,
                    );
                    Object::TextureView(Rc::new(view.map_err(fail)?))
                }
                CreateSampler(_, d) => {
                    Object::Sampler(Rc::new(Sampler::new(cx, d, 1).map_err(fail)?))
                }
                CreateAnisotropicSampler(_, d, anisotropy) => {
                    Object::Sampler(Rc::new(Sampler::new(cx, d, *anisotropy).map_err(fail)?))
                }
                CreateBakedShaderModule(_, key, _) => {
                    Object::ShaderModule(self.shaders[key].clone())
                }
                CreateBindGroupLayout(_, entries) => {
                    Object::BindGroupLayout(Rc::new(GroupLayout::new(cx, entries).map_err(fail)?))
                }
                CreateBindGroup(_, layout, entries) => Object::BindGroup(Rc::new(
                    Group::new(cx, r.group_layout(layout.index), entries, &r).map_err(fail)?,
                )),
                CreatePipelineLayout(_, groups) => Object::PipelineLayout(Rc::new(
                    PipelineLayout::new(
                        cx,
                        groups
                            .iter()
                            .map(|h| r.group_layout(h.index).clone())
                            .collect(),
                    )
                    .map_err(fail)?,
                )),
                CreateRenderPipeline(_, d) => {
                    let layout = r.pipeline_layout(d.layout.index).clone();
                    let pass = (cx.profile.rendering == Path::Legacy)
                        .then(|| passes.pass(cx, legacy::PassKey::pipeline(d), &mut self.counters))
                        .transpose()
                        .map_err(ffi::Error::from);
                    let prepared = pass.and_then(|pass| {
                        let shader = r.shader(d.shader.index);
                        Prepared::new(frame, d, shader, layout.raw.raw, pass, feedback)
                    });
                    match prepared {
                        Ok((job, minimums)) => pending.push(Pending {
                            command: i as u32,
                            id,
                            job,
                            layout,
                            minimums,
                            constant: reads_constant(d),
                        }),
                        // The pipelines already asked for are finished before this one fails,
                        // and a device this one lost is lost behind an earlier failure too.
                        Err(e) => {
                            let lost = e.lost();
                            finish_pipelines(
                                cx,
                                &mut self.launch,
                                &mut self.counters,
                                &mut self.cache,
                                &mut pending,
                                &mut staged,
                            )
                            .map_err(|earlier| Unstaged {
                                lost: earlier.lost || lost,
                                ..earlier
                            })?;
                            return Err(fail(e));
                        }
                    }
                    // A probe that keeps its compile threads makes the run as one batch.
                    #[cfg(test)]
                    if cx.trace.borrow().threads.is_some_and(|t| t.kept) {
                        continue;
                    }
                    if pending.len() == PIPELINE_BATCH {
                        finish_pipelines(
                            cx,
                            &mut self.launch,
                            &mut self.counters,
                            &mut self.cache,
                            &mut pending,
                            &mut staged,
                        )?;
                    }
                    continue;
                }
                CreateComputePipeline(_, d) => {
                    let layout = r.pipeline_layout(d.layout.index).clone();
                    let shader = r.shader(d.shader.index);
                    let name = arena(frame, d.entry).map_err(|e| fail(e.into()))?;
                    let reflected = &shader.artifact.reflection.entries;
                    let idx = reflected
                        .iter()
                        .position(|e| e.stage == Stages::Compute && e.name.as_bytes() == name)
                        .expect("preflight matched compute entry");
                    let cname = CString::new(name).expect("preflight refused a null byte");
                    let stage = vk::PipelineShaderStageCreateInfo::default()
                        .stage(vk::ShaderStageFlags::COMPUTE)
                        .module(shader.modules[idx].raw)
                        .name(&cname);
                    let info = vk::ComputePipelineCreateInfo::default()
                        .stage(stage)
                        .layout(layout.raw.raw);
                    let raw = cx.compute_pipeline(&info).map_err(|e| fail(e.into()))?;
                    self.counters.pipelines(1);
                    let minimums = crate::preflight::minimums(&[&reflected[idx]]);
                    Object::ComputePipeline(Rc::new(ComputeState {
                        raw,
                        layout,
                        minimums,
                    }))
                }
                _ => unreachable!("only creation commands have a key"),
            };
            self.counters.resources(1);
            staged.insert((kind as u32, id), object);
        }
        finish_pipelines(
            &self.cx,
            &mut self.launch,
            &mut self.counters,
            &mut self.cache,
            &mut pending,
            &mut staged,
        )?;
        Ok(staged)
    }
}

/// Why a frame's objects were not made.
pub(super) struct Unstaged {
    /// The earliest command that failed, and its failure.
    pub command: u32,
    pub error: ffi::Error,
    /// Whether any failure of the frame, this one or a pipeline's beside it, lost the device.
    pub lost: bool,
}

/// The refusal of a pipeline whose compilation panicked.
fn panicked() -> ffi::Error {
    let reason = "Vulkan pipeline compilation panicked; fix: submit the frame again, and report the panic if it repeats";
    ffi::Error::Refused(reason.into())
}

/// Compiles the waiting pipelines together and stages them in command order: the first on the
/// calling thread and each other on a kept thread, or on the calling thread where no kept
/// thread has begun it. Only a device whose registered shaders hold a run of vertex entries,
/// and whose saved cache did not load, keeps threads; any other makes the whole batch on the
/// calling thread. Every pipeline is finished whatever its neighbours do, and every one has
/// ended when this returns. Each comes back as a pipeline the device owns, released if the
/// batch fails, or as a failure at its command, which a panic is too. The earliest failure
/// is the one reported, and a lost device is reported beside it.
fn finish_pipelines<W: crate::presentation_mode::Warmth>(
    cx: &Rc<ffi::Context>,
    launch: &mut Launch<W>,
    counters: &mut Counters,
    report: &mut PipelineCacheReport,
    pending: &mut Vec<Pending>,
    staged: &mut Objects,
) -> Result<(), Unstaged> {
    // A batch of none, as before each object that is no pipeline, asks nothing of any thread.
    if pending.is_empty() {
        return Ok(());
    }
    let jobs = std::mem::take(pending);
    // What a test deals a pipeline's creation is dealt in command order here.
    let dealt: Vec<_> = jobs.iter().map(|_| cx.deal_pipeline()).collect();
    let compiler = cx.compiler();
    // A probe's setting has the batch's native calls run where it says, in place of below.
    #[cfg(test)]
    let probed = probe_made(cx, launch, &jobs, &compiler, &dealt);
    #[cfg(not(test))]
    let probed = None;
    let (jobs, made): (Vec<Pending>, Vec<Compiled>) = match probed {
        Some(made) => (jobs, made),
        None => {
            // A device that keeps threads and finds none, after one could not start, asks
            // again.
            if jobs.len() > 1 {
                launch.keep(cx, report.loaded);
            }
            let (said, hears) = std::sync::mpsc::channel();
            let mut waiting = Vec::with_capacity(jobs.len());
            let mut tasks = Vec::with_capacity(jobs.len());
            for (at, (p, dealt)) in jobs.into_iter().zip(dealt).enumerate() {
                let (job, compiler, said) = (p.job, compiler.clone(), said.clone());
                waiting.push((p.command, p.id, p.layout, p.minimums, p.constant));
                tasks.push(Box::new(move || {
                    let made = job.compile(&compiler, dealt);
                    // A batch that no longer listens releases the pipeline here.
                    let _ = said.send((at, made));
                }) as crate::kept::Task);
            }
            drop(said);
            launch.kept.run(tasks);
            // A compilation that panicked said nothing.
            let mut made: Vec<Option<Compiled>> = waiting.iter().map(|_| None).collect();
            for (at, compiled) in hears.try_iter() {
                made[at] = Some(compiled);
            }
            return stage_made(cx, counters, report, staged, waiting, made);
        }
    };
    let waiting = jobs
        .into_iter()
        .map(|p| (p.command, p.id, p.layout, p.minimums, p.constant))
        .collect();
    let made = made.into_iter().map(Some).collect();
    stage_made(cx, counters, report, staged, waiting, made)
}

/// A waiting pipeline without its job: its command, its handle's index, its layout, its
/// least binding sizes and whether it reads the blend constant.
type Waiting = (
    u32,
    u32,
    Rc<PipelineLayout>,
    BTreeMap<(u32, u32), u64>,
    bool,
);

/// Stages what a batch made, in command order, or names its earliest failure.
fn stage_made(
    cx: &Rc<ffi::Context>,
    counters: &mut Counters,
    report: &mut PipelineCacheReport,
    staged: &mut Objects,
    waiting: Vec<Waiting>,
    made: Vec<Option<Compiled>>,
) -> Result<(), Unstaged> {
    let mut failure: Option<Unstaged> = None;
    let mut lost = false;
    for ((command, id, layout, minimums, constant), made) in waiting.into_iter().zip(made) {
        let (made, read) = made.unwrap_or_else(|| (Err(panicked()), Feedback::default()));
        match made {
            Ok(made) => {
                let pipeline = Pipeline {
                    raw: cx.own_pipeline(made),
                    layout,
                    minimums,
                    constant,
                };
                counters.pipelines(1);
                counters.resources(1);
                report.created += 1;
                report.reported += u64::from(read.reported);
                report.hits += u64::from(read.whole);
                report.stage_hits += u64::from(read.stages);
                let key = (Kind::RenderPipeline as u32, id);
                staged.insert(key, Object::RenderPipeline(Rc::new(pipeline)));
            }
            Err(error) => {
                lost |= error.lost();
                failure.get_or_insert(Unstaged {
                    command,
                    error,
                    lost: false,
                });
            }
        }
    }
    #[cfg(test)]
    if cx.trace.borrow().seed == crate::trace::Seed::DropPipelineFailure {
        failure = None;
    }
    match failure {
        Some(failed) => Err(Unstaged { lost, ..failed }),
        None => Ok(()),
    }
}

/// What a batch made where a probe's setting says its native calls run, or nothing where no
/// setting is in force and the executor has them.
#[cfg(test)]
fn probe_made<W: crate::presentation_mode::Warmth>(
    cx: &Rc<ffi::Context>,
    launch: &Launch<W>,
    jobs: &[Pending],
    compiler: &Arc<ffi::Compiler>,
    dealt: &[ffi::Dealt],
) -> Option<Vec<Compiled>> {
    let probed = cx.trace.borrow().threads;
    #[cfg(feature = "corpus")]
    if jobs.iter().any(|p| !p.job.fresh.is_empty()) {
        return Some(probe::afresh(cx, probed, jobs, compiler, dealt));
    }
    let threads = probed?;
    let spawned = || cx.spawn_fault().expect("a probe is dealt no refusal");
    let job = launch.kit.as_ref().map(warm::Kit::job);
    let warm = job.as_ref().map(|job| move || job.warm(compiler));
    let warm = warm.as_ref().map(|warm| warm as &(dyn Fn() + Sync));
    let jobs: Vec<&Prepared> = jobs.iter().map(|p| &p.job).collect();
    let (made, warming) = threads.run(jobs.len(), spawned, warm, &|i| {
        jobs[i].compile(compiler, dealt[i])
    });
    cx.trace.borrow_mut().warming += warming;
    Some(made)
}
