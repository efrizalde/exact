//! A stated device the test driver is restricted to, and the driver boundary that records what
//! reaches the driver unsupported by it.
//!
//! A model narrows what the executing driver reports: its API version, extension names,
//! optional core features, limits and per-format features. The executor reads the narrowed
//! values through the same queries it makes on hardware. Each call that creates a device, an
//! image, a render pass or a pipeline, binds an index buffer or samples in a draw is checked at
//! the boundary against the model, and anything the model does not support is recorded as a
//! violation, which the generated frames fail on.
// The generated frames, built with the `corpus` feature, select models and read violations.
#![cfg_attr(not(feature = "corpus"), allow(dead_code))]
use ash::{khr, vk};
use std::{cell::RefCell, ffi::CStr};
use vk::FormatFeatureFlags as F;

/// A device the driver is narrowed to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// The Adreno 620 the device session ran: Vulkan 1.1.128 with the extensions below, and the
    /// optional features and formats the corpus the phone passed needs. Limits the session did
    /// not record are the specification's minimum.
    Adreno620,
    /// The specification's required limits and mandatory formats for Vulkan 1.1, with no
    /// optional core feature but `robustBufferAccess` and no extension.
    Minimum11,
    /// The executing driver's limits and formats with Vulkan 1.1 and no extension, so neither
    /// dynamic rendering nor the second render-pass constructor is available.
    RenderPass1,
    /// The executing driver without optional format features the tables let a device lack:
    /// blending of `R8_UNORM`, attachment use of `R16G16B16A16_SFLOAT`, vertex fetch of
    /// `R32G32B32_SFLOAT` and linear filtering of `D32_SFLOAT`.
    NarrowFormats,
}

pub const MODELS: [Model; 4] = [
    Model::Adreno620,
    Model::Minimum11,
    Model::RenderPass1,
    Model::NarrowFormats,
];

thread_local! {
    static SELECTED: RefCell<Option<Model>> = const { RefCell::new(None) };
    static VIOLATIONS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static FIRST_RENDER_PASSES: RefCell<u64> = const { RefCell::new(0) };
    static TRUNCATED_FENCES: RefCell<bool> = const { RefCell::new(false) };
    static REFUSED_CACHE: RefCell<Option<vk::Result>> = const { RefCell::new(None) };
    static MATCHED: RefCell<Matched> = const { RefCell::new(Matched::NONE) };
    static COLD: RefCell<bool> = const { RefCell::new(false) };
}

/// Respects in which `corpus::probe` makes what this executor hands the driver match what the
/// reference executor hands it, on the devices this thread opens and the pipelines it
/// prepares. Each is one difference the crate's README tabulates. Nothing else sets one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Matched {
    /// The instance names the reference's application and engine, at Vulkan 1.3.0.
    pub engine: bool,
    /// No `VK_KHR_maintenance5`.
    pub maintenance5: bool,
    /// Render passes, with the dynamic rendering feature off.
    pub rendering: bool,
    /// First-generation barriers, with the second synchronization feature off.
    pub barriers: bool,
    /// The reference's further device features where the driver reports them, and no full
    /// 32-bit index range.
    pub features: bool,
    /// No creation feedback is asked of a pipeline.
    pub feedback: bool,
    /// The reference's four dynamic states and its explicit sample mask.
    pub states: bool,
    /// Each stage's shader module is made afresh at its pipeline's creation, on the thread
    /// that makes the pipeline, and destroyed after it.
    pub modules: bool,
    /// A set layout is made with its binding flags chained, all zero, and no support query.
    pub layout: bool,
    /// What the driver is handed is printed.
    pub log: bool,
}

impl Matched {
    const NONE: Self = Self {
        engine: false,
        maintenance5: false,
        rendering: false,
        barriers: false,
        features: false,
        feedback: false,
        states: false,
        modules: false,
        layout: false,
        log: false,
    };

    /// Prints one structure the driver is handed, where the probe asked for them.
    pub fn log(self, structure: impl FnOnce() -> String) {
        if self.log {
            eprintln!("handed: {}", structure());
        }
    }

