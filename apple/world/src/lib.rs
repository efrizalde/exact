//! Apple World Host link unit (LLP 1187.000): consolidates UIKit/AppKit world
//! hosting onto `exact-game-mount`, `exact-game-host`, `exact-gpu-metal::HostLayer`,
//! and `exact-gpu-metal::MetalFrameExecutor`.
//!
//! Holds zero process-global mutable state (P12); every resource is owned by
//! [`WorldSession`].

pub mod clocks;
#[allow(unsafe_code)]
pub mod ffi;
pub mod host;
pub mod hosted;
pub mod rendered;
pub mod store;

pub use clocks::AppleClocks;
#[cfg(target_vendor = "apple")]
pub use host::AppleMetalHost;
pub use host::AppleWindow;
#[cfg(any(feature = "fixture", not(target_vendor = "apple")))]
pub use host::{HeadlessHost, NullDevice};
pub use hosted::{AppleDeviceEvent, HostedWorld};
pub use rendered::RenderedWorld;
pub use store::SaveStore;

use exact_game_core::{Game, Identity, PointerPhase, Sim};
use exact_game_host::{Level, Made, Refusal, Registered, ViewFacts, WallTime};
use exact_game_mount::{channel, FrameHost, Handle, Launch, Mount, Notices, Posted, WindowId};
use host::Status;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Maximum UTF-8 byte length of a single `exactSurface` JSON record or
/// `postMessage` text command across the world host boundary.
pub const MAX_RECORD_BYTES: usize = exact_game_host::MAX_RECORD_BYTES;

/// Maximum number of queued inputs/posts buffered before the frame thread drains them.
pub const MAX_PENDING_POSTS: usize = exact_game_host::MAX_INPUTS;

/// Maximum projected 3D-to-2D world anchors carried across one frame hand-off.
pub const MAX_ANCHORS: usize = 128;

const REST_BOUND: Duration = Duration::from_millis(250);

pub use exact_game_host::{
    project_world_anchor, AnchorTable, WorldAnchor, WorldHaptic, HAPTIC_IMPACT_HEAVY,
    HAPTIC_IMPACT_LIGHT, HAPTIC_IMPACT_MEDIUM, HAPTIC_NOTIFY_ERROR, HAPTIC_NOTIFY_SUCCESS,
    HAPTIC_NOTIFY_WARNING, HAPTIC_SELECTION, MAX_PENDING_HAPTICS,
};

/// Producer implemented by a mounted game world to supply plain JSON surface
/// records for `exactSurface(<name>)`, optional projected 3D world anchors,
/// optional haptic cues, and its inbound message topic.
pub trait WorldSurface: Send + 'static {
    /// Topic used when delivering `postMessage(text, surface)` into `Sim`.
    fn command_topic(&self) -> &str;

    /// Returns a newer plain JSON object string (`<= MAX_RECORD_BYTES`) when
    /// the surface record changed since the previous frame, or `None`.
    fn record(&mut self, sim: &Sim) -> Option<String>;

    /// Projects world-space callout anchors into logical UIKit view points.
    /// Updating anchors never triggers an `exactSurface` JSON commit.
    fn anchors(&mut self, _sim: &Sim, _view_points: [f64; 2]) -> Vec<WorldAnchor> {
        Vec::new()
    }

    /// Drains any synchronized haptic cues produced by the latest ticks.
    fn take_haptics(&mut self, _sim: &Sim) -> Vec<WorldHaptic> {
        Vec::new()
    }

    /// The topic on which the game is told, once, how long it was away: a
    /// `u64` of whole milliseconds on the first tick after an absence ends,
    /// or after a mount restores a save taken while it was away. None tells
    /// nothing.
    fn absence_topic(&self) -> Option<&str> {
        None
    }
}

/// Single-slot coalescing anchor mailbox shared between the world thread and main.
pub type AnchorSlot = Arc<Mutex<Option<Vec<WorldAnchor>>>>;

/// Bounded FIFO haptic queue drained by the main thread on wakeup.
pub type HapticQueue = Arc<Mutex<Vec<WorldHaptic>>>;

/// Optional session-owned real-time audio pull node (`LLP 1227 D2`, `P9`, `P12`).
pub type AudioSlot = Arc<Mutex<Option<Arc<dyn exact_game_host::AudioPull>>>>;

