use super::*;
use exact_gpu_device::{
    ByteRange, ComputePipelineDesc, Handle, ScalarKind, Stages, VertexAttribute, VertexFormat,
    VertexStep,
};
use exact_gpu_manifest::{
    encode_metal_manifest, encode_vulkan_manifest, BakedMetalVariant, MetalAbi, MetalStageSlots,
};

const PERIOD: u64 = 16_666_667;
const SMALL_VIEW: ViewFacts = ViewFacts {
    points: [272.0, 272.0],
    scale: 1.0,
    safe: [0.0; 4],
};

fn drift_spec() -> BakeSpec {
    BakeSpec {
        name: "drift",
        renderer: RendererKind::Standard,
        producers: exact_game_drift::interactive::producers,
        make_world: |caps, eager| {
            exact_game_drift::hosted_with_bundle_for(
                exact_game_drift::Args::default(),
                None,
                caps,
                eager,
            )
        },
        view: SMALL_VIEW,
        frames: 8,
        period_ns: PERIOD,
        probes: &[],
        compute_shaders: None,
        render_shaders: None,
    }
}

fn greybox_spec() -> BakeSpec {
    BakeSpec {
        name: "greybox",
        renderer: RendererKind::ForPost,
        producers: exact_game_greybox::host::producers,
        make_world: |caps, eager| {
            exact_game_greybox::hosted_with_bundle_for(
                exact_game_greybox::Args::default(),
                None,
                caps,
                eager,
            )
        },
        view: SMALL_VIEW,
        frames: 8,
        period_ns: PERIOD,
        probes: &[],
        compute_shaders: None,
        render_shaders: None,
    }
}

/// Minimal synthetic MTLB container listing the requested functions and no others.
fn mtlb_listing(functions: &[(&str, u8)]) -> Vec<u8> {
    let mut groups = Vec::new();
    for (name, kind) in functions {
        let mut group = Vec::new();
        group.extend(b"NAME");
        group.extend((name.len() as u16 + 1).to_le_bytes());
        group.extend(name.as_bytes());
        group.push(0);
        group.extend(b"TYPE\x01\x00");
        group.push(*kind);
        group.extend(b"ENDT");
        groups.extend((group.len() as u32 + 4).to_le_bytes());
        groups.extend(group);
    }
    let mut bytes = b"MTLB".to_vec();
    bytes.resize(24, 0);
    bytes.extend(40u64.to_le_bytes());
    bytes.extend((groups.len() as u64).to_le_bytes());
    bytes.extend((functions.len() as u32).to_le_bytes());
    bytes.extend(groups);
    bytes
}

#[test]
fn drift_and_greybox_bake_and_verify_end_to_end() {
    for spec in [drift_spec(), greybox_spec()] {
        let report = bake_spec(&spec, TargetKind::Vulkan).expect("Vulkan bake succeeds");
        assert!(report.key_rows > 0);
        assert!(report.shader_count > 0);
        assert!(report.layout_count >= report.shader_count);
        let meta = report.meta_text();
        assert!(meta.contains("renderer=baked\n"), "{meta}");
        assert!(
            meta.contains(&format!("bundle_sha256={}\n", report.bundle_sha256_hex())),
            "{meta}"
        );
        assert!(
            meta.contains(&format!(
                "manifest_sha256={}\n",
                report.manifest_sha256_hex()
            )),
            "{meta}"
        );

        let verified = verify_bundle(&spec, &report.bundle, TargetKind::Vulkan)
            .expect("freshly baked bundle verifies");
        assert_eq!(verified.bundle_sha256, report.bundle_sha256);
        assert_eq!(verified.manifest_sha256, report.manifest_sha256);
        assert_eq!(verified.key_rows, report.key_rows);
    }
}

