use super::*;
use exact_gpu_device::ShaderKey;

/// One vertex entry "vs" and its module: OpCapability Shader; OpEntryPoint Vertex %1 "vs".
fn base() -> BakedVulkanShader {
    BakedVulkanShader {
        reflection: ShaderReflection {
            key: ShaderKey([0; 32]),
            entries: vec![exact_gpu_device::ShaderEntryReflection {
                name: "vs".into(),
                stage: Stages::Vertex,
                vertex_inputs: vec![],
                bindings: vec![],
            }],
        },
        vertex_layouts: vec![[0; 32]],
        modules: vec![vec![
            MAGIC,
            VERSION,
            0,
            2,
            0,
            2 << 16 | 17,
            1,
            4 << 16 | 15,
            0,
            1,
            0x7376,
        ]],
        manifest_sha256: [0; 32],
        interfaces: vec![StageInterface::default()],
    }
}

fn sealed(mut a: BakedVulkanShader) -> Result<(), String> {
    a.manifest_sha256 = a.digest();
    a.verify()
}

#[test]
fn seeded_vulkan_artifact_and_layout_substitutions_are_refused() {
    let mut artifact = base();
    artifact.reflection.entries[0].vertex_inputs =
        vec![exact_gpu_device::VertexInput::new(0, ScalarKind::Uint)];
    artifact.manifest_sha256 = artifact.digest();
    artifact.verify().unwrap();
    for edit in [
        |a: &mut BakedVulkanShader| a.modules[0][3] = 3,
        |a: &mut BakedVulkanShader| a.vertex_layouts[0][0] = 1,
        |a: &mut BakedVulkanShader| {
            a.reflection.entries[0].vertex_inputs[0].kind = ScalarKind::Float
        },
    ] {
        let mut changed = artifact.clone();
        edit(&mut changed);
        assert!(changed.verify().unwrap_err().contains("SHA-256 mismatch"));
    }
}

#[test]
fn a_malformed_module_with_a_matching_digest_is_refused() {
    sealed(base()).unwrap();
    for (edit, reason) in [
        (vec![0], "word count"),
        (vec![2 << 16 | 17, 5], "capability"),
        (vec![9 << 16 | 17, 1], "word count"),
        // OpEntryPoint Fragment %1 "fs" beside the vertex entry.
        (
            vec![4 << 16 | 15, 4, 1, 0x7366],
            "more than one entry point",
        ),
    ] {
        let mut a = base();
        a.modules[0].extend(edit);
        let error = sealed(a).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    let mut renamed = base();
    renamed.reflection.entries[0].name = "fs".into();
    assert!(sealed(renamed).unwrap_err().contains("missing"));
    let mut fragment = base();
    fragment.modules[0][8] = 4;
    assert!(sealed(fragment).unwrap_err().contains("missing"));
    let mut unpaired = base();
    unpaired.modules.push(unpaired.modules[0].clone());
    let error = sealed(unpaired).unwrap_err();
    assert!(error.contains("one module per reflected entry"), "{error}");
}

fn varying(location: u32, kind: ScalarKind, components: u32) -> Varying {
    Varying {
        location,
        kind,
        components,
    }
}

#[test]
fn a_stage_pair_is_refused_where_its_interface_or_a_limit_disagrees() {
    let vertex = StageInterface {
        inputs: vec![],
        outputs: vec![varying(0, ScalarKind::Float, 4)],
    };
    let fragment = |inputs, outputs| StageInterface { inputs, outputs };
    let limits = [64, 64, 4];
    let out = vec![varying(0, ScalarKind::Float, 4)];
    vertex
        .pair(
            Some(&fragment(
                vec![varying(0, ScalarKind::Float, 3)],
                out.clone(),
            )),
            limits,
            1,
        )
        .unwrap();
    vertex.pair(None, limits, 0).unwrap();
    for (inputs, outputs, reason) in [
        (
            vec![varying(1, ScalarKind::Float, 4)],
            out.clone(),
            "mismatch at location 1",
        ),
        (
            vec![varying(0, ScalarKind::Uint, 4)],
            out.clone(),
            "mismatch at location 0",
        ),
        (vec![], vec![varying(4, ScalarKind::Float, 4)], "exceeds"),
        (vec![], vec![varying(0, ScalarKind::Sint, 4)], "exceeds"),
    ] {
        let error = vertex
            .pair(Some(&fragment(inputs, outputs)), limits, 1)
            .unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    let wide = StageInterface {
        inputs: vec![],
        outputs: vec![varying(16, ScalarKind::Float, 4)],
    };
    assert!(wide.pair(None, limits, 0).unwrap_err().contains("exceeds"));
}

#[test]
fn f16_spirv_capabilities_are_admitted_and_detected() {
    assert!(!base().requires_shader_f16());
    for cap in F16_CAPABILITIES {
        let mut a = base();
        a.modules[0].extend([2 << 16 | 17, cap]);
        a.manifest_sha256 = a.digest();
        a.verify().expect("f16 capability admitted");
        assert!(a.requires_shader_f16(), "cap {cap} must be detected");
    }
}

#[test]
fn compute_spirv_glcompute_and_empty_layouts_are_verified() {
    // OpCapability Shader; OpEntryPoint GLCompute %1 "cs"; OpExecutionMode %1 LocalSize 8 4 2.
    let compute_words = vec![
        MAGIC,
        VERSION,
        0,
        2,
        0,
        2 << 16 | 17,
        1,
        4 << 16 | 15,
        5,
        1,
        0x7363,
        6 << 16 | 16,
        1,
        17,
        8,
        4,
        2,
    ];
    let compute = BakedVulkanShader {
        reflection: ShaderReflection {
            key: ShaderKey([1; 32]),
            entries: vec![exact_gpu_device::ShaderEntryReflection {
                name: "cs".into(),
                stage: Stages::Compute,
                vertex_inputs: vec![],
                bindings: vec![],
            }],
        },
        vertex_layouts: vec![],
        modules: vec![compute_words.clone()],
        manifest_sha256: [0; 32],
        interfaces: vec![StageInterface::default()],
    };
    sealed(compute).expect("compute-only module admits empty vertex_layouts");
    assert_eq!(spirv_compute_local_size(&compute_words).unwrap(), [8, 4, 2]);

    // Non-compute module with empty vertex_layouts is still refused.
    let mut render_empty = base();
    render_empty.vertex_layouts.clear();
    assert!(
        sealed(render_empty)
            .unwrap_err()
            .contains("unordered or empty")
    );

    // Zero LocalSize axis is refused by spirv_compute_local_size.
    let mut bad_local = compute_words;
    bad_local[15] = 0;
    assert!(
        spirv_compute_local_size(&bad_local)
            .unwrap_err()
            .contains("LocalSize")
    );
}
