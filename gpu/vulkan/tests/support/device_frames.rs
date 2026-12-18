//! A frame for every texture format, sample count, blend, vertex format, index format and
//! filter the command tables admit, and for each device limit a model narrows, each with its
//! own handles so the frames run in one device in any order. The build bakes their shaders.
use exact_gpu_device::*;

pub const COLOR: &str = "
struct V { @builtin(position) p: vec4f, @location(0) @interpolate(flat) c: vec4f }
fn corner(i: u32) -> vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.5, 1.0);
}
@vertex fn tri(@builtin(vertex_index) i: u32) -> V { return V(corner(i), vec4f(0.25, 0.5, 0.75, 0.5)); }
@vertex fn fetch(@builtin(vertex_index) i: u32, @location(0) a: vec4f) -> V { return V(corner(i), a); }
@fragment fn paint(v: V) -> @location(0) vec4f { return v.c; }
@fragment fn reads_one(@location(1) @interpolate(flat) c: vec4f) -> @location(0) vec4f { return c; }
struct Far { @location(0) a: vec4f, @location(5) b: vec4f }
@fragment fn far(v: V) -> Far { return Far(v.c, v.c); }
";

pub const UINT: &str = "
struct V { @builtin(position) p: vec4f, @location(0) @interpolate(flat) c: vec4f }
@vertex fn fetch_uint(@builtin(vertex_index) i: u32, @location(0) a: u32) -> V {
    let p = vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.5, 1.0);
    return V(p, vec4f(f32(a & 255u), f32((a >> 8u) & 255u), f32(a >> 16u), 255.0) / 255.0);
}
@fragment fn paint_uint(v: V) -> @location(0) vec4f { return v.c; }
";

pub const SAMPLE: &str = "
@group(0) @binding(0) var t: texture_2d<f32>;
@group(0) @binding(1) var s: sampler;
@vertex fn cover(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.5, 1.0);
}
@fragment fn sampled(@builtin(position) p: vec4f) -> @location(0) vec4f {
    return textureSample(t, s, p.xy / 4.0);
}
";

pub const SAMPLE_DEPTH: &str = "
@group(0) @binding(0) var t: texture_depth_2d;
@group(0) @binding(1) var s: sampler;
@vertex fn cover_depth(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.5, 1.0);
}
@fragment fn sampled_depth(@builtin(position) p: vec4f) -> @location(0) vec4f {
    return vec4f(textureSample(t, s, p.xy / 4.0));
}
";

pub const SHADOW_FRAME: &str = "compare Depth32Float Linear";
pub const COMPARE_DEPTH: &str = "
@group(0) @binding(0) var t: texture_depth_2d;
@group(0) @binding(1) var s: sampler_comparison;
@vertex fn cover_shadow(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.5, 1.0);
}
@fragment fn shadow(@builtin(position) p: vec4f) -> @location(0) vec4f {
    return vec4f(textureSampleCompareLevel(t, s, p.xy / 4.0, 0.5));
}
";

pub const COLOR_FORMATS: [Format; 6] = [
    Format::Rgba8Unorm,
    Format::Rgba8UnormSrgb,
    Format::Bgra8Unorm,
    Format::Bgra8UnormSrgb,
    Format::R8Unorm,
    Format::Rgba16Float,
];
pub const SAMPLES: [SampleCount; 3] = [SampleCount::One, SampleCount::Two, SampleCount::Four];
pub const VERTEX_FORMATS: [VertexFormat; 6] = [
    VertexFormat::Float32,
    VertexFormat::Float32x2,
    VertexFormat::Float32x3,
    VertexFormat::Float32x4,
    VertexFormat::Uint32,
    VertexFormat::Unorm8x4,
];

/// A generated frame: its name, whether it allocates more than a host should for a full
/// device (run only where a model refuses it), and the frame.
// The build bakes the frames' shaders and reads neither field.
#[allow(dead_code)]
pub struct Generated {
    pub name: String,
    pub large: bool,
    pub frame: Frame,
}