/// A session's side channels, handed to a registered world's constructor.
#[derive(Clone)]
pub struct Sides {
    status: Arc<Status>,
    pub anchors: AnchorSlot,
    pub haptics: HapticQueue,
    pub audio: AudioSlot,
    pub wake: Arc<dyn Fn() + Send + Sync>,
    /// Optional per-session non-fatal fault sink (LLP 1209.004 D1, LLP 1221.000 D3.3).
    pub fault_sink: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    /// Optional baked shader bundle attached by the generated world table (LLP 1221.000 D4.3).
    pub shaders: Option<&'static [u8]>,
    /// Optional baked multi-family asset bundle (`EXASBND1`) attached by the generated
    /// world table for worlds declaring `assets = true` (LLP 1226.001 D3).
    pub assets: Option<&'static [u8]>,
    /// Negotiated GPU capabilities granted by the live device before `make` (LLP 1226.001 D1, Z3).
    pub capabilities: exact_gpu_device::Capabilities,
    /// A behaviour broken on purpose in the world these sides are handed to.
    #[cfg(test)]
    pub(crate) seed: hosted::Seed,
}

impl Sides {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            status: Arc::default(),
            anchors: Arc::default(),
            haptics: Arc::default(),
            audio: Arc::default(),
            wake,
            fault_sink: None,
            shaders: None,
            assets: None,
            capabilities: exact_gpu_device::Capabilities::default(),
            #[cfg(test)]
            seed: hosted::Seed::None,
        }
    }

    /// Attaches a per-session fault sink for terminal world refusals and caught
    /// frame-thread panics (zero global state; unconfigured sessions pay nothing).
    pub fn with_fault_sink(mut self, sink: Arc<dyn Fn(&str) + Send + Sync>) -> Self {
        self.fault_sink = Some(sink);
        self
    }
}

/// Constructs a registered world from the mount's JSON arguments, the stored
/// envelope verbatim (A14), the mount's wall time and the session's side channels.
pub type WorldMake =
    fn(&str, Option<&[u8]>, WallTime, Sides) -> Result<Made<AppleDeviceEvent>, Refusal>;

/// One surface of the app's world table.
pub struct WorldRow {
    pub surface: &'static str,
    pub make: WorldMake,
}

/// Defines `exact_world_mount` (`exact_world.h`) over an app's world table,
/// one row a `worlds` entry of its manifest: `"surface" => make`, where `make`
/// is a [`WorldMake`]. The Apple build writes the one invocation an app's
/// archive holds, in a crate of its own that links only the worlds its
/// manifest names (A8); this crate defines no `exact_world_mount` itself, so an
/// app with no world links none of this.
#[doc(hidden)]
#[macro_export]
macro_rules! __world_row {
    ($surface:literal => $make:path) => {
        $crate::WorldRow {
            surface: $surface,
            make: $make,
        }
    };
    ($surface:literal => $make:path => $shaders:expr) => {
        $crate::WorldRow {
            surface: $surface,
            make: |args, kept, at, mut sides| {
                sides.shaders = ::core::option::Option::Some($shaders);
                $make(args, kept, at, sides)
            },
        }
    };
    ($surface:literal => $make:path => $shaders:expr => $assets:expr) => {
        $crate::WorldRow {
            surface: $surface,
            make: |args, kept, at, mut sides| {
                sides.shaders = ::core::option::Option::Some($shaders);
                sides.assets = ::core::option::Option::Some($assets);
                $make(args, kept, at, sides)
            },
        }
    };
}

#[macro_export]
macro_rules! world_table {
    ($($surface:literal => $make:path $(=> $shaders:expr $(=> $assets:expr)?)?),* $(,)?) => {
        /// Mounts the world a surface of the app's world table names; see
        /// `exact_world.h`.
        ///
        /// # Safety
        /// As [`exact_apple_world::ffi::mount_c`].
        #[no_mangle]
        #[allow(clippy::too_many_arguments)]
        pub unsafe extern "C" fn exact_world_mount(
            surface_name: *const u8,
            surface_name_len: usize,
            save_dir: *const u8,
            save_dir_len: usize,
            metal_layer: *mut ::std::ffi::c_void,
            width_px: u32,
            height_px: u32,
            scale: f32,
            wake_context: usize,
            wake_signal: ::std::option::Option<extern "C" fn(usize)>,
            wake_release: ::std::option::Option<extern "C" fn(usize)>,
        ) -> *mut $crate::ffi::ExactWorldHandle {
            const SURFACES: &[$crate::WorldRow] = &[
                $($crate::__world_row!($surface => $make $(=> $shaders $(=> $assets)?)?)),*
            ];
            // SAFETY: The caller's guarantees are passed on unchanged.
            unsafe {
                $crate::ffi::mount_c(
                    SURFACES,
                    surface_name,
                    surface_name_len,
                    save_dir,
                    save_dir_len,
                    metal_layer,
                    [width_px, height_px],
                    scale,
                    wake_context,
                    wake_signal,
                    wake_release,
                )
            }
        }
    };
}