    /// The device features the reference enables beyond this executor's, as reported.
    pub fn features(
        self,
        enabled: vk::PhysicalDeviceFeatures,
        reported: &vk::PhysicalDeviceFeatures,
    ) -> vk::PhysicalDeviceFeatures {
        if !self.features {
            return enabled;
        }
        vk::PhysicalDeviceFeatures {
            sample_rate_shading: reported.sample_rate_shading,
            image_cube_array: reported.image_cube_array,
            multi_draw_indirect: reported.multi_draw_indirect,
            sampler_anisotropy: reported.sampler_anisotropy,
            fragment_stores_and_atomics: reported.fragment_stores_and_atomics,
            full_draw_index_uint32: vk::FALSE,
            ..enabled
        }
    }
}

/// Sets what the devices and pipelines this thread makes next match of the reference.
pub fn match_reference(matched: Matched) {
    MATCHED.with(|m| *m.borrow_mut() = matched);
}

pub fn matched() -> Matched {
    MATCHED.with(|m| *m.borrow())
}

/// The devices this thread opens next warm no thread and make no warming kit: a probe's
/// setting that places the native pipeline calls itself opens its device so.
#[cfg_attr(not(feature = "corpus"), allow(dead_code))]
pub fn open_cold(cold: bool) {
    COLD.with(|c| *c.borrow_mut() = cold);
}

pub fn cold() -> bool {
    COLD.with(|c| *c.borrow())
}

/// The next device this thread opens with saved pipeline cache bytes has them refused with
/// this result, as a driver that rejects a blob answers.
pub fn refuse_saved_cache(result: vk::Result) {
    crate::trace::injected();
    REFUSED_CACHE.with(|r| *r.borrow_mut() = Some(result));
}

pub fn refused_saved_cache() -> Option<vk::Result> {
    REFUSED_CACHE.with(|r| r.borrow_mut().take())
}

/// Selects a model for the devices this thread opens; `EXACT_VULKAN_PROFILE` names one too.
pub fn select(model: Option<Model>) {
    SELECTED.with(|s| *s.borrow_mut() = model);
}

pub fn selected() -> Option<Model> {
    SELECTED.with(|s| *s.borrow()).or_else(|| {
        match crate::profile_tests::restriction().as_deref() {
            Some("adreno620") => Some(Model::Adreno620),
            Some("minimum11") => Some(Model::Minimum11),
            Some("render_pass1") => Some(Model::RenderPass1),
            Some("narrow_formats") => Some(Model::NarrowFormats),
            _ => None,
        }
    })
}

pub fn take_violations() -> Vec<String> {
    VIOLATIONS.with(|v| std::mem::take(&mut *v.borrow_mut()))
}

/// Render passes made by the first-generation constructor on this thread.
pub fn first_render_passes() -> u64 {
    FIRST_RENDER_PASSES.with(|n| *n.borrow())
}

/// A seed: fence slots from a serial cut to 32 bits, as `usize` arithmetic does on a 32-bit
/// target.
pub fn truncate_fence_serials(on: bool) {
    TRUNCATED_FENCES.with(|t| *t.borrow_mut() = on);
}

pub fn truncated_fence_serials() -> bool {
    TRUNCATED_FENCES.with(|t| *t.borrow())
}

fn violation(text: String) {
    VIOLATIONS.with(|v| v.borrow_mut().push(text));
}

impl Model {
    pub fn api(self) -> u32 {
        match self {
            Self::Adreno620 => crate::profile_tests::VULKAN_11_API,
            Self::Minimum11 | Self::RenderPass1 => vk::API_VERSION_1_1,
            Self::NarrowFormats => u32::MAX,
        }
    }

    pub fn extension(self, name: &CStr) -> bool {
        match self {
            Self::Adreno620 => [
                khr::create_renderpass2::NAME,
                khr::maintenance1::NAME,
                khr::swapchain::NAME,
            ]
            .contains(&name),
            Self::Minimum11 | Self::RenderPass1 => false,
            Self::NarrowFormats => true,
        }
    }

    fn minimum(self) -> bool {
        matches!(self, Self::Adreno620 | Self::Minimum11)
    }

    /// The optional core features the model has, as a mask over the driver's.
    fn features(self, real: &vk::PhysicalDeviceFeatures) -> vk::PhysicalDeviceFeatures {
        let on = |present: bool, v: vk::Bool32| if present { v } else { vk::FALSE };
        let adreno = self == Self::Adreno620;
        if !self.minimum() {
            return *real;
        }
        vk::PhysicalDeviceFeatures {
            robust_buffer_access: real.robust_buffer_access,
            independent_blend: on(adreno, real.independent_blend),
            draw_indirect_first_instance: on(adreno, real.draw_indirect_first_instance),
            full_draw_index_uint32: on(adreno, real.full_draw_index_uint32),
            ..Default::default()
        }
    }

