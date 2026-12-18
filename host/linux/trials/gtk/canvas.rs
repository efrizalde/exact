//! Native GTK canvas trial (LLP 1231.000 D30).
use super::*;
use crate::{
    answer::{Mail, Mailbox},
    host::viewport,
    navigation::Navigation,
    paint::View,
    Answer, Calls, Painted,
};
use backend::{Backend, Surface};
use exact_core_engine::{
    CanvasBinding, CoreDrawing, CoreEngine, DrawingCapability, HostInputs, TerminalCompanion,
};
use exact_engine_api::{
    Calls as _, CanvasAcknowledgement, CanvasDrawing, Deadlines, DrawSession, Draws, Engine, Event,
    Reply, ScrollMotion, ShownInputs, Verdict,
};
use exact_engine_carrier::{DrawCarrier, DrawWork, DrawingSource};
use std::{
    collections::{BTreeSet, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

#[cfg(feature = "vulkan-canvas")]
#[path = "../../src/desktop/vulkan.rs"]
mod vulkan;

#[path = "artwork.rs"]
mod artwork;
pub(super) use artwork::container;
pub use artwork::{Artwork, Compositor, Light};

/// Native roles supplied by the linked projection crate.
pub struct Hosts<P> {
    pub projector: Option<Box<dyn Projector<P>>>,
    pub artwork: Option<Box<dyn Compositor>>,
}

type Factory = Box<dyn FnMut([u32; 2]) -> Result<Render, String>>;

/// One recorder's painter. Each call applies the next lists and returns
/// the entire backing as straight RGBA pixels.
pub type Render = Box<dyn FnMut(&CanvasDrawing) -> Result<api::Raster, String>>;

#[derive(Default)]
struct Sources<'a> {
    bundle: Option<&'a [&'a str]>,
    #[cfg(feature = "activity-trial")]
    activities: Option<&'a std::path::Path>,
}

#[derive(Default)]
struct Pages {
    #[cfg(feature = "guest-trial")]
    documents: Option<reader::Documents>,
}

impl Http for Pages {
    #[cfg(feature = "guest-trial")]
    fn documents(&self) -> Option<&reader::Documents> {
        self.documents.as_ref()
    }
}

#[cfg(all(
    feature = "signed-live",
    feature = "signed-network",
    feature = "vulkan-canvas"
))]
#[path = "activation.rs"]
mod activation;

struct Session<P> {
    #[cfg(all(
        feature = "signed-live",
        feature = "signed-network",
        feature = "vulkan-canvas"
    ))]
    attempt: Option<activation::Attempt>,
    pages: Pages,
    #[cfg(feature = "activity-queries")]
    activities: Option<Box<activity::Service>>,
    engine: CoreDrawing,
    hosts: Hosts<P>,
    providers: BTreeSet<String>,
    bindings: Vec<CanvasBinding>,
    clock: Option<Box<wall::Clock>>,
    size: (u32, u32),
    #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
    probe: Option<crate::live::Probe>,
    queries: crate::live::Queries,
    pending: HashMap<u64, DrawingCapability>,
    mail: Arc<Mailbox>,
    worker: DrawCarrier<DrawingCapability>,
    retire: VecDeque<u64>,
    results: mpsc::Receiver<(DrawingCapability, Reply)>,
    painter: Factory,
    backings: Backings,
    scene: exact_scene::Snapshot,
    display: TerminalCompanion,
    media: Option<Box<crate::host::Media>>,
    nav: Navigation,
    fields: FieldEvents,
    typed: HashMap<u32, String>,
    scroll: HashMap<u32, f32>,
    pictures: HashMap<String, crate::Picture>,
    ack: Option<CanvasAcknowledgement>,
    shown: Option<Painted>,
    dirty: bool,
}

/// Rebuild the app from its files only after the previous session returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Exit {
    Closed,
    Reload,
}

/// Run a locally linked drawing source against a separate query worker.
/// Create a fresh painter at the requested pixel dimensions when a
/// recorder starts. Keep it until reset, resize or unmount.
pub fn run<D: DrawingSource + Send + 'static>(
    name: String,
    plan: exact_plan::Plan,
    file: PathBuf,
    data: D,
    scale: f64,
    painter: impl FnMut([u32; 2]) -> Result<Render, String> + Send + 'static,
) -> Result<Exit, String> {
    run_with_projector::<_, Motion>(name, plan, file, data, scale, painter, None)
}

/// Combine Canvas 2D drawers and one app-supplied native projection.
pub fn run_with_projector<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    name: String,
    plan: exact_plan::Plan,
    file: PathBuf,
    data: D,
    scale: f64,
    painter: impl FnMut([u32; 2]) -> Result<Render, String> + Send + 'static,
    projector: Option<Box<dyn Projector<P>>>,
) -> Result<Exit, String> {
    launch(
        name,
        plan,
        file,
        data,
        scale,
        painter,
        projector,
        Sources::default(),
    )
}

/// Resolve the page and its named siblings beside the query executable.
#[cfg(feature = "guest-trial")]
pub fn run_with_bundle<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    name: String,
    plan: exact_plan::Plan,
    file: PathBuf,
    data: D,
    scale: f64,
    painter: impl FnMut([u32; 2]) -> Result<Render, String> + Send + 'static,
    projector: Option<Box<dyn Projector<P>>>,
    names: &[&str],
) -> Result<Exit, String> {
    launch(
        name,
        plan,
        file,
        data,
        scale,
        painter,
        projector,
        Sources {
            bundle: Some(names),
            ..Default::default()
        },
    )
}

