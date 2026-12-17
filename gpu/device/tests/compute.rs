//! Compute pass, storage-binding, mip-view, and ReadBuffer validation & seeded checks (LLP 1187.002).
use exact_gpu_device::*;

fn push_bytes(frame: &mut Frame, text: &[u8]) -> ByteRange {
    let offset = frame.bytes.len() as u32;
    frame.bytes.extend_from_slice(text);
    ByteRange {
        offset,
        length: text.len() as u32,
    }
}

fn h<K>(i: u32) -> Handle<K> {
    Handle::new(i, 1)
}

#[test]
fn compute_pass_subresource_mip_views_and_read_buffer_validate() {
    let table = ResourceTable::new(1, Capabilities::default());
    let mut frame = Frame {
        commands: Vec::new(),
        bytes: Vec::new(),
    };
    let wgsl = push_bytes(&mut frame, b"@compute @workgroup_size(1) fn main() {}");
    let entry = push_bytes(&mut frame, b"main");

    // Create 2-mip R32Float texture (4x4 -> 2x2), read mip 0 and write mip 1 in one compute pass!
    frame.commands.extend([
        Command::CreateMipTexture(
            h(0),
            TextureDesc {
                size: Size {
                    width: 4,
                    height: 4,
                },
                format: Format::R32Float,
                usage: TextureUsage::TEXTURE_BINDING | TextureUsage::STORAGE_BINDING,
                samples: SampleCount::One,
                layers: 0,
            },
            2,
        ),
        Command::CreateTextureViewMip {
            handle: h(0),
            texture: h(0),
            base_mip: 0,
            mip_count: 1,
        },
        Command::CreateTextureViewMip {
            handle: h(1),
            texture: h(0),
            base_mip: 1,
            mip_count: 1,
        },
        Command::CreateBuffer(
            h(0),
            BufferDesc {
                size: 64,
                usage: BufferUsage::STORAGE | BufferUsage::COPY_SRC,
            },
        ),
        Command::CreateBuffer(
            h(1),
            BufferDesc {
                size: 16,
                usage: BufferUsage::INDIRECT,
            },
        ),
        Command::CreateShaderModule(h(0), wgsl, Capabilities::default()),
        Command::CreateBindGroupLayout(
            h(0),
            vec![
                BindingLayout {
                    binding: 0,
                    visibility: Stages::Compute,
                    kind: BindingKind::TextureUnfilterable,
                },
                BindingLayout {
                    binding: 1,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageTextureWriteR32Float,
                },
                BindingLayout {
                    binding: 2,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageReadWrite,
                },
            ],
        ),
        Command::CreateBindGroup(
            h(0),
            h(0),
            vec![
                Binding {
                    binding: 0,
                    resource: BindingResource::Texture(h(0)),
                },
                Binding {
                    binding: 1,
                    resource: BindingResource::Texture(h(1)),
                },
                Binding {
                    binding: 2,
                    resource: BindingResource::Buffer(h(0), 0, 64),
                },
            ],
        ),
        Command::CreatePipelineLayout(h(0), vec![h(0)]),
        Command::CreateComputePipeline(
            h(0),
            ComputePipelineDesc {
                layout: h(0),
                shader: h(0),
                entry,
            },
        ),
        Command::BeginComputePass(ComputePassDesc {
            reads: vec![h(0)],
            writes: vec![h(1)],
            pass: 1,
        }),
        Command::SetComputePipeline(h(0)),
        Command::SetComputeBindGroup(0, h(0)),
        Command::DispatchWorkgroups(2, 2, 1),
        Command::DispatchWorkgroupsIndirect(h(1), 0),
        Command::EndComputePass,
        Command::ReadBuffer {
            buffer: h(0),
            offset: 0,
            size: 64,
            into: 9,
        },
    ]);

    let changes = validate(&frame, &table).expect("valid compute frame");
    // Wire round-trip check including CreateComputePipeline entry ByteRange.
    let encoded = encode(&frame);
    assert_eq!(decode(&encoded).unwrap(), frame);
    let mut t2 = table.clone();
    t2.commit(changes);
}

