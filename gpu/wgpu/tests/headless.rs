#![cfg(not(target_arch = "wasm32"))]
mod common;
use common::*;
use exact_gpu_device::*;
use exact_gpu_wgpu::WgpuDevice;

fn open() -> WgpuDevice {
    let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default()))
        .unwrap_or_else(|e| panic!("NOT RUN: headless GPU acceptance has no usable adapter: {e}"));
    device
        .attach(
            SurfaceId(0),
            Handle::new(0, 1),
            Size {
                width: 256,
                height: 256,
            },
        )
        .unwrap();
    device
}
#[test]
fn headless_record_replay_loss_and_upload_work() {
    let mut device = open();
    eprintln!("ADAPTER: {:?}", device.adapter());
    let frame = scene(device.generation());
    let mut recorder = Recorder::new(device.generation(), device.capabilities());
    recorder.attach(SurfaceId(0));
    recorder.submit(SubmissionId(1), &frame);
    assert!(
        recorder
            .poll()
            .iter()
            .all(|r| !matches!(&r.body, ReplyBody::Refused(_)))
    );
    let wire = encode(&recorder.frames()[0]);
    eprintln!("ENCODED FRAME BYTES: {}", wire.len());
    let replay = decode(&wire).unwrap();
    assert_eq!(frame.commands, replay.commands);
    let pixels = draw(&mut device, &frame);
    check_pixels(&pixels).unwrap();
    let mut fresh = open();
    assert_eq!(device.adapter(), fresh.adapter());
    let replay_pixels = draw(&mut fresh, &replay);
    assert_eq!(pixels, replay_pixels);
    device.simulate_loss();
    assert!(
        device
            .poll()
            .iter()
            .any(|r| matches!(&r.body, ReplyBody::DeviceLost { generation: 1 }))
    );
    device.recover().unwrap();
    device.submit(SubmissionId(1), &frame);
    let rejected = device.poll();
    assert!(rejected.iter().any(
        |r| matches!(&r.body, ReplyBody::Refused(r) if r.reason.contains("stale generation"))
    ));
    let rebuilt = scene(device.generation());
    assert_eq!(draw(&mut device, &rebuilt), pixels);
    #[cfg(debug_assertions)]
    upload_work(&mut device);
}

