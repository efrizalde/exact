//! Pre-baked SPIR-V fullscreen-triangle present draw for Vulkan `LLP 1187.001 B3/V5`
//! pre-rotation (`0°/90°/180°/270°`) and scaled presentation (`LLP 1226.002 D1`).
//!
//! Zero runtime WGSL translation: vertex and fragment SPIR-V words are pre-compiled
//! and validated against Vulkan 1.1 (`SPIRV-Tools v2025.1`). Upright 1:1 surfaces
//! keep the zero-draw `copy_image` fast path and never construct [`PresentDrawer`].
#![allow(unsafe_code)]

use super::*;
use exact_gpu_device::Size;
use std::collections::BTreeMap;

/// Pre-compiled, `spirv-val`-verified vertex shader (`vs_main`): selects one of four
/// affine UV rotations (`0°/90°/180°/270°`) via `firstVertex = lookup * 3`.
pub(crate) const PRESENT_VS_SPV: &[u32] = &[
    119734787, 66304, 28, 89, 0, 131089, 1, 393227, 1, 1280527431, 1685353262, 808793134, 0,
    196622, 0, 1, 589839, 0, 39, 1834972022, 7235937, 29, 32, 34, 36, 327752, 8, 0, 35, 0, 327752,
    8, 1, 35, 16, 262215, 29, 11, 42, 262215, 32, 11, 0, 262215, 34, 30, 0, 262215, 36, 11, 1,
    131091, 2, 196630, 4, 32, 589849, 3, 4, 1, 0, 0, 0, 1, 0, 131098, 5, 262167, 6, 4, 4, 262167,
    7, 4, 2, 262174, 8, 6, 7, 262165, 9, 32, 0, 327713, 11, 9, 9, 9, 131092, 15, 262187, 9, 16, 0,
    262187, 9, 18, 1, 262176, 30, 1, 9, 262203, 30, 29, 1, 262176, 33, 3, 6, 262203, 33, 32, 3,
    262176, 35, 3, 7, 262203, 35, 34, 3, 262176, 37, 3, 4, 262203, 37, 36, 3, 262187, 4, 38,
    1065353216, 196641, 40, 2, 262187, 9, 41, 3, 262187, 4, 42, 0, 262187, 4, 43, 1073741824,
    262187, 9, 44, 2, 262176, 46, 7, 7, 196654, 7, 47, 262176, 49, 7, 8, 196654, 8, 50, 262176, 77,
    7, 6, 327734, 9, 10, 0, 11, 196663, 9, 12, 196663, 9, 13, 131320, 14, 327850, 15, 17, 13, 16,
    393385, 9, 19, 17, 18, 13, 327814, 9, 20, 12, 19, 131326, 20, 65592, 327734, 9, 21, 0, 11,
    196663, 9, 22, 196663, 9, 23, 131320, 24, 327850, 15, 25, 23, 16, 393385, 9, 26, 25, 18, 23,
    327817, 9, 27, 22, 26, 131326, 27, 65592, 327734, 2, 39, 0, 40, 131320, 28, 327739, 46, 45, 7,
    47, 327739, 49, 48, 7, 50, 262205, 9, 31, 29, 196670, 36, 38, 131321, 51, 131320, 51, 393273,
    9, 52, 10, 31, 41, 393273, 9, 53, 21, 31, 41, 327850, 15, 54, 53, 18, 393385, 4, 55, 54, 43,
    42, 327850, 15, 56, 53, 44, 393385, 4, 57, 56, 43, 42, 327760, 7, 58, 55, 57, 196670, 45, 58,
    327850, 15, 59, 52, 18, 196855, 60, 0, 262394, 59, 61, 62, 131320, 61, 327811, 4, 63, 38, 57,
    327760, 7, 64, 63, 55, 196670, 45, 64, 131321, 60, 131320, 62, 327850, 15, 65, 52, 44, 196855,
    66, 0, 262394, 65, 67, 68, 131320, 67, 327811, 4, 69, 38, 55, 327811, 4, 70, 38, 57, 327760, 7,
    71, 69, 70, 196670, 45, 71, 131321, 66, 131320, 68, 327850, 15, 72, 52, 41, 196855, 73, 0,
    262394, 72, 74, 73, 131320, 74, 327811, 4, 75, 38, 55, 327760, 7, 76, 57, 75, 196670, 45, 76,
    131321, 73, 131320, 73, 131321, 66, 131320, 66, 131321, 60, 131320, 60, 327813, 4, 78, 55, 43,
    327811, 4, 79, 78, 38, 327813, 4, 80, 57, 43, 327811, 4, 81, 80, 38, 458832, 6, 82, 79, 81, 42,
    38, 327745, 77, 83, 48, 16, 196670, 83, 82, 262205, 7, 84, 45, 327745, 46, 85, 48, 18, 196670,
    85, 84, 262205, 8, 86, 48, 327761, 6, 87, 86, 0, 196670, 32, 87, 327761, 7, 88, 86, 1, 196670,
    34, 88, 65789, 65592,
];