/// Compile the timetable and all companion placements together on each launch.
#[cfg(feature = "activity-trial")]
pub fn run_with_activities<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    name: String,
    root: &std::path::Path,
    data: D,
    scale: f64,
    painter: impl FnMut([u32; 2]) -> Result<Render, String> + Send + 'static,
    projector: Option<Box<dyn Projector<P>>>,
    bundle: Option<&[&str]>,
) -> Result<Exit, String> {
    launch(
        name,
        activity::compile_plan(root)?,
        root.join(api::live::FILE),
        data,
        scale,
        painter,
        projector,
        Sources {
            activities: Some(root),
            bundle,
        },
    )
}

fn launch<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    name: String,
    plan: exact_plan::Plan,
    file: PathBuf,
    data: D,
    scale: f64,
    painter: impl FnMut([u32; 2]) -> Result<Render, String> + Send + 'static,
    projector: Option<Box<dyn Projector<P>>>,
    sources: Sources<'_>,
) -> Result<Exit, String> {
    let mut roster = data.canvas_surfaces();
    let drawers = roster.len();
    let mut providers = BTreeSet::new();
    if let Some(p) = &projector {
        let (name, arity) = p.surface();
        roster.push((name.to_owned(), arity));
        providers.insert(name.to_owned());
    }
    let bundled = sources.bundle.is_some();
    let ordinary = || {
        if bundled {
            api::live::drawing_bundle(&plan, &roster)
        } else {
            api::live::drawing_services(&plan, &roster)
        }
    };
    #[cfg(feature = "activity-trial")]
    let placements = if let Some(root) = sources.activities {
        Some(api::activity::drawing(root, &plan, &roster, bundled)?)
    } else {
        ordinary()?;
        None
    };
    #[cfg(not(feature = "activity-trial"))]
    ordinary()?;
    #[cfg(not(feature = "guest-trial"))]
    if bundled {
        return Err("link the GTK page provider to open the bundle".into());
    }
    let pages = Pages {
        #[cfg(feature = "guest-trial")]
        documents: sources
            .bundle
            .map(|names| {
                let root = file.parent().ok_or("missing query directory")?;
                reader::Documents::bundled(&plan, root, names)
            })
            .transpose()?,
    };
    roster.truncate(drawers);
    let root = file.parent().ok_or("missing query directory")?;
    #[cfg(feature = "activity-trial")]
    let root = sources.activities.unwrap_or(root);
    let ready = Ready {
        images: api::Images::bundled(root, &plan)?,
        entry: LaunchUrl::default(),
        dev: false,
        name,
        plan,
        file,
        drawers: roster,
        providers,
        pages,
        #[cfg(feature = "activity-trial")]
        placements,
        #[cfg(all(feature = "activity-queries", not(feature = "activity-trial")))]
        placements: None,
        #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
        witness: None,
        #[cfg(all(
            feature = "signed-live",
            feature = "signed-network",
            feature = "vulkan-canvas"
        ))]
        active: None,
        #[cfg(feature = "drawing-activities")]
        installed: None,
        #[cfg(feature = "drawing-activities")]
        commands: None,
    };
    present(
        ready,
        data,
        scale.into(),
        move || Ok(Box::new(painter)),
        Hosts {
            projector,
            artwork: None,
        },
    )
}

struct Ready {
    images: api::Images,
    entry: LaunchUrl,
    dev: bool,
    name: String,
    plan: exact_plan::Plan,
    file: PathBuf,
    drawers: Vec<(String, usize)>,
    providers: BTreeSet<String>,
    pages: Pages,
    #[cfg(feature = "activity-queries")]
    placements: Option<Vec<api::activity::Placement>>,
    #[cfg(feature = "drawing-activities")]
    installed: Option<exact_core_plan::host_facts::DeliveryFacts>,
    #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
    witness: Option<updates::Witness>,
    #[cfg(all(
        feature = "signed-live",
        feature = "signed-network",
        feature = "vulkan-canvas"
    ))]
    active: Option<updates::live::drawing::Active>,
    #[cfg(feature = "drawing-activities")]
    commands: Option<commands::Policy>,
}

#[cfg(feature = "drawing-activities")]
fn buttons<D, P>(
    make: impl Fn() -> (D, Option<Box<dyn Projector<P>>>),
) -> impl Fn() -> (D, Hosts<P>) {
    move || {
        let (data, projector) = make();
        (
            data,
            Hosts {
                projector,
                artwork: None,
            },
        )
    }
}

/// A linked release keeps its verified worker open across reloads. Each
/// session gets a fresh drawing source, projector, painters and channels.
#[cfg(feature = "drawing-activities")]
pub fn installed<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    checksum: &[u8; 32],
    scale: f64,
    make: impl Fn() -> (D, Option<Box<dyn Projector<P>>>),
    painter: fn([u32; 2]) -> Result<Render, String>,
) -> Result<(), String> {
    installed_with(
        checksum,
        scale.into(),
        buttons(make),
        api::activity::Drawing::decode,
        move || Ok(Box::new(painter)),
    )
}

/// Installed applications follow their window. A fixed scale also supports
/// callers that supply their own backing dimensions.
#[derive(Clone, Copy)]
pub enum BackingScale {
    Window,
    Fixed(f64),
}