/// W1 seed 2(a): Swapped two row values in EXGSKEY1 with an intact pinned manifest
/// must be refused by verify_bundle.
#[test]
fn seeded_swapped_shader_key_rows_with_intact_manifest_are_refused() {
    let spec = drift_spec();
    let report = bake_spec(&spec, TargetKind::Vulkan).expect("bake drift");
    let (mut keys, manifest) = ShaderKeys::decode(&report.bundle).expect("decode");
    let selections: Vec<_> = keys.0.keys().cloned().collect();
    assert!(selections.len() >= 2, "drift needs at least 2 key rows");
    let r0 = keys.0[&selections[0]];
    let r1 = keys.0[&selections[1]];
    assert_ne!(r0, r1);
    keys.0.insert(selections[0].clone(), r1);
    keys.0.insert(selections[1].clone(), r0);

    let mut swapped_bundle = keys.encode();
    swapped_bundle.extend_from_slice(manifest);

    let err = verify_bundle(&spec, &swapped_bundle, TargetKind::Vulkan)
        .expect_err("swapped EXGSKEY1 rows must be refused");
    assert!(
        err.contains("disagrees with source-derived expected table"),
        "{err}"
    );
}

/// W1 seed 2(b): Omitting a second vertex layout for an existing ShaderKey must be refused.
#[test]
fn seeded_omitted_second_vertex_layout_for_existing_shader_key_is_refused() {
    let spec = drift_spec();
    let mut captured = capture_shaders(&spec, TargetKind::Vulkan).expect("capture drift");
    let report = bake_spec(&spec, TargetKind::Vulkan).expect("bake drift");
    let validator = open_pinned_spirv_validator().expect("spirv-val");

    // Control passes against the unmodified capture.
    verify_bundle_with_captured(
        spec.name,
        &report.bundle,
        &captured,
        TargetKind::Vulkan,
        Some(&validator),
    )
    .expect("unmodified closure passes");

    // Seed: require an additional distinct vertex layout on an already-present ShaderKey.
    captured.modules[0].layouts.push(vec![VertexLayout {
        stride: 32,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32x4,
            offset: 0,
            location: 7,
        }],
    }]);

    let err = verify_bundle_with_captured(
        spec.name,
        &report.bundle,
        &captured,
        TargetKind::Vulkan,
        Some(&validator),
    )
    .expect_err("missing second vertex layout for existing ShaderKey must be refused");
    assert!(err.contains("missing expected (shader"), "{err}");
}

/// W1 seed 2(c): Correctly resealed invalid SPIR-V module must be refused by pinned
/// SpirvValidator::validate_module on both drift and greybox.
#[test]
fn seeded_resealed_invalid_spirv_module_is_refused_by_spirv_val() {
    for spec in [drift_spec(), greybox_spec()] {
        let report = bake_spec(&spec, TargetKind::Vulkan).expect("bake");
        let (keys, manifest) = ShaderKeys::decode(&report.bundle).expect("decode keys");
        let mut shaders = decode_vulkan_manifest(manifest).expect("decode manifest");
        // Append an illegal OpTypeVoid %1 instruction after OpFunctionEnd so structural
        // instruction framing in decode_vulkan_manifest still passes once resealed, while
        // spirv-val rejects the invalid SPIR-V module.
        shaders[0].modules[0].extend_from_slice(&[(2u32 << 16) | 19u32, 1u32]);
        shaders[0].manifest_sha256 = shaders[0].digest();
        let resealed_manifest = encode_vulkan_manifest(&shaders).expect("re-encode manifest");

        // Confirm decode_vulkan_manifest alone would have accepted the resealed payload.
        decode_vulkan_manifest(&resealed_manifest)
            .expect("structural manifest decoder accepts resealed invalid SPIR-V");

        let mut tampered_bundle = keys.encode();
        tampered_bundle.extend_from_slice(&resealed_manifest);

        let err = verify_bundle(&spec, &tampered_bundle, TargetKind::Vulkan)
            .expect_err("resealed invalid SPIR-V must be refused by spirv-val");
        assert!(err.contains("spirv-val rejected"), "{err}");
    }
}

