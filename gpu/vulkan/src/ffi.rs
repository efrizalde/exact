//! Vulkan calls. All handles belong to one graphics queue and its owning thread.
#![allow(unsafe_code)]

pub(crate) mod adapter;
#[cfg(feature = "runtime-creation")]
pub(super) mod provider;
#[cfg(feature = "runtime-creation")]
use provider::VulkanProvider;
mod buffer;
pub(super) use buffer::Buffer;
pub(super) mod clock;
mod commands;
mod compute;
#[cfg(any(target_os = "android", feature = "frame-pacing", test))]
pub(crate) use commands::DedicatedPools;
pub(crate) use commands::PoolCache;
use commands::SharedPool;
pub(super) use commands::{Encoder, OwnedEncoder};
#[cfg(feature = "borrowed-presentation")]
pub(crate) mod borrowed;
mod copies;
mod encode;
#[cfg(test)]
mod layer_fault;
mod legacy_barriers;
#[cfg(target_os = "android")]
pub(super) mod pacing;
mod pipelines;
pub(crate) mod present_draw;
#[cfg(all(test, feature = "corpus"))]
pub(crate) use pipelines::{Call, Turn, cpu};
pub(crate) use pipelines::{Compiler, Dealt, Made};
pub(crate) use present_draw::{PresentDrawer, PresentRotation, PresentTransient};
#[cfg(test)]
pub(crate) mod model;
mod render_pass;
#[cfg(any(target_os = "android", feature = "frame-pacing", test))]
mod reopen;
#[cfg(any(target_os = "android", feature = "frame-pacing", test))]
pub(super) use reopen::ReopenInstance;
mod resources;
pub(super) use resources::{Descriptor, Destroy, Image, Owned};
use resources::{Memory, MemoryPools};
mod submit;
#[cfg(test)]
pub(super) use submit::fence_slot;
mod swapchain;
pub(super) mod timestamps;
pub(super) mod transient;
#[cfg(all(test, feature = "surface-tests"))]
pub(crate) use swapchain::Window;
#[cfg(all(test, feature = "xlib-test", target_os = "linux"))]
pub(crate) mod xlib;
use crate::SurfacePlatform;
pub(super) use swapchain::{Chain, Configuration, NativeSurface};

use crate::profile::{Path, Profile};
use adapter::{Adapter, Extensions};
use ash::{Entry, ext, khr, vk};
use exact_gpu_device::Capabilities;
pub(super) use gpu_allocator::MemoryLocation;
use gpu_allocator::{
    AllocationSizes,
    vulkan::{Allocator, AllocatorCreateDesc},
};
use std::{
    cell::RefCell,
    ffi::CStr,
    rc::Rc,
    sync::{Arc, Mutex},
};

pub(super) type Result<T> = std::result::Result<T, vk::Result>;
pub(super) type Diagnostics = Mutex<Vec<String>>;

struct Instance {
    #[cfg(feature = "runtime-creation")]
    external: bool,
    api: u32,
    raw: ash::Instance,
    messenger: vk::DebugUtilsMessengerEXT,
    debug: Option<ext::debug_utils::Instance>,
    diagnostics: Arc<Diagnostics>,
    platform: Option<SurfacePlatform>,
    maintenance: bool,
    #[cfg(all(test, feature = "surface-tests"))]
    fixed_fifo: bool,
    _entry: Entry,
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: All devices have been dropped. The callback data outlives the messenger.
        unsafe {
            if let Some(debug) = &self.debug {
                debug.destroy_debug_utils_messenger(self.messenger, None);
            }
            self.raw.destroy_instance(None);
        }
    }
}

unsafe extern "system" fn diagnostic(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _kind: vk::DebugUtilsMessageTypeFlagsEXT,
    info: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    data: *mut std::ffi::c_void,
) -> vk::Bool32 {
    // SAFETY: Vulkan supplies a live message and Instance retains the callback log.
    let (log, message) = unsafe {
        (
            &*data.cast::<Diagnostics>(),
            CStr::from_ptr((*info).p_message),
        )
    };
    let message = message.to_string_lossy();
    // Plain queues reset completed buffers individually while their peers are in flight;
    // the boundary tests assert exact flags for both kinds of pool directly.
    if severity == vk::DebugUtilsMessageSeverityFlagsEXT::WARNING
        && _kind == vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE
        && message.contains("[ UNASSIGNED-BestPractices-vkCreateCommandPool-command-buffer-reset ]")
    {
        return vk::FALSE;
    }
    if let Ok(mut log) = log.lock() {
        log.push(format!("{severity:?}: {message}"));
    }
    vk::FALSE
}

