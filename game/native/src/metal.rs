//! The Metal screen (LLP 1187 D3, D4.2, D7): a game's window presented by the
//! Metal executor from the game's baked shaders, with no shader source compiled.
//! A binary selects it at build by calling [`run`], and then links the Metal
//! executor and no wgpu. A binary that holds the wgpu screen too reaches it
//! through the host's default entry (`crate::run`), which chooses at start.
//!
//! Main installs the window layer, assigns its device, applies requested render
//! sizes and removes the installed sublayer. The world thread owns the device's
//! command queue, acquires drawables and presents them. The executor's pacing
//! thread runs the display link (D7).
use crate::display::Presented;
use crate::display::{Executor, Gpu, Screen};
use crate::world::VIEW;
use crate::{Options, Seed};
use exact_game_core::Game;
use exact_gpu_device::{
    Capabilities, Command, Device, Frame, PresentTarget, ReadbackId, Reply, ReplyBody,
    SubmissionId, SurfaceId,
};
use exact_gpu_metal::Pacing;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use exact_gpu_metal::{MetalDevice, WindowLayer};

const SURFACE: SurfaceId = SurfaceId(VIEW.0);
/// How long an acquire waits for the display link's next update. Where the
/// layer is on `nextDrawable`, the platform's own timeout bounds the wait
/// (one second), and the window keeps its last picture meanwhile.
const WAIT: Duration = Duration::from_millis(250);
/// The least time between restarts of a link that delivered nothing in time.
const REPACE: Duration = Duration::from_secs(1);
/// How long the window's layer may stay held by another link or device before
/// the screen asks for a layer made again. A stopped link lets go of its layer
/// at its next update; one that could not be detached never does.
const CLAIMED: Duration = Duration::from_secs(1);

/// Runs a game from the command line on the Metal executor alone: in a window,
/// offscreen, or held. Refuses by name a system the executor refuses, and a Mac
/// whose GPU is not Apple's.
pub fn run<G: Game<Args: Send>>(options: Options<G>) -> ExitCode {
    crate::run_with::<Metal, G>(options)
}

/// Runs a game on the Metal executor with a main-thread UI overlay (e.g. Exact Contract UI).
pub fn run_with_overlay<G: Game<Args: Send>>(
    options: Options<G>,
    overlay: Box<dyn crate::Overlay>,
) -> ExitCode {
    crate::run_with_overlay::<Metal, G>(options, overlay)
}

/// The Metal executor, as a binary selects it.
pub struct Metal;

impl Executor for Metal {
    type Screen = MetalScreen;
    type Windows = ();

    fn windows() {}

    fn surface(_: &(), window: Arc<winit::window::Window>) -> Result<WindowLayer, String> {
        WindowLayer::from_window(&*window)
    }

    fn for_window(
        layer: WindowLayer,
        pixels: [u32; 2],
        _: Option<Seed>,
    ) -> Result<Result<MetalScreen, (String, WindowLayer)>, String> {
        Ok(Gpu::metal_window(layer, pixels))
    }

    fn offscreen(pixels: [u32; 2]) -> Result<Gpu<MetalScreen>, String> {
        let screen = MetalScreen::new(None, pixels).map_err(|(reason, _)| reason)?;
        Ok(Gpu::on(screen, None))
    }
}

/// Refuses a GPU the executor is not admitted on (LLP 1187 §3), by name.
pub fn admit(apple_gpu: bool) -> Result<(), String> {
    match apple_gpu {
        true => Ok(()),
        false => Err(format!(
            "the Metal executor is admitted on Apple GPUs and this Mac has another; {WGPU_SERVES}"
        )),
    }
}

/// The fix for a Mac the Metal screen does not serve, in a binary that named
/// that screen alone: one this binary can take.
#[cfg(feature = "wgpu")]
const WGPU_SERVES: &str = "fix: start the game with exact_game_native::run, which stays on \
                           wgpu on this Mac";
#[cfg(not(feature = "wgpu"))]
const WGPU_SERVES: &str = "fix: build the game with the host's wgpu screen and start it \
                           with exact_game_native::run, which stays on wgpu on this Mac";