impl From<f64> for BackingScale {
    fn from(scale: f64) -> Self {
        Self::Fixed(scale)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct WindowSample {
    w: i32,
    h: i32,
    scale: f64,
}

pub(super) fn watch_window(window: &Window, port: &gtk4::ScrolledWindow, input: Sender<Action>) {
    let weak = window.downgrade();
    let last = Cell::new(None);
    let report = scroll::watch_size(port, move |w, h| {
        let Some(surface) = weak
            .upgrade()
            .filter(|win| win.is_mapped())
            .and_then(|win| win.surface())
        else {
            return;
        };
        let sample = WindowSample {
            w,
            h,
            scale: surface.scale(),
        };
        if last.replace(Some(sample)) != Some(sample) {
            let _ = input.send(Action::CanvasSize(sample));
        }
    });
    let signal = Rc::new(Cell::new(None));
    let mapped = signal.clone();
    window.connect_map(move |win| {
        if let Some(surface) = win.surface() {
            let changed = report.clone();
            let id = surface.connect_scale_notify(move |_| changed());
            mapped.set(Some((surface, id)));
            report();
        }
    });
    window.connect_unmap(move |_| {
        if let Some((surface, id)) = signal.take() {
            surface.disconnect(id);
        }
    });
}

/// Use one offscreen Vulkan device for the session's Canvas 2D recordings.
#[cfg(feature = "vulkan-canvas")]
pub fn installed_vulkan<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    checksum: &[u8; 32],
    scale: impl Into<BackingScale>,
    make: impl Fn() -> (D, Option<Box<dyn Projector<P>>>),
) -> Result<(), String> {
    installed_vulkan_with_hosts(checksum, scale, buttons(make))
}

#[cfg(feature = "vulkan-canvas")]
pub fn installed_vulkan_with_hosts<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    checksum: &[u8; 32],
    scale: impl Into<BackingScale>,
    make: impl Fn() -> (D, Hosts<P>),
) -> Result<(), String> {
    vulkan::verify()?;
    installed_with(
        checksum,
        scale.into(),
        make,
        api::activity::Drawing::decode,
        vulkan::factory,
    )
}

/// The page edition needs its own linked package and an available WebKit process.
#[cfg(feature = "page-activities")]
pub fn installed_vulkan_page<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    checksum: &[u8; 32],
    scale: impl Into<BackingScale>,
    make: impl Fn() -> (D, Option<Box<dyn Projector<P>>>),
) -> Result<(), String> {
    installed_vulkan_page_with_hosts(checksum, scale, buttons(make))
}

#[cfg(feature = "page-activities")]
pub fn installed_vulkan_page_with_hosts<
    D: DrawingSource + Send + 'static,
    P: Into<Motion> + 'static,
>(
    checksum: &[u8; 32],
    scale: impl Into<BackingScale>,
    make: impl Fn() -> (D, Hosts<P>),
) -> Result<(), String> {
    vulkan::verify()?;
    installed_with(
        checksum,
        scale.into(),
        make,
        api::activity::Drawing::decode_page,
        vulkan::factory,
    )
}

#[cfg(feature = "drawing-activities")]
fn installed_with<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    checksum: &[u8; 32],
    scale: BackingScale,
    make: impl Fn() -> (D, Hosts<P>),
    decode: fn(
        &api::activity::Drawing,
        &[u8],
        &[u8; 32],
        &std::path::Path,
    ) -> Result<api::activity::Local, String>,
    painter: impl Fn() -> Result<Factory, String> + Send + Copy + 'static,
) -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (entry, args) = LaunchUrl::split(&args)?;
    let (verify, dev) = match args {
        [] => (false, false),
        [arg] if arg == "--verify" => (true, false),
        [arg] if arg == "--dev" && cfg!(debug_assertions) => (false, true),
        [arg] if arg == "--protocol" => {
            println!("{}", api::Provider::DrawingActivities.protocol());
            return Ok(());
        }
        _ => return Err("expected --protocol, --verify or no arguments".into()),
    };
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bytes = std::fs::read(exe.with_file_name("app.exact")).map_err(|e| e.to_string())?;
    let (_worker, file) = activity::pin(&exe.with_file_name(api::live::FILE))?;
    loop {
        let (data, hosts) = make();
        let drawing = roster(&data, &hosts);
        let local = decode(&drawing, &bytes, checksum, &file)?;
        if local.plan.app_id != data.app_id() {
            return Err("the drawing source belongs to another app".into());
        }
        if verify {
            return Ok(());
        }
        entry.check(&local.plan)?;
        let ready = installed_ready(local, drawing, file.clone(), entry.clone(), dev)?;
        if present(ready, data, scale, painter, hosts)? == Exit::Closed {
            return Ok(());
        }
    }
}

#[cfg(feature = "drawing-activities")]
fn roster<P: 'static>(data: &impl DrawingSource, hosts: &Hosts<P>) -> api::activity::Drawing {
    api::activity::Drawing {
        drawers: data.canvas_surfaces(),
        artwork: hosts.artwork.as_ref().map(|a| {
            let (name, arity) = a.surface();
            (name.to_owned(), arity)
        }),
        projector: hosts.projector.as_ref().map(|p| {
            let (name, arity) = p.surface();
            (name.to_owned(), arity)
        }),
    }
}

#[cfg(feature = "drawing-activities")]
fn installed_ready(
    local: api::activity::Local,
    drawing: api::activity::Drawing,
    file: PathBuf,
    entry: LaunchUrl,
    dev: bool,
) -> Result<Ready, String> {
    #[cfg(feature = "page-activities")]
    let pages = match local.page {
        Some(page) => {
            let documents = reader::Documents::admitted(page)?;
            reader::check_process()?;
            Pages {
                documents: Some(documents),
            }
        }
        None => Pages::default(),
    };
    #[cfg(not(feature = "page-activities"))]
    let pages = Pages::default();
    Ok(Ready {
        images: local.images,
        entry,
        dev,
        commands: Some(commands::Policy::read(&local.plan)),
        name: local.name,
        plan: local.plan,
        file,
        drawers: drawing.drawers,
        providers: drawing
            .projector
            .into_iter()
            .chain(drawing.artwork)
            .map(|(name, _)| name)
            .collect(),
        pages,
        placements: Some(local.placements),
        installed: local.installed.as_ref().map(|id| id.facts()),
        #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
        witness: None,
        #[cfg(all(
            feature = "signed-live",
            feature = "signed-network",
            feature = "vulkan-canvas"
        ))]
        active: None,
    })
}