/// Pre-compiled, `spirv-val`-verified fragment shader (`fs_main`): samples binding 0
/// (`texture_2d<f32>`) with binding 1 (linear clamp-to-edge `sampler`).
pub(crate) const PRESENT_FS_SPV: &[u32] = &[
    119734787, 66304, 28, 33, 0, 131089, 1, 393227, 1, 1280527431, 1685353262, 808793134, 0,
    196622, 0, 1, 524303, 4, 24, 1834972006, 7235937, 16, 19, 22, 196624, 24, 7, 327752, 8, 0, 35,
    0, 327752, 8, 1, 35, 16, 262215, 10, 34, 0, 262215, 10, 33, 0, 262215, 12, 34, 0, 262215, 12,
    33, 1, 262215, 16, 11, 15, 262215, 19, 30, 0, 262215, 22, 30, 0, 131091, 2, 196630, 4, 32,
    589849, 3, 4, 1, 0, 0, 0, 1, 0, 131098, 5, 262167, 6, 4, 4, 262167, 7, 4, 2, 262174, 8, 6, 7,
    262165, 9, 32, 0, 262176, 11, 0, 3, 262203, 11, 10, 0, 262176, 13, 0, 5, 262203, 13, 12, 0,
    262176, 17, 1, 6, 262203, 17, 16, 1, 262176, 20, 1, 7, 262203, 20, 19, 1, 262176, 23, 3, 6,
    262203, 23, 22, 3, 196641, 25, 2, 196635, 30, 3, 327734, 2, 24, 0, 25, 131320, 14, 262205, 6,
    18, 16, 262205, 7, 21, 19, 327760, 8, 15, 18, 21, 262205, 3, 26, 10, 262205, 5, 27, 12, 131321,
    28, 131320, 28, 327761, 7, 29, 15, 1, 327766, 30, 31, 26, 27, 327767, 6, 32, 31, 29, 196670,
    22, 32, 65789, 65592,
];

/// Clockwise pre-rotation promised by the application (`LLP 1187.001 B3/V5`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum PresentRotation {
    #[default]
    Deg0 = 0,
    Deg90 = 1,
    Deg180 = 2,
    Deg270 = 3,
}

impl PresentRotation {
    pub(crate) fn from_transform(t: vk::SurfaceTransformFlagsKHR) -> Option<Self> {
        use vk::SurfaceTransformFlagsKHR as T;
        match t {
            T::IDENTITY | T::INHERIT => Some(Self::Deg0),
            T::ROTATE_90 => Some(Self::Deg90),
            T::ROTATE_180 => Some(Self::Deg180),
            T::ROTATE_270 => Some(Self::Deg270),
            _ => None,
        }
    }

    pub(crate) fn swaps_axes(self) -> bool {
        matches!(self, Self::Deg90 | Self::Deg270)
    }

    /// Swapchain buffer extent corresponding to logical user-seen `size` (`B3`).
    pub(crate) fn chain_extent(self, logical: Size) -> Size {
        if self.swaps_axes() {
            Size {
                width: logical.height,
                height: logical.width,
            }
        } else {
            logical
        }
    }

    /// Each destination pixel looks up its source, so the UVs turn the opposite way.
    pub(crate) fn first_vertex(self) -> u32 {
        let inverse = (4 - self as u32) % 4;
        inverse * 3
    }
}

/// RAII checkout of one `VkDescriptorSet` from [`PresentDrawer::free_sets`].
/// Returns the set to `free_sets` on drop (either on an early error during recording,
/// or when `Flight` drops after GPU completion).
struct SetLease {
    free_sets: std::rc::Rc<std::cell::RefCell<Vec<vk::DescriptorSet>>>,
    set: vk::DescriptorSet,
}

