// Baked fixture registration (LLP 1187 §3).
use exact_gpu_device::*;
use exact_gpu_manifest::*;
pub fn variant(
    libraries: Vec<Vec<u8>>,
    compiler_version: String,
    manifest_sha256: [u8; 32],
) -> BakedMetalVariant {
    let reflection = ShaderReflection {
        key: ShaderKey([
            9, 240, 26, 201, 195, 64, 218, 251, 74, 87, 87, 205, 114, 81, 243, 138, 140, 203, 144,
            120, 222, 150, 58, 230, 99, 92, 64, 14, 210, 232, 250, 196,
        ]),
        entries: vec![
            ShaderEntryReflection {
                name: "vs".into(),
                stage: Stages::Vertex,
                bindings: vec![ShaderBindingReflection {
                    group: 0,
                    binding: 0,
                    visibility: Stages::Vertex,
                    kind: BindingKind::Uniform,
                    min_binding_size: 16,
                }],
                vertex_inputs: (0..3)
                    .map(|i| VertexInput::new(i, ScalarKind::Float))
                    .collect(),
            },
            ShaderEntryReflection {
                name: "fs".into(),
                stage: Stages::Fragment,
                bindings: vec![],
                vertex_inputs: vec![],
            },
        ],
    };
    BakedMetalVariant {
        key: reflection.key,
        vertex_layouts_hash: [
            150, 61, 83, 122, 67, 85, 42, 192, 221, 108, 229, 167, 27, 109, 151, 215, 250, 138, 65,
            238, 161, 161, 134, 80, 85, 74, 147, 147, 203, 185, 220, 156,
        ],
        vertex_layouts: [
            (8, VertexStep::Vertex, &[(VertexFormat::Float32x2, 0)][..]),
            (
                32,
                VertexStep::Instance,
                &[(VertexFormat::Float32x4, 0), (VertexFormat::Float32x4, 16)],
            ),
        ]
        .into_iter()
        .scan(0, |location, (stride, step, attributes)| {
            let attributes = attributes
                .iter()
                .map(|&(format, offset)| {
                    *location += 1;
                    VertexAttribute {
                        format,
                        offset,
                        location: *location - 1,
                    }
                })
                .collect();
            Some(VertexLayout {
                stride,
                step,
                attributes,
            })
        })
        .collect(),
        abi: MetalAbi {
            manifest_version: MANIFEST_VERSION,
            target: MetalTarget::MacOs,
            min_os: "13.0".into(),
            msl_version: (2, 4),
            math_mode: MetalMathMode::DefaultFast,
            preserve_invariance: true,
            bounds_check_policy: "restrict".into(),
            translator_version: "naga-30.0.2".into(),
            compiler_version,
        },
        reflection,
        stages: vec![
            MetalStageSlots {
                entry_wgsl: "vs".into(),
                entry_msl: "vs".into(),
                stage: Stages::Vertex,
                bindings: vec![MetalBindingSlot {
                    group: 0,
                    binding: 0,
                    stage: Stages::Vertex,
                    buffer: Some(0),
                    texture: None,
                    sampler: None,
                    binding_array_size: None,
                }],
                vertex_buffer_slots: vec![29, 28],
                sizes_buffer_slot: Some(30),
                sizes_buffer_fields: vec![Some(29), Some(28)],
                needs_sizes_buffer: true,
                has_vertex_pulling: true,
                max_buffer_slot: 30,
                max_texture_slot: 0,
                max_sampler_slot: 0,
                workgroup_size: [0, 0, 0],
            },
            MetalStageSlots {
                entry_wgsl: "fs".into(),
                entry_msl: "fs".into(),
                stage: Stages::Fragment,
                bindings: vec![],
                vertex_buffer_slots: vec![],
                sizes_buffer_slot: None,
                sizes_buffer_fields: vec![],
                needs_sizes_buffer: false,
                has_vertex_pulling: false,
                max_buffer_slot: 0,
                max_texture_slot: 0,
                max_sampler_slot: 0,
                workgroup_size: [0, 0, 0],
            },
        ],
        libraries,
        manifest_sha256,
    }
}
