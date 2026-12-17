//! The order in which one command's faults are reported. The check that answers a run of
//! draws once and the check of every draw run the same arm of a command, so holding one to
//! the other (`support`) cannot see two checks of an arm exchanged. Each order is held here
//! by the refusal's whole text and its command: a frame with every fault of its command,
//! then the same frame with the first fault repaired, and so on to the frame accepted.
use Command::*;
use exact_gpu_device::*;
mod support;
use support::validate;

fn at<K>(index: u32) -> Handle<K> {
    Handle::new(index, 1)
}

const MISMATCH: &str = "bind group layout mismatch; fix: use pipeline's layout";
const REVERSED: &str = "draw range reversed; fix: order each span";
const ORDERING: &str =
    "pass ordering; fix: place pass commands between BeginRenderPass and EndRenderPass";
const UNGRANTED: &str =
    "ungranted IndirectFirstInstance; fix: request capability for unchecked indirect arguments";

fn bounds(usage: BufferUsage, offset: u64, length: u64) -> String {
    format!(
        "buffer usage or bounds for handle 0 in generation 1: requested usage {:#x}, declared usage 0x7f, \
         offset {offset}, length {length}, capacity 64; fix: declare usage and keep the range inside the buffer",
        usage.0
    )
}

/// Pipeline 0 draws a list with a uniform group of layout 0 in slot 0. Pipeline 1 has every
/// fault a draw can have in a pass of one colour attachment: an indexed strip of 16-bit
/// indices that reads the blend constant, a vertex buffer and the texture group, with two
/// targets and a depth state. Pipeline 2 has one target of another format, 3 one target of
/// the pass's format, and 4 no depth state besides.
fn scene(capabilities: Capabilities) -> ResourceTable {
    let texture = |usage| TextureDesc {
        size: Size {
            width: 4,
            height: 4,
        },
        format: Format::Rgba8Unorm,
        usage,
        samples: SampleCount::One,
        layers: 0,
    };
    let layout = |kind| {
        vec![BindingLayout {
            binding: 0,
            kind,
            visibility: Stages::Fragment,
        }]
    };
    let uniform = || {
        vec![Binding {
            binding: 0,
            resource: BindingResource::Buffer(at(0), 0, 16),
        }]
    };
    let text = |offset| ByteRange { offset, length: 2 };
    let target = |format, blend| ColorTarget {
        format,
        blend,
        write_mask: 15,
    };
    let plain = PipelineDesc {
        layout: at(0),
        shader: at(0),
        vertex_entry: text(0),
        fragment_entry: Some(text(2)),
        vertices: vec![],
        targets: vec![target(Format::Rgba8Unorm, None)],
        depth: None,
        topology: Topology::TriangleList,
        strip_index: None,
        samples: SampleCount::One,
        cull: Cull::None,
        front: FrontFace::Ccw,
    };
    let constant = BlendComponent {
        src: BlendFactor::Constant,
        dst: BlendFactor::Zero,
        operation: BlendOp::Add,
    };
    let blend = Some(BlendState {
        color: constant.clone(),
        alpha: constant,
    });
    let hard = |targets| PipelineDesc {
        layout: at(1),
        vertices: vec![VertexLayout {
            stride: 4,
            step: VertexStep::Vertex,
            attributes: vec![],
        }],
        targets,
        depth: Some(DepthState {
            format: Format::Depth32Float,
            write: true,
            compare: Compare::GreaterEqual,
            stencil: StencilState::default(),
            bias_constant: 0,
            bias_slope: Scalar::new(0.),
        }),
        topology: Topology::TriangleStrip,
        strip_index: Some(IndexFormat::Uint16),
        ..plain.clone()
    };
    let one = |format| vec![target(format, blend.clone())];
    let two = vec![
        target(Format::Rgba8Unorm, blend.clone()),
        target(Format::Rgba8Unorm, None),
    ];
    let setup = Frame {
        commands: vec![
            CreateTexture(at(0), texture(TextureUsage::RENDER_ATTACHMENT)),
            CreateTextureView(at(0), at(0)),
            CreateTexture(at(1), texture(TextureUsage::TEXTURE_BINDING)),
            CreateTextureView(at(1), at(1)),
            CreateBuffer(
                at(0),
                BufferDesc {
                    size: 64,
                    usage: BufferUsage(127),
                },
            ),
            CreateBindGroupLayout(at(0), layout(BindingKind::Uniform)),
            CreateBindGroupLayout(at(1), layout(BindingKind::Uniform)),
            CreateBindGroupLayout(at(2), layout(BindingKind::Texture)),
            CreateBindGroup(at(0), at(0), uniform()),
            CreateBindGroup(at(1), at(1), uniform()),
            CreateBindGroup(
                at(2),
                at(2),
                vec![Binding {
                    binding: 0,
                    resource: BindingResource::Texture(at(1)),
                }],
            ),
            CreatePipelineLayout(at(0), vec![at(0)]),
            CreatePipelineLayout(at(1), vec![at(2)]),
            CreateShaderModule(at(0), text(0), Capabilities(0)),
            CreateRenderPipeline(at(0), plain.clone()),
            CreateRenderPipeline(at(1), hard(two)),
            CreateRenderPipeline(at(2), hard(one(Format::Bgra8Unorm))),
            CreateRenderPipeline(at(3), hard(one(Format::Rgba8Unorm))),
            CreateRenderPipeline(
                at(4),
                PipelineDesc {
                    depth: None,
                    ..hard(one(Format::Rgba8Unorm))
                },
            ),
        ],
        bytes: b"vsfs".to_vec(),
    };
    let mut table = ResourceTable::new(1, capabilities);
    table.commit(validate(&setup, &table).unwrap());
    table
}