impl Instance {
    fn open(
        validation: bool,
        platform: Option<SurfacePlatform>,
        #[cfg(feature = "runtime-creation")] provider: Option<&dyn VulkanProvider>,
    ) -> std::result::Result<Self, String> {
        // SAFETY: The platform Vulkan loader stays live through the version query
        // and Instance retains it for its whole lifetime.
        let (entry, api) = unsafe {
            let entry = Entry::load().map_err(|e| format!("Vulkan loader: {e}"))?;
            let api = entry
                .try_enumerate_instance_version()
                .map_err(|e| format!("query Vulkan loader version: {e:?}"))?
                .unwrap_or(vk::API_VERSION_1_0);
            (entry, api)
        };
        if api < vk::API_VERSION_1_1 {
            return Err("Vulkan 1.1 loader required; fix: update the Vulkan loader".into());
        }
        let api = api.min(vk::make_api_version(0, 1, 3, 4095));
        #[cfg(feature = "runtime-creation")]
        let api = provider.map_or(Ok(api), |p| provider::checked_version(p, api))?;
        #[cfg(test)]
        let api = crate::profile_tests::api(api);
        let diagnostics = Arc::new(Diagnostics::default());
        let layers = [c"VK_LAYER_KHRONOS_validation".as_ptr()];
        let mut extensions = Vec::new();
        let mut maintenance = false;
        let instance_extensions = || {
            // SAFETY: The live loader returns owned extension properties.
            unsafe { entry.enumerate_instance_extension_properties(None) }
                .map_err(|e| format!("enumerate Vulkan instance extensions: {e:?}"))
        };
        if let Some(platform) = platform {
            extensions.extend(platform.extensions().map(CStr::as_ptr));
            let available = instance_extensions()?;
            let has = |name: &CStr| {
                available
                    .iter()
                    .any(|e| e.extension_name_as_c_str() == Ok(name))
            };
            platform.listed(has)?;
            maintenance =
                has(ext::surface_maintenance1::NAME) && has(khr::get_surface_capabilities2::NAME);
            if maintenance {
                extensions.extend([
                    ext::surface_maintenance1::NAME.as_ptr(),
                    khr::get_surface_capabilities2::NAME.as_ptr(),
                ]);
            }
        }
        if validation {
            extensions.push(ext::debug_utils::NAME.as_ptr());
        }
        #[cfg(feature = "runtime-creation")]
        if let Some(provider) = provider {
            debug_assert!(
                platform.is_none(),
                "runtime creation uses an offscreen queue"
            );
            let requested = provider.instance_extensions();
            if !requested.is_empty() {
                let available = instance_extensions()?;
                for (index, &name) in requested.iter().enumerate() {
                    if !available
                        .iter()
                        .any(|e| e.extension_name_as_c_str() == Ok(name))
                    {
                        return Err(format!(
                            "runtime requires unavailable Vulkan extension {name:?}"
                        ));
                    }
                    if !(validation && name == ext::debug_utils::NAME)
                        && !requested[..index].contains(&name)
                    {
                        extensions.push(name.as_ptr());
                    }
                }
            }
        }
        // Core checks are on by default; synchronization and best-practice checks are added.
        let on = vk::TRUE;
        let setting = |name| {
            let mut setting = vk::LayerSettingEXT::default()
                .layer_name(c"VK_LAYER_KHRONOS_validation")
                .setting_name(name)
                .ty(vk::LayerSettingTypeEXT::BOOL32);
            setting.value_count = 1;
            setting.p_values = (&raw const on).cast();
            setting
        };
        let enabled = [
            setting(c"validate_sync"),
            setting(c"validate_best_practices"),
        ];
        let mut settings = vk::LayerSettingsCreateInfoEXT::default().settings(&enabled);
        let messenger = vk::DebugUtilsMessengerCreateInfoEXT::default()
            .message_severity(
                vk::DebugUtilsMessageSeverityFlagsEXT::WARNING
                    | vk::DebugUtilsMessageSeverityFlagsEXT::ERROR,
            )
            .message_type(
                vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                    | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                    | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
            )
            .pfn_user_callback(Some(diagnostic))
            .user_data(Arc::as_ptr(&diagnostics).cast_mut().cast());
        let mut creation_messenger = messenger;
        let app = vk::ApplicationInfo::default().api_version(api);
        #[cfg(test)]
        let app = if crate::model::matched().engine {
            app.application_name(c"wgpu")
                .application_version(1)
                .engine_name(c"wgpu-hal")
                .engine_version(2)
                .api_version(vk::API_VERSION_1_3.min(api))
        } else {
            app
        };
        #[cfg(test)]
        crate::model::matched().log(|| {
            let named = !app.p_engine_name.is_null();
            format!("instance: names an application and engine {named}, {app:?}")
        });
        let mut info = vk::InstanceCreateInfo::default()
            .application_info(&app)
            .enabled_extension_names(&extensions);
        if validation {
            info = info
                .enabled_layer_names(&layers)
                .push_next(&mut settings)
                .push_next(&mut creation_messenger);
        }
        // SAFETY: The owned entry and callback data outlive the instance.
        let create = || {
            unsafe { entry.create_instance(&info, None) }
            .map_err(|e| format!("create Vulkan instance: {e:?}; fix: provide a Vulkan 1.1 loader and any requested layer"))
        };
        #[cfg(feature = "runtime-creation")]
        let create = || {
            if let Some(provider) = provider {
                // SAFETY: The entry and callback data move into Instance. The provider
                // transfers the instance and uses this entry's dispatch table.
                unsafe {
                    let handle = provider.create_instance(&entry, &info)?;
                    if handle == vk::Instance::null() {
                        return Err("runtime returned a null Vulkan instance".into());
                    }
                    Ok(ash::Instance::load(entry.static_fn(), handle))
                }
            } else {
                create()
            }
        };
        let raw = create()?;
        // Enabling the messenger that collects these diagnostics is itself reported once.
        diagnostics.lock().unwrap().retain(|m| {
            !m.contains("BestPractices-vkCreateInstance-specialuse-extension-debugging")
        });
        let mut instance = Self {
            #[cfg(feature = "runtime-creation")]
            external: provider.is_some(),
            api,
            raw,
            messenger: vk::DebugUtilsMessengerEXT::null(),
            debug: None,
            diagnostics,
            platform,
            maintenance,
            #[cfg(all(test, feature = "surface-tests"))]
            fixed_fifo: false,
            _entry: entry,
        };
        if validation {
            let debug = ext::debug_utils::Instance::new(&instance._entry, &instance.raw);
            // SAFETY: The enabled extension, name pointers and retained callback log belong to the instance.
            instance.messenger = unsafe { debug.create_debug_utils_messenger(&messenger, None) }
                .map_err(|e| format!("create Vulkan diagnostics: {e:?}"))?;
            instance.debug = Some(debug);
        }
        Ok(instance)
    }
}