impl Drop for SetLease {
    fn drop(&mut self) {
        self.free_sets.borrow_mut().push(self.set);
    }
}

/// Per-submission transient handles kept alive in `Flight` until GPU completion.
/// Dropping `PresentTransient` releases its descriptor set back to its owning pool
/// only after the submission's timeline/fence has completed on the GPU.
pub(crate) struct PresentTransient {
    _src_view: Owned<vk::ImageView>,
    _framebuffer: Option<Owned<vk::Framebuffer>>,
    #[cfg(feature = "borrowed-presentation")]
    pub(super) destination: Option<Owned<vk::ImageView>>,
    _set_lease: SetLease,
}

const PRESENT_POOL_CHUNK: u32 = 16;

/// Executor-owned fullscreen-triangle rotation & bilinear upsample drawer.
///
/// Descriptor sets are never mutated while bound in a recording or in-flight command buffer:
/// each `draw` checks out a free `VkDescriptorSet` (allocating an additional pool chunk on
/// demand if all existing sets are still in flight) and attaches it to [`PresentTransient`],
/// which returns the set to `free_sets` only when the submission's `Flight` is dropped after
/// GPU completion (or when recording aborts before submission).
pub(crate) struct PresentDrawer {
    vs: Owned<vk::ShaderModule>,
    fs: Owned<vk::ShaderModule>,
    sampler: Owned<vk::Sampler>,
    set_layout: Owned<vk::DescriptorSetLayout>,
    pipeline_layout: Owned<vk::PipelineLayout>,
    _pools: Vec<Owned<vk::DescriptorPool>>,
    free_sets: std::rc::Rc<std::cell::RefCell<Vec<vk::DescriptorSet>>>,
    pipelines: BTreeMap<vk::Format, (Option<Owned<vk::RenderPass>>, Owned<vk::Pipeline>)>,
}

impl Context {
    /// Creates a single-mip, single-layer 2D color `VkImageView` tracked by [`Owned`].
    pub(crate) fn color_view(
        self: &Rc<Self>,
        image: vk::Image,
        format: vk::Format,
    ) -> Result<Owned<vk::ImageView>> {
        let info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        // SAFETY: The image is live and the subresource range covers mip 0 layer 0.
        let view = unsafe { self.raw.create_image_view(&info, None) }?;
        Ok(Owned::new(view, self))
    }
}

impl PresentDrawer {
    pub(crate) fn new(cx: &Rc<Context>) -> Result<Self> {
        let make_shader = |code: &[u32]| -> Result<Owned<vk::ShaderModule>> {
            let info = vk::ShaderModuleCreateInfo::default().code(code);
            // SAFETY: Pre-validated Vulkan 1.1 SPIR-V words.
            let module = unsafe { cx.raw.create_shader_module(&info, None) }?;
            Ok(Owned::new(module, cx))
        };
        let vs = make_shader(PRESENT_VS_SPV)?;
        let fs = make_shader(PRESENT_FS_SPV)?;

        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .max_lod(0.0);
        // SAFETY: Valid linear clamp-to-edge sampler.
        let sampler = Owned::new(unsafe { cx.raw.create_sampler(&sampler_info, None) }?, cx);

        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        let set_layout_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        // SAFETY: Bindings match PRESENT_FS_SPV group 0.
        let set_layout = Owned::new(
            unsafe { cx.raw.create_descriptor_set_layout(&set_layout_info, None) }?,
            cx,
        );

        let layouts = [set_layout.raw];
        let pl_info = vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts);
        // SAFETY: Single live descriptor set layout.
        let pipeline_layout = Owned::new(
            unsafe { cx.raw.create_pipeline_layout(&pl_info, None) }?,
            cx,
        );