fn pass(reads: bool) -> Command {
    BeginRenderPass(PassDesc {
        pass: 0,
        colors: vec![ColorAttachment {
            view: at(0),
            resolve: None,
            load: ColorLoad::Clear([Scalar(0); 4]),
            store: Store::Discard,
        }],
        depth: None,
        reads: if reads { vec![at(1)] } else { vec![] },
    })
}

fn span(start: u32, end: u32) -> Span {
    Span { start, end }
}

fn draw() -> Command {
    Draw(span(0, 3), span(0, 1))
}

fn indexed() -> Command {
    DrawIndexed(span(0, 3), 0, span(0, 1))
}

fn index_buffer(format: IndexFormat) -> Command {
    SetIndexBuffer(at(0), format, 0, 8)
}

/// The frame's answer is this refusal, whole, at the frame's last command but `after`.
#[track_caller]
fn refused(table: &ResourceTable, commands: &[Command], after: usize, reason: &str) {
    let frame = Frame {
        commands: commands.to_vec(),
        bytes: vec![],
    };
    let expected = Refusal {
        command_index: (commands.len() - 1 - after) as u32,
        reason: reason.into(),
    };
    assert_eq!(validate(&frame, table).unwrap_err(), expected);
}

#[track_caller]
fn accepted(table: &ResourceTable, commands: &[Command]) {
    let frame = Frame {
        commands: commands.to_vec(),
        bytes: vec![],
    };
    validate(&frame, table).unwrap();
}

/// A pass of pipeline 0 and its group in which a plain and an indexed draw have passed, so
/// that a run answers a later draw of either kind; then `rest`, then the pass's end.
fn after_a_run(rest: &[Command]) -> Vec<Command> {
    let mut commands = vec![
        pass(false),
        SetPipeline(at(0)),
        SetBindGroup(0, at(0)),
        index_buffer(IndexFormat::Uint16),
        draw(),
        indexed(),
    ];
    commands.extend_from_slice(rest);
    commands.push(EndRenderPass);
    commands
}

/// The same pass with no draw before `rest`: its first draw is answered by no run.
fn at_a_first_draw(rest: &[Command]) -> Vec<Command> {
    let mut commands = after_a_run(rest);
    commands.drain(4..6);
    commands
}

/// The group of another layout, bound where pipeline 0 reads its own.
fn another_group() -> Command {
    SetBindGroup(0, at(1))
}

