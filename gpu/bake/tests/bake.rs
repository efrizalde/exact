use exact_gpu_bake::*;
use exact_gpu_device::*;
use exact_gpu_manifest::*;

#[test]
fn seeded_override_constant_is_refused() {
    let e=shader_key("override radius: f32 = 2.; @vertex fn v() -> @builtin(position) vec4f { return vec4f(radius); }").unwrap_err();
    assert!(e.contains("override") && e.contains("radius"), "{e}");
}

#[test]
fn seeded_slot_overflow_is_refused() {
    let layout = VertexLayout {
        stride: 4,
        step: VertexStep::Vertex,
        attributes: vec![],
    };
    let e = bake_metal(
        "@vertex fn v()->@builtin(position) vec4f {return vec4f();}",
        &vec![layout; 31],
        MetalTarget::MacOs,
        MetalMathMode::Safe,
    )
    .unwrap_err();
    assert!(e.contains("slot"), "{e}");
}

const RESOURCES: &str = "
@group(0) @binding(9) var<storage,read> first: array<f32>;
@group(0) @binding(2) var<storage,read> second: array<f32>;
@group(1) @binding(2) var image: texture_2d_array<f32>;
@group(1) @binding(0) var filtering: sampler;
fn coordinate(i:u32)->f32 {return second[i];}
@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
    return vec4f(coordinate(i),0.,0.,1.);
}
@fragment fn fragment()->@location(0) vec4f {
    return textureSample(image,filtering,vec2f(first[0]),0);
}";

#[test]
fn reflection_tracks_reachable_globals_and_struct_inputs() {
    let (key, r) = reflect_wgsl(RESOURCES).unwrap();
    assert_eq!(
        key,
        ShaderKey(sha256(
            &[b"exact-gpu-shader-v1\0naga-30.0.2\0", RESOURCES.as_bytes()].concat()
        ))
    );
    let v = &r.entries[0];
    assert_eq!(v.bindings.len(), 1);
    assert_eq!(
        (
            v.bindings[0].binding,
            v.bindings[0].kind,
            v.bindings[0].min_binding_size
        ),
        (2, BindingKind::StorageRead, 4)
    );
    let f = &r.entries[1];
    assert_eq!(
        f.bindings
            .iter()
            .map(|b| (b.group, b.binding, b.kind))
            .collect::<Vec<_>>(),
        vec![
            (0, 9, BindingKind::StorageRead),
            (1, 0, BindingKind::Sampler),
            (1, 2, BindingKind::TextureArray)
        ]
    );
    let (_, r) = reflect_wgsl(
        "
struct Inputs { @location(7) uv: vec2f, @location(1) x: u32 }
@vertex fn vs(i: Inputs, @location(3) y: i32) -> @builtin(position) vec4f {
    return vec4f(i.uv, f32(i.x), f32(y));
}",
    )
    .unwrap();
    assert_eq!(
        r.entries[0].vertex_inputs,
        [
            VertexInput::new(1, ScalarKind::Uint),
            VertexInput::new(3, ScalarKind::Sint),
            VertexInput::new(7, ScalarKind::Float),
        ]
    );
}

#[cfg(target_os = "macos")]
#[test]
fn texture_array_sampler_and_runtime_sizes_bake() {
    let v = bake_metal(RESOURCES, &[], MetalTarget::MacOs, MetalMathMode::Safe).unwrap();
    assert_eq!(v.abi.math_mode, MetalMathMode::Safe);
    assert_eq!(v.vertex_layouts_hash, vertex_layouts_digest(&[]));
    let vs = &v.stages[0];
    let fs = &v.stages[1];
    assert_eq!(vs.pack_sizes_buffer(|_| 80), [0, 80]);
    assert_eq!(fs.pack_sizes_buffer(|_| 32), [32, 0]);
    assert_eq!(vs.sizes_buffer_slot, Some(30));
    assert_eq!(fs.sizes_buffer_slot, Some(30));
    assert_eq!(fs.bindings[1].sampler, Some(0));
    assert_eq!(fs.bindings[2].texture, Some(0));
    assert_ne!(vs.entry_msl, vs.entry_wgsl);
    load_macos_functions(&v);
}