/// Why the Metal screen does not serve a system, the cause alone: the executor
/// read its GPU as `gpu` (whether it is Apple's, and its name), or made no
/// device there. None where it serves.
pub(crate) fn unserved(gpu: &Result<(bool, String), String>) -> Option<String> {
    match gpu {
        Ok((true, _)) => None,
        Ok((false, name)) => Some(format!(
            "this Mac's GPU ({name}) is not Apple's, and the Metal executor is admitted on Apple GPUs"
        )),
        Err(refusal) => Some(format!("the Metal executor refuses this system ({refusal})")),
    }
}

/// The Mac a start runs on, as its entries reach it: this one ([`Here`]), or a
/// check's double. Each call is one fallible step of the Metal screen's start,
/// and the entries order them: the held run's and the window's take the same
/// two, so a check that doubles them draws both.
pub(crate) trait Mac: Clone + Send + Sync + 'static {
    /// The executor's device, which stays on the thread that made it.
    type Device: 'static;
    /// A window's layer: made on the main thread, attached on the world's.
    type Layer: Send + 'static;
    /// The screen: the device, presenting to its layer where it has one.
    type Screen: 'static;
    /// Makes the device on the thread that calls, which owns it, and reads its
    /// GPU (whether it is Apple's, and its name); or the executor's refusal.
    fn device(&self) -> Result<(Self::Device, bool, String), String>;
    /// The device's first use: its screen at `pixels`, presenting to `layer`
    /// where one is given. A refusal gives the layer back.
    #[allow(clippy::type_complexity)]
    fn screen(
        &self,
        device: Self::Device,
        layer: Option<Self::Layer>,
        pixels: [u32; 2],
    ) -> Result<Self::Screen, (String, Option<Self::Layer>)>;
}

/// This Mac.
#[derive(Clone, Default)]
pub(crate) struct Here;

impl Mac for Here {
    type Device = MetalDevice;
    type Layer = WindowLayer;
    type Screen = MetalScreen;

    fn device(&self) -> Result<(MetalDevice, bool, String), String> {
        // The renderer draws from a record's first instance (LLP 1183 D1).
        let device = MetalDevice::new(Capabilities::BASE_INSTANCE)?;
        let (apple, name) = (device.apple_gpu(), device.name());
        Ok((device, apple, name))
    }

    fn screen(
        &self,
        device: MetalDevice,
        layer: Option<WindowLayer>,
        pixels: [u32; 2],
    ) -> Result<MetalScreen, (String, Option<WindowLayer>)> {
        MetalScreen::on(device, layer, pixels)
    }
}

/// `mac`'s device, made on the thread that calls and admitted there (LLP 1187
/// §3): with its GPU's name, or why the Metal screen does not serve this
/// system, the cause alone, with the device dropped where it was made.
pub(crate) fn admitted<M: Mac>(mac: &M) -> Result<(M::Device, String), String> {
    let (device, gpu) = match mac.device() {
        Ok((device, apple, name)) => (Some(device), Ok((apple, name))),
        Err(refusal) => (None, Err(refusal)),
    };
    match (unserved(&gpu), device, gpu) {
        (None, Some(device), Ok((_, name))) => Ok((device, name)),
        (cause, ..) => Err(cause.unwrap_or_else(|| "the Metal executor made no device".into())),
    }
}

/// The Metal screen of a binary that named it alone, presenting to `layer`
/// where one is given. There is no other screen to fall to, so each step's
/// refusal is the start's: one line, the cause and a fix the binary can take.
#[allow(clippy::type_complexity)]
pub(crate) fn alone<M: Mac>(
    mac: &M,
    layer: Option<M::Layer>,
    pixels: [u32; 2],
) -> Result<M::Screen, (String, Option<M::Layer>)> {
    let fixed = |cause: String| match cause.contains("fix: ") {
        true => cause,
        false => format!("{cause}; {WGPU_SERVES}"),
    };
    match admitted(mac) {
        Ok((device, _)) => mac
            .screen(device, layer, pixels)
            .map_err(|(cause, layer)| (fixed(cause), layer)),
        Err(cause) => Err((fixed(cause), layer)),
    }
}

/// Whether a link that delivered nothing in time is started again now: at most
/// once in [`REPACE`].
fn restart_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|at| now.saturating_duration_since(at) >= REPACE)
}