#[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
pub fn updated_vulkan<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    scale: BackingScale,
    make: impl Fn() -> (D, Option<Box<dyn Projector<P>>>),
) -> Result<(), String> {
    updated_vulkan_with_hosts(scale, buttons(make))
}

#[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
pub fn updated_vulkan_with_hosts<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    scale: BackingScale,
    make: impl Fn() -> (D, Hosts<P>),
) -> Result<(), String> {
    vulkan::verify()?;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (entry, args) = LaunchUrl::split(&args)?;
    let verify = match args {
        [] => false,
        [arg] if arg == "--verify" => true,
        [arg] if arg == "--protocol" => {
            println!("{}", api::Provider::DrawingActivities.protocol());
            return Ok(());
        }
        _ => return Err("expected --protocol, --verify or no arguments".into()),
    };
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (_worker, file) = activity::pin(&exe.with_file_name(api::live::FILE))?;
    let check = |content: &api::delivery::linked::Content, data: &D, hosts: &Hosts<P>| {
        if content.drawing != roster(data, hosts) || content.session.plan.app_id != data.app_id() {
            return Err("The installed drawing providers do not match the release.".to_owned());
        }
        Ok(())
    };
    updates::drawing::installed(
        &exe,
        &file,
        verify,
        entry.clone(),
        |content| {
            let (data, hosts) = make();
            check(content, &data, &hosts)
        },
        |mut launch, mut content, mut witness| loop {
            let (data, hosts) = make();
            check(&content, &data, &hosts)?;
            let mut ready = installed_ready(
                content.session,
                content.drawing,
                file.clone(),
                entry.clone(),
                false,
            )?;
            ready.installed = Some(launch.facts.clone());
            ready.witness = witness.take();
            #[cfg(feature = "signed-live")]
            {
                ready.active = launch.active.clone();
            }
            if present(ready, data, scale, vulkan::factory, hosts)? == Exit::Closed {
                return Ok(());
            }
            content = launch.open()?;
        },
    )
}

