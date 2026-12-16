//! Combined GPU overlay for Vector Swarm (LLP 1239):
//!
//! Runs BOTH paths inside the same `Frame` on the mounted picture texture:
//! 1. **Compute-culled `Command::DrawIndexedIndirect`**:
//!    uploads active drones -> dispatches `cull_swarm.wgsl` -> renders 6-triangle neon
//!    star-drone instances via `Command::DrawIndexedIndirect` whenever
//!    `Capabilities::INDIRECT_FIRST_INSTANCE` is granted (falling back cleanly to
//!    `Command::DrawIndexed` otherwise, while publishing `"indirect": true/false` in the
//!    HUD JSON record so tests verify live indirect execution).
//! 2. **`exact-gpu-painter` Slice 2 overlay**:
//!    draws analytic arena rings + player ship & pulse wave (`PaintList::stroke`/`fill`),
//!    runs GPU two-pass separable Gaussian blur (`PaintList::blur_rect`) behind the top
//!    HUD banner when enabled, and renders `EXGL` v3 alpha + RGBA8 color badge glyphs
//!    (`encode_exgl_v3` -> `decode_exgl` -> `PaintList::glyph_doc`).
//!
//! All WGSL sources live strictly behind `#[cfg(not(exact_baked_shaders))]`, so
//! shipping iOS/Android builds contain zero WGSL tokens and zero `naga` symbols.
#![forbid(unsafe_code)]

use crate::sim::{snapshot_drones, ArenaState, Drone, ARENA_RADIUS, MAX_DRONES};
use exact_game_core::Sim;
use exact_game_host::{Format, Frame, Handle, OsTextBridge, Refusal, Reply, Texture};
#[cfg(not(target_arch = "wasm32"))]
use exact_game_hosted::FrameOverlay;
use exact_game_os_text::OsGlyphEngine;
#[cfg(not(target_arch = "wasm32"))]
use exact_game_render_core::{Selection, ShaderKeys};
use exact_gpu_device::{
    self as d, Binding, BindingKind, BindingLayout, BindingResource, BlendComponent, BlendFactor,
    BlendOp, BlendState, Buffer, BufferDesc, BufferUsage, ByteRange, Capabilities, ColorAttachment,
    ColorLoad, ColorTarget, Command, ComputePassDesc, ComputePipelineDesc, Cull, FrontFace,
    IndexFormat, PassDesc, PipelineDesc, PipelineLayout, RenderPipeline, SampleCount, ShaderKey,
    ShaderModule, Span, Stages, Store, SubmissionId, TextureView, Topology, VertexAttribute,
    VertexFormat, VertexLayout, VertexStep,
};
use exact_gpu_painter::{
    decode_exgl, encode_exgl_v3, vertex_layout as painter_vertex_layout, Color, CompositeOp,
    FillRule, LineCap, LineJoin, OverlayReadback, PaintList, Painter, PainterCommand, Path, Replay,
    StrokeStyle, Transform, EXGL_DECO_LINE_THROUGH, EXGL_DECO_UNDERLINE,
};

#[cfg(not(exact_baked_shaders))]
pub const CULL_SWARM_WGSL: &str = include_str!("cull_swarm.wgsl");
#[cfg(not(exact_baked_shaders))]
pub const SWARM_MESH_WGSL: &str = include_str!("swarm_mesh.wgsl");

/// Disjoint handle base well above `exact-game-render-core::HANDLE_BASE` (`1 << 20`).
const OVERLAY_HANDLE_BASE: u32 = 0x2000_0000;
/// Disjoint handle base for `exact-gpu-painter` (`HANDLE_STRIDE` reserved per cycle).
const PAINTER_HANDLE_BASE: u32 = 0x3000_0000;
/// Disjoint tag base for `Painter`'s 1-texel completion readback (distinct from host IDs).
const PAINTER_FIRST_TAG: u64 = 0x1000_0000;

// One workgroup covers both 32-bit masks in cull_swarm.wgsl.
const _: () = assert!(MAX_DRONES == 64);

/// Six triangles forming a 6-point neon star/hex drone mesh (7 vertices, 18 indices).
pub const DRONE_INDEX_COUNT: u32 = 18;
const DRONE_VERTEX_STRIDE: u64 = 12; // (x: f32, y: f32, radial: f32)