#[test]
fn a_direct_draw_reports_its_bound_state_before_its_spans() {
    let table = scene(Capabilities(0));
    for reversed in [
        Draw(span(3, 0), span(0, 1)),
        Draw(span(0, 3), span(1, 0)),
        DrawIndexed(span(3, 0), 0, span(0, 1)),
        DrawIndexed(span(0, 3), 0, span(1, 0)),
    ] {
        for pass in [after_a_run, at_a_first_draw] {
            refused(
                &table,
                &pass(&[another_group(), reversed.clone()]),
                1,
                MISMATCH,
            );
            // The draw a run answers still checks its own spans.
            refused(&table, &pass(std::slice::from_ref(&reversed)), 1, REVERSED);
        }
    }
    accepted(&table, &after_a_run(&[draw(), indexed()]));
}

#[test]
fn an_indirect_draw_reports_its_bound_state_then_its_buffer_its_offset_and_its_grant() {
    let alignment = "indirect alignment; fix: align arguments to four bytes";
    let ungranted = scene(Capabilities(0));
    let granted = scene(Capabilities::INDIRECT_FIRST_INSTANCE);
    type Indirect = fn(Handle<Buffer>, u64) -> Command;
    // The arguments are 16 bytes, or 20 with an index: the last offset inside the 64-byte
    // buffer for the one is outside it for the other.
    for (indirect, outside, length) in [
        (DrawIndirect as Indirect, 50, 16),
        (DrawIndexedIndirect as Indirect, 46, 20),
    ] {
        let reason = bounds(BufferUsage::INDIRECT, outside, length);
        for pass in [after_a_run, at_a_first_draw] {
            let wrong = indirect(at(0), outside);
            refused(
                &ungranted,
                &pass(&[another_group(), wrong.clone()]),
                1,
                MISMATCH,
            );
            let alone = pass(std::slice::from_ref(&wrong));
            refused(&ungranted, &alone, 1, &reason);
            refused(&granted, &alone, 1, &reason);
            refused(&ungranted, &pass(&[indirect(at(0), 2)]), 1, alignment);
            refused(&granted, &pass(&[indirect(at(0), 2)]), 1, alignment);
            refused(&ungranted, &pass(&[indirect(at(0), 0)]), 1, UNGRANTED);
            accepted(&granted, &pass(&[indirect(at(0), 0)]));
        }
    }
    accepted(&granted, &after_a_run(&[DrawIndirect(at(0), 48)]));
    let longer = [DrawIndexedIndirect(at(0), 48)];
    refused(
        &granted,
        &after_a_run(&longer),
        1,
        &bounds(BufferUsage::INDIRECT, 48, 20),
    );
}

#[test]
fn a_pass_command_outside_a_pass_reports_the_ordering_before_its_own_faults() {
    let table = scene(Capabilities(0));
    for outside in [
        Draw(span(3, 0), span(0, 1)),
        draw(),
        indexed(),
        DrawIndirect(at(0), 50),
        SetPipeline(at(99)),
        SetBindGroup(0, at(99)),
        SetIndexBuffer(at(0), IndexFormat::Uint32, 62, 6),
    ] {
        let mut commands = after_a_run(&[]);
        commands.push(outside);
        refused(&table, &commands, 0, ORDERING);
    }
    let inside = Destroy(Kind::BindGroup, at(99));
    refused(&table, &after_a_run(&[inside]), 1, ORDERING);
}

#[test]
fn a_bound_buffer_reports_its_range_in_the_buffer_before_its_alignment() {
    let table = scene(Capabilities(0));
    for format in [IndexFormat::Uint16, IndexFormat::Uint32] {
        let bind = |offset, size| after_a_run(&[SetIndexBuffer(at(0), format, offset, size)]);
        refused(&table, &bind(63, 3), 1, &bounds(BufferUsage::INDEX, 63, 3));
        let alignment = "index alignment; fix: align to index format";
        refused(&table, &bind(1, 3), 1, alignment);
        refused(&table, &bind(0, 0), 1, alignment);
    }
    let bind = |offset, size| after_a_run(&[SetVertexBuffer(0, at(0), offset, size)]);
    for offset in [62, u64::MAX - 3] {
        refused(
            &table,
            &bind(offset, 8),
            1,
            &bounds(BufferUsage::VERTEX, offset, 8),
        );
    }
    accepted(&table, &bind(56, 8));
    let range = "vertex buffer range; fix: supply aligned nonempty range";
    refused(&table, &bind(2, 8), 1, range);
    refused(&table, &bind(0, 0), 1, range);
}