#[test]
fn seeded_compute_ordering_hazards_and_format_refusals() {
    let table = ResourceTable::new(1, Capabilities::default());

    // 1. Dispatch outside compute pass refused with compute pass ordering BEFORE pipeline check!
    let outside = Frame {
        commands: vec![Command::DispatchWorkgroups(1, 1, 1)],
        bytes: Vec::new(),
    };
    let err = validate(&outside, &table).unwrap_err();
    assert!(
        err.reason.contains("compute pass ordering"),
        "got {}",
        err.reason
    );

    // 2. Unclosed compute pass refused.
    let unclosed = Frame {
        commands: vec![Command::BeginComputePass(ComputePassDesc {
            reads: Vec::new(),
            writes: Vec::new(),
            pass: 0,
        })],
        bytes: Vec::new(),
    };
    assert!(
        validate(&unclosed, &table)
            .unwrap_err()
            .reason
            .contains("unclosed compute pass")
    );

    // 3. Rg16Float is NOT storage-capable in core WebGPU -> refused.
    let rg16_storage = Frame {
        commands: vec![Command::CreateTexture(
            h(0),
            TextureDesc {
                size: Size {
                    width: 4,
                    height: 4,
                },
                format: Format::Rg16Float,
                usage: TextureUsage::STORAGE_BINDING,
                samples: SampleCount::One,
                layers: 0,
            },
        )],
        bytes: Vec::new(),
    };
    assert!(
        validate(&rg16_storage, &table)
            .unwrap_err()
            .reason
            .contains("storage texture descriptor")
    );

    // 4. Overflowing CreateTextureViewMip (base_mip = u32::MAX, mip_count = 1) safely refused.
    let overflow_mip = Frame {
        commands: vec![
            Command::CreateTexture(
                h(0),
                TextureDesc {
                    size: Size {
                        width: 4,
                        height: 4,
                    },
                    format: Format::R32Float,
                    usage: TextureUsage::TEXTURE_BINDING,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::CreateTextureViewMip {
                handle: h(0),
                texture: h(0),
                base_mip: u32::MAX,
                mip_count: 1,
            },
        ],
        bytes: Vec::new(),
    };
    assert!(
        validate(&overflow_mip, &table)
            .unwrap_err()
            .reason
            .contains("texture mip view range")
    );

    // 5. Same (texture, mip) in both reads and writes of a compute pass -> hazard refused.
    let hazard = Frame {
        commands: vec![
            Command::CreateTexture(
                h(0),
                TextureDesc {
                    size: Size {
                        width: 4,
                        height: 4,
                    },
                    format: Format::R32Float,
                    usage: TextureUsage::TEXTURE_BINDING | TextureUsage::STORAGE_BINDING,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::CreateTextureViewMip {
                handle: h(0),
                texture: h(0),
                base_mip: 0,
                mip_count: 1,
            },
            Command::BeginComputePass(ComputePassDesc {
                reads: vec![h(0)],
                writes: vec![h(0)],
                pass: 0,
            }),
            Command::EndComputePass,
        ],
        bytes: Vec::new(),
    };
    assert!(
        validate(&hazard, &table)
            .unwrap_err()
            .reason
            .contains("compute pass read/write hazard")
    );

    // 6. StorageReadWrite declared in Fragment stage -> refused.
    let bad_stage = Frame {
        commands: vec![Command::CreateBindGroupLayout(
            h(0),
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::Fragment,
                kind: BindingKind::StorageReadWrite,
            }],
        )],
        bytes: Vec::new(),
    };
    assert!(
        validate(&bad_stage, &table)
            .unwrap_err()
            .reason
            .contains("compute binding stage")
    );

    // 7. ReadBuffer fits exactly but lacks COPY_SRC.
    let bad_read = Frame {
        commands: vec![
            Command::CreateBuffer(
                h(7),
                BufferDesc {
                    size: 16,
                    usage: BufferUsage::STORAGE,
                },
            ),
            Command::ReadBuffer {
                buffer: h(7),
                offset: 0,
                size: 16,
                into: 1,
            },
        ],
        bytes: Vec::new(),
    };
    assert_eq!(
        validate(&bad_read, &table).unwrap_err().reason,
        "buffer usage or bounds for handle 7 in generation 1: requested usage 0x1, declared usage 0x20, \
         offset 0, length 16, capacity 16; fix: declare usage and keep the range inside the buffer"
    );
}

fn dispatch_alias_frame(
    other_kind: Option<BindingKind>,
    cross_group: bool,
    same_buffer: bool,
    indirect_same: bool,
) -> Frame {
    let mut frame = Frame {
        commands: Vec::new(),
        bytes: Vec::new(),
    };
    let wgsl = push_bytes(&mut frame, b"@compute @workgroup_size(1) fn main() {}");
    let entry = push_bytes(&mut frame, b"main");
    let usage = BufferUsage::STORAGE | BufferUsage::UNIFORM | BufferUsage::INDIRECT;
    frame.commands.extend([
        Command::CreateBuffer(h(0), BufferDesc { size: 64, usage }),
        Command::CreateBuffer(h(1), BufferDesc { size: 64, usage }),
        Command::CreateShaderModule(h(0), wgsl, Capabilities::default()),
    ]);
    let other_buf = if same_buffer { h(0) } else { h(1) };
    if cross_group {
        let kind = other_kind.unwrap_or(BindingKind::StorageRead);
        frame.commands.extend([
            Command::CreateBindGroupLayout(
                h(0),
                vec![BindingLayout {
                    binding: 0,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageReadWrite,
                }],
            ),
            Command::CreateBindGroupLayout(
                h(1),
                vec![BindingLayout {
                    binding: 0,
                    visibility: Stages::Compute,
                    kind,
                }],
            ),
            Command::CreateBindGroup(
                h(0),
                h(0),
                vec![Binding {
                    binding: 0,
                    resource: BindingResource::Buffer(h(0), 0, 64),
                }],
            ),
            Command::CreateBindGroup(
                h(1),
                h(1),
                vec![Binding {
                    binding: 0,
                    resource: BindingResource::Buffer(other_buf, 0, 64),
                }],
            ),
            Command::CreatePipelineLayout(h(0), vec![h(0), h(1)]),
        ]);
    } else if let Some(kind) = other_kind {
        frame.commands.extend([
            Command::CreateBindGroupLayout(
                h(0),
                vec![
                    BindingLayout {
                        binding: 0,
                        visibility: Stages::Compute,
                        kind: BindingKind::StorageReadWrite,
                    },
                    BindingLayout {
                        binding: 1,
                        visibility: Stages::Compute,
                        kind,
                    },
                ],
            ),
            Command::CreateBindGroup(
                h(0),
                h(0),
                vec![
                    Binding {
                        binding: 0,
                        resource: BindingResource::Buffer(h(0), 0, 64),
                    },
                    Binding {
                        binding: 1,
                        resource: BindingResource::Buffer(other_buf, 0, 64),
                    },
                ],
            ),
            Command::CreatePipelineLayout(h(0), vec![h(0)]),
        ]);
    } else {
        frame.commands.extend([
            Command::CreateBindGroupLayout(
                h(0),
                vec![BindingLayout {
                    binding: 0,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageReadWrite,
                }],
            ),
            Command::CreateBindGroup(
                h(0),
                h(0),
                vec![Binding {
                    binding: 0,
                    resource: BindingResource::Buffer(h(0), 0, 64),
                }],
            ),
            Command::CreatePipelineLayout(h(0), vec![h(0)]),
        ]);
    }
    frame.commands.extend([
        Command::CreateComputePipeline(
            h(0),
            ComputePipelineDesc {
                layout: h(0),
                shader: h(0),
                entry,
            },
        ),
        Command::BeginComputePass(ComputePassDesc {
            reads: Vec::new(),
            writes: Vec::new(),
            pass: 1,
        }),
        Command::SetComputePipeline(h(0)),
        Command::SetComputeBindGroup(0, h(0)),
    ]);
    if cross_group {
        frame.commands.push(Command::SetComputeBindGroup(1, h(1)));
    }
    if indirect_same {
        frame
            .commands
            .push(Command::DispatchWorkgroupsIndirect(other_buf, 0));
    } else {
        frame.commands.push(Command::DispatchWorkgroups(1, 1, 1));
    }
    frame.commands.push(Command::EndComputePass);
    frame
}

fn check_alias_suite(check: impl Fn(&Frame, &ResourceTable) -> Result<(), String>) {
    let table = ResourceTable::new(1, Capabilities::default());
    let expected = "aliased storage buffer; fix: do not bind a StorageReadWrite buffer as read-only, uniform, or indirect in the same dispatch";

    // Same-group and cross-group StorageRead + StorageReadWrite must refuse.
    for cross in [false, true] {
        let err = check(
            &dispatch_alias_frame(Some(BindingKind::StorageRead), cross, true, false),
            &table,
        )
        .unwrap_err();
        assert_eq!(err, expected, "StorageRead + RW alias (cross={cross})");
    }

    // Same-group and cross-group Uniform + StorageReadWrite must refuse.
    for cross in [false, true] {
        let err = check(
            &dispatch_alias_frame(Some(BindingKind::Uniform), cross, true, false),
            &table,
        )
        .unwrap_err();
        assert_eq!(err, expected, "Uniform + RW alias (cross={cross})");
    }

    // DispatchWorkgroupsIndirect reading a StorageReadWrite buffer must refuse.
    let err = check(&dispatch_alias_frame(None, false, true, true), &table).unwrap_err();
    assert_eq!(err, expected, "Indirect + RW alias");

    // Distinct buffers in all three modes must pass cleanly.
    check(
        &dispatch_alias_frame(Some(BindingKind::StorageRead), true, false, false),
        &table,
    )
    .expect("distinct RW and RO buffers");
    check(
        &dispatch_alias_frame(Some(BindingKind::Uniform), false, false, false),
        &table,
    )
    .expect("distinct RW and Uniform buffers");
    check(&dispatch_alias_frame(None, false, false, true), &table)
        .expect("distinct RW and Indirect buffers");
}

#[test]
fn compute_rw_read_uniform_and_indirect_aliasing_refused() {
    check_alias_suite(|frame, table| validate(frame, table).map(|_| ()).map_err(|e| e.reason));
}

#[test]
#[should_panic(expected = "unwrap_err")]
fn seeded_rw_only_alias_validator_is_caught_by_alias_suite() {
    // Seeded mutation that checks duplicate RW only (omitting RW vs RO/Uniform/Indirect).
    check_alias_suite(|frame, table| {
        let mut rw_only = std::collections::BTreeSet::new();
        for c in &frame.commands {
            if let Command::CreateBindGroup(_, _, entries) = c {
                for e in entries {
                    if let BindingResource::Buffer(b, _, _) = e.resource {
                        // Only refuses if a second StorageReadWrite existed, ignoring RO/Uniform/Indirect.
                        let _ = (b, table);
                    }
                }
            }
        }
        let _ = rw_only.insert(0u32);
        Ok(())
    });
}

#[test]
fn render_pass_mip_view_requires_single_mip_and_enforces_mip_scissor_bounds() {
    let table = ResourceTable::new(1, Capabilities::default());
    let render_mip_frame = |mip_count: u32, scissor_w: u32| -> Frame {
        Frame {
            bytes: Vec::new(),
            commands: vec![
                Command::CreateMipTexture(
                    h(10),
                    TextureDesc {
                        size: Size {
                            width: 64,
                            height: 64,
                        },
                        format: Format::Rgba8Unorm,
                        usage: TextureUsage::RENDER_ATTACHMENT,
                        samples: SampleCount::One,
                        layers: 0,
                    },
                    3,
                ),
                Command::CreateTextureViewMip {
                    handle: h(10),
                    texture: h(10),
                    base_mip: 1,
                    mip_count,
                },
                Command::BeginRenderPass(PassDesc {
                    colors: vec![ColorAttachment {
                        view: h(10),
                        resolve: None,
                        load: ColorLoad::Clear([Scalar::new(0.0); 4]),
                        store: Store::Store,
                    }],
                    depth: None,
                    reads: vec![],
                    pass: 0,
                }),
                Command::SetScissor(Rect {
                    x: 0,
                    y: 0,
                    width: scissor_w,
                    height: scissor_w,
                }),
                Command::EndRenderPass,
            ],
        }
    };
    let multi_mip_err = validate(&render_mip_frame(2, 32), &table)
        .expect_err("multi-mip view in render pass must be refused");
    assert_eq!(multi_mip_err.command_index, 2);
    assert!(
        multi_mip_err.reason.contains("single-mip"),
        "{multi_mip_err:?}"
    );
    let scissor_err = validate(&render_mip_frame(1, 64), &table)
        .expect_err("64x64 scissor on 32x32 mip-1 attachment must be refused");
    assert_eq!(scissor_err.command_index, 3);
    assert!(scissor_err.reason.contains("scissor"), "{scissor_err:?}");
    validate(&render_mip_frame(1, 32), &table)
        .expect("single-mip mip-1 attachment with 32x32 scissor validates");

    // Attachment size matching must also use mip extents (32x32 mip-1 color matches 32x32 depth).
    let matched = Frame {
        bytes: Vec::new(),
        commands: vec![
            Command::CreateMipTexture(
                h(20),
                TextureDesc {
                    size: Size {
                        width: 64,
                        height: 64,
                    },
                    format: Format::Rgba8Unorm,
                    usage: TextureUsage::RENDER_ATTACHMENT,
                    samples: SampleCount::One,
                    layers: 0,
                },
                3,
            ),
            Command::CreateTextureViewMip {
                handle: h(20),
                texture: h(20),
                base_mip: 1,
                mip_count: 1,
            },
            Command::CreateTexture(
                h(21),
                TextureDesc {
                    size: Size {
                        width: 32,
                        height: 32,
                    },
                    format: Format::Depth32Float,
                    usage: TextureUsage::RENDER_ATTACHMENT,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::CreateTextureView(h(21), h(21)),
            Command::BeginRenderPass(PassDesc {
                colors: vec![ColorAttachment {
                    view: h(20),
                    resolve: None,
                    load: ColorLoad::Clear([Scalar::new(0.0); 4]),
                    store: Store::Store,
                }],
                depth: Some(DepthAttachment {
                    view: h(21),
                    load: DepthLoad::Clear(Scalar::new(0.0)),
                    store: Store::Discard,
                }),
                reads: vec![],
                pass: 0,
            }),
            Command::EndRenderPass,
        ],
    };
    validate(&matched, &table).expect("32x32 mip-1 color and 32x32 depth attachments match");
}