#[cfg(target_os = "macos")]
fn load_macos_functions(v: &BakedMetalVariant) {
    // Each stage's function is in its own library, written to a file of its own.
    let swift = r#"
        import Metal
        import Foundation
        let device = MTLCreateSystemDefaultDevice()!
        for pair in ProcessInfo.processInfo.environment["EXACT_METAL_ENTRIES"]!.components(separatedBy: ",") {
            let parts = pair.components(separatedBy: "=")
            let data = FileManager.default.contents(atPath: parts[0])!
            let library = try device.makeLibrary(data: data.withUnsafeBytes { DispatchData(bytes: $0) })
            precondition(library.makeFunction(name: parts[1]) != nil, parts[1])
        }
    "#;
    let seal = v.manifest_sha256.map(|b| format!("{b:02x}")).concat();
    let dir = std::env::temp_dir().join(format!(
        "exact-bake-functions-{}-{seal}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let mut pairs = Vec::new();
    for (i, (stage, library)) in v.stages.iter().zip(&v.libraries).enumerate() {
        let path = dir.join(format!("{}-{i}.metallib", stage.entry_wgsl));
        std::fs::write(&path, library).unwrap();
        pairs.push(format!("{}={}", path.display(), stage.entry_msl));
    }
    let status = std::process::Command::new("xcrun")
        .args(["--sdk", "macosx", "swift", "-e", swift])
        .env("EXACT_METAL_ENTRIES", pairs.join(","))
        .status()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(status.success());
}

#[cfg(target_os = "macos")]
#[test]
fn acceptance_library_for_both_targets_and_exact_oracle_pixels() {
    let raw = common::scene(1);
    let vertices = raw
        .commands
        .iter()
        .find_map(|cmd| match cmd {
            Command::CreateRenderPipeline(_, d) => Some(&d.vertices),
            _ => None,
        })
        .unwrap();
    let mut oracle = pollster::block_on(exact_gpu_wgpu::WgpuDevice::new_native_comparison(
        Capabilities::default(),
    ))
    .unwrap();
    for target in [MetalTarget::MacOs, MetalTarget::IosSimulator] {
        let recording = rewrite_frames(
            std::slice::from_ref(&raw),
            target,
            MetalMathMode::DefaultFast,
        )
        .unwrap();
        assert_eq!(recording.metal_variants.len(), 1);
        assert_eq!(recording.sources.len(), 1);
        let v = &recording.metal_variants[0];
        v.verify(target, 31, 31, 16).unwrap();
        assert!(v.libraries.iter().all(|l| l.starts_with(b"MTLB")));
        assert_eq!(v.vertex_layouts_hash, vertex_layouts_digest(vertices));
        assert_eq!(v.stages[0].vertex_buffer_slots, [29, 28]);
        assert_eq!(
            v.stages[0].pack_sizes_buffer(|s| if s == 29 { 48 } else { 3200 }),
            [48, 3200]
        );
        assert_eq!(v.stages[1].sizes_buffer_slot, None);
        let frame = &recording.frames[0];
        assert!(
            frame
                .commands
                .iter()
                .any(|c| matches!(c,Command::CreateBakedShaderModule(_,k,_) if *k==v.key))
        );
        assert!(
            !frame
                .commands
                .iter()
                .any(|c| matches!(c, Command::CreateShaderModule(..)))
        );
        for marker in [
            "@vertex",
            "@fragment",
            "@group(",
            "@builtin(",
            "var<uniform>",
            "metal_stdlib",
        ] {
            assert!(
                !v.libraries
                    .concat()
                    .windows(marker.len())
                    .any(|s| s == marker.as_bytes()),
                "{marker}"
            );
            assert!(
                !frame
                    .bytes
                    .windows(marker.len())
                    .any(|s| s == marker.as_bytes())
            );
        }
        let mut table = ResourceTable::new(1, Capabilities::default());
        table.attach(SurfaceId(0));
        validate_native(frame, &table, |command, _| {
            if let Command::CreateBakedShaderModule(_, key, _) = command {
                assert_eq!(*key, v.key);
            }
            Ok(())
        })
        .unwrap();
        if target == MetalTarget::MacOs {
            load_macos_functions(v);
            oracle
                .register_shaders(
                    recording
                        .sources
                        .into_iter()
                        .map(|s| exact_gpu_wgpu::WgpuShaderSource {
                            wgsl: s.wgsl,
                            reflection: s.reflection,
                        })
                        .collect(),
                )
                .unwrap();
            common::check_pixels(&common::draw(&mut oracle, frame)).unwrap();
        }
    }
}

#[cfg(target_os = "macos")]
#[path = "../../wgpu/tests/common/mod.rs"]
mod common;

#[cfg(target_os = "macos")]
#[test]
fn seeded_corrupted_metallib_digest_is_refused() {
    let mut v = bake_metal(
        RESOURCES,
        &[],
        MetalTarget::IosSimulator,
        MetalMathMode::DefaultFast,
    )
    .unwrap();
    v.verify(MetalTarget::IosSimulator, 31, 31, 16).unwrap();
    *v.libraries[0].last_mut().unwrap() ^= 1;
    assert!(
        v.verify(MetalTarget::IosSimulator, 31, 31, 16)
            .unwrap_err()
            .contains("SHA-256")
    );
}

#[cfg(target_os = "macos")]
#[test]
fn indexed_fixture_uses_pulled_vertices() {
    let mut frame = common::scene(1);
    let offset = frame.bytes.len() as u32;
    frame
        .bytes
        .extend([0u16, 1, 2, 3, 4, 5].into_iter().flat_map(u16::to_le_bytes));
    let index = Handle::new(9, 1);
    let begin = frame
        .commands
        .iter()
        .position(|c| matches!(c, Command::BeginRenderPass(_)))
        .unwrap();
    frame.commands.splice(
        begin..begin,
        [
            Command::CreateBuffer(
                index,
                BufferDesc {
                    size: 12,
                    usage: BufferUsage::INDEX | BufferUsage::COPY_DST,
                },
            ),
            Command::WriteBuffer {
                buffer: index,
                offset: 0,
                bytes: ByteRange { offset, length: 12 },
            },
        ],
    );
    let draw = frame
        .commands
        .iter()
        .position(|c| matches!(c, Command::Draw(..)))
        .unwrap();
    frame.commands.splice(
        draw..=draw,
        [
            Command::SetIndexBuffer(index, IndexFormat::Uint16, 0, 12),
            Command::DrawIndexed(Span { start: 0, end: 6 }, 0, Span { start: 0, end: 100 }),
        ],
    );
    let recording = rewrite_frames(&[frame], MetalTarget::MacOs, MetalMathMode::Safe).unwrap();
    assert!(recording.metal_variants[0].stages[0].has_vertex_pulling);
    let mut device = pollster::block_on(exact_gpu_wgpu::WgpuDevice::new_native_comparison(
        Capabilities::default(),
    ))
    .unwrap();
    device
        .register_shaders(
            recording
                .sources
                .into_iter()
                .map(|s| exact_gpu_wgpu::WgpuShaderSource {
                    wgsl: s.wgsl,
                    reflection: s.reflection,
                })
                .collect(),
        )
        .unwrap();
    common::check_pixels(&common::draw(&mut device, &recording.frames[0])).unwrap();
}

#[test]
fn source_only_rewrite_retains_shared_arena_ranges() {
    let wgsl = b"@vertex fn vs()->@builtin(position) vec4f {return vec4f();}";
    let source = ByteRange {
        offset: 0,
        length: wgsl.len() as u32,
    };
    let mut commands = vec![Command::CreateShaderModule(
        Handle::new(0, 1),
        source,
        Capabilities::default(),
    )];
    for offset in [4, 10, 9, 8, 4] {
        commands.push(Command::WriteBuffer {
            buffer: Handle::new(0, 1),
            offset: 0,
            bytes: ByteRange { offset, length: 4 },
        });
    }
    let (frames, sources) = rewrite_frames_source_only(&[Frame {
        commands,
        bytes: wgsl.to_vec(),
    }])
    .unwrap();
    assert_eq!(sources[0].wgsl.as_bytes(), wgsl);
    let frame = &frames[0];
    assert_eq!(frame.bytes, &wgsl[4..14]);
    for (cmd, n) in frame.commands.iter().skip(1).zip([4, 10, 9, 8, 4]) {
        let Command::WriteBuffer { bytes, .. } = cmd else {
            panic!()
        };
        assert_eq!(arena(frame, *bytes).unwrap(), &wgsl[n..n + 4]);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn source_only_recording_renders_the_exact_quad_fixture() {
    let (frames, sources) = rewrite_frames_source_only(&[common::scene(1)]).unwrap();
    let mut oracle = pollster::block_on(exact_gpu_wgpu::WgpuDevice::new_native_comparison(
        Capabilities::default(),
    ))
    .unwrap();
    oracle
        .register_shaders(
            sources
                .into_iter()
                .map(|s| exact_gpu_wgpu::WgpuShaderSource {
                    wgsl: s.wgsl,
                    reflection: s.reflection,
                })
                .collect(),
        )
        .unwrap();
    common::check_pixels(&common::draw(&mut oracle, &frames[0])).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn variants_follow_pipeline_layouts_across_frames() {
    let wgsl=b"@vertex fn v(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{return vec4f(f32(i));}";
    let h = Handle::new(1, 2);
    let unused = b"@fragment fn f()->@location(0) vec4f{return vec4f(1);}";
    let modules = Frame {
        commands: vec![
            Command::CreateShaderModule(
                h,
                ByteRange {
                    offset: 0,
                    length: wgsl.len() as u32,
                },
                Capabilities::default(),
            ),
            Command::CreateShaderModule(
                Handle::new(2, 2),
                ByteRange {
                    offset: wgsl.len() as u32,
                    length: unused.len() as u32,
                },
                Capabilities::default(),
            ),
        ],
        bytes: [wgsl.as_slice(), unused].concat(),
    };
    let fixture = common::scene(2);
    let mut pipeline = fixture
        .commands
        .into_iter()
        .find_map(|c| match c {
            Command::CreateRenderPipeline(_, d) => Some(d),
            _ => None,
        })
        .unwrap();
    pipeline.shader = h;
    pipeline.fragment_entry = None;
    pipeline.vertex_entry = ByteRange {
        offset: 0,
        length: 1,
    };
    let mut commands = Vec::new();
    for (i, stride) in [8, 16, 8].into_iter().enumerate() {
        pipeline.vertices = vec![VertexLayout {
            stride,
            step: VertexStep::Vertex,
            attributes: vec![],
        }];
        commands.push(Command::CreateRenderPipeline(
            Handle::new(i as u32, 2),
            pipeline.clone(),
        ));
    }
    let r = rewrite_frames(
        &[
            modules,
            Frame {
                commands,
                bytes: vec![b'v'],
            },
        ],
        MetalTarget::MacOs,
        MetalMathMode::DefaultFast,
    )
    .unwrap();
    assert_eq!(r.sources.len(), 2);
    assert_eq!(r.metal_variants.len(), 3);
    let key = shader_key(std::str::from_utf8(wgsl).unwrap()).unwrap();
    let variants = r
        .metal_variants
        .iter()
        .filter(|v| v.key == key)
        .collect::<Vec<_>>();
    assert_eq!(variants.len(), 2);
    assert_ne!(
        variants[0].vertex_layouts_hash,
        variants[1].vertex_layouts_hash
    );
    assert_eq!(
        r.metal_variants
            .iter()
            .find(|v| v.key != key)
            .unwrap()
            .vertex_layouts_hash,
        vertex_layouts_digest(&[])
    );
}

/// Two vertex entries pulling from one layout, a third reading a location it lacks.
const ENTRIES: &str = "
struct Out { @builtin(position) p: vec4f, @location(0) c: vec4f }
@vertex fn near(@location(0) at: vec2f) -> Out { return Out(vec4f(at, 0., 1.), vec4f(1.)); }
@vertex fn far(@location(0) at: vec2f) -> Out { return Out(vec4f(at, 1., 1.), vec4f(0.)); }
@vertex fn lit(@location(0) at: vec2f, @location(1) normal: vec3f) -> Out {
    return Out(vec4f(at, 0., 1.), vec4f(normal, 1.));
}
@fragment fn paint(i: Out) -> @location(0) vec4f { return i.c; }";

fn at() -> VertexLayout {
    VertexLayout {
        stride: 8,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32x2,
            offset: 0,
            location: 0,
        }],
    }
}

fn normals() -> VertexLayout {
    VertexLayout {
        stride: 12,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32x3,
            offset: 0,
            location: 1,
        }],
    }
}

fn held(wgsl: &str, layouts: &[VertexLayout]) -> Result<Vec<String>, String> {
    translate_metal(wgsl, layouts).map(|t| t.stages.into_iter().map(|s| s.entry_wgsl).collect())
}

#[test]
fn another_vertex_entry_cannot_veto_a_compatible_layout() {
    let packed = "
@vertex fn packed(@location(0) bits:u32, @location(1) x:f32) -> @builtin(position) vec4f {
    return vec4f(f32(bits) + x);
}";
    let plain =
        "@vertex fn plain(@location(0) pos:vec4f) -> @builtin(position) vec4f { return pos; }";
    let wgsl = &format!("{plain}{packed}");
    let mut layout = at();
    layout.stride = 16;
    layout.attributes[0].format = VertexFormat::Float32x4;
    assert_eq!(
        held(wgsl, std::slice::from_ref(&layout)).unwrap(),
        ["plain"]
    );
    let refusal = held(wgsl, &[layout.clone(), at()]).unwrap_err();
    assert!(refusal.contains("duplicate vertex location 0"), "{refusal}");
    let refusal = held(packed, std::slice::from_ref(&layout)).unwrap_err();
    assert!(refusal.contains("disagrees with entry packed"), "{refusal}");
    let mut second_only = normals();
    second_only.attributes[0].format = VertexFormat::Uint32;
    assert!(
        held(packed, &[second_only])
            .unwrap_err()
            .contains("disagrees")
    );
    layout.attributes[0].format = VertexFormat::Uint32;
    layout.attributes.push(VertexAttribute {
        format: VertexFormat::Float32,
        offset: 4,
        location: 1,
    });
    assert_eq!(
        held(wgsl, std::slice::from_ref(&layout)).unwrap(),
        ["packed"]
    );
    layout.attributes[1].format = VertexFormat::Uint32;
    let refusal = held(wgsl, &[layout]).unwrap_err();
    assert!(refusal.contains("disagrees"), "{refusal}");
}

const MIXED_KINDS: &str = "
@vertex fn real(@location(0) x: f32) -> @builtin(position) vec4f { return vec4f(x); }
@vertex fn whole(@location(0) x: u32) -> @builtin(position) vec4f { return vec4f(f32(x)); }
@fragment fn f() -> @location(0) vec4f { return vec4f(1.); }";

fn single_input(format: VertexFormat) -> [VertexLayout; 1] {
    [VertexLayout {
        stride: 4,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format,
            offset: 0,
            location: 0,
        }],
    }]
}

