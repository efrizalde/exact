//! Metal executor for baked device frames (LLP 1187).
#![cfg(target_vendor = "apple")]
#![deny(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
mod archive;
mod compute;
mod feedback;
mod ffi;
mod frame_executor;
pub use frame_executor::{MetalFrameBinding, MetalFrameExecutor};
mod host;
pub use host::HostLayer;
mod indirect;
#[cfg(debug_assertions)]
mod memory;
#[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
mod oldest_tests;
mod pacing;
#[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
mod pacing_fault_tests;
#[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
mod pacing_tests;
#[cfg(all(test, any(target_os = "macos", target_env = "sim")))]
#[path = "../tests/support/poll_fault.rs"]
mod poll_fault;
mod render;
mod resources;
mod surface;
#[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
mod tests;
mod timestamps;
mod transfer;
mod validate;
mod window;
#[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
mod window_change_tests;
#[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
mod window_tests;
use exact_gpu_device::*;
use exact_gpu_manifest::*;
#[cfg(debug_assertions)]
pub use memory::MetalMemory;
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_metal::*;
#[cfg(debug_assertions)]
pub use pacing::PacingProbe;
pub use pacing::{DisplayUpdate, Pacing, Presented};
use resources::*;
use std::{
    collections::{BTreeMap, VecDeque},
    panic::AssertUnwindSafe,
};
#[cfg(exact_world_snapshot)]
pub use surface::{CapturedFrame, SnapshotSink};
pub use surface::{MetalSurface, MetalSurfaceConfig};
use transfer::Transfers;
pub use window::{Session, ShownAs, UNSEEN_CAUSES, WINDOW_FORMAT, WindowLayer};

type Obj<T> = Retained<ProtocolObject<T>>;
type Encoder = ProtocolObject<dyn MTLRenderCommandEncoder>;
/// Each registered entry with one library for each of its stages, in the stages' order.
type Libraries = BTreeMap<(ShaderKey, [u8; 32]), (BakedMetalVariant, Vec<Obj<dyn MTLLibrary>>)>;
const SOURCE_SHADER_REFUSAL: &str =
    "WGSL shader refused on native executor; fix: run exact-gpu-bake";