/// Session-owned handle to one mounted world running on `exact-game-mount`.
/// Dropping [`WorldSession`] unmounts the world and joins its frame thread.
pub struct WorldSession {
    surface_name: String,
    handle: Mutex<Handle<AppleDeviceEvent, AppleWindow>>,
    window_id: WindowId,
    clocks: AppleClocks,
    view_state: Mutex<([u32; 2], f32, [f32; 4])>,
    stashed_record: Mutex<Option<String>>,
    anchors: AnchorSlot,
    haptics: HapticQueue,
    audio: AudioSlot,
    status: Arc<Status>,
    thread: Option<JoinHandle<()>>,
}

pub(crate) fn sanitize_safe_area(safe: [f32; 4]) -> [f32; 4] {
    safe.map(|v| if v.is_finite() && v > 0.0 { v } else { 0.0 })
}

pub(crate) fn view_facts_with_safe(pixels: [u32; 2], scale: f32, safe: [f32; 4]) -> ViewFacts {
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let w = pixels[0].clamp(1, 8_192) as f32;
    let h = pixels[1].clamp(1, 8_192) as f32;
    ViewFacts {
        points: [w / s, h / s],
        scale: s,
        safe: sanitize_safe_area(safe),
    }
}

pub(crate) fn view_facts(pixels: [u32; 2], scale: f32) -> ViewFacts {
    view_facts_with_safe(pixels, scale, [0.0; 4])
}

/// Where a mount's save comes from and where its saves go (A14).
enum Kept {
    /// A save handed in, or none; saves stay with the session.
    Given(Option<Vec<u8>>),
    /// A directory of the app's for the world's files, or none.
    Store(Option<PathBuf>),
}

impl Kept {
    /// On the frame thread: the store, locked, and the save to mount.
    fn open(self, surface: &str) -> Result<(Option<SaveStore>, Option<Vec<u8>>), Refusal> {
        match self {
            Kept::Given(kept) => Ok((None, kept)),
            Kept::Store(None) => Ok((None, None)),
            Kept::Store(Some(dir)) => {
                let store = SaveStore::open(&dir, surface)?;
                let kept = store.load()?;
                Ok((Some(store), kept))
            }
        }
    }
}

/// Opens the mount on the frame thread and runs it until it retires. A
/// construction refusal is stored and announced through the wake.
fn run<D, H, M>(
    host: H,
    device: D,
    notices: Notices<AppleDeviceEvent, AppleWindow>,
    launch: Launch<'_, M, AppleWindow>,
    status: &Status,
    wake: &(dyn Fn() + Send + Sync),
) where
    D: exact_gpu_device::Device,
    H: FrameHost<D, Window = AppleWindow>,
    M: FnOnce(&str, Option<&[u8]>, WallTime) -> Result<Made<AppleDeviceEvent>, Refusal>,
{
    match Mount::open(host, device, notices, launch) {
        Ok(Some(mut mount)) => {
            status.ready.store(true, Ordering::SeqCst);
            // The view may already have drained construction wakes, before input was ready.
            if status.wants_gamepad.load(Ordering::SeqCst) {
                wake();
            }
            // A failed turn reaches the host as a refusal before the mount closes.
            if let Err(failed) = mount.run(REST_BOUND) {
                status.report_terminal_fault(&failed.why.0);
            }
        }
        Ok(None) => {}
        Err(why) => {
            let text = why.0.clone();
            status.refuse(why);
            status.report_terminal_fault(&text);
            wake();
        }
    }
}

fn bind_caps<M>(
    make: M,
    caps: exact_gpu_device::Capabilities,
) -> impl FnOnce(&str, Option<&[u8]>, WallTime) -> Result<Made<AppleDeviceEvent>, Refusal>
where
    M: FnOnce(
        &str,
        Option<&[u8]>,
        WallTime,
        exact_gpu_device::Capabilities,
    ) -> Result<Made<AppleDeviceEvent>, Refusal>,
{
    move |args, kept, at| make(args, kept, at, caps)
}