/// Writing k bytes writes exactly k bytes; the count is development-only.
#[cfg(debug_assertions)]
fn upload_work(device: &mut WgpuDevice) {
    let h = Handle::new(99, device.generation());
    device.submit(
        SubmissionId(1),
        &Frame {
            commands: vec![Command::CreateBuffer(
                h,
                BufferDesc {
                    size: 1 << 20,
                    usage: BufferUsage::COPY_DST,
                },
            )],
            bytes: vec![],
        },
    );
    for k in [64, 65_536] {
        let before = device.uploaded_bytes();
        let now = std::time::Instant::now();
        device.submit(
            SubmissionId(1),
            &Frame {
                commands: vec![Command::WriteBuffer {
                    buffer: h,
                    offset: 0,
                    bytes: ByteRange {
                        offset: 0,
                        length: k,
                    },
                }],
                bytes: vec![0; k as usize],
            },
        );
        let written = device.uploaded_bytes() - before;
        assert!(work_bound(k as u64, written));
        eprintln!(
            "UPLOAD: changed={k} written={written} elapsed={:?}",
            now.elapsed()
        );
    }
}
#[test]
fn seeded_depth_orders_the_far_layer_first() {
    let mut device = open();
    let mut frame = scene(device.generation());
    for c in &mut frame.commands {
        if let Command::CreateRenderPipeline(_, desc) = c {
            desc.depth.as_mut().unwrap().compare = Compare::Always;
        }
    }
    assert!(check_pixels(&draw(&mut device, &frame)).is_err());
}
#[test]
fn seeded_recording_changes_the_clear_colour() {
    let mut device = open();
    let frame = scene(device.generation());
    let expected = draw(&mut device, &frame);
    let mut replay = decode(&encode(&frame)).unwrap();
    for c in &mut replay.commands {
        if let Command::BeginRenderPass(pass) = c {
            pass.colors[0].load = ColorLoad::Clear([
                Scalar::new(0.0),
                Scalar::new(0.0),
                Scalar::new(1.0),
                Scalar::new(1.0),
            ]);
        }
    }
    assert_ne!(draw(&mut open(), &replay), expected);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_upload_repeats_the_same_requested_range() {
    let mut device = open();
    let h = Handle::new(0, device.generation());
    device.submit(
        SubmissionId(1),
        &Frame {
            commands: vec![Command::CreateBuffer(
                h,
                BufferDesc {
                    size: 1 << 20,
                    usage: BufferUsage::COPY_DST,
                },
            )],
            bytes: vec![],
        },
    );
    device.seed_excess_upload(true);
    for k in [64, 65_536] {
        let before = device.uploaded_bytes();
        let frame = Frame {
            commands: vec![Command::WriteBuffer {
                buffer: h,
                offset: 0,
                bytes: ByteRange {
                    offset: 0,
                    length: k,
                },
            }],
            bytes: vec![0; k as usize],
        };
        device.submit(SubmissionId(1), &frame);
        let written = device.uploaded_bytes() - before;
        assert_eq!(written, u64::from(k) * 2);
        assert!(!work_bound(u64::from(k), written));
        eprintln!("REFUSED UPLOAD SEED: changed={k} written={written}");
    }
}

#[cfg(debug_assertions)]
fn work_bound(changed: u64, written: u64) -> bool {
    changed == written
}
#[test]
fn clear_readback_thin_slice() {
    let mut device = open();
    let h = Handle::new(0, device.generation());
    let view = Handle::new(0, device.generation());
    let frame = Frame {
        commands: vec![
            Command::CreateTexture(
                h,
                TextureDesc {
                    size: Size {
                        width: 256,
                        height: 256,
                    },
                    format: Format::Rgba8Unorm,
                    usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::CreateTextureView(view, h),
            Command::BeginRenderPass(PassDesc {
                colors: vec![ColorAttachment {
                    resolve: None,
                    view,
                    load: ColorLoad::Clear([
                        Scalar::new(1.),
                        Scalar::new(0.),
                        Scalar::new(0.),
                        Scalar::new(1.),
                    ]),
                    store: Store::Store,
                }],
                depth: None,
                reads: vec![],
                pass: 0,
            }),
            Command::EndRenderPass,
            Command::ReadTexture {
                texture: h,
                into: 0,
            },
        ],
        bytes: vec![],
    };
    assert!(
        draw(&mut device, &frame)
            .chunks_exact(4)
            .all(|p| p == [255, 0, 0, 255])
    );
}

#[test]
fn indexed_and_indirect_commands_draw_the_same_numbers() {
    for mode in 0..3 {
        let mut device =
            pollster::block_on(WgpuDevice::new(Capabilities::INDIRECT_FIRST_INSTANCE)).unwrap();
        let mut frame = scene(device.generation());
        let index = Handle::new(8, device.generation());
        let indirect = Handle::new(9, device.generation());
        let offset = frame.bytes.len() as u32;
        frame
            .bytes
            .extend([0u16, 1, 2, 3, 4, 5].into_iter().flat_map(u16::to_le_bytes));
        let args = if mode == 1 {
            vec![6u32, 100, 0, 0]
        } else {
            vec![6u32, 100, 0, 0, 0]
        };
        let arg_offset = frame.bytes.len() as u32;
        frame
            .bytes
            .extend(args.into_iter().flat_map(u32::to_le_bytes));
        let position = frame
            .commands
            .iter()
            .position(|c| matches!(c, Command::BeginRenderPass(_)))
            .unwrap();
        frame.commands.splice(
            position..position,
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
                Command::CreateBuffer(
                    indirect,
                    BufferDesc {
                        size: 20,
                        usage: BufferUsage::INDIRECT | BufferUsage::COPY_DST,
                    },
                ),
                Command::WriteBuffer {
                    buffer: indirect,
                    offset: 0,
                    bytes: ByteRange {
                        offset: arg_offset,
                        length: if mode == 1 { 16 } else { 20 },
                    },
                },
            ],
        );
        let position = frame
            .commands
            .iter()
            .position(|c| matches!(c, Command::Draw(..)))
            .unwrap();
        frame.commands.splice(
            position..position + 1,
            [
                Command::SetViewport(Viewport {
                    x: Scalar::new(0.),
                    y: Scalar::new(0.),
                    width: Scalar::new(256.),
                    height: Scalar::new(256.),
                    min_depth: Scalar::new(0.),
                    max_depth: Scalar::new(1.),
                }),
                Command::SetScissor(Rect {
                    x: 0,
                    y: 0,
                    width: 256,
                    height: 256,
                }),
                Command::SetIndexBuffer(index, IndexFormat::Uint16, 0, 12),
                match mode {
                    0 => Command::DrawIndexed(
                        Span { start: 0, end: 6 },
                        0,
                        Span { start: 0, end: 100 },
                    ),
                    1 => Command::DrawIndirect(indirect, 0),
                    _ => Command::DrawIndexedIndirect(indirect, 0),
                },
            ],
        );
        check_pixels(&draw(&mut device, &frame)).unwrap();
    }
}
#[test]
fn seeded_ungranted_indirect_is_refused_before_upload() {
    let mut device = open();
    let mut frame = scene(device.generation());
    let h = Handle::new(9, device.generation());
    frame.commands.insert(
        0,
        Command::CreateBuffer(
            h,
            BufferDesc {
                size: 16,
                usage: BufferUsage::INDIRECT,
            },
        ),
    );
    for c in &mut frame.commands {
        if matches!(c, Command::Draw(..)) {
            *c = Command::DrawIndirect(h, 0);
        }
    }
    device.submit(SubmissionId(1), &frame);
    #[cfg(debug_assertions)]
    assert_eq!(device.uploaded_bytes(), 0);
    assert!(device.poll().iter().any(
        |r| matches!(&r.body,ReplyBody::Refused(r) if r.reason.contains("ungranted IndirectFirstInstance"))
    ));
}
#[test]
fn seeded_invalid_wgsl_reports_backend_validation() {
    let mut device = open();
    device.submit(
        SubmissionId(1),
        &Frame {
            commands: vec![Command::CreateShaderModule(
                Handle::new(0, 1),
                ByteRange {
                    offset: 0,
                    length: 4,
                },
                Capabilities::default(),
            )],
            bytes: b"oops".to_vec(),
        },
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if device.poll().iter().any(|r|matches!(&r.body,ReplyBody::Refused(r) if r.command_index==0 && r.reason.contains("wgpu validation"))) {break;}
        assert!(std::time::Instant::now() < deadline);
    }
}
#[test]
fn seeded_pipeline_entry_refusal_leaves_replay_handles_available() {
    let mut device = open();
    let good = scene(device.generation());
    let mut bad = good.clone();
    for c in &mut bad.commands {
        if let Command::CreateRenderPipeline(_, d) = c {
            d.vertex_entry = d.fragment_entry.unwrap();
        }
    }
    device.submit(SubmissionId(90), &bad);
    let replies = device.poll();
    assert!(
        replies.iter().any(
            |r| matches!(&r.body,ReplyBody::Refused(e) if e.reason.contains("wgpu validation"))
        )
    );
    assert!(
        !replies
            .iter()
            .any(|r| matches!(r.body, ReplyBody::PipelineReady(_) | ReplyBody::Committed))
    );
    #[cfg(debug_assertions)]
    assert_eq!(device.uploaded_bytes(), 0);
    check_pixels(&draw(&mut device, &good)).unwrap();
}

#[test]
fn baked_shader_matches_the_wgsl_quad_fixture() {
    let mut device = open();
    let mut frame = scene(device.generation());
    let (handle, source, requires) = frame
        .commands
        .iter()
        .find_map(|c| {
            if let Command::CreateShaderModule(handle, range, requires) = c {
                Some((*handle, *range, *requires))
            } else {
                None
            }
        })
        .unwrap();
    let wgsl = std::str::from_utf8(arena(&frame, source).unwrap())
        .unwrap()
        .to_owned();
    let expected = draw(&mut device, &frame);
    check_pixels(&expected).unwrap();
    let key = ShaderKey([0x5a; 32]);
    for command in &mut frame.commands {
        if matches!(command, Command::CreateShaderModule(..)) {
            *command = Command::CreateBakedShaderModule(handle, key, requires);
        }
    }
    let mut baked =
        pollster::block_on(WgpuDevice::new_native_comparison(Capabilities::default())).unwrap();
    baked.submit(SubmissionId(1), &frame);
    assert!(
        matches!(&baked.poll()[0].body, ReplyBody::Refused(r) if r.reason.starts_with("unknown baked shader key"))
    );

    let reflection = ShaderReflection {
        key,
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
    let invalid = "// generated\nfn f() {\n    let patch = 0.5;\n}";
    baked
        .register_shaders(vec![exact_gpu_wgpu::WgpuShaderSource {
            wgsl: invalid.into(),
            reflection: reflection.clone(),
        }])
        .unwrap();
    let module = Frame {
        commands: vec![Command::CreateBakedShaderModule(handle, key, requires)],
        bytes: vec![],
    };
    baked.submit(SubmissionId(2), &module);
    let replies = baked.poll();
    assert!(
        matches!(&replies[0].body, ReplyBody::Refused(r)
        if r.reason.contains("WGSL module 0:3:9") && r.reason.contains("reserved")),
        "{replies:?}"
    );
    baked.submit_with_shader_origin(SubmissionId(3), &module, &|source| {
        assert_eq!(source, invalid);
        Some(("crossing", 1))
    });
    let replies = baked.poll();
    assert!(
        matches!(&replies[0].body, ReplyBody::Refused(r)
        if r.reason.contains("WGSL crossing:2:9") && r.reason.contains("reserved")
            && r.reason.contains("let patch = 0.5;")),
        "{replies:?}"
    );
    baked
        .register_shaders(vec![exact_gpu_wgpu::WgpuShaderSource { wgsl, reflection }])
        .unwrap();
    frame.bytes[source.offset as usize..(source.offset + source.length) as usize].fill(0xff);
    assert_eq!(
        draw(&mut baked, &decode(&encode(&frame)).unwrap()),
        expected
    );

    baked.simulate_loss();
    baked.recover().unwrap();
    let generation = baked.generation();
    let mut rebuilt = scene(generation);
    for command in &mut rebuilt.commands {
        if let Command::CreateShaderModule(handle, _, requires) = command {
            *command = Command::CreateBakedShaderModule(*handle, key, *requires);
        }
    }
    assert_eq!(draw(&mut baked, &rebuilt), expected);
}
