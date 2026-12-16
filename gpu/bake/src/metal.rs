use crate::{
    compiler::{self, MSL_VERSION},
    reflect::Shader,
};
use exact_gpu_device::{
    BindingKind, ShaderEntryReflection, ShaderReflection, Stages, VertexFormat, VertexLayout,
    VertexStep,
};
use exact_gpu_manifest::*;
use naga::{
    ResourceBinding,
    back::msl,
    proc::index::{BoundsCheckPolicies, BoundsCheckPolicy::Restrict},
};

/// Target-independent translation before the platform compiler produces a library: one
/// source for each entry the library holds, parallel to `stages`.
pub struct MetalTranslation {
    pub sources: Vec<String>,
    pub reflection: ShaderReflection,
    pub stages: Vec<MetalStageSlots>,
}

pub fn translate_metal(wgsl: &str, layouts: &[VertexLayout]) -> Result<MetalTranslation, String> {
    let shader = Shader::parse(wgsl)?;
    let (sources, stages) = translate(&shader, layouts)?;
    Ok(MetalTranslation {
        sources,
        reflection: shader.reflection,
        stages,
    })
}

pub fn bake_metal(
    wgsl: &str,
    vertex_layouts: &[VertexLayout],
    target: MetalTarget,
    math_mode: MetalMathMode,
) -> Result<BakedMetalVariant, String> {
    let translation = translate_metal(wgsl, vertex_layouts)?;
    let (abi, libraries) = compiler::compile(&translation.sources, target, math_mode)?;
    let variant = BakedMetalVariant::new(
        vertex_layouts.to_vec(),
        abi,
        translation.reflection,
        translation.stages,
        libraries,
    );
    variant.verify(target, BUFFER_LIMIT, TEXTURE_LIMIT, SAMPLER_LIMIT)?;
    Ok(variant)
}

/// Translates each entry the library holds on its own, as the reference executor's
/// translator gives a driver: a translation of several vertex entries that pull vertices
/// declares each pulled buffer's type once for each of them. A vertex entry is held only
/// when the layouts supply all its input locations with compatible numeric kinds.
pub(super) fn translate(
    shader: &Shader,
    layouts: &[VertexLayout],
) -> Result<(Vec<String>, Vec<MetalStageSlots>), String> {
    if shader.reflection.entries.is_empty()
        || shader.reflection.entries.len() != shader.module.entry_points.len()
    {
        return Err("Metal bake requires vertex, fragment, or compute entry points".into());
    }
    if layouts.len() > usize::from(SIZES_BUFFER_SLOT) {
        return Err("vertex buffer slot overflow: reserve buffer 30 for sizes".into());
    }
    check_vertex_layout(&shader.reflection.entries, layouts)?;
    let mappings = vertex_mappings(layouts)?;
    let entries = &shader.reflection.entries;
    let mut options = msl::Options {
        lang_version: MSL_VERSION,
        fake_missing_bindings: false,
        bounds_check_policies: BoundsCheckPolicies {
            index: Restrict,
            buffer: Restrict,
            image_load: Restrict,
            binding_array: Restrict,
        },
        zero_initialize_workgroup_memory: true,
        force_loop_bounding: true,
        emit_int_div_checks: true,
        ..Default::default()
    };
    let mut stages = Vec::new();
    for (i, entry) in entries
        .iter()
        .enumerate()
        .filter(|(_, e)| serves(e, layouts))
    {
        let (stage, resources) = stage_slots(shader, i, entry, &mappings)?;
        options
            .per_entry_point_map
            .insert(entry.name.clone(), resources);
        stages.push(stage);
    }
    let mut sources = Vec::with_capacity(stages.len());
    for stage in &mut stages {
        let selected = match stage.stage {
            Stages::Vertex => naga::ShaderStage::Vertex,
            Stages::Fragment => naga::ShaderStage::Fragment,
            Stages::Compute => naga::ShaderStage::Compute,
            Stages::VertexFragment => {
                return Err("combined Metal entry stage is unsupported".into());
            }
        };
        let is_compute = stage.stage == Stages::Compute;
        let pipeline = msl::PipelineOptions {
            entry_point: Some((selected, stage.entry_wgsl.clone())),
            vertex_pulling_transform: !is_compute && !mappings.is_empty(),
            vertex_buffer_mappings: if is_compute {
                Vec::new()
            } else {
                mappings.clone()
            },
            ..Default::default()
        };
        let (msl, info) = msl::write_string(&shader.module, &shader.info, &options, &pipeline)
            .map_err(|e| format!("{}: {e}", stage.entry_wgsl))?;
        let [name] = <[_; 1]>::try_from(info.entry_point_names)
            .map_err(|_| format!("{}: one translated entry", stage.entry_wgsl))?;
        stage.entry_msl = name.map_err(|e| format!("{}: {e}", stage.entry_wgsl))?;
        sources.push(msl);
    }
    Ok((sources, stages))
}

fn take_slot(next: &mut u8, limit: u8, kind: &str) -> Result<u8, String> {
    let slot = *next;
    if slot >= limit {
        return Err(format!(
            "Metal {kind} slot {slot} exceeds the available {limit} slots"
        ));
    }
    *next += 1;
    Ok(slot)
}