macro_rules! counters {
    ($($field:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct MetalCounters {
            $(#[cfg(debug_assertions)] pub $field: u64,)+
        }
        impl MetalCounters {
            #[cfg(debug_assertions)]
            fn since(self, before: Self) -> Self {
                Self { $($field: self.$field - before.$field,)+ }
            }
            $(fn $field(&mut self, _increment:u64) {
                #[cfg(debug_assertions)]
                { self.$field += _increment; }
            })+
        }
    };
}
counters!(
    command_buffers_created,
    command_buffers_committed,
    encoders_opened,
    draws,
    bind_group_lookups,
    pipeline_sets,
    resource_binds,
    size_uploads,
    allocations,
    staging_allocations,
    upload_bytes_logical,
    pipelines_created,
    libraries_loaded,
    presents,
    presents_skipped,
    present_scan_commands,
    events_signaled,
    objects_retired,
);
/// Counts from the last submit. Retirement during a later poll stays in the device totals.
#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MetalFrameRecord {
    pub calls: MetalCounters,
    pub encoders_before_first_drawable: Option<u64>,
}
type CheckedFrame = (
    ResourceChanges,
    BTreeMap<u32, validate::BindingSizes>,
    BTreeMap<u32, validate::BindingSizes>,
    FrameScan,
);

#[derive(Debug, Default)]
struct FrameScan {
    has_create: bool,
    has_gpu_work: bool,
    has_pipeline: bool,
    has_destroy: bool,
    last_present: Option<usize>,
    passes: [u32; 8],
    pass_count: usize,
    extra_passes: Vec<u32>,
}

impl FrameScan {
    #[inline]
    fn push_pass(&mut self, pass: u32) {
        if self.pass_count < self.passes.len() {
            self.passes[self.pass_count] = pass;
            self.pass_count += 1;
        } else {
            self.extra_passes.push(pass);
        }
    }
}

struct InFlight {
    serial: u64,
    submission: SubmissionId,
    cmd: Obj<dyn MTLCommandBuffer>,
    transfers: Transfers,
}
pub struct MetalDevice {
    raw: Obj<dyn MTLDevice>,
    adapter: AdapterIdentity,
    queue: Obj<dyn MTLCommandQueue>,
    event: Obj<dyn MTLSharedEvent>,
    zeros: Obj<dyn MTLBuffer>,
    /// What a pipeline without depth sets: compare always, no writes. An
    /// encoder takes no nil state (Metal's API validation refuses it).
    no_depth: Obj<dyn MTLDepthStencilState>,
    table: ResourceTable,
    resources: Map,
    shaders: Libraries,
    archive: Option<archive::Archive>,
    /// What converts a presented RGBA8 picture into a BGRA8 window layer, made
    /// when a window is attached.
    conversion: Option<Retained<objc2_metal_performance_shaders::MPSImageConversion>>,
    scaler: Option<Retained<objc2_metal_performance_shaders::MPSImageBilinearScale>>,
    /// The submission being encoded, which a presented handler records.
    submitting: SubmissionId,
    feedback: feedback::Feedback,
    serial: u64,
    flight: VecDeque<InFlight>,
    // Drop all command buffers before posting the retains of detached layers to main.
    detached_layers: VecDeque<(u64, ffi::Layer)>,
    retired: VecDeque<(u64, Object)>,
    belt: transfer::Belt,
    indirect: indirect::IndirectClamp,
    timestamps: Option<timestamps::Timestamps>,
    lost: bool,
    failed_encoding: Option<ffi::FailedEncoding>,
    // Drop command buffers and encoders before posting the surfaces' layer retains to main.
    layers: BTreeMap<SurfaceId, MetalSurface>,
    replies: Vec<Reply>,
    /// The host time by which the frame thread next polls work that announces
    /// nothing. An executor's first reading while work is pending makes it and
    /// a poll clears it, so a client that never reads it reads no clock for it.
    next_poll: std::cell::Cell<Option<u64>>,
    count: MetalCounters,
    /// Texture subresources `(texture_handle_index, mip_level)` whose contents a
    /// discarding store left undefined; each is zeroed before anything reads it,
    /// matching Vulkan `hazards.rs` and the reference executor.
    discarded: std::collections::BTreeSet<(u32, u32)>,
    max_buffer: u64,
    max_dimension: u32,
    max_threads_per_threadgroup: [u32; 3],
    max_total_threads: u64,
    #[cfg(debug_assertions)]
    frame_record: MetalFrameRecord,
    #[cfg(debug_assertions)]
    hold: Option<u64>,
    #[cfg(debug_assertions)]
    fail_allocation: Option<usize>,
    /// A check's command buffer that is read as failed when it is reaped.
    #[cfg(debug_assertions)]
    fail_commit: bool,
    /// A check's command buffer that is read as background `NotPermitted` when reaped (M4).
    #[cfg(debug_assertions)]
    fail_background_commit: bool,
    #[cfg(debug_assertions)]
    staged_probe: Option<objc2::rc::Weak<ProtocolObject<dyn MTLBuffer>>>,
    #[cfg(debug_assertions)]
    seed_bypass_indirect_clamp: bool,
    #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
    seed: tests::Seed,
    #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
    pacing_seed: pacing_tests::PacingSeed,
    // Encoding and release belong to the session's GPU thread.
    thread: std::rc::Rc<host::DeviceThread>,
}
impl MetalDevice {
    pub fn supported_capabilities() -> Result<Capabilities, String> {
        ffi::native("probe capabilities", || {
            if !objc2::available!(macos = 13.0, ios = 16.0, tvos = 16.0, visionos = 1.0, ..) {
                return Err("Metal executor requires macOS 13, iOS 16 or tvOS 16".into());
            }
            let raw = MTLCreateSystemDefaultDevice().ok_or("no default Metal device")?;
            if !raw.supportsTextureSampleCount(4) {
                return Err("Metal device lacks baseline four-sample textures".into());
            }
            Ok(probe_capabilities(&raw))
        })?
    }
    pub fn new(requested: Capabilities) -> Result<Self, String> {
        Self::make(requested, host::DeviceThread::claim(false)?, None)
    }
    fn make(
        requested: Capabilities,
        thread: std::rc::Rc<host::DeviceThread>,
        device: Option<Obj<dyn MTLDevice>>,
    ) -> Result<Self, String> {
        ffi::native("create device", || {
            // Every symbol the executor calls is in these releases but
            // CAMetalDisplayLink, which pacing checks for itself.
            if !objc2::available!(macos = 13.0, ios = 16.0, tvos = 16.0, visionos = 1.0, ..) {
                return Err("Metal executor requires macOS 13, iOS 16 or tvOS 16".into());
            }
            let raw = device
                .or_else(|| MTLCreateSystemDefaultDevice())
                .ok_or("no default Metal device")?;
            if !raw.supportsTextureSampleCount(4) {
                return Err("Metal device lacks baseline four-sample textures".into());
            }
            let base =
                raw.supportsFamily(MTLGPUFamily::Apple3) || raw.supportsFamily(MTLGPUFamily::Mac2);
            let supported = probe_capabilities(&raw);
            if !supported.contains(requested) {
                return Err(format!(
                    "unavailable Metal capabilities {:#x}; fix: lower requirements",
                    requested.0 & !supported.0
                ));
            }
            let timestamps = requested
                .contains(Capabilities::TIMESTAMP_QUERIES)
                .then(|| timestamps::Timestamps::new(&raw))
                .transpose()?;
            let queue = raw
                .newCommandQueue()
                .ok_or("Metal command queue unavailable")?;
            let event = raw
                .newSharedEvent()
                .ok_or("Metal shared event unavailable")?;
            let zeros = transfer::shared(&raw, 256 << 10)?;
            ffi::zero(&zeros)?;
            let no_depth = raw
                .newDepthStencilStateWithDescriptor(&*ffi::depth_descriptor()?)
                .ok_or("Metal depth state allocation failed")?;
            let max_buffer = raw.maxBufferLength() as u64;
            let max_dimension = if base { 16384 } else { 8192 };
            let max_threads_per_threadgroup = ffi::max_threads_per_threadgroup(&raw);
            let max_total_threads = u64::from(max_threads_per_threadgroup[0]);
            let adapter = identity(&raw);
            let table = ResourceTable::new(1, requested).with_adapter(adapter.clone());
            Ok(Self {
                raw,
                adapter,
                queue,
                event,
                zeros,
                no_depth,
                table,
                max_buffer,
                max_dimension,
                max_threads_per_threadgroup,
                max_total_threads,
                resources: Map::default(),
                shaders: Libraries::new(),
                archive: None,
                layers: BTreeMap::new(),
                conversion: None,
                scaler: None,
                submitting: SubmissionId(0),
                feedback: Default::default(),
                serial: 0,
                flight: VecDeque::new(),
                detached_layers: VecDeque::new(),
                retired: VecDeque::new(),
                belt: Default::default(),
                indirect: Default::default(),
                timestamps,
                lost: false,
                failed_encoding: None,
                replies: vec![],
                next_poll: std::cell::Cell::new(None),
                count: MetalCounters::default(),
                discarded: Default::default(),
                #[cfg(debug_assertions)]
                frame_record: Default::default(),
                #[cfg(debug_assertions)]
                hold: None,
                #[cfg(debug_assertions)]
                fail_allocation: None,
                #[cfg(debug_assertions)]
                fail_commit: false,
                #[cfg(debug_assertions)]
                fail_background_commit: false,
                #[cfg(debug_assertions)]
                staged_probe: None,
                #[cfg(debug_assertions)]
                seed_bypass_indirect_clamp: false,
                #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
                seed: tests::Seed::None,
                #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
                pacing_seed: Default::default(),
                thread,
            })
        })?
    }
    fn shader_reflection(&self, key: ShaderKey) -> Option<&ShaderReflection> {
        self.shaders
            .range((key, [0; 32])..=(key, [255; 32]))
            .next()
            .map(|(_, (variant, _))| &variant.reflection)
    }
    pub fn register_shaders(&mut self, variants: Vec<BakedMetalVariant>) -> Result<(), String> {
        let registered = ffi::native("register shaders", || -> Result<_, String> {
            let mut reflections = BTreeMap::new();
            for v in &variants {
                v.verify(target(), BUFFER_LIMIT, TEXTURE_LIMIT, SAMPLER_LIMIT)?;
                if v.stages.iter().any(|s| s.sizes_buffer_fields.len() > 1024) {
                    return Err("Metal stage sizes exceed inline bytes limit".into());
                }
                let previous = reflections
                    .entry(v.key)
                    .or_insert_with(|| self.shader_reflection(v.key).unwrap_or(&v.reflection));
                if **previous != v.reflection {
                    return Err("conflicting Metal shader reflection; fix: bake all layouts for the key from the same shader".into());
                }
            }
            let mut registered = Vec::with_capacity(variants.len());
            for v in variants {
                let libraries = v
                    .libraries
                    .iter()
                    .map(|bytes| {
                        self.count.libraries_loaded(1);
                        let data = dispatch2::DispatchData::from_bytes(bytes);
                        self.raw
                            .newLibraryWithData_error(&data)
                            .map_err(|e| ffi::error_text(Some(&e)))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                registered.push((v, libraries));
            }
            Ok(registered)
        })??;
        for (v, l) in registered {
            let seal = v.manifest_sha256;
            let previous = self
                .shaders
                .insert((v.key, v.vertex_layouts_hash), (v, l))
                .map(|(previous, _)| previous.manifest_sha256);
            if previous != Some(seal)
                && let Some(archive) = &mut self.archive
            {
                archive.registration_changed(previous);
            }
        }
        Ok(())
    }
    /// Unanswered presentations displaced by the pending receipt limit.
    pub fn presentation_evictions(&self) -> u64 {
        self.feedback.evicted()
    }
    pub fn attach_surface(&mut self, surface: SurfaceId) {
        self.table.attach(surface);
    }
    pub fn detach_surface(&mut self, surface: SurfaceId) {
        if let Some(s) = self.layers.remove(&surface)
            && s.layer.hosted()
            && let Some(serial) = s.last_present
            && self
                .flight
                .front()
                .is_some_and(|first| first.serial <= serial)
        {
            // The current serial retires these retains in detach order, including across surfaces.
            self.detached_layers
                .push_back((self.serial, s.layer.clone()));
        }
        self.table.detach(surface);
    }
    /// The two identity words preserve Metal's complete 64-bit registry ID.
    pub fn adapter_identity(&self) -> AdapterIdentity {
        self.adapter.clone()
    }
    pub fn current_allocated_size(&self) -> Result<u64, String> {
        ffi::native("read allocated bytes", || {
            self.raw.currentAllocatedSize() as u64
        })
    }
    #[cfg(debug_assertions)]
    pub fn counters(&self) -> MetalCounters {
        self.count
    }
    pub fn texture_storage_mode_is_memoryless(
        &self,
        handle: Handle<Texture>,
    ) -> Result<Option<bool>, String> {
        if handle.generation != self.generation() {
            return Ok(None);
        }
        let Some(Object::Texture(t)) = self.resources.get(&(Kind::Texture as u32, handle.index))
        else {
            return Ok(None);
        };
        ffi::native("read texture storage mode", || {
            Some(t.raw.storageMode() == MTLStorageMode::Memoryless)
        })
    }
    #[cfg(debug_assertions)]
    pub fn frame_record(&self) -> MetalFrameRecord {
        self.frame_record
    }
    #[cfg(debug_assertions)]
    pub fn reset_counters(&mut self) {
        self.count = MetalCounters::default();
        self.frame_record = MetalFrameRecord::default();
    }
    #[cfg(debug_assertions)]
    pub fn hold_completion_at(&mut self, value: Option<u64>) {
        self.hold = value;
    }
    #[cfg(debug_assertions)]
    pub fn fail_nth_allocation(&mut self, n: usize) {
        assert!(n > 0);
        self.fail_allocation = Some(n);
    }
    /// Reads the oldest command buffer in flight as failed when it is next
    /// reaped, as Metal reports a command buffer the GPU could not run.
    #[cfg(debug_assertions)]
    pub fn fail_next_command_buffer(&mut self) {
        self.fail_commit = true;
    }
    /// Reads the oldest command buffer in flight as refused for background execution
    /// (`MTLCommandBufferError.notPermitted`, code 7) when next reaped (LLP 1187.000 §5 M4).
    #[cfg(debug_assertions)]
    pub fn fail_next_background_command_buffer(&mut self) {
        self.fail_background_commit = true;
    }
    /// Current host monotonic clock in nanoseconds (`CACurrentMediaTime`).
    pub fn host_time_ns() -> u64 {
        ffi::host_time_ns()
    }
    /// Whether this device has in-flight command buffers, pending retirements, queued replies,
    /// or unanswered presentation feedback that a future `poll()` can observe.
    pub fn has_pending_work(&self) -> bool {
        !self.flight.is_empty()
            || !self.retired.is_empty()
            || !self.replies.is_empty()
            || self.feedback.has_pending()
    }
    /// Command buffers committed and not yet reaped: at most the three of the
    /// ring, as a submission past them waits for the oldest.
    pub fn commands_in_flight(&self) -> usize {
        self.flight.len()
    }
    /// The absolute host time by which pending work is polled: one cadence
    /// after the first reading while work is pending, and unmoved until the
    /// device is polled. Only an executor reads it.
    pub(crate) fn poll_deadline(&self) -> Option<u64> {
        if !self.has_pending_work() {
            self.next_poll.set(None);
            return None;
        }
        let due = self
            .next_poll
            .get()
            .unwrap_or_else(|| ffi::host_time_ns().saturating_add(frame_executor::POLL_CADENCE_NS));
        self.next_poll.set(Some(due));
        Some(due)
    }
    pub(crate) fn has_pending_presentation(&self, id: SubmissionId) -> bool {
        self.feedback.has_pending_submission(id)
    }
    pub(crate) fn set_initial_generation(&mut self, generation: u32) {
        self.table.reset(generation);
    }
    /// Bypasses the indexed-indirect bounds clamp compute pass (W1 seeded test hook).
    #[cfg(debug_assertions)]
    pub fn seed_bypass_indirect_clamp(&mut self, bypass: bool) {
        self.seed_bypass_indirect_clamp = bypass;
    }
    /// Observes the staged buffer from an injected allocation failure without retaining it.
    #[cfg(debug_assertions)]
    pub fn failed_buffer_released(&self) -> bool {
        self.staged_probe
            .as_ref()
            .is_some_and(|weak| weak.load().is_none())
    }
    fn reply(&mut self, submission: SubmissionId, body: ReplyBody) {
        self.replies.push(Reply {
            submission,
            generation: self.generation(),
            body,
        });
    }
    pub fn lose_device(&mut self) {
        if self.lost {
            return;
        }
        self.feedback.collect(&mut self.replies, true);
        self.lost = true;
        self.flight.clear();
        self.detached_layers.clear();
        for surface in std::mem::take(&mut self.layers).into_keys() {
            self.table.detach(surface);
        }
        self.resources.clear();
        self.discarded.clear();
        self.retired.clear();
        self.belt = Default::default();
        self.indirect.clear();
        if let Some(ts) = &mut self.timestamps {
            ts.clear();
        }
        self.table.reset(self.generation());
        self.reply(
            SubmissionId(0),
            ReplyBody::DeviceLost {
                generation: self.generation(),
            },
        );
    }
    pub fn recover_device(&mut self) -> Result<(), String> {
        ffi::native("recover device", || {
            if !self.lost {
                return Err("device is live; fix: recover after loss".into());
            }
            if let Some(encoding) = &mut self.failed_encoding {
                encoding.close()?;
            }
            let generation = self
                .generation()
                .checked_add(1)
                .ok_or("generation exhausted")?;
            let mut next = Self::make(
                self.capabilities(),
                self.thread.clone(),
                self.thread.host.then(|| self.raw.clone()),
            )?;
            next.register_shaders(self.shaders.values().map(|(v, _)| v.clone()).collect())?;
            self.table.reset(generation);
            let identity = next.adapter_identity();
            next.table = std::mem::replace(&mut self.table, next.table).with_adapter(identity);
            next.replies = std::mem::take(&mut self.replies);
            *self = next;
            Ok(())
        })?
    }
    fn check(&self, frame: &Frame) -> Result<CheckedFrame, Refusal> {
        let scan = match self.preflight(frame) {
            Ok(scan) => scan,
            Err(error) => {
                // Source shader refusals take precedence over other native diagnostics.
                return Err(frame
                    .commands
                    .iter()
                    .position(|c| matches!(c, Command::CreateShaderModule(..)))
                    .map_or(error, |index| Refusal {
                        command_index: index as u32,
                        reason: SOURCE_SHADER_REFUSAL.into(),
                    }));
            }
        };
        if self.lost {
            return Err(Refusal {
                command_index: 0,
                reason: "device lost; fix: recover and rebuild resources".into(),
            });
        }
        let mut checks = self.checks(frame);
        let answer = validate_native(frame, &self.table, |command, view| {
            checks.command(command, view)
        })
        .map(|changes| (changes, checks.minimums, checks.compute_minimums));
        #[cfg(all(test, any(target_os = "macos", target_env = "sim")))]
        validate::held_to_the_whole_check(frame, &self.table, self.checks(frame), &answer);
        answer.map(|(changes, minimums, compute_minimums)| {
            (changes, minimums, compute_minimums, scan)
        })
    }
    /// This executor's check of a frame's commands, on state of its own.
    fn checks<'a>(
        &'a self,
        frame: &'a Frame,
    ) -> validate::Checks<'a, impl Fn(ShaderKey, Option<&[u8; 32]>) -> Option<&'a BakedMetalVariant>>
    {
        validate::Checks::new(frame, &self.resources, move |key, layouts| {
            match layouts {
                Some(layouts) => self.shaders.get(&(key, *layouts)),
                None => self
                    .shaders
                    .range((key, [0; 32])..=(key, [255; 32]))
                    .next()
                    .map(|(_, variant)| variant),
            }
            .map(|(variant, _)| variant)
        })
        .with_compute_limits(self.max_threads_per_threadgroup, self.max_total_threads)
    }
    fn preflight(&self, frame: &Frame) -> Result<FrameScan, Refusal> {
        let mut presented = std::collections::BTreeSet::new();
        let mut textures = BTreeMap::new();
        let capabilities = self.capabilities();
        let mut scan = FrameScan::default();
        for (i, c) in frame.commands.iter().enumerate() {
            if capabilities.contains(Capabilities::TRANSIENT_ATTACHMENTS) {
                let texture = match c {
                    Command::CreateTexture(_, d) => Some((d, 1)),
                    Command::CreateMipTexture(_, d, levels) => Some((d, *levels)),
                    _ => None,
                };
                if let Some((desc, levels)) = texture {
                    validate::texture_descriptor(desc, levels).map_err(|reason| Refusal {
                        command_index: i as u32,
                        reason,
                    })?;
                }
            }
            match c {
                Command::CreateBuffer(_, d) => {
                    if d.size > self.max_buffer {
                        return Err(Refusal {
                            command_index: i as u32,
                            reason: "Metal buffer limit exceeded; fix: reduce size".into(),
                        });
                    }
                    scan.has_create = true;
                }
                Command::CreateTexture(h, d) | Command::CreateMipTexture(h, d, _) => {
                    if d.size.width.max(d.size.height) > self.max_dimension || d.layers > 2048 {
                        return Err(Refusal {
                            command_index: i as u32,
                            reason:
                                "Metal texture limit exceeded; fix: reduce dimensions or layers"
                                    .into(),
                        });
                    }
                    if !self.layers.is_empty() {
                        textures.insert(h.index, d);
                    }
                    scan.has_create = true;
                    if !d.usage.contains(TextureUsage::TRANSIENT) {
                        scan.has_gpu_work = true;
                    }
                }
                Command::CreateTextureView(..)
                | Command::CreateTextureViewMip { .. }
                | Command::CreateComputePipeline(..)
                | Command::CreateSampler(..)
                | Command::CreateAnisotropicSampler(..)
                | Command::CreateBakedShaderModule(..) => {
                    scan.has_create = true;
                }
                Command::CreateBindGroup(_, _, entries) => {
                    if entries.iter().any(|entry| {
                        matches!(entry.resource, BindingResource::Buffer(_, offset, _) if offset % 256 != 0)
                    }) {
                        return Err(Refusal {
                            command_index: i as u32,
                            reason: "Metal buffer binding offset alignment; fix: align offset to 256 bytes"
                                .into(),
                        });
                    }
                    scan.has_create = true;
                }
                Command::CreateRenderPipeline(_, d) => {
                    if d.targets.len() > 8 {
                        return Err(Refusal {
                            command_index: i as u32,
                            reason: "Metal pipeline target limit exceeded; fix: use at most eight targets"
                                .into(),
                        });
                    }
                    scan.has_create = true;
                    scan.has_pipeline = true;
                }
                Command::CreateShaderModule(..) => {
                    return Err(Refusal {
                        command_index: i as u32,
                        reason: SOURCE_SHADER_REFUSAL.into(),
                    });
                }
                Command::Draw(_, s) | Command::DrawIndexed(_, _, s)
                    if s.start > 0 && !capabilities.contains(Capabilities::BASE_INSTANCE) =>
                {
                    return Err(Refusal {
                        command_index: i as u32,
                        reason: "ungranted BaseInstance; fix: use first instance zero".into(),
                    });
                }
                Command::BeginRenderPass(p) => {
                    if p.colors.len() > 8 || (p.colors.is_empty() && p.depth.is_none()) {
                        return Err(Refusal {
                            command_index: i as u32,
                            reason: "Metal pass attachment count; fix: attach depth or up to eight colors"
                                .into(),
                        });
                    }
                    scan.has_gpu_work = true;
                    scan.push_pass(p.pass);
                }
                Command::BeginComputePass(p) => {
                    scan.has_gpu_work = true;
                    if self.timestamps.is_some() {
                        scan.push_pass(p.pass);
                    }
                }
                Command::ReadBuffer { size, .. } => {
                    if *size > self.max_buffer {
                        return Err(Refusal {
                            command_index: i as u32,
                            reason:
                                "Metal readback buffer limit exceeded; fix: reduce readback size"
                                    .into(),
                        });
                    }
                    scan.has_gpu_work = true;
                }
                Command::WriteBuffer { bytes, .. } => {
                    if bytes.length > 0 {
                        scan.has_gpu_work = true;
                    }
                }
                Command::WriteTexture(..)
                | Command::WriteTextureMip(..)
                | Command::ReadTexture { .. }
                | Command::CopyTexture { .. } => {
                    scan.has_gpu_work = true;
                }
                Command::Present { target } => {
                    if let PresentTarget::Surface { surface, texture } = target {
                        if !presented.insert(surface) {
                            return Err(Refusal {
                                command_index: i as u32,
                                reason: "surface presented twice; fix: present once per frame"
                                    .into(),
                            });
                        }
                        self.check_present_texture(*surface, *texture, &textures)
                            .map_err(|reason| Refusal {
                                command_index: i as u32,
                                reason,
                            })?;
                    }
                    scan.has_gpu_work = true;
                    scan.last_present = Some(i);
                }
                Command::Destroy(..) => {
                    scan.has_destroy = true;
                }
                _ => {}
            }
        }
        Ok(scan)
    }
    fn run(
        &mut self,
        id: SubmissionId,
        frame: &Frame,
        (changes, minimums, compute_minimums, scan): (
            ResourceChanges,
            BTreeMap<u32, validate::BindingSizes>,
            BTreeMap<u32, validate::BindingSizes>,
            FrameScan,
        ),
        cleanup: &ffi::Cleanup,
        inspection: &mut Option<SubmissionId>,
    ) -> Result<(), Refusal> {
        let StagedResources {
            objects: staged,
            archive: descriptors,
        } = if scan.has_create {
            self.stage(frame, minimums, compute_minimums)?
        } else {
            StagedResources::default()
        };
        self.submitting = id;
        let mut ticket = None;
        if scan.has_gpu_work {
            let fail = |reason: String| Refusal {
                command_index: 0,
                reason,
            };
            if self.flight.len() >= 3 {
                let oldest = &self.flight[0];
                *inspection = Some(oldest.submission);
                let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
                let spin_until = std::time::Instant::now() + std::time::Duration::from_micros(100);
                // A short fence probe avoids the scheduler hop on a nearly finished frame.
                let mut observed = false;
                for _ in 0..4096 {
                    if self.event.signaledValue() >= oldest.serial {
                        observed = true;
                        break;
                    }
                    if std::time::Instant::now() >= spin_until {
                        break;
                    }
                    std::hint::spin_loop();
                }
                while !observed
                    && !self
                        .event
                        .waitUntilSignaledValue_timeoutMS(oldest.serial, 20)
                {
                    if oldest.cmd.status() == MTLCommandBufferStatus::Error {
                        break;
                    }
                    if std::time::Instant::now() >= limit {
                        self.reply(
                            oldest.submission,
                            ReplyBody::Fault {
                                command_index: None,
                                reason: "Metal completion timed out; fix: recover the device"
                                    .into(),
                            },
                        );
                        self.lose_device();
                        break;
                    }
                }
            }
            self.reap(inspection).map_err(fail)?;
            if self.lost {
                return Err(fail("device lost; fix: recover and rebuild".into()));
            }
            if self.flight.len() >= 3 {
                return Err(fail(
                    "completion held at in-flight limit; fix: advance completion".into(),
                ));
            }
            let serial = self
                .serial
                .checked_add(1)
                .ok_or_else(|| fail("completion serial exhausted".into()))?;
            let cmd = self
                .queue
                .commandBuffer()
                .ok_or_else(|| fail("Metal command buffer allocation failed".into()))?;
            self.count.command_buffers_created(1);
            let mut transfers = Transfers::default();
            let pass_total = scan.pass_count + scan.extra_passes.len();
            if pass_total > 0
                && let Some(ts) = &mut self.timestamps
            {
                transfers.timestamps = Some(ts.begin(&self.raw, pass_total).map_err(fail)?);
            }
            transfers
                .encode(
                    self,
                    &staged,
                    &ffi::EncoderScope { cmd: &cmd, cleanup },
                    frame,
                )
                .map_err(fail)?;
            cmd.encodeSignalEvent_value(ProtocolObject::from_ref(&*self.event), serial);
            self.count.events_signaled(1);
            cmd.commit();
            ticket = transfers.ticket.take();
            self.count.command_buffers_committed(1);
            for (id, snapshot) in transfers.snapshots.drain(..) {
                self.layers.get_mut(&id).expect("attached surface").snapshot = Some(snapshot);
            }
            for (id, presented) in transfers.acquired.drain(..) {
                let surface = self.layers.get_mut(&id).expect("attached surface");
                if presented {
                    surface.last_present = Some(serial);
                }
                surface.submitted();
            }
            for surface in transfers.skipped.drain(..) {
                self.reply(id, ReplyBody::PresentSkipped { surface });
                self.count.presents_skipped(1);
            }
            self.serial = serial;
            self.belt.submitted(&mut transfers);
            self.flight.push_back(InFlight {
                serial,
                submission: id,
                cmd,
                transfers,
            });
        }
        #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
        if self.seed == tests::Seed::ExtraBuffer {
            tests::extra_buffer(self);
        }
        if !staged.is_empty() {
            self.resources.extend(staged);
        }
        if !descriptors.is_empty()
            && let Some(archive::Archive::Collect(archive)) = &mut self.archive
        {
            archive.extend(descriptors);
        }
        if scan.has_pipeline {
            for c in &frame.commands {
                if let Command::CreateRenderPipeline(h, _) = c {
                    self.reply(id, ReplyBody::PipelineReady(*h));
                }
            }
        }
        if self.timestamps.is_none() {
            for &pass in &scan.passes[..scan.pass_count] {
                self.reply(id, ReplyBody::PassTime { pass, nanos: None });
            }
            for pass in scan.extra_passes {
                self.reply(id, ReplyBody::PassTime { pass, nanos: None });
            }
        }
        if scan.has_destroy {
            for c in &frame.commands {
                if let Command::Destroy(k, h) = c
                    && let Some(obj) = self.resources.remove(&(*k as u32, h.index))
                {
                    if *k == Kind::Texture && !self.discarded.is_empty() {
                        self.discarded.retain(|&(tex, _)| tex != h.index);
                    }
                    self.retired.push_back((self.serial, obj));
                }
            }
        }
        let picture = scan
            .last_present
            .and_then(|idx| match &frame.commands[idx] {
                Command::Present { target } => Some(target),
                _ => None,
            });
        self.table.commit(changes);
        self.reply(id, ReplyBody::Committed);
        if let Some(ticket) = ticket {
            self.feedback
                .commit(id, self.generation(), ticket, &mut self.replies);
        } else if let Some(picture) = picture {
            self.feedback.collect(&mut self.replies, false);
            let answer = match picture {
                PresentTarget::Surface { surface, .. } if self.layers.contains_key(surface) => {
                    Presentation::PresentSkipped
                }
                _ => Presentation::NotReported,
            };
            self.reply(id, ReplyBody::Presentation(answer));
        }
        Ok(())
    }
    fn submit_outcome(
        &mut self,
        id: SubmissionId,
        failed: Option<ffi::FailedEncoding>,
        outcome: Result<(), Refusal>,
    ) {
        if let Some(encoder) = failed {
            self.failed_encoding = Some(encoder);
            self.reply(
                id,
                ReplyBody::Fault {
                    command_index: None,
                    reason: "Metal encoder could not close; fix: recover the device".into(),
                },
            );
            self.lose_device();
        } else if let Err(r) = outcome {
            self.reply(id, ReplyBody::Refused(r));
        }
    }
    fn reap(&mut self, inspection: &mut Option<SubmissionId>) -> Result<(), String> {
        *inspection = None;
        if self.flight.is_empty() && self.retired.is_empty() {
            return Ok(());
        }
        *inspection = Some(
            self.flight
                .front()
                .map_or(SubmissionId(0), |f| f.submission),
        );
        let completed = self.event.signaledValue();
        #[cfg(debug_assertions)]
        let completed = {
            #[cfg(all(test, any(target_os = "macos", target_env = "sim")))]
            let hold = if self.seed == tests::Seed::ReuseBeforeCompletion {
                None
            } else {
                self.hold
            };
            #[cfg(not(all(test, any(target_os = "macos", target_env = "sim"))))]
            let hold = self.hold;
            completed.min(hold.unwrap_or(u64::MAX))
        };
        while let Some(f) = self.flight.front() {
            let id = f.submission;
            *inspection = Some(id);
            #[cfg(debug_assertions)]
            let forced_background = std::mem::take(&mut self.fail_background_commit);
            #[cfg(not(debug_assertions))]
            let forced_background = false;
            #[cfg(debug_assertions)]
            let forced = std::mem::take(&mut self.fail_commit);
            #[cfg(not(debug_assertions))]
            let forced = false;
            if forced_background || forced || f.cmd.status() == MTLCommandBufferStatus::Error {
                // A seeded background refusal is the error Metal gives, read by the same classifier.
                let failure = ffi::native("describe command buffer failure", || {
                    #[cfg(debug_assertions)]
                    if forced_background {
                        return ffi::command_buffer_error(Some(&ffi::background_refusal()));
                    }
                    ffi::command_buffer_error(f.cmd.error().as_deref())
                });
                match failure {
                    Ok(ffi::CommandBufferFailure::BackgroundNotPermitted(detail)) => {
                        self.fault(
                            id,
                            format!(
                                "Metal command buffer refused in background (MTLCommandBufferError.notPermitted: {detail}); fix: suspend submission before background and recover on foreground"
                            ),
                        );
                    }
                    Ok(ffi::CommandBufferFailure::Other(reason)) => {
                        self.fault(id, format!("Metal command buffer failed: {reason}"));
                    }
                    Err(reason) => {
                        self.fault(id, format!("Metal command buffer failed: {reason}"));
                    }
                }
                self.lose_device();
                break;
            }
            if f.serial > completed {
                break;
            }
            let reads = f
                .transfers
                .reads
                .iter()
                .map(|read| read.finish())
                .collect::<Result<Vec<_>, _>>()?;
            #[cfg(exact_world_snapshot)]
            for snap in &f.transfers.present_snapshots {
                snap.finish();
            }
            let flight = self.flight.pop_front().unwrap();
            for read in reads {
                self.reply(id, read);
            }
            if let (Some(ts), Some(sub)) = (&mut self.timestamps, flight.transfers.timestamps) {
                for body in ts.finish(&self.raw, sub) {
                    #[cfg(all(
                        test,
                        any(target_os = "macos", target_env = "sim"),
                        debug_assertions
                    ))]
                    let body = match body {
                        ReplyBody::PassTime { pass, .. }
                            if self.seed == tests::Seed::DropTimestamps =>
                        {
                            ReplyBody::PassTime { pass, nanos: None }
                        }
                        other => other,
                    };
                    self.reply(id, body);
                }
            }
            self.belt.recycle(flight.transfers.chunks);
            self.indirect.recycle(flight.transfers.indirect_scratch);
        }
        *inspection = None;
        while self
            .detached_layers
            .front()
            .is_some_and(|(s, _)| *s <= completed)
        {
            self.detached_layers.pop_front();
        }
        while self.retired.front().is_some_and(|(s, _)| *s <= completed) {
            self.retired.pop_front();
            self.count.objects_retired(1);
        }
        Ok(())
    }
    fn fault(&mut self, id: SubmissionId, reason: String) {
        self.reply(
            id,
            ReplyBody::Fault {
                command_index: None,
                reason,
            },
        );
    }
}
impl Device for MetalDevice {
    fn capabilities(&self) -> Capabilities {
        self.table.capabilities
    }
    fn generation(&self) -> u32 {
        self.table.generation
    }
    fn compiles_source(&self) -> bool {
        false
    }
    fn submit(&mut self, id: SubmissionId, frame: &Frame) {
        #[cfg(debug_assertions)]
        let before = self.count;
        #[cfg(debug_assertions)]
        {
            self.frame_record = MetalFrameRecord::default();
        }
        let cleanup = ffi::Cleanup::default();
        let mut inspection = None;
        let outcome = self.check(frame).and_then(|changes| {
            ffi::native("submit", || {
                self.run(id, frame, changes, &cleanup, &mut inspection)
            })
            .map_err(|reason| Refusal {
                command_index: 0,
                reason,
            })?
        });
        if let (Some(inspected), Err(refusal)) = (inspection, &outcome) {
            self.fault(inspected, refusal.reason.clone());
        }
        self.submit_outcome(id, cleanup.into_inner(), outcome);
        #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
        if self.seed == tests::Seed::EagerPollDeadline && self.has_pending_work() {
            let _ = self.poll_deadline();
        }
        #[cfg(debug_assertions)]
        {
            self.frame_record.calls = self.count.since(before);
        }
    }
    fn poll(&mut self) -> Vec<Reply> {
        let mut inspection = None;
        if let Err(reason) = ffi::native("poll", || self.reap(&mut inspection)).and_then(|r| r) {
            self.fault(inspection.unwrap_or(SubmissionId(0)), reason);
        }
        self.feedback.collect(&mut self.replies, false);
        self.next_poll.set(None);
        std::mem::take(&mut self.replies)
    }
}
fn probe_capabilities(raw: &ProtocolObject<dyn MTLDevice>) -> Capabilities {
    let apple = raw.supportsFamily(MTLGPUFamily::Apple1);
    let base = raw.supportsFamily(MTLGPUFamily::Apple3) || raw.supportsFamily(MTLGPUFamily::Mac2);
    let mut supported = Capabilities::default();
    for (caps, available) in [
        (
            Capabilities::BASE_INSTANCE | Capabilities::INDIRECT_FIRST_INSTANCE,
            base,
        ),
        (
            Capabilities::TRANSIENT_ATTACHMENTS,
            apple && !cfg!(target_env = "sim"),
        ),
        (
            Capabilities::SAMPLE_COUNT_TWO,
            raw.supportsTextureSampleCount(2),
        ),
        (
            Capabilities::SHADER_F16,
            apple || raw.supportsFamily(MTLGPUFamily::Mac2),
        ),
        (
            Capabilities::TEXTURE_COMPRESSION_ASTC,
            raw.supportsFamily(MTLGPUFamily::Apple2),
        ),
        (
            Capabilities::TEXTURE_COMPRESSION_BC,
            raw.supportsBCTextureCompression(),
        ),
        (
            Capabilities::TIMESTAMP_QUERIES,
            ffi::timestamp_counter_set(raw).is_some(),
        ),
    ] {
        if available {
            supported = supported | caps;
        }
    }
    supported
}

fn identity(device: &ProtocolObject<dyn MTLDevice>) -> AdapterIdentity {
    let id = device.registryID();
    AdapterIdentity {
        backend: 2,
        vendor: (id >> 32) as u32,
        device: id as u32,
    }
}
/// The library target this build of the executor loads.
pub fn target() -> MetalTarget {
    if cfg!(target_env = "macabi") {
        return MetalTarget::MacOs;
    }
    match (std::env::consts::OS, cfg!(target_env = "sim")) {
        ("macos", _) => MetalTarget::MacOs,
        ("ios", false) => MetalTarget::Ios,
        ("ios", true) => MetalTarget::IosSimulator,
        ("tvos", false) => MetalTarget::Tvos,
        ("tvos", true) => MetalTarget::TvosSimulator,
        ("visionos", false) => MetalTarget::VisionOs,
        ("visionos", true) => MetalTarget::VisionOsSimulator,
        _ => unreachable!("supported Apple target"),
    }
}