/// The Metal executor's device and the window it presents to, or none
/// offscreen. The window's layer is kept across a lost device and attached again
/// to the one made in its place.
pub struct MetalScreen {
    device: MetalDevice,
    window: Option<WindowLayer>,
    /// The window's layer is attached to the device as the view's surface.
    attached: bool,
    visible: bool,
    /// The view's extent, which a layer attached later takes.
    pixels: [u32; 2],
    /// The last submission that presented to the window, and what its acquire
    /// found: `Shown` while a drawable may be presented.
    presenting: Option<(SubmissionId, Presented)>,
    presented: Option<(SubmissionId, Presented)>,
    repaced: Option<Instant>,
    /// Since when another link or device has held the window's layer.
    claimed: Option<Instant>,
    /// A read of the window asked for the next present, given to the device
    /// once the layer is attached.
    read: Option<ReadbackId>,
    /// Faults of presents this screen could not prepare, replied at the next poll.
    faults: Vec<Reply>,
    /// Where a cold run saves its compiled Metal binary archive for future warm launches.
    archive_save: Option<std::path::PathBuf>,
}

impl Drop for MetalScreen {
    fn drop(&mut self) {
        if let Some(path) = self.archive_save.take() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = self.device.save_binary_archive(&path);
        }
    }
}

fn archive_cache_path(manifest: &[u8]) -> Option<std::path::PathBuf> {
    let base = std::env::var_os("EXACT_METAL_ARCHIVE_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|h| std::path::PathBuf::from(h).join(".cache/exact3/metal-archives"))
        })?;
    let hash = exact_game_core::data::fnv1a(manifest);
    Some(base.join(format!("{hash:016x}.metallib")))
}

impl MetalScreen {
    /// The device, presenting to `window`'s layer at `pixels` where there is one.
    /// A refusal gives the layer back.
    pub fn new(
        window: Option<WindowLayer>,
        pixels: [u32; 2],
    ) -> Result<Self, (String, Option<WindowLayer>)> {
        alone(&Here, window, pixels)
    }

    /// The screen of `device`, which this thread made and admitted, presenting
    /// to `window`'s layer at `pixels` where there is one. A refusal gives the
    /// layer back.
    pub(crate) fn on(
        device: MetalDevice,
        window: Option<WindowLayer>,
        pixels: [u32; 2],
    ) -> Result<Self, (String, Option<WindowLayer>)> {
        let mut screen = MetalScreen {
            device,
            window,
            attached: false,
            visible: true,
            pixels,
            presenting: None,
            presented: None,
            repaced: None,
            claimed: None,
            read: None,
            faults: vec![],
            archive_save: None,
        };
        screen.device.attach_surface(SURFACE);
        match screen.attach() {
            Ok(_) => Ok(screen),
            Err(reason) => Err((reason, screen.window.take())),
        }
    }

    pub fn device(&self) -> &MetalDevice {
        &self.device
    }

    pub fn device_mut(&mut self) -> &mut MetalDevice {
        &mut self.device
    }

    /// The window's layer, while the screen holds it.
    pub fn layer(&self) -> Option<&WindowLayer> {
        self.window.as_ref()
    }

    /// Loses the device as a driver would.
    #[doc(hidden)]
    pub fn simulate_loss(&mut self) {
        self.device.lose_device();
    }

    /// Attaches the window's layer where it is not; false while another link
    /// or device holds it, which is tried again at the next acquire.
    fn attach(&mut self) -> Result<bool, String> {
        let Some(window) = self.window.as_ref().filter(|_| !self.attached) else {
            return Ok(self.attached);
        };
        match self
            .device
            .attach_window(SURFACE, window, self.pixels, self.visible)
        {
            Ok(_) => {
                (self.attached, self.claimed) = (true, None);
                Ok(true)
            }
            Err(reason) => {
                self.device.attach_surface(SURFACE);
                match reason.contains("has not let go") {
                    true => {
                        self.claimed.get_or_insert_with(Instant::now);
                        Ok(false)
                    }
                    false => Err(format!("the window's layer was not attached: {reason}")),
                }
            }
        }
    }

    /// Takes the layer off the device, leaving the view's surface attached with
    /// nothing to present to.
    fn detach(&mut self) {
        if std::mem::take(&mut self.attached) {
            self.device.detach_surface(SURFACE);
            self.device.attach_surface(SURFACE);
        }
    }