impl WorldSession {
    /// Mounts `HostedWorld<S>` on a frame thread with the headless host. Returns
    /// at once; the first record arrives through the wake.
    #[cfg(any(feature = "fixture", not(target_vendor = "apple")))]
    pub fn start<G, S>(
        surface_name: impl Into<String>,
        args: G::Args,
        seed: u64,
        identity: Identity,
        surface: S,
        wake: Arc<dyn Fn() + Send + Sync>,
        kept: Option<Vec<u8>>,
    ) -> Result<Self, String>
    where
        G: Game,
        G::Args: Send + 'static,
        S: WorldSurface,
    {
        let sides = Sides::new(wake);
        let given = sides.clone();
        Self::open(
            surface_name.into(),
            AppleWindow::Headless,
            view_facts([390, 844], 1.0),
            sides,
            Kept::Given(kept),
            move |_args, kept, at, _caps| {
                HostedWorld::make::<G>(args, seed, identity, surface, given, kept, at)
            },
        )
    }

    /// Mounts `HostedWorld<S>` over Apple Metal (`AppleMetalHost` +
    /// `MetalFrameExecutor` + `HostLayer` or a standalone offscreen `CAMetalLayer`,
    /// LLP 1187.000 A1, A2, A15). Returns at once.
    #[cfg(target_vendor = "apple")]
    #[allow(clippy::too_many_arguments)]
    pub fn start_metal<G, S>(
        surface_name: impl Into<String>,
        args: G::Args,
        seed: u64,
        identity: Identity,
        surface: S,
        window: AppleWindow,
        pixels: [u32; 2],
        scale: f32,
        wake: Arc<dyn Fn() + Send + Sync>,
        kept: Option<Vec<u8>>,
    ) -> Result<Self, String>
    where
        G: Game,
        G::Args: Send + 'static,
        S: WorldSurface,
    {
        let sides = Sides::new(wake);
        let given = sides.clone();
        Self::open(
            surface_name.into(),
            window,
            view_facts(pixels, scale),
            sides,
            Kept::Given(kept),
            move |_args, kept, at, _caps| {
                HostedWorld::make::<G>(args, seed, identity, surface, given, kept, at)
            },
        )
    }

    /// Mounts a [`Registered`] world, handing it `kept` verbatim. Its constructor
    /// has no side channels, so it publishes records only.
    pub fn start_registered(
        registered: &Registered<AppleDeviceEvent>,
        window: AppleWindow,
        pixels: [u32; 2],
        scale: f32,
        wake: Arc<dyn Fn() + Send + Sync>,
        kept: Option<Vec<u8>>,
    ) -> Result<Self, String> {
        Self::open(
            registered.surface.into(),
            window,
            view_facts(pixels, scale),
            Sides::new(wake),
            Kept::Given(kept),
            {
                let make = registered.make;
                move |args, kept, at, _caps| make(args, kept, at)
            },
        )
    }

    /// Mounts a row of a world table, handing it the session's side channels.
    /// With a directory of the app's, the frame thread reads the world's save
    /// from it and writes each new save there whole (A14); without one, saves
    /// stay with the session.
    pub fn start_row(
        row: &WorldRow,
        window: AppleWindow,
        facts: ViewFacts,
        wake: Arc<dyn Fn() + Send + Sync>,
        store: Option<PathBuf>,
    ) -> Result<Self, String> {
        Self::start_row_with(row, window, facts, Sides::new(wake), store)
    }

    /// Mounts a GPU-rendered world produced by a caller-supplied constructor
    /// closure (for example carrying a baked Metal shader bundle, LLP 1221.000 D4.2).
    pub fn start_rendered<M>(
        surface_name: impl Into<String>,
        window: AppleWindow,
        facts: ViewFacts,
        sides: Sides,
        kept: Option<Vec<u8>>,
        make: M,
    ) -> Result<Self, String>
    where
        M: FnOnce(&str, Option<&[u8]>, WallTime) -> Result<Made<AppleDeviceEvent>, Refusal>
            + Send
            + 'static,
    {
        Self::open(
            surface_name.into(),
            window,
            facts,
            sides,
            Kept::Given(kept),
            move |args, kept, at, _caps| make(args, kept, at),
        )
    }

    pub fn start_row_with(
        row: &WorldRow,
        window: AppleWindow,
        facts: ViewFacts,
        sides: Sides,
        store: Option<PathBuf>,
    ) -> Result<Self, String> {
        let make = row.make;
        let given = sides.clone();
        Self::open(
            row.surface.into(),
            window,
            facts,
            sides,
            Kept::Store(store),
            move |args, kept, at, caps| {
                let mut given = given;
                given.capabilities = caps;
                make(args, kept, at, given)
            },
        )
    }

