#![cfg(any(target_os = "macos", target_env = "sim"))]
//! Mutations of a verified Metal record, each resealed so that only the rule under test
//! can refuse it. Every one is refused at registration, by name, before Metal loads a
//! library or creates a buffer, function or pipeline, and a frame naming its key afterwards
//! is refused at its first command with nothing created.

use exact_gpu_bake::bake_metal;
use exact_gpu_device::*;
use exact_gpu_manifest::{
    BakedMetalVariant, MetalMathMode, decode_metal_manifest, encode_metal_manifest,
};
use exact_gpu_metal::MetalDevice;

/// A float at location 0 serves `vs_in` and `vs_none`. `vs_far` needs another
/// location and `vs_bits` needs an integer at the same location.
const WGSL: &str = "
@group(0) @binding(0) var<uniform> u: vec4f;
@vertex fn vs_in(@location(0) x: f32) -> @builtin(position) vec4f {
    return vec4f(x, 0.0, 0.0, 1.0);
}
@vertex fn vs_none(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i), 0.0, 0.0, 1.0);
}
@vertex fn vs_far(@location(1) y: f32) -> @builtin(position) vec4f {
    return vec4f(y, 0.0, 0.0, 1.0) + u;
}
@vertex fn vs_bits(@location(0) bits: u32) -> @builtin(position) vec4f {
    return vec4f(f32(bits), 0.0, 0.0, 1.0);
}
@fragment fn fs() -> @location(0) vec4f { return vec4f(1.0); }
";

fn layout() -> VertexLayout {
    VertexLayout {
        stride: 4,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32,
            offset: 0,
            location: 0,
        }],
    }
}

fn baked() -> BakedMetalVariant {
    bake_metal(
        WGSL,
        &[layout()],
        exact_gpu_metal::target(),
        MetalMathMode::DefaultFast,
    )
    .unwrap()
}

fn reseal(v: BakedMetalVariant) -> BakedMetalVariant {
    BakedMetalVariant::new(v.vertex_layouts, v.abi, v.reflection, v.stages, v.libraries)
}

/// A library compiled from hand-written source, for the counts of functions a bake never
/// writes, for this process's target through the bake's own compiler and toolchain.
fn library(source: &str) -> Vec<u8> {
    exact_gpu_bake::compile_metal_source(
        &[source.into()],
        exact_gpu_metal::target(),
        MetalMathMode::DefaultFast,
    )
    .unwrap()
    .remove(0)
}

fn position(v: &BakedMetalVariant, name: &str) -> usize {
    v.stages.iter().position(|s| s.entry_wgsl == name).unwrap()
}