#[test]
fn seeded_resealed_vulkan_vertex_kind_must_match_the_source() {
    let spec = drift_spec();
    let report = bake_spec(&spec, TargetKind::Vulkan).expect("bake drift");
    let (keys, manifest) = ShaderKeys::decode(&report.bundle).unwrap();
    let mut shaders = decode_vulkan_manifest(manifest).unwrap();
    for shader in &mut shaders {
        let mut inputs = shader
            .reflection
            .entries
            .iter_mut()
            .flat_map(|e| &mut e.vertex_inputs);
        if let Some(input) = inputs.find(|input| input.kind == ScalarKind::Float) {
            input.kind = ScalarKind::Uint;
            shader.manifest_sha256 = shader.digest();
            break;
        }
    }
    let mut bundle = keys.encode();
    bundle.extend(encode_vulkan_manifest(&shaders).unwrap());
    let err = verify_bundle(&spec, &bundle, TargetKind::Vulkan)
        .expect_err("the shader key and SPIR-V still match, but the vertex kind changed");
    assert!(
        err.contains("reflection disagrees with captured WGSL"),
        "{err}"
    );
}

/// W1 seed 2(d): Missing or wrong-version spirv-val must fail closed.
#[test]
fn seeded_missing_or_wrong_version_spirv_val_fails_closed() {
    let missing = open_spirv_validator_at("/nonexistent/exact-missing-spirv-val")
        .err()
        .expect("missing spirv-val must fail closed");
    assert!(missing.contains("cannot run spirv-val"), "{missing}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("exact-game-bake-wrong-spv-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let fake = dir.join("fake-spirv-val");
        std::fs::write(&fake, "#!/bin/sh\necho 'SPIRV-Tools v2024.0 wrong'\n")
            .expect("write fake spirv-val");
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake spirv-val");
        let wrong = open_spirv_validator_at(&fake)
            .err()
            .expect("wrong-version spirv-val must fail closed");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(wrong.contains("version mismatch"), "{wrong}");
    }
}

/// W1 seed 2(e): Metal bundle compiled for IosSimulator where Ios is requested must be refused.
#[test]
fn seeded_metal_target_and_resealed_vertex_kind_mismatches_are_refused() {
    let wgsl = "
@vertex fn vs() -> @builtin(position) vec4f { return vec4f(0.0); }
@vertex fn vi(@location(0) bits: u32) -> @builtin(position) vec4f { return vec4f(f32(bits)); }";
    let (key, mut reflection) = reflect_wgsl(wgsl).unwrap();
    let mut table = ShaderKeys::default();
    table.0.insert(
        exact_game_render_core::Selection {
            name: "synthetic".into(),
            words: vec![1],
        },
        exact_game_render_core::Row::new(key, wgsl),
    );
    let captured = CapturedShaders {
        table: table.clone(),
        modules: vec![CapturedModule {
            key,
            wgsl: wgsl.to_string(),
            layouts: vec![Vec::new()],
        }],
    };
    let stages = vec![MetalStageSlots {
        entry_wgsl: "vs".into(),
        entry_msl: "vs_".into(),
        stage: Stages::Vertex,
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
    }];
    let abi = MetalAbi {
        manifest_version: MANIFEST_VERSION,
        target: MetalTarget::IosSimulator,
        min_os: "15.0".into(),
        msl_version: (2, 4),
        math_mode: MetalMathMode::DefaultFast,
        preserve_invariance: true,
        bounds_check_policy: "restrict".into(),
        translator_version: exact_gpu_manifest::SHADER_TRANSLATOR.into(),
        compiler_version: "Apple metal version 32023.155".into(),
    };
    let sealed = |reflection| {
        let variant = BakedMetalVariant::new(
            Vec::new(),
            abi.clone(),
            reflection,
            stages.clone(),
            vec![mtlb_listing(&[("vs_", 0)])],
        );
        let mut bytes = table.encode();
        bytes.extend(encode_metal_manifest(&[variant]).unwrap());
        bytes
    };
    let bundle = sealed(reflection.clone());

    // Control: matching target (IosSimulator) succeeds.
    verify_bundle_with_captured(
        "synthetic",
        &bundle,
        &captured,
        TargetKind::MetalIosSimulator,
        None,
    )
    .expect("matching IosSimulator target verifies");

    // Seed: requesting Ios refuses the IosSimulator bundle.
    let err =
        verify_bundle_with_captured("synthetic", &bundle, &captured, TargetKind::MetalIos, None)
            .expect_err("IosSimulator bundle must be refused when Ios is requested");
    assert!(err.contains("Metal library target mismatch"), "{err}");

    // Neither integer kind is served by the empty layout, so the stage list still fits.
    reflection.entries[1].vertex_inputs[0].kind = ScalarKind::Sint;
    let err = verify_bundle_with_captured(
        "synthetic",
        &sealed(reflection),
        &captured,
        TargetKind::MetalIosSimulator,
        None,
    )
    .expect_err("the unserved entry still belongs to the same WGSL module");
    assert!(
        err.contains("reflection disagrees with captured WGSL"),
        "{err}"
    );
}