    fn limits(self, l: &mut vk::PhysicalDeviceLimits) {
        if !self.minimum() {
            return;
        }
        let counts = vk::SampleCountFlags::TYPE_1 | vk::SampleCountFlags::TYPE_4;
        macro_rules! at_most {
            ($($field:ident = $value:expr),+ $(,)?) => {$( l.$field = l.$field.min($value); )+};
        }
        at_most!(
            max_image_dimension2_d = 4096,
            max_image_array_layers = 256,
            max_framebuffer_width = 4096,
            max_framebuffer_height = 4096,
            max_color_attachments = 4,
            max_fragment_output_attachments = 4,
            max_vertex_input_attributes = 16,
            max_vertex_input_bindings = 16,
            max_vertex_input_attribute_offset = 2047,
            max_vertex_input_binding_stride = 2048,
            max_vertex_output_components = 64,
            max_fragment_input_components = 64,
            max_bound_descriptor_sets = 4,
            max_per_stage_descriptor_samplers = 16,
            max_per_stage_descriptor_uniform_buffers = 12,
            max_per_stage_descriptor_storage_buffers = 4,
            max_per_stage_descriptor_sampled_images = 16,
            max_per_stage_resources = 128,
            max_descriptor_set_samplers = 96,
            max_descriptor_set_uniform_buffers = 72,
            max_descriptor_set_storage_buffers = 24,
            max_descriptor_set_sampled_images = 96,
            max_uniform_buffer_range = 16384,
            max_storage_buffer_range = 1 << 27,
            max_draw_indexed_index_value = (1 << 24) - 1,
        );
        l.max_viewport_dimensions = l.max_viewport_dimensions.map(|d| d.min(4096));
        l.viewport_bounds_range = [
            l.viewport_bounds_range[0].max(-8192.),
            l.viewport_bounds_range[1].min(8191.),
        ];
        l.min_uniform_buffer_offset_alignment = l.min_uniform_buffer_offset_alignment.max(256);
        l.min_storage_buffer_offset_alignment = l.min_storage_buffer_offset_alignment.max(256);
        for c in [
            &mut l.framebuffer_color_sample_counts,
            &mut l.framebuffer_depth_sample_counts,
            &mut l.sampled_image_color_sample_counts,
            &mut l.sampled_image_depth_sample_counts,
        ] {
            *c &= counts;
        }
        if self == Self::Adreno620 && l.max_draw_indexed_index_value == (1 << 24) - 1 {
            l.max_draw_indexed_index_value = u32::MAX;
        }
    }

    /// Both minimum profiles use D32 depth attachments without linear filtering.
    fn format(self, format: vk::Format) -> (F, F) {
        if self == Self::NarrowFormats {
            let all = F::from_raw(!0);
            return match format {
                vk::Format::R8_UNORM => (all & !F::COLOR_ATTACHMENT_BLEND, all),
                vk::Format::R16G16B16A16_SFLOAT => (all & !F::COLOR_ATTACHMENT, all),
                vk::Format::R32G32B32_SFLOAT => (all, all & !F::VERTEX_BUFFER),
                vk::Format::D32_SFLOAT => (all & !F::SAMPLED_IMAGE_FILTER_LINEAR, all),
                _ => (all, all),
            };
        }
        if !self.minimum() {
            return (F::from_raw(!0), F::from_raw(!0));
        }
        let transfer = F::TRANSFER_SRC | F::TRANSFER_DST;
        let color = transfer
            | F::SAMPLED_IMAGE
            | F::SAMPLED_IMAGE_FILTER_LINEAR
            | F::COLOR_ATTACHMENT
            | F::COLOR_ATTACHMENT_BLEND
            | F::BLIT_SRC
            | F::BLIT_DST;
        match format {
            vk::Format::R8G8B8A8_UNORM | vk::Format::R8_UNORM | vk::Format::R16G16B16A16_SFLOAT => {
                (color, F::VERTEX_BUFFER)
            }
            vk::Format::R8G8B8A8_SRGB | vk::Format::B8G8R8A8_UNORM | vk::Format::B8G8R8A8_SRGB => {
                (color, F::empty())
            }
            // Depth attachment is mandatory for X8_D24 or D32_SFLOAT; this model takes
            // D32_SFLOAT. Linear filtering of it is optional.
            vk::Format::D32_SFLOAT => (
                transfer | F::SAMPLED_IMAGE | F::BLIT_SRC | F::DEPTH_STENCIL_ATTACHMENT,
                F::empty(),
            ),
            vk::Format::R32_SFLOAT
            | vk::Format::R32G32_SFLOAT
            | vk::Format::R32G32B32_SFLOAT
            | vk::Format::R32G32B32A32_SFLOAT
            | vk::Format::R32_UINT => (F::empty(), F::VERTEX_BUFFER),
            _ => (F::empty(), F::empty()),
        }
    }
}

