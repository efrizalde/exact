//! Windows presentation trial (LLP 1197 D1 and D4). One engine per window.
use display::host::ExactApp;
pub use display::paint::{Effect, Quad};
pub use display::{Frame, Held, Host};
mod bundle;
mod carrier;
mod images;
mod links;
mod module;
pub use bundle::{load as load_bundle, Bundle};
pub use carrier::FetchHttp;
use exact_core_plan::{vocab::NodeType, Links, StyleColumn};
use exact_plan::Plan;
pub use module::{ModuleCalls, ModuleSession, RawModule};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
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

// Fork slices (images, fields, commands): image rows admit and
// the picture provider in images.rs decodes data:/symbol:
// sources and rasterizes inline svg subtrees; data links stay
// linked now that the module carrier answers app sources, so
// routed plans with resources admit. The host writes the
// clipboard, so copyText admits as a writer. Declared fetches
// run on carrier::FetchHttp.
const LINKS: Links = exact_core_link::dynamic_images(StyleColumn::Neutral)
    .with_clipboard_writer(true)
    .with_windows_host();

/// The logic dll to load: `EXACT_WINDOWS_MODULE` when set, else
/// `koko_logic.dll` beside the executable, so a folder holding
/// exe + plan + dll runs with no environment setup. A bundled
/// single-file exe sets the variable from its extraction dir.
pub fn configured_module() -> Option<std::path::PathBuf> {
    if let Some(path) = std::env::var_os("EXACT_WINDOWS_MODULE").filter(|p| !p.is_empty()) {
        return Some(std::path::PathBuf::from(path));
    }
    let beside = std::env::current_exe()
        .ok()?
        .parent()?
        .join("koko_logic.dll");
    beside.is_file().then_some(beside)
}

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
        // Fork slice (koko-windows-host): a configured native
        // module answers app sources and module calls, so those
        // admit; without one they refuse plainly.
        let has_module = configured_module().is_some();
        Self::admit_with(plan, url, has_module)
    }

    fn admit_with(plan: Plan, url: &str, has_module: bool) -> Result<Self, String> {
        // The display host boots with its data path (Host DATA=true)
        // and the module carrier answers it; admit as the Windows
        // presenter, whose clipboard, editor commands, and file
        // picker this host executes.
        let admission =
            LINKS.admit_on(exact_core_plan::AdmissionHost::Windows, &plan, |_, _| {})?;
        for node in plan.nodes.iter() {
            use NodeType::*;
            match NodeType::from_wire(node.node_type) {
                // Fork slice (fields): text inputs admit; the shared
                // display host types into the focused field, paints
                // its value and caret, and posts Event::Text, which
                // runs the plan's input handler (module mutation).
                // Fork slice (svg): inline drawings rasterize from
                // the plan catalogue in images.rs and blit in the
                // shared painter.
                Some(
                    View | Text | ScrollView | List | Pressable | Control | Image | TextInput | Svg
                    | SvgPath | SvgCircle,
                ) => (),
                // Other svg parts (rect/line/…) lower into the same
                // catalogue; admit the family the lowering knows.
                Some(kind) if format!("{kind:?}").starts_with("Svg") => (),
                Some(kind) => return Err(format!("Windows preview cannot display {kind:?}")),
                None => return Err("unknown node type".into()),
            }
        }
        // Declared fetches admit: FetchHttp executes them.
        if let Some(name) = exact_core_plan::app_source_names(&plan).next() {
            if !has_module {
                return Err(format!(
                    "Windows preview has no application function for {name}"
                ));
            }
        }
        if !plan.modules.is_empty() && !has_module {
            return Err("Windows preview cannot load native modules".into());
        }
        // Host commands this host executes: the display host's own
        // (focus/blur/scroll/reveal/close), the editor commands
        // (selectText/setSelectionRange/setRangeText), copyText via
        // the clipboard writer, and the open-file picker.
        let mut command = None;
        exact_core_plan::any_command(&plan, |name, _| {
            let known = matches!(
                name,
                "focus"
                    | "blur"
                    | "close"
                    | "preventDefault"
                    | "scrollIntoView"
                    | "scrollBy"
                    | "openURL"
                    | "setScheme"
                    | "copyText"
                    | "showOpenFilePicker"
            ) || exact_core_plan::text_method(name).is_some();
            if !known {
                command.get_or_insert_with(|| name.to_owned());
            }
            true
        });
        if let Some(command) = command {
            return Err(format!(
                "Windows preview cannot execute the host command {command}"
            ));
        }
        if plan.bindings.iter().any(|binding| {
            binding.kind == exact_plan::BindingKind::Prop
                && binding.id == exact_core_plan::vocab::PropId::Target as u16
        }) {
            return Err("Windows preview does not support link targets".into());
        }
        admission.require_supported()?;
        Ok(Self {
            app: ExactApp::new(plan),
            module: configured_module(),
            next: AtomicU64::new(1),
            url: url.into(),
            #[cfg(all(windows, feature = "directwrite"))]
            directwrite: false,
        })
    }
}