    /// Spawns the frame thread and returns without waiting for it: the mount is
    /// ready once [`Self::ready`] holds, and a refusal is [`Self::refusal`].
    fn open<M>(
        surface_name: String,
        window: AppleWindow,
        facts: ViewFacts,
        sides: Sides,
        kept: Kept,
        make: M,
    ) -> Result<Self, String>
    where
        M: FnOnce(
                &str,
                Option<&[u8]>,
                WallTime,
                exact_gpu_device::Capabilities,
            ) -> Result<Made<AppleDeviceEvent>, Refusal>
            + Send
            + 'static,
    {
        if surface_name.trim().is_empty() {
            return Err("world surface name must not be empty".into());
        }
        let initial_pixels = facts.pixels().map_err(|why| why.0)?;
        let initial_view_state = (initial_pixels, facts.scale, sanitize_safe_area(facts.safe));
        let clocks = AppleClocks::new();
        let status = sides.status;
        status.set_fault_sink(sides.fault_sink.clone());
        let (handle, notices) = channel::<AppleDeviceEvent, AppleWindow>();
        let shared = status.clone();
        let wake = sides.wake.clone();
        let surface = surface_name.clone();
        #[cfg(test)]
        let seed = sides.seed;
        // On the frame thread: the store is locked and read there, so neither
        // a mount nor a close waits for the disk.
        let opened = move || {
            #[cfg(test)]
            let kept = match kept {
                Kept::Store(_) if seed == hosted::Seed::IgnoreStore => Kept::Given(None),
                kept => kept,
            };
            kept.open(&surface)
        };
        const EMPTY_ARGS: &str = "{}";
        let body: Box<dyn FnOnce() + Send> = match window {
            #[cfg(any(feature = "fixture", not(target_vendor = "apple")))]
            AppleWindow::Headless => {
                let (shared, wake) = (shared.clone(), wake.clone());
                Box::new(move || {
                    let (store, kept) = match opened() {
                        Ok(opened) => opened,
                        Err(why) => {
                            let text = why.0.clone();
                            shared.refuse(why);
                            shared.report_terminal_fault(&text);
                            return;
                        }
                    };
                    let host = HeadlessHost::new(clocks, shared.clone(), wake.clone(), store);
                    let launch = Launch {
                        make: bind_caps(make, exact_gpu_device::Capabilities::default()),
                        args: EMPTY_ARGS,
                        at: clocks.wall(),
                        kept: kept.as_deref(),
                        window: AppleWindow::Headless,
                        facts,
                    };
                    run(host, NullDevice::new(1), notices, launch, &shared, &*wake);
                })
            }
            #[cfg(not(any(feature = "fixture", not(target_vendor = "apple"))))]
            AppleWindow::Headless => {
                return Err(
                    "this build has no headless host; fix: mount the world on a CAMetalLayer"
                        .into(),
                );
            }
            #[cfg(target_vendor = "apple")]
            window => {
                let (shared, wake) = (shared.clone(), wake.clone());
                Box::new(move || {
                    let host_layer = match &window {
                        AppleWindow::Host(layer) => Some(layer.clone()),
                        _ => None,
                    };
                    let opened_device = exact_game_host::negotiate_capabilities(
                        host::CAPABILITIES,
                        host::OPTIONAL_CAPABILITIES,
                        |caps| match &window {
                            AppleWindow::Host(layer) => {
                                exact_gpu_metal::MetalDevice::for_host(layer, caps)
                            }
                            _ => exact_gpu_metal::MetalDevice::new(caps),
                        },
                    );
                    let (device, granted_caps) = match opened_device {
                        Ok(pair) => pair,
                        Err(why) => {
                            shared.refuse(Refusal(why.clone()));
                            shared.report_terminal_fault(&why);
                            return;
                        }
                    };
                    let (store, kept) = match opened() {
                        Ok(opened) => opened,
                        Err(why) => {
                            let text = why.0.clone();
                            shared.refuse(why);
                            shared.report_terminal_fault(&text);
                            return;
                        }
                    };
                    let host = AppleMetalHost::new(
                        clocks,
                        host_layer,
                        granted_caps,
                        shared.clone(),
                        wake.clone(),
                        store,
                    );
                    let launch = Launch {
                        make: bind_caps(make, granted_caps),
                        args: EMPTY_ARGS,
                        at: clocks.wall(),
                        kept: kept.as_deref(),
                        window,
                        facts,
                    };
                    run(host, device, notices, launch, &shared, &*wake);
                })
            }
        };
        // Whatever ended the frame thread, the view is told once it has.
        let ending = (shared, wake);
        #[cfg(test)]
        let marks = seed != hosted::Seed::SilentEnd;
        #[cfg(not(test))]
        let marks = true;
        let body = move || {
            if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
                let why = payload
                    .downcast_ref::<&str>()
                    .map(|s| (*s).to_string())
                    .or_else(|| payload.downcast_ref::<String>().cloned())
                    .or_else(|| {
                        payload
                            .downcast_ref::<exact_game_core::data::refusal::Fragment>()
                            .map(|f| format!("{f:?}"))
                    })
                    .unwrap_or_else(|| "non-string panic".into());
                let msg =
                    format!("world frame thread panicked: {why}; fix: reopen or reset the world");
                ending.0.refuse(Refusal(msg.clone()));
                ending.0.report_terminal_fault(&msg);
            }
            ending.0.ended.store(marks, Ordering::SeqCst);
            (ending.1)();
        };
        let thread = thread::Builder::new()
            .name(format!("exact-world-{surface_name}"))
            .spawn(body)
            .map_err(|e| format!("failed to spawn world thread: {e}"))?;
        Ok(Self {
            surface_name,
            handle: Mutex::new(handle),
            window_id: WindowId::INITIAL,
            clocks,
            view_state: Mutex::new(initial_view_state),
            stashed_record: Mutex::new(None),
            anchors: sides.anchors,
            haptics: sides.haptics,
            audio: sides.audio,
            status,
            thread: Some(thread),
        })
    }

    /// Surface name bound to `exactSurface(<name>)`.
    pub fn surface_name(&self) -> &str {
        &self.surface_name
    }

    /// Whether the mount has been constructed and attached and takes input.
    pub fn ready(&self) -> bool {
        self.status.ready.load(Ordering::SeqCst)
    }

    /// The latest refusal the frame thread reported: a refused construction,
    /// a failed turn, a save that could not be written, or a refused input or
    /// record field.
    pub fn refusal(&self) -> Option<Refusal> {
        self.status.refusal()
    }

    /// The oldest refusal the view has not yet taken.
    pub fn take_refusal(&self) -> Option<Refusal> {
        self.status.take_refusal()
    }

    /// Whether the frame thread has ended: the mount was refused or retired,
    /// so the session only closes. The wake announces it.
    pub fn ended(&self) -> bool {
        self.status.ended.load(Ordering::SeqCst)
    }

    /// The newest whole save the world handed its host (A14), kept by the session.
    pub fn saved(&self) -> Option<Vec<u8>> {
        self.status.saved()
    }

    /// The envelope a constructor refused, kept aside and never overwritten.
    pub fn aside(&self) -> Option<Vec<u8>> {
        self.status.aside()
    }

    fn handle(&self) -> std::sync::MutexGuard<'_, Handle<AppleDeviceEvent, AppleWindow>> {
        self.handle.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Enqueues a touch/pointer event with its monotonic UIKit timestamp.
    pub fn pointer(&self, phase: PointerPhase, at: [f64; 2], timestamp_s: f64) -> bool {
        let time = self.clocks.event_time(timestamp_s);
        self.handle()
            .input(Posted::Device {
                at: time,
                event: AppleDeviceEvent::Pointer { phase, at },
            })
            .is_ok()
    }

    /// Holds room for each accepted contact's up or cancellation until it is sent.
    #[cfg(exact_game_two_contacts)]
    pub fn contact(
        &self,
        slot: exact_game_core::ContactSlot,
        phase: PointerPhase,
        at: [f64; 2],
        timestamp_s: f64,
    ) -> bool {
        let time = self.clocks.event_time(timestamp_s);
        use exact_game_mount::ContactEdge;
        let edge = match phase {
            PointerPhase::Down => ContactEdge::Begin,
            PointerPhase::Move => ContactEdge::Sample,
            PointerPhase::Up | PointerPhase::Cancel => ContactEdge::End,
        };
        self.handle()
            .contact_input(
                time,
                AppleDeviceEvent::Contact { slot, phase, at },
                slot as u8,
                edge,
            )
            .is_ok()
    }

    /// Enqueues a logical action press/release with its monotonic UIKit timestamp.
    pub fn action(&self, name: impl Into<String>, down: bool, timestamp_s: f64) -> bool {
        let time = self.clocks.event_time(timestamp_s);
        self.handle()
            .input(Posted::Device {
                at: time,
                event: AppleDeviceEvent::Action {
                    name: name.into(),
                    down,
                },
            })
            .is_ok()
    }

    /// Updates drawable pixel size and display scale from `layoutSubviews`,
    /// preserving the latest safe-area insets reported via [`Self::set_safe_area`].
    pub fn resize(&self, pixels: [u32; 2], scale: f32) -> bool {
        let facts = {
            let mut state = self.view_state.lock().unwrap_or_else(|e| e.into_inner());
            let next = view_facts_with_safe(pixels, scale, state.2);
            if let Ok(clamped) = next.pixels() {
                state.0 = clamped;
                state.1 = next.scale;
            }
            next
        };
        self.handle().size(self.window_id, facts).is_ok()
    }

    /// Sends view facts whose pixels the host layer was already given.
    pub fn resize_facts(&self, facts: ViewFacts) -> bool {
        if let Ok(pixels) = facts.pixels() {
            let mut state = self.view_state.lock().unwrap_or_else(|e| e.into_inner());
            state.0 = pixels;
            state.1 = facts.scale;
            state.2 = sanitize_safe_area(facts.safe);
        }
        self.handle().size(self.window_id, facts).is_ok()
    }

    /// Updates safe-area insets `[top, right, bottom, left]` in points without
    /// requiring a bounds or scale change (LLP 1225.004 D2).
    pub fn set_safe_area(&self, safe: [f32; 4]) -> bool {
        let facts = {
            let mut state = self.view_state.lock().unwrap_or_else(|e| e.into_inner());
            state.2 = sanitize_safe_area(safe);
            view_facts_with_safe(state.0, state.1, state.2)
        };
        self.handle().size(self.window_id, facts).is_ok()
    }

    /// Current safe-area insets stored on this session (`[top, right, bottom, left]`).
    pub fn safe_area(&self) -> [f32; 4] {
        self.view_state.lock().unwrap_or_else(|e| e.into_inner()).2
    }

    /// Returns the world's opt-in real-time audio render node, or `None` for
    /// silent worlds (`LLP 1227 D2`, `P9`).
    pub fn audio_output(&self) -> Option<Arc<dyn exact_game_host::AudioPull>> {
        self.audio
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(Arc::clone)
    }

    /// Updates visibility from `didMoveToWindow`.
    pub fn set_visible(&self, visible: bool) -> bool {
        if let Some(audio) = self.audio_output() {
            audio.set_pause_bit(exact_game_host::PAUSE_HIDDEN, !visible);
        }
        let at = self.clocks.wall();
        self.handle().visible(visible, at).is_ok()
    }

    /// Suspends or resumes simulation stepping on app lifecycle edges. A
    /// suspension saves (A14).
    pub fn set_suspended(&self, suspended: bool) -> bool {
        if let Some(audio) = self.audio_output() {
            audio.set_pause_bit(exact_game_host::PAUSE_INTERRUPTED, suspended);
        }
        let at = self.clocks.wall();
        let mut h = self.handle();
        if suspended {
            h.stop(at).is_ok()
        } else {
            h.start(at).is_ok()
        }
    }

    /// Posts a scene or window focus change in device input order.
    pub fn set_focus(&self, focused: bool) -> bool {
        let at = self.clocks.monotonic();
        let wall = self.clocks.wall();
        self.handle().focus(at, wall, focused).is_ok()
    }

    /// Enables present-time BGRA8 snapshot capture (`LLP 1258.000` D3).
    #[cfg(all(target_vendor = "apple", exact_world_snapshot))]
    pub fn enable_snapshot(&self, offscreen_probe: bool) {
        self.status.snapshot_sink.enable(offscreen_probe);
    }

    /// Reads the latest completed BGRA8 snapshot frame on main (non-blocking, `LLP 1258.000` D3).
    #[cfg(all(target_vendor = "apple", exact_world_snapshot))]
    pub fn read_snapshot(&self) -> Option<exact_gpu_metal::CapturedFrame> {
        self.status.snapshot_sink.read()
    }

    /// Reports host memory and thermal pressure to the world's rate governor (A9).
    pub fn set_pressure(&self, memory: Level, thermal: Level) -> bool {
        self.handle().pressure(memory, thermal).is_ok()
    }

    /// Only a ready, live session with player zero's controller bindings takes samples.
    pub fn wants_gamepad(&self) -> bool {
        self.ready() && self.status.wants_gamepad.load(Ordering::SeqCst) && !self.ended()
    }

    fn gamepad(&self, event: AppleDeviceEvent, timestamp_s: f64) -> bool {
        self.wants_gamepad()
            && self
                .handle()
                .input(Posted::Device {
                    at: self.clocks.event_time(timestamp_s),
                    event,
                })
                .is_ok()
    }

    /// Release only the departing controller's inputs on the world thread.
    pub fn gamepad_left(&self, pad: u32, timestamp_s: f64) -> bool {
        self.gamepad(AppleDeviceEvent::PadLeft { pad }, timestamp_s)
    }

    /// Forwards a canonical gamepad button (`0..=16`, `LLP 1226.002 D3`).
    pub fn gamepad_button(&self, pad: u32, button: u8, down: bool, timestamp_s: f64) -> bool {
        button <= 16
            && self.gamepad(
                AppleDeviceEvent::PadButton { pad, button, down },
                timestamp_s,
            )
    }

    /// Forwards a canonical gamepad axis (`0..=5`, finite, `LLP 1226.002 D3`).
    pub fn gamepad_axis(&self, pad: u32, axis: u8, value: f32, timestamp_s: f64) -> bool {
        axis <= 5
            && value.is_finite()
            && self.gamepad(AppleDeviceEvent::PadAxis { pad, axis, value }, timestamp_s)
    }

    /// Requests `ticks` simulation steps immediately.
    pub fn step(&self, ticks: u64) -> bool {
        if ticks == 0 {
            return true;
        }
        let at = self.clocks.monotonic();
        self.handle()
            .input(Posted::Device {
                at,
                event: AppleDeviceEvent::Step(ticks),
            })
            .is_ok()
    }

    /// Releases a `postMessage(text, surface)` command to the world thread in
    /// FIFO order, unchanged, enforcing the 65,536-byte limit and 64-entry cap.
    pub fn post_message(&self, text: impl Into<String>) -> Result<(), String> {
        let text = text.into();
        if text.len() > MAX_RECORD_BYTES {
            return Err(format!(
                "postMessage exceeds {MAX_RECORD_BYTES} bytes ({})",
                text.len()
            ));
        }
        let at = self.clocks.monotonic();
        self.handle()
            .input(Posted::Post {
                at,
                text: text.into_boxed_str(),
            })
            .map_err(|unsent| unsent.why.0)
    }

    /// Takes the newest coalesced `exactSurface` JSON record published by the
    /// frame thread, if one arrived since the previous take.
    pub fn take_record(&self) -> Option<String> {
        let mut stashed = self
            .stashed_record
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(snap) = self.handle().take_record() {
            *stashed = None;
            return Some(snap.text);
        }
        stashed.take()
    }

    /// Takes the newest coalesced `exactSurface` JSON record only when it fits
    /// within `out_cap` bytes; if too large, retains the unread record so a
    /// subsequent retry with a larger buffer succeeds (LLP 1225.004 D3).
    pub fn take_record_fit(&self, out_cap: usize) -> Option<String> {
        let mut stashed = self
            .stashed_record
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(snap) = self.handle().take_record() {
            *stashed = Some(snap.text);
        }
        match stashed.as_ref() {
            Some(json) if json.len() <= out_cap && json.len() <= MAX_RECORD_BYTES => stashed.take(),
            _ => None,
        }
    }

    /// Takes the newest coalesced projected 3D anchor list, if updated since
    /// the previous take.
    pub fn take_anchors(&self) -> Option<Vec<WorldAnchor>> {
        self.anchors
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// Drains all queued synchronized haptic cues in FIFO order.
    pub fn take_haptics(&self) -> Vec<WorldHaptic> {
        let mut queue = self.haptics.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *queue)
    }

    /// Total frames presented while visible (answered by `exact-game-mount`'s ledger).
    pub fn frame_count(&self) -> u64 {
        self.status.frames.load(Ordering::Relaxed)
    }

    /// Pictures the executor answered, shown or withheld. A layer on no display
    /// has its pictures withheld (`MTLDrawable.presentedTime` reads zero), so
    /// they count here and not in [`Self::frame_count`].
    pub fn pictures(&self) -> u64 {
        self.status.pictures.load(Ordering::Relaxed)
    }

    /// Unmounts with a final save, joins the frame thread and returns the save.
    pub fn close(mut self) -> Option<Vec<u8>> {
        self.shutdown();
        self.status.saved()
    }

    /// Unmounts with a final save and returns at once. A thread of its own
    /// joins the frame thread and then runs `then`.
    pub fn close_detached(mut self, then: impl FnOnce() + Send + 'static) {
        self.unmount();
        let thread = self.thread.take();
        let reap = move || {
            if let Some(thread) = thread {
                let _ = thread.join();
            }
            then();
        };
        // Without a reaper the frame thread still ends on the unmount, detached,
        // and `then`'s captures drop here.
        let _ = thread::Builder::new()
            .name("exact-world-close".into())
            .spawn(reap);
    }

    fn unmount(&self) {
        let at = self.clocks.wall();
        let _ = self.handle().unmount(at, true);
    }

    fn shutdown(&mut self) {
        self.unmount();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WorldSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}