/// Narrows the adapter's properties and core features to the selected model.
pub fn adapter(
    mut properties: vk::PhysicalDeviceProperties,
    features: &mut vk::PhysicalDeviceFeatures,
) -> vk::PhysicalDeviceProperties {
    if let Some(m) = selected() {
        *features = m.features(features);
        m.limits(&mut properties.limits);
        properties.api_version = properties.api_version.min(m.api());
    }
    properties
}

pub fn format(format: vk::Format, mut p: vk::FormatProperties) -> vk::FormatProperties {
    if let Some(m) = selected() {
        let (optimal, buffer) = m.format(format);
        p.optimal_tiling_features &= optimal;
        p.buffer_features &= buffer;
        p.linear_tiling_features = F::empty();
    }
    p
}

fn usage_features(usage: vk::ImageUsageFlags) -> F {
    use vk::ImageUsageFlags as U;
    [
        (U::TRANSFER_SRC, F::TRANSFER_SRC),
        (U::TRANSFER_DST, F::TRANSFER_DST),
        (U::SAMPLED, F::SAMPLED_IMAGE),
        (U::COLOR_ATTACHMENT, F::COLOR_ATTACHMENT),
        (U::DEPTH_STENCIL_ATTACHMENT, F::DEPTH_STENCIL_ATTACHMENT),
    ]
    .into_iter()
    .filter(|(u, _)| usage.contains(*u))
    .fold(F::empty(), |all, (_, f)| all | f)
}

/// The model's sample counts and size limits for an image of this format and usage.
fn image_counts(m: Model, format: vk::Format, usage: vk::ImageUsageFlags) -> vk::SampleCountFlags {
    let mut l = vk::PhysicalDeviceLimits {
        framebuffer_color_sample_counts: vk::SampleCountFlags::from_raw(!0),
        framebuffer_depth_sample_counts: vk::SampleCountFlags::from_raw(!0),
        sampled_image_color_sample_counts: vk::SampleCountFlags::from_raw(!0),
        sampled_image_depth_sample_counts: vk::SampleCountFlags::from_raw(!0),
        ..Default::default()
    };
    m.limits(&mut l);
    let depth = format == vk::Format::D32_SFLOAT;
    let mut counts = vk::SampleCountFlags::from_raw(!0);
    if usage.contains(vk::ImageUsageFlags::SAMPLED) {
        counts &= if depth {
            l.sampled_image_depth_sample_counts
        } else {
            l.sampled_image_color_sample_counts
        };
    }
    if usage.intersects(
        vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
    ) {
        counts &= if depth {
            l.framebuffer_depth_sample_counts
        } else {
            l.framebuffer_color_sample_counts
        };
    }
    counts
}

const MIN_RESOURCE_SIZE: u64 = 1 << 31;

pub fn image_limits(
    format: vk::Format,
    usage: vk::ImageUsageFlags,
    mut p: vk::ImageFormatProperties,
) -> vk::ImageFormatProperties {
    if let Some(m) = selected().filter(|m| m.minimum()) {
        p.sample_counts &= image_counts(m, format, usage);
        p.max_extent.width = p.max_extent.width.min(4096);
        p.max_extent.height = p.max_extent.height.min(4096);
        p.max_array_layers = p.max_array_layers.min(256);
        p.max_resource_size = p.max_resource_size.min(MIN_RESOURCE_SIZE);
    }
    p
}