type Mutation = (&'static str, Box<dyn Fn(&mut BakedMetalVariant)>);

fn mutations() -> Vec<Mutation> {
    let two = |v: &BakedMetalVariant| {
        let name = &v.stages[position(v, "vs_none")].entry_msl;
        library(&format!(
            "#include <metal_stdlib>\nusing namespace metal;\n\
             vertex float4 {name}(uint i [[vertex_id]]) {{ return float4(float(i)); }}\n\
             vertex float4 extra_(uint i [[vertex_id]]) {{ return float4(0.0); }}\n"
        ))
    };
    let none = library(
        "#include <metal_stdlib>\nusing namespace metal;\nfloat helper(float x) { return x; }\n",
    );
    vec![
        (
            "a duplicate entry among matched entries",
            Box::new(|v| {
                let at = position(v, "vs_in");
                let entry = v.reflection.entries[at].clone();
                v.reflection.entries.insert(at + 1, entry);
                v.stages.insert(at + 1, v.stages[at].clone());
                v.libraries.insert(at + 1, v.libraries[at].clone());
            }),
        ),
        (
            "a duplicate entry among skipped entries",
            Box::new(|v| {
                let mut entry = v.reflection.entries[position(v, "vs_in")].clone();
                entry.bindings.push(ShaderBindingReflection {
                    group: 0,
                    binding: 0,
                    visibility: Stages::Vertex,
                    kind: BindingKind::Uniform,
                    min_binding_size: 16,
                });
                v.reflection.entries.push(entry);
            }),
        ),
        (
            "two stages naming one library",
            Box::new(|v| {
                let (a, b) = (position(v, "vs_in"), position(v, "vs_none"));
                v.libraries[b] = v.libraries[a].clone();
            }),
        ),
        (
            "libraries permuted",
            Box::new(|v| v.libraries.rotate_left(1)),
        ),
        (
            "a library holding another stage's function",
            Box::new(|v| {
                let (a, b) = (position(v, "vs_none"), position(v, "fs"));
                v.libraries[a] = v.libraries[b].clone();
            }),
        ),
        (
            "a library holding two functions",
            Box::new(move |v| {
                let (library, at) = (two(v), position(v, "vs_none"));
                v.libraries[at] = library;
            }),
        ),
        (
            "a library holding no function",
            Box::new(move |v| {
                let at = position(v, "vs_none");
                v.libraries[at] = none.clone();
            }),
        ),
        (
            "a served vertex entry with inputs omitted",
            Box::new(|v| {
                let at = position(v, "vs_in");
                v.stages.remove(at);
                v.libraries.remove(at);
            }),
        ),
        (
            "a served vertex entry without inputs omitted",
            Box::new(|v| {
                let at = position(v, "vs_none");
                v.stages.remove(at);
                v.libraries.remove(at);
            }),
        ),
        (
            "an empty reflection",
            Box::new(|v| {
                v.reflection.entries.clear();
                v.stages.clear();
                v.libraries.clear();
            }),
        ),
        (
            "an empty stage list",
            Box::new(|v| {
                v.stages.clear();
                v.libraries.clear();
            }),
        ),
        ("an empty library list", Box::new(|v| v.libraries.clear())),
    ]
}

fn frame(key: ShaderKey) -> Frame {
    Frame {
        commands: vec![Command::CreateBakedShaderModule(
            Handle::new(0, 1),
            key,
            Capabilities::default(),
        )],
        bytes: vec![],
    }
}

#[test]
fn seeded_hostile_records_are_refused_before_driver_work() {
    let base = baked();
    assert_eq!(
        base.stages
            .iter()
            .map(|s| s.entry_wgsl.as_str())
            .collect::<Vec<_>>(),
        ["vs_in", "vs_none", "fs"]
    );
    let mut accepted = vec![];
    for (what, mutate) in mutations() {
        let mut v = base.clone();
        mutate(&mut v);
        let v = reseal(v);
        let mut device = MetalDevice::new(Default::default()).unwrap();
        let refusal = device.register_shaders(vec![v.clone()]);
        #[cfg(debug_assertions)]
        let created = {
            let c = device.counters();
            [
                c.libraries_loaded,
                c.allocations,
                c.pipelines_created,
                c.command_buffers_created,
            ]
        };
        #[cfg(not(debug_assertions))]
        let created = [0u64; 4];
        device.submit(SubmissionId(1), &frame(v.key));
        let replies = device.poll();
        let first = matches!(replies.as_slice(),
            [Reply { body: ReplyBody::Refused(r), .. }]
                if r.command_index == 0 && r.reason.starts_with("unknown baked shader key"));
        println!("{what}: {refusal:?}, created {created:?}, frame refused at 0: {first}");
        if refusal.is_ok() || created != [0; 4] || !first {
            accepted.push(what);
        }
    }
    assert!(
        accepted.is_empty(),
        "accepted or reached driver work: {accepted:?}"
    );
    let mut device = MetalDevice::new(Default::default()).unwrap();
    device.register_shaders(vec![base.clone()]).unwrap();
    #[cfg(debug_assertions)]
    assert_eq!(device.counters().libraries_loaded, 3);
}

/// A frame that creates a buffer, then a pipeline pairing `vertex` with `fs` over `vertices`.
fn pipeline_after_buffer(key: ShaderKey, vertex: &str, vertices: Vec<VertexLayout>) -> Frame {
    let (group, layout, shader) = (Handle::new(0, 1), Handle::new(0, 1), Handle::new(0, 1));
    let bytes = format!("{vertex}fs").into_bytes();
    let length = vertex.len() as u32;
    Frame {
        commands: vec![
            Command::CreateBuffer(
                Handle::new(0, 1),
                BufferDesc {
                    size: 256,
                    usage: BufferUsage::VERTEX,
                },
            ),
            Command::CreateBakedShaderModule(shader, key, Capabilities::default()),
            Command::CreateBindGroupLayout(
                group,
                vec![BindingLayout {
                    binding: 0,
                    visibility: Stages::VertexFragment,
                    kind: BindingKind::Uniform,
                }],
            ),
            Command::CreatePipelineLayout(layout, vec![group]),
            Command::CreateRenderPipeline(
                Handle::new(0, 1),
                PipelineDesc {
                    layout,
                    shader,
                    vertex_entry: ByteRange { offset: 0, length },
                    fragment_entry: Some(ByteRange {
                        offset: length,
                        length: 2,
                    }),
                    vertices,
                    targets: vec![ColorTarget {
                        format: Format::Rgba8Unorm,
                        blend: None,
                        write_mask: 15,
                    }],
                    depth: None,
                    topology: Topology::TriangleList,
                    strip_index: None,
                    samples: SampleCount::One,
                    cull: Cull::None,
                    front: FrontFace::Ccw,
                },
            ),
        ],
        bytes,
    }
}

/// A pipeline the registered record cannot serve is refused at its own command, naming
/// what is missing, before the frame's earlier buffer is allocated; the served pipeline
/// of the same frame commits.
#[test]
fn seeded_unserved_pipelines_are_refused_in_frame_preflight() {
    let base = baked();
    let mut bits = layout();
    bits.attributes[0].format = VertexFormat::Uint32;
    let packed = bake_metal(
        WGSL,
        std::slice::from_ref(&bits),
        exact_gpu_metal::target(),
        MetalMathMode::DefaultFast,
    )
    .unwrap();
    assert_eq!(base.reflection, packed.reflection);
    let mut variants = [base.clone(), packed];
    variants.sort_by_key(|v| v.vertex_layouts_hash);
    let bundle = encode_metal_manifest(&variants).unwrap();
    let wide = VertexLayout {
        stride: 8,
        ..layout()
    };
    for (vertex, vertices, reason) in [
        (
            "vs_far",
            vec![layout()],
            "Metal variant holds no vertex entry `vs_far`",
        ),
        (
            "vs_bits",
            vec![layout()],
            "Metal variant holds no vertex entry `vs_bits`",
        ),
        (
            "vs_in",
            vec![bits.clone()],
            "Metal variant holds no vertex entry `vs_in`",
        ),
        ("vs_in", vec![wide], "missing Metal variant"),
    ] {
        let mut device = MetalDevice::new(Default::default()).unwrap();
        device
            .register_shaders(decode_metal_manifest(&bundle).unwrap())
            .unwrap();
        #[cfg(debug_assertions)]
        device.reset_counters();
        device.submit(
            SubmissionId(1),
            &pipeline_after_buffer(base.key, vertex, vertices),
        );
        let replies = device.poll();
        println!("{vertex}: {replies:?}");
        assert!(
            matches!(replies.as_slice(),
                [Reply { body: ReplyBody::Refused(r), .. }]
                    if r.command_index == 4 && r.reason.starts_with(reason)),
            "{vertex}: {replies:?}"
        );
        #[cfg(debug_assertions)]
        assert_eq!(device.counters().allocations, 0, "{vertex}");
    }
    let mut device = MetalDevice::new(Default::default()).unwrap();
    device
        .register_shaders(decode_metal_manifest(&bundle).unwrap())
        .unwrap();
    for (i, (vertex, input)) in [
        ("vs_in", layout()),
        ("vs_none", layout()),
        ("vs_bits", bits),
    ]
    .into_iter()
    .enumerate()
    {
        let id = SubmissionId(i as u64 + 1);
        let mut frame = pipeline_after_buffer(base.key, vertex, vec![input]);
        if i > 0 {
            let handle = Handle::new(i as u32, 1);
            frame.commands.drain(..4);
            frame.commands.insert(
                0,
                Command::CreateBakedShaderModule(handle, base.key, Default::default()),
            );
            let Command::CreateRenderPipeline(h, desc) = &mut frame.commands[1] else {
                unreachable!()
            };
            *h = Handle::new(i as u32, 1);
            desc.shader = handle;
        }
        device.submit(id, &frame);
        let replies = device.poll();
        assert!(
            matches!(
                replies.as_slice(),
                [
                    Reply {
                        body: ReplyBody::PipelineReady(_),
                        ..
                    },
                    Reply {
                        body: ReplyBody::Committed,
                        ..
                    }
                ]
            ),
            "{vertex}: {replies:?}"
        );
    }
}
