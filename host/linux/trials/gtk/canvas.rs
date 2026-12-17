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

struct Session<P> {
    pages: Pages,
    #[cfg(feature = "activity-queries")]
    activities: Option<Box<activity::Service>>,
    engine: CoreDrawing,
    projector: Option<Box<dyn Projector<P>>>,
    providers: BTreeSet<String>,
    bindings: Vec<CanvasBinding>,
    clock: Option<Box<wall::Clock>>,
    size: (u32, u32),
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
    let ready = Ready {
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
        #[cfg(feature = "drawing-activities")]
        installed: None,
        #[cfg(feature = "drawing-activities")]
        commands: None,
    };
    present(ready, data, scale, move || Ok(Box::new(painter)), projector)
}

struct Ready {
    name: String,
    plan: exact_plan::Plan,
    file: PathBuf,
    drawers: Vec<(String, usize)>,
    providers: BTreeSet<String>,
    pages: Pages,
    #[cfg(feature = "activity-queries")]
    placements: Option<Vec<api::activity::Placement>>,
    #[cfg(feature = "drawing-activities")]
    installed: Option<api::delivery::Identity>,
    #[cfg(feature = "drawing-activities")]
    commands: Option<commands::Policy>,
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
        scale,
        make,
        api::activity::Drawing::decode,
        move || Ok(Box::new(painter)),
    )
}

/// Use one offscreen Vulkan device for the session's Canvas 2D recordings.
#[cfg(feature = "vulkan-canvas")]
pub fn installed_vulkan<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    checksum: &[u8; 32],
    scale: f64,
    make: impl Fn() -> (D, Option<Box<dyn Projector<P>>>),
) -> Result<(), String> {
    vulkan::verify()?;
    installed_with(
        checksum,
        scale,
        make,
        api::activity::Drawing::decode,
        vulkan::factory,
    )
}

/// The page edition needs its own linked package and an available WebKit process.
#[cfg(feature = "page-activities")]
pub fn installed_vulkan_page<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    checksum: &[u8; 32],
    scale: f64,
    make: impl Fn() -> (D, Option<Box<dyn Projector<P>>>),
) -> Result<(), String> {
    vulkan::verify()?;
    installed_with(
        checksum,
        scale,
        make,
        api::activity::Drawing::decode_page,
        vulkan::factory,
    )
}

#[cfg(feature = "drawing-activities")]
fn installed_with<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    checksum: &[u8; 32],
    scale: f64,
    make: impl Fn() -> (D, Option<Box<dyn Projector<P>>>),
    decode: fn(
        &api::activity::Drawing,
        &[u8],
        &[u8; 32],
        &std::path::Path,
    ) -> Result<api::activity::Local, String>,
    painter: impl Fn() -> Result<Factory, String> + Send + Copy + 'static,
) -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let verify = match args.as_slice() {
        [] => false,
        [arg] if arg == "--verify" => true,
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
        let (data, projector) = make();
        let drawing = api::activity::Drawing {
            drawers: data.canvas_surfaces(),
            projector: projector.as_ref().map(|p| {
                let (name, arity) = p.surface();
                (name.to_owned(), arity)
            }),
        };
        let local = decode(&drawing, &bytes, checksum, &file)?;
        if local.plan.app_id != data.app_id() {
            return Err("the drawing source belongs to another app".into());
        }
        if verify {
            return Ok(());
        }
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
        let ready = Ready {
            commands: Some(commands::Policy::read(&local.plan)),
            name: local.name,
            plan: local.plan,
            file: file.clone(),
            drawers: drawing.drawers,
            providers: drawing
                .projector
                .into_iter()
                .map(|(name, _)| name)
                .collect(),
            pages,
            placements: Some(local.placements),
            installed: local.installed,
        };
        if present(ready, data, scale, painter, projector)? == Exit::Closed {
            return Ok(());
        }
    }
}

