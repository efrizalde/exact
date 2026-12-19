//! Windows presentation trial (LLP 1197 D1 and D4). One engine per window.
use display::host::ExactApp;
pub use display::paint::{Effect, Quad};
pub use display::{Frame, Held, Host};
mod carrier;
mod images;
mod module;
use exact_core_plan::{vocab::NodeType, Links, StyleColumn};
use exact_plan::Plan;
pub use module::{ModuleCalls, ModuleSession, RawModule};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::{collections::HashMap, time::Duration};

#[cfg(windows)]
mod win32;
#[cfg(all(windows, feature = "quads"))]
pub use win32::run_animated;
#[cfg(windows)]
pub use win32::{run, run_program, with_window};

#[cfg(all(windows, feature = "directwrite"))]
mod labels;
#[cfg(all(windows, feature = "directwrite", feature = "quads"))]
pub use labels::hardware::DeviceText;
#[cfg(all(windows, feature = "directwrite"))]
pub use labels::{Measurer as LabelMeasurer, Style as LabelStyle};
#[path = "win32/wheel.rs"]
mod wheel;
use display::paint::Effects;

type Sample<C, H> = dyn FnMut(&Host<C, H>, Duration, &mut HashMap<u32, Effect>) -> Result<Option<Duration>, String>
    + Send
    + std::panic::UnwindSafe;

/// A window samples its animation on the engine thread. The next deadline
/// and displayed commands change together after successful presentation.
pub struct Animation<C: display::Calls = (), H: display::Http = ()> {
    sample: Option<Box<Sample<C, H>>>,
    next: Option<Duration>,
    projected: Option<u64>,
    effects: HashMap<u32, Effect>,
    pending: Vec<Quad>,
}

impl<C: display::Calls, H: display::Http> Animation<C, H> {
    /// Each sample receives the live scene and elapsed window time. Use current
    /// node ids only. Return the next absolute sample time or None to sleep
    /// until the scene changes. Late samples skip directly to the current time.
    pub fn new(
        sample: impl FnMut(
                &Host<C, H>,
                Duration,
                &mut HashMap<u32, Effect>,
            ) -> Result<Option<Duration>, String>
            + Send
            + std::panic::UnwindSafe
            + 'static,
    ) -> Self {
        Self {
            sample: Some(Box::new(sample)),
            next: Some(Duration::ZERO),
            projected: None,
            effects: HashMap::new(),
            pending: Vec::new(),
        }
    }

    /// Use the engine clock and its committed offsets for passive keyed leaves.
    pub fn from_contract(host: &mut Host<C, H>) -> Option<Self> {
        host.project_positions()?;
        Some(Self {
            sample: None,
            next: Some(Duration::ZERO),
            projected: Some(0),
            effects: HashMap::new(),
            pending: Vec::new(),
        })
    }

    pub fn deadline(&self) -> Option<Duration> {
        self.next
    }

    pub fn dispatch(
        &mut self,
        host: &mut Host<C, H>,
        input: Input,
        now: Duration,
        spare: &mut Vec<u32>,
        batch: &mut Vec<Quad>,
        mut show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
    ) -> Result<bool, String> {
        dispatch_frame::<_, _, false, false>(
            host,
            input,
            spare,
            Some(batch),
            Some((self, now)),
            None,
            |frame, q, _, _| show(frame, q),
        )
    }
}

const LINKS: Links = Links {
    data: None,
    fetches: None,
    // Fork slice (images): image rows admit; the picture provider in
    // images.rs decodes data:/symbol: sources for the CPU painter.
    ..exact_core_link::dynamic_images(StyleColumn::Neutral)
};

/// Only checked plans can reach CreateWindowExW. The loose-plan runner has
/// no application functions, network, picture loader or native editor.
pub struct Program {
    app: Arc<ExactApp>,
    module: Option<std::path::PathBuf>,
    next: AtomicU64,
    url: String,
    #[cfg(all(windows, feature = "directwrite"))]
    directwrite: bool,
}

impl Program {
    pub fn decode(bytes: &[u8], url: &str) -> Result<Self, String> {
        let plan = Plan::decode_admitted::<{ LINKS.admitted_tables_mask() }>(bytes)
            .map_err(|e| format!("rebuild with contract build --target windows: {e:?}"))?;
        Self::admit(plan, url)
    }