fn present<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    ready: Ready,
    data: D,
    scale: BackingScale,
    painter: impl FnOnce() -> Result<Factory, String> + Send + 'static,
    hosts: Hosts<P>,
) -> Result<Exit, String> {
    let Ready {
        images,
        entry,
        #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
        mut witness,
        #[cfg(all(
            feature = "signed-live",
            feature = "signed-network",
            feature = "vulkan-canvas"
        ))]
        active,
        dev,
        name,
        plan,
        file,
        drawers,
        providers,
        pages,
        #[cfg(feature = "activity-queries")]
        placements,
        #[cfg(feature = "drawing-activities")]
        installed,
        #[cfg(feature = "drawing-activities")]
        commands,
    } = ready;
    let exit = Rc::new(Cell::new(Exit::Closed));
    #[cfg(feature = "activity-queries")]
    let (activities, service) = placements.map(activity::connect).unzip();
    #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
    let cancel = witness.as_ref().map(updates::Witness::cancel_on_close);
    #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
    let probe = witness
        .as_mut()
        .map(|w| w.probe.insert(crate::live::Probe::default()).clone());
    #[cfg(all(
        feature = "signed-live",
        feature = "signed-network",
        feature = "vulkan-canvas"
    ))]
    let live = active
        .as_ref()
        .map(|_| Arc::new(std::sync::atomic::AtomicBool::new(false)));
    #[cfg(all(
        feature = "signed-network",
        feature = "signed-live",
        feature = "vulkan-canvas"
    ))]
    let probe = probe.or_else(|| active.as_ref().map(|_| crate::live::Probe::default()));
    let options = Options {
        #[cfg(all(
            feature = "signed-live",
            feature = "signed-network",
            feature = "vulkan-canvas"
        ))]
        live: live.clone(),
        #[cfg(all(
            feature = "signed-network",
            feature = "signed-live",
            feature = "vulkan-canvas"
        ))]
        live_queries: active.as_ref().and(probe.clone()),
        entry,
        #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
        witness,
        dev,
        canvas_exit: Some(exit.clone()),
        follow_canvas_scale: matches!(scale, BackingScale::Window),
        #[cfg(feature = "drawing-activities")]
        commands,
        #[cfg(feature = "activity-queries")]
        activities,
        ..Default::default()
    };
    let (queries, supervisor) = {
        #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
        let observed = probe
            .clone()
            .map(|p| crate::live::Queries::observed(file.clone(), p));
        #[cfg(not(all(feature = "signed-network", feature = "vulkan-canvas")))]
        let observed = None;
        observed.unwrap_or_else(|| crate::live::Queries::start(file))?
    };
    let result = window(name, options, move |font, channels| {
        let (size, scale) = match (scale, channels.events.recv()) {
            (BackingScale::Fixed(s), Ok(Action::Size(w, h))) => (worker::dimensions(w, h)?, s),
            (BackingScale::Window, Ok(Action::CanvasSize(sample))) => {
                (worker::dimensions(sample.w, sample.h)?, sample.scale)
            }
            _ => return Ok(()),
        };
        let clock = wall::Clock::new(&plan)?;
        let origin = clock.as_ref().map_or_else(Instant::now, |c| c.origin);
        let inputs = HostInputs {
            viewport: viewport(size),
            platform: Box::new(font.measurer()),
            column: exact_core_plan::StyleColumn::Neutral,
        };
        let media = crate::host::media_for(&plan);
        let routed = plan.router.is_some();
        let links = api::desktop_links();
        #[cfg(all(
            feature = "signed-live",
            feature = "signed-network",
            feature = "vulkan-canvas"
        ))]
        let links = if active.is_some() {
            api::delivery::live_links()
        } else {
            links
        };
        let mut core: CoreEngine = CoreEngine::product(plan, 1, inputs, links)?;
        #[cfg(feature = "drawing-activities")]
        if let Some(identity) = installed {
            core.set_delivery(identity);
        }
        if let Some(c) = clock.as_ref() {
            c.boot(&mut core);
        }
        #[cfg(feature = "activity-queries")]
        let activities = if let Some(make) = service {
            let mut service = make();
            service.origin = origin;
            #[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
            service.subscribe(channels.input.clone());
            if core.set_activities(true, None) != Verdict::Accepted {
                return Err("cannot link the activity display".into());
            }
            Some(service)
        } else {
            None
        };
        let drawers = drawers.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>();
        let mut engine = CoreDrawing::new(core, DrawSession::new(1).advance(), &drawers, scale)?;
        engine
            .open(channels.entry.url())
            .map_err(|e| format!("{e:?}"))?;
        if engine.live_clock(Box::new(move || origin.elapsed().as_secs_f64() * 1000.))
            != Verdict::Accepted
        {
            return Err("cannot install the canvas clock".into());
        }
        let wake = || {
            let input = channels.input.clone();
            move || {
                let _ = input.send(Action::Wake);
            }
        };
        let mail = Arc::new(Mailbox::default());
        mail.wake_with(Box::new(wake()));
        let (done, results) = mpsc::channel();
        let notify = wake();
        let worker = DrawCarrier::start_checked(
            move || data,
            |_| Ok(()),
            move |cap, reply| {
                if done.send((cap, reply)).is_ok() {
                    notify();
                }
            },
            wake(),
        )?;
        let mut session = Session {
            #[cfg(all(
                feature = "signed-live",
                feature = "signed-network",
                feature = "vulkan-canvas"
            ))]
            attempt: active.as_ref().map(|_| activation::Attempt::default()),
            pages,
            #[cfg(feature = "activity-queries")]
            activities,
            engine,
            hosts,
            providers,
            bindings: Vec::new(),
            #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
            probe,
            queries,
            clock,
            size,
            mail,
            worker,
            results,
            painter: painter()?,
            pending: HashMap::new(),
            retire: VecDeque::new(),
            backings: HashMap::new(),
            scene: Default::default(),
            display: Default::default(),
            media,
            nav: Default::default(),
            fields: FieldEvents::default(),
            typed: HashMap::new(),
            scroll: HashMap::new(),
            pictures: HashMap::new(),
            ack: None,
            shown: None,
            dirty: false,
        };
        session.settle()?;
        #[cfg(all(
            feature = "signed-live",
            feature = "signed-network",
            feature = "vulkan-canvas"
        ))]
        if let (Some(active), Some(cancelled)) = (active, live) {
            return active.control(channels.input.clone(), cancelled, |control| {
                worker::drive::<false, _>(
                    session,
                    worker::Interactions {
                        routed,
                        ..Default::default()
                    },
                    Default::default(),
                    images,
                    font.row,
                    origin,
                    channels,
                    Some(control),
                )
            });
        }
        worker::drive::<false, _>(
            session,
            worker::Interactions {
                routed,
                ..Default::default()
            },
            Default::default(),
            images,
            font.row,
            origin,
            channels,
            #[cfg(feature = "signed-live")]
            None,
        )
    });
    #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
    if let Some(stop) = cancel {
        stop();
    }
    supervisor.join().map_err(|_| "query supervisor failed")?;
    result.map(|()| exit.get())
}

type Backings = HashMap<(u32, u32), (Render, Arc<api::Raster>)>;