/// Borrowed handles for a runtime graphics binding. Valid only until device
/// destruction or loss. The backend owns queue submission. Retire objects
/// created from the binding before recovering or destroying the device.
#[cfg(any(feature = "runtime-creation", feature = "borrowed-presentation"))]
pub struct VulkanBinding {
    pub instance: vk::Instance,
    pub physical_device: vk::PhysicalDevice,
    pub device: vk::Device,
    pub queue_family_index: u32,
    pub queue_index: u32,
}

#[cfg(any(feature = "runtime-creation", feature = "borrowed-presentation"))]
impl crate::VulkanDevice {
    /// Identify the device and graphics queue on which an external host can lend images.
    /// Reacquire the binding after device recovery.
    pub fn binding(&self) -> std::result::Result<VulkanBinding, String> {
        self.surface_live()?;
        Ok(VulkanBinding {
            instance: self.cx.instance.raw.handle(),
            physical_device: self.cx.physical,
            device: self.cx.raw.handle(),
            queue_family_index: self.cx.family,
            queue_index: 0,
        })
    }
}

pub(super) struct Context {
    raw: ash::Device,
    instance: Rc<Instance>,
    idle_wait: RefCell<Option<std::sync::mpsc::Receiver<Result<()>>>>,
    pub native_loss: std::cell::Cell<bool>,
    physical: vk::PhysicalDevice,
    wsi: Option<swapchain::Wsi>,
    queue: vk::Queue,
    family: u32,
    commands: RefCell<SharedPool>,
    cache: vk::PipelineCache,
    semaphore: vk::Semaphore,
    fences: [vk::Fence; 3],
    memory: RefCell<Option<MemoryPools>>,
    extensions: Extensions,
    pub profile: Profile,
    pub properties: vk::PhysicalDeviceProperties,
    pub max_buffer_size: u64,
    #[cfg(all(test, feature = "corpus"))]
    pub driver: vk::PhysicalDeviceDriverProperties<'static>,
    #[cfg(any(test, feature = "surface-tests"))]
    pub trace: Rc<RefCell<crate::trace::Trace>>,
    #[cfg(test)]
    pub laps: crate::laps::Laps,
    /// What makes the device's pipelines, on this thread and on its kept threads.
    compiler: Arc<Compiler>,
}