struct B {
    base: u32,
    commands: Vec<Command>,
    bytes: Vec<u8>,
}

impl B {
    fn h<K>(&self, i: u32) -> Handle<K> {
        Handle::new(self.base + i, 1)
    }
    fn put(&mut self, data: &[u8]) -> ByteRange {
        let range = ByteRange {
            offset: self.bytes.len() as u32,
            length: data.len() as u32,
        };
        self.bytes.extend_from_slice(data);
        range
    }
    fn c(&mut self, c: Command) {
        self.commands.push(c);
    }
    fn texture(
        &mut self,
        i: u32,
        format: Format,
        samples: SampleCount,
        usage: TextureUsage,
        size: (u32, u32),
        layers: u32,
    ) {
        let desc = TextureDesc {
            size: Size {
                width: size.0,
                height: size.1,
            },
            format,
            usage,
            samples,
            layers,
        };
        self.c(Command::CreateTexture(self.h(i), desc));
        self.c(Command::CreateTextureView(self.h(i), self.h(i)));
    }
    fn shader(&mut self, wgsl: &str) {
        let source = self.put(wgsl.as_bytes());
        self.c(Command::CreateShaderModule(
            self.h(0),
            source,
            Capabilities::default(),
        ));
    }
    fn layout(&mut self, entries: Vec<BindingLayout>) {
        let groups = if entries.is_empty() {
            vec![]
        } else {
            self.c(Command::CreateBindGroupLayout(self.h(0), entries));
            vec![self.h(0)]
        };
        self.c(Command::CreatePipelineLayout(self.h(0), groups));
    }
    #[allow(clippy::too_many_arguments)]
    fn pipeline(
        &mut self,
        vertex: &str,
        fragment: &str,
        targets: Vec<ColorTarget>,
        depth: Option<DepthState>,
        vertices: Vec<VertexLayout>,
        samples: SampleCount,
    ) {
        let vertex_entry = self.put(vertex.as_bytes());
        let fragment_entry = Some(self.put(fragment.as_bytes()));
        let desc = PipelineDesc {
            layout: self.h(0),
            shader: self.h(0),
            vertex_entry,
            fragment_entry,
            vertices,
            targets,
            depth,
            topology: Topology::TriangleList,
            strip_index: None,
            samples,
            cull: Cull::None,
            front: FrontFace::Ccw,
        };
        self.c(Command::CreateRenderPipeline(self.h(0), desc));
    }
    /// A pass over color view `color` (resolving into `resolve`) that draws with `draw`.
    fn pass(&mut self, color: u32, resolve: Option<u32>, depth: Option<u32>, draw: Vec<Command>) {
        self.pass_reading(color, resolve, depth, vec![], draw);
    }
    fn pass_reading(
        &mut self,
        color: u32,
        resolve: Option<u32>,
        depth: Option<u32>,
        reads: Vec<u32>,
        draw: Vec<Command>,
    ) {
        let clear = ColorLoad::Clear([0.1, 0.2, 0.3, 1.0].map(Scalar::new));
        // A multisampled attachment is resolved, not stored.
        let store = if resolve.is_some() {
            Store::Discard
        } else {
            Store::Store
        };
        self.c(Command::BeginRenderPass(PassDesc {
            colors: vec![ColorAttachment {
                view: self.h(color),
                resolve: resolve.map(|r| self.h(r)),
                load: clear,
                store,
            }],
            depth: depth.map(|d| DepthAttachment {
                view: self.h(d),
                load: DepthLoad::Clear(Scalar::new(0.0)),
                store,
            }),
            reads: reads.into_iter().map(|r| self.h(r)).collect(),
            pass: 0,
        }));
        self.c(Command::SetPipeline(self.h(0)));
        self.commands.extend(draw);
        self.c(Command::EndRenderPass);
    }
    fn read(&mut self, i: u32) {
        self.c(Command::ReadTexture {
            texture: self.h(i),
            into: u64::from(self.base + i),
        });
    }
}