fn update(
    layers: &mut Backings,
    painter: &mut dyn FnMut([u32; 2]) -> Result<Render, String>,
    drawings: &[CanvasDrawing],
) -> Result<(), String> {
    // Release the whole retiring set before charging any new Vulkan targets
    // to the pixel budget. GTK holds independent references to the old pixels.
    for drawing in drawings.iter().filter(|d| d.reset) {
        layers.remove(&(drawing.identity.node, drawing.identity.generation));
    }
    for drawing in drawings.iter().filter(|d| !d.list.lists.is_empty()) {
        let key = (drawing.identity.node, drawing.identity.generation);
        let pixels = |side| (f64::from(side) * drawing.scale).round() as i32;
        let size = worker::dimensions(
            pixels(drawing.content.width),
            pixels(drawing.content.height),
        )?;
        let mut paint = match layers.remove(&key) {
            Some((paint, _)) => paint,
            None => painter([size.0, size.1])?,
        };
        let image = paint(drawing)?;
        if (image.width, image.height) != size || image.rgba.len() != (size.0 * size.1 * 4) as usize
        {
            return Err("canvas pixels do not match the requested backing".into());
        }
        layers.insert(key, (paint, Arc::new(image)));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/desktop/canvas.rs"]
mod tests;

fn take_reload(engine: &mut CoreDrawing) -> bool {
    engine
        .drain_terminal_commands()
        .into_iter()
        .any(|(name, args)| name == "reload" && args.is_empty())
}

fn run_turns(engine: &mut CoreDrawing) -> Result<(), String> {
    loop {
        match engine.run() {
            Verdict::Idle => break,
            v @ (Verdict::Suspended | Verdict::QueueFull | Verdict::CommitRefused) => {
                return Err(format!("canvas turn failed with {v:?}"));
            }
            _ => {}
        }
    }
    engine.forget_turns(engine.next_turn_index());
    Ok(())
}

impl<P: Into<Motion> + 'static> Session<P> {
    fn resize(&mut self, w: i32, h: i32) -> Result<(), String> {
        let size = worker::dimensions(w, h)?;
        if size != self.size {
            if self.engine.resize(viewport(size)) != Verdict::Accepted {
                return Err("canvas resize refused".into());
            }
            self.size = size;
            self.dirty = true;
        }
        Ok(())
    }

    fn post(&mut self, target: Target, event: Event) {
        let identity = self.engine.shown_identity();
        self.engine
            .post_shown(identity, self.display.revision, target.generation, event);
    }

    fn pump(&mut self) -> Result<(), String> {
        run_turns(&mut self.engine)?;
        for entry in self.mail.take() {
            if let Mail::Called(key, value) = entry {
                if let Some(cap) = self.pending.remove(&key) {
                    #[cfg(all(
                        feature = "signed-live",
                        feature = "signed-network",
                        feature = "vulkan-canvas"
                    ))]
                    let ok = value.is_ok();
                    let _verdict = self.engine.deliver(&cap, Reply::Called(value));
                    #[cfg(all(
                        feature = "signed-live",
                        feature = "signed-network",
                        feature = "vulkan-canvas"
                    ))]
                    if let Some(attempt) = &mut self.attempt {
                        attempt.completed(key, ok && _verdict == Verdict::Accepted);
                    }
                }
            }
        }
        for (cap, reply) in self.results.try_iter() {
            if self.engine.deliver(&cap, reply) == Verdict::CommitRefused {
                return Err("invalid canvas commands".into());
            }
        }
        for key in self.engine.take_cancelled() {
            #[cfg(all(
                feature = "signed-live",
                feature = "signed-network",
                feature = "vulkan-canvas"
            ))]
            if let Some(attempt) = &mut self.attempt {
                attempt.completed(key, false);
            }
            self.queries.cancel(key);
            self.pending.remove(&key);
        }
        #[cfg(all(
            feature = "signed-network",
            feature = "signed-live",
            feature = "vulkan-canvas"
        ))]
        if let Some(attempt) = &mut self.attempt {
            attempt.refresh(&mut self.engine)?;
        }
        for call in self.engine.take_calls() {
            let key = <CoreDrawing as Engine>::info(&call.capability).ticket;
            self.pending.insert(key, call.capability);
            let answer = Answer::to(key, self.mail.clone());
            let Ok(exact_plan::Value::List(args)) = exact_plan::Value::from_bytes(&call.args)
            else {
                return Err("invalid query arguments".into());
            };
            #[cfg(feature = "activity-queries")]
            let Some(answer) =
                activity::dispatch(self.activities.as_deref_mut(), &call.source, &args, answer)
            else {
                continue;
            };
            #[cfg(all(
                feature = "signed-live",
                feature = "signed-network",
                feature = "vulkan-canvas"
            ))]
            if let Some(attempt) = &mut self.attempt {
                attempt.issued(key, &call.source);
            }
            self.queries.call(&call.source, &args, answer);
        }
        self.retire.extend(self.engine.take_draw_retirements());
        while let Some(&id) = self.retire.front() {
            match self.worker.post(DrawWork::Retire(id)) {
                Ok(()) => {
                    self.retire.pop_front();
                }
                Err(mpsc::TrySendError::Full(_)) => return Ok(()),
                Err(_) => return Err("drawing worker stopped".into()),
            }
        }
        self.engine.draw_queue_room(self.worker.room());
        for job in self.engine.take_draws()? {
            self.worker
                .post(DrawWork::Draw(job))
                .map_err(|_| "drawing worker stopped")?;
        }
        Ok(())
    }

    fn publish(&mut self) -> Result<(), String> {
        if self.ack.is_some() {
            return Ok(());
        }
        let frame = if !self.providers.is_empty() {
            self.engine.take_canvas_with_bindings(
                &mut self.display,
                &self.providers,
                &mut self.bindings,
            )?
        } else {
            self.engine.take_canvas_with_display(&mut self.display)?
        };
        let Some(frame) = frame else {
            return Ok(());
        };
        self.scene.apply(&frame.scene)?;
        if let Some(media) = self.media.as_deref_mut() {
            *media = self.engine.image_and_vector_rows()?;
        }
        self.backings.retain(|&(node, generation), _| {
            self.scene
                .item(node)
                .is_some_and(|item| item.node.generation == generation)
        });
        for drawing in &frame.drawings {
            let id = &drawing.identity;
            if let Some(failure) = self.engine.draw_failure(id.node) {
                return Err(format!("canvas drawing failed with {failure:?}"));
            }
            let item = self.scene.item(id.node).ok_or("missing canvas")?.node;
            let rect = drawing.content;
            if id.generation != item.generation
                || drawing.revision != self.display.revision
                || (rect.x, rect.y, rect.width, rect.height) != (0., 0., item.width, item.height)
                || drawing.list.wants_frame
            {
                return Err("expected a full, event-driven canvas".into());
            }
        }
        update(&mut self.backings, &mut self.painter, &frame.drawings)?;
        #[cfg(all(
            feature = "signed-live",
            feature = "signed-network",
            feature = "vulkan-canvas"
        ))]
        if let Some(attempt) = &mut self.attempt {
            attempt.drawn |= !frame.drawings.is_empty();
        }
        self.nav = Navigation::read(&self.scene, &self.display, None);
        self.ack = Some(frame.acknowledgement);
        self.dirty = true;
        Ok(())
    }
}