fn present<D: DrawingSource + Send + 'static, P: Into<Motion> + 'static>(
    ready: Ready,
    data: D,
    scale: f64,
    painter: impl FnOnce() -> Result<Factory, String> + Send + 'static,
    projector: Option<Box<dyn Projector<P>>>,
) -> Result<Exit, String> {
    let Ready {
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
    let options = Options {
        canvas_exit: Some(exit.clone()),
        #[cfg(feature = "drawing-activities")]
        commands,
        #[cfg(feature = "activity-queries")]
        activities,
        ..Default::default()
    };
    let (queries, supervisor) = crate::live::Queries::start(file)?;
    let result = window(name, options, move |font, channels| {
        let size = match channels.events.recv() {
            Ok(Action::Size(w, h)) => worker::dimensions(w, h)?,
            _ => return Ok(()),
        };
        let clock = wall::Clock::new(&plan)?;
        let origin = clock.as_ref().map_or_else(Instant::now, |c| c.origin);
        let inputs = HostInputs {
            viewport: viewport(size),
            platform: Box::new(font.measurer()),
            column: exact_core_plan::StyleColumn::Neutral,
        };
        let routed = plan.router.is_some();
        let mut core: CoreEngine = CoreEngine::product(plan, 1, inputs, api::desktop_links())?;
        #[cfg(feature = "drawing-activities")]
        if let Some(identity) = installed {
            core.set_delivery(identity.facts());
        }
        if let Some(c) = clock.as_ref() {
            c.boot(&mut core);
        }
        #[cfg(feature = "activity-queries")]
        let activities = if let Some(make) = service {
            let mut service = make();
            service.origin = origin;
            if core.set_activities(true, None) != Verdict::Accepted {
                return Err("cannot link the activity display".into());
            }
            Some(service)
        } else {
            None
        };
        let drawers = drawers.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>();
        let mut engine = CoreDrawing::new(core, DrawSession::new(1).advance(), &drawers, scale)?;
        engine.open("/").map_err(|e| format!("{e:?}"))?;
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
            pages,
            #[cfg(feature = "activity-queries")]
            activities,
            engine,
            projector,
            providers,
            bindings: Vec::new(),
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
        worker::drive::<false>(
            session,
            worker::Interactions {
                routed,
                ..Default::default()
            },
            Default::default(),
            Default::default(),
            font.row,
            origin,
            channels,
        )
    });
    supervisor.join().map_err(|_| "query supervisor failed")?;
    result.map(|()| exit.get())
}

type Backings = HashMap<(u32, u32), (Render, Arc<api::Raster>)>;

fn update(
    layers: &mut Backings,
    painter: &mut dyn FnMut([u32; 2]) -> Result<Render, String>,
    drawing: &CanvasDrawing,
) -> Result<(), String> {
    let key = (drawing.identity.node, drawing.identity.generation);
    if drawing.reset {
        layers.remove(&key);
    }
    if drawing.list.lists.is_empty() {
        return Ok(());
    }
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
    if (image.width, image.height) != size || image.rgba.len() != (size.0 * size.1 * 4) as usize {
        return Err("canvas pixels do not match the requested backing".into());
    }
    layers.insert(key, (paint, Arc::new(image)));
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
                    self.engine.deliver(&cap, Reply::Called(value));
                }
            }
        }
        for (cap, reply) in self.results.try_iter() {
            if self.engine.deliver(&cap, reply) == Verdict::CommitRefused {
                return Err("invalid canvas commands".into());
            }
        }
        for key in self.engine.take_cancelled() {
            self.queries.cancel(key);
            self.pending.remove(&key);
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
        let frame = if self.projector.is_some() {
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
        self.backings.retain(|&(node, generation), _| {
            self.scene
                .item(node)
                .is_some_and(|item| item.node.generation == generation)
        });
        for drawing in frame.drawings {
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
            update(&mut self.backings, &mut self.painter, &drawing)?;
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
            media: None,
            engine: &self.engine,
            presented: self.shown.as_ref(),
        }
    }
    fn take_reload(&mut self) -> bool {
        take_reload(&mut self.engine)
    }

    fn provider(&self) -> &impl Http {
        &self.pages
    }
    fn projections(&self, controls: &[Control]) -> Result<Vec<Layer>, String> {
        let Some(projector) = &self.projector else {
            return Ok(vec![]);
        };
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
            layers.push(Layer {
                parent: owner.target,
                children: targets,
                motions: rows.into_iter().map(Into::into).collect(),
            });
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
                if self.projector.is_some()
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
        _: &[exact_image_api::ImageSize],
    ) -> Result<(), String> {
        self.shown = Some(painted);
        if let Some(ack) = self.ack.take() {
            if self.engine.acknowledge_canvas(&ack) != Verdict::Accepted {
                return Err("canvas presentation refused".into());
            }
        }
        self.settle()
    }
    fn settle(&mut self) -> Result<(), String> {
        self.pump()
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
            Action::Size(w, h) => {
                self.size = worker::dimensions(w, h)?;
                if self.engine.resize(viewport(self.size)) != Verdict::Accepted {
                    return Err("canvas resize refused".into());
                }
                self.dirty = true;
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

/// Map a child's local points into its canvas. The row-major matrix acts on
/// (x, y, 1). Divide the first two coordinates by the third.
#[derive(Clone, Copy, PartialEq)]
pub struct Placement {
    pub homography: [f32; 9],
    pub depth: f32,
    pub opacity: f32,
}

type Size = [f32; 2];

fn ordered(
    children: &[(Target, Size)],
    placements: Vec<Option<Placement>>,
) -> Result<Vec<(Target, Option<Placement>)>, String> {
    if children.len() != placements.len() {
        return Err("expected one placement per canvas child".into());
    }
    let mut result = Vec::with_capacity(children.len());
    for (&(target, [w, h]), placement) in children.iter().zip(placements) {
        if let Some(p) = placement {
            let [a, b, c, d, e, f, g, j, k] = p.homography;
            let determinant = a * (e * k - f * j) - b * (d * k - f * g) + c * (d * j - e * g);
            // The perspective divisor is linear, so check its extrema at the four corners.
            let corners = [k, g * w + k, j * h + k, g * w + j * h + k];
            if !p.depth.is_finite()
                || !(p.opacity > 0. && p.opacity <= 1.)
                || !determinant.is_finite()
                || determinant == 0.
                || corners.iter().any(|&z| !z.is_finite() || z <= 0.)
            {
                return Err("invalid canvas child projection".into());
            }
        }
        result.push((target, placement));
    }
    result.sort_by(|(_, a), (_, b)| {
        let depth = |p: &Option<Placement>| p.map_or(f32::NEG_INFINITY, |p| p.depth);
        depth(a).partial_cmp(&depth(b)).expect("validated depth")
    });
    Ok(result)
}

/// A host surface that arranges native buttons. Return one placement per child
/// in scene order. Use None for a hidden child and opacity in (0, 1] for a
/// visible one. Larger depths paint nearer the viewer. Equal depths preserve
/// scene order. The worker calls project with no access to GTK widgets.
/// Implement `Projector<Motion>` for animated placements.
pub trait Projector<P = Option<Placement>>: Send + 'static {
    fn surface(&self) -> (&str, usize);
    fn project(
        &self,
        binding: &CanvasBinding,
        canvas: &exact_scene::Item,
        children: &[&exact_scene::Item],
    ) -> Result<Vec<P>, String>;
}

type State = Box<dyn std::any::Any + Send>;
type Sample = (Option<Placement>, bool);

/// An app sampler for one native button. GTK retains its state for the
/// lifetime of the mount and replaces the sampler on each publication.
pub struct Motion {
    state: State,
    sample: Box<dyn FnMut(&mut State, Option<Duration>) -> Sample + Send>,
}

impl Motion {
    /// The frame interval is zero on publication. On a request to reduce
    /// motion it is None. In that case return the final placement at once.
    /// Return true to request another display frame.
    pub fn new<S: Default + Send + 'static>(
        mut sample: impl FnMut(&mut S, Option<Duration>) -> Sample + Send + 'static,
    ) -> Self {
        Self {
            state: Box::new(()),
            sample: Box::new(move |state, dt| {
                if !state.is::<S>() {
                    *state = Box::<S>::default();
                }
                sample(state.downcast_mut::<S>().unwrap(), dt)
            }),
        }
    }
}

impl From<Option<Placement>> for Motion {
    fn from(p: Option<Placement>) -> Self {
        Self::new(move |_: &mut (), _| (p, false))
    }
}

pub(super) struct Layer {
    parent: Target,
    children: Vec<(Target, Size)>,
    motions: Vec<Motion>,
}

type Positions = Vec<(Target, Option<Placement>)>;

impl Layer {
    fn inherit(&mut self, old: Layer) {
        // A keyed child can move to a different slot without remounting.
        let mut states: HashMap<_, _> = old
            .children
            .into_iter()
            .zip(old.motions)
            .map(|((target, _), m)| (target, m.state))
            .collect();
        for ((target, _), motion) in self.children.iter().zip(&mut self.motions) {
            if let Some(state) = states.remove(target) {
                motion.state = state;
            }
        }
    }

    fn sample(&mut self, elapsed: Option<Duration>) -> Result<(Positions, bool), String> {
        let mut moving = false;
        let placements = self
            .motions
            .iter_mut()
            .map(|m| {
                let (p, more) = (m.sample)(&mut m.state, elapsed);
                moving |= more;
                p
            })
            .collect();
        Ok((
            ordered(&self.children, placements)?,
            moving && elapsed.is_some(),
        ))
    }
}

struct Mounted {
    layer: Layer,
    parent: Fixed,
    buttons: HashMap<Target, (Widget, f64)>,
}

impl Mounted {
    fn apply(&mut self, elapsed: Option<Duration>) -> Result<bool, String> {
        let (positions, moving) = self.layer.sample(elapsed)?;
        let parent = &self.parent;
        let mut previous: Option<&Widget> = None;
        for (target, placement) in positions {
            let (widget, opacity) = &self.buttons[&target];
            widget.set_visible(placement.is_some());
            let Some(p) = placement else {
                continue;
            };
            if widget.prev_sibling().as_ref() != previous {
                widget.insert_after(parent, previous);
            }
            previous = Some(widget);
            widget.set_opacity(*opacity * f64::from(p.opacity));
            let [a, b, c, d, e, f, g, h, i] = p.homography;
            let matrix = graphene::Matrix::from_float([
                a, d, 0., g, b, e, 0., h, 0., 0., 1., 0., c, f, 0., i,
            ]);
            parent.set_child_transform(widget, Some(&gsk::Transform::new().matrix(&matrix)));
        }
        Ok(moving)
    }
}

#[derive(Default)]
struct Playback {
    mounted: HashMap<Target, Mounted>,
    last: i64,
    tick: Option<gtk4::TickCallbackId>,
}

impl Playback {
    fn advance(&mut self, window: &Window, dt: Duration) -> Result<bool, String> {
        let elapsed = window.settings().is_gtk_enable_animations().then_some(dt);
        let mut more = false;
        for layer in self.mounted.values_mut() {
            more |= layer.apply(elapsed)?;
        }
        Ok(more)
    }
}

pub(super) struct Display {
    fields: bool,
    playback: Rc<RefCell<Playback>>,
    close: UnboundedSender<Result<(), String>>,
}

impl Display {
    pub(super) fn new(close: UnboundedSender<Result<(), String>>, fields: bool) -> Self {
        Self {
            fields,
            playback: Rc::default(),
            close,
        }
    }

    pub(super) fn present(
        &self,
        window: &Window,
        layers: Vec<Layer>,
        widgets: &HashMap<Target, Native>,
    ) -> Result<(), String> {
        let mut playback = self.playback.borrow_mut();
        if layers.is_empty() && playback.mounted.is_empty() {
            return Ok(());
        }
        let mut previous = std::mem::take(&mut playback.mounted);
        for mut layer in layers {
            if let Some(old) = previous.remove(&layer.parent) {
                layer.inherit(old.layer);
            }
            let parent = widgets
                .get(&layer.parent)
                .ok_or("missing projected canvas")?
                .container()
                .clone();
            let mut buttons = HashMap::new();
            for (target, _) in &layer.children {
                let widget = &widgets
                    .get(target)
                    .ok_or("missing projected button")?
                    .widget;
                // Native has just restored the authored opacity for this publication.
                buttons.insert(*target, (widget.clone(), widget.opacity()));
            }
            playback.mounted.insert(
                layer.parent,
                Mounted {
                    layer,
                    parent,
                    buttons,
                },
            );
        }
        if !playback.advance(window, Duration::ZERO)? {
            if let Some(tick) = playback.tick.take() {
                tick.remove();
            }
        } else if playback.tick.is_none() {
            let weak = Rc::downgrade(&self.playback);
            let close = self.close.clone();
            playback.last = window
                .frame_clock()
                .ok_or("missing display clock")?
                .frame_time();
            playback.tick = Some(window.add_tick_callback(move |window, clock| {
                let Some(state) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                let mut play = state.borrow_mut();
                let now = clock.frame_time();
                let dt = Duration::from_micros(now.saturating_sub(play.last).max(0) as u64);
                play.last = now;
                match play.advance(window, dt) {
                    Ok(true) => return glib::ControlFlow::Continue,
                    Ok(false) => (),
                    Err(e) => {
                        let _ = close.unbounded_send(Err(e));
                    }
                }
                play.tick.take();
                glib::ControlFlow::Break
            }));
        }
        Ok(())
    }
}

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
            Action::Submit(t) if current(t) => engine.terminal_submit(t.node)?,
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