fn target(format: Format) -> ColorTarget {
    ColorTarget {
        format,
        blend: None,
        write_mask: 15,
    }
}

const SIZE: (u32, u32) = (4, 4);
const ATTACHMENT: TextureUsage =
    TextureUsage(TextureUsage::RENDER_ATTACHMENT.0 | TextureUsage::COPY_SRC.0);

fn draw(n: u32) -> Command {
    Command::Draw(Span { start: 0, end: n }, Span { start: 0, end: 1 })
}

/// The frames, the n-th owning indices from `n * 16`.
pub fn frames() -> Vec<Generated> {
    let mut out = Vec::new();
    let mut add = |name: String, large: bool, build: &dyn Fn(&mut B)| {
        let mut b = B {
            base: out.len() as u32 * 16,
            commands: vec![],
            bytes: vec![],
        };
        build(&mut b);
        out.push(Generated {
            name,
            large,
            frame: Frame {
                commands: b.commands,
                bytes: b.bytes,
            },
        });
    };
    // Color targets: every format, sample count and blend, resolved and read back.
    for format in COLOR_FORMATS {
        for samples in SAMPLES {
            for blend in [false, true] {
                add(
                    format!("target {format:?} {samples:?} blend {blend}"),
                    false,
                    &|b| {
                        let multi = samples != SampleCount::One;
                        let usage = if multi {
                            TextureUsage::RENDER_ATTACHMENT
                        } else {
                            ATTACHMENT
                        };
                        b.texture(1, format, samples, usage, SIZE, 0);
                        if multi {
                            b.texture(2, format, SampleCount::One, ATTACHMENT, SIZE, 0);
                        }
                        b.shader(COLOR);
                        b.layout(vec![]);
                        let mut t = target(format);
                        if blend {
                            let c = BlendComponent {
                                src: BlendFactor::SrcAlpha,
                                dst: BlendFactor::OneMinusSrcAlpha,
                                operation: BlendOp::Add,
                            };
                            t.blend = Some(BlendState {
                                color: c.clone(),
                                alpha: c,
                            });
                        }
                        b.pipeline("tri", "paint", vec![t], None, vec![], samples);
                        let viewport = Viewport {
                            x: Scalar::new(0.),
                            y: Scalar::new(0.),
                            width: Scalar::new(4.),
                            height: Scalar::new(4.),
                            min_depth: Scalar::new(0.),
                            max_depth: Scalar::new(1.),
                        };
                        let scissor = Rect {
                            x: 0,
                            y: 0,
                            width: 3,
                            height: 4,
                        };
                        b.pass(
                            1,
                            multi.then_some(2),
                            None,
                            vec![
                                Command::SetViewport(viewport),
                                Command::SetScissor(scissor),
                                draw(3),
                            ],
                        );
                        b.read(if multi { 2 } else { 1 });
                        b.c(Command::Destroy(Kind::RenderPipeline, b.h(0)));
                    },
                );
            }
        }
    }
    // A pipeline alone, before any texture of its format exists.
    for format in COLOR_FORMATS {
        add(format!("pipeline only {format:?}"), false, &|b| {
            b.shader(COLOR);
            b.layout(vec![]);
            let c = BlendComponent {
                src: BlendFactor::One,
                dst: BlendFactor::One,
                operation: BlendOp::Add,
            };
            let blend = Some(BlendState {
                color: c.clone(),
                alpha: c,
            });
            b.pipeline(
                "tri",
                "paint",
                vec![ColorTarget {
                    blend,
                    ..target(format)
                }],
                None,
                vec![],
                SampleCount::Four,
            );
        });
    }
    // Depth attachments at every sample count.
    for samples in SAMPLES {
        add(format!("depth {samples:?}"), false, &|b| {
            let multi = samples != SampleCount::One;
            let usage = if multi {
                TextureUsage::RENDER_ATTACHMENT
            } else {
                ATTACHMENT
            };
            b.texture(1, Format::Rgba8Unorm, samples, usage, SIZE, 0);
            b.texture(
                2,
                Format::Depth32Float,
                samples,
                TextureUsage::RENDER_ATTACHMENT,
                SIZE,
                0,
            );
            if multi {
                b.texture(3, Format::Rgba8Unorm, SampleCount::One, ATTACHMENT, SIZE, 0);
            }
            b.shader(COLOR);
            b.layout(vec![]);
            let depth = DepthState {
                format: Format::Depth32Float,
                write: true,
                compare: Compare::GreaterEqual,
                stencil: StencilState::default(),
                bias_constant: 0,
                bias_slope: Scalar::new(0.),
            };
            b.pipeline(
                "tri",
                "paint",
                vec![target(Format::Rgba8Unorm)],
                Some(depth),
                vec![],
                samples,
            );
            b.pass(1, multi.then_some(3), Some(2), vec![draw(3)]);
            b.read(if multi { 3 } else { 1 });
        });
    }
    // Every vertex format, drawn directly, indexed by each index format, and indirectly.
    for format in VERTEX_FORMATS {
        for how in [
            "direct",
            "indexed u16",
            "indexed u32",
            "indirect",
            "indexed indirect u32",
        ] {
            add(format!("vertex {format:?} {how}"), false, &|b| {
                vertex(b, format, how, 0, 0)
            });
        }
    }
    // The same indirect draws with a bound instance-step slot, which bounds the instance count
    // a validator can compute where the cases above leave it unbounded.
    for how in [
        "indirect, instance slot",
        "indexed indirect u32, instance slot",
    ] {
        add(format!("vertex Float32 {how}"), false, &|b| {
            vertex(b, VertexFormat::Float32, how, 0, 0)
        });
    }
    // A slice after a sentinel vertex, fetched by the GPU from index zero and base vertex -1.
    add("vertex slice prefix sentinel".into(), false, &|b| {
        vertex(b, VertexFormat::Float32x4, "indexed u16", 16, -1)
    });
    add("vertex slice prefix".into(), false, &|b| {
        vertex(b, VertexFormat::Float32x4, "indexed u16", 16, 0)
    });
    add("vertex attribute unaligned".into(), false, &|b| {
        vertex(b, VertexFormat::Float32x4, "direct", 2, 0)
    });
    // Sampling every sampleable format through each filter.
    for format in COLOR_FORMATS.into_iter().chain([Format::Depth32Float]) {
        for filter in [Filter::Nearest, Filter::Linear] {
            add(format!("sample {format:?} {filter:?}"), false, &|b| {
                sample(b, format, filter, None)
            });
        }
    }
    add(SHADOW_FRAME.into(), false, &|b| {
        sample(b, Format::Depth32Float, Filter::Linear, Some(Compare::Less))
    });
    add("mip levels".into(), false, &|b| {
        let desc = TextureDesc {
            size: Size {
                width: 4,
                height: 4,
            },
            format: Format::Rgba8Unorm,
            usage: TextureUsage(
                TextureUsage::TEXTURE_BINDING.0
                    | TextureUsage::COPY_DST.0
                    | TextureUsage::COPY_SRC.0,
            ),
            samples: SampleCount::One,
            layers: 0,
        };
        b.c(Command::CreateMipTexture(b.h(1), desc, 3));
        let bytes = b.put(&[200; 16]);
        let region = Rect {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
        };
        b.c(Command::WriteTextureMip(b.h(1), region, bytes, 8, 0, 1));
        b.read(1);
    });
    add("shared presentation".into(), false, &|b| {
        let usage = TextureUsage(ATTACHMENT.0 | TextureUsage::TEXTURE_BINDING.0);
        b.texture(1, Format::Rgba8Unorm, SampleCount::One, usage, SIZE, 0);
        b.shader(COLOR);
        b.layout(vec![]);
        b.pipeline(
            "tri",
            "paint",
            vec![target(Format::Rgba8Unorm)],
            None,
            vec![],
            SampleCount::One,
        );
        b.pass(1, None, None, vec![draw(3)]);
        b.c(Command::Present {
            target: PresentTarget::SharedTexture(b.h(1)),
        });
    });
    // Limits a model narrows.
    add("texture wider than 4096".into(), false, &|b| {
        b.texture(
            1,
            Format::R8Unorm,
            SampleCount::One,
            ATTACHMENT,
            (8192, 1),
            0,
        );
    });
    add("texture over 2 GiB".into(), true, &|b| {
        let usage = TextureUsage(TextureUsage::TEXTURE_BINDING.0 | TextureUsage::COPY_DST.0);
        b.texture(
            1,
            Format::Rgba16Float,
            SampleCount::One,
            usage,
            (4096, 4096),
            17,
        );
    });
    add("five fragment storage buffers".into(), false, &|b| {
        let entries = (0..5)
            .map(|binding| BindingLayout {
                binding,
                visibility: Stages::Fragment,
                kind: BindingKind::StorageRead,
            })
            .collect();
        b.layout(entries);
    });
    add("uniform binding of 64 KiB".into(), false, &|b| {
        b.c(Command::CreateBuffer(
            b.h(1),
            BufferDesc {
                size: 65536,
                usage: BufferUsage::UNIFORM,
            },
        ));
        b.c(Command::CreateBindGroupLayout(
            b.h(0),
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::Fragment,
                kind: BindingKind::Uniform,
            }],
        ));
        let resource = BindingResource::Buffer(b.h(1), 0, 65536);
        b.c(Command::CreateBindGroup(
            b.h(0),
            b.h(0),
            vec![Binding {
                binding: 0,
                resource,
            }],
        ));
    });
    add("five color targets".into(), false, &|b| {
        b.texture(1, Format::Rgba8Unorm, SampleCount::One, ATTACHMENT, SIZE, 0);
        b.shader(COLOR);
        b.layout(vec![]);
        let mut targets = vec![target(Format::Rgba8Unorm)];
        targets.extend((0..4).map(|_| ColorTarget {
            write_mask: 0,
            ..target(Format::Rgba8Unorm)
        }));
        b.pipeline("tri", "paint", targets, None, vec![], SampleCount::One);
    });
    add("fragment output at location 5".into(), false, &|b| {
        b.texture(1, Format::Rgba8Unorm, SampleCount::One, ATTACHMENT, SIZE, 0);
        b.shader(COLOR);
        b.layout(vec![]);
        b.pipeline(
            "tri",
            "far",
            vec![target(Format::Rgba8Unorm)],
            None,
            vec![],
            SampleCount::One,
        );
        b.pass(1, None, None, vec![draw(3)]);
        b.read(1);
    });
    add(
        "fragment input the vertex entry does not write".into(),
        false,
        &|b| {
            b.shader(COLOR);
            b.layout(vec![]);
            b.pipeline(
                "tri",
                "reads_one",
                vec![target(Format::Rgba8Unorm)],
                None,
                vec![],
                SampleCount::One,
            );
        },
    );
    out
}

