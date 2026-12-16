//! Vulkan implementation of the device interface (LLP 1187).
#![cfg(any(target_os = "linux", target_os = "android", target_os = "windows"))]
#![deny(unsafe_code, unsafe_op_in_unsafe_fn)]

/// Under test, the native call that follows in its block is counted by its kind and, where
/// the frame reading asks, timed (`tests/support/laps.rs`). Outside a test it is nothing.
macro_rules! native {
    ($cx:expr, $call:ident) => {
        #[cfg(test)]
        let _native = $cx.laps.native(crate::laps::Call::$call);
    };
}
/// Under test, the phase of a frame that ends here, for the same reading.
macro_rules! lap {
    ($cx:expr, $phase:ident) => {
        #[cfg(test)]
        $cx.laps.lap(crate::laps::Phase::$phase);
    };
}

mod cache;
mod compute;
mod convert;
mod encode;
mod ffi;
pub use cache::{PIPELINE_CACHE_LIMIT, PipelineCacheReport, read_saved_pipeline_cache};
#[cfg(any(feature = "runtime-creation", feature = "borrowed-presentation"))]
pub use ffi::VulkanBinding;
#[cfg(target_os = "android")]
pub use ffi::pacing::{AndroidUpdateSource, AndroidWindow};
#[cfg(feature = "runtime-creation")]
pub use ffi::provider::VulkanProvider;
pub use ffi::{VulkanAdapter, clock::monotonic_ns};
mod generation;
mod hazards;
mod host;
mod kept;
mod legacy;
mod native_result;
#[cfg(any(target_os = "android", feature = "frame-pacing", test))]
mod pacing;
#[cfg(any(target_os = "android", feature = "frame-pacing", test))]
pub use pacing::{DisplayUpdate, UpdateRequest, UpdateSink, UpdateSource, VulkanFrameExecutor};
mod preflight;
mod present;
mod presentation_mode;
pub use present::SurfacePlatform;
use presentation_mode::Mode;
mod profile;
mod render;
mod resources;
mod slots;
mod thread_join;
mod timestamps;
#[cfg(any(target_os = "android", feature = "frame-pacing", test))]
mod timing;
mod transfer;

use ash::vk;
pub use ash::vk::{DriverId, PhysicalDeviceType};
use exact_gpu_device::*;
use exact_gpu_manifest::vulkan::BakedVulkanShader;
pub use profile::{Path, Profile};
use resources::{Object, Objects, Resources, Shader};
use std::{
    collections::{BTreeMap, VecDeque},
    rc::Rc,
    time::{Duration, Instant},
};
use transfer::{Belt, Transfers};

