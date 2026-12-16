#![cfg(any(target_os = "macos", target_env = "sim"))]

use exact_gpu_bake::bake_metal;
use exact_gpu_device::*;
use exact_gpu_manifest::{BakedMetalVariant, MetalMathMode};
use exact_gpu_metal::MetalDevice;

const WGSL: &str = "
@vertex fn vs(@location(0) x: f32) -> @builtin(position) vec4f {
    return vec4f(x, 0.0, 0.0, 1.0);
}
@fragment fn fs() -> @location(0) vec4f { return vec4f(1.0); }
";

fn layout(stride: u64) -> VertexLayout {
    VertexLayout {
        stride,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32,
            offset: 0,
            location: 0,
        }],
    }
}

fn bake(source: &str, stride: u64) -> BakedMetalVariant {
    bake_metal(
        source,
        &[layout(stride)],
        exact_gpu_metal::target(),
        MetalMathMode::DefaultFast,
    )
    .unwrap()
}

fn pipeline_frame(key: ShaderKey, pipeline: bool) -> Frame {
    let shader = Handle::new(0, 1);
    let layout_handle = Handle::new(0, 1);
    let mut frame = Frame {
        commands: vec![Command::CreateBakedShaderModule(
            shader,
            key,
            Capabilities::default(),
        )],
        bytes: b"vsfs".to_vec(),
    };
    if pipeline {
        frame.commands.extend([
            Command::CreatePipelineLayout(layout_handle, vec![]),
            Command::CreateRenderPipeline(
                Handle::new(0, 1),
                PipelineDesc {
                    layout: layout_handle,
                    shader,
                    vertex_entry: ByteRange {
                        offset: 0,
                        length: 2,
                    },
                    fragment_entry: Some(ByteRange {
                        offset: 2,
                        length: 2,
                    }),
                    vertices: vec![layout(4)],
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
        ]);
    }
    frame
}

fn submit(device: &mut MetalDevice, key: ShaderKey, pipeline: bool) -> Vec<ReplyBody> {
    device.submit(SubmissionId(1), &pipeline_frame(key, pipeline));
    device.poll().into_iter().map(|r| r.body).collect()
}

#[test]
fn archive_does_not_publish_a_pipeline_from_an_aborted_batch() {
    let accepted = bake(WGSL, 4);
    let earlier = bake(&WGSL.replace("vec4f(1.0)", "vec4f(0.5)"), 4);
    let later = bake(&WGSL.replace("vec4f(1.0)", "vec4f(0.25)"), 4);
    // `later`'s record with a fragment library that reads a location its vertex entry does
    // not write: the record verifies, each library is valid alone, and Metal refuses the
    // pipeline that pairs them.
    let reading = bake(
        &WGSL.replace(
            "@fragment fn fs() -> @location(0) vec4f { return vec4f(1.0); }",
            "@fragment fn fs(@location(3) c: vec4f) -> @location(0) vec4f { return c; }",
        ),
        4,
    );
    let fragment = later
        .stages
        .iter()
        .position(|s| s.stage == Stages::Fragment)
        .unwrap();
    let (mut stages, mut libraries) = (later.stages.clone(), later.libraries.clone());
    stages[fragment] = reading.stages[fragment].clone();
    libraries[fragment] = reading.libraries[fragment].clone();
    let broken = BakedMetalVariant::new(
        later.vertex_layouts.clone(),
        later.abi.clone(),
        later.reflection.clone(),
        stages,
        libraries,
    );
    broken
        .verify(exact_gpu_metal::target(), 31, 31, 16)
        .unwrap();
    let mut device = MetalDevice::new(Default::default()).unwrap();
    device.install_binary_archive(None).unwrap();
    device
        .register_shaders(vec![accepted.clone(), earlier.clone(), broken.clone()])
        .unwrap();
    assert_eq!(
        submit(&mut device, accepted.key, true),
        [
            ReplyBody::PipelineReady(Handle::new(0, 1)),
            ReplyBody::Committed
        ]
    );

    #[cfg(debug_assertions)]
    assert_eq!(device.counters().pipelines_created, 1);
    let template = pipeline_frame(earlier.key, true);
    let Command::CreateRenderPipeline(_, mut desc) = template.commands[2].clone() else {
        unreachable!();
    };
    let mut frame = Frame {
        bytes: template.bytes,
        commands: vec![],
    };
    for (i, key) in [(1, earlier.key), (2, later.key)] {
        desc.shader = Handle::new(i, 1);
        frame.commands.extend([
            Command::CreateBakedShaderModule(desc.shader, key, Capabilities::default()),
            Command::CreateRenderPipeline(Handle::new(i, 1), desc.clone()),
        ]);
    }
    let id = SubmissionId(2);
    device.submit(id, &frame);
    let replies = device.poll();
    assert!(
        matches!(replies.as_slice(), [Reply { submission, body: ReplyBody::Refused(r), .. }]
            if *submission == id && r.command_index == 3 && r.reason.contains("user(loc3)")),
        "{replies:?}"
    );

    let path = std::env::temp_dir().join(format!("exact-aborted-archive-{}", std::process::id()));
    device.save_binary_archive(&path).unwrap();
    let mut reader = MetalDevice::new(Default::default()).unwrap();
    reader
        .register_shaders(vec![accepted.clone(), earlier.clone(), broken])
        .unwrap();
    assert!(reader.install_binary_archive(Some(&path)).unwrap());
    let reply = submit(&mut reader, earlier.key, true);
    assert!(
        matches!(reply.as_slice(), [ReplyBody::Refused(r)] if r.command_index == 2),
        "aborted pipeline unexpectedly hit the archive: {reply:?}"
    );
    assert_eq!(
        submit(&mut reader, accepted.key, true),
        [
            ReplyBody::PipelineReady(Handle::new(0, 1)),
            ReplyBody::Committed
        ]
    );
    device.register_shaders(vec![later.clone()]).unwrap();
    device.submit(SubmissionId(3), &frame);
    assert_eq!(
        device
            .poll()
            .into_iter()
            .map(|r| r.body)
            .collect::<Vec<_>>(),
        [
            ReplyBody::PipelineReady(Handle::new(1, 1)),
            ReplyBody::PipelineReady(Handle::new(2, 1)),
            ReplyBody::Committed,
        ]
    );

    device.save_binary_archive(&path).unwrap();
    let mut updated = MetalDevice::new(Default::default()).unwrap();
    updated
        .register_shaders(vec![accepted, earlier.clone(), later])
        .unwrap();
    assert!(
        updated.install_binary_archive(Some(&path)).unwrap(),
        "updated archive must load rather than compile cold"
    );
    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        submit(&mut updated, earlier.key, true),
        [
            ReplyBody::PipelineReady(Handle::new(0, 1)),
            ReplyBody::Committed
        ],
    );
}

#[test]
fn seeded_conflicting_reflections_refuse_the_whole_registration_batch() {
    let old = bake(WGSL, 4);
    let other_layout = bake(WGSL, 8);
    assert_eq!(old.reflection, other_layout.reflection);
    assert_ne!(old.vertex_layouts_hash, other_layout.vertex_layouts_hash);

    let mut conflicting = other_layout.clone();
    conflicting
        .reflection
        .entries
        .iter_mut()
        .find(|e| e.stage == Stages::Vertex)
        .unwrap()
        .vertex_inputs
        .push(VertexInput::new(0, ScalarKind::Float));
    let conflicting = BakedMetalVariant::new(
        conflicting.vertex_layouts,
        conflicting.abi,
        conflicting.reflection,
        conflicting.stages,
        conflicting.libraries,
    );
    conflicting
        .verify(exact_gpu_metal::target(), 31, 31, 16)
        .unwrap();

    let unrelated = bake(&WGSL.replace("vec4f(1.0)", "vec4f(0.5)"), 4);
    assert_ne!(old.key, unrelated.key);
    let unrelated_key = unrelated.key;
    let mut device = MetalDevice::new(Capabilities::default()).unwrap();
    let check_conflict = |device: &mut MetalDevice, variants| {
        let error = device.register_shaders(variants).unwrap_err();
        assert!(
            error.contains("conflicting Metal shader reflection"),
            "{error}"
        );
        assert!(matches!(&submit(device, unrelated_key, false)[..],
            [ReplyBody::Refused(r)] if r.reason.contains("unknown baked shader key")));
    };

    check_conflict(
        &mut device,
        vec![unrelated.clone(), old.clone(), conflicting.clone()],
    );
    assert!(matches!(&submit(&mut device, old.key, false)[..],
        [ReplyBody::Refused(r)] if r.reason.contains("unknown baked shader key")));
    device
        .register_shaders(vec![old.clone(), other_layout])
        .unwrap();
    check_conflict(&mut device, vec![unrelated, conflicting]);
    assert!(submit(&mut device, old.key, true).contains(&ReplyBody::Committed));
}

#[test]
fn seeded_baked_layout_mismatch_is_refused_then_repair_commits() {
    let original = exact_gpu_web_fixture::scene(1);
    let recording = exact_gpu_bake::rewrite_frames(
        &[original],
        exact_gpu_metal::target(),
        MetalMathMode::DefaultFast,
    )
    .unwrap();
    let [mut frame] = recording.frames.try_into().unwrap();
    frame
        .commands
        .retain(|c| !matches!(c, Command::Present { .. } | Command::ReadTexture { .. }));
    let mut wrong = frame.clone();
    let mut changed = [0, 0];
    for command in &mut wrong.commands {
        match command {
            Command::CreateBindGroupLayout(_, entries) => {
                for binding in entries {
                    if binding.binding == 0 {
                        binding.binding = 1;
                        changed[0] += 1;
                    }
                }
            }
            Command::CreateBindGroup(_, _, entries) => {
                for binding in entries {
                    if binding.binding == 0 {
                        binding.binding = 1;
                        changed[1] += 1;
                    }
                }
            }
            _ => {}
        }
    }
    assert_eq!(changed, [1, 1]);
    let mut device = MetalDevice::new(Capabilities::default()).unwrap();
    device.register_shaders(recording.metal_variants).unwrap();
    device.submit(SubmissionId(1), &wrong);
    let replies = device.poll();
    assert!(
        matches!(&replies[..], [Reply {body: ReplyBody::Refused(r), ..}]
        if r.reason.starts_with("baked shader binding")),
        "{replies:?}"
    );
    device.submit(SubmissionId(2), &frame);
    let replies = device.poll();
    assert!(
        replies
            .iter()
            .any(|r| r.submission == SubmissionId(2) && r.body == ReplyBody::Committed),
        "{replies:?}"
    );
}

#[test]
fn source_shader_refusal_keeps_priority_over_other_native_errors() {
    let mut device = MetalDevice::new(Default::default()).unwrap();
    let mut frame = Frame {
        bytes: WGSL.as_bytes().to_vec(),
        commands: vec![
            Command::CreateRenderPipeline(
                Handle::new(0, 1),
                PipelineDesc {
                    layout: Handle::new(0, 1),
                    shader: Handle::new(0, 1),
                    vertex_entry: ByteRange {
                        offset: 0,
                        length: 0,
                    },
                    fragment_entry: None,
                    vertices: vec![],
                    targets: vec![
                        ColorTarget {
                            format: Format::Rgba8Unorm,
                            blend: None,
                            write_mask: 15,
                        };
                        9
                    ],
                    depth: None,
                    topology: Topology::TriangleList,
                    strip_index: None,
                    samples: SampleCount::One,
                    cull: Cull::None,
                    front: FrontFace::Ccw,
                },
            ),
            Command::CreateShaderModule(
                Handle::new(0, 1),
                ByteRange {
                    offset: 0,
                    length: WGSL.len() as u32,
                },
                Capabilities::default(),
            ),
        ],
    };
    for (command_index, reason) in [
        (1, "WGSL shader refused"),
        (0, "Metal pipeline target limit exceeded"),
    ] {
        device.submit(SubmissionId(1), &frame);
        assert!(
            matches!(device.poll().as_slice(), [Reply { body: ReplyBody::Refused(r), .. }]
                if r.command_index == command_index && r.reason.starts_with(reason))
        );
        frame.commands.pop();
    }
}

#[test]
fn refused_native_library_installs_none_of_its_batch() {
    let good = bake(WGSL, 4);
    let second = bake(&WGSL.replace("vec4f(1.0)", "vec4f(0.5)"), 4);
    // Each library still lists its function, but its code is cut short.
    let invalid = BakedMetalVariant::new(
        second.vertex_layouts.clone(),
        second.abi.clone(),
        second.reflection.clone(),
        second.stages.clone(),
        second
            .libraries
            .iter()
            .map(|l| l[..l.len() / 2].to_vec())
            .collect(),
    );
    invalid
        .verify(exact_gpu_metal::target(), 31, 31, 16)
        .unwrap();
    let mut d = MetalDevice::new(Default::default()).unwrap();
    assert!(
        !d.register_shaders(vec![good.clone(), invalid])
            .unwrap_err()
            .is_empty()
    );
    assert!(matches!(
        submit(&mut d, good.key, true).as_slice(),
        [ReplyBody::Refused(_)]
    ));
    d.register_shaders(vec![good.clone(), second]).unwrap();
    assert_eq!(
        submit(&mut d, good.key, true),
        [
            ReplyBody::PipelineReady(Handle::new(0, 1)),
            ReplyBody::Committed,
        ]
    );
}