fn projection_canvas<'a>(
    scene: &'a exact_scene::Snapshot,
    nav: &Navigation,
    binding: &CanvasBinding,
) -> Result<Option<&'a exact_scene::Item>, String> {
    let canvas = scene.item(binding.node).ok_or("missing canvas node")?;
    if canvas.node.generation != binding.generation
        || Kind::of(canvas.node.kind) != Some(Kind::Canvas)
    {
        return Err("stale canvas binding".into());
    }
    Ok((!nav.covered(scene, binding.node)).then_some(canvas))
}

impl<P: Into<Motion> + 'static> Backend for Session<P> {
    fn surface(&self) -> Surface<'_> {
        Surface {
            view: View {
                snapshot: &self.scene,
                companion: &self.display,
                menus: None,
                scroll: &self.scroll,
                focus: None,
                caret: None,
                typed: &self.typed,
                pictures: &self.pictures,
                size: self.size,
            },
            nav: &self.nav,
            media: self.media.as_deref(),
            engine: &self.engine,
            presented: self.shown.as_ref(),
        }
    }
    fn take_reload(&mut self) -> bool {
        #[cfg(all(
            feature = "signed-live",
            feature = "signed-network",
            feature = "vulkan-canvas"
        ))]
        if let Some(attempt) = &mut self.attempt {
            return attempt.commands(&mut self.engine);
        }
        take_reload(&mut self.engine)
    }

    fn provider(&self) -> &impl Http {
        &self.pages
    }
    fn projections(&self, controls: &[Control]) -> Result<Vec<Layer>, String> {
        if self.bindings.is_empty() {
            return Ok(vec![]);
        }
        let mounted: HashMap<_, _> = controls.iter().map(|c| (c.target.node, c)).collect();
        let mut layers = Vec::with_capacity(self.bindings.len());
        for binding in &self.bindings {
            let Some(canvas) = projection_canvas(&self.scene, &self.nav, binding)? else {
                continue;
            };
            let owner = mounted.get(&binding.node).ok_or("missing host canvas")?;
            if owner.kind != Kind::Canvas || owner.target.generation != binding.generation {
                return Err("stale host canvas".into());
            }
            if let Some(art) = self
                .hosts
                .artwork
                .as_ref()
                .filter(|a| a.surface().0 == binding.name)
            {
                let layer = artwork::compose(
                    art.as_ref(),
                    binding,
                    canvas,
                    owner.target,
                    &mounted,
                    &self.scene,
                )?;
                layers.push(Layer::Artwork(owner.target, layer));
                continue;
            }
            let projector = self
                .hosts
                .projector
                .as_ref()
                .filter(|p| p.surface().0 == binding.name)
                .ok_or("missing button projector")?;
            let mut children = Vec::with_capacity(canvas.children.len());
            let mut targets = Vec::with_capacity(canvas.children.len());
            for &id in &canvas.children {
                let child = self.scene.item(id).ok_or("missing canvas child")?;
                let c = mounted.get(&id).ok_or("missing canvas control")?;
                if c.parent != Some(owner.target)
                    || c.target.generation != child.node.generation
                    || !matches!(c.kind, Kind::Button | Kind::Pressable)
                    || c.meta.has_gesture
                {
                    return Err("expected direct native buttons on the host canvas".into());
                }
                children.push(child);
                targets.push((c.target, [child.node.width, child.node.height]));
            }
            let rows = projector.project(binding, canvas, &children)?;
            layers.push(Layer::Buttons(Buttons {
                parent: owner.target,
                children: targets,
                motions: rows.into_iter().map(Into::into).collect(),
            }));
        }
        Ok(layers)
    }
    fn canvases(&self, photos: &mut HashMap<u32, raster::Photo>) {
        for node in self.scene.paint_order() {
            if let Some(item) = self
                .scene
                .item(node)
                .filter(|i| Kind::of(i.node.kind) == Some(Kind::Canvas))
            {
                // Leave an unresolved canvas to the ordinary unsupported-node check.
                if !self.providers.is_empty()
                    && !self.bindings.iter().any(|b| b.node == node)
                    && self.engine.draw_surface(node).is_none()
                {
                    continue;
                }
                let bitmap = self
                    .backings
                    .get(&(node, item.node.generation))
                    .map(|(_, image)| image.clone());
                photos.insert(node, raster::Photo::canvas(bitmap));
            }
        }
    }
    fn stale(&self) -> bool {
        self.dirty
    }
    fn hold(&mut self) {
        self.dirty = false;
    }
    fn present(
        &mut self,
        painted: Painted,
        sizes: &[exact_image_api::ImageSize],
    ) -> Result<(), String> {
        self.shown = Some(painted);
        #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
        if !self.backings.is_empty() {
            if let Some(p) = &self.probe {
                p.drawn();
            }
        }
        if let Some(ack) = self.ack.take() {
            if self.engine.acknowledge_canvas(&ack) != Verdict::Accepted {
                return Err("canvas presentation refused".into());
            }
        }
        if !sizes.is_empty() {
            match self.engine.terminal_image_sizes(sizes) {
                Verdict::Accepted | Verdict::Idle | Verdict::Dropped => {}
                verdict => return Err(format!("could not measure images: {verdict:?}")),
            }
        }
        self.settle()
    }
    fn image_results(&mut self, results: Vec<raster::Outcome>) -> Result<(), String> {
        raster::deliver(&mut self.engine, results)?;
        self.settle()
    }
    fn settle(&mut self) -> Result<(), String> {
        self.pump()
    }
    fn appearance(&mut self, dark: bool, accent: Option<u32>) -> Result<(), String> {
        if self.engine.set_platform_appearance(dark, accent)? {
            self.pump()?;
        }
        Ok(())
    }

    fn picture(&mut self, _: f64) -> Result<Option<crate::Frame>, String> {
        // Take the scene after any waiting input. A later turn can invalidate
        // document grants before the worker collects the frame's controls.
        self.publish()?;
        Ok(None)
    }
    fn input(&mut self, action: Action) -> Result<(), String> {
        match action {
            #[cfg(feature = "activity-queries")]
            Action::Activity(event) => {
                if let Some(service) = self.activities.as_mut() {
                    service.event(event, &mut self.engine)?;
                }
            }
            Action::Size(w, h) => self.resize(w, h)?,
            Action::CanvasSize(sample) => {
                self.resize(sample.w, sample.h)?;
                self.engine.set_backing_scale(sample.scale)?;
            }
            #[cfg(feature = "guest-trial")]
            Action::Measured(value) => {
                value.apply(&mut self.engine)?;
            }
            #[cfg(feature = "guest-trial")]
            Action::Message(value) => value.apply(&mut self.engine)?,
            Action::Press(t) => {
                self.post(t, Event::Press { node: t.node });
            }
            Action::Scroll(t, position) => {
                self.engine.post(Event::Scroll {
                    node: t.node,
                    motion: ScrollMotion::Offset(position.offset),
                    position: Some(position),
                });
            }
            Action::Edit(t, _, text) => {
                self.post(t, Event::Text { node: t.node, text });
            }
            Action::Back(_) => {
                self.engine.post(Event::Back);
            }
            other => self.fields.apply(&mut self.engine, &self.display, other)?,
        }
        self.settle()
    }
    fn deadline(&mut self) -> Option<f64> {
        let due = self.engine.armed_deadline().map(|a| a.time.at_ms);
        #[cfg(feature = "activity-queries")]
        let due = activity::next_deadline(self.activities.as_deref_mut(), due);
        self.clock
            .as_ref()
            .map(|c| due.map_or(c.next, |at| at.min(c.next)))
            .or(due)
    }
    fn wake(&mut self, now: f64) -> Result<(), String> {
        if let Some(clock) = &mut self.clock {
            clock.refresh(now, &mut self.engine)?;
        }
        #[cfg(feature = "activity-queries")]
        if let Some(service) = self.activities.as_mut() {
            service.advance(now)?;
        }
        if let Some(arm) = self
            .engine
            .armed_deadline()
            .filter(|arm| arm.time.at_ms <= now)
        {
            self.engine.post_deadline(arm, now);
        }
        self.settle()
    }
}