    /// What the window's next present will find: a drawable held, or why not.
    /// A layer held elsewhere past [`CLAIMED`] asks for one made again.
    fn prepare(&mut self) -> Result<Presented, String> {
        if self.device.is_lost() {
            return Ok(Presented::Device);
        }
        if !self.attach()? {
            let outlived = self.claimed.is_some_and(|at| at.elapsed() >= CLAIMED);
            return Ok([Presented::Again, Presented::Lost][usize::from(outlived)]);
        }
        if let Some(into) = self.read.take() {
            self.device.read_window(SURFACE, into)?;
        }
        self.take_drawable()
    }

    /// Holds the window's next drawable for the next present. A link that
    /// delivered nothing in time is started again, at most once a second.
    fn take_drawable(&mut self) -> Result<Presented, String> {
        if self.device.holds_drawable(SURFACE) {
            return Ok(Presented::Shown);
        }
        match self.device.metal_pacing(SURFACE) {
            Some(Pacing::Undetached) => return Ok(Presented::Lost),
            Some(Pacing::NextDrawable(_)) if MetalDevice::has_display_link() => {
                let now = Instant::now();
                if restart_due(self.repaced, now) {
                    self.repaced = Some(now);
                    let _ = self.device.pace_metal_layer(SURFACE, None);
                }
            }
            _ => {}
        }
        match self.device.acquire_drawable(SURFACE, WAIT) {
            Ok(true) => Ok(Presented::Shown),
            Ok(false) => Ok(Presented::Again),
            Err(_) if self.device.is_lost() => Ok(Presented::Device),
            Err(e) => Err(format!("window acquire: {e}; fix: recover the device")),
        }
    }
}

fn presents_window(frame: &Frame) -> Option<&Command> {
    frame.commands.iter().find(|c| {
        matches!(c, Command::Present {
            target: PresentTarget::Surface { surface, .. },
        } if *surface == SURFACE)
    })
}

impl Device for MetalScreen {
    fn capabilities(&self) -> Capabilities {
        self.device.capabilities()
    }
    fn generation(&self) -> u32 {
        self.device.generation()
    }
    fn compiles_source(&self) -> bool {
        self.device.compiles_source()
    }
    /// A present to the window that no acquire held a drawable for waits for
    /// one first, as a present that acquires its own. What that wait found
    /// (a layer to renew, a lost device, a refusal) is what the present became.
    fn submit(&mut self, id: SubmissionId, frame: &Frame) {
        if presents_window(frame).is_some() && self.window.is_some() {
            let outcome = self.prepare().unwrap_or_else(|reason| {
                let body = ReplyBody::Fault {
                    command_index: None,
                    reason,
                };
                let generation = self.device.generation();
                self.faults.push(Reply {
                    submission: id,
                    generation,
                    body,
                });
                Presented::Again
            });
            self.presenting = Some((id, outcome));
        }
        self.read = None;
        self.device.submit(id, frame);
    }
    /// Notes what became of the window's last present: shown, skipped for
    /// want of a drawable, or lost with the device. A command buffer the GPU
    /// could not run replies its fault and then the lost device: the loss is
    /// given first, so that the game recovers, and the fault after it.
    fn poll(&mut self) -> Vec<Reply> {
        let mut replies = std::mem::take(&mut self.faults);
        replies.extend(self.device.poll());
        let lost = replies
            .iter()
            .position(|r| matches!(r.body, ReplyBody::DeviceLost { .. }));
        if let Some(at) = lost.filter(|at| *at > 0) {
            let loss = replies.remove(at);
            for reply in &replies {
                if let ReplyBody::Fault { reason, .. } = &reply.body {
                    eprintln!("the device faulted ({reason}) and was lost; it is made again");
                }
            }
            replies.insert(0, loss);
        }
        for reply in &replies {
            let Some((id, outcome)) = &mut self.presenting else {
                break;
            };
            match reply.body {
                ReplyBody::DeviceLost { .. } => self.presented = Some((*id, Presented::Device)),
                _ if reply.submission != *id => {}
                ReplyBody::PresentSkipped { surface } if surface == SURFACE => {
                    if *outcome == Presented::Shown {
                        *outcome = Presented::Again;
                    }
                }
                ReplyBody::Committed => self.presented = Some((*id, *outcome)),
                _ => {}
            }
        }
        replies
    }
}