/// A triangle whose color is vertex attribute 0 of `format`, bound at `offset` (a sentinel
/// vertex before it when the offset is a whole stride).
fn vertex(b: &mut B, format: VertexFormat, how: &str, offset: u64, base_vertex: i32) {
    let (width, wgsl, entry, fragment) = match format {
        VertexFormat::Float32 => (4, COLOR, "fetch", "paint"),
        VertexFormat::Float32x2 => (8, COLOR, "fetch", "paint"),
        VertexFormat::Float32x3 => (12, COLOR, "fetch", "paint"),
        VertexFormat::Float32x4 => (16, COLOR, "fetch", "paint"),
        VertexFormat::Uint32 => (4, UINT, "fetch_uint", "paint_uint"),
        VertexFormat::Unorm8x4 => (4, COLOR, "fetch", "paint"),
    };
    let stride: u32 = if !offset.is_multiple_of(4) {
        width + 4
    } else {
        width
    };
    let mut data = Vec::new();
    for v in 0..4u32 {
        for c in 0..stride / 4 {
            let value = if format == VertexFormat::Uint32 || format == VertexFormat::Unorm8x4 {
                0x0040_80c0u32.rotate_left(v * 8 + c)
            } else {
                (0.25 * (1 + (v + c) % 3) as f32).to_bits()
            };
            data.extend_from_slice(&value.to_le_bytes());
        }
    }
    if offset != 0 && offset.is_multiple_of(4) {
        data[..offset as usize].fill(0xff);
    }
    b.texture(1, Format::Rgba8Unorm, SampleCount::One, ATTACHMENT, SIZE, 0);
    let size = data.len() as u64;
    let usage = BufferUsage(BufferUsage::VERTEX.0 | BufferUsage::COPY_DST.0);
    b.c(Command::CreateBuffer(b.h(1), BufferDesc { size, usage }));
    let bytes = b.put(&data);
    b.c(Command::WriteBuffer {
        buffer: b.h(1),
        offset: 0,
        bytes,
    });
    b.shader(wgsl);
    b.layout(vec![]);
    let attribute_offset = if !offset.is_multiple_of(4) { offset } else { 0 };
    let layout = VertexLayout {
        stride: stride.into(),
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format,
            offset: attribute_offset,
            location: 0,
        }],
    };
    let mut layouts = vec![layout];
    let slice = if offset.is_multiple_of(4) { offset } else { 0 };
    let mut draws = vec![Command::SetVertexBuffer(0, b.h(1), slice, size - slice)];
    let (how, instance_slot) = match how.strip_suffix(", instance slot") {
        Some(how) => (how, true),
        None => (how, false),
    };
    if instance_slot {
        // No attribute reads the slot; its stride alone bounds the instances it can serve.
        layouts.push(VertexLayout {
            stride: 4,
            step: VertexStep::Instance,
            attributes: vec![],
        });
        draws.push(Command::SetVertexBuffer(1, b.h(1), 0, size));
    }
    b.pipeline(
        entry,
        fragment,
        vec![target(Format::Rgba8Unorm)],
        None,
        layouts,
        SampleCount::One,
    );
    let wide = how.ends_with("u32");
    if how.starts_with("indexed") {
        let indices: Vec<u8> = if wide {
            [0u32, 1, 2].iter().flat_map(|i| i.to_le_bytes()).collect()
        } else {
            [0u16, 1, 2, 0]
                .iter()
                .flat_map(|i| i.to_le_bytes())
                .collect()
        };
        let usage = BufferUsage(BufferUsage::INDEX.0 | BufferUsage::COPY_DST.0);
        b.c(Command::CreateBuffer(
            b.h(2),
            BufferDesc {
                size: indices.len() as u64,
                usage,
            },
        ));
        let bytes = b.put(&indices);
        b.c(Command::WriteBuffer {
            buffer: b.h(2),
            offset: 0,
            bytes,
        });
        let format = if wide {
            IndexFormat::Uint32
        } else {
            IndexFormat::Uint16
        };
        draws.push(Command::SetIndexBuffer(
            b.h(2),
            format,
            0,
            indices.len() as u64,
        ));
    }
    if how.contains("indirect") {
        let args: Vec<u8> = if how.starts_with("indexed") {
            [3u32, 1, 0, 0, 0]
                .iter()
                .flat_map(|i| i.to_le_bytes())
                .collect()
        } else {
            [3u32, 1, 0, 0]
                .iter()
                .flat_map(|i| i.to_le_bytes())
                .collect()
        };
        let usage = BufferUsage(BufferUsage::INDIRECT.0 | BufferUsage::COPY_DST.0);
        b.c(Command::CreateBuffer(
            b.h(3),
            BufferDesc {
                size: args.len() as u64,
                usage,
            },
        ));
        let bytes = b.put(&args);
        b.c(Command::WriteBuffer {
            buffer: b.h(3),
            offset: 0,
            bytes,
        });
        draws.push(if how.starts_with("indexed") {
            Command::DrawIndexedIndirect(b.h(3), 0)
        } else {
            Command::DrawIndirect(b.h(3), 0)
        });
    } else if how.starts_with("indexed") {
        draws.push(Command::DrawIndexed(
            Span { start: 0, end: 3 },
            base_vertex,
            Span { start: 0, end: 1 },
        ));
    } else {
        draws.push(draw(3));
    }
    b.pass(1, None, None, draws);
    b.read(1);
}