#[path = "projection.rs"]
mod projection;
#[cfg(test)]
use projection::ordered;
use projection::Buttons;
pub(super) use projection::{Display, Layer};
pub use projection::{Motion, Placement, Projector};

#[derive(Default)]
struct FieldEvents {
    active: Option<(Target, u64)>,
}

impl FieldEvents {
    fn apply(
        &mut self,
        engine: &mut CoreEngine,
        display: &TerminalCompanion,
        action: Action,
    ) -> Result<(), String> {
        let current = |t: Target| engine.node_generation(t.node) == Some(t.generation);
        match action {
            Action::Editor(t, serial, entered) if current(t) => {
                if entered {
                    if self.active.is_some_and(|(_, n)| n >= serial) {
                        return Ok(());
                    }
                    self.active = Some((t, serial));
                } else {
                    if self.active != Some((t, serial)) {
                        return Ok(());
                    }
                    self.active = None;
                }
                engine.terminal_focus(t.node, entered)?;
            }
            Action::FieldKey(t, key)
                if current(t)
                    && self.active.is_some_and(|(active, _)| active == t)
                    && display
                        .nodes
                        .get(&t.node)
                        .is_some_and(|m| m.has_key && !m.secure) =>
            {
                engine.dispatch_terminal_key(Some(t.node), None, &key)?;
            }
            Action::Hover(t, over)
                if current(t)
                    && display
                        .nodes
                        .get(&t.node)
                        .is_some_and(|m| m.has_hover && !m.pointer_ignored) =>
            {
                engine.terminal_hover(t.node, over)?;
            }
            Action::Submit(t, _) if current(t) => engine.terminal_submit(t.node)?,
            _ => {}
        }
        Ok(())
    }
}

impl Display {
    pub(super) fn watch(&self, widget: &Widget, control: &Control, input: &Sender<Action>) {
        if !self.fields || !control.meta.has_key || control.meta.secure {
            return;
        }
        let target = control.target;
        let tx = input.clone();
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, mods| {
            if let Some(name) = field_key(key, mods) {
                let _ = tx.send(Action::FieldKey(target, name));
            }
            glib::Propagation::Proceed
        });
        widget.add_controller(keys);
    }
}

fn field_key(key: gdk::Key, mods: gdk::ModifierType) -> Option<String> {
    use gdk::{Key as K, ModifierType as M};
    if mods.intersects(M::CONTROL_MASK | M::ALT_MASK | M::SUPER_MASK | M::META_MASK | M::HYPER_MASK)
    {
        return None;
    }
    let name = match key {
        K::Return | K::KP_Enter => "Enter",
        K::BackSpace => "Backspace",
        K::Delete | K::KP_Delete => "Delete",
        K::Tab | K::ISO_Left_Tab => "Tab",
        K::Up | K::KP_Up => "ArrowUp",
        K::Down | K::KP_Down => "ArrowDown",
        K::Left | K::KP_Left => "ArrowLeft",
        K::Right | K::KP_Right => "ArrowRight",
        K::Home | K::KP_Home => "Home",
        K::End | K::KP_End => "End",
        K::Page_Up | K::KP_Page_Up => "PageUp",
        K::Page_Down | K::KP_Page_Down => "PageDown",
        _ => {
            return key
                .to_unicode()
                .filter(|c| !c.is_control())
                .map(|c| c.to_string())
        }
    };
    Some(name.into())
}