impl Drop for Context {
    fn drop(&mut self) {
        if self.idle_wait.get_mut().is_some() {
            // The worker can still be using this device. Raw handles have no Rust
            // destructor. Keep their allocator, instance, callback and loader as well.
            std::mem::forget(self.memory.get_mut().take());
            std::mem::forget(self.instance.clone());
            return;
        }
        #[cfg(all(test, feature = "surface-tests"))]
        if let Some(b) = &mut self.trace.borrow_mut().boundary {
            b.destroyed_device = true;
        }
        // SAFETY: The executor drained its one queue, and every resource holding Context is gone.
        unsafe {
            self.raw.destroy_semaphore(self.semaphore, None);
            for fence in self.fences {
                self.raw.destroy_fence(fence, None);
            }
            self.raw.destroy_pipeline_cache(self.cache, None);
            let pool = self.commands.get_mut().handle();
            if pool != vk::CommandPool::null() {
                native!(self, DestroyPool);
                self.raw.destroy_command_pool(pool, None);
            }
            self.memory.get_mut().take();
            self.raw.destroy_device(None);
        }
    }
}

/// A selected physical device and the instance that owns it. Logical device
/// creation can wait until the host has checked this adapter's properties.
pub struct VulkanAdapter {
    instance: Rc<Instance>,
    adapter: Adapter,
    requested: Capabilities,
    validation: bool,
    timeline: bool,
}

impl VulkanAdapter {
    pub fn select(
        requested: Capabilities,
        platform: Option<SurfacePlatform>,
    ) -> std::result::Result<Self, String> {
        Self::configured::<crate::presentation_mode::Plain>(false, true, requested, platform)
    }

    pub(super) fn configured<M: crate::Mode>(
        validation: bool,
        timeline: bool,
        requested: Capabilities,
        platform: Option<SurfacePlatform>,
    ) -> std::result::Result<Self, String> {
        let instance = Rc::new(Instance::open(
            validation,
            platform,
            #[cfg(feature = "runtime-creation")]
            None,
        )?);
        let adapter = Adapter::select::<M>(&instance, timeline, requested)?;
        Ok(Self {
            instance,
            adapter,
            requested,
            validation,
            timeline,
        })
    }

    pub fn properties(&self) -> &vk::PhysicalDeviceProperties {
        &self.adapter.properties
    }

    /// Absent on Vulkan 1.1 adapters without driver properties.
    pub fn driver_id(&self) -> Option<vk::DriverId> {
        self.adapter.driver_id
    }

    pub fn open(self) -> std::result::Result<crate::VulkanDevice, String> {
        self.open_as::<crate::presentation_mode::Plain>(&[])
            .map(|(device, _)| device)
    }

    /// Opens the device with a pipeline cache that begins with these bytes: none, or bytes
    /// the caller has checked against this adapter and that this driver exported (the
    /// precondition of [`crate::VulkanDevice::with_trusted_pipeline_cache`]). Beside the
    /// device is the driver's refusal of them, after which the cache began empty.
    pub(super) fn open_as<M: crate::Mode>(
        self,
        cache: &[u8],
    ) -> std::result::Result<(crate::GraphicsQueue<M>, Option<vk::Result>), String> {
        let (cx, refused) = Context::on_adapter::<M>(
            self.instance,
            self.adapter,
            self.requested,
            cache,
            #[cfg(feature = "runtime-creation")]
            None,
        )?;
        let device = crate::GraphicsQueue::<M>::from_context(
            cx,
            self.requested,
            self.validation,
            self.timeline,
        )?;
        Ok((device, refused))
    }
}