/// The boundary: the features a device is created with.
pub fn device(enabled: &vk::PhysicalDeviceFeatures) {
    let Some(m) = selected() else { return };
    // SAFETY: The record is 55 `VkBool32` fields.
    let bits = |f: vk::PhysicalDeviceFeatures| unsafe {
        std::mem::transmute::<vk::PhysicalDeviceFeatures, [vk::Bool32; 55]>(f)
    };
    // SAFETY: PhysicalDeviceFeatures is an array of 55 VkBool32 fields.
    let all = unsafe {
        std::mem::transmute::<[vk::Bool32; 55], vk::PhysicalDeviceFeatures>([vk::TRUE; 55])
    };
    for (i, (h, w)) in bits(m.features(&all))
        .into_iter()
        .zip(bits(*enabled))
        .enumerate()
    {
        if w != vk::FALSE && h == vk::FALSE {
            violation(format!("{m:?}: device feature {i} enabled but absent"));
        }
    }
}

fn has(m: Model, format: vk::Format, needs: F, buffer: bool) -> bool {
    let (optimal, buffers) = m.format(format);
    if buffer {
        buffers.contains(needs)
    } else {
        optimal.contains(needs)
    }
}

pub fn image(info: &vk::ImageCreateInfo<'_>) {
    let Some(m) = selected() else { return };
    let needs = usage_features(info.usage);
    if !has(m, info.format, needs, false) {
        violation(format!("{m:?}: image {:?} without {needs:?}", info.format));
    }
    if !image_counts(m, info.format, info.usage).contains(info.samples) {
        violation(format!(
            "{m:?}: image {:?} with {:?}",
            info.format, info.samples
        ));
    }
    let texel = match info.format {
        vk::Format::R8_UNORM => 1,
        vk::Format::R16G16B16A16_SFLOAT => 8,
        _ => 4,
    };
    let bytes = u64::from(info.extent.width)
        * u64::from(info.extent.height)
        * texel
        * u64::from(info.array_layers)
        * u64::from(info.samples.as_raw());
    if m.minimum()
        && (bytes > MIN_RESOURCE_SIZE || info.extent.width.max(info.extent.height) > 4096)
    {
        violation(format!("{m:?}: image of {bytes} bytes, {:?}", info.extent));
    }
}

pub fn render_pass(attachments: &[vk::AttachmentDescription], second: crate::Path) {
    if second == crate::Path::Legacy {
        FIRST_RENDER_PASSES.with(|n| *n.borrow_mut() += 1);
    }
    let Some(m) = selected() else { return };
    if second != crate::Path::Legacy && m == Model::RenderPass1 {
        violation(format!("{m:?}: second-generation render pass constructor"));
    }
    for a in attachments {
        let depth = a.final_layout == vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL;
        let (needs, usage) = if depth {
            (
                F::DEPTH_STENCIL_ATTACHMENT,
                vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            )
        } else {
            (F::COLOR_ATTACHMENT, vk::ImageUsageFlags::COLOR_ATTACHMENT)
        };
        if !has(m, a.format, needs, false) || !image_counts(m, a.format, usage).contains(a.samples)
        {
            violation(format!(
                "{m:?}: render pass attachment {:?} {:?}",
                a.format, a.samples
            ));
        }
    }
}