#[test]
fn translation_holds_the_entries_the_layouts_serve() {
    assert_eq!(held(ENTRIES, &[at()]).unwrap(), ["near", "far", "paint"]);
    assert_eq!(
        held(ENTRIES, &[at(), normals()]).unwrap(),
        ["near", "far", "lit", "paint"]
    );
    assert_eq!(held(ENTRIES, &[]).unwrap(), ["paint"]);
    for (format, name) in [
        (VertexFormat::Float32, "real"),
        (VertexFormat::Unorm8x4, "real"),
        (VertexFormat::Uint32, "whole"),
    ] {
        assert_eq!(
            held(MIXED_KINDS, &single_input(format)).unwrap(),
            [name, "f"]
        );
    }
}

#[cfg(feature = "vulkan")]
#[test]
#[ignore = "requires the pinned SPIR-V validator"]
fn vulkan_preflight_checks_the_named_entry_even_for_an_admitted_layout() {
    let validator = SpirvValidator::open(
        std::env::var_os("EXACT_SPIRV_VAL").unwrap_or_else(|| "spirv-val".into()),
    )
    .unwrap();
    let floats = single_input(VertexFormat::Float32);
    let ints = single_input(VertexFormat::Uint32);
    let shader = bake_vulkan(MIXED_KINDS, &[&floats, &ints], &validator).unwrap();
    assert_eq!(shader.vertex_layouts.len(), 2);
    shader.render_entry(Stages::Fragment, b"f", &[]).unwrap();
    assert!(shader.render_entry(Stages::Vertex, b"f", &floats).is_err());
    for (layouts, valid, invalid) in [(&floats, "real", "whole"), (&ints, "whole", "real")] {
        shader
            .render_entry(Stages::Vertex, valid.as_bytes(), layouts)
            .unwrap();
        let err = shader
            .render_entry(Stages::Vertex, invalid.as_bytes(), layouts)
            .unwrap_err();
        assert!(
            err.contains(&format!(
                "Vulkan vertex entry `{invalid}` has incompatible attributes"
            )),
            "{err}"
        );
    }
    let err = shader
        .render_entry(
            Stages::Vertex,
            b"real",
            &single_input(VertexFormat::Unorm8x4),
        )
        .unwrap_err();
    assert!(err.contains("missing Vulkan vertex layout"), "{err}");
}

