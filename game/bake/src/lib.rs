//! Unified host-only shader bundle baker and verifier for hosted game worlds
//! (LLP 1225.000 D2, D3).
#![cfg(not(target_arch = "wasm32"))]
#![forbid(unsafe_code)]

use exact_game_host::{
    Format, Frame, FrameClock, HostTime, Input, Made, Refusal, ViewFacts, WallTime,
};
use exact_game_hosted::HostedWorld;
use exact_game_render_core::{Renderer, Row, Selection, ShaderKeys, TableBuilder};
use exact_gpu_bake::{
    bake_game, check_compute_entry, check_render_entries, reflect_wgsl, shader_key,
    GameShaderLedger, GameTarget, ShaderRequest, SpirvValidator,
};
use exact_gpu_device::{
    arena, Capabilities, Command, Handle, Kind, ShaderKey, ShaderModule, ShaderReflection, Stages,
    VertexLayout,
};
use exact_gpu_manifest::{
    decode_metal_manifest, decode_vulkan_manifest, sha256, vertex_layouts_digest, MetalMathMode,
    MetalTarget, BUFFER_LIMIT, MANIFEST_VERSION, SAMPLER_LIMIT, TEXTURE_LIMIT,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

/// Which [`Renderer`] constructor a world's producers require.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RendererKind {
    /// Standard renderer (`Renderer::new`).
    Standard,
    /// Post-processing renderer (`Renderer::for_post`).
    ForPost,
}

/// Target GPU backend and capability profile for a baked shader bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Vulkan,
    MetalMacOs,
    MetalIos,
    MetalIosSimulator,
}

impl TargetKind {
    /// Parse a CLI target name (`vulkan`, `macos`, `ios`, `ios-sim`).
    pub fn parse(name: &str) -> Result<Self, String> {
        match name {
            "vulkan" => Ok(Self::Vulkan),
            "macos" => Ok(Self::MetalMacOs),
            "ios" => Ok(Self::MetalIos),
            "ios-sim" => Ok(Self::MetalIosSimulator),
            other => Err(format!(
                "unsupported shader bake target `{other}`; use vulkan, macos, ios, or ios-sim"
            )),
        }
    }

    /// Canonical CLI and metadata name for this target.
    pub fn name(self) -> &'static str {
        match self {
            Self::Vulkan => "vulkan",
            Self::MetalMacOs => "macos",
            Self::MetalIos => "ios",
            Self::MetalIosSimulator => "ios-sim",
        }
    }

    /// Target capability set used identically for selection-table derivation and capture.
    pub fn capabilities(self) -> Capabilities {
        match self {
            Self::MetalIosSimulator => Capabilities(0),
            Self::Vulkan | Self::MetalMacOs | Self::MetalIos => Capabilities::BASE_INSTANCE,
        }
    }

    /// Target swapchain/drawable pixel format for this backend.
    pub fn target_format(self) -> Format {
        match self {
            Self::Vulkan => Format::Rgba8Unorm,
            Self::MetalMacOs | Self::MetalIos | Self::MetalIosSimulator => Format::Bgra8Unorm,
        }
    }

    /// Corresponding Metal compilation target, if this is a Metal target.
    pub fn metal_target(self) -> Option<MetalTarget> {
        match self {
            Self::Vulkan => None,
            Self::MetalMacOs => Some(MetalTarget::MacOs),
            Self::MetalIos => Some(MetalTarget::Ios),
            Self::MetalIosSimulator => Some(MetalTarget::IosSimulator),
        }
    }
}

/// One scripted post command injected before a specific capture frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProbeStep {
    pub frame: u64,
    pub post: &'static str,
}

/// One explicitly declared compute shader for `EXGSKEY1` selection-table registration
/// and baked bundle verification (LLP 1232.002 D2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputeShaderDecl {
    pub name: String,
    pub words: Vec<u32>,
    pub wgsl: String,
}

/// One explicitly declared non-producer render shader for `EXGSKEY1` selection-table
/// registration, manifest baking, and bundle verification (`LLP 1233.000` D1.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderShaderDecl {
    pub name: String,
    pub words: Vec<u32>,
    pub wgsl: String,
    pub layouts: Vec<Vec<VertexLayout>>,
}

/// Authoritative bake specification for one hosted world.
pub struct BakeSpec {
    pub name: &'static str,
    pub renderer: RendererKind,
    pub producers: fn(&mut Renderer),
    pub make_world: fn(Capabilities, bool) -> Result<HostedWorld, Refusal>,
    pub view: ViewFacts,
    pub frames: u64,
    pub period_ns: u64,
    pub probes: &'static [ProbeStep],
    pub compute_shaders: Option<fn(Capabilities) -> Vec<ComputeShaderDecl>>,
    pub render_shaders: Option<fn(Capabilities) -> Vec<RenderShaderDecl>>,
}