/// The boundary of pipeline creation: what the create record asks of each target, the depth
/// attachment and each vertex attribute.
pub fn pipeline(
    info: &vk::GraphicsPipelineCreateInfo<'_>,
    targets: &[vk::Format],
    depth: Option<vk::Format>,
) {
    let Some(m) = selected() else { return };
    let mut limits = vk::PhysicalDeviceLimits {
        max_vertex_input_attribute_offset: u32::MAX,
        max_vertex_input_attributes: u32::MAX,
        max_vertex_input_bindings: u32::MAX,
        max_vertex_input_binding_stride: u32::MAX,
        ..Default::default()
    };
    m.limits(&mut limits);
    // SAFETY: The record and its states are live through creation.
    let (blend, multisample, vertex) = unsafe {
        (
            &*info.p_color_blend_state,
            &*info.p_multisample_state,
            &*info.p_vertex_input_state,
        )
    };
    let samples = multisample.rasterization_samples;
    let attachments: &[vk::PipelineColorBlendAttachmentState] = if blend.attachment_count == 0 {
        &[]
    } else {
        // SAFETY: The count describes the array.
        unsafe { std::slice::from_raw_parts(blend.p_attachments, blend.attachment_count as usize) }
    };
    for (state, &format) in attachments.iter().zip(targets) {
        let needs = if state.blend_enable != 0 {
            F::COLOR_ATTACHMENT | F::COLOR_ATTACHMENT_BLEND
        } else {
            F::COLOR_ATTACHMENT
        };
        if !has(m, format, needs, false) {
            violation(format!(
                "{m:?}: pipeline target {format:?} without {needs:?}"
            ));
        }
        if !image_counts(m, format, vk::ImageUsageFlags::COLOR_ATTACHMENT).contains(samples) {
            violation(format!(
                "{m:?}: pipeline target {format:?} with {samples:?}"
            ));
        }
    }
    if m.features(&vk::PhysicalDeviceFeatures {
        independent_blend: vk::TRUE,
        ..Default::default()
    })
    .independent_blend
        == vk::FALSE
        && attachments.windows(2).any(|w| {
            (
                w[0].blend_enable,
                w[0].color_write_mask,
                w[0].src_color_blend_factor,
                w[0].dst_color_blend_factor,
            ) != (
                w[1].blend_enable,
                w[1].color_write_mask,
                w[1].src_color_blend_factor,
                w[1].dst_color_blend_factor,
            )
        })
    {
        violation(format!(
            "{m:?}: unequal target blend without independentBlend"
        ));
    }
    if let Some(format) = depth
        && (!has(m, format, F::DEPTH_STENCIL_ATTACHMENT, false)
            || !image_counts(m, format, vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT)
                .contains(samples))
    {
        violation(format!("{m:?}: pipeline depth {format:?} with {samples:?}"));
    }
    // SAFETY: The counts describe the arrays.
    let (bindings, attributes) = unsafe {
        unsafe fn part<'a, T>(p: *const T, n: u32) -> &'a [T] {
            if n == 0 {
                &[]
            } else {
                // SAFETY: The caller supplied a live array of this nonzero count.
                unsafe { std::slice::from_raw_parts(p, n as usize) }
            }
        }
        (
            part(
                vertex.p_vertex_binding_descriptions,
                vertex.vertex_binding_description_count,
            ),
            part(
                vertex.p_vertex_attribute_descriptions,
                vertex.vertex_attribute_description_count,
            ),
        )
    };
    if attributes.len() > limits.max_vertex_input_attributes as usize
        || bindings.len() > limits.max_vertex_input_bindings as usize
    {
        violation(format!("{m:?}: vertex input counts"));
    }
    for a in attributes {
        let stride = bindings
            .iter()
            .find(|b| b.binding == a.binding)
            .map_or(0, |b| b.stride);
        let align = if a.format == vk::Format::R8G8B8A8_UNORM {
            1
        } else {
            4
        };
        if !has(m, a.format, F::VERTEX_BUFFER, true)
            || a.offset % align != 0
            || stride % align != 0
            || a.offset > limits.max_vertex_input_attribute_offset
            || stride > limits.max_vertex_input_binding_stride
        {
            violation(format!(
                "{m:?}: vertex attribute {:?} at {} stride {stride}",
                a.format, a.offset
            ));
        }
    }
}

pub fn index(kind: vk::IndexType) {
    let Some(m) = selected() else { return };
    let full = m.features(&vk::PhysicalDeviceFeatures {
        full_draw_index_uint32: vk::TRUE,
        ..Default::default()
    });
    if kind == vk::IndexType::UINT32 && full.full_draw_index_uint32 == vk::FALSE {
        violation(format!("{m:?}: 32-bit indices without fullDrawIndexUint32"));
    }
}

/// Check the bound groups again at the driver boundary. Only ordinary linear samplers
/// require linear filtering on the images.
pub fn sampling<'a>(groups: impl Iterator<Item = &'a crate::resources::Group>) {
    // The model is asked for at the first image: a draw that samples none reads no
    // selection, so the frame reading's 2,000 draws read the environment 0 times.
    let mut model = None;
    let (mut linear, mut unfiltered) = (false, None);
    for g in groups {
        linear |= g.linear_sampler;
        for image in &g.images {
            let Some(m) = *model.get_or_insert_with(selected) else {
                return;
            };
            let format = crate::convert::format(image.format);
            if !has(m, format, F::SAMPLED_IMAGE_FILTER_LINEAR, false) {
                unfiltered = Some(format);
            }
        }
    }
    if let (true, Some(format), Some(Some(m))) = (linear, unfiltered, model) {
        violation(format!(
            "{m:?}: linear sampler beside {format:?} without linear filtering"
        ));
    }
}