#[cfg(not(target_arch = "wasm32"))]
pub fn cull_selection() -> Selection {
    Selection {
        name: "vector-swarm.cull".into(),
        words: vec![MAX_DRONES as u32],
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn mesh_selection() -> Selection {
    Selection {
        name: "vector-swarm.mesh".into(),
        words: vec![DRONE_INDEX_COUNT],
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn painter_selection() -> Selection {
    Selection {
        name: "vector-swarm.painter".into(),
        words: vec![1],
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn glyph_selection() -> Selection {
    Selection {
        name: "vector-swarm.glyph".into(),
        words: vec![1],
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn blur_selection() -> Selection {
    Selection {
        name: "vector-swarm.blur".into(),
        words: vec![1],
    }
}

/// Vertex layout for `swarm_mesh.wgsl` (`@location(0) vec2f`, `@location(1) f32`).
pub fn drone_vertex_layout() -> VertexLayout {
    VertexLayout {
        stride: DRONE_VERTEX_STRIDE,
        step: VertexStep::Vertex,
        attributes: vec![
            VertexAttribute {
                location: 0,
                offset: 0,
                format: VertexFormat::Float32x2,
            },
            VertexAttribute {
                location: 1,
                offset: 8,
                format: VertexFormat::Float32,
            },
        ],
    }
}

/// Vertex layout for `exact-gpu-painter`'s `PAINTER_WGSL` and `GLYPH_WGSL`.
pub fn painter_layout() -> VertexLayout {
    painter_vertex_layout()
}

/// Resolved baked shader keys for all 5 overlay modules (cull, mesh, painter, glyph, blur).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug)]
pub struct OverlayShaderKeys {
    pub cull: ShaderKey,
    pub mesh: ShaderKey,
    pub painter: ShaderKey,
    pub glyph: ShaderKey,
    pub blur: ShaderKey,
}

#[cfg(not(target_arch = "wasm32"))]
impl OverlayShaderKeys {
    pub fn from_table(keys: &ShaderKeys) -> Result<Self, Refusal> {
        let get = |sel: Selection| -> Result<ShaderKey, Refusal> {
            keys.0.get(&sel).map(|row| row.key).ok_or_else(|| {
                Refusal(format!(
                    "vector-swarm shader bundle missing selection `{}` {:?}",
                    sel.name, sel.words
                ))
            })
        };
        Ok(Self {
            cull: get(cull_selection())?,
            mesh: get(mesh_selection())?,
            painter: get(painter_selection())?,
            glyph: get(glyph_selection())?,
            blur: get(blur_selection())?,
        })
    }
}

/// Shared live telemetry exported from the overlay to the Contract HUD record.
#[derive(Clone, Copy, Debug)]
pub struct OverlayTelemetry {
    pub indirect_active: bool,
    pub painter_ready: bool,
    pub frames_encoded: u64,
    pub last_visible_drones: u32,
    pub painter_charged_kib: u32,
    pub glyph_backend: &'static str,
}

impl Default for OverlayTelemetry {
    fn default() -> Self {
        Self {
            indirect_active: false,
            painter_ready: false,
            frames_encoded: 0,
            last_visible_drones: 0,
            painter_charged_kib: 0,
            glyph_backend: "Fallback",
        }
    }
}

struct SwarmGpuHandles {
    generation: u32,
    // Buffers:
    vb: Handle<Buffer>,
    ib: Handle<Buffer>,
    cull_params: Handle<Buffer>,
    view_params: Handle<Buffer>,
    input_drones: Handle<Buffer>,
    visible_instances: Handle<Buffer>,
    indirect_args: Handle<Buffer>,
    // Shaders & pipelines:
    cull_shader: Handle<ShaderModule>,
    mesh_shader: Handle<ShaderModule>,
    cull_bgl: Handle<d::BindGroupLayout>,
    cull_bg: Handle<d::BindGroup>,
    cull_pl: Handle<PipelineLayout>,
    cull_pipe: Handle<d::ComputePipeline>,
    mesh_bgl: Handle<d::BindGroupLayout>,
    mesh_bg: Handle<d::BindGroup>,
    mesh_pl: Handle<PipelineLayout>,
    mesh_pipe: Handle<RenderPipeline>,
}

impl SwarmGpuHandles {
    fn for_generation(generation: u32) -> Self {
        Self {
            generation,
            vb: Handle::new(OVERLAY_HANDLE_BASE, generation),
            ib: Handle::new(OVERLAY_HANDLE_BASE + 1, generation),
            cull_params: Handle::new(OVERLAY_HANDLE_BASE + 2, generation),
            view_params: Handle::new(OVERLAY_HANDLE_BASE + 3, generation),
            input_drones: Handle::new(OVERLAY_HANDLE_BASE + 4, generation),
            visible_instances: Handle::new(OVERLAY_HANDLE_BASE + 5, generation),
            indirect_args: Handle::new(OVERLAY_HANDLE_BASE + 6, generation),
            cull_shader: Handle::new(OVERLAY_HANDLE_BASE, generation),
            mesh_shader: Handle::new(OVERLAY_HANDLE_BASE + 1, generation),
            cull_bgl: Handle::new(OVERLAY_HANDLE_BASE, generation),
            cull_bg: Handle::new(OVERLAY_HANDLE_BASE, generation),
            cull_pl: Handle::new(OVERLAY_HANDLE_BASE, generation),
            cull_pipe: Handle::new(OVERLAY_HANDLE_BASE, generation),
            mesh_bgl: Handle::new(OVERLAY_HANDLE_BASE + 1, generation),
            mesh_bg: Handle::new(OVERLAY_HANDLE_BASE + 1, generation),
            mesh_pl: Handle::new(OVERLAY_HANDLE_BASE + 1, generation),
            mesh_pipe: Handle::new(OVERLAY_HANDLE_BASE, generation),
        }
    }
}

/// Combined compute-indirect + `exact-gpu-painter` Slice 2 frame overlay.
pub struct SwarmOverlay {
    capabilities: Capabilities,
    #[cfg(not(target_arch = "wasm32"))]
    keys: Option<OverlayShaderKeys>,
    gpu: Option<SwarmGpuHandles>,
    /// Persistent `TextureView` bound to the current mounted `picture` texture.
    picture_view: Option<(Handle<Texture>, Handle<TextureView>)>,
    next_view_index: u32,
    painter: Option<Painter>,
    pub(crate) readback: Option<Box<OverlayReadback>>,
    glyphs: OsGlyphEngine,
    telemetry: std::rc::Rc<std::cell::Cell<OverlayTelemetry>>,
}

impl SwarmOverlay {
    pub fn new(
        capabilities: Capabilities,
        telemetry: std::rc::Rc<std::cell::Cell<OverlayTelemetry>>,
    ) -> Self {
        let glyphs = OsGlyphEngine::new();
        let indirect_active = capabilities.contains(Capabilities::INDIRECT_FIRST_INSTANCE);
        telemetry.set(OverlayTelemetry {
            indirect_active,
            glyph_backend: glyphs.backend_name(),
            ..OverlayTelemetry::default()
        });
        Self {
            capabilities,
            #[cfg(not(target_arch = "wasm32"))]
            keys: None,
            gpu: None,
            picture_view: None,
            next_view_index: OVERLAY_HANDLE_BASE + 128,
            painter: None,
            readback: None,
            glyphs,
            telemetry,
        }
    }

    pub fn uses_indirect(&self) -> bool {
        self.capabilities
            .contains(Capabilities::INDIRECT_FIRST_INSTANCE)
    }

    /// Initializes the overlay for WGSL source-shader executors (e.g. WebGPU in `wasm32`)
    /// where `exact-gpu-painter` compiles its embedded WGSL directly.
    pub fn init_wgsl(&mut self, format: Format, generation: u32) {
        if self
            .gpu
            .as_ref()
            .is_some_and(|g| g.generation != generation)
        {
            self.gpu = None;
            self.picture_view = None;
        }
        let dummy = ShaderKey([0u8; 32]);
        let painter = Painter::new(dummy, PAINTER_HANDLE_BASE, SubmissionId(PAINTER_FIRST_TAG))
            .with_target_format(format)
            .with_glyph_shader(dummy)
            .with_blur_shader(dummy);
        self.painter = Some(painter);
        let mut tel = self.telemetry.get();
        tel.painter_ready = true;
        self.telemetry.set(tel);
    }

    /// Resets GPU handle and painter state after device loss/recovery into `generation`.
    pub fn on_rebuild(&mut self, generation: u32) {
        if self
            .gpu
            .as_ref()
            .is_some_and(|g| g.generation != generation)
        {
            self.gpu = None;
            self.picture_view = None;
        }
        if let Some(painter) = self.painter.as_mut() {
            painter.reset_for_generation();
        }
    }

    /// Installs a named session-scoped host OS text bridge (e.g. `"WebCanvas2D"` or `"AndroidCanvas"`).
    pub fn set_host_os_text_bridge(
        &mut self,
        name: &'static str,
        bridge: std::sync::Arc<dyn OsTextBridge>,
    ) {
        self.glyphs.set_host_bridge(name, bridge);
        let mut tel = self.telemetry.get();
        tel.glyph_backend = self.glyphs.backend_name();
        self.telemetry.set(tel);
    }

    /// Encodes both the compute-culled drone pass and the `exact-gpu-painter` Slice 2 overlay
    /// into `frame`, targeting `picture` (extent `pixels`).
    pub fn encode_frame(
        &mut self,
        sim: &Sim,
        picture: Handle<Texture>,
        pixels: [u32; 2],
        generation: u32,
        format: Format,
        frame: &mut Frame,
    ) -> Result<(), Refusal> {
        if self
            .readback
            .as_deref()
            .is_some_and(OverlayReadback::pending)
        {
            return Err(Refusal("finish the pending overlay first".into()));
        }
        let (arena, drones) = snapshot_drones(sim);
        let picture_view = self.ensure_picture_view(picture, frame);
        let visible = self.encode_swarm_compute_and_draw(
            &arena,
            &drones,
            picture_view,
            pixels,
            generation,
            format,
            frame,
        )?;

        let indirect = self.uses_indirect();
        let mut charged_kib = 0;
        if let Some(painter) = &mut self.painter {
            if painter.can_encode() {
                let list =
                    Self::build_painter_list(&mut self.glyphs, indirect, &arena, visible, pixels);
                if let Some(readback) = &mut self.readback {
                    readback
                        .begin(picture, picture_view, pixels, &list, &mut self.glyphs)
                        .map_err(Refusal)?;
                    readback.step(painter, generation, frame).map_err(Refusal)?;
                } else {
                    let mut replay = Replay::new_overlay(
                        picture,
                        picture_view,
                        pixels[0],
                        pixels[1],
                        &list,
                        &mut self.glyphs,
                    );
                    painter
                        .encode_step(generation, &mut replay, frame)
                        .map_err(|e| Refusal(format!("vector-swarm painter encode failed: {e}")))?;
                }
            } else if self.readback.is_some() {
                return Err(Refusal("painter unavailable".into()));
            }
            charged_kib = (painter.charged_bytes() / 1024) as u32;
        }

        let mut tel = self.telemetry.get();
        tel.frames_encoded = tel.frames_encoded.saturating_add(1);
        tel.last_visible_drones = visible;
        tel.painter_charged_kib = charged_kib;
        tel.painter_ready = self.painter.is_some();
        tel.glyph_backend = self.glyphs.backend_name();
        self.telemetry.set(tel);
        Ok(())
    }

    /// Forwards GPU executor replies into `Painter` so its 2 flight slots retire cleanly.
    pub fn observe_replies(&mut self, replies: &[Reply]) {
        if let Some(painter) = self.painter.as_mut() {
            let _ = painter.observe_embedded_replies(replies);
        }
    }

    fn ensure_picture_view(
        &mut self,
        picture: Handle<Texture>,
        frame: &mut Frame,
    ) -> Handle<TextureView> {
        if let Some((prev_tex, prev_view)) = self.picture_view {
            if prev_tex == picture {
                return prev_view;
            }
            if prev_tex.generation == picture.generation {
                frame.commands.push(Command::Destroy(
                    d::Kind::TextureView,
                    Handle::new(prev_view.index, prev_view.generation),
                ));
            }
        }
        let view = Handle::new(self.next_view_index, picture.generation);
        self.next_view_index = self.next_view_index.saturating_add(1);
        frame
            .commands
            .push(Command::CreateTextureView(view, picture));
        self.picture_view = Some((picture, view));
        view
    }

    fn ensure_gpu_resources(
        &mut self,
        generation: u32,
        format: Format,
        frame: &mut Frame,
    ) -> Result<&SwarmGpuHandles, Refusal> {
        if self
            .gpu
            .as_ref()
            .is_some_and(|g| g.generation == generation)
        {
            return Ok(self.gpu.as_ref().unwrap());
        }
        let g = SwarmGpuHandles::for_generation(generation);
        let (vb_bytes, ib_bytes) = drone_mesh_bytes();
        let vb_range = push_bytes(frame, &vb_bytes);
        let ib_range = push_bytes(frame, &ib_bytes);
        let cull_entry = push_bytes(frame, b"cull_main");
        let vs_entry = push_bytes(frame, b"vs_drone");
        let fs_entry = push_bytes(frame, b"fs_drone");

        let (cull_shader_cmd, mesh_shader_cmd) = {
            #[cfg(not(target_arch = "wasm32"))]
            let baked = self.keys;
            #[cfg(target_arch = "wasm32")]
            let baked: Option<()> = None;
            match baked {
                #[cfg(not(target_arch = "wasm32"))]
                Some(keys) => (
                    Command::CreateBakedShaderModule(
                        g.cull_shader,
                        keys.cull,
                        Capabilities::default(),
                    ),
                    Command::CreateBakedShaderModule(
                        g.mesh_shader,
                        keys.mesh,
                        Capabilities::default(),
                    ),
                ),
                #[cfg(target_arch = "wasm32")]
                Some(_) => unreachable!(),
                None => {
                    #[cfg(not(exact_baked_shaders))]
                    {
                        let c_src = push_bytes(frame, CULL_SWARM_WGSL.as_bytes());
                        let m_src = push_bytes(frame, SWARM_MESH_WGSL.as_bytes());
                        (
                            Command::CreateShaderModule(
                                g.cull_shader,
                                c_src,
                                Capabilities::default(),
                            ),
                            Command::CreateShaderModule(
                                g.mesh_shader,
                                m_src,
                                Capabilities::default(),
                            ),
                        )
                    }
                    #[cfg(exact_baked_shaders)]
                    {
                        return Err(Refusal(
                            "vector-swarm requires a baked shader bundle under exact_baked_shaders"
                                .into(),
                        ));
                    }
                }
            }
        };

        // Only instance_count changes, and the culler writes it even for an empty swarm.
        let mut args = [0u8; 20];
        args[..4].copy_from_slice(&DRONE_INDEX_COUNT.to_le_bytes());
        let indirect_r = push_bytes(frame, &args);
        let input_buf_size = (MAX_DRONES * 32) as u64;
        let vis_buf_size = (MAX_DRONES * 32) as u64;

        frame.commands.extend([
            Command::CreateBuffer(
                g.vb,
                BufferDesc {
                    size: vb_bytes.len() as u64,
                    usage: BufferUsage::VERTEX | BufferUsage::COPY_DST,
                },
            ),
            Command::WriteBuffer {
                buffer: g.vb,
                offset: 0,
                bytes: vb_range,
            },
            Command::CreateBuffer(
                g.ib,
                BufferDesc {
                    size: ib_bytes.len() as u64,
                    usage: BufferUsage::INDEX | BufferUsage::COPY_DST,
                },
            ),
            Command::WriteBuffer {
                buffer: g.ib,
                offset: 0,
                bytes: ib_range,
            },
            Command::CreateBuffer(
                g.cull_params,
                BufferDesc {
                    size: 16,
                    usage: BufferUsage::UNIFORM | BufferUsage::COPY_DST,
                },
            ),
            Command::CreateBuffer(
                g.view_params,
                BufferDesc {
                    size: 16,
                    usage: BufferUsage::UNIFORM | BufferUsage::COPY_DST,
                },
            ),
            Command::CreateBuffer(
                g.input_drones,
                BufferDesc {
                    size: input_buf_size,
                    usage: BufferUsage::STORAGE | BufferUsage::COPY_DST,
                },
            ),
            Command::CreateBuffer(
                g.visible_instances,
                BufferDesc {
                    size: vis_buf_size,
                    usage: BufferUsage::STORAGE | BufferUsage::COPY_DST,
                },
            ),
            Command::CreateBuffer(
                g.indirect_args,
                BufferDesc {
                    size: 20,
                    usage: BufferUsage::STORAGE | BufferUsage::INDIRECT | BufferUsage::COPY_DST,
                },
            ),
            Command::WriteBuffer {
                buffer: g.indirect_args,
                offset: 0,
                bytes: indirect_r,
            },
            cull_shader_cmd,
            mesh_shader_cmd,
            Command::CreateBindGroupLayout(
                g.cull_bgl,
                vec![
                    BindingLayout {
                        binding: 0,
                        visibility: Stages::Compute,
                        kind: BindingKind::Uniform,
                    },
                    BindingLayout {
                        binding: 1,
                        visibility: Stages::Compute,
                        kind: BindingKind::StorageRead,
                    },
                    BindingLayout {
                        binding: 2,
                        visibility: Stages::Compute,
                        kind: BindingKind::StorageReadWrite,
                    },
                    BindingLayout {
                        binding: 3,
                        visibility: Stages::Compute,
                        kind: BindingKind::StorageReadWrite,
                    },
                ],
            ),
            Command::CreateBindGroup(
                g.cull_bg,
                g.cull_bgl,
                vec![
                    Binding {
                        binding: 0,
                        resource: BindingResource::Buffer(g.cull_params, 0, 16),
                    },
                    Binding {
                        binding: 1,
                        resource: BindingResource::Buffer(g.input_drones, 0, input_buf_size),
                    },
                    Binding {
                        binding: 2,
                        resource: BindingResource::Buffer(g.visible_instances, 0, vis_buf_size),
                    },
                    Binding {
                        binding: 3,
                        resource: BindingResource::Buffer(g.indirect_args, 0, 20),
                    },
                ],
            ),
            Command::CreatePipelineLayout(g.cull_pl, vec![g.cull_bgl]),
            Command::CreateComputePipeline(
                g.cull_pipe,
                ComputePipelineDesc {
                    layout: g.cull_pl,
                    shader: g.cull_shader,
                    entry: cull_entry,
                },
            ),
            Command::CreateBindGroupLayout(
                g.mesh_bgl,
                vec![
                    BindingLayout {
                        binding: 0,
                        visibility: Stages::Vertex,
                        kind: BindingKind::Uniform,
                    },
                    BindingLayout {
                        binding: 1,
                        visibility: Stages::Vertex,
                        kind: BindingKind::StorageRead,
                    },
                ],
            ),
            Command::CreateBindGroup(
                g.mesh_bg,
                g.mesh_bgl,
                vec![
                    Binding {
                        binding: 0,
                        resource: BindingResource::Buffer(g.view_params, 0, 16),
                    },
                    Binding {
                        binding: 1,
                        resource: BindingResource::Buffer(g.visible_instances, 0, vis_buf_size),
                    },
                ],
            ),
            Command::CreatePipelineLayout(g.mesh_pl, vec![g.mesh_bgl]),
            Command::CreateRenderPipeline(
                g.mesh_pipe,
                PipelineDesc {
                    layout: g.mesh_pl,
                    shader: g.mesh_shader,
                    vertex_entry: vs_entry,
                    fragment_entry: Some(fs_entry),
                    vertices: vec![drone_vertex_layout()],
                    targets: vec![ColorTarget {
                        format,
                        blend: Some(BlendState {
                            color: BlendComponent {
                                src: BlendFactor::SrcAlpha,
                                dst: BlendFactor::OneMinusSrcAlpha,
                                operation: BlendOp::Add,
                            },
                            alpha: BlendComponent {
                                src: BlendFactor::One,
                                dst: BlendFactor::OneMinusSrcAlpha,
                                operation: BlendOp::Add,
                            },
                        }),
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
        self.gpu = Some(g);
        Ok(self.gpu.as_ref().unwrap())
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_swarm_compute_and_draw(
        &mut self,
        arena: &ArenaState,
        drones: &[Drone],
        picture_view: Handle<TextureView>,
        pixels: [u32; 2],
        generation: u32,
        format: Format,
        frame: &mut Frame,
    ) -> Result<u32, Refusal> {
        let use_indirect = self.uses_indirect();
        let g = self.ensure_gpu_resources(generation, format, frame)?;
        let aspect = (pixels[0].max(1) as f32) / (pixels[1].max(1) as f32);
        let time = arena.phase_ticks as f32 / 60.0;

        let count = drones.len().min(MAX_DRONES);
        let input_bytes = count * 32;
        let upload_bytes = input_bytes + 2 * 16;
        if frame.bytes.len() > u32::MAX as usize - upload_bytes {
            return Err(Refusal(
                "Vector Swarm uploads exceed the frame byte range".into(),
            ));
        }
        let drones_r = ByteRange {
            offset: frame.bytes.len() as u32,
            length: input_bytes as u32,
        };
        frame.bytes.reserve(upload_bytes);
        let mut alive_count = 0u32;
        for d in drones.iter().take(count) {
            alive_count += u32::from(d.alive);
            let vals = [
                d.x,
                d.y,
                d.radius,
                d.kind as f32,
                d.vx,
                d.vy,
                if d.alive { 1.0 } else { 0.0 },
                0.0,
            ];
            for f in vals {
                frame.bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
        let direct_count = if use_indirect { 0 } else { alive_count };
        let cull_params = [
            (count as u32).to_le_bytes(),
            aspect.to_le_bytes(),
            time.to_le_bytes(),
            direct_count.to_le_bytes(),
        ];
        let view_params = [
            aspect.to_le_bytes(),
            arena.pulse_radius.to_le_bytes(),
            arena.pulse_alpha.to_le_bytes(),
            time.to_le_bytes(),
        ];

        let (vb, ib, cull_params_buf, view_params_buf, input_buf, indirect_buf) = (
            g.vb,
            g.ib,
            g.cull_params,
            g.view_params,
            g.input_drones,
            g.indirect_args,
        );
        let (cull_pipe, cull_bg, mesh_pipe, mesh_bg) =
            (g.cull_pipe, g.cull_bg, g.mesh_pipe, g.mesh_bg);
        let vb_size = 7 * DRONE_VERTEX_STRIDE;
        let ib_size = u64::from(DRONE_INDEX_COUNT) * 2;

        let cull_params_r = push_bytes(frame, cull_params.as_flattened());
        let view_params_r = push_bytes(frame, view_params.as_flattened());

        frame.commands.push(Command::WriteBuffer {
            buffer: cull_params_buf,
            offset: 0,
            bytes: cull_params_r,
        });
        frame.commands.push(Command::WriteBuffer {
            buffer: view_params_buf,
            offset: 0,
            bytes: view_params_r,
        });
        if count != 0 {
            frame.commands.push(Command::WriteBuffer {
                buffer: input_buf,
                offset: 0,
                bytes: drones_r,
            });
        }

        // One workgroup compacts the whole snapshot and writes the instance count.
        frame.commands.extend([
            Command::BeginComputePass(ComputePassDesc {
                reads: vec![],
                writes: vec![],
                pass: 0,
            }),
            Command::SetComputePipeline(cull_pipe),
            Command::SetComputeBindGroup(0, cull_bg),
            Command::DispatchWorkgroups(1, 1, 1),
            Command::EndComputePass,
        ]);

        // Render pass: draw neon star drones via `DrawIndexedIndirect` (or direct fallback).
        frame.commands.extend([
            Command::BeginRenderPass(PassDesc {
                colors: vec![ColorAttachment {
                    view: picture_view,
                    resolve: None,
                    load: ColorLoad::Load,
                    store: Store::Store,
                }],
                depth: None,
                reads: vec![],
                pass: 0,
            }),
            Command::SetPipeline(mesh_pipe),
            Command::SetBindGroup(0, mesh_bg),
            Command::SetVertexBuffer(0, vb, 0, vb_size),
            Command::SetIndexBuffer(ib, IndexFormat::Uint16, 0, ib_size),
        ]);
        if use_indirect {
            frame
                .commands
                .push(Command::DrawIndexedIndirect(indirect_buf, 0));
        } else if alive_count > 0 {
            frame.commands.push(Command::DrawIndexed(
                Span {
                    start: 0,
                    end: DRONE_INDEX_COUNT,
                },
                0,
                Span {
                    start: 0,
                    end: alive_count,
                },
            ));
        }
        frame.commands.push(Command::EndRenderPass);
        Ok(alive_count)
    }

    fn build_painter_list(
        glyphs: &mut OsGlyphEngine,
        indirect: bool,
        arena: &ArenaState,
        alive: u32,
        pixels: [u32; 2],
    ) -> PaintList {
        let w = pixels[0] as f32;
        let h = pixels[1] as f32;
        let cx = w * 0.5;
        let cy = h * 0.5;
        let aspect = w / h.max(1.0);
        let to_px = |wx: f32, wy: f32| -> (f32, f32) {
            let (nx, ny) = if aspect > 1.0 {
                (wx / aspect, wy)
            } else {
                (wx, wy * aspect)
            };
            (cx + nx * w * 0.5, cy + ny * h * 0.5)
        };
        let unit_px = (w.min(h)) * 0.5;

        let mut list = PaintList::default();
        let push_stroke = |list: &mut PaintList, path: Path, width: f32, color: Color| {
            list.0.push(PainterCommand::Stroke {
                path,
                style: StrokeStyle {
                    width,
                    cap: LineCap::Round,
                    join: LineJoin::Round,
                    miter_limit: 4.0,
                },
                transform: Transform::identity(),
                color,
                alpha: 1.0,
                op: CompositeOp::SourceOver,
            });
        };
        let push_fill = |list: &mut PaintList, path: Path, color: Color| {
            list.0.push(PainterCommand::Fill {
                path,
                rule: FillRule::NonZero,
                transform: Transform::identity(),
                color,
                alpha: 1.0,
                op: CompositeOp::SourceOver,
            });
        };

        // 1. Analytic vector arena rings & crosshairs.
        let arena_r_px = ARENA_RADIUS * unit_px;
        push_stroke(
            &mut list,
            circle_path(cx, cy, arena_r_px),
            (w.min(h) * 0.006).max(2.0),
            Color {
                r: 40,
                g: 210,
                b: 255,
                a: 185,
            },
        );
        push_stroke(
            &mut list,
            circle_path(cx, cy, arena_r_px * 0.52),
            (w.min(h) * 0.003).max(1.5),
            Color {
                r: 120,
                g: 80,
                b: 255,
                a: 120,
            },
        );

        // 2. Active expanding pulse wave + player energy ship.
        let (px, py) = to_px(arena.player_x, arena.player_y);
        if arena.pulse_alpha > 0.02 {
            let pr = arena.pulse_radius * unit_px;
            if pr > 4.0 {
                push_stroke(
                    &mut list,
                    circle_path(px, py, pr),
                    (w.min(h) * 0.012).max(3.0),
                    Color {
                        r: 255,
                        g: 75,
                        b: 215,
                        a: (arena.pulse_alpha * 240.0) as u8,
                    },
                );
            }
        }
        let ship_r = (w.min(h) * 0.036).max(10.0);
        push_fill(
            &mut list,
            diamond_path(px, py, ship_r),
            Color {
                r: 35,
                g: 235,
                b: 255,
                a: 255,
            },
        );
        push_fill(
            &mut list,
            diamond_path(px, py, ship_r * 0.52),
            Color {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            },
        );

        // 3. Top glass HUD banner: GPU two-pass separable Gaussian blur over the live arena!
        // Offset safely below mobile status-bar / camera-cutout area when full-bleed (`viewport-fit="cover"`).
        let is_hidpi_phone = pixels[0] >= 900 || pixels[1] > 1400;
        let (head_px, sub_px, line_gap, pad_x, pad_y) = if is_hidpi_phone {
            (26.0f32, 20.0f32, 8.0f32, 18u32, 14u32)
        } else {
            (18.0f32, 14.0f32, 5.0f32, 12u32, 10u32)
        };
        let headline = format!("⚡ VECTOR SWARM · W{} · SCORE {}", arena.wave, arena.score);
        let mode_tag = if indirect { "IND" } else { "DIR" };
        let blur_tag = if arena.blur_enabled { "ON" } else { "OFF" };
        let subline = format!("🛡️ {} · {} DRONES · 🔥 BLUR {}", mode_tag, alive, blur_tag);
        let sub_deco = if arena.blur_enabled {
            0
        } else {
            EXGL_DECO_LINE_THROUGH
        };
        let doc = glyphs.shape_banner_doc(
            &[
                (&headline, head_px, true, 0xEAF8_FFFF, EXGL_DECO_UNDERLINE),
                (&subline, sub_px, false, 0x78E6_FFFF, sub_deco),
            ],
            line_gap,
        );
        let max_text_w = doc
            .lines
            .iter()
            .map(|l| l.used)
            .fold(0.0f32, f32::max)
            .ceil() as u32;
        let text_h = doc
            .lines
            .last()
            .map(|l| (l.origin_y + l.height).ceil() as u32)
            .unwrap_or(56);

        let banner_x = ((w * 0.06) as u32).min(pixels[0].saturating_sub(16));
        let banner_y = ((h * 0.08) as u32)
            .max(if pixels[1] > 1400 { 160 } else { 20 })
            .min(pixels[1].saturating_sub(16));
        let max_banner_w = pixels[0].saturating_sub(banner_x + 8).max(16);
        let desired_w = max_text_w.saturating_add(pad_x * 2 + 8);
        let banner_w = desired_w
            .clamp(
                if is_hidpi_phone { 420 } else { 220 },
                if is_hidpi_phone { 940 } else { 440 },
            )
            .min(max_banner_w);
        let banner_h = text_h
            .saturating_add(pad_y * 2)
            .clamp(
                if is_hidpi_phone { 92 } else { 68 },
                if is_hidpi_phone { 140 } else { 104 },
            )
            .min(pixels[1].saturating_sub(banner_y));
        if arena.blur_enabled && banner_w >= 64 && banner_h >= 32 {
            list.blur_rect(
                banner_x,
                banner_y,
                banner_w,
                banner_h,
                5.0,
                Some(Color {
                    r: 12,
                    g: 20,
                    b: 46,
                    a: 150,
                }),
            );
        } else {
            push_fill(
                &mut list,
                Path::rect(
                    banner_x as f32,
                    banner_y as f32,
                    banner_w as f32,
                    banner_h as f32,
                ),
                Color {
                    r: 12,
                    g: 20,
                    b: 46,
                    a: 210,
                },
            );
        }
        // Crisp cyan rim around the HUD glass panel.
        push_stroke(
            &mut list,
            Path::round_rect(
                banner_x as f32,
                banner_y as f32,
                banner_w as f32,
                banner_h as f32,
                [10.0; 4],
            ),
            2.0,
            Color {
                r: 65,
                g: 225,
                b: 255,
                a: 220,
            },
        );

        // 4. EXGL v3 wire round-trip -> OS-shaped dual-atlas glyph runs (Alpha8 text + RGBA8 OS emoji + decorations).
        let wire = encode_exgl_v3(&doc);
        if let Ok(decoded) = decode_exgl(&wire) {
            list.glyph_doc(
                [(banner_x + pad_x) as f32, (banner_y + pad_y) as f32],
                decoded,
                Color {
                    r: 235,
                    g: 248,
                    b: 255,
                    a: 255,
                },
            );
        }
        list
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl FrameOverlay for SwarmOverlay {
    fn on_shaders(
        &mut self,
        format: Format,
        generation: u32,
        keys: Option<&ShaderKeys>,
    ) -> Result<(), Refusal> {
        // Drop previous generation GPU handle state on device recovery.
        if self
            .gpu
            .as_ref()
            .is_some_and(|g| g.generation != generation)
        {
            self.gpu = None;
            self.picture_view = None;
        }
        if let Some(table) = keys {
            let resolved = OverlayShaderKeys::from_table(table)?;
            self.keys = Some(resolved);
            let painter = Painter::new(
                resolved.painter,
                PAINTER_HANDLE_BASE,
                SubmissionId(PAINTER_FIRST_TAG),
            )
            .with_target_format(format)
            .with_glyph_shader(resolved.glyph)
            .with_blur_shader(resolved.blur);
            self.painter = Some(painter);
        } else if let Some(painter) = self.painter.as_mut() {
            painter.reset_for_generation();
        }
        let mut tel = self.telemetry.get();
        tel.painter_ready = self.painter.is_some();
        self.telemetry.set(tel);
        Ok(())
    }

    fn on_frame(
        &mut self,
        sim: &Sim,
        picture: Handle<Texture>,
        pixels: [u32; 2],
        generation: u32,
        format: Format,
        frame: &mut Frame,
    ) -> Result<(), Refusal> {
        self.encode_frame(sim, picture, pixels, generation, format, frame)
    }

    fn continue_frame(&mut self, generation: u32, frame: &mut Frame) -> Result<bool, Refusal> {
        let Some(readback) = &mut self.readback else {
            return Ok(false);
        };
        let painter = self
            .painter
            .as_mut()
            .ok_or_else(|| Refusal("missing painter".into()))?;
        readback.step(painter, generation, frame).map_err(Refusal)
    }

    fn on_replies(&mut self, replies: &[Reply]) {
        self.observe_replies(replies);
    }

    fn wants_continuous_frames(&self) -> bool {
        true
    }

    fn set_os_text_bridge(&mut self, bridge: std::sync::Arc<dyn OsTextBridge>) {
        self.set_host_os_text_bridge(bridge.backend_name(), bridge);
    }
}

fn push_bytes(frame: &mut Frame, data: &[u8]) -> ByteRange {
    let offset = frame.bytes.len() as u32;
    frame.bytes.extend_from_slice(data);
    ByteRange {
        offset,
        length: data.len() as u32,
    }
}

fn drone_mesh_bytes() -> (Vec<u8>, Vec<u8>) {
    // Center + 6 perimeter star vertices (alternating outer tip and inner notch).
    let mut verts: Vec<[f32; 3]> = Vec::with_capacity(7);
    verts.push([0.0, 0.0, 0.0]);
    for i in 0..6 {
        let angle = (i as f32 / 6.0) * core::f32::consts::TAU;
        let r = if i % 2 == 0 { 1.0 } else { 0.48 };
        verts.push([
            exact_game_core::math::cos(angle) * r,
            exact_game_core::math::sin(angle) * r,
            r,
        ]);
    }
    let mut vb = Vec::with_capacity(verts.len() * DRONE_VERTEX_STRIDE as usize);
    for v in verts {
        for f in v {
            vb.extend_from_slice(&f.to_le_bytes());
        }
    }
    let indices: [u16; 18] = [0, 1, 2, 0, 2, 3, 0, 3, 4, 0, 4, 5, 0, 5, 6, 0, 6, 1];
    let mut ib = Vec::with_capacity(indices.len() * 2);
    for idx in indices {
        ib.extend_from_slice(&idx.to_le_bytes());
    }
    (vb, ib)
}

fn circle_path(cx: f32, cy: f32, r: f32) -> Path {
    Path::round_rect(cx - r, cy - r, r * 2.0, r * 2.0, [r; 4])
}

fn diamond_path(cx: f32, cy: f32, r: f32) -> Path {
    let mut p = Path::new();
    p.move_to(cx, cy - r);
    p.line_to(cx + r * 0.82, cy);
    p.line_to(cx, cy + r);
    p.line_to(cx - r * 0.82, cy);
    p.close();
    p
}