/// Authoritative bake specification for a hosted world carrying pre-baked
/// assets (LLP 1226.001 D3), allowing closures over baked `AssetBundle` bytes
/// so `EXGSKEY1` and the shader manifest capture every `ModelAssets` pipeline.
pub struct AssetBakeSpec<'a> {
    pub name: &'static str,
    pub renderer: RendererKind,
    pub producers: &'a dyn Fn(&mut Renderer, Capabilities) -> Result<(), String>,
    pub make_world: &'a dyn Fn(Capabilities, bool) -> Result<HostedWorld, Refusal>,
    pub view: ViewFacts,
    pub frames: u64,
    pub period_ns: u64,
    pub probes: &'static [ProbeStep],
    pub compute_shaders: Option<fn(Capabilities) -> Vec<ComputeShaderDecl>>,
    pub render_shaders: Option<fn(Capabilities) -> Vec<RenderShaderDecl>>,
}

/// One WGSL shader module and every distinct vertex layout combination captured for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedModule {
    pub key: ShaderKey,
    pub wgsl: String,
    pub layouts: Vec<Vec<VertexLayout>>,
}

impl CapturedModule {
    fn record_layout(&mut self, vertices: &[VertexLayout]) {
        if !self.layouts.iter().any(|layout| layout == vertices) {
            self.layouts.push(vertices.to_vec());
        }
    }
}

/// Complete captured selection table and module/layout closure for one world and target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedShaders {
    pub table: ShaderKeys,
    pub modules: Vec<CapturedModule>,
}

impl CapturedShaders {
    /// Expected `(ShaderKey, vertex_layouts_hash)` closure derived from the capture.
    pub fn expected_pairs(&self) -> BTreeSet<(ShaderKey, [u8; 32])> {
        let mut pairs = BTreeSet::new();
        for module in &self.modules {
            for layout in &module.layouts {
                pairs.insert((module.key, vertex_layouts_digest(layout)));
            }
        }
        pairs
    }
}

/// Result of baking one world's complete `EXGSKEY1` + manifest bundle.
#[derive(Clone, Debug)]
pub struct BakeReport {
    pub world: String,
    pub target: TargetKind,
    pub bundle: Vec<u8>,
    pub manifest_len: usize,
    pub bundle_sha256: [u8; 32],
    pub manifest_sha256: [u8; 32],
    pub key_rows: usize,
    pub shader_count: usize,
    pub layout_count: usize,
}

impl BakeReport {
    pub fn bundle_sha256_hex(&self) -> String {
        hex_encode(&self.bundle_sha256)
    }

    pub fn manifest_sha256_hex(&self) -> String {
        hex_encode(&self.manifest_sha256)
    }

    /// Key-value metadata payload written by [`write_meta`].
    pub fn meta_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "renderer=baked");
        let _ = writeln!(out, "world={}", self.world);
        let _ = writeln!(out, "target={}", self.target.name());
        let _ = writeln!(out, "bundle_sha256={}", self.bundle_sha256_hex());
        let _ = writeln!(out, "manifest_sha256={}", self.manifest_sha256_hex());
        let _ = writeln!(out, "key_rows={}", self.key_rows);
        let _ = writeln!(out, "shader_count={}", self.shader_count);
        let _ = writeln!(out, "layout_count={}", self.layout_count);
        out
    }
}

/// Result of verifying one baked bundle against its source-derived table, layout
/// closure, and backend validator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyReport {
    pub world: String,
    pub target: TargetKind,
    pub bundle_sha256: [u8; 32],
    pub manifest_sha256: [u8; 32],
    pub key_rows: usize,
    pub shader_count: usize,
    pub layout_count: usize,
}

impl VerifyReport {
    pub fn bundle_sha256_hex(&self) -> String {
        hex_encode(&self.bundle_sha256)
    }

    pub fn manifest_sha256_hex(&self) -> String {
        hex_encode(&self.manifest_sha256)
    }
}