    /// Compare native paragraph layout with the default bitmap preview.
    #[cfg(all(windows, feature = "directwrite"))]
    pub fn with_directwrite(mut self) -> Self {
        self.directwrite = true;
        self
    }

    pub fn app(&self) -> &ExactApp {
        &self.app
    }

    pub fn admit(plan: Plan, url: &str) -> Result<Self, String> {
        let admission = LINKS.admit_selected::<false>(&plan)?;
        // Fork slice (koko-windows-host): EXACT_WINDOWS_DEGRADE=1 opens plans
        // using preview-unsupported features, warning instead of refusing.
        // Fetches/modules/commands stay inert; images decode via images.rs.
        let degrade = std::env::var_os("EXACT_WINDOWS_DEGRADE").is_some();
        // Fork slice: a configured native module answers app
        // sources and module calls, so those admit without degrade.
        let has_module =
            std::env::var_os("EXACT_WINDOWS_MODULE").is_some_and(|path| !path.is_empty());
        let warn = |what: &str| {
            if degrade {
                eprintln!("exact-windows: degraded, {what} unavailable in preview");
                true
            } else {
                false
            }
        };
        for node in plan.nodes.iter() {
            use NodeType::*;
            match NodeType::from_wire(node.node_type) {
                Some(View | Text | ScrollView | List | Pressable | Control | Image) => (),
                Some(TextInput) if warn("text input") => (),
                Some(TextInput) => return Err("Windows text services are unavailable".into()),
                Some(kind) if warn(&format!("{kind:?} nodes")) => (),
                Some(kind) => return Err(format!("Windows preview cannot display {kind:?}")),
                None => return Err("unknown node type".into()),
            }
        }
        if !plan.fetches.is_empty() && !warn("HTTP carrier") {
            return Err("Windows preview has no HTTP carrier".into());
        }
        if let Some(name) = exact_core_plan::app_source_names(&plan).next() {
            if !has_module && !warn(&format!("application function {name}")) {
                return Err(format!(
                    "Windows preview has no application function for {name}"
                ));
            }
        }
        if !plan.modules.is_empty() && !has_module && !warn("native modules") {
            return Err("Windows preview cannot load native modules".into());
        }
        let mut command = None;
        exact_core_plan::any_command(&plan, |name, _| {
            command.get_or_insert_with(|| name.to_owned());
            true
        });
        if let Some(command) = command {
            if !warn(&format!("host command {command}")) {
                return Err(format!(
                    "Windows preview cannot execute the host command {command}"
                ));
            }
        }
        if plan.bindings.iter().any(|binding| {
            binding.kind == exact_plan::BindingKind::Prop
                && binding.id == exact_core_plan::vocab::PropId::Target as u16
        }) {
            return Err("Windows preview does not support link targets".into());
        }
        if let Err(reason) = admission.require_supported() {
            if !warn(&reason) {
                return Err(reason);
            }
        }
        Ok(Self {
            app: ExactApp::new(plan),
            module: std::env::var_os("EXACT_WINDOWS_MODULE")
                .filter(|path| !path.is_empty())
                .map(std::path::PathBuf::from),
            next: AtomicU64::new(1),
            url: url.into(),
            #[cfg(all(windows, feature = "directwrite"))]
            directwrite: false,
        })
    }
}

/// Client coordinates are physical pixels. Wheel travel is in layout pixels.
#[derive(Clone, Copy)]
pub enum Input {
    Size(u32, u32),
    /// A physical extent and DPI for a window with a persistent viewport.
    Resize((u32, u32), u32),
    Down(i32, i32),
    Up(i32, i32),
    Cancel,
    Wheel(i32, i32, f32),
    Stroke(&'static str, Held, bool),
    Expose,
    Tick,
    Close,
}

/// A window gives messages the identity of the targets visible at receipt.
#[derive(Clone, Default)]
pub struct Targets(Arc<AtomicU64>);

pub struct Message {
    input: Input,
    window: Targets,
    version: u64,
}

impl Targets {
    pub fn capture(&self, input: Input) -> Message {
        Message {
            input,
            window: self.clone(),
            version: self.0.load(Ordering::Acquire),
        }
    }
}

struct Viewport {
    targets: Targets,
    text: TextLayer,
    wheel_since: u64,
    sampled: bool,
    pending: Vec<Quad>,
    revision: u64,
    pixels: (u32, u32),
    shown: (u32, u32),
    #[cfg(all(windows, feature = "directwrite"))]
    labels: Option<labels::Labels>,
}

impl Viewport {
    fn accept(&self, message: &Message) -> Option<Input> {
        if !Arc::ptr_eq(&message.window.0, &self.targets.0) {
            return None;
        }
        let current = self.targets.0.load(Ordering::Acquire);
        Some(match message.input {
            Input::Wheel(..) if message.version >= self.wheel_since => message.input,
            Input::Down(..) | Input::Up(..) | Input::Wheel(..) | Input::Stroke(..)
                if message.version == 0 || message.version != current =>
            {
                Input::Cancel
            }
            input => input,
        })
    }

