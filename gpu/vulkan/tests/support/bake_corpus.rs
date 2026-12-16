//! Bakes the parity fixtures' shaders when the test executable is compiled.
#[path = "device_frames.rs"]
mod device_frames;
#[path = "draw_states.rs"]
mod draw_states;
#[path = "fixtures.rs"]
mod fixtures;
#[path = "generated_frames.rs"]
mod generated_frames;

pub fn main() {
    use exact_gpu_bake::{SpirvValidator, bake_vulkan};
    use exact_gpu_device::*;
    use exact_gpu_painter::{DESTINATION_WGSL, PAINTER_WGSL, vertex_layout};
    use std::{collections::BTreeMap, fmt::Write, path::PathBuf};

    for path in [
        "tests/support/fixtures.rs",
        "tests/support/generated_frames.rs",
        "tests/support/bake_corpus.rs",
        "tests/support/device_frames.rs",
        "tests/support/draw_states.rs",
        "../wgpu/tests/fixtures/arrays.rs",
        "../wgpu/tests/fixtures/render_modes.rs",
        "../wgpu/tests/fixtures/packed_upload.rs",
        "../wgpu/tests/fixtures/blend_constant.rs",
        "../wgpu/tests/fixtures/copy_texture.rs",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    println!("cargo:rerun-if-env-changed=EXACT_SPIRV_VAL");
    let validator_path = std::env::var_os("EXACT_SPIRV_VAL").unwrap_or_else(|| "spirv-val".into());
    let validator_path = std::fs::canonicalize(&validator_path).unwrap_or_else(|_| {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|p| p.join(&validator_path))
            .find(|p| p.is_file())
            .unwrap_or_else(|| panic!("provide the pinned validator with EXACT_SPIRV_VAL"))
    });
    println!("cargo:rerun-if-changed={}", validator_path.display());
    let tool = SpirvValidator::open(validator_path).unwrap();

    let mut shaders = BTreeMap::<String, Vec<Vec<VertexLayout>>>::new();
    shaders.insert(PAINTER_WGSL.into(), vec![vec![vertex_layout()]]);
    shaders.insert(DESTINATION_WGSL.into(), vec![vec![vertex_layout()]]);
    let generated = fixtures::Case {
        name: "generated",
        bytes: 0,
        direct: None,
        capabilities: Capabilities::default(),
        frames: generated_frames::sequence(1),
    };
    let device = fixtures::Case {
        name: "device",
        bytes: 0,
        direct: None,
        capabilities: Capabilities::default(),
        frames: device_frames::frames()
            .into_iter()
            .map(|g| g.frame)
            .collect(),
    };
    let draws = fixtures::Case {
        name: "draw states",
        bytes: 0,
        direct: None,
        capabilities: Capabilities::default(),
        frames: vec![draw_states::changes(true)],
    };
    // The build reads the valid frame alone; the tests read the invalid passes.
    let _ = (
        draw_states::invalid,
        draw_states::indirect,
        draw_states::WIDTH,
        draw_states::SMALL,
        draw_states::launch,
    );
    for fixture in fixtures::cases()
        .into_iter()
        .chain([generated, device, draws])
    {
        // Build and replay use the same fixtures. The runtime opens only this baked index.
        let _ = (
            fixture.name,
            fixture.bytes,
            fixture.capabilities,
            fixture.direct,
        );
        let mut handles = BTreeMap::new();
        for frame in &fixture.frames {
            for command in &frame.commands {
                match command {
                    Command::CreateShaderModule(handle, source, _) => {
                        let text = std::str::from_utf8(arena(frame, *source).unwrap()).unwrap();
                        handles.insert(*handle, text);
                    }
                    Command::CreateRenderPipeline(_, desc) => {
                        let text = handles[&desc.shader];
                        shaders
                            .entry(text.into())
                            .or_default()
                            .push(desc.vertices.clone());
                    }
                    _ => {}
                }
            }
        }
    }
    let emit_shader = |generated: &mut String, wgsl: &str, layouts: &[&[VertexLayout]]| {
        let shader = bake_vulkan(wgsl, layouts, &tool)
            .unwrap_or_else(|error| panic!("cannot bake parity fixture: {error}\n{wgsl}"));
        writeln!(generated, "({wgsl:?}, BakedVulkanShader {{").unwrap();
        generated.push_str("modules: vec![\n");
        for words in &shader.modules {
            writeln!(generated, "vec!{words:?},").unwrap();
        }
        generated.push_str("],\n");
        writeln!(generated, "manifest_sha256: {:?},", shader.manifest_sha256).unwrap();
        writeln!(
            generated,
            "vertex_layouts: vec!{:?},",
            shader.vertex_layouts
        )
        .unwrap();
        writeln!(
            generated,
            "reflection: ShaderReflection {{ key: {:?}, entries: vec![",
            shader.reflection.key
        )
        .unwrap();
        for entry in &shader.reflection.entries {
            writeln!(
                generated,
                "ShaderEntryReflection {{ name: {:?}.into(), stage: Stages::{:?}, vertex_inputs: vec![",
                entry.name, entry.stage
            )
            .unwrap();
            for input in &entry.vertex_inputs {
                writeln!(
                    generated,
                    "VertexInput::new({}, ScalarKind::{:?}),",
                    input.location, input.kind
                )
                .unwrap();
            }
            generated.push_str("], bindings: vec![");
            for b in &entry.bindings {
                writeln!(
                    generated,
                    "ShaderBindingReflection {{ group: {}, binding: {}, visibility: Stages::{:?}, kind: BindingKind::{:?}, min_binding_size: {} }},",
                    b.group, b.binding, b.visibility, b.kind, b.min_binding_size
                )
                .unwrap();
            }
            generated.push_str("] },\n");
        }
        generated.push_str("] },\ninterfaces: vec![\n");
        for interface in &shader.interfaces {
            generated.push_str("StageInterface {");
            for (name, list) in [
                ("inputs", &interface.inputs),
                ("outputs", &interface.outputs),
            ] {
                write!(generated, "{name}: vec![").unwrap();
                for v in list {
                    write!(
                        generated,
                        "Varying {{ location: {}, kind: ScalarKind::{:?}, components: {} }},",
                        v.location, v.kind, v.components
                    )
                    .unwrap();
                }
                generated.push_str("],");
            }
            generated.push_str("},\n");
        }
        generated.push_str("] }),\n");
    };
    let mut generated =
        String::from("pub(super) fn baked() -> Vec<(&'static str, BakedVulkanShader)> { vec![\n");
    for (wgsl, layouts) in shaders {
        let layout_refs: Vec<_> = layouts.iter().map(Vec::as_slice).collect();
        emit_shader(&mut generated, &wgsl, &layout_refs);
    }
    generated.push_str("] }\n");

    let compute_wgsl = r#"
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@group(0) @binding(1) var src_mip: texture_2d<f32>;
@group(0) @binding(2) var dst_mip: texture_storage_2d<r32float, write>;

@compute @workgroup_size(64, 1, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x < 4u) {
        data[gid.x] = data[gid.x] * 3u + gid.x;
    } else {
        var acc: u32 = gid.x + 1u;
        for (var i: u32 = 0u; i < 64u; i = i + 1u) {
            acc = (acc * 1664525u + 1013904223u) ^ i;
        }
        data[gid.x] = acc;
    }
    if (gid.x == 0u) {
        let d00 = textureLoad(src_mip, vec2<i32>(0, 0), 0).r;
        let d10 = textureLoad(src_mip, vec2<i32>(1, 0), 0).r;
        let d01 = textureLoad(src_mip, vec2<i32>(0, 1), 0).r;
        let d11 = textureLoad(src_mip, vec2<i32>(1, 1), 0).r;
        let m = min(min(d00, d10), min(d01, d11));
        textureStore(dst_mip, vec2<i32>(0, 0), vec4<f32>(m, 0.0, 0.0, 1.0));
    }
}

@compute @workgroup_size(1, 1, 1)
fn read_mip1(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x == 0u) {
        data[4] = bitcast<u32>(textureLoad(src_mip, vec2<i32>(0, 0), 0).r);
    }
}
"#;
    generated.push_str("pub(super) fn baked_compute() -> (&'static str, BakedVulkanShader) {\n");
    emit_shader(&mut generated, compute_wgsl, &[]);
    // Remove trailing comma after tuple so it returns a value expression.
    let trimmed = generated.trim_end_matches(",\n").len();
    generated.truncate(trimmed);
    generated.push_str("\n}\n");
    let output = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("baked.rs");
    std::fs::write(output, generated).unwrap();
}