impl Screen for MetalScreen {
    type Surface = WindowLayer;
    fn presented(&self) -> Option<(SubmissionId, Presented)> {
        self.presented
    }
    fn acquire(&mut self) -> Result<Presented, String> {
        match (self.device.is_lost(), self.window.is_some()) {
            (false, false) => Ok(Presented::Shown),
            _ => self.prepare(),
        }
    }
    fn release(&mut self) -> Result<(), String> {
        match self.attached && !self.device.is_lost() {
            true => self.device.release_drawable(SURFACE),
            false => Ok(()),
        }
    }
    fn paces(&self) -> bool {
        let pacing = self.device.metal_pacing(SURFACE);
        self.attached && matches!(pacing, Some(Pacing::DisplayLink | Pacing::NextDrawable(_)))
    }
    /// Asks the next present to read the window's drawable back; kept until the
    /// layer is attached for that present. Refuses an offscreen screen.
    fn read_window(&mut self, into: ReadbackId) -> Result<(), String> {
        match self.window.is_some() {
            true => {
                self.read = Some(into);
                Ok(())
            }
            false => {
                Err("the offscreen Metal screen has no window to read; fix: read the target".into())
            }
        }
    }
    fn renew(
        &mut self,
        surface: WindowLayer,
    ) -> Result<Option<WindowLayer>, (String, WindowLayer)> {
        let old = self.take_window();
        (self.window, self.claimed) = (Some(surface), None);
        match self.attach() {
            Ok(_) => Ok(old),
            Err(reason) => {
                let new = self.window.take().expect("the layer just given");
                self.window = old;
                Err((reason, new))
            }
        }
    }
    fn take_window(&mut self) -> Option<WindowLayer> {
        self.detach();
        self.window.take()
    }
    /// Makes the device again, Metal's only recovery, and attaches the window's
    /// layer to it, at the view's last extent, once the lost device's link has
    /// let go of it.
    fn restore(&mut self, _physical: bool) -> Result<(), String> {
        if !self.device.is_lost() {
            self.device.lose_device();
        }
        self.attached = false;
        self.device.recover_device()?;
        self.device.attach_surface(SURFACE);
        self.attach().map(drop)
    }
    fn set_visible(&mut self, visible: bool) -> Result<(), String> {
        self.visible = visible;
        if self.attached && !self.device.is_lost() {
            self.device.set_surface_visible(SURFACE, visible)?;
        }
        Ok(())
    }
    /// Keep the render extent through loss. An attached window applies this size
    /// on main and skips mismatching drawables until main has caught up.
    fn resize(&mut self, [width, height]: [u32; 2]) -> Result<(), String> {
        self.pixels = [width, height];
        match self.attached && !self.device.is_lost() {
            true => self.device.resize_metal_layer(SURFACE, width, height),
            false => Ok(()),
        }
    }
    fn describe(&self) -> String {
        let pacing = self.device.metal_pacing(SURFACE);
        let surface = match pacing {
            Some(pacing) => format!("layer {:?}, {pacing:?}", exact_gpu_metal::WINDOW_FORMAT),
            None => "Rgba8Unorm (offscreen)".into(),
        };
        format!("Metal {}, surface {surface}", self.device.name())
    }
    fn register_shaders(&mut self, manifest: &[u8]) -> Result<(), String> {
        let entries = exact_gpu_manifest::decode_metal_manifest(manifest)?;
        self.device.register_shaders(entries)?;
        if let Some(path) = archive_cache_path(manifest) {
            match self.device.install_pipeline_cache(&path) {
                Ok(true) => self.archive_save = None,
                Ok(false) => self.archive_save = Some(path),
                Err(_) => {
                    let _ = self.device.install_binary_archive(None);
                    self.archive_save = Some(path);
                }
            }
        }
        Ok(())
    }
}

impl Gpu<MetalScreen> {
    /// An offscreen Metal display of `pixels`.
    pub fn metal([width, height]: [u32; 2]) -> Result<Self, String> {
        Metal::offscreen([width, height])
    }

    /// The Metal display of a window's layer at `pixels`; one the executor
    /// refuses gives the layer back.
    pub fn metal_window(
        layer: WindowLayer,
        pixels: [u32; 2],
    ) -> Result<MetalScreen, (String, WindowLayer)> {
        MetalScreen::new(Some(layer), pixels)
            .map_err(|(reason, layer)| (reason, layer.expect("the layer given")))
    }
}

#[cfg(test)]
mod tests {
    use super::{admit, restart_due, unserved, REPACE};
    use std::time::{Duration, Instant};