        let mut drawer = Self {
            vs,
            fs,
            sampler,
            set_layout,
            pipeline_layout,
            _pools: Vec::new(),
            free_sets: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
            pipelines: BTreeMap::new(),
        };
        drawer.grow_pool(cx)?;
        Ok(drawer)
    }

    fn grow_pool(&mut self, cx: &Rc<Context>) -> Result<()> {
        let pool_sizes = [
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLED_IMAGE,
                descriptor_count: PRESENT_POOL_CHUNK,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLER,
                descriptor_count: PRESENT_POOL_CHUNK,
            },
        ];
        let pool_info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(PRESENT_POOL_CHUNK)
            .pool_sizes(&pool_sizes);
        // SAFETY: Pool sizes cover PRESENT_POOL_CHUNK sets.
        let pool = Owned::new(
            unsafe { cx.raw.create_descriptor_pool(&pool_info, None) }?,
            cx,
        );
        let alloc_layouts = [self.set_layout.raw; PRESENT_POOL_CHUNK as usize];
        let alloc_info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(pool.raw)
            .set_layouts(&alloc_layouts);
        // SAFETY: Pool has capacity for PRESENT_POOL_CHUNK sets.
        let sets = unsafe { cx.raw.allocate_descriptor_sets(&alloc_info) }?;
        self._pools.push(pool);
        self.free_sets.borrow_mut().extend(sets);
        Ok(())
    }

    fn acquire_set(&mut self, cx: &Rc<Context>) -> Result<vk::DescriptorSet> {
        if let Some(set) = self.free_sets.borrow_mut().pop() {
            return Ok(set);
        }
        self.grow_pool(cx)?;
        Ok(self
            .free_sets
            .borrow_mut()
            .pop()
            .expect("newly grown descriptor pool supplies sets"))
    }

    fn ensure_pipeline(
        &mut self,
        cx: &Rc<Context>,
        format: vk::Format,
    ) -> Result<(Option<vk::RenderPass>, vk::Pipeline)> {
        if let Some((rp, pipe)) = self.pipelines.get(&format) {
            return Ok((rp.as_ref().map(|r| r.raw), pipe.raw));
        }
        let legacy = cx.profile.rendering == Path::Legacy;
        let render_pass = if legacy {
            let attach = [vk::AttachmentDescription::default()
                .format(format)
                .samples(vk::SampleCountFlags::TYPE_1)
                .load_op(vk::AttachmentLoadOp::DONT_CARE)
                .store_op(vk::AttachmentStoreOp::STORE)
                .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
                .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
                .initial_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .final_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
            let color_ref = [vk::AttachmentReference {
                attachment: 0,
                layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            }];
            Some(cx.render_pass(&attach, &color_ref, &[], None)?)
        } else {
            None
        };

        let vs_name = c"vs_main";
        let fs_name = c"fs_main";
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(self.vs.raw)
                .name(vs_name),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(self.fs.raw)
                .name(fs_name),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport_state = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let blend_att = [vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
        let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);

        let color_formats = [format];
        let mut rendering_info =
            vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats);
        let mut create = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&input_assembly)
            .viewport_state(&viewport_state)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(self.pipeline_layout.raw);
        if let Some(rp) = &render_pass {
            create = create.render_pass(rp.raw).subpass(0);
        } else {
            create = create.push_next(&mut rendering_info);
        }
        // SAFETY: All shader modules, layout, and rendering info are valid and live.
        let pipe = unsafe {
            cx.raw
                .create_graphics_pipelines(vk::PipelineCache::null(), &[create], None)
        }
        .map_err(|(_, e)| e)?[0];
        let pipe = Owned::new(pipe, cx);
        let ret = (render_pass.as_ref().map(|r| r.raw), pipe.raw);
        self.pipelines.insert(format, (render_pass, pipe));
        Ok(ret)
    }

    /// Encodes one fullscreen-triangle rotated/upsampled draw from `src_image` into
    /// `dst_view` (both already transitioned to `SHADER_READ_ONLY_OPTIMAL` and
    /// `COLOR_ATTACHMENT_OPTIMAL` respectively).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        encoder: &Encoder,
        src_image: vk::Image,
        src_format: vk::Format,
        dst_view: vk::ImageView,
        dst_format: vk::Format,
        dst_extent: Size,
        rotation: PresentRotation,
    ) -> Result<PresentTransient> {
        let cx = &encoder.cx;
        let (legacy_rp, pipeline) = self.ensure_pipeline(cx, dst_format)?;
        let src_view = cx.color_view(src_image, src_format)?;

        let set = self.acquire_set(cx)?;
        let set_lease = SetLease {
            free_sets: std::rc::Rc::clone(&self.free_sets),
            set,
        };
        let tex_info = [vk::DescriptorImageInfo::default()
            .image_view(src_view.raw)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let smp_info = [vk::DescriptorImageInfo::default().sampler(self.sampler.raw)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&tex_info),
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .image_info(&smp_info),
        ];
        // SAFETY: `set` was popped from `free_sets` and is not bound by any recording or
        // in-flight command buffer; `set_lease` returns it to `free_sets` only after
        // `Flight` drops on GPU completion (VUID-vkUpdateDescriptorSets-None-03047).
        unsafe { cx.raw.update_descriptor_sets(&writes, &[]) };

        let extent = vk::Extent2D {
            width: dst_extent.width,
            height: dst_extent.height,
        };
        let area = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent,
        };
        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: dst_extent.width as f32,
            height: dst_extent.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };

        let framebuffer = if let Some(rp) = legacy_rp {
            let attachments = [dst_view];
            let fb_info = vk::FramebufferCreateInfo::default()
                .render_pass(rp)
                .attachments(&attachments)
                .width(dst_extent.width)
                .height(dst_extent.height)
                .layers(1);
            // SAFETY: Render pass and dst_view match `dst_format` and `dst_extent`.
            let fb = Owned::new(unsafe { cx.raw.create_framebuffer(&fb_info, None) }?, cx);
            let begin = vk::RenderPassBeginInfo::default()
                .render_pass(rp)
                .framebuffer(fb.raw)
                .render_area(area);
            // SAFETY: Single-subpass render pass matches framebuffer.
            unsafe {
                cx.raw
                    .cmd_begin_render_pass(encoder.cmd, &begin, vk::SubpassContents::INLINE);
            }
            Some(fb)
        } else {
            let color = [vk::RenderingAttachmentInfo::default()
                .image_view(dst_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::DONT_CARE)
                .store_op(vk::AttachmentStoreOp::STORE)];
            let info = vk::RenderingInfo::default()
                .render_area(area)
                .layer_count(1)
                .color_attachments(&color);
            // SAFETY: Dynamic rendering is enabled on non-legacy profiles.
            unsafe {
                if let Some(ext) = &cx.extensions.rendering {
                    ext.cmd_begin_rendering(encoder.cmd, &info);
                } else {
                    cx.raw.cmd_begin_rendering(encoder.cmd, &info);
                }
            }
            None
        };

        // SAFETY: Pipeline, descriptor set, viewport, and scissor are valid for the active pass.
        unsafe {
            cx.raw
                .cmd_bind_pipeline(encoder.cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
            cx.raw.cmd_set_viewport(encoder.cmd, 0, &[viewport]);
            cx.raw.cmd_set_scissor(encoder.cmd, 0, &[area]);
            cx.raw.cmd_bind_descriptor_sets(
                encoder.cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout.raw,
                0,
                &[set],
                &[],
            );
            cx.raw
                .cmd_draw(encoder.cmd, 3, 1, rotation.first_vertex(), 0);
            if legacy_rp.is_some() {
                cx.raw.cmd_end_render_pass(encoder.cmd);
            } else if let Some(ext) = &cx.extensions.rendering {
                ext.cmd_end_rendering(encoder.cmd);
            } else {
                cx.raw.cmd_end_rendering(encoder.cmd);
            }
        }

        Ok(PresentTransient {
            _src_view: src_view,
            _framebuffer: framebuffer,
            #[cfg(feature = "borrowed-presentation")]
            destination: None,
            _set_lease: set_lease,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn present_rotation_maps_supported_transforms_and_refuses_mirrors() {
        use PresentRotation::*;
        use vk::SurfaceTransformFlagsKHR as T;

        let logical = Size {
            width: 800,
            height: 400,
        };
        let swapped = Size {
            width: 400,
            height: 800,
        };
        // Source corners sampled at (0, 0) by the four triangles in PRESENT_VS_SPV.
        let origins = ["top left", "top right", "bottom right", "bottom left"];
        for (transform, turn, size, origin) in [
            (T::IDENTITY, Deg0, logical, "top left"),
            (T::INHERIT, Deg0, logical, "top left"),
            (T::ROTATE_90, Deg90, swapped, "bottom left"),
            (T::ROTATE_180, Deg180, logical, "bottom right"),
            (T::ROTATE_270, Deg270, swapped, "top right"),
        ] {
            assert_eq!(PresentRotation::from_transform(transform), Some(turn));
            assert_eq!(turn.chain_extent(logical), size);
            let first = turn.first_vertex();
            assert_eq!(first % 3, 0);
            assert_eq!(origins[(first / 3) as usize], origin, "{turn:?}");
        }
        for mirror in [
            T::HORIZONTAL_MIRROR,
            T::HORIZONTAL_MIRROR_ROTATE_90,
            T::HORIZONTAL_MIRROR_ROTATE_180,
            T::HORIZONTAL_MIRROR_ROTATE_270,
        ] {
            assert_eq!(PresentRotation::from_transform(mirror), None);
        }
        assert_eq!(PRESENT_VS_SPV[0], 0x0723_0203);
        assert_eq!(PRESENT_FS_SPV[0], 0x0723_0203);
    }

    #[test]
    fn present_drawer_descriptor_sets_are_never_reused_while_held_in_flight() {
        let Ok(dev) = crate::VulkanDevice::new(exact_gpu_device::Capabilities::default()) else {
            eprintln!("NOT RUN: present_drawer descriptor sync: no Vulkan device");
            return;
        };
        let cx = Rc::clone(&dev.cx);
        let mut drawer = PresentDrawer::new(&cx).expect("PresentDrawer::new");
        let mut leases = Vec::new();
        let mut live = std::collections::BTreeSet::new();
        // Acquire more than one chunk (16 + 4 = 20) while holding all leases in flight.
        for _ in 0..(PRESENT_POOL_CHUNK as usize + 4) {
            let set = drawer.acquire_set(&cx).expect("acquire_set");
            assert!(
                live.insert(vk::Handle::as_raw(set)),
                "descriptor set reused while still held in flight"
            );
            leases.push(SetLease {
                free_sets: std::rc::Rc::clone(&drawer.free_sets),
                set,
            });
        }
        assert_eq!(
            drawer._pools.len(),
            2,
            "exhausting initial 16-set chunk must allocate a second pool instead of wrapping"
        );
        // Drop the first batch (simulating GPU completion of an older Flight).
        let released: Vec<u64> = leases
            .drain(..4)
            .map(|l| vk::Handle::as_raw(l.set))
            .collect();
        for raw in &released {
            live.remove(raw);
        }
        // Subsequent acquisitions reuse only completed sets and never allocate a third pool.
        for _ in 0..4 {
            let set = drawer.acquire_set(&cx).expect("re-acquire completed set");
            let raw = vk::Handle::as_raw(set);
            assert!(
                released.contains(&raw),
                "re-acquired set must come from completed leases"
            );
            assert!(live.insert(raw));
            leases.push(SetLease {
                free_sets: std::rc::Rc::clone(&drawer.free_sets),
                set,
            });
        }
        assert_eq!(drawer._pools.len(), 2);
        drop(leases);

        // Also verify duplicate surface presents in a single frame are refused by preflight.
        let mut dev = dev;
        let surface = exact_gpu_device::SurfaceId(1);
        dev.offscreen_target(
            surface,
            Size {
                width: 4,
                height: 4,
            },
        )
        .expect("offscreen_target");
        let tex = exact_gpu_device::Handle::new(1, 1);
        let frame = exact_gpu_device::Frame {
            bytes: vec![],
            commands: vec![
                exact_gpu_device::Command::CreateTexture(
                    tex,
                    exact_gpu_device::TextureDesc {
                        size: Size {
                            width: 4,
                            height: 4,
                        },
                        format: exact_gpu_device::Format::Rgba8Unorm,
                        usage: exact_gpu_device::TextureUsage::RENDER_ATTACHMENT
                            | exact_gpu_device::TextureUsage::TEXTURE_BINDING,
                        samples: exact_gpu_device::SampleCount::One,
                        layers: 0,
                    },
                ),
                exact_gpu_device::Command::Present {
                    target: exact_gpu_device::PresentTarget::Surface {
                        surface,
                        texture: tex,
                    },
                },
                exact_gpu_device::Command::Present {
                    target: exact_gpu_device::PresentTarget::Surface {
                        surface,
                        texture: tex,
                    },
                },
            ],
        };
        exact_gpu_device::Device::submit(&mut dev, exact_gpu_device::SubmissionId(1), &frame);
        let replies = exact_gpu_device::Device::poll(&mut dev);
        let refused = replies
            .iter()
            .find_map(|r| match &r.body {
                exact_gpu_device::ReplyBody::Refused(e) => Some(e),
                _ => None,
            })
            .expect("duplicate surface present must be refused");
        assert_eq!(refused.command_index, 2);
        assert!(
            refused.reason.contains("surface presented twice"),
            "{refused:?}"
        );
    }
}