/// What a pass binds before its one draw, in the order the commands are written.
#[derive(Clone)]
struct Bound {
    reads: bool,
    pipeline: Option<u32>,
    index: Option<IndexFormat>,
    constant: bool,
    vertices: bool,
    group: Option<u32>,
}

impl Bound {
    fn then(&self, draw: Command) -> Vec<Command> {
        let constant = SetBlendConstant(BlendConstant {
            red: Scalar::new(0.5),
            green: Scalar::new(0.5),
            blue: Scalar::new(0.5),
            alpha: Scalar::new(1.),
        });
        [pass(self.reads)]
            .into_iter()
            .chain(self.pipeline.map(|index| SetPipeline(at(index))))
            .chain(self.index.map(index_buffer))
            .chain(self.constant.then_some(constant))
            .chain(self.vertices.then(|| SetVertexBuffer(0, at(0), 0, 16)))
            .chain(self.group.map(|index| SetBindGroup(0, at(index))))
            .chain([draw, EndRenderPass])
            .collect()
    }
}

/// An indexed draw with a reversed span and nothing bound has every fault of a first draw,
/// and each repair shows the next.
#[test]
fn a_first_draw_reports_its_faults_in_one_order() {
    let table = scene(Capabilities(0));
    let reversed = || DrawIndexed(span(3, 0), 0, span(0, 1));
    let mut bound = Bound {
        reads: false,
        pipeline: None,
        index: None,
        constant: false,
        vertices: false,
        group: None,
    };
    let mut rung = |repair: &dyn Fn(&mut Bound), reason: &str| {
        repair(&mut bound);
        refused(&table, &bound.then(reversed()), 1, reason);
        bound.clone()
    };
    rung(
        &|_| {},
        "draw with no pipeline; fix: SetPipeline before drawing",
    );
    rung(
        &|b| b.pipeline = Some(1),
        "draw with no index buffer; fix: SetIndexBuffer",
    );
    let unset = "blend constant unset; fix: SetBlendConstant in this pass before a draw whose blend reads it";
    let no_constant = rung(&|b| b.index = Some(IndexFormat::Uint32), unset);
    let strip = rung(
        &|b| b.constant = true,
        "strip index missing or mismatched; fix: declare the bound index format in strip_index",
    );
    rung(
        &|b| b.index = Some(IndexFormat::Uint16),
        "draw with missing vertex buffer; fix: bind every vertex layout",
    );
    rung(
        &|b| b.vertices = true,
        "missing bind group; fix: bind every pipeline group",
    );
    rung(&|b| b.group = Some(0), MISMATCH);
    rung(
        &|b| b.group = Some(2),
        "undeclared sampled texture; fix: add texture to pass reads",
    );
    rung(
        &|b| b.reads = true,
        "pipeline target count; fix: match attachments",
    );
    rung(
        &|b| b.pipeline = Some(2),
        "pipeline attachment mismatch; fix: match formats and samples",
    );
    rung(
        &|b| b.pipeline = Some(3),
        "pipeline depth mismatch; fix: match depth attachment",
    );
    let whole = rung(&|b| b.pipeline = Some(4), REVERSED);
    accepted(&table, &whole.then(indexed()));
    // A plain draw of the strip is refused for its index where the indexed draw was
    // refused for the strip's format, after the blend constant and before the vertices.
    refused(&table, &no_constant.then(draw()), 1, unset);
    let plain = "strip index on nonindexed draw; fix: omit strip_index or use DrawIndexed";
    refused(&table, &strip.then(draw()), 1, plain);
}