/// W1 seed: CreateComputePipeline referencing an unknown shader handle fails closed.
#[test]
fn seeded_create_compute_pipeline_unknown_shader_fails_closed() {
    let mut acc = ShaderCapture::default();
    let frame = Frame {
        commands: vec![Command::CreateComputePipeline(
            Handle::new(1, 1),
            ComputePipelineDesc {
                layout: Handle::new(2, 1),
                shader: Handle::new(0, 1),
                entry: ByteRange {
                    offset: 0,
                    length: 0,
                },
            },
        )],
        bytes: Vec::new(),
    };
    let err = acc
        .scan_frame("synthetic", &frame)
        .expect_err("CreateComputePipeline with unknown shader must fail closed");
    assert!(err.contains("unknown shader handle"), "{err}");
}

/// LLP 1232.002 D2: compute-only modules, mixed render+compute modules, and BakeSpec compute
/// shader declarations capture, bake, verify, and resolve through EXGSKEY1 without raw source.
#[test]
fn compute_only_and_mixed_modules_capture_bake_and_verify() {
    let compute_wgsl = "
@group(0) @binding(0) var<storage, read_write> out_data: array<u32>;
@compute @workgroup_size(4, 1, 1)
fn main(@builtin(global_invocation_id) id: vec3u) {
    out_data[id.x] = id.x * 3u + 1u;
}";
    let mixed_wgsl = "
@group(0) @binding(0) var<storage, read_write> counts: array<u32>;
@vertex fn vs(@location(0) pos: vec2f) -> @builtin(position) vec4f {
    return vec4f(pos, 0.0, 1.0);
}
@vertex fn vi(@location(0) bits: u32) -> @builtin(position) vec4f {
    return vec4f(f32(bits));
}
@fragment fn fs() -> @location(0) vec4f {
    return vec4f(1.0, 0.0, 0.0, 1.0);
}
@compute @workgroup_size(2, 1, 1)
fn cs(@builtin(global_invocation_id) id: vec3u) {
    counts[id.x] = counts[id.x] + 1u;
}";

    // 1. Compute-only frame capture + Vulkan & Metal bake + verification.
    let mut bytes = compute_wgsl.as_bytes().to_vec();
    let entry_off = bytes.len() as u32;
    bytes.extend_from_slice(b"main");
    let frame = Frame {
        commands: vec![
            Command::CreateShaderModule(
                Handle::new(0, 1),
                ByteRange {
                    offset: 0,
                    length: compute_wgsl.len() as u32,
                },
                Capabilities(0),
            ),
            Command::CreateComputePipeline(
                Handle::new(1, 1),
                ComputePipelineDesc {
                    layout: Handle::new(2, 1),
                    shader: Handle::new(0, 1),
                    entry: ByteRange {
                        offset: entry_off,
                        length: 4,
                    },
                },
            ),
        ],
        bytes,
    };

    let mut table = ShaderKeys::default();
    let decls = vec![ComputeShaderDecl {
        name: "compute-hist".into(),
        words: vec![1],
        wgsl: compute_wgsl.into(),
    }];
    add_compute_keys(&mut table, "compute-only", &decls).unwrap();
    let captured =
        capture_from_frames("compute-only", std::slice::from_ref(&frame), table.clone()).unwrap();
    assert_eq!(captured.modules.len(), 1);
    assert_eq!(
        captured.modules[0].layouts,
        vec![Vec::<VertexLayout>::new()]
    );

    // Undeclared compute pipeline fails closed.
    let empty_table = ShaderKeys::default();
    let err = capture_from_frames("compute-only", &[frame], empty_table).unwrap_err();
    assert!(
        err.contains("absent from expected selection table"),
        "{err}"
    );

    // Vulkan bake + verify with pinned spirv-val.
    if let Ok(validator) = open_pinned_spirv_validator() {
        let report = bake_captured(
            "compute-only",
            &captured,
            TargetKind::Vulkan,
            &GameTarget::Vulkan(validator),
        )
        .unwrap();
        let validator2 = open_pinned_spirv_validator().unwrap();
        let verified = verify_bundle_with_captured(
            "compute-only",
            &report.bundle,
            &captured,
            TargetKind::Vulkan,
            Some(&validator2),
        )
        .unwrap();
        assert_eq!(verified.shader_count, 1);
        // Key lookup through decoded EXGSKEY1 matches the baked manifest key.
        let (decoded_keys, manifest) = ShaderKeys::decode(&report.bundle).unwrap();
        let resolved_key = decoded_keys
            .key(
                &Selection {
                    name: "compute-hist".into(),
                    words: vec![1],
                },
                compute_wgsl,
            )
            .unwrap();
        let vk_shaders = decode_vulkan_manifest(manifest).unwrap();
        assert_eq!(vk_shaders[0].reflection.key, resolved_key);
    }

    #[cfg(target_os = "macos")]
    {
        let report = bake_captured(
            "compute-only",
            &captured,
            TargetKind::MetalMacOs,
            &GameTarget::Metal(MetalTarget::MacOs, MetalMathMode::DefaultFast),
        )
        .unwrap();
        let verified = verify_bundle_with_captured(
            "compute-only",
            &report.bundle,
            &captured,
            TargetKind::MetalMacOs,
            None,
        )
        .unwrap();
        assert_eq!(verified.shader_count, 1);
        let (_, manifest) = ShaderKeys::decode(&report.bundle).unwrap();
        let metal_variants = decode_metal_manifest(manifest).unwrap();
        assert_eq!(metal_variants[0].stages[0].workgroup_size, [4, 1, 1]);
    }

    // 2. Mixed render + compute module capture + bake + verify.
    let mut mixed_bytes = mixed_wgsl.as_bytes().to_vec();
    let vs_off = mixed_bytes.len() as u32;
    mixed_bytes.extend_from_slice(b"vs");
    let fs_off = mixed_bytes.len() as u32;
    mixed_bytes.extend_from_slice(b"fs");
    let cs_off = mixed_bytes.len() as u32;
    mixed_bytes.extend_from_slice(b"cs");
    let vlayout = VertexLayout {
        stride: 8,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32x2,
            offset: 0,
            location: 0,
        }],
    };
    let mixed_frame = Frame {
        commands: vec![
            Command::CreateShaderModule(
                Handle::new(0, 1),
                ByteRange {
                    offset: 0,
                    length: mixed_wgsl.len() as u32,
                },
                Capabilities(0),
            ),
            Command::CreateRenderPipeline(
                Handle::new(1, 1),
                exact_gpu_device::PipelineDesc {
                    layout: Handle::new(2, 1),
                    shader: Handle::new(0, 1),
                    vertex_entry: ByteRange {
                        offset: vs_off,
                        length: 2,
                    },
                    fragment_entry: Some(ByteRange {
                        offset: fs_off,
                        length: 2,
                    }),
                    vertices: vec![vlayout.clone()],
                    targets: vec![],
                    depth: None,
                    topology: exact_gpu_device::Topology::TriangleList,
                    strip_index: None,
                    samples: exact_gpu_device::SampleCount::One,
                    cull: exact_gpu_device::Cull::None,
                    front: exact_gpu_device::FrontFace::Ccw,
                },
            ),
            Command::CreateComputePipeline(
                Handle::new(2, 1),
                ComputePipelineDesc {
                    layout: Handle::new(2, 1),
                    shader: Handle::new(0, 1),
                    entry: ByteRange {
                        offset: cs_off,
                        length: 2,
                    },
                },
            ),
        ],
        bytes: mixed_bytes,
    };
    let mut mixed_table = ShaderKeys::default();
    add_compute_keys(
        &mut mixed_table,
        "mixed",
        &[ComputeShaderDecl {
            name: "mixed-module".into(),
            words: vec![0],
            wgsl: mixed_wgsl.into(),
        }],
    )
    .unwrap();
    // A second frame can reuse the module and name a different vertex entry.
    let Command::CreateRenderPipeline(_, mut desc) = mixed_frame.commands[1].clone() else {
        unreachable!()
    };
    desc.vertex_entry = ByteRange {
        offset: 0,
        length: 2,
    };
    desc.fragment_entry = Some(ByteRange {
        offset: 2,
        length: 2,
    });
    let next_frame = |pipeline| Frame {
        commands: vec![Command::CreateRenderPipeline(Handle::new(3, 1), pipeline)],
        bytes: b"vifs".to_vec(),
    };
    let mut bad_first = mixed_frame.clone();
    bad_first.bytes[vs_off as usize..][..2].copy_from_slice(b"xx");
    let refusal = capture_from_frames("mixed", &[bad_first], mixed_table.clone()).unwrap_err();
    assert!(refusal.contains("Vertex entry `xx`"), "{refusal}");
    for (offset, stage) in [(fs_off, "Fragment"), (cs_off, "Compute")] {
        let mut wrong_stage = mixed_frame.clone();
        wrong_stage.bytes[offset as usize..][..2].copy_from_slice(b"vs");
        let error = capture_from_frames("mixed", &[wrong_stage], mixed_table.clone()).unwrap_err();
        assert!(error.contains(&format!("{stage} entry `vs`")), "{error}");
    }
    let mut duplicate = mixed_frame.clone();
    if let Command::CreateRenderPipeline(_, pipeline) = &mut duplicate.commands[1] {
        pipeline.vertices.push(vlayout);
    }
    let err = capture_from_frames("mixed", &[duplicate], mixed_table.clone()).unwrap_err();
    assert!(err.contains("Vertex entry `vs`"), "{err}");
    let refusal = capture_from_frames(
        "mixed",
        &[mixed_frame.clone(), next_frame(desc.clone())],
        mixed_table.clone(),
    )
    .expect_err("vi needs an unsigned integer even if another entry serves this layout");
    assert!(refusal.contains("Vertex entry `vi`"), "{refusal}");
    desc.vertices[0].attributes[0].format = VertexFormat::Uint32;
    let mut stale = desc.clone();
    stale.shader = Handle::new(0, 2);
    let mut retired = next_frame(desc.clone());
    retired.commands.insert(
        0,
        Command::Destroy(exact_gpu_device::Kind::ShaderModule, Handle::new(0, 1)),
    );
    for invalid in [next_frame(stale), retired] {
        let err = capture_from_frames(
            "mixed",
            &[mixed_frame.clone(), invalid],
            mixed_table.clone(),
        )
        .expect_err("a pipeline must refer to a live shader in the same generation");
        assert!(err.contains("unknown shader handle"), "{err}");
    }
    let mixed_captured =
        capture_from_frames("mixed", &[mixed_frame, next_frame(desc)], mixed_table).unwrap();
    assert_eq!(mixed_captured.modules.len(), 1);
    assert_eq!(mixed_captured.modules[0].layouts.len(), 3);

    if let Ok(validator) = open_pinned_spirv_validator() {
        let report = bake_captured(
            "mixed",
            &mixed_captured,
            TargetKind::Vulkan,
            &GameTarget::Vulkan(validator),
        )
        .unwrap();
        let validator2 = open_pinned_spirv_validator().unwrap();
        verify_bundle_with_captured(
            "mixed",
            &report.bundle,
            &mixed_captured,
            TargetKind::Vulkan,
            Some(&validator2),
        )
        .unwrap();
    }

    // 3. BakeSpec::compute_shaders hook on a live world spec.
    let mut with_compute = drift_spec();
    with_compute.compute_shaders = Some(|_| {
        vec![ComputeShaderDecl {
            name: "drift-diag-compute".into(),
            words: vec![0],
            wgsl: "
@group(0) @binding(0) var<storage, read_write> out_data: array<u32>;
@compute @workgroup_size(4, 1, 1)
fn main(@builtin(global_invocation_id) id: vec3u) {
    out_data[id.x] = id.x;
}"
            .into(),
        }]
    });
    let table_with_compute = expected_table(&with_compute, TargetKind::Vulkan).unwrap();
    assert!(table_with_compute.0.contains_key(&Selection {
        name: "drift-diag-compute".into(),
        words: vec![0],
    }));
    let captured_with_compute = capture_shaders(&with_compute, TargetKind::Vulkan).unwrap();
    if let Ok(validator) = open_pinned_spirv_validator() {
        let report = bake_captured(
            with_compute.name,
            &captured_with_compute,
            TargetKind::Vulkan,
            &GameTarget::Vulkan(validator),
        )
        .unwrap();
        let validator2 = open_pinned_spirv_validator().unwrap();
        verify_bundle_with_captured(
            with_compute.name,
            &report.bundle,
            &captured_with_compute,
            TargetKind::Vulkan,
            Some(&validator2),
        )
        .unwrap();
    }
}