    type Gpu = Result<(bool, String), String>;

    /// The Metal screen serves an Apple GPU, and names why it serves no other
    /// system: the GPU that is not Apple's by its name, and a system the
    /// executor makes no device on by the executor's refusal. The cause alone:
    /// what follows it is the entry's to say.
    fn serves(unserved: impl Fn(&Gpu) -> Option<String>) -> Result<(), String> {
        if let Some(cause) = unserved(&Ok((true, "Apple M1".into()))) {
            return Err(format!("an Apple GPU was unserved: {cause}"));
        }
        for (gpu, wanted) in [
            (
                Ok((false, "Intel Iris Plus".to_string())),
                "this Mac's GPU (Intel Iris Plus) is not Apple's, and the Metal executor is admitted on Apple GPUs",
            ),
            (
                Err("no Metal device".to_string()),
                "the Metal executor refuses this system (no Metal device)",
            ),
        ] {
            match unserved(&gpu) {
                Some(cause) if cause == wanted => {}
                other => return Err(format!("{gpu:?} was {other:?}")),
            }
        }
        Ok(())
    }

    #[test]
    fn the_metal_screen_names_why_it_does_not_serve_a_system() {
        serves(unserved).unwrap();
    }

    #[test]
    fn seeded_a_gpu_that_is_not_apples_served_is_refused() {
        let refusal = serves(|gpu| unserved(gpu).filter(|_| gpu.is_err())).unwrap_err();
        assert!(
            refusal.contains("Intel Iris Plus\")) was None"),
            "{refusal}"
        );
    }

    #[test]
    fn seeded_a_cause_that_tells_the_caller_to_build_is_refused() {
        let fixed = |gpu: &Gpu| unserved(gpu).map(|cause| format!("{cause}; fix: build it"));
        let refusal = serves(fixed).unwrap_err();
        assert!(refusal.contains("fix: build it"), "{refusal}");
    }

    /// A Mac whose GPU is not Apple's is refused by name, with the screen that
    /// serves it; an Apple GPU is admitted.
    fn admits(admit: impl Fn(bool) -> Result<(), String>) -> Result<(), String> {
        admit(true)?;
        match admit(false) {
            Err(refusal) if refusal.contains("Apple GPUs") && refusal.contains("wgpu") => Ok(()),
            other => Err(format!("a Mac with another GPU was {other:?}")),
        }
    }

    #[test]
    fn a_mac_without_an_apple_gpu_is_refused_by_name() {
        admits(admit).unwrap();
    }

    /// A refusal names a fix its binary can take: one that holds the wgpu
    /// screen is never told to build with it.
    #[test]
    fn a_binary_that_holds_wgpu_is_never_told_to_build_with_it() {
        let refusal = admit(false).unwrap_err();
        let builds = refusal.contains("build the game with the host's wgpu screen");
        assert_eq!(builds, !cfg!(feature = "wgpu"), "{refusal}");
        assert!(refusal.contains("exact_game_native::run"), "{refusal}");
    }

    #[test]
    fn seeded_any_gpu_admitted_is_refused() {
        let refusal = admits(|_| Ok(())).unwrap_err();
        assert!(refusal.contains("was Ok"), "{refusal}");
    }

    /// A link that delivered nothing is started again at the first acquire, then
    /// not again within a second, then again.
    fn restarts(due: impl Fn(Option<Instant>, Instant) -> bool) -> Result<(), String> {
        let at = Instant::now();
        let cases = [
            (None, at, true),
            (Some(at), at, false),
            (Some(at), at + REPACE / 2, false),
            (Some(at), at + REPACE - Duration::from_millis(1), false),
            (Some(at), at + REPACE, true),
            (Some(at + REPACE), at, false),
        ];
        for (last, now, wanted) in cases {
            if due(last, now) != wanted {
                return Err(format!(
                    "a restart {:?} after the last was {}",
                    now.checked_duration_since(last.unwrap_or(at)),
                    !wanted
                ));
            }
        }
        Ok(())
    }

    #[test]
    fn a_stopped_link_is_started_again_at_most_once_a_second() {
        restarts(restart_due).unwrap();
    }

    #[test]
    fn seeded_a_restart_at_every_acquire_is_refused() {
        let refusal = restarts(|_, _| true).unwrap_err();
        assert!(refusal.contains("was true"), "{refusal}");
    }
}