macro_rules! counters {
    ($($field:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct Counters {
            /// The metadata entries validation answered for: those it read and those a run
            /// of draws answered for without reading them again.
            #[cfg(debug_assertions)]
            pub validation_entries: u64,
            /// Of those, the entries a run's answer stood for.
            #[cfg(debug_assertions)]
            pub validation_entries_kept: u64,
            $(#[cfg(debug_assertions)] pub $field: u64,)+
        }
        impl Counters {
            /// The metadata entries validation read.
            #[cfg(debug_assertions)]
            pub fn validation_entries_read(&self) -> u64 {
                self.validation_entries - self.validation_entries_kept
            }
            $(fn $field(&mut self, _n: u64) {
                #[cfg(debug_assertions)]
                { self.$field += _n; }
            })+
        }
    };
}
counters!(
    command_buffers,
    queue_submissions,
    completion_signals,
    passes,
    draws,
    draw_vertices,
    draw_indices,
    draw_instances,
    pipeline_binds,
    group_lookups,
    descriptor_binds,
    vertex_binds,
    index_binds,
    resources,
    views,
    pipelines,
    render_passes,
    framebuffers,
    barrier_calls,
    image_barriers,
    buffer_barriers,
    buffer_copies,
    staging_allocations,
    upload_bytes,
    retired,
);

struct Flight<M: Mode> {
    serial: u64,
    id: SubmissionId,
    _encoder: ffi::OwnedEncoder<M>,
    _unaccepted_passes: Option<legacy::Cache>,
    _present_held: Vec<ffi::PresentTransient>,
    transfers: Transfers,
    timestamps: Option<timestamps::Submission>,
}

/// A session-owned graphics queue without a display update source.
pub type VulkanDevice = GraphicsQueue<presentation_mode::Plain>;

/// The device driven by a Vulkan frame executor.
#[cfg(any(target_os = "android", feature = "frame-pacing", test))]
pub type PacedVulkanDevice = GraphicsQueue<presentation_mode::Paced>;

/// Shared device implementation, selected by its presentation mode.
pub struct GraphicsQueue<M: Mode> {
    cx: Rc<ffi::Context>,
    command_pools: M::PoolCache,
    table: ResourceTable,
    mode: M,
    surfaces: BTreeMap<u32, present::Surface>,
    offscreen: BTreeMap<u32, Size>,
    shaders: BTreeMap<ShaderKey, Rc<Shader>>,
    flight: VecDeque<Flight<M>>,
    present_drawer: Option<ffi::PresentDrawer>,
    passes: legacy::Cache,
    objects: Objects,
    hazards: hazards::Hazards,
    formats: preflight::Formats,
    replies: Vec<Reply>,
    retired: VecDeque<(u64, Object)>,
    faults: VecDeque<(u64, SubmissionId, ReplyBody)>,
    belt: Belt,
    timestamps: Option<timestamps::Timestamps>,
    serial: u64,
    /// The last view identity given.
    view_ids: u64,
    completed: u64,
    validation: bool,
    timeline: bool,
    loss: Option<String>,
    counters: Counters,
    cache: PipelineCacheReport,
    /// The kept compile threads and what warms a thread.
    launch: resources::Launch<M::Warmth>,
}

impl VulkanDevice {
    pub fn new(requested: Capabilities) -> Result<Self, String> {
        Self::open(requested, false, true)
    }

    /// Open an offscreen queue whose main transfer is a picture back to the CPU.
    /// Prefer coherent host-cached staging for this queue, including its uploads.
    pub fn for_readback(requested: Capabilities) -> Result<Self, String> {
        let mut device = Self::new(requested)?;
        device.belt = Belt::readback();
        Ok(device)
    }

    pub fn with_validation(requested: Capabilities) -> Result<Self, String> {
        Self::open(requested, true, true)
    }

    fn open(requested: Capabilities, validation: bool, timeline: bool) -> Result<Self, String> {
        Self::open_for(requested, validation, timeline, None)
    }

    /// Opens a queue for offscreen work and surfaces of the selected window system.
    pub fn with_surfaces(
        requested: Capabilities,
        validation: bool,
        platform: SurfacePlatform,
    ) -> Result<Self, String> {
        Self::open_for(requested, validation, true, Some(platform))
    }
}

impl<M: Mode> GraphicsQueue<M> {
    fn open_for(
        requested: Capabilities,
        validation: bool,
        timeline: bool,
        platform: Option<SurfacePlatform>,
    ) -> Result<Self, String> {
        VulkanAdapter::configured::<M>(validation, timeline, requested, platform)?
            .open_as::<M>(&[])
            .map(|(device, _)| device)
    }

    fn from_context(
        cx: Rc<ffi::Context>,
        requested: Capabilities,
        validation: bool,
        timeline: bool,
    ) -> Result<Self, String> {
        let adapter = identity(&cx);
        let formats = preflight::formats(&cx);
        // A device lost as it warms its thread does not open as a generation already lost.
        let launch = resources::Launch::open(&cx).map_err(|e| {
            format!("Vulkan device lost as it opened ({e:?}); fix: open the device again")
        })?;
        let mode = M::default();
        #[cfg(any(target_os = "android", feature = "frame-pacing", test))]
        let mode = {
            let mut mode = mode;
            if M::PACED {
                mode.pacing().native_timing = cx.load_display_timing();
            }
            mode
        };
        Ok(Self {
            command_pools: Default::default(),
            cx,
            formats,
            table: ResourceTable::new(1, requested).with_adapter(adapter),
            mode,
            surfaces: BTreeMap::new(),
            offscreen: BTreeMap::new(),
            shaders: BTreeMap::new(),
            objects: Objects::default(),
            passes: Default::default(),
            hazards: Default::default(),
            replies: vec![],
            flight: VecDeque::new(),
            present_drawer: None,
            retired: VecDeque::new(),
            faults: VecDeque::new(),
            belt: Default::default(),
            timestamps: requested
                .contains(Capabilities::TIMESTAMP_QUERIES)
                .then(timestamps::Timestamps::default),
            serial: 0,
            view_ids: 0,
            completed: 0,
            validation,
            timeline,
            loss: None,
            counters: Counters::default(),
            cache: Default::default(),
            launch,
        })
    }

    /// Opens the device with saved cache bytes, which reach the driver once the envelope
    /// admits them. Its caller answers for the precondition of
    /// [`Self::with_trusted_pipeline_cache`], the one way in from outside the crate.
    fn open_cached(
        requested: Capabilities,
        validation: bool,
        saved: Option<&[u8]>,
    ) -> Result<Self, String> {
        let adapter = VulkanAdapter::configured::<M>(validation, true, requested, None)?;
        let opened = saved.map(|bytes| cache::open(bytes, adapter.properties()));
        let native = opened.as_ref().and_then(|o| o.as_ref().ok());
        let (mut device, refused) = adapter.open_as::<M>(native.copied().unwrap_or_default())?;
        device.cache.loaded = native.is_some() && refused.is_none();
        device.cache.refusal = match refused {
            Some(result) => Some(cache::refused_by_driver(result)),
            None => opened.and_then(Result::err),
        };
        Ok(device)
    }

    /// The device's pipeline cache in its envelope, for a later launch. An envelope that
    /// would pass [`PIPELINE_CACHE_LIMIT`] is refused by name before the driver's bytes are
    /// copied. Saving is not part of a launch.
    pub fn save_pipeline_cache(&self) -> Result<Vec<u8>, String> {
        self.export_cache(PIPELINE_CACHE_LIMIT)
    }

    fn export_cache(&self, limit: usize) -> Result<Vec<u8>, String> {
        let native = self
            .cx
            .cache_data(cache::room(limit))
            .map_err(|e| format!("read the Vulkan pipeline cache: {e:?}; fix: save it again"))?
            .map_err(|size| cache::too_long_to_save(size, limit))?;
        Ok(cache::seal(&native, &self.cx.properties))
    }

    pub fn pipeline_cache(&self) -> &PipelineCacheReport {
        &self.cache
    }

    /// Why this device's launch is no warm reading (LLP 1187 §3), or `None` where it is one.
    pub fn unread_warm_launch(&self) -> Option<String> {
        let made = &self.cache;
        if made.warm() {
            return None;
        }
        if self.cx.profile.feedback == Path::Legacy {
            return Some("the device is below Vulkan 1.3 and offers no VK_EXT_pipeline_creation_feedback, so its driver reports nothing of how it made a pipeline".into());
        }
        let saved = if made.loaded { "the" } else { "no" };
        Some(format!(
            "{saved} saved cache loaded, and the driver reported {} of {} pipelines as served from the cache whole",
            made.hits, made.created
        ))
    }

    /// Registers the call's records together, or none of them. A record is checked for
    /// corruption, shape and device limits before any driver call, and a key already
    /// registered, or named twice, with another record is refused.
    fn register(&mut self, artifacts: Vec<BakedVulkanShader>) -> Result<(), String> {
        self.surface_live()?;
        let limits = self.cx.properties.limits;
        let mut checked: BTreeMap<_, BakedVulkanShader> = BTreeMap::new();
        for artifact in artifacts {
            artifact.verify()?;
            preflight::check_shader_capabilities(&artifact, self.capabilities())?;
            let key = artifact.reflection.key;
            let previous = checked
                .get(&key)
                .or_else(|| self.shaders.get(&key).map(|s| &s.artifact));
            if previous.is_some_and(|old| *old != artifact) {
                return Err(
                    "conflicting Vulkan artifact for shader key; fix: bake one record with all vertex layouts".into(),
                );
            }
            if artifact.reflection.entries.iter().any(|entry| {
                entry
                    .bindings
                    .iter()
                    .any(|b| b.group >= limits.max_bound_descriptor_sets)
                    || entry
                        .vertex_inputs
                        .iter()
                        .any(|v| v.location >= limits.max_vertex_input_attributes)
            }) {
                return Err("Vulkan shader slot limit; fix: reduce shader binding groups or vertex locations".into());
            }
            checked.insert(key, artifact);
        }
        let mut staged = BTreeMap::new();
        for (key, artifact) in checked {
            if self.shaders.contains_key(&key) {
                continue;
            }
            let local_sizes = artifact
                .reflection
                .entries
                .iter()
                .zip(&artifact.modules)
                .map(|(entry, words)| {
                    if entry.stage == Stages::Compute {
                        exact_gpu_manifest::vulkan::spirv_compute_local_size(words).map(Some)
                    } else {
                        Ok(None)
                    }
                })
                .collect::<Result<Vec<_>, _>>()?;
            let modules = artifact
                .modules
                .iter()
                .map(|words| {
                    let info = vk::ShaderModuleCreateInfo::default().code(words);
                    #[cfg(test)]
                    model::matched().log(|| {
                        let words = words.len();
                        format!("shader module: {words} words, flags none, nothing chained")
                    });
                    self.cx.shader(&info).map_err(|e| match e {
                        vk::Result::ERROR_DEVICE_LOST => self.stopped(0, e.into()).reason,
                        e => format!(
                            "Vulkan shader module was not created ({e:?}); fix: retry the call"
                        ),
                    })
                })
                .collect::<Result<_, _>>()?;
            staged.insert(
                key,
                Rc::new(Shader {
                    artifact,
                    modules,
                    local_sizes,
                }),
            );
        }
        // A device that holds a run of vertex entries expects a run of pipelines.
        let vertex = |shader: &Rc<Shader>| {
            let entries = shader.artifact.reflection.entries.iter();
            entries
                .filter(|entry| entry.stage == Stages::Vertex)
                .count()
        };
        let entries = staged.values().map(vertex);
        self.launch.registered(&self.cx, entries, self.cache.loaded);
        self.shaders.extend(staged);
        Ok(())
    }

    pub fn profile(&self) -> Profile {
        let profile = self.cx.profile;
        #[cfg(all(test, feature = "surface-tests"))]
        let profile = Profile {
            display_timing: self.cx.display_timing(),
            ..profile
        };
        profile
    }

    pub fn adapter_identity(&self) -> AdapterIdentity {
        identity(&self.cx)
    }

    pub fn take_validation_messages(&self) -> Vec<String> {
        self.cx.take_diagnostics()
    }

    #[cfg(debug_assertions)]
    pub fn counters(&self) -> Counters {
        self.counters
    }

    #[cfg(debug_assertions)]
    pub fn reset_counters(&mut self) {
        self.counters = Counters::default();
    }

    fn replacement(&self) -> Result<Self, String> {
        let failed = |e: String| {
            format!("Vulkan recovery failed to open a device ({e}); fix: retry recover_device")
        };
        let cx = self
            .cx
            .reopen::<M>(self.timeline, self.capabilities())
            .map_err(failed)?;
        let mut next = Self::from_context(cx, self.capabilities(), self.validation, self.timeline)
            .map_err(failed)?;
        next.belt.readback = self.belt.readback;
        #[cfg(all(test, feature = "surface-tests"))]
        if let Some(b) = &mut self.cx.trace.borrow_mut().boundary {
            b.next = Some(next.cx.trace.clone());
            next.cx.trace.borrow_mut().boundary = Some(b.successor());
        }
        next.register(self.shaders.values().map(|s| s.artifact.clone()).collect())
            .map_err(|e| {
                format!(
                    "Vulkan recovery failed to restore shaders ({e}); fix: retry recover_device"
                )
            })?;
        Ok(next)
    }

    fn check(&self, frame: &Frame) -> Result<ResourceChanges, Refusal> {
        self.surface_live().map_err(|reason| Refusal {
            command_index: 0,
            reason,
        })?;
        let mut checks = preflight::Preflight::new(self, frame);
        let answer = validate_native(frame, &self.table, |c, view| checks.command(c, view));
        #[cfg(test)]
        preflight::held_to_the_whole_check(self, frame, &answer);
        answer
    }

    /// Takes a loss that a warming call met on a kept thread, where no command of a frame
    /// was there to meet it: once, by the one path.
    fn heed(&mut self) {
        if self.loss.is_none() && self.cx.warming_lost() {
            let lost = vk::Result::ERROR_DEVICE_LOST;
            self.cx.observe(lost);
            self.lose(ffi::Error::from(lost).reason());
        }
    }

    /// Publishes what completed; a failure to read completion is device loss.
    fn settle(&mut self) {
        self.heed();
        if self.loss.is_none()
            && let Err(e) = self.reap()
        {
            // Reaping already published the older completions. Retrying the failed
            // query here could advance past the submission whose status was unavailable.
            #[cfg(all(test, feature = "surface-tests"))]
            if self.cx.trace.borrow().seed == trace::Seed::RetryFailedInspection {
                self.lose(inspection(e));
                return;
            }
            self.cx.observe(e);
            self.mark_lost(inspection(e));
        }
    }

    fn reap(&mut self) -> Result<(), vk::Result> {
        let status = loop {
            let Some(next) = self.flight.front() else {
                break Ok(());
            };
            match self.cx.completed(next.serial) {
                Ok(true) => {}
                Ok(false) => break Ok(()),
                Err(e) => break Err(e),
            }
            #[cfg(test)]
            if self.cx.trace.borrow().hold_completion() {
                break Ok(());
            }
            self.complete_front();
        };
        while self
            .retired
            .front()
            .is_some_and(|(serial, _)| *serial <= self.completed)
        {
            if let Some((_, Object::TextureView(view))) = self.retired.pop_front()
                && self.cx.profile.rendering == Path::Legacy
                && view.desc.usage.contains(TextureUsage::RENDER_ATTACHMENT)
            {
                self.passes.retire(view.id);
            }
            self.counters.retired(1);
        }
        self.passes.evict(self.completed);
        status
    }

    fn complete_front(&mut self) {
        let f = self.flight.pop_front().unwrap();
        self.completed = f.serial;
        #[cfg(all(test, feature = "surface-tests"))]
        if let Some(b) = self.cx.trace.borrow_mut().boundary.as_mut() {
            b.events.push(surface_boundary::Event::Completed(f.serial));
        }
        for body in self.belt.finish(f.transfers) {
            self.reply(f.id, body);
        }
        if let (Some(ts), Some(sub)) = (&mut self.timestamps, f.timestamps) {
            for body in ts.finish(&self.cx, sub) {
                self.reply(f.id, body);
            }
        }
        self.publish_faults(self.completed);
    }

    fn wait_oldest(&mut self) -> Result<(), String> {
        let serial = self.flight[0].serial;
        self.cx.wait(serial).map_err(|e| {
            self.cx.observe(e);
            if e == vk::Result::TIMEOUT {
                "Vulkan completion timed out (TIMEOUT) and the device is taken as lost; fix: recover and rebuild".into()
            } else {
                inspection(e)
            }
        })
    }

    /// Records and submits one frame's work. `Err((refusal, true))` means the work may have
    /// reached the queue, so what it uses must outlive it.
    fn submit_work(
        &mut self,
        id: SubmissionId,
        frame: &Frame,
        work: encode::Work,
        #[cfg(feature = "borrowed-presentation")] target: Option<ffi::borrowed::Target>,
        staged: &Objects,
        pass_delta: &mut legacy::Cache,
    ) -> Result<present::Presentation, (Refusal, bool)> {
        let unavailable = |reason: String| {
            (
                Refusal {
                    command_index: 0,
                    reason,
                },
                false,
            )
        };
        self.settle();
        lap!(self.cx, Completion);
        let shown = self.mode.shown();
        if work == encode::Work::Surfaces {
            self.surface_live().map_err(unavailable)?;
            return if shown {
                Ok(present::Presentation::default())
            } else {
                self.acquire_surfaces(frame).map_err(|r| (r, false))
            };
        }
        if self.loss.is_none() && self.flight.len() == 3 {
            match self.wait_oldest() {
                Ok(()) => self.settle(),
                Err(reason) => self.mark_lost(reason),
            }
            lap!(self.cx, Wait);
        }
        self.surface_live().map_err(unavailable)?;
        if self.flight.len() == 3 {
            return Err(unavailable(
                "Vulkan queue unavailable; fix: advance or recover completion".into(),
            ));
        }
        let serial = self
            .serial
            .checked_add(1)
            .ok_or_else(|| unavailable("Vulkan serial exhausted".into()))?;
        let mut batch = if self.surfaces.is_empty() && shown {
            present::Presentation::default()
        } else {
            self.acquire_surfaces(frame).map_err(|r| (r, false))?
        };
        #[cfg(test)]
        if !self.surfaces.is_empty() {
            self.cx.laps.lap(laps::Phase::Acquire);
        }
        if !batch.skipped.is_empty()
            && batch.pictures.is_empty()
            && !work.records_after_skipped_acquires(frame)
        {
            return Ok(batch);
        }
        let encoder = match self.cx.begin::<M>(&self.command_pools) {
            Ok(encoder) => encoder,
            Err(e) => return Err((self.stopped(0, e.into()), false)),
        };
        self.counters.command_buffers(1);
        let mut recording = encode::Recording::new(&self.hazards, &batch.pictures);
        let resources = Resources {
            live: &self.objects,
            staged,
        };
        let mut passes = legacy::Passes {
            live: &self.passes,
            pending: pass_delta,
        };
        let pass_count = frame
            .commands
            .iter()
            .filter(|c| {
                matches!(
                    c,
                    Command::BeginRenderPass(..) | Command::BeginComputePass(..)
                )
            })
            .count();
        let mut ts_sub = if pass_count > 0
            && let Some(ts) = &mut self.timestamps
        {
            match ts.begin(&self.cx, &encoder.commands, pass_count) {
                Ok(sub) => Some(sub),
                Err(e) => {
                    drop(encoder);
                    return Err((self.stopped(0, e), false));
                }
            }
        } else {
            None
        };
        let recorded = recording.run(
            &encoder.commands,
            frame,
            &resources,
            &mut self.belt,
            &mut passes,
            &mut self.present_drawer,
            #[cfg(feature = "borrowed-presentation")]
            target.map(|target| (target, &self.formats)),
            ts_sub.as_mut(),
            &mut self.counters,
        );
        let encode::Recording {
            access,
            transfers,
            present_held,
            ..
        } = recording;
        let hazards = access.changes;
        let ended =
            recorded.and_then(|()| self.cx.end(&encoder.commands).map_err(|e| (0, e.into())));
        lap!(self.cx, End);
        if let Err((index, e)) = ended {
            #[cfg(all(test, feature = "surface-tests"))]
            if self.cx.trace.borrow().seed == trace::Seed::ForgetCredit {
                self.surfaces
                    .values_mut()
                    .for_each(present::Surface::forget_credit);
            }
            drop(encoder);
            self.belt.abort(transfers);
            return Err((self.stopped(index, e), false));
        }
        match self.cx.submit(&encoder.commands, serial, &batch) {
            Ok(()) => {}
            Err(ffi::SubmitError::Queue(vk::Result::ERROR_DEVICE_LOST)) => {
                // The submission counts as made: it is refused, and kept until lost-device
                // teardown behind the older submissions the loss faults.
                self.uncertain_surfaces(&batch, serial);
                let refusal = self.stopped(0, vk::Result::ERROR_DEVICE_LOST.into());
                self.serial = serial;
                self.flight.push_back(Flight {
                    serial,
                    id,
                    _encoder: encoder,
                    _unaccepted_passes: Some(std::mem::take(pass_delta)),
                    _present_held: present_held,
                    transfers,
                    timestamps: ts_sub,
                });
                return Err((refusal, true));
            }
            Err(ffi::SubmitError::Before(e) | ffi::SubmitError::Queue(e)) => {
                drop(encoder);
                self.belt.abort(transfers);
                return Err((self.stopped(0, e.into()), false));
            }
        }
        lap!(self.cx, Submit);
        self.counters.queue_submissions(1);
        self.counters.completion_signals(1);
        self.serial = serial;
        self.hazards.commit(hazards);
        self.belt.accepted(&transfers);
        #[cfg(test)]
        if self.cx.trace.borrow().seed == trace::Seed::OneIdleChunk {
            self.belt.quota.values_mut().for_each(|q| *q /= 3);
        }
        self.flight.push_back(Flight {
            serial,
            id,
            _encoder: encoder,
            _unaccepted_passes: None,
            _present_held: present_held,
            transfers,
            timestamps: ts_sub,
        });
        #[cfg(test)]
        if !self.surfaces.is_empty() {
            self.cx.laps.lap(laps::Phase::Commit);
        }
        self.present(&mut batch);
        #[cfg(test)]
        if !self.surfaces.is_empty() {
            self.cx.laps.lap(laps::Phase::Present);
        }
        Ok(batch)
    }

    /// Runs one frame. `Err` is the refusal its caller enqueues; `Ok` is a frame whose every
    /// reply is already enqueued.
    fn run(
        &mut self,
        id: SubmissionId,
        frame: &Frame,
        #[cfg(feature = "borrowed-presentation")] target: Option<ffi::borrowed::Target>,
    ) -> Result<(), Refusal> {
        self.heed();
        let changes = self.check(frame)?;
        lap!(self.cx, Check);
        #[cfg(debug_assertions)]
        {
            self.counters.validation_entries += changes.entries_visited();
            self.counters.validation_entries_kept += changes.entries_kept();
        }
        let mut pass_delta = legacy::Cache::default();
        let staged = match self.stage(frame, &mut pass_delta) {
            Ok(staged) => staged,
            Err(failed) => {
                // The earliest failure is the frame's answer. Where that failure is itself
                // the loss, `stopped` takes the loss path, once. Where a pipeline beside it
                // lost the device, the refusal is enqueued here, ahead of the loss it did
                // not meet, and the loss is then taken, once.
                let behind = failed.lost && !failed.error.lost();
                let refusal = self.stopped(failed.command, failed.error);
                if !behind {
                    return Err(refusal);
                }
                self.reply(id, ReplyBody::Refused(refusal));
                let lost = vk::Result::ERROR_DEVICE_LOST;
                self.cx.observe(lost);
                self.lose(ffi::Error::from(lost).reason());
                return Ok(());
            }
        };
        lap!(self.cx, Stage);
        let mut batch = present::Presentation::default();
        let shown = self.mode.shown();
        // Preflight has validated every present target.
        let windows_only = self.offscreen.is_empty();
        let work = encode::classify(frame.commands.iter(), |id| {
            shown && (windows_only || self.surfaces.contains_key(&id.0))
        });
        if work != encode::Work::None {
            match self.submit_work(
                id,
                frame,
                work,
                #[cfg(feature = "borrowed-presentation")]
                target,
                &staged,
                &mut pass_delta,
            ) {
                Ok(b) => batch = b,
                Err((refusal, submitted)) => {
                    if submitted {
                        let serial = self.serial;
                        self.retired
                            .extend(staged.into_values().map(|object| (serial, object)));
                    }
                    drop(pass_delta);
                    return Err(refusal);
                }
            }
            #[cfg(test)]
            if self.cx.trace.borrow().seed == trace::Seed::ExtraSubmit {
                let empty = Frame {
                    commands: vec![],
                    bytes: vec![],
                };
                self.submit_work(
                    id,
                    &empty,
                    encode::Work::Commands,
                    #[cfg(feature = "borrowed-presentation")]
                    None,
                    &staged,
                    &mut pass_delta,
                )
                .map_err(|(r, _)| r)?;
            }
        }
        self.passes.commit(pass_delta, self.serial);
        self.objects.extend(staged);
        self.table.commit(changes);
        let mut picture = None;
        for c in &frame.commands {
            match c {
                Command::Destroy(kind, h) => {
                    let object = self
                        .objects
                        .remove(&(*kind as u32, h.index))
                        .expect("validated live resource");
                    match &object {
                        Object::Texture(t) => self.hazards.remove_image(h.index, t),
                        Object::Buffer(_) => self.hazards.remove_buffer(h.index),
                        _ => {}
                    }
                    self.retired.push_back((self.serial, object));
                }
                Command::CreateRenderPipeline(h, _) => self.reply(id, ReplyBody::PipelineReady(*h)),
                Command::BeginRenderPass(pass) if self.timestamps.is_none() => self.reply(
                    id,
                    ReplyBody::PassTime {
                        pass: pass.pass,
                        nanos: None,
                    },
                ),
                Command::Present { target } => picture = Some(target),
                _ => {}
            }
        }
        #[cfg(all(test, feature = "surface-tests"))]
        if self.cx.trace.borrow().seed == trace::Seed::RefuseExecuted && batch.has_fault() {
            return Err(Refusal {
                command_index: 0,
                reason: "present failed after execution".into(),
            });
        }
        self.reply(id, ReplyBody::Committed);
        if let Some(picture) = picture {
            self.picture_receipt(id, picture, &batch);
        }
        self.answer_presents(id, batch);
        Ok(())
    }
}

/// A completion that cannot be read takes the device as lost, and its fault says to recover.
fn inspection(e: vk::Result) -> String {
    format!(
        "Vulkan completion could not be read ({e:?}) and the device is taken as lost; fix: recover and rebuild"
    )
}

fn identity(cx: &ffi::Context) -> AdapterIdentity {
    AdapterIdentity {
        // The interface's tag for Vulkan, which the reference reports on the same adapter.
        backend: 1,
        vendor: cx.properties.vendor_id,
        device: cx.properties.device_id,
    }
}

impl<M: Mode> Device for GraphicsQueue<M> {
    fn capabilities(&self) -> Capabilities {
        self.table.capabilities
    }
    fn generation(&self) -> u32 {
        self.table.generation
    }
    fn compiles_source(&self) -> bool {
        false
    }

    fn submit(&mut self, submission: SubmissionId, frame: &Frame) {
        #[cfg(test)]
        self.cx.laps.mark();
        if let Err(refusal) = self.run(
            submission,
            frame,
            #[cfg(feature = "borrowed-presentation")]
            None,
        ) {
            self.reply(submission, ReplyBody::Refused(refusal));
        }
        lap!(self.cx, Commit);
    }

    fn poll(&mut self) -> Vec<Reply> {
        self.settle();
        #[cfg(any(target_os = "android", feature = "frame-pacing", test))]
        if M::PACED {
            self.poll_timings();
            if let Some(deadline) = self.mode.pacing().deadlines.get_mut().upgrade() {
                deadline.set(None);
            }
        }
        lap!(self.cx, Poll);
        std::mem::take(&mut self.replies)
    }
}

#[cfg(test)]
use ffi::model;
#[cfg(feature = "surface-tests")]
#[doc(hidden)]
#[path = "../tests/support/host_window.rs"]
pub mod host_window;
#[cfg(test)]
#[path = "../tests/support/laps.rs"]
mod laps;
#[cfg(test)]
#[path = "../tests/support/pacing_driver.rs"]
mod pacing_driver;
#[cfg(test)]
#[path = "../tests/support/profile_tests.rs"]
mod profile_tests;
#[cfg(test)]
#[path = "../tests/support/tests.rs"]
mod tests;
#[cfg(any(test, feature = "surface-tests"))]
#[path = "../tests/support/trace.rs"]
mod trace;

#[cfg(all(test, feature = "corpus"))]
#[path = "../tests/support/corpus.rs"]
mod corpus;
#[cfg(all(test, feature = "corpus"))]
#[path = "../tests/support/fixtures.rs"]
mod fixtures;
#[cfg(all(test, feature = "corpus"))]
#[path = "../tests/support/lifetimes.rs"]
mod lifetimes;
#[cfg(all(test, feature = "corpus"))]
#[path = "../tests/support/qualification.rs"]
mod qualification;

#[cfg(all(test, feature = "surface-tests"))]
#[path = "../tests/support/surface_boundary.rs"]
mod surface_boundary;

#[cfg(all(test, feature = "surface-tests"))]
#[path = "../tests/support/surfaces.rs"]
mod surfaces;