/// Format a 32-byte SHA-256 digest as 64 lowercase hexadecimal ASCII characters.
pub fn hex_encode(digest: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Open the pinned `spirv-val` validator from `EXACT_SPIRV_VAL` (or `spirv-val` in `PATH`),
/// failing closed on missing binary or version mismatch.
pub fn open_pinned_spirv_validator() -> Result<SpirvValidator, String> {
    let path = std::env::var_os("EXACT_SPIRV_VAL").unwrap_or_else(|| "spirv-val".into());
    open_spirv_validator_at(path)
}

/// Open the pinned `spirv-val` validator at an explicit path, failing closed on missing
/// binary or version mismatch.
pub fn open_spirv_validator_at(path: impl AsRef<Path>) -> Result<SpirvValidator, String> {
    SpirvValidator::open(path)
}

/// Registers explicitly declared compute shaders into `table`, validating that each
/// module reflects at least one `Stages::Compute` entry and refusing key conflicts.
pub fn add_compute_keys(
    table: &mut ShaderKeys,
    world: &str,
    decls: &[ComputeShaderDecl],
) -> Result<(), String> {
    let mut builder = TableBuilder::default();
    builder
        .merge(table, world)
        .map_err(|errs| format!("{world}: {}", errs.join("; ")))?;
    for decl in decls {
        let (key, reflection) = reflect_wgsl(&decl.wgsl).map_err(|e| {
            format!(
                "{world}: compute shader `{}` failed reflection: {e}",
                decl.name
            )
        })?;
        if !reflection
            .entries
            .iter()
            .any(|e| e.stage == Stages::Compute)
        {
            return Err(format!(
                "{world}: compute shader `{}` declares no @compute entry point",
                decl.name
            ));
        }
        let selection = Selection {
            name: decl.name.clone(),
            words: decl.words.clone(),
        };
        builder.insert(selection, Row::new(key, &decl.wgsl), &decl.name)?;
    }
    *table = builder.table();
    Ok(())
}

/// Merge explicit non-producer render shader declarations into an `EXGSKEY1`
/// selection table, verifying vertex-stage reflection and non-empty vertex
/// layout closures (`LLP 1233.000` D1.5).
pub fn add_render_keys(
    table: &mut ShaderKeys,
    world: &str,
    decls: &[RenderShaderDecl],
) -> Result<(), String> {
    let mut builder = TableBuilder::default();
    builder
        .merge(table, world)
        .map_err(|errs| format!("{world}: {}", errs.join("; ")))?;
    for decl in decls {
        if decl.layouts.is_empty() {
            return Err(format!(
                "{world}: render shader `{}` must declare at least one vertex layout",
                decl.name
            ));
        }
        let (key, reflection) = reflect_wgsl(&decl.wgsl).map_err(|e| {
            format!(
                "{world}: render shader `{}` failed reflection: {e}",
                decl.name
            )
        })?;
        if !reflection.entries.iter().any(|e| e.stage == Stages::Vertex) {
            return Err(format!(
                "{world}: render shader `{}` declares no @vertex entry point",
                decl.name
            ));
        }
        let selection = Selection {
            name: decl.name.clone(),
            words: decl.words.clone(),
        };
        builder.insert(selection, Row::new(key, &decl.wgsl), &decl.name)?;
    }
    *table = builder.table();
    Ok(())
}

/// Derive a world's authoritative `EXGSKEY1` selection table from its producers
/// and optional compute/render shader declarations using the exact target capabilities.
pub fn expected_table(spec: &BakeSpec, target: TargetKind) -> Result<ShaderKeys, String> {
    let producers = spec.producers;
    expected_table_inner(
        spec.name,
        spec.renderer,
        &|r, _| {
            producers(r);
            Ok(())
        },
        spec.compute_shaders,
        spec.render_shaders,
        target,
    )
}

/// Derive a world's authoritative `EXGSKEY1` selection table from an [`AssetBakeSpec`].
pub fn expected_table_with_assets(
    spec: &AssetBakeSpec<'_>,
    target: TargetKind,
) -> Result<ShaderKeys, String> {
    expected_table_inner(
        spec.name,
        spec.renderer,
        spec.producers,
        spec.compute_shaders,
        spec.render_shaders,
        target,
    )
}

fn expected_table_inner(
    name: &str,
    renderer_kind: RendererKind,
    producers: &dyn Fn(&mut Renderer, Capabilities) -> Result<(), String>,
    compute_shaders: Option<fn(Capabilities) -> Vec<ComputeShaderDecl>>,
    render_shaders: Option<fn(Capabilities) -> Vec<RenderShaderDecl>>,
    target: TargetKind,
) -> Result<ShaderKeys, String> {
    let caps = target.capabilities();
    let mut renderer = match renderer_kind {
        RendererKind::Standard => Renderer::new(caps, 1, 0),
        RendererKind::ForPost => Renderer::for_post(caps, 1, 0),
    };
    renderer.record_selections()?;
    producers(&mut renderer, caps)?;
    let key_error = std::cell::RefCell::new(None);
    let mut table = renderer.shader_table(|text| match shader_key(text) {
        Ok(key) => key,
        Err(err) => {
            let mut slot = key_error.borrow_mut();
            if slot.is_none() {
                *slot = Some(err);
            }
            ShaderKey([0; 32])
        }
    })?;
    if let Some(err) = key_error.into_inner() {
        return Err(format!("{name}: shader key derivation failed: {err}"));
    }
    if let Some(compute_fn) = compute_shaders {
        let decls = compute_fn(caps);
        add_compute_keys(&mut table, name, &decls)?;
    }
    if let Some(render_fn) = render_shaders {
        let decls = render_fn(caps);
        add_render_keys(&mut table, name, &decls)?;
    }
    if table.0.is_empty() {
        return Err(format!(
            "{name}: expected selection table is empty; register at least one shader producer"
        ));
    }
    Ok(table)
}

/// Incremental shader capture for a renderer that records its selections.
/// Each frame can be dropped as soon as [`Self::scan_frame`] returns.
#[derive(Default)]
pub struct ShaderCapture {
    modules: Vec<(CapturedModule, ShaderReflection)>,
    by_text: BTreeMap<String, usize>,
    handles: BTreeMap<Handle<ShaderModule>, usize>,
}

impl ShaderCapture {
    fn module(
        &mut self,
        wgsl: &str,
        context: impl FnOnce(String) -> String,
    ) -> Result<usize, String> {
        if let Some(&index) = self.by_text.get(wgsl) {
            return Ok(index);
        }
        let (key, reflection) = reflect_wgsl(wgsl).map_err(context)?;
        let index = self.modules.len();
        self.by_text.insert(wgsl.to_owned(), index);
        self.modules.push((
            CapturedModule {
                key,
                wgsl: wgsl.to_owned(),
                layouts: Vec::new(),
            },
            reflection,
        ));
        Ok(index)
    }

    fn shader(
        &self,
        world: &str,
        command: &str,
        handle: Handle<ShaderModule>,
    ) -> Result<usize, String> {
        self.handles.get(&handle).copied().ok_or_else(|| {
            format!(
                "{world}: {command} referenced unknown shader handle {} in generation {}",
                handle.index, handle.generation
            )
        })
    }

    /// Check each pipeline before merging identical layouts. Discard this capture on error.
    pub fn scan_frame(&mut self, world: &str, frame: &Frame) -> Result<(), String> {
        for command in &frame.commands {
            match command {
                Command::CreateShaderModule(handle, code, _) => {
                    let source =
                        arena(frame, *code).map_err(|e| format!("{world}: shader source {e}"))?;
                    let text = std::str::from_utf8(source)
                        .map_err(|e| format!("{world}: shader source is not valid UTF-8: {e}"))?;
                    let idx = self.module(text, |e| {
                        format!("{world}: captured WGSL failed reflection: {e}")
                    })?;
                    self.handles.insert(*handle, idx);
                }
                Command::Destroy(Kind::ShaderModule, handle) => {
                    self.handles
                        .remove(&Handle::new(handle.index, handle.generation));
                }
                Command::CreateRenderPipeline(_, desc) => {
                    let idx = self.shader(world, "CreateRenderPipeline", desc.shader)?;
                    let (module, reflection) = &mut self.modules[idx];
                    check_render_entries(reflection, frame, desc)
                        .map_err(|e| format!("{world}: {e}"))?;
                    module.record_layout(&desc.vertices);
                }
                Command::CreateComputePipeline(_, desc) => {
                    let idx = self.shader(world, "CreateComputePipeline", desc.shader)?;
                    let (module, reflection) = &mut self.modules[idx];
                    check_compute_entry(reflection, frame, desc)
                        .map_err(|e| format!("{world}: {e}"))?;
                    module.record_layout(&[]);
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Bake the recorded pipelines against the same renderer's selection table.
    pub fn bake(
        self,
        world: &str,
        renderer: &Renderer,
        target: TargetKind,
    ) -> Result<BakeReport, String> {
        let table = renderer.shader_table(exact_gpu_manifest::shader_text_key)?;
        bake_for_target(world, self.finalize(world, table)?, target)
    }

    fn add_declared_compute(
        &mut self,
        world: &str,
        decls: &[ComputeShaderDecl],
    ) -> Result<(), String> {
        for decl in decls {
            let idx = self.module(&decl.wgsl, |e| {
                format!(
                    "{world}: declared compute WGSL `{}` failed reflection: {e}",
                    decl.name
                )
            })?;
            self.modules[idx].0.record_layout(&[]);
        }
        Ok(())
    }

    fn add_declared_render(
        &mut self,
        world: &str,
        decls: &[RenderShaderDecl],
    ) -> Result<(), String> {
        for decl in decls {
            if decl.layouts.is_empty() {
                return Err(format!(
                    "{world}: declared render WGSL `{}` has zero vertex layouts",
                    decl.name
                ));
            }
            let idx = self.module(&decl.wgsl, |e| {
                format!(
                    "{world}: declared render WGSL `{}` failed reflection: {e}",
                    decl.name
                )
            })?;
            for layout in &decl.layouts {
                self.modules[idx].0.record_layout(layout);
            }
        }
        Ok(())
    }

    fn finalize(self, world: &str, table: ShaderKeys) -> Result<CapturedShaders, String> {
        if self.modules.is_empty() {
            return Err(format!(
                "{world}: world emitted zero shader modules during bake capture"
            ));
        }
        let expected_keys: BTreeSet<ShaderKey> = table.0.values().map(|row| row.key).collect();
        let mut captured_with_layouts = BTreeSet::new();
        for (module, _) in &self.modules {
            if !module.layouts.is_empty() {
                captured_with_layouts.insert(module.key);
                if !expected_keys.contains(&module.key) {
                    return Err(format!(
                        "{world}: captured pipeline for shader key {} absent from expected selection table",
                        hex_encode(&module.key.0)
                    ));
                }
            }
        }
        for (selection, row) in &table.0 {
            if !captured_with_layouts.contains(&row.key) {
                return Err(format!(
                    "{world}: expected selection `{}` {:?} (key {}) captured no pipeline during bake",
                    selection.name,
                    selection.words,
                    hex_encode(&row.key.0)
                ));
            }
        }
        let modules = self
            .modules
            .into_iter()
            .map(|(module, _)| module)
            .filter(|m| !m.layouts.is_empty())
            .collect();
        Ok(CapturedShaders { table, modules })
    }
}

/// Capture shader modules and layouts directly from recorded frames against `table`
/// (supporting compute-only and mixed render+compute modules).
pub fn capture_from_frames(
    world: &str,
    frames: &[Frame],
    table: ShaderKeys,
) -> Result<CapturedShaders, String> {
    let mut acc = ShaderCapture::default();
    for frame in frames {
        acc.scan_frame(world, frame)?;
    }
    acc.finalize(world, table)
}

/// Capture standalone non-producer render shader declarations into a canonical
/// [`CapturedShaders`] table and layout closure (`LLP 1233.000` D1.5).
pub fn capture_render_decls(
    world: &str,
    decls: &[RenderShaderDecl],
) -> Result<CapturedShaders, String> {
    let mut table = ShaderKeys(BTreeMap::new());
    add_render_keys(&mut table, world, decls)?;
    let mut acc = ShaderCapture::default();
    acc.add_declared_render(world, decls)?;
    acc.finalize(world, table)
}

/// Capture every shader module and vertex layout emitted by `spec` under
/// `target.capabilities()` with `materialize_pipelines()` enabled.
pub fn capture_shaders(spec: &BakeSpec, target: TargetKind) -> Result<CapturedShaders, String> {
    let producers = spec.producers;
    let make_world = spec.make_world;
    capture_shaders_inner(
        &AssetBakeSpec {
            name: spec.name,
            renderer: spec.renderer,
            producers: &|r, _| {
                producers(r);
                Ok(())
            },
            make_world: &|caps, eager| make_world(caps, eager),
            view: spec.view,
            frames: spec.frames,
            period_ns: spec.period_ns,
            probes: spec.probes,
            compute_shaders: spec.compute_shaders,
            render_shaders: spec.render_shaders,
        },
        target,
    )
}

/// Capture every shader module and vertex layout emitted by an [`AssetBakeSpec`]
/// under `target.capabilities()` with `materialize_pipelines()` enabled.
pub fn capture_shaders_with_assets(
    spec: &AssetBakeSpec<'_>,
    target: TargetKind,
) -> Result<CapturedShaders, String> {
    capture_shaders_inner(spec, target)
}

fn capture_shaders_inner(
    spec: &AssetBakeSpec<'_>,
    target: TargetKind,
) -> Result<CapturedShaders, String> {
    if spec.frames == 0 {
        return Err(format!("{}: BakeSpec::frames must be non-zero", spec.name));
    }
    for probe in spec.probes {
        if probe.frame >= spec.frames {
            return Err(format!(
                "{}: probe {:?} targets frame {} outside 0..{}",
                spec.name, probe.post, probe.frame, spec.frames
            ));
        }
    }

    let table = expected_table_inner(
        spec.name,
        spec.renderer,
        spec.producers,
        spec.compute_shaders,
        spec.render_shaders,
        target,
    )?;
    let made = (spec.make_world)(target.capabilities(), true)
        .map_err(|e| format!("{}: construct hosted world failed: {}", spec.name, e.0))?
        .into_made(None, WallTime(0))
        .map_err(|e| format!("{}: into_made failed: {}", spec.name, e.0))?;
    let Made::Ready { mut world, .. } = made else {
        return Err(format!(
            "{}: fresh bake world unexpectedly set save aside",
            spec.name
        ));
    };

    world
        .shaders(target.target_format(), 1, &mut |_| Ok(()))
        .map_err(|e| format!("{}: bind bake target format failed: {}", spec.name, e.0))?;
    world
        .view(spec.view)
        .map_err(|e| format!("{}: attach bake view failed: {}", spec.name, e.0))?;

    let mut acc = ShaderCapture::default();
    for index in 0..spec.frames {
        let clock = FrameClock {
            began: HostTime(index * spec.period_ns),
            target: HostTime((index + 1) * spec.period_ns),
            period: spec.period_ns,
        };
        for probe in spec.probes.iter().filter(|p| p.frame == index) {
            world
                .admit(Input::Post {
                    at: clock.began,
                    text: probe.post,
                })
                .map_err(|e| {
                    format!(
                        "{}: scripted bake probe {:?} at frame {index} was refused: {}",
                        spec.name, probe.post, e.0
                    )
                })?;
        }
        let mut frame = Frame {
            commands: Vec::new(),
            bytes: Vec::new(),
        };
        world
            .frame(clock, &mut frame)
            .map_err(|e| format!("{}: capture frame {index} failed: {}", spec.name, e.why.0))?;
        acc.scan_frame(spec.name, &frame)?;
    }
    if let Some(compute_fn) = spec.compute_shaders {
        let decls = compute_fn(target.capabilities());
        acc.add_declared_compute(spec.name, &decls)?;
    }
    if let Some(render_fn) = spec.render_shaders {
        let decls = render_fn(target.capabilities());
        acc.add_declared_render(spec.name, &decls)?;
    }
    acc.finalize(spec.name, table)
}

/// Bake a complete `EXGSKEY1` + native manifest bundle from pre-captured shaders.
pub fn bake_captured(
    world: &str,
    captured: &CapturedShaders,
    target: TargetKind,
    game_target: &GameTarget,
) -> Result<BakeReport, String> {
    let mut requests = Vec::new();
    for module in &captured.modules {
        let source_sha256 = sha256(module.wgsl.as_bytes());
        for vertices in &module.layouts {
            requests.push(ShaderRequest {
                source_sha256,
                wgsl: &module.wgsl,
                vertices,
            });
        }
    }
    if requests.is_empty() {
        return Err(format!("{world}: zero shader pipeline requests to bake"));
    }
    let layout_count = requests.len();
    let ledger: GameShaderLedger<'_> = [(world, requests)].into();
    let manifest = bake_game(&ledger, world, game_target)?;
    let manifest_sha256 = sha256(&manifest);
    let manifest_len = manifest.len();
    let mut bundle = captured.table.encode();
    bundle.extend_from_slice(&manifest);
    let bundle_sha256 = sha256(&bundle);
    Ok(BakeReport {
        world: world.to_string(),
        target,
        bundle,
        manifest_len,
        bundle_sha256,
        manifest_sha256,
        key_rows: captured.table.0.len(),
        shader_count: captured.modules.len(),
        layout_count,
    })
}

fn bake_for_target(
    world: &str,
    captured: CapturedShaders,
    target: TargetKind,
) -> Result<BakeReport, String> {
    let game_target = match target.metal_target() {
        Some(metal) => GameTarget::Metal(metal, MetalMathMode::DefaultFast),
        None => GameTarget::Vulkan(open_pinned_spirv_validator()?),
    };
    bake_captured(world, &captured, target, &game_target)
}

/// Bake one world's complete shader bundle for `target` using default backend settings
/// (pinned `spirv-val` for Vulkan, `MetalMathMode::DefaultFast` for Metal).
pub fn bake_spec(spec: &BakeSpec, target: TargetKind) -> Result<BakeReport, String> {
    bake_for_target(spec.name, capture_shaders(spec, target)?, target)
}

/// Bake one asset-backed world's complete shader bundle for `target` (LLP 1232.001 D3).
pub fn bake_asset_spec(spec: &AssetBakeSpec<'_>, target: TargetKind) -> Result<BakeReport, String> {
    bake_for_target(
        spec.name,
        capture_shaders_with_assets(spec, target)?,
        target,
    )
}

/// Bake one world's complete Vulkan shader bundle using an explicitly opened validator.
pub fn bake_vulkan_spec(spec: &BakeSpec, validator: SpirvValidator) -> Result<BakeReport, String> {
    let captured = capture_shaders(spec, TargetKind::Vulkan)?;
    bake_captured(
        spec.name,
        &captured,
        TargetKind::Vulkan,
        &GameTarget::Vulkan(validator),
    )
}

/// Write a baked bundle atomically to `out`, creating parent directories as needed.
pub fn write_bundle(out: &Path, report: &BakeReport) -> Result<(), String> {
    write_atomic(out, &report.bundle)
}

/// Write structured key-value metadata for a baked bundle atomically to `meta`.
pub fn write_meta(meta: &Path, report: &BakeReport) -> Result<(), String> {
    write_atomic(meta, report.meta_text().as_bytes())
}

/// Write structured key-value metadata declaring an intentionally shaderless world.
pub fn write_none_meta(meta: &Path, world: &str, target: TargetKind) -> Result<(), String> {
    let text = format!("renderer=none\nworld={world}\ntarget={}\n", target.name());
    write_atomic(meta, text.as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create directory {}: {e}", parent.display()))?;
        }
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("artifact");
    let tmp = path.with_file_name(format!(".{file_name}.tmp.{}", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("rename {} -> {}: {e}", tmp.display(), path.display())
    })
}

/// Verify a baked bundle against its source-derived selection table, `(key, vertex_layouts_hash)`
/// closure, manifest integrity/target ABI, and (for Vulkan) pinned `spirv-val`.
pub fn verify_bundle(
    spec: &BakeSpec,
    bundle: &[u8],
    target: TargetKind,
) -> Result<VerifyReport, String> {
    let expected = capture_shaders(spec, target)?;
    let validator = match target {
        TargetKind::Vulkan => Some(open_pinned_spirv_validator()?),
        TargetKind::MetalMacOs | TargetKind::MetalIos | TargetKind::MetalIosSimulator => None,
    };
    verify_bundle_with_captured(spec.name, bundle, &expected, target, validator.as_ref())
}

/// Verify an asset-backed world's baked bundle against its source-derived table,
/// layout closure, manifest integrity/target ABI, and (for Vulkan) pinned `spirv-val`.
pub fn verify_asset_bundle(
    spec: &AssetBakeSpec<'_>,
    bundle: &[u8],
    target: TargetKind,
) -> Result<VerifyReport, String> {
    let expected = capture_shaders_with_assets(spec, target)?;
    let validator = match target {
        TargetKind::Vulkan => Some(open_pinned_spirv_validator()?),
        TargetKind::MetalMacOs | TargetKind::MetalIos | TargetKind::MetalIosSimulator => None,
    };
    verify_bundle_with_captured(spec.name, bundle, &expected, target, validator.as_ref())
}

/// Verify a baked bundle against `spec` using an explicitly supplied validator (for Vulkan).
pub fn verify_bundle_with_validator(
    spec: &BakeSpec,
    bundle: &[u8],
    target: TargetKind,
    validator: Option<&SpirvValidator>,
) -> Result<VerifyReport, String> {
    let expected = capture_shaders(spec, target)?;
    verify_bundle_with_captured(spec.name, bundle, &expected, target, validator)
}

/// Verify a bundle against the captured table, layouts and reflection of each WGSL module.
pub fn verify_bundle_with_captured(
    world: &str,
    bundle: &[u8],
    expected: &CapturedShaders,
    target: TargetKind,
    validator: Option<&SpirvValidator>,
) -> Result<VerifyReport, String> {
    let (keys, manifest) = ShaderKeys::decode(bundle)
        .map_err(|e| format!("{world}: decode EXGSKEY1 shader key table failed: {e}"))?;
    if keys != expected.table {
        return Err(format!(
            "{world}: EXGSKEY1 shader key table disagrees with source-derived expected table; rebake the bundle"
        ));
    }
    let (shader_count, layout_count) =
        verify_manifest_for_keys(world, &keys, manifest, Some(expected), target, validator)?;
    Ok(VerifyReport {
        world: world.to_string(),
        target,
        bundle_sha256: sha256(bundle),
        manifest_sha256: sha256(manifest),
        key_rows: keys.0.len(),
        shader_count,
        layout_count,
    })
}

/// Verify a standalone bundle's framing, key-to-manifest coverage, and backend validity
/// without instantiating a [`BakeSpec`] (for callers validating an arbitrary world bundle).
pub fn verify_bundle_structure(
    world: &str,
    bundle: &[u8],
    target: TargetKind,
    validator: Option<&SpirvValidator>,
) -> Result<VerifyReport, String> {
    let (keys, manifest) = ShaderKeys::decode(bundle)
        .map_err(|e| format!("{world}: decode EXGSKEY1 shader key table failed: {e}"))?;
    if keys.0.is_empty() {
        return Err(format!("{world}: EXGSKEY1 shader key table has zero rows"));
    }
    let (shader_count, layout_count) =
        verify_manifest_for_keys(world, &keys, manifest, None, target, validator)?;
    Ok(VerifyReport {
        world: world.to_string(),
        target,
        bundle_sha256: sha256(bundle),
        manifest_sha256: sha256(manifest),
        key_rows: keys.0.len(),
        shader_count,
        layout_count,
    })
}

fn verify_manifest_for_keys(
    world: &str,
    keys: &ShaderKeys,
    manifest: &[u8],
    expected: Option<&CapturedShaders>,
    target: TargetKind,
    validator: Option<&SpirvValidator>,
) -> Result<(usize, usize), String> {
    let mut present = BTreeMap::new();
    let mut actual_pairs = BTreeSet::new();
    let backend = match target {
        TargetKind::Vulkan => {
            let validator = validator.ok_or_else(|| {
                format!("{world}: Vulkan bundle verification requires the pinned spirv-val")
            })?;
            let shaders = decode_vulkan_manifest(manifest)
                .map_err(|e| format!("{world}: decode Vulkan manifest failed: {e}"))?;
            if shaders.is_empty() {
                return Err(format!("{world}: Vulkan manifest contains zero shaders"));
            }
            for (si, shader) in shaders.into_iter().enumerate() {
                if shader.vertex_layouts.is_empty() {
                    actual_pairs.insert((shader.reflection.key, vertex_layouts_digest(&[])));
                } else {
                    for &layout_hash in &shader.vertex_layouts {
                        actual_pairs.insert((shader.reflection.key, layout_hash));
                    }
                }
                if shader.modules.is_empty() {
                    return Err(format!(
                        "{world}: Vulkan shader #{si} has zero SPIR-V modules"
                    ));
                }
                for (mi, module) in shader.modules.iter().enumerate() {
                    validator.validate_module(module).map_err(|e| {
                        format!("{world}: spirv-val rejected Vulkan shader #{si} module #{mi}: {e}")
                    })?;
                }
                present.insert(shader.reflection.key, shader.reflection);
            }
            "Vulkan"
        }
        TargetKind::MetalMacOs | TargetKind::MetalIos | TargetKind::MetalIosSimulator => {
            let expected_metal = target.metal_target().expect("metal target");
            let variants = decode_metal_manifest(manifest)
                .map_err(|e| format!("{world}: decode Metal manifest failed: {e}"))?;
            if variants.is_empty() {
                return Err(format!("{world}: Metal manifest contains zero variants"));
            }
            for (vi, variant) in variants.into_iter().enumerate() {
                if variant.abi.manifest_version != MANIFEST_VERSION {
                    return Err(format!(
                        "{world}: Metal variant #{vi} ABI version {} != expected {MANIFEST_VERSION}",
                        variant.abi.manifest_version
                    ));
                }
                variant
                    .verify(expected_metal, BUFFER_LIMIT, TEXTURE_LIMIT, SAMPLER_LIMIT)
                    .map_err(|e| {
                        format!(
                            "{world}: Metal variant #{vi} failed verification for {:?}: {e}",
                            expected_metal
                        )
                    })?;
                present.insert(variant.key, variant.reflection);
                actual_pairs.insert((variant.key, variant.vertex_layouts_hash));
            }
            "Metal"
        }
    };
    for (selection, row) in &keys.0 {
        if !present.contains_key(&row.key) {
            return Err(format!(
                "{world}: EXGSKEY1 selection `{}` {:?} (key {}) is absent from {backend} manifest",
                selection.name,
                selection.words,
                hex_encode(&row.key.0)
            ));
        }
    }
    if let Some(captured) = expected {
        for (key, layout) in captured.expected_pairs() {
            if !actual_pairs.contains(&(key, layout)) {
                return Err(format!(
                    "{world}: {backend} manifest is missing expected (shader {}, vertex_layouts {}) variant",
                    hex_encode(&key.0),
                    hex_encode(&layout)
                ));
            }
        }
        for module in &captured.modules {
            let (_, reflection) = reflect_wgsl(&module.wgsl)?;
            if present.get(&module.key) != Some(&reflection) {
                return Err(format!(
                    "{world}: {backend} shader {} reflection disagrees with captured WGSL; fix: rebake the bundle",
                    hex_encode(&module.key.0)
                ));
            }
        }
    }
    Ok((present.len(), actual_pairs.len()))
}

#[cfg(test)]
mod tests;
