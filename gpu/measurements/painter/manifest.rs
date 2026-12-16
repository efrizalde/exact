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
            53, 98, 183, 159, 124, 10, 232, 135, 207, 132, 254, 213, 5, 243, 177, 126, 80, 153,
            174, 36, 45, 21, 139, 146, 152, 88, 42, 108, 149, 15, 233, 8,
        ]),
        entries: vec![
            ShaderEntryReflection {
                name: "vs_main".into(),
                stage: Stages::Vertex,
                bindings: vec![ShaderBindingReflection {
                    group: 0,
                    binding: 0,
                    visibility: Stages::Vertex,
                    kind: BindingKind::Uniform,
                    min_binding_size: 16,
                }],
                vertex_inputs: vec![
                    VertexInput::new(0, ScalarKind::Float),
                    VertexInput::new(1, ScalarKind::Uint),
                    VertexInput::new(2, ScalarKind::Float),
                ],
            },
            ShaderEntryReflection {
                name: "fs_main".into(),
                stage: Stages::Fragment,
                bindings: vec![ShaderBindingReflection {
                    group: 0,
                    binding: 1,
                    visibility: Stages::Fragment,
                    kind: BindingKind::Texture,
                    min_binding_size: 0,
                }],
                vertex_inputs: vec![],
            },
        ],
    };
    BakedMetalVariant {
        key: reflection.key,
        vertex_layouts_hash: [
            173, 147, 133, 168, 5, 203, 238, 14, 247, 235, 28, 3, 22, 81, 28, 25, 2, 77, 224, 73,
            128, 194, 10, 160, 77, 3, 76, 108, 197, 213, 70, 137,
        ],
        vertex_layouts: vec![VertexLayout {
            stride: 36,
            step: VertexStep::Instance,
            attributes: [
                (0, VertexFormat::Float32x4),
                (16, VertexFormat::Uint32),
                (20, VertexFormat::Float32x4),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (offset, format))| VertexAttribute {
                format,
                offset,
                location: i as u32,
            })
            .collect(),
        }],
        abi: MetalAbi {
            manifest_version: MANIFEST_VERSION,
            target: MetalTarget::MacOs,
            min_os: "13.0".into(),
            msl_version: (2, 4),
            math_mode: MetalMathMode::Safe,
            preserve_invariance: true,
            bounds_check_policy: "restrict".into(),
            translator_version: "naga-30.0.2".into(),
            compiler_version,
        },
        reflection,
        stages: vec![
            MetalStageSlots {
                entry_wgsl: "vs_main".into(),
                entry_msl: "vs_main".into(),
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
                vertex_buffer_slots: vec![29],
                sizes_buffer_slot: Some(30),
                sizes_buffer_fields: vec![Some(29)],
                needs_sizes_buffer: true,
                has_vertex_pulling: true,
                max_buffer_slot: 30,
                max_texture_slot: 0,
                max_sampler_slot: 0,
                workgroup_size: [0; 3],
            },
            MetalStageSlots {
                entry_wgsl: "fs_main".into(),
                entry_msl: "fs_main".into(),
                stage: Stages::Fragment,
                bindings: vec![MetalBindingSlot {
                    group: 0,
                    binding: 1,
                    stage: Stages::Fragment,
                    buffer: None,
                    texture: Some(0),
                    sampler: None,
                    binding_array_size: None,
                }],
                vertex_buffer_slots: vec![],
                sizes_buffer_slot: None,
                sizes_buffer_fields: vec![],
                needs_sizes_buffer: false,
                has_vertex_pulling: false,
                max_buffer_slot: 0,
                max_texture_slot: 0,
                max_sampler_slot: 0,
                workgroup_size: [0; 3],
            },
        ],
        libraries,
        manifest_sha256,
    }
}