fn stage_slots(
    shader: &Shader,
    index: usize,
    entry: &ShaderEntryReflection,
    mappings: &[msl::VertexBufferMapping],
) -> Result<(MetalStageSlots, msl::EntryPointResources), String> {
    let is_vertex = entry.stage == Stages::Vertex;
    let vertex_buffer_slots: Vec<_> = mappings
        .iter()
        .filter(|_| is_vertex)
        .map(|m| m.id as u8)
        .collect();
    let has_vertex_pulling = !vertex_buffer_slots.is_empty();
    let usage = shader.info.get_entry_point(index);
    let mut runtime_bindings = Vec::new();
    for (h, var) in shader.module.global_variables.iter() {
        let ty = &shader.module.types[var.ty].inner;
        if ty.needs_host_buffer_byte_size(&shader.module.types) {
            if matches!(ty, naga::TypeInner::BindingArray { .. }) {
                return Err("runtime storage binding arrays are unsupported".into());
            }
            runtime_bindings.push(var.binding.filter(|_| !usage[h].is_empty()));
        }
    }
    let needs_sizes_buffer = has_vertex_pulling || runtime_bindings.iter().any(Option::is_some);
    let mut resources = msl::EntryPointResources {
        sizes_buffer: needs_sizes_buffer.then_some(SIZES_BUFFER_SLOT),
        ..Default::default()
    };
    let buffer_limit = vertex_buffer_slots
        .last()
        .copied()
        .or(resources.sizes_buffer)
        .unwrap_or(BUFFER_LIMIT);
    let [mut buffers, mut textures, mut samplers] = [0; 3];
    let mut bindings = Vec::new();
    for b in &entry.bindings {
        let mut target = msl::BindTarget::default();
        let mut slot = MetalBindingSlot {
            group: b.group,
            binding: b.binding,
            stage: entry.stage,
            buffer: None,
            texture: None,
            sampler: None,
            binding_array_size: None,
        };
        match b.kind {
            BindingKind::Uniform | BindingKind::StorageRead | BindingKind::StorageReadWrite => {
                slot.buffer = Some(take_slot(&mut buffers, buffer_limit, "buffer")?);
                target.buffer = slot.buffer;
            }
            BindingKind::Texture
            | BindingKind::TextureArray
            | BindingKind::DepthTexture
            | BindingKind::TextureUnfilterable
            | BindingKind::TextureUint
            | BindingKind::StorageTextureWriteRgba16Float
            | BindingKind::StorageTextureWriteR32Float
            | BindingKind::StorageTextureWriteRgba8Unorm => {
                slot.texture = Some(take_slot(&mut textures, TEXTURE_LIMIT, "texture")?);
                target.texture = slot.texture;
            }
            BindingKind::Sampler | BindingKind::ComparisonSampler => {
                slot.sampler = Some(take_slot(&mut samplers, SAMPLER_LIMIT, "sampler")?);
                target.sampler = slot.sampler.map(msl::BindSamplerTarget::Resource);
            }
        }
        resources.resources.insert(
            ResourceBinding {
                group: b.group,
                binding: b.binding,
            },
            target,
        );
        bindings.push(slot);
    }
    let mut fields = Vec::new();
    if needs_sizes_buffer {
        fields.extend(
            runtime_bindings
                .into_iter()
                .map(|b| b.and_then(|b| resources.resources[&b].buffer)),
        );
        if entry.stage != Stages::Compute {
            fields.extend(mappings.iter().map(|m| is_vertex.then_some(m.id as u8)));
        }
    }
    let stage = MetalStageSlots {
        entry_wgsl: entry.name.clone(),
        entry_msl: String::new(),
        stage: entry.stage,
        bindings,
        vertex_buffer_slots,
        sizes_buffer_slot: resources.sizes_buffer,
        sizes_buffer_fields: fields,
        needs_sizes_buffer,
        has_vertex_pulling,
        max_buffer_slot: resources.sizes_buffer.unwrap_or(buffers.saturating_sub(1)),
        max_texture_slot: textures.saturating_sub(1),
        max_sampler_slot: samplers.saturating_sub(1),
        workgroup_size: shader.workgroup_sizes[index],
    };
    Ok((stage, resources))
}

fn vertex_mappings(layouts: &[VertexLayout]) -> Result<Vec<msl::VertexBufferMapping>, String> {
    let mut mappings = Vec::new();
    for (i, layout) in layouts.iter().enumerate() {
        let stride = u32::try_from(layout.stride).map_err(|_| "Metal vertex stride exceeds u32")?;
        if stride == 0 {
            return Err("empty vertex layout has zero stride".into());
        }
        let mut attributes = Vec::with_capacity(layout.attributes.len());
        for attr in &layout.attributes {
            let offset = u32::try_from(attr.offset)
                .map_err(|_| "Metal vertex attribute offset exceeds u32")?;
            let format = match attr.format {
                VertexFormat::Float32 => naga_types::VertexFormat::Float32,
                VertexFormat::Float32x2 => naga_types::VertexFormat::Float32x2,
                VertexFormat::Float32x3 => naga_types::VertexFormat::Float32x3,
                VertexFormat::Float32x4 => naga_types::VertexFormat::Float32x4,
                VertexFormat::Uint32 => naga_types::VertexFormat::Uint32,
                VertexFormat::Unorm8x4 => naga_types::VertexFormat::Unorm8x4,
            };
            attributes.push(msl::AttributeMapping {
                shader_location: attr.location,
                offset,
                format,
            });
        }
        mappings.push(msl::VertexBufferMapping {
            id: u32::from(SIZES_BUFFER_SLOT) - 1 - i as u32,
            stride,
            step_mode: match layout.step {
                VertexStep::Vertex => msl::VertexBufferStepMode::ByVertex,
                VertexStep::Instance => msl::VertexBufferStepMode::ByInstance,
            },
            attributes,
        });
    }
    Ok(mappings)
}