    fn publish(&mut self, changed: bool, same_port: bool) {
        if changed || self.shown != self.pixels {
            let version = self.targets.0.fetch_add(1, Ordering::Release) + 1;
            if !same_port || self.shown != self.pixels {
                self.wheel_since = version;
            }
        }
        self.shown = self.pixels;
    }
}

#[derive(Default, Clone)]
pub struct TextLayer {
    #[cfg(all(windows, feature = "directwrite"))]
    labels: Option<Arc<[labels::Ink]>>,
}

impl TextLayer {
    pub fn len(&self) -> usize {
        #[cfg(all(windows, feature = "directwrite"))]
        if let Some(labels) = &self.labels {
            return labels.len();
        }
        0
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub struct Display {
    pub host: Host<ModuleCalls, ()>,
    view: Viewport,
    spare: Vec<u32>,
    batch: Vec<Quad>,
}

fn layout((w, h): (u32, u32), dpi: u32) -> Result<(u32, u32), String> {
    if dpi == 0 || w == 0 || h == 0 {
        return Err("cannot lay out a window without a client area and DPI".into());
    }
    let logical = |n: u32| ((n as u64 * 96 + dpi as u64 / 2) / dpi as u64).max(1) as u32;
    Ok((logical(w), logical(h)))
}

impl Display {
    pub fn boot(plan: Plan, pixels: (u32, u32), dpi: u32) -> Result<Self, String> {
        Self::open(&Program::admit(plan, "/")?, pixels, dpi, || {})
    }

    pub fn open(
        program: &Program,
        pixels: (u32, u32),
        dpi: u32,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::start(program, pixels, dpi, Targets::default(), wake)
    }

    fn start(
        program: &Program,
        pixels: (u32, u32),
        dpi: u32,
        targets: Targets,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let size = layout(pixels, dpi)?;
        let id = program.next.fetch_add(1, Ordering::Relaxed);
        #[cfg(all(windows, feature = "directwrite"))]
        let labels = program
            .directwrite
            .then(labels::Labels::new)
            .transpose()
            .map_err(|e| e.to_string())?;
        #[cfg(all(windows, feature = "directwrite"))]
        let platform: Box<dyn exact_scene::text::StyledPlatform> = match &labels {
            Some(labels) => Box::new(labels.measure.clone()),
            None => Box::new(display::font::Measurer),
        };
        #[cfg(not(all(windows, feature = "directwrite")))]
        let platform = Box::new(display::font::Measurer);
        // One wake for the engine and the answer mailbox: an
        // async module answer posts the tick that delivers it.
        // An announce refresh queued by the module wakes it too.
        let wake = Arc::new(wake);
        let module_wake = wake.clone();
        let calls = match &program.module {
            Some(path) => ModuleCalls::load(
                path,
                &program.app.plan().encode(),
                Some(Arc::new(move || module_wake())),
            )?,
            None => ModuleCalls::none(),
        };
        let engine_wake = wake.clone();
        let mut host = Host::boot_window_measured(
            &program.app,
            (id, &program.url),
            (calls, ()),
            size,
            LINKS,
            move || engine_wake(),
            platform,
        )?;
        host.wake_with(Box::new(move || wake()));
        // Fork slice (images): decode data:/symbol: image sources
        // for the shared CPU painter, cached per source.
        let mut pictures = images::Images::default();
        host.pictures_with(Box::new(move |source| pictures.picture(source)));
        Ok(Self {
            host,
            view: Viewport {
                targets,
                text: TextLayer::default(),
                wheel_since: 1,
                sampled: false,
                pending: Vec::new(),
                revision: 0,
                pixels,
                shown: pixels,
                #[cfg(all(windows, feature = "directwrite"))]
                labels,
            },
            spare: Vec::new(),
            batch: Vec::new(),
        })
    }

    pub fn targets(&self) -> Targets {
        self.view.targets.clone()
    }

    pub fn deliver(
        &mut self,
        message: Message,
        show: impl FnMut(Frame, (u32, u32)) -> Result<Frame, String>,
    ) -> Result<bool, String> {
        let Some(input) = self.view.accept(&message) else {
            return Ok(true);
        };
        self.dispatch(input, show)
    }

    pub fn dispatch(
        &mut self,
        input: Input,
        mut show: impl FnMut(Frame, (u32, u32)) -> Result<Frame, String>,
    ) -> Result<bool, String> {
        dispatch_frame::<_, _, false, false>(
            &mut self.host,
            input,
            &mut self.spare,
            None,
            None,
            Some(&mut self.view),
            |frame, batch, pixels, _| show(frame, pixels).map(|frame| (frame, batch)),
        )
    }

    #[cfg(windows)]
    pub fn composed_text(
        &mut self,
        message: Message,
        animation: Option<(&mut Animation<ModuleCalls, ()>, Duration)>,
        show: impl FnMut(Frame, Vec<Quad>, (u32, u32), TextLayer) -> Result<(Frame, Vec<Quad>), String>,
    ) -> Result<bool, String> {
        let Some(input) = self.view.accept(&message) else {
            return Ok(true);
        };
        dispatch_frame::<_, _, true, true>(
            &mut self.host,
            input,
            &mut self.spare,
            Some(&mut self.batch),
            animation,
            Some(&mut self.view),
            show,
        )
    }

    /// Retain the hardware commands and the hit map for the same displayed frame.
    pub fn composed(
        &mut self,
        message: Message,
        animation: Option<(&mut Animation<ModuleCalls, ()>, Duration)>,
        mut show: impl FnMut(Frame, Vec<Quad>, (u32, u32)) -> Result<(Frame, Vec<Quad>), String>,
    ) -> Result<bool, String> {
        let Some(input) = self.view.accept(&message) else {
            return Ok(true);
        };
        dispatch_frame::<_, _, true, false>(
            &mut self.host,
            input,
            &mut self.spare,
            Some(&mut self.batch),
            animation,
            Some(&mut self.view),
            |frame, batch, pixels, _| show(frame, batch, pixels),
        )
    }
}

pub fn dispatch<C: display::Calls, H: display::Http>(
    host: &mut Host<C, H>,
    input: Input,
    show: impl FnMut(Frame) -> Result<Frame, String>,
) -> Result<bool, String> {
    dispatch_reusing(host, input, &mut Vec::new(), show)
}

/// Reuse at most one retired allocation per engine, up to eight MiB.
pub fn dispatch_reusing<C: display::Calls, H: display::Http>(
    host: &mut Host<C, H>,
    input: Input,
    spare: &mut Vec<u32>,
    mut show: impl FnMut(Frame) -> Result<Frame, String>,
) -> Result<bool, String> {
    dispatch_layers(host, input, spare, None, |frame, quads| {
        show(frame).map(|frame| (frame, quads))
    })
}

/// Retain the commands belonging to the displayed frame across expose events.
pub fn dispatch_layers<C: display::Calls, H: display::Http>(
    host: &mut Host<C, H>,
    input: Input,
    spare: &mut Vec<u32>,
    batch: Option<&mut Vec<Quad>>,
    mut show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
) -> Result<bool, String> {
    dispatch_frame::<_, _, false, false>(host, input, spare, batch, None, None, |frame, q, _, _| {
        show(frame, q)
    })
}

/// A hardware presenter clears its target before drawing a nonempty batch.
/// Only frames with no commands carry a pixel buffer.
pub fn dispatch_composed<C: display::Calls, H: display::Http>(
    host: &mut Host<C, H>,
    input: Input,
    spare: &mut Vec<u32>,
    batch: &mut Vec<Quad>,
    animation: Option<(&mut Animation<C, H>, Duration)>,
    mut show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
) -> Result<bool, String> {
    dispatch_frame::<_, _, true, false>(
        host,
        input,
        spare,
        Some(batch),
        animation,
        None,
        |frame, q, _, _| show(frame, q),
    )
}

fn position<C: display::Calls, H: display::Http>(
    host: &Host<C, H>,
    view: Option<&Viewport>,
    x: i32,
    y: i32,
) -> (f32, f32) {
    let Some(view) = view else {
        return (x as f32, y as f32);
    };
    #[cfg(all(windows, feature = "directwrite"))]
    if let Some(labels) = &view.labels {
        return labels.shown.logical(x, y);
    }
    // Invert the displayed stretch, including rounding at fractional DPI.
    let (width, height) = host
        .presented()
        .map_or(host.size(), |p| (p.frame.width, p.frame.height));
    (
        x as f32 * width as f32 / view.shown.0 as f32,
        y as f32 * height as f32 / view.shown.1 as f32,
    )
}

fn dispatch_frame<
    C: display::Calls,
    H: display::Http,
    const HARDWARE: bool,
    const COLLECT: bool,
>(
    host: &mut Host<C, H>,
    input: Input,
    spare: &mut Vec<u32>,
    mut batch: Option<&mut Vec<Quad>>,
    mut animation: Option<(&mut Animation<C, H>, Duration)>,
    mut view: Option<&mut Viewport>,
    mut show: impl FnMut(Frame, Vec<Quad>, (u32, u32), TextLayer) -> Result<(Frame, Vec<Quad>), String>,
) -> Result<bool, String> {
    let revision = animation
        .as_ref()
        .and_then(|(a, _)| a.projected)
        .and_then(|_| host.presentation_offsets().map(|p| p.0));
    if let Some((a, _)) = animation.as_mut() {
        if a.projected != revision {
            a.next = Some(Duration::ZERO);
        }
    }
    let expose = matches!(input, Input::Expose);
    match input {
        Input::Size(w, h) | Input::Resize((w, h), _) if w == 0 || h == 0 => (),
        Input::Size(w, h) | Input::Resize((w, h), _) => {
            let pixels = (w, h);
            let size = if let Input::Resize(_, dpi) = input {
                layout(pixels, dpi)?
            } else {
                pixels
            };
            if view.is_none() && size != pixels {
                return Err("scaled input needs a window viewport".into());
            }
            if size != host.size() {
                host.resize(size)?;
            }
            if let Some(v) = view.as_mut() {
                v.pixels = pixels;
            }
        }
        Input::Down(px, py) => {
            let (x, y) = position(host, view.as_deref(), px, py);
            host.pointer_down(x, y)?;
        }
        Input::Up(px, py) => {
            let (x, y) = position(host, view.as_deref(), px, py);
            host.pointer_up(x, y)?;
        }
        Input::Cancel => host.pointer_leave(),
        Input::Wheel(px, py, dy) => {
            let (x, y) = position(host, view.as_deref(), px, py);
            host.wheel(x, y, dy)?;
        }
        Input::Stroke(key, held, repeat) => {
            if host.stroke(key, held, repeat)? != display::After::Stay {
                return Ok(false);
            }
        }
        Input::Close => return Ok(false),
        // A tick is the mailbox wake: settle delivers async
        // answers (the module worker) into the session.
        Input::Tick => host.settle()?,
        Input::Expose => (),
    }
    let mut due = animation
        .as_ref()
        .is_some_and(|(a, now)| a.next.is_some_and(|t| t <= *now));
    let dest = view.as_ref().map_or(host.size(), |v| v.pixels);
    let resized = view.as_ref().is_some_and(|v| v.shown != dest);
    #[cfg(all(windows, feature = "directwrite"))]
    let native = view.as_ref().is_some_and(|v| v.labels.is_some());
    #[cfg(not(all(windows, feature = "directwrite")))]
    let native = false;
    due |= native && resized;
    due |= !COLLECT && view.as_ref().is_some_and(|v| !v.text.is_empty());
    if (expose || resized) && !host.stale() && !due {
        if let Some(previous) = host.presented() {
            show(
                previous.frame.clone(),
                batch.as_deref().cloned().unwrap_or_default(),
                dest,
                view.as_ref().map(|v| v.text.clone()).unwrap_or_default(),
            )?;
            if let Some(v) = view.as_mut() {
                v.publish(false, false);
            }
        }
    }
    // Acknowledging a frame can release a queued revision. Show that one
    // before sleeping for the next input, too.
    while host.stale() || due {
        due = false;
        const LIMIT: usize = 2 * 1024 * 1024;
        let (width, height) = if native { dest } else { host.size() };
        let count = width as usize * height as usize;
        let limit = LIMIT.min(count.saturating_mul(2));
        let mut pixels = std::mem::take(spare);
        if pixels.capacity() > limit {
            pixels = Vec::new();
        } else if pixels.capacity() != 0 && pixels.capacity() < count && count <= LIMIT {
            pixels = Vec::with_capacity(count.next_power_of_two());
        }
        // Keep the displayed commands available until the presenter accepts
        // their replacement, even when a resize switches to a CPU upload.
        let mut commands = if let Some((a, _)) = animation.as_mut() {
            std::mem::take(&mut a.pending)
        } else if let Some(v) = view.as_mut() {
            std::mem::take(&mut v.pending)
        } else {
            Vec::new()
        };
        let mut next = None;
        let effects = if let Some((a, now)) = animation.as_mut() {
            a.effects.clear();
            let effects = if let Some(sample) = &mut a.sample {
                next = sample(host, *now, &mut a.effects)?;
                if next.is_some_and(|t| t <= *now) {
                    return Err("request an animation deadline after the sample time".into());
                }
                Effects::Indexed(&a.effects)
            } else {
                let rows = host
                    .presentation_offsets()
                    .map(|(_, rows)| rows)
                    .unwrap_or_default();
                Effects::rows(rows, &mut a.effects)
            };
            Some(effects)
        } else {
            None
        };
        let (mut painted, text) = match (effects, view.as_deref_mut()) {
            #[cfg(all(windows, feature = "directwrite"))]
            (
                effects,
                Some(Viewport {
                    labels: Some(labels),
                    ..
                }),
            ) => {
                commands.clear();
                labels.grid = display::frame::Grid::new(host.size(), dest);
                let painted = host.stage_native_layers::<HARDWARE>(
                    pixels,
                    labels,
                    COLLECT.then_some(&mut commands),
                    |id| effects.as_ref().map_or_else(Effect::default, |e| e.get(id)),
                );
                let pending = std::mem::take(&mut labels.pending);
                labels.measure.check()?;
                (
                    painted,
                    TextLayer {
                        labels: (!pending.is_empty()).then(|| pending.into()),
                    },
                )
            }
            (Some(effects), _) => (
                host.stage_layers::<HARDWARE>(pixels, &mut commands, |id| effects.get(id)),
                TextLayer::default(),
            ),
            (None, _) if batch.is_some() => (
                host.stage_static_layers::<HARDWARE>(pixels, &mut commands),
                TextLayer::default(),
            ),
            (None, _) => (host.stage_in(pixels, |_, _, _| false), TextLayer::default()),
        };
        if !painted.has_only_readonly_rows()
            && painted.controls.iter().any(|control| {
                host.snapshot()
                    .item(control.node)
                    .is_some_and(|item| item.node.flags & exact_scene::flag::EDITABLE != 0)
            })
        {
            return Err(
                "this Windows trial has no text services yet; use a page without fields".into(),
            );
        }
        let (frame, quads) = show(painted.frame, commands, dest, text.clone())?;
        if let Some(v) = view.as_mut() {
            let revision = host.snapshot().header.revision;
            // Focus ink alone must not cancel a button-up already in the queue.
            let changed = v.revision != revision
                || host.presented().is_none_or(|old| {
                    old.controls != painted.controls || old.scrollers != painted.scrollers
                });
            // Rows can move under the cursor while the list itself stays put.
            let same_port = std::mem::take(&mut v.sampled)
                && host.presented().is_some_and(|old| {
                    let ([a], [b]) = (&old.scrollers[..], &painted.scrollers[..]) else {
                        return false;
                    };
                    a.node == b.node
                        && a.port == b.port
                        && a.content == b.content
                        && a.offset != b.offset
                });
            #[cfg(all(windows, feature = "directwrite"))]
            if let Some(labels) = &mut v.labels {
                labels.shown = labels.grid;
            }
            v.text = text;
            v.publish(changed, same_port);
            v.revision = revision;
        }
        if let Some(current) = batch.as_deref_mut() {
            let previous = std::mem::replace(current, quads);
            if let Some((a, _)) = animation.as_mut() {
                a.pending = previous;
                a.next = next;
            } else if let Some(v) = view.as_mut() {
                v.pending = previous;
            }
        }
        painted.frame = frame;
        let retired = host.present_recycling(painted)?;
        if retired.capacity() <= limit {
            *spare = retired;
        }
    }
    if let Some((a, _)) = animation {
        a.projected = revision;
    }
    Ok(true)
}