impl Context {
    #[cfg(all(test, feature = "surface-tests"))]
    pub fn walk_context(
        fenced: bool,
        requested: Capabilities,
    ) -> std::result::Result<Rc<Self>, String> {
        let mut instance = Instance::open(
            true,
            Some(SurfacePlatform::Headless),
            #[cfg(feature = "runtime-creation")]
            None,
        )?;
        // A fixed FIFO swapchain can pass maintenance fences without requesting a list
        // of switchable modes, even on a headless surface with an empty compatibility list.
        instance.fixed_fifo = fenced;
        Self::on_instance::<crate::presentation_mode::Plain>(Rc::new(instance), false, requested)
    }

    pub fn reopen<M: crate::Mode>(
        &self,
        timeline: bool,
        requested: Capabilities,
    ) -> std::result::Result<Rc<Self>, String> {
        #[cfg(all(test, feature = "surface-tests"))]
        self.inject(Point::Reopen)
            .map_err(|e| format!("open Vulkan device: {e:?}"))?;
        Self::on_instance::<M>(self.instance.clone(), timeline, requested)
    }

    fn on_instance<M: crate::Mode>(
        instance: Rc<Instance>,
        timeline: bool,
        requested: Capabilities,
    ) -> std::result::Result<Rc<Self>, String> {
        #[cfg(feature = "runtime-creation")]
        if instance.external {
            return Err("recreate the runtime session and Vulkan device together".into());
        }
        let a = Adapter::select::<M>(&instance, timeline, requested)?;
        Self::on_adapter::<M>(
            instance,
            a,
            requested,
            &[],
            #[cfg(feature = "runtime-creation")]
            None,
        )
        .map(|(cx, _)| cx)
    }

    fn on_adapter<M: crate::Mode>(
        instance: Rc<Instance>,
        a: Adapter,
        requested: Capabilities,
        cache: &[u8],
        #[cfg(feature = "runtime-creation")] provider: Option<&dyn VulkanProvider>,
    ) -> std::result::Result<(Rc<Self>, Option<vk::Result>), String> {
        let platform = instance.platform;
        let (raw, queue) = a.create::<M>(
            &instance,
            requested,
            #[cfg(feature = "runtime-creation")]
            provider,
        )?;
        let extensions = Extensions::load(a.profile, &instance.raw, &raw);
        let wsi = platform.map(|_| swapchain::Wsi::new(&instance, &raw, &a));
        let mut device = Self {
            wsi,
            instance,
            queue,
            extensions,
            idle_wait: Default::default(),
            native_loss: Default::default(),
            physical: a.physical,
            profile: a.profile,
            properties: a.properties,
            max_buffer_size: a.max_buffer_size,
            #[cfg(all(test, feature = "corpus"))]
            driver: a.driver,
            #[cfg(any(test, feature = "surface-tests"))]
            trace: Default::default(),
            #[cfg(test)]
            laps: Default::default(),
            compiler: Arc::new(Compiler::new(raw.clone(), vk::PipelineCache::null())),
            raw,
            family: a.family,
            commands: RefCell::new(SharedPool::new(vk::CommandPool::null())),
            cache: vk::PipelineCache::null(),
            semaphore: vk::Semaphore::null(),
            fences: [vk::Fence::null(); 3],
            memory: RefCell::new(None),
        };
        let refused = device
            .prepare::<M>(cache)
            .map_err(|e| format!("initialize Vulkan queue: {e:?}"))?;
        device.compiler = Arc::new(Compiler::new(device.raw.clone(), device.cache));
        let allocator = || {
            Allocator::new(&AllocatorCreateDesc {
                instance: device.instance.raw.clone(),
                device: device.raw.clone(),
                physical_device: a.physical,
                debug_settings: Default::default(),
                buffer_device_address: false,
                allocation_sizes: AllocationSizes::new(16 << 20, 4 << 20),
            })
            .map_err(|e| format!("initialize Vulkan memory: {e}"))
        };
        // Staging and local resources use disjoint memory blocks, including on unified devices.
        *device.memory.get_mut() = Some(MemoryPools {
            device: allocator()?,
            staging: allocator()?,
        });
        Ok((Rc::new(device), refused))
    }