/// The seed is an answer kept across the bind of another group. It is the answer of the
/// frame that binds the bound group again there, at the same command and with another text
/// or with no refusal at all, and the harness refuses each.
fn seeded_kept_answer(draw: Command) {
    let table = scene(Capabilities(0));
    let frame = |group| Frame {
        commands: after_a_run(&[SetBindGroup(0, at(group)), draw.clone()]),
        bytes: vec![],
    };
    let kept = exact_gpu_device::validate(&frame(0), &table);
    support::held(kept, &frame(1), &table).ok();
}

#[test]
#[should_panic(expected = "the whole check differs")]
fn seeded_answer_kept_across_another_group_reports_another_text() {
    seeded_kept_answer(Draw(span(3, 0), span(0, 1)));
}

#[test]
#[should_panic(expected = "the whole check differs")]
fn seeded_answer_kept_across_another_group_accepts_the_frame() {
    seeded_kept_answer(draw());
}

#[test]
fn compute_dispatch_indirect_refusal_order() {
    let table = ResourceTable::new(1, Capabilities::default());
    let mut bytes = Vec::new();
    let wgsl = ByteRange {
        offset: 0,
        length: 41,
    };
    bytes.extend_from_slice(b"@compute @workgroup_size(1) fn main() {}");
    bytes.push(b' ');
    let entry = ByteRange {
        offset: 31,
        length: 4,
    };
    let setup = vec![
        CreateBuffer(
            at(0),
            BufferDesc {
                size: 64,
                usage: BufferUsage::STORAGE | BufferUsage::INDIRECT,
            },
        ),
        CreateBuffer(
            at(1),
            BufferDesc {
                size: 64,
                usage: BufferUsage::INDIRECT,
            },
        ),
        CreateShaderModule(at(0), wgsl, Capabilities::default()),
        CreateBindGroupLayout(
            at(0),
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::Compute,
                kind: BindingKind::StorageReadWrite,
            }],
        ),
        CreateBindGroup(
            at(0),
            at(0),
            vec![Binding {
                binding: 0,
                resource: BindingResource::Buffer(at(0), 0, 64),
            }],
        ),
        CreatePipelineLayout(at(0), vec![at(0)]),
        CreateComputePipeline(
            at(0),
            ComputePipelineDesc {
                layout: at(0),
                shader: at(0),
                entry,
            },
        ),
        BeginComputePass(ComputePassDesc {
            reads: vec![],
            writes: vec![],
            pass: 1,
        }),
    ];
    let run = |extra: Vec<Command>| {
        let mut commands = setup.clone();
        commands.extend(extra);
        commands.push(EndComputePass);
        validate(
            &Frame {
                commands,
                bytes: bytes.clone(),
            },
            &table,
        )
    };
    let e = run(vec![DispatchWorkgroupsIndirect(at(0), 2)]).unwrap_err();
    assert_eq!(
        e.reason,
        "dispatch with no compute pipeline; fix: SetComputePipeline before dispatching"
    );
    let e = run(vec![
        SetComputePipeline(at(0)),
        DispatchWorkgroupsIndirect(at(0), 2),
    ])
    .unwrap_err();
    assert_eq!(
        e.reason,
        "unbound compute bind group 0; fix: SetComputeBindGroup before dispatching"
    );
    let e = run(vec![
        SetComputePipeline(at(0)),
        SetComputeBindGroup(0, at(0)),
        DispatchWorkgroupsIndirect(at(0), 2),
    ])
    .unwrap_err();
    assert_eq!(
        e.reason,
        "aliased storage buffer; fix: do not bind a StorageReadWrite buffer as read-only, uniform, or indirect in the same dispatch"
    );
    let e = run(vec![
        SetComputePipeline(at(0)),
        SetComputeBindGroup(0, at(0)),
        DispatchWorkgroupsIndirect(at(1), 2),
    ])
    .unwrap_err();
    assert_eq!(
        e.reason,
        "indirect dispatch alignment; fix: align offset to 4 bytes"
    );
    run(vec![
        SetComputePipeline(at(0)),
        SetComputeBindGroup(0, at(0)),
        DispatchWorkgroupsIndirect(at(1), 0),
    ])
    .expect("valid indirect compute dispatch");
}