/// Client coordinates are physical pixels. Wheel travel is in layout pixels.
#[derive(Clone)]
pub enum Input {
    Size(u32, u32),
    /// A physical extent and DPI for a window with a persistent viewport.
    Resize((u32, u32), u32),
    Down(i32, i32),
    /// Pointer moved with button held (pan travel).
    Move(i32, i32),
    Up(i32, i32),
    Cancel,
    Wheel(i32, i32, f32),
    Stroke(&'static str, Held, bool),
    /// One typed character (WM_CHAR): joins the focused field
    /// at its caret, replacing any selection.
    Char(char),
    /// Clipboard text (Ctrl+V): inserted at the focused field's
    /// caret, replacing any selection.
    Paste(String),
    /// The IME composition string (WM_IME_COMPOSITION): painted
    /// over the focused field's selection until it commits or
    /// cancels; empty ends it without inserting.
    Compose(String),
    /// Text the IME committed (GCS_RESULTSTR): inserted at the
    /// focused field's caret like typed text.
    Commit(String),
    /// Ctrl+C: the focused field's selection to the clipboard.
    Copy,
    /// Ctrl+X: copy, then delete the selection.
    Cut,
    /// A file drag over the window at client coordinates, with
    /// the dragged paths (OLE DragEnter/DragOver).
    DragOver(i32, i32, Vec<String>),
    /// A file drag left the window or was cancelled (OLE
    /// DragLeave), with the dragged paths.
    DragLeave(Vec<String>),
    /// Files dropped on the window at client coordinates.
    DropFiles(i32, i32, Vec<String>),
    Expose,
    Tick,
    Close,
}

/// A window gives messages the identity of the targets visible at receipt.
#[derive(Clone, Default)]
pub struct Targets {
    version: Arc<AtomicU64>,
    /// The focused field's caret in client pixels, packed
    /// x<<32|y, where the IME candidate window belongs.
    caret: Arc<AtomicU64>,
    /// The displayed frame's Markdown link rects in client
    /// pixels, so the window thread can show the hand cursor
    /// over one without asking the engine.
    link_rects: Arc<Mutex<Vec<(i32, i32, i32, i32)>>>,
}

impl Targets {
    pub fn set_caret(&self, x: i32, y: i32) {
        self.caret.store(
            ((x as u32 as u64) << 32) | y as u32 as u64,
            Ordering::Release,
        );
    }

    pub fn caret(&self) -> (i32, i32) {
        let packed = self.caret.load(Ordering::Acquire);
        ((packed >> 32) as u32 as i32, packed as u32 as i32)
    }

    #[cfg_attr(not(all(windows, feature = "directwrite")), allow(dead_code))]
    fn set_link_rects(&self, rects: Vec<(i32, i32, i32, i32)>) {
        *self.link_rects.lock().unwrap() = rects;
    }

    /// Whether a client point stands over a Markdown link of
    /// the displayed frame.
    pub fn over_link(&self, x: i32, y: i32) -> bool {
        self.link_rects
            .lock()
            .unwrap()
            .iter()
            .any(|&(rx, ry, rw, rh)| x >= rx && x < rx + rw && y >= ry && y < ry + rh)
    }
}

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
            version: self.version.load(Ordering::Acquire),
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
    /// The Markdown link the pointer went down on, where it did:
    /// releasing over the same link opens it, releasing elsewhere
    /// is a drag, not a click.
    pressed_link: Option<Box<str>>,
    /// Where an opened link goes; `None` is the shell. Tests
    /// record instead of opening a browser.
    link_opener: Option<Box<dyn FnMut(&str) -> bool + Send>>,
    #[cfg(all(windows, feature = "directwrite"))]
    labels: Option<labels::Labels>,
}

impl Viewport {
    fn accept(&self, message: &Message) -> Option<Input> {
        if !Arc::ptr_eq(&message.window.version, &self.targets.version) {
            return None;
        }
        let current = self.targets.version.load(Ordering::Acquire);
        Some(match &message.input {
            Input::Wheel(..) if message.version >= self.wheel_since => message.input.clone(),
            Input::Down(..) | Input::Up(..) | Input::Wheel(..) | Input::Stroke(..)
                if message.version == 0 || message.version != current =>
            {
                Input::Cancel
            }
            input => input.clone(),
        })
    }