    /// Prepares the shared pool where used, the cache and the completion objects.
    /// The cache begins with `saved`. When the driver refuses those bytes, the
    /// cache begins empty and the driver's result is returned.
    fn prepare<M: crate::Mode>(&mut self, saved: &[u8]) -> Result<Option<vk::Result>> {
        #[cfg(test)]
        let dealt = (!saved.is_empty())
            .then(crate::model::refused_saved_cache)
            .flatten();
        #[cfg(not(test))]
        let dealt = None;
        let mut refused = None;
        // SAFETY: The initial queue has no work. The cache's first bytes are none, or
        // bytes this driver exported, which the caller of
        // `with_trusted_pipeline_cache` vouched for.
        unsafe {
            if !M::PACED {
                let info = self.command_pool_info(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
                native!(self, CreatePool);
                let pool = self.raw.create_command_pool(&info, None)?;
                *self.commands.get_mut() = SharedPool::new(pool);
            }
            let begin = |bytes: &[u8]| {
                let info = vk::PipelineCacheCreateInfo::default().initial_data(bytes);
                self.raw.create_pipeline_cache(&info, None)
            };
            let made = dealt.map_or_else(|| begin(saved), Err);
            self.cache = match made {
                Err(e) if !saved.is_empty() => {
                    refused = Some(e);
                    begin(&[])?
                }
                made => made?,
            };
            if self.profile.completion != Path::Legacy {
                let mut ty = vk::SemaphoreTypeCreateInfo::default()
                    .semaphore_type(vk::SemaphoreType::TIMELINE);
                self.semaphore = self.raw.create_semaphore(
                    &vk::SemaphoreCreateInfo::default().push_next(&mut ty),
                    None,
                )?;
            } else {
                for fence in &mut self.fences {
                    *fence = self
                        .raw
                        .create_fence(&vk::FenceCreateInfo::default(), None)?;
                }
            }
        }
        Ok(refused)
    }

    pub fn diagnostic_log(&self) -> Arc<Diagnostics> {
        self.instance.diagnostics.clone()
    }

    pub fn take_diagnostics(&self) -> Vec<String> {
        std::mem::take(&mut *self.instance.diagnostics.lock().unwrap())
    }

    pub fn format_features(&self, format: vk::Format) -> vk::FormatProperties {
        // SAFETY: The physical device belongs to this instance.
        let properties = unsafe {
            self.instance
                .raw
                .get_physical_device_format_properties(self.physical, format)
        };
        #[cfg(test)]
        let properties = crate::model::format(format, properties);
        properties
    }

    pub fn image_limits(
        &self,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
    ) -> Result<vk::ImageFormatProperties> {
        // SAFETY: The physical device and format belong to this instance and match create_image.
        let limits = unsafe {
            self.instance
                .raw
                .get_physical_device_image_format_properties(
                    self.physical,
                    format,
                    vk::ImageType::TYPE_2D,
                    vk::ImageTiling::OPTIMAL,
                    usage,
                    vk::ImageCreateFlags::empty(),
                )
        }?;
        #[cfg(test)]
        let limits = crate::model::image_limits(format, usage, limits);
        Ok(limits)
    }
}

impl<M: crate::Mode> crate::GraphicsQueue<M> {
    /// Registers baked shaders, all of the call's records or none.
    ///
    /// # Safety
    ///
    /// Each record's words passed the pinned SPIR-V validator: they are this build's bake
    /// output or a manifest that bake wrote. Here a record is checked for corruption, for the
    /// shape of its module and its entry points, and for device limits, not for the rest of
    /// the validator's rules, which `vkCreateShaderModule` requires.
    pub unsafe fn register_shaders(
        &mut self,
        artifacts: Vec<exact_gpu_manifest::vulkan::BakedVulkanShader>,
    ) -> std::result::Result<(), String> {
        self.register(artifacts)
    }

    /// Registers the validated artifact identified by an independent build-time pin.
    ///
    /// # Safety
    ///
    /// The pin must be the lowercase SHA-256 of a manifest from a trusted Vulkan
    /// bake whose SPIR-V was validated. It must be independent of the input bytes.
    pub unsafe fn register_pinned_manifest(
        &mut self,
        bytes: &[u8],
        pin: &str,
    ) -> std::result::Result<(), String> {
        self.register(crate::host::pinned_manifest(bytes, pin)?)
    }

