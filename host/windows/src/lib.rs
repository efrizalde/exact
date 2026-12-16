//! Windows presentation trial (LLP 1197 D1 and D4). One engine per window.
use display::host::ExactApp;
pub use display::paint::{Effect, Quad};
pub use display::{Frame, Held, Host};
use exact_core_plan::{vocab::NodeType, Links, StyleColumn};
use exact_plan::Plan;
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

mod offsets;
#[path = "win32/wheel.rs"]
mod wheel;
use offsets::Effects;

type Sample = dyn FnMut(&Host, Duration, &mut HashMap<u32, Effect>) -> Result<Option<Duration>, String>
    + Send
    + std::panic::UnwindSafe;

/// A window samples its animation on the engine thread. The next deadline
/// and displayed commands change together after successful presentation.
pub struct Animation {
    sample: Option<Box<Sample>>,
    next: Option<Duration>,
    projected: Option<u64>,
    effects: HashMap<u32, Effect>,
    pending: Vec<Quad>,
}

impl Animation {
    /// Each sample receives the live scene and elapsed window time. Use current
    /// node ids only. Return the next absolute sample time or None to sleep
    /// until the scene changes. Late samples skip directly to the current time.
    pub fn new(
        sample: impl FnMut(&Host, Duration, &mut HashMap<u32, Effect>) -> Result<Option<Duration>, String>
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
    pub fn from_contract(host: &mut Host) -> Option<Self> {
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
        host: &mut Host,
        input: Input,
        now: Duration,
        spare: &mut Vec<u32>,
        batch: &mut Vec<Quad>,
        mut show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
    ) -> Result<bool, String> {
        dispatch_frame::<false>(
            host,
            input,
            spare,
            Some(batch),
            Some((self, now)),
            None,
            |frame, q, _| show(frame, q),
        )
    }
}

const LINKS: Links = Links {
    data: None,
    fetches: None,
    ..exact_core_link::dynamic(StyleColumn::Neutral)
};

/// Only checked plans can reach CreateWindowExW. The loose-plan runner has
/// no application functions, network, picture loader or native editor.
pub struct Program {
    app: Arc<ExactApp>,
    next: AtomicU64,
    url: String,
}

impl Program {
    pub fn decode(bytes: &[u8], url: &str) -> Result<Self, String> {
        let plan = Plan::decode_admitted::<{ LINKS.admitted_tables_mask() }>(bytes)
            .map_err(|e| format!("rebuild with contract build --target windows: {e:?}"))?;
        Self::admit(plan, url)
    }

    pub fn app(&self) -> &ExactApp {
        &self.app
    }