    fn publish(&mut self, changed: bool, same_port: bool) {
        if changed || self.shown != self.pixels {
            let version = self.targets.version.fetch_add(1, Ordering::Release) + 1;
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
    pub host: Host<ModuleCalls, FetchHttp>,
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
        Self::start(program, pixels, dpi, Targets::default(), wake, None)
    }

    fn start(
        program: &Program,
        pixels: (u32, u32),
        dpi: u32,
        targets: Targets,
        wake: impl Fn() + Send + Sync + 'static,
        injected: Option<ModuleCalls>,
    ) -> Result<Self, String> {
        let size = layout(pixels, dpi)?;
        let id = program.next.fetch_add(1, Ordering::Relaxed);
        #[cfg(all(windows, feature = "directwrite"))]
        let labels = program
            .directwrite
            .then(|| labels::Labels::new(program.app.plan()))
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
        let calls = match (injected, &program.module) {
            (Some(calls), _) => calls,
            (None, Some(path)) => ModuleCalls::load(
                path,
                &program.app.plan().encode(),
                Some(Arc::new(move || module_wake())),
            )?,
            (None, None) => ModuleCalls::none(),
        };
        let engine_wake = wake.clone();
        let mut host = Host::boot_window_measured(
            &program.app,
            (id, &program.url),
            (calls, FetchHttp::default()),
            size,
            LINKS,
            move || engine_wake(),
            platform,
        )?;
        // Field carets measure in the authored face the labels
        // paint, so clicks and the IME window follow the glyphs.
        #[cfg(all(windows, feature = "directwrite"))]
        if let Some(labels) = &labels {
            let measure = labels.measure.clone();
            host.field_advance_with(Box::new(move |text, at, style| {
                measure.caret_pos(text, at, style)
            }));
        }
        let image_wake = wake.clone();
        host.wake_with(Box::new(move || wake()));
        // Fork slice (images): decode data:/symbol: image sources
        // for the shared CPU painter, cached per source; http(s)
        // sources fetch off-thread and wake the loop on landing.
        let mut pictures = images::Images::with_wake(Arc::new(move || image_wake()));
        host.pictures_with(Box::new(move |source| pictures.picture(source)));
        // Fork slice (svg): inline drawings, rasterized per
        // mounted root with its resolved paint rows, so bound and
        // theme paint follow the node's colour and repaint on a
        // change instead of drawing in neutral ink.
        let mut vectors = images::inline_vectors(program.app.plan());
        host.vectors_with(Box::new(move |site, dark, rows| {
            vectors.picture(site, dark, rows)
        }));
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
                pressed_link: None,
                link_opener: None,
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
        animation: Option<(&mut Animation<ModuleCalls, FetchHttp>, Duration)>,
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
        animation: Option<(&mut Animation<ModuleCalls, FetchHttp>, Duration)>,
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

/// The focused field, where it is editable: the one typing,
/// paste, composition, and copy act on.
fn editable_field<C: display::Calls, H: display::Http>(host: &Host<C, H>) -> Option<u32> {
    host.focus().filter(|&node| {
        host.snapshot()
            .item(node)
            .is_some_and(|item| item.node.flags & exact_scene::flag::EDITABLE != 0)
    })
}

/// Ctrl+C, and Ctrl+X with `cut`: the selection to the
/// clipboard through the same writer `copyText` uses.
fn copy_selection<C: display::Calls, H: display::Http>(
    host: &mut Host<C, H>,
    cut: bool,
) -> Result<(), String> {
    if let Some(field) = editable_field(host) {
        let selected = host.selected_text(field);
        if !selected.is_empty() {
            host.write_clipboard(&selected);
            if cut {
                host.compose(field, "");
                host.insert_text(field, "")?;
                host.notify_selection(field)?;
            }
        }
    }
    Ok(())
}

/// The Markdown link target at a client point of the displayed
/// frame, where the DirectWrite painter recorded one. The bitmap
/// painter records none, so its links stay paint.
fn link_at(view: &Viewport, x: i32, y: i32) -> Option<Box<str>> {
    #[cfg(all(windows, feature = "directwrite"))]
    if let Some(labels) = &view.labels {
        return labels.link_at(x, y);
    }
    let _ = (view, x, y);
    None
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
        Input::Down(px, py) | Input::Move(px, py) => {
            // A click places the caret and a drag extends the
            // selection; both report through selectionchange.
            let down = matches!(input, Input::Down(..));
            if down {
                if let Some(view) = view.as_deref_mut() {
                    view.pressed_link = link_at(view, px, py);
                }
            }
            let before = editable_field(host).map(|field| (field, host.selection(field)));
            let (x, y) = position(host, view.as_deref(), px, py);
            if down {
                host.pointer_down(x, y)?;
            } else {
                host.pointer_move(x, y)?;
            }
            if let Some(field) = editable_field(host) {
                if before != Some((field, host.selection(field))) {
                    host.notify_selection(field)?;
                }
            }
        }
        Input::Up(px, py) => {
            // A click on a Markdown link opens it and presses
            // nothing under it; the press is retired, not
            // activated. Any other release is the host's.
            let opened = view.as_deref_mut().and_then(|view| {
                let pressed = view.pressed_link.take()?;
                (link_at(view, px, py).as_deref() == Some(&*pressed)).then_some((view, pressed))
            });
            match opened {
                Some((view, href)) => {
                    host.pointer_leave();
                    match view.link_opener.as_mut() {
                        Some(opener) => {
                            opener(&href);
                        }
                        None => {
                            links::open(&href);
                        }
                    }
                }
                None => {
                    let (x, y) = position(host, view.as_deref(), px, py);
                    host.pointer_up(x, y)?;
                }
            }
        }
        Input::Cancel => {
            if let Some(view) = view.as_deref_mut() {
                view.pressed_link = None;
            }
            host.pointer_leave()
        }
        Input::Wheel(px, py, dy) => {
            let (x, y) = position(host, view.as_deref(), px, py);
            host.wheel(x, y, dy)?;
        }
        Input::Stroke(key, held, repeat) => {
            // Caret movement and selection edits report through
            // selectionchange, as typing and paste already do.
            let before = editable_field(host).map(|field| (field, host.selection(field)));
            if host.stroke(key, held, repeat)? != display::After::Stay {
                return Ok(false);
            }
            if let Some((field, was)) = before {
                if host.focus() == Some(field) && host.selection(field) != was {
                    host.notify_selection(field)?;
                }
            }
        }
        Input::Char(character) => {
            if let Some(field) = editable_field(host) {
                host.compose(field, "");
            }
            let mut name = [0u8; 4];
            if host.stroke(character.encode_utf8(&mut name), Held::default(), false)?
                != display::After::Stay
            {
                return Ok(false);
            }
            if let Some(field) = host.focus() {
                host.notify_selection(field)?;
            }
        }
        Input::Paste(text) => {
            // Insert at the caret, replacing any selection; the
            // paste handler hears it first.
            if let Some(field) = editable_field(host) {
                host.compose(field, "");
                host.paste_text(field, &text, &[])?;
                host.notify_selection(field)?;
            }
        }
        Input::Compose(text) => {
            if let Some(field) = editable_field(host) {
                host.compose(field, &text);
            }
        }
        Input::Commit(text) => {
            if let Some(field) = editable_field(host) {
                host.compose(field, "");
                if !text.is_empty() {
                    host.insert_text(field, &text)?;
                    host.notify_selection(field)?;
                }
            }
        }
        Input::Copy => copy_selection(host, false)?,
        Input::Cut => copy_selection(host, true)?,
        Input::DragOver(px, py, files) => {
            let (x, y) = position(host, view.as_deref(), px, py);
            host.drag_files_over(x, y, &files)?;
        }
        Input::DragLeave(files) => host.drag_files_leave(&files)?,
        Input::DropFiles(px, py, files) => {
            let (x, y) = position(host, view.as_deref(), px, py);
            host.drop_files(x, y, &files)?;
        }
        Input::Close => return Ok(false),
        // A tick is the mailbox wake: settle delivers async
        // answers (the module worker) into the session.
        Input::Tick => host.settle()?,
        Input::Expose => (),
    }
    host.retain_composition();
    // Tell the window thread where the focused field's caret
    // stands, in client pixels, for the IME candidate window.
    if let (Some(view), Some(field)) = (view.as_deref(), editable_field(host)) {
        if let Some(rect) = host.presented().and_then(|painted| {
            painted
                .controls
                .iter()
                .rev()
                .find(|control| control.node == field)
                .map(|control| control.rect)
        }) {
            let (width, height) = host
                .presented()
                .map_or(host.size(), |p| (p.frame.width, p.frame.height));
            let scale = |at: i32, shown: u32, frame: u32| {
                (at as f32 * shown as f32 / frame.max(1) as f32) as i32
            };
            let text = host.field_text(field).to_owned();
            let selection = host.selection(field);
            // The caret stands after a standing composition, in the
            // text as painted; else at the selection's moving end.
            let (shown, at) = match host.composition(field) {
                Some(composing) => {
                    let start = selection.map_or(text.chars().count(), |[start, _]| start as usize);
                    let end = selection.map_or(start, |[_, end]| end as usize);
                    let mut shown: String = text.chars().take(start).collect();
                    shown.push_str(composing);
                    shown.extend(text.chars().skip(end));
                    (shown, start + composing.chars().count())
                }
                None => {
                    let at = selection.map_or(text.chars().count(), |[_, end]| end as usize);
                    (text, at)
                }
            };
            // The authored face where a native painter stands, else
            // the bitmap strike the field paints in. The caret
            // stands where the painter put it: scrolled left to
            // show it, its line box centred in the field.
            let count = shown.chars().count();
            let place = |at: usize| {
                host.field_caret_advance(field, &shown, at)
                    .unwrap_or_else(|| {
                        let head: String = shown.chars().take(at).collect();
                        (
                            display::font::width(&head) as f32,
                            0.,
                            display::font::LINE as f32,
                        )
                    })
            };
            let (caret_x, caret_y, caret_h) = place(at);
            let (_, last_y, last_h) = place(count);
            let top = ((rect.h as f32 - (last_y + last_h)) / 2.)
                .max(0.)
                .min(rect.h as f32 - 1. - (caret_y + caret_h));
            let scroll = (caret_x + 2. - (rect.w - 8).max(0) as f32).max(0.);
            view.targets.set_caret(
                scale(
                    rect.x + 4 + (caret_x - scroll).round() as i32,
                    view.shown.0,
                    width,
                ),
                scale(
                    rect.y + (top + caret_y + caret_h).round() as i32,
                    view.shown.1,
                    height,
                ),
            );
        }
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
                labels.begin_frame();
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
                v.targets.set_link_rects(
                    labels
                        .link_hits
                        .iter()
                        .map(|(rect, _)| (rect.x, rect.y, rect.w, rect.h))
                        .collect(),
                );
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

#[cfg(test)]
mod ime_tests;
#[cfg(test)]
mod list_decoration_tests;

#[cfg(test)]
mod fields_tests {
    use super::*;
    use exact_data_seam::{Answer as SeamAnswer, DataError, DataSource, Store, Value};
    use std::sync::Mutex;

    /// Koko's composer shape in miniature: a textarea whose input
    /// handler sends the draft to the module, which owns the text
    /// the echo resource renders.
    #[derive(Default)]
    struct ComposerData {
        draft: Arc<Mutex<String>>,
        edits: Arc<Mutex<Vec<String>>>,
    }

    impl DataSource for ComposerData {
        fn app_id(&self) -> &str {
            "test.composer"
        }
        fn query(&mut self, source: &str, _args: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(
            &mut self,
            _store: &mut Store,
            source: &str,
            args: &[Value],
        ) -> Result<SeamAnswer, DataError> {
            match source {
                "composerState" => Ok(SeamAnswer::Now(Value::record(vec![Value::str(
                    &self.draft.lock().unwrap(),
                )]))),
                "composerEdit" => {
                    let text = args
                        .first()
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .to_string();
                    self.edits.lock().unwrap().push(text.clone());
                    *self.draft.lock().unwrap() = text;
                    Ok(SeamAnswer::Now(Value::record(vec![Value::Bool(true)])))
                }
                _ => Err(DataError::UnknownSource(source.into())),
            }
        }
    }

    struct Fixture(exact_logic_abi::Session<ComposerData>);

    impl crate::module::RawModule for Fixture {
        fn dispatch(&mut self, input: &[u8]) -> Result<Vec<u8>, String> {
            self.0.dispatch(input)?;
            Ok(self.0.output().to_vec())
        }
    }

    fn plan() -> Plan {
        contract::compile(
            "type Reply = { ok: bool }\n\
             type Composer = { text: string }\n\
             component App\n\
             \x20 state draft = \"\"\n\
             \x20 resource composer = composerState() as shape Composer\n\
             \x20 mutation composerEdited as shape Reply refreshes composer\n\
             \x20 action editDraft(v: string, e: InputEvent)\n\
             \x20   draft = v\n\
             \x20   send composerEdited = composerEdit(v, e.selectionStart)\n\
             \x20 view\n\
             \x20   column\n\
             \x20     textarea value=draft input=editDraft testId=\"composer\" \
             aria-label=\"Message\" height=60\n\
             \x20     text composer.text testId=\"echo\"\n",
        )
        .unwrap()
    }

    #[test]
    fn typed_text_reaches_the_module_and_renders() {
        let plan = plan();
        // Inputs admit; the module answers sources.
        let program =
            Program::admit_with(plan.clone(), "/", true).expect("routed plan with fields admits");
        let edits = Arc::new(Mutex::new(Vec::new()));
        let data = ComposerData {
            edits: edits.clone(),
            ..Default::default()
        };
        let session =
            ModuleSession::open(Fixture(exact_logic_abi::Session::new(data)), &plan.encode())
                .unwrap();
        let calls = ModuleCalls::start(session, None).unwrap();
        let mut display = Display::start(
            &program,
            (640, 480),
            96,
            Targets::default(),
            || {},
            Some(calls),
        )
        .unwrap();
        let mut show = |frame: Frame, _pixels: (u32, u32)| Ok(frame);
        display.dispatch(Input::Expose, &mut show).unwrap();
        // Click the field to focus it, as a person does.
        let field = display.host.find("composer").expect("composer field");
        let rect = display
            .host
            .presented()
            .and_then(|painted| {
                painted
                    .controls
                    .iter()
                    .find(|control| control.node == field)
                    .map(|control| control.rect)
            })
            .expect("field is painted as a control");
        display
            .dispatch(Input::Down(rect.x + 4, rect.y + 4), &mut show)
            .unwrap();
        display
            .dispatch(Input::Up(rect.x + 4, rect.y + 4), &mut show)
            .unwrap();
        assert_eq!(display.host.focus(), Some(field), "click focuses field");
        for input in [
            Input::Char('h'),
            Input::Char('i'),
            Input::Paste("!".into()),
            Input::Stroke("Backspace", Held::default(), false),
            Input::Char('?'),
        ] {
            display.dispatch(input, &mut show).unwrap();
        }
        // Module answers arrive on its worker; tick until the echo
        // resource re-renders with the final draft.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while display.host.text("echo").as_deref() != Some("hi?") {
            assert!(std::time::Instant::now() < deadline, "echo never rendered");
            display.dispatch(Input::Tick, &mut show).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(display.host.field_text(field), "hi?");
        assert_eq!(
            edits.lock().unwrap().last().map(String::as_str),
            Some("hi?"),
            "module received the typed draft"
        );
    }
}

#[cfg(test)]
mod commands_tests {
    use super::*;
    use std::sync::Mutex;

    fn plan() -> Plan {
        contract::compile(
            "component App\n\
             \x20 state draft = \"abcd\"\n\
             \x20 state picked = \"none\"\n\
             \x20 action copy\n\
             \x20   copyText(\"hello clipboard\")\n\
             \x20 action pick\n\
             \x20   showOpenFilePicker(\"attach-input\", true)\n\
             \x20 action pickedFile(value: string)\n\
             \x20   picked = value\n\
             \x20 action caret\n\
             \x20   setSelectionRange(\"composer\", 1, 3)\n\
             \x20 action editDraft(v: string)\n\
             \x20   draft = v\n\
             \x20 view\n\
             \x20   column\n\
             \x20     svg width=\"40px\" height=\"40px\" viewBox=\"0 0 120 120\" testId=\"logo\"\n\
             \x20       path d=\"M28 27V93 M28 60L60 27 M28 60L60 93\" fill=\"none\" \
             stroke=\"#111111\" stroke-width=9 stroke-linecap=\"round\"\n\
             \x20       circle cx=60 cy=60 r=20 fill=\"none\" stroke=\"#2255ff\" stroke-width=6\n\
             \x20     button press=copy testId=\"copy\" height=32\n\
             \x20       text \"Copy\"\n\
             \x20     button press=pick testId=\"pick\" height=32\n\
             \x20       text \"Pick\"\n\
             \x20     button press=caret testId=\"caret\" height=32\n\
             \x20       text \"Caret\"\n\
             \x20     input id=\"attach-input\" display=\"none\" aria-label=\"Attach\" change=pickedFile\n\
             \x20     textarea id=\"composer\" value=draft input=editDraft testId=\"composer\" \
             aria-label=\"Message\" height=60\n\
             \x20     text picked testId=\"picked\"\n",
        )
        .unwrap()
    }

    fn press(display: &mut Display, test_id: &str) {
        let node = display.host.find(test_id).expect("control exists");
        let rect = display
            .host
            .presented()
            .and_then(|painted| {
                painted
                    .controls
                    .iter()
                    .find(|control| control.node == node)
                    .map(|control| control.rect)
            })
            .expect("control is painted");
        let mut show = |frame: Frame, _pixels: (u32, u32)| Ok(frame);
        display
            .dispatch(Input::Down(rect.x + 4, rect.y + 4), &mut show)
            .unwrap();
        display
            .dispatch(Input::Up(rect.x + 4, rect.y + 4), &mut show)
            .unwrap();
    }

    #[test]
    fn svg_and_host_commands_run() {
        let plan = plan();
        // Svg nodes, copyText, showOpenFilePicker, and
        // setSelectionRange all admit with no module.
        let program = Program::admit_with(plan, "/", false).expect("svg + commands plan admits");
        let clipboard = Arc::new(Mutex::new(Vec::new()));
        let calls = ModuleCalls::none()
            .with_clipboard_sink(clipboard.clone())
            .with_picker(Arc::new(|id, multiple| {
                assert_eq!(id, "attach-input");
                assert!(multiple);
                Some(vec!["C:\\tmp\\note.txt".to_string()])
            }));
        let mut display = Display::start(
            &program,
            (640, 480),
            96,
            Targets::default(),
            || {},
            Some(calls),
        )
        .unwrap();
        let mut show = |frame: Frame, _pixels: (u32, u32)| Ok(frame);
        display.dispatch(Input::Expose, &mut show).unwrap();

        // The inline drawing painted: some pixel in the logo's box
        // differs from the frame's corner background.
        let frame = &display.host.presented().expect("frame presented").frame;
        let background = frame.pixels[0];
        let inked = frame
            .pixels
            .iter()
            .take(frame.width as usize * 60)
            .filter(|&&pixel| pixel != background)
            .count();
        assert!(inked > 20, "svg strokes painted ({inked} inked pixels)");

        press(&mut display, "copy");
        assert_eq!(
            clipboard.lock().unwrap().as_slice(),
            ["hello clipboard"],
            "copyText wrote the clipboard"
        );

        press(&mut display, "pick");
        assert_eq!(
            display.host.text("picked").as_deref(),
            Some("C:\\tmp\\note.txt"),
            "picker path reached the change handler"
        );

        // setSelectionRange(1, 3) then typing replaces "bc".
        press(&mut display, "caret");
        let field = display.host.find("composer").expect("composer field");
        assert_eq!(display.host.selection(field), Some([1, 3]));
        display.dispatch(Input::Char('X'), &mut show).unwrap();
        assert_eq!(display.host.field_text(field), "aXd");
    }

    /// Inline Svg bound paint end to end: `currentColor` and a
    /// bound fill paint in the node's colour, a press that
    /// changes the bound colour repaints, and an authored static
    /// colour beside them does not move. The bound shapes drew
    /// in neutral ink before this slice.
    #[test]
    fn inline_svg_bound_paint_repaints_on_change() {
        let plan = contract::compile(
            "component App\n\
             \x20 state on = false\n\
             \x20 action change\n\
             \x20   on = !on\n\
             \x20 view\n\
             \x20   column\n\
             \x20     svg width=48 height=24 viewBox=\"0 0 48 24\" color=(on ? \"#0000ff\" : \"#ff0000\") testId=\"mark\"\n\
             \x20       rect x=0 y=0 width=16 height=24 fill=\"currentColor\"\n\
             \x20       rect x=16 y=0 width=16 height=24 fill=(on ? \"#00ff00\" : \"#ffff00\")\n\
             \x20       rect x=32 y=0 width=16 height=24 fill=\"#123456\"\n\
             \x20     button press=change testId=\"change\" height=32\n\
             \x20       text \"Change\"\n",
        )
        .unwrap();
        let program = Program::admit_with(plan, "/", false).expect("svg plan admits");
        let mut display = Display::start(
            &program,
            (640, 480),
            96,
            Targets::default(),
            || {},
            Some(ModuleCalls::none()),
        )
        .unwrap();
        let mut show = |frame: Frame, _pixels: (u32, u32)| Ok(frame);
        display.dispatch(Input::Expose, &mut show).unwrap();
        let sample = |display: &mut Display| {
            let frame = display.host.frame().unwrap();
            [8, 24, 40].map(|x| frame.pixel(x, 12).unwrap() & 0x00ff_ffff)
        };
        assert_eq!(
            sample(&mut display),
            [0xff_0000, 0xff_ff00, 0x12_3456],
            "currentColor, bound fill, static colour"
        );
        press(&mut display, "change");
        assert_eq!(
            sample(&mut display),
            [0x00_00ff, 0x00_ff00, 0x12_3456],
            "bound colours repaint, static colour stays"
        );
    }
}

#[cfg(test)]
mod koko_plan_tests {
    use super::*;

    /// Admit a real app plan from KOKO_PLAN (with a module
    /// configured), printing the exact refusal if it refuses.
    #[test]
    #[ignore = "needs KOKO_PLAN pointing at a compiled app.plan"]
    fn koko_plan_admission() {
        let path = std::env::var("KOKO_PLAN").expect("KOKO_PLAN set");
        let bytes = std::fs::read(&path).expect("plan readable");
        let plan = Plan::decode_admitted::<{ LINKS.admitted_tables_mask() }>(&bytes)
            .expect("plan decodes");
        match Program::admit_with(plan, "/", true) {
            Ok(_) => eprintln!("admitted"),
            Err(reason) => panic!("refused: {reason}"),
        }
    }
}

#[cfg(test)]
mod fetch_paste_tests {
    use super::*;
    use std::io::{Read, Write};

    fn serve_once(body: &'static str) -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        port
    }

    #[test]
    fn declared_fetch_round_trips() {
        let port = serve_once("{\"subject\":\"fetched-ok\"}");
        let plan = contract::compile(&format!(
            "type Profile = {{ subject: string }}\n\
             source whoAmI() -> Profile:\n\
             \x20 url \"http://127.0.0.1:{port}/api/me\"\n\
             component App\n\
             \x20 resource profile = whoAmI() as shape Profile\n\
             \x20 view\n\
             \x20   column\n\
             \x20     text profile.subject testId=\"subject\"\n"
        ))
        .unwrap();
        assert!(!plan.fetches.is_empty(), "plan declares a fetch");
        let program = Program::admit_with(plan, "/", false).expect("declared-fetch plan admits");
        let mut display = Display::open(&program, (640, 480), 96, || {}).unwrap();
        let mut show = |frame: Frame, _pixels: (u32, u32)| Ok(frame);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while display.host.text("subject").as_deref() != Some("fetched-ok") {
            assert!(std::time::Instant::now() < deadline, "fetch never landed");
            display.dispatch(Input::Tick, &mut show).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn paste_selectionchange_and_pan_dispatch() {
        let plan = contract::compile(
            "component App\n\
             \x20 state draft = \"\"\n\
             \x20 state pasted = \"none\"\n\
             \x20 state caret = -1\n\
             \x20 state width = 100\n\
             \x20 state dropped = \"none\"\n\
             \x20 action editDraft(v: string)\n\
             \x20   draft = v\n\
             \x20 action onPaste(e: ClipboardEvent)\n\
             \x20   pasted = e.text\n\
             \x20 action onCaret(e: InputEvent)\n\
             \x20   caret = e.selectionStart\n\
             \x20 action resize(dx: number, dy: number)\n\
             \x20   width = width + dx\n\
             \x20 action onDrop(e: DragEvent)\n\
             \x20   dropped = e.files.join(\",\")\n\
             \x20 view\n\
             \x20   column\n\
             \x20     textarea value=draft input=editDraft paste=onPaste \
             selectionchange=onCaret testId=\"composer\" aria-label=\"Message\" height=60\n\
             \x20     column width=\"6px\" height=40 pan=resize testId=\"grip\" aria-label=\"Resize\"\n\
             \x20     column height=40 drop=onDrop dragenter=onDrop testId=\"zone\" aria-label=\"Drop\"\n\
             \x20     text dropped testId=\"dropped\"\n\
             \x20     text pasted testId=\"pasted\"\n\
             \x20     text caret testId=\"caret\"\n\
             \x20     text width testId=\"width\"\n",
        )
        .unwrap();
        let program =
            Program::admit_with(plan, "/", false).expect("paste/selectionchange/pan plan admits");
        let mut display = Display::open(&program, (640, 480), 96, || {}).unwrap();
        let mut show = |frame: Frame, _pixels: (u32, u32)| Ok(frame);
        display.dispatch(Input::Expose, &mut show).unwrap();
        let rect_of = |display: &Display, test_id: &str| {
            let node = display.host.find(test_id).expect("node exists");
            display
                .host
                .presented()
                .and_then(|painted| {
                    painted
                        .controls
                        .iter()
                        .find(|control| control.node == node)
                        .map(|control| control.rect)
                })
                .expect("node is painted as a control")
        };
        let field_rect = rect_of(&display, "composer");
        display
            .dispatch(Input::Down(field_rect.x + 4, field_rect.y + 4), &mut show)
            .unwrap();
        display
            .dispatch(Input::Up(field_rect.x + 4, field_rect.y + 4), &mut show)
            .unwrap();
        display
            .dispatch(Input::Paste("hello".into()), &mut show)
            .unwrap();
        assert_eq!(display.host.text("pasted").as_deref(), Some("hello"));
        let field = display.host.find("composer").unwrap();
        assert_eq!(display.host.field_text(field), "hello");
        assert_eq!(
            display.host.text("caret").as_deref(),
            Some("5"),
            "selectionchange reported the caret after paste"
        );
        // Pan the grip 30px right: width 100 -> 130.
        let grip = rect_of(&display, "grip");
        display
            .dispatch(Input::Down(grip.x + 2, grip.y + 4), &mut show)
            .unwrap();
        display
            .dispatch(Input::Move(grip.x + 32, grip.y + 4), &mut show)
            .unwrap();
        display
            .dispatch(Input::Up(grip.x + 32, grip.y + 4), &mut show)
            .unwrap();
        assert_eq!(display.host.text("width").as_deref(), Some("130"));
        // Drop a file on the zone: the handler hears its path.
        let zone = rect_of(&display, "zone");
        display
            .dispatch(
                Input::DropFiles(zone.x + 4, zone.y + 4, vec!["C:\\tmp\\a.txt".into()]),
                &mut show,
            )
            .unwrap();
        assert_eq!(
            display.host.text("dropped").as_deref(),
            Some("C:\\tmp\\a.txt")
        );
    }

    #[test]
    fn drag_over_lights_and_clears() {
        let plan = contract::compile(
            "component App\n\
             \x20 state draft = \"\"\n\
             \x20 state enters = 0\n\
             \x20 state overs = 0\n\
             \x20 state leaves = 0\n\
             \x20 state drops = \"none\"\n\
             \x20 action editDraft(v: string)\n\
             \x20   draft = v\n\
             \x20 action onEnter(e: DragEvent)\n\
             \x20   enters = enters + 1\n\
             \x20 action onOver(e: DragEvent)\n\
             \x20   overs = overs + 1\n\
             \x20 action onLeave(e: DragEvent)\n\
             \x20   leaves = leaves + 1\n\
             \x20 action onDrop(e: DragEvent)\n\
             \x20   drops = e.files.join(\",\")\n\
             \x20 view\n\
             \x20   column\n\
             \x20     column height=60 dragenter=onEnter dragover=onOver \
             dragleave=onLeave drop=onDrop testId=\"zone\" aria-label=\"Drop\"\n\
             \x20       textarea value=draft input=editDraft testId=\"composer\" \
             aria-label=\"Message\" height=30\n\
             \x20     text enters testId=\"enters\"\n\
             \x20     text overs testId=\"overs\"\n\
             \x20     text leaves testId=\"leaves\"\n\
             \x20     text drops testId=\"drops\"\n",
        )
        .unwrap();
        let program = Program::admit_with(plan, "/", false).expect("drag-over plan admits");
        let mut display = Display::open(&program, (640, 480), 96, || {}).unwrap();
        let mut show = |frame: Frame, _pixels: (u32, u32)| Ok(frame);
        display.dispatch(Input::Expose, &mut show).unwrap();
        let rect_of = |display: &Display, test_id: &str| {
            let node = display.host.find(test_id).expect("node exists");
            display
                .host
                .presented()
                .and_then(|painted| {
                    painted
                        .controls
                        .iter()
                        .find(|control| control.node == node)
                        .map(|control| control.rect)
                })
                .expect("node is painted as a control")
        };
        // Over the field inside the zone: the zone still hears the
        // drag, as the composer border must light over its field.
        let field = rect_of(&display, "composer");
        let files = vec!["C:\\tmp\\a.txt".to_string()];
        let over =
            |display: &mut Display,
             show: &mut dyn FnMut(Frame, (u32, u32)) -> Result<Frame, String>| {
                display
                    .dispatch(
                        Input::DragOver(field.x + 4, field.y + 4, files.clone()),
                        show,
                    )
                    .unwrap();
            };
        over(&mut display, &mut show);
        assert_eq!(display.host.text("enters").as_deref(), Some("1"));
        assert_eq!(display.host.text("overs").as_deref(), Some("1"));
        assert_eq!(display.host.text("leaves").as_deref(), Some("0"));
        // Still over it: dragover again, no second enter.
        over(&mut display, &mut show);
        assert_eq!(display.host.text("enters").as_deref(), Some("1"));
        assert_eq!(display.host.text("overs").as_deref(), Some("2"));
        // Off the zone: dragleave clears it.
        display
            .dispatch(Input::DragOver(4, 400, files.clone()), &mut show)
            .unwrap();
        assert_eq!(display.host.text("leaves").as_deref(), Some("1"));
        // Back over it, then the drag leaves the window entirely.
        over(&mut display, &mut show);
        assert_eq!(display.host.text("enters").as_deref(), Some("2"));
        display
            .dispatch(Input::DragLeave(files.clone()), &mut show)
            .unwrap();
        assert_eq!(display.host.text("leaves").as_deref(), Some("2"));
        // Over it once more and drop: the drop lands on the zone
        // through its field, and no dragleave follows the drop.
        over(&mut display, &mut show);
        display
            .dispatch(
                Input::DropFiles(field.x + 4, field.y + 4, files.clone()),
                &mut show,
            )
            .unwrap();
        assert_eq!(
            display.host.text("drops").as_deref(),
            Some("C:\\tmp\\a.txt")
        );
        display
            .dispatch(Input::DragLeave(files), &mut show)
            .unwrap();
        assert_eq!(display.host.text("leaves").as_deref(), Some("2"));
    }
}

#[cfg(all(test, windows, feature = "directwrite"))]
mod markdown_link_tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn markdown_link_click_opens_only_on_the_link() {
        // A transcript in miniature: one openable link, one
        // file: link that must stay paint, and prose around them.
        let plan = contract::compile(
            "component App\n\
             \x20 state prose = \"see [docs](https://example.test/x) and [bad](file:///etc/passwd) now\"\n\
             \x20 view\n\
             \x20   column\n\
             \x20     text prose markup=\"markdown\" testId=\"prose\" font-size=14 line-height=\"23px\"\n",
        )
        .unwrap();
        let program = Program::admit_with(plan, "/", false)
            .unwrap()
            .with_directwrite();
        let mut display =
            Display::start(&program, (640, 480), 96, Targets::default(), || {}, None).unwrap();
        let opened = Arc::new(Mutex::new(Vec::new()));
        let record = opened.clone();
        display.view.link_opener = Some(Box::new(move |url| {
            record.lock().unwrap().push(url.to_string());
            true
        }));
        let mut show = |frame: Frame, _pixels: (u32, u32)| Ok(frame);
        display.dispatch(Input::Expose, &mut show).unwrap();
        // Only the https link recorded a click target.
        let hits = &display.view.labels.as_ref().unwrap().link_hits;
        assert_eq!(hits.len(), 1, "one openable link target: {hits:?}");
        let (rect, href) = &hits[0];
        assert_eq!(&**href, "https://example.test/x");
        let (cx, cy) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
        assert!(display.view.targets.over_link(cx, cy));
        // Down on the link, up off it: a drag, nothing opens.
        display.dispatch(Input::Down(cx, cy), &mut show).unwrap();
        display.dispatch(Input::Up(4, 400), &mut show).unwrap();
        assert!(opened.lock().unwrap().is_empty());
        // Down and up on the link: it opens, once.
        display.dispatch(Input::Down(cx, cy), &mut show).unwrap();
        display.dispatch(Input::Up(cx, cy), &mut show).unwrap();
        assert_eq!(
            opened.lock().unwrap().as_slice(),
            ["https://example.test/x"]
        );
        // The target stands where it did, so a second click
        // opens it again.
        display.dispatch(Input::Down(cx, cy), &mut show).unwrap();
        display.dispatch(Input::Up(cx, cy), &mut show).unwrap();
        assert_eq!(opened.lock().unwrap().len(), 2);
    }
}