    /// Opens the device with the pipeline cache [`Self::save_pipeline_cache`] saved (LLP 1187
    /// D3). Bytes that are too long, corrupted, of another version, or saved on another
    /// device or driver are refused by name in [`Self::pipeline_cache`] and ignored, as are
    /// bytes the driver itself refuses: the device begins with an empty cache, as it does
    /// with none.
    ///
    /// # Safety
    ///
    /// `saved` is, unaltered, an envelope that [`Self::save_pipeline_cache`] returned to this
    /// application on this device, and since then it has been kept only where no other
    /// party can write: the application's private storage, not shared or external storage,
    /// and not anything received from elsewhere. The driver requires a cache's first bytes
    /// to be bytes it exported, and nothing here can establish that: the envelope's digest
    /// is unkeyed, so it finds damage, not a payload rewritten on purpose and sealed again.
    pub unsafe fn with_trusted_pipeline_cache(
        requested: Capabilities,
        saved: &[u8],
    ) -> std::result::Result<Self, String> {
        Self::open_cached(requested, false, Some(saved))
    }
}

#[cfg(all(test, feature = "corpus"))]
#[test]
#[ignore = "requires a Vulkan device"]
fn pinned_manifest_registration_refuses_a_resealed_module() {
    use crate::corpus::{installed, native, pinned_fixture, reseal};
    use exact_gpu_manifest::{encode_vulkan_manifest, sha256};

    let entries = pinned_fixture();
    let manifest = encode_vulkan_manifest(&entries).unwrap();
    assert!(crate::host::census_manifest(&manifest).is_err());
    let pin = crate::host::hex(sha256(&manifest));
    let different = reseal(entries.clone());
    let mut device = native(Capabilities::default());
    // SAFETY: The pin comes from the trusted bake and is independent of the resealed input.
    let refused = unsafe {
        device.register_pinned_manifest(&manifest, &pin).unwrap();
        device
            .register_pinned_manifest(&different, &pin)
            .unwrap_err()
    };
    assert!(
        refused.starts_with("Vulkan manifest differs from this build's pin"),
        "{refused}"
    );
    assert_eq!(installed(&device), entries);
}

#[cfg(all(test, feature = "corpus"))]
pub(crate) use crate::native_result::failure;
pub(crate) use crate::native_result::{Error, Point, SubmitError};

impl Context {
    /// A generation is lost once: the result that first loses it is its one terminal
    /// observation, and a loss met again, as by a read of an older frame's completion on the
    /// loss path, records nothing more.
    pub fn observe(&self, result: vk::Result) {
        if result == vk::Result::ERROR_DEVICE_LOST && !self.native_loss.replace(true) {
            #[cfg(test)]
            {
                self.trace.borrow_mut().losses_observed += 1;
            }
            #[cfg(all(test, feature = "surface-tests"))]
            if let Some(b) = &mut self.trace.borrow_mut().boundary {
                b.events.push(crate::surface_boundary::Event::TerminalLoss);
            }
        }
    }

    fn inject(&self, _point: Point) -> Result<()> {
        #[cfg(any(test, feature = "surface-tests"))]
        {
            let scripted = self.trace.borrow_mut().fire(_point);
            if let Some(e) = scripted {
                #[cfg(test)]
                crate::trace::injected();
                #[cfg(test)]
                if e == vk::Result::ERROR_DEVICE_LOST {
                    // The physical driver under the boundary remains live.
                    #[cfg(all(test, feature = "surface-tests"))]
                    self.settle_simulated_loss()
                        .expect("physical queue and fences must settle before dealing device loss");
                    #[cfg(not(feature = "surface-tests"))]
                    self.queue_idle()
                        .expect("physical queue must settle before dealing device loss");
                }
                #[cfg(all(test, feature = "surface-tests"))]
                if !matches!(_point, Point::Acquire | Point::Present | Point::CreateChain) {
                    self.boundary(|b| b.returned(_point, e));
                }
                return Err(e);
            }
        }
        Ok(())
    }

    fn count(&self, _created: bool) {
        #[cfg(test)]
        self.trace.borrow_mut().count(_created);
    }
}