    fn admit(plan: Plan, url: &str) -> Result<Self, String> {
        let admission = LINKS.admit_selected::<false>(&plan)?;
        for node in plan.nodes.iter() {
            use NodeType::*;
            match NodeType::from_wire(node.node_type) {
                Some(View | Text | ScrollView | List | Pressable | Control) => (),
                Some(TextInput) => return Err("Windows text services are unavailable".into()),
                Some(kind) => return Err(format!("Windows preview cannot display {kind:?}")),
                None => return Err("unknown node type".into()),
            }
        }
        if !plan.fetches.is_empty() {
            return Err("Windows preview has no HTTP carrier".into());
        }
        if let Some(name) = exact_core_plan::app_source_names(&plan).next() {
            return Err(format!(
                "Windows preview has no application function for {name}"
            ));
        }
        if !plan.modules.is_empty() {
            return Err("Windows preview cannot load native modules".into());
        }
        let mut command = None;
        exact_core_plan::any_command(&plan, |name, _| {
            command.get_or_insert_with(|| name.to_owned());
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
            next: AtomicU64::new(1),
            url: url.into(),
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
    wheel_since: u64,
    sampled: bool,
    pending: Vec<Quad>,
    revision: u64,
    pixels: (u32, u32),
    shown: (u32, u32),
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

pub struct Display {
    pub host: Host,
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
        let host = Host::boot_window(&program.app, id, &program.url, ((), ()), size, LINKS, wake)?;
        Ok(Self {
            host,
            view: Viewport {
                targets,
                wheel_since: 1,
                sampled: false,
                pending: Vec::new(),
                revision: 0,
                pixels,
                shown: pixels,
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
        dispatch_frame::<false>(
            &mut self.host,
            input,
            &mut self.spare,
            None,
            None,
            Some(&mut self.view),
            |frame, batch, pixels| show(frame, pixels).map(|frame| (frame, batch)),
        )
    }

    /// Retain the hardware commands and the hit map for the same displayed frame.
    pub fn composed(
        &mut self,
        message: Message,
        animation: Option<(&mut Animation, Duration)>,
        show: impl FnMut(Frame, Vec<Quad>, (u32, u32)) -> Result<(Frame, Vec<Quad>), String>,
    ) -> Result<bool, String> {
        let Some(input) = self.view.accept(&message) else {
            return Ok(true);
        };
        dispatch_frame::<true>(
            &mut self.host,
            input,
            &mut self.spare,
            Some(&mut self.batch),
            animation,
            Some(&mut self.view),
            show,
        )
    }
}

pub fn dispatch(
    host: &mut Host,
    input: Input,
    show: impl FnMut(Frame) -> Result<Frame, String>,
) -> Result<bool, String> {
    dispatch_reusing(host, input, &mut Vec::new(), show)
}

/// Reuse at most one retired allocation per engine, up to eight MiB.
pub fn dispatch_reusing(
    host: &mut Host,
    input: Input,
    spare: &mut Vec<u32>,
    mut show: impl FnMut(Frame) -> Result<Frame, String>,
) -> Result<bool, String> {
    dispatch_layers(host, input, spare, None, |frame, quads| {
        show(frame).map(|frame| (frame, quads))
    })
}

/// Retain the commands belonging to the displayed frame across expose events.
pub fn dispatch_layers(
    host: &mut Host,
    input: Input,
    spare: &mut Vec<u32>,
    batch: Option<&mut Vec<Quad>>,
    mut show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
) -> Result<bool, String> {
    dispatch_frame::<false>(host, input, spare, batch, None, None, |frame, q, _| {
        show(frame, q)
    })
}

/// A hardware presenter clears its target before drawing a nonempty batch.
/// Only frames with no commands carry a pixel buffer.
pub fn dispatch_composed(
    host: &mut Host,
    input: Input,
    spare: &mut Vec<u32>,
    batch: &mut Vec<Quad>,
    animation: Option<(&mut Animation, Duration)>,
    mut show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
) -> Result<bool, String> {
    dispatch_frame::<true>(
        host,
        input,
        spare,
        Some(batch),
        animation,
        None,
        |frame, q, _| show(frame, q),
    )
}

fn position(host: &Host, view: Option<&Viewport>, x: i32, y: i32) -> (f32, f32) {
    let Some(view) = view else {
        return (x as f32, y as f32);
    };
    // Invert the displayed stretch, including rounding at fractional DPI.
    let (width, height) = host
        .presented()
        .map_or(host.size(), |p| (p.frame.width, p.frame.height));
    (
        x as f32 * width as f32 / view.shown.0 as f32,
        y as f32 * height as f32 / view.shown.1 as f32,
    )
}

fn dispatch_frame<const HARDWARE: bool>(
    host: &mut Host,
    input: Input,
    spare: &mut Vec<u32>,
    mut batch: Option<&mut Vec<Quad>>,
    mut animation: Option<(&mut Animation, Duration)>,
    mut view: Option<&mut Viewport>,
    mut show: impl FnMut(Frame, Vec<Quad>, (u32, u32)) -> Result<(Frame, Vec<Quad>), String>,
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
        Input::Expose | Input::Tick => (),
    }
    let mut due = animation
        .as_ref()
        .is_some_and(|(a, now)| a.next.is_some_and(|t| t <= *now));
    let dest = view.as_ref().map_or(host.size(), |v| v.pixels);
    let resized = view.as_ref().is_some_and(|v| v.shown != dest);
    if (expose || resized) && !host.stale() && !due {
        if let Some(previous) = host.presented() {
            show(
                previous.frame.clone(),
                batch.as_deref().cloned().unwrap_or_default(),
                dest,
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
        let (width, height) = host.size();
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
        let mut painted = if let Some((a, now)) = animation.as_mut() {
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
            host.stage_layers::<HARDWARE>(pixels, &mut commands, |id| effects.get(id))
        } else if batch.is_some() {
            host.stage_static_layers::<HARDWARE>(pixels, &mut commands)
        } else {
            host.stage_in(pixels, |_, _, _| false)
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
        let (frame, quads) = show(painted.frame, commands, dest)?;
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