/// W1 seed 2(g): Failed scripted probe admission must fail the bake instead of being swallowed.
#[test]
fn seeded_failed_scripted_probe_admission_fails_bake() {
    let bad_probe = BakeSpec {
        probes: &[ProbeStep {
            frame: 0,
            post: "unsupported_probe_command",
        }],
        ..drift_spec()
    };
    let err = capture_shaders(&bad_probe, TargetKind::Vulkan)
        .expect_err("refused bake probe must fail capture_shaders");
    assert!(err.contains("was refused"), "{err}");
}

/// LLP 1232.001 D1: Pure runtime capabilities (TimestampQueries, TransientAttachments,
/// compressed texture formats) MUST NOT alter baked shader keys relative to TargetKind::capabilities().
#[test]
fn bake_shader_keys_are_invariant_to_pure_runtime_capabilities() {
    let runtime_caps = Capabilities::TIMESTAMP_QUERIES
        | Capabilities::TRANSIENT_ATTACHMENTS
        | Capabilities::TEXTURE_COMPRESSION_ASTC
        | Capabilities::TEXTURE_COMPRESSION_BC;
    for spec in [drift_spec(), greybox_spec()] {
        for target in [
            TargetKind::MetalMacOs,
            TargetKind::MetalIos,
            TargetKind::MetalIosSimulator,
            TargetKind::Vulkan,
        ] {
            let base_table = expected_table(&spec, target).expect("base table");
            let combined = target.capabilities() | runtime_caps;
            let mut renderer = match spec.renderer {
                RendererKind::Standard => Renderer::new(combined, 1, 0),
                RendererKind::ForPost => Renderer::for_post(combined, 1, 0),
            };
            renderer.record_selections().expect("record");
            (spec.producers)(&mut renderer);
            let runtime_table = renderer
                .shader_table(|text| shader_key(text).expect("key"))
                .expect("runtime table");
            assert_eq!(
                base_table, runtime_table,
                "{} {:?}: pure runtime capabilities altered shader keys",
                spec.name, target
            );
        }
    }
}