/// A texture of `format` sampled through a sampler filtering with `filter`.
fn sample(b: &mut B, format: Format, filter: Filter, compare: Option<Compare>) {
    let depth = format == Format::Depth32Float;
    b.texture(1, Format::Rgba8Unorm, SampleCount::One, ATTACHMENT, SIZE, 0);
    if depth {
        let usage =
            TextureUsage(TextureUsage::TEXTURE_BINDING.0 | TextureUsage::RENDER_ATTACHMENT.0);
        b.texture(2, format, SampleCount::One, usage, SIZE, 0);
        b.c(Command::BeginRenderPass(PassDesc {
            colors: vec![],
            depth: Some(DepthAttachment {
                view: b.h(2),
                load: DepthLoad::Clear(Scalar::new(0.75)),
                store: Store::Store,
            }),
            reads: vec![],
            pass: 0,
        }));
        b.c(Command::EndRenderPass);
    } else {
        let usage = TextureUsage(TextureUsage::TEXTURE_BINDING.0 | TextureUsage::COPY_DST.0);
        b.texture(2, format, SampleCount::One, usage, SIZE, 0);
        let pixel = format.bytes_per_pixel();
        let data: Vec<u8> = (0..16 * pixel)
            .map(|i| {
                (i * 37 % 251) as u8
                    & if format == Format::Rgba16Float {
                        0x3b
                    } else {
                        0xff
                    }
            })
            .collect();
        let bytes = b.put(&data);
        let region = Rect {
            x: 0,
            y: 0,
            width: 4,
            height: 4,
        };
        b.c(Command::WriteTexture(b.h(2), region, bytes, 4 * pixel, 0));
    }
    let desc = SamplerDesc {
        address: AddressMode::ClampToEdge,
        mag: filter,
        min: filter,
        mipmap: Filter::Nearest,
        compare,
    };
    b.c(Command::CreateSampler(b.h(1), desc));
    let kind = if depth {
        BindingKind::DepthTexture
    } else {
        BindingKind::Texture
    };
    b.layout(vec![
        BindingLayout {
            binding: 0,
            visibility: Stages::Fragment,
            kind,
        },
        BindingLayout {
            binding: 1,
            visibility: Stages::Fragment,
            kind: if compare.is_some() {
                BindingKind::ComparisonSampler
            } else {
                BindingKind::Sampler
            },
        },
    ]);
    b.c(Command::CreateBindGroup(
        b.h(0),
        b.h(0),
        vec![
            Binding {
                binding: 0,
                resource: BindingResource::Texture(b.h(2)),
            },
            Binding {
                binding: 1,
                resource: BindingResource::Sampler(b.h(1)),
            },
        ],
    ));
    let (wgsl, vertex, fragment) = if compare.is_some() {
        (COMPARE_DEPTH, "cover_shadow", "shadow")
    } else if depth {
        (SAMPLE_DEPTH, "cover_depth", "sampled_depth")
    } else {
        (SAMPLE, "cover", "sampled")
    };
    b.shader(wgsl);
    b.pipeline(
        vertex,
        fragment,
        vec![target(Format::Rgba8Unorm)],
        None,
        vec![],
        SampleCount::One,
    );
    b.pass_reading(
        1,
        None,
        None,
        vec![2],
        vec![Command::SetBindGroup(0, b.h(0)), draw(3)],
    );
    b.read(1);
}