#[cfg(target_os = "macos")]
#[test]
fn every_entry_a_layout_serves_compiles_alone() {
    let v = bake_metal(
        ENTRIES,
        &[at()],
        MetalTarget::MacOs,
        MetalMathMode::DefaultFast,
    )
    .unwrap();
    let held = v
        .stages
        .iter()
        .map(|s| s.entry_wgsl.as_str())
        .collect::<Vec<_>>();
    assert_eq!(held, ["near", "far", "paint"]);
    assert_eq!(v.libraries.len(), 3);
    load_macos_functions(&v);
    let v = bake_metal(
        ENTRIES,
        &[at(), normals()],
        MetalTarget::MacOs,
        MetalMathMode::DefaultFast,
    )
    .unwrap();
    assert_eq!(v.stages.len(), 4);
    load_macos_functions(&v);
}

/// A recording that creates and destroys a module no pipeline names registers its key
/// even when its vertex entry reads an attribute; a recorded pipeline whose layouts do not
/// serve its vertex entry is refused at the bake, by name.
#[cfg(target_os = "macos")]
#[test]
fn rewrite_registers_unused_modules_and_refuses_unserved_pipelines() {
    let wgsl = b"@fragment fn f() -> @location(0) vec4f { return vec4f(1.); }
@vertex fn a(@location(0) x: f32) -> @builtin(position) vec4f { return vec4f(x); }
@vertex fn u(@location(0) i: u32) -> @builtin(position) vec4f { return vec4f(f32(i)); }
@vertex fn v(@location(3) p: vec4f) -> @builtin(position) vec4f { return p; }";
    let h = Handle::new(0, 1);
    let module = Command::CreateShaderModule(
        h,
        ByteRange {
            offset: 0,
            length: wgsl.len() as u32,
        },
        Capabilities::default(),
    );
    let unused = Frame {
        commands: vec![
            module.clone(),
            Command::Destroy(Kind::ShaderModule, Handle::new(0, 1)),
        ],
        bytes: wgsl.to_vec(),
    };
    let r = rewrite_frames(&[unused], MetalTarget::MacOs, MetalMathMode::DefaultFast).unwrap();
    let [variant] = r.metal_variants.as_slice() else {
        panic!("one variant")
    };
    assert_eq!(variant.vertex_layouts_hash, vertex_layouts_digest(&[]));
    assert_eq!(variant.stages.len(), 1);
    assert_eq!(variant.stages[0].entry_wgsl, "f");

    let fixture = common::scene(2);
    let mut pipeline = fixture
        .commands
        .into_iter()
        .find_map(|c| match c {
            Command::CreateRenderPipeline(_, d) => Some(d),
            _ => None,
        })
        .unwrap();
    pipeline.shader = h;
    pipeline.fragment_entry = None;
    pipeline.vertex_entry = ByteRange {
        offset: wgsl.len() as u32,
        length: 1,
    };
    pipeline.vertices = vec![at()];
    let mut unserved = Frame {
        commands: vec![
            module,
            Command::CreateRenderPipeline(Handle::new(0, 1), pipeline),
        ],
        bytes: wgsl.to_vec(),
    };
    for entry in ['v', 'u', 'a'] {
        if entry == 'a' {
            // Only v reads location 3. The refusal must still name the requested a.
            let Command::CreateRenderPipeline(_, desc) = &mut unserved.commands[1] else {
                unreachable!()
            };
            desc.vertices[0].attributes[0].location = 3;
            desc.vertices[0].attributes[0].format = VertexFormat::Uint32;
        }
        unserved.bytes.push(entry as u8);
        let refusal = rewrite_frames(
            std::slice::from_ref(&unserved),
            MetalTarget::MacOs,
            MetalMathMode::DefaultFast,
        )
        .err()
        .unwrap();
        assert!(
            refusal.starts_with(&format!("a recorded pipeline names Vertex entry `{entry}`")),
            "{refusal}"
        );
        unserved.bytes.pop();
    }
}