/// LLP 1233.000 D1.5: Host-only RenderShaderDecl integrates into add_render_keys,
/// capture_render_decls, BakeSpec, bake_spec, and verify_bundle, and refuses invalid decls.
#[test]
fn render_shader_decl_bakes_verifies_and_refuses_invalid_inputs() {
    use exact_gpu_device::VertexLayout;

    const SIMPLE_RENDER_WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4f,
};

@vertex
fn vs_main(@location(0) p: vec3f) -> VsOut {
    var out: VsOut;
    out.pos = vec4f(p, 1.0);
    return out;
}

@fragment
fn fs_main() -> @location(0) vec4f {
    return vec4f(1.0, 0.0, 0.0, 1.0);
}
"#;
    let layout = vec![VertexLayout {
        stride: 12,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            location: 0,
            offset: 0,
            format: VertexFormat::Float32x3,
        }],
    }];
    let valid_decl = RenderShaderDecl {
        name: "test-render-decl".into(),
        words: vec![7],
        wgsl: SIMPLE_RENDER_WGSL.into(),
        layouts: vec![layout.clone()],
    };

    // W1 refusal: empty vertex layouts list.
    let mut table = ShaderKeys::default();
    let empty_layouts = RenderShaderDecl {
        layouts: Vec::new(),
        ..valid_decl.clone()
    };
    let err = add_render_keys(&mut table, "test", &[empty_layouts])
        .expect_err("empty vertex layouts must be refused");
    assert!(err.contains("at least one vertex layout"), "{err}");

    // W1 refusal: missing @vertex entry point.
    let no_vertex = RenderShaderDecl {
        wgsl: "@fragment fn fs_main() -> @location(0) vec4f { return vec4f(1.0); }".into(),
        ..valid_decl.clone()
    };
    let err = add_render_keys(&mut table, "test", &[no_vertex])
        .expect_err("render shader without @vertex must be refused");
    assert!(err.contains("@vertex"), "{err}");

    // Standalone capture_render_decls path.
    let captured_standalone =
        capture_render_decls("standalone-render", std::slice::from_ref(&valid_decl))
            .expect("capture_render_decls succeeds");
    assert_eq!(captured_standalone.modules.len(), 1);
    assert_eq!(captured_standalone.modules[0].layouts, vec![layout.clone()]);
    assert!(captured_standalone.table.0.contains_key(&Selection {
        name: "test-render-decl".into(),
        words: vec![7],
    }));

    // Full BakeSpec::render_shaders -> expected_table -> bake_spec -> verify_bundle path.
    let mut with_render = drift_spec();
    with_render.render_shaders = Some(|_| {
        vec![RenderShaderDecl {
            name: "drift-extra-render".into(),
            words: vec![3],
            wgsl: SIMPLE_RENDER_WGSL.into(),
            layouts: vec![vec![VertexLayout {
                stride: 12,
                step: VertexStep::Vertex,
                attributes: vec![VertexAttribute {
                    location: 0,
                    offset: 0,
                    format: VertexFormat::Float32x3,
                }],
            }]],
        }]
    });
    let expected = expected_table(&with_render, TargetKind::Vulkan).expect("expected table");
    assert!(expected.0.contains_key(&Selection {
        name: "drift-extra-render".into(),
        words: vec![3],
    }));
    #[cfg(target_os = "macos")]
    {
        let metal = bake_spec(&with_render, TargetKind::MetalMacOs)
            .expect("Metal bake_spec with render_shaders");
        assert!(metal.key_rows >= expected.0.len());
        let verified = verify_bundle(&with_render, &metal.bundle, TargetKind::MetalMacOs)
            .expect("verify_bundle succeeds for Metal bundle with render_shaders");
        assert_eq!(verified.bundle_sha256, metal.bundle_sha256);
    }
    if open_pinned_spirv_validator().is_ok() {
        let report =
            bake_spec(&with_render, TargetKind::Vulkan).expect("bake_spec with render_shaders");
        assert!(report.key_rows >= expected.0.len());
        let verified = verify_bundle(&with_render, &report.bundle, TargetKind::Vulkan)
            .expect("verify_bundle succeeds for Vulkan bundle with render_shaders");
        assert_eq!(verified.bundle_sha256, report.bundle_sha256);
    }
}
