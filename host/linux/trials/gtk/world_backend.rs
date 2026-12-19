//! One full-window game surface (LLP 1231.000 D11). Only the trial uses this backend.
use super::*;
use crate::Host;
use backend::{Backend, Surface};
use exact_engine_api::Verdict;
use std::time::Instant;

use std::sync::{Arc, Mutex};

pub(super) type Key = (Target, (u32, u32));
type Point = [f64; 2];

#[repr(u8)]
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Down = 1,
    Move,
    Up,
    Cancel,
    Blur,
    Focus,
    Hide,
    Show,
}

struct Drag {
    key: Key,
    motion: Mutex<Option<Point>>,
}
pub(super) enum Event {
    Surface(Signal),
    Key(String, bool),
}
pub(super) struct Signal {
    kind: Phase,
    point: Point,
    drag: Option<Arc<Drag>>,
}
impl Event {
    pub(super) fn boundary(&self) -> bool {
        matches!(
            self,
            Self::Surface(Signal {
                kind: Phase::Blur | Phase::Hide | Phase::Show,
                ..
            })
        )
    }

    pub(super) fn current(&self, key: Option<Key>) -> bool {
        match self {
            Self::Surface(s) => s.drag.as_ref().is_none_or(|drag| Some(drag.key) == key),
            Self::Key(..) => key.is_some(),
        }
    }
}

struct Pointer {
    tx: Sender<Action>,
    drag: RefCell<Option<Arc<Drag>>>,
    previous: RefCell<std::sync::Weak<Drag>>,
    last: Cell<Point>,
    keys: RefCell<HashMap<u32, String>>,
}

impl Pointer {
    fn send(&self, kind: Phase, drag: Option<Arc<Drag>>) {
        let _ = self.tx.send(Action::Canvas(Event::Surface(Signal {
            kind,
            point: self.last.get(),
            drag,
        })));
    }
    fn end(&self, kind: Phase) {
        if let Some(drag) = self.drag.take() {
            self.send(kind, Some(drag));
        }
    }
    fn notice(&self, kind: Phase) {
        if matches!(kind, Phase::Blur | Phase::Hide) {
            for (_, key) in self.keys.borrow_mut().drain() {
                let _ = self.tx.send(Action::Canvas(Event::Key(key, false)));
            }
        }
        self.end(Phase::Cancel);
        self.send(kind, None);
    }
}

fn keyboard(window: &Window, pointer: &Rc<Pointer>, receipt: Rc<Cell<Receipt>>) {
    use glib::Propagation::{Proceed, Stop};
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let p = pointer.clone();
    let window_ref = window.downgrade();
    keys.connect_key_pressed(move |_, key, code, mods| {
        if p.keys.borrow().contains_key(&code) {
            return Stop;
        }
        let focus = window_ref
            .upgrade()
            .and_then(|window| GtkWindowExt::focus(&window));
        if receipt.get().canvas.is_none()
            || mods.intersects(
                gdk::ModifierType::CONTROL_MASK
                    | gdk::ModifierType::ALT_MASK
                    | gdk::ModifierType::SUPER_MASK,
            )
            || focus.is_some_and(|widget| {
                widget.is::<gtk4::Editable>()
                    || widget.is::<gtk4::TextView>()
                    || (widget.is::<Button>() && key == gdk::Key::space)
            })
        {
            return Proceed;
        }
        let name = match key {
            gdk::Key::Up => "ArrowUp".to_owned(),
            gdk::Key::Down => "ArrowDown".to_owned(),
            gdk::Key::Left => "ArrowLeft".to_owned(),
            gdk::Key::Right => "ArrowRight".to_owned(),
            gdk::Key::space => "Space".to_owned(),
            _ => match key.to_unicode().map(|c| c.to_ascii_uppercase()) {
                Some(c) if "WASDEQRFZGVC".contains(c) => format!("Key{c}"),
                _ => return Proceed,
            },
        };
        p.keys.borrow_mut().insert(code, name.clone());
        let _ = p.tx.send(Action::Canvas(Event::Key(name, true)));
        Stop
    });
    let p = pointer.clone();
    keys.connect_key_released(move |_, _, code, _| {
        if let Some(name) = p.keys.borrow_mut().remove(&code) {
            let _ = p.tx.send(Action::Canvas(Event::Key(name, false)));
        }
    });
    window.add_controller(keys);
}

pub(super) enum Output {
    Memory(gtk4::Picture),
    Cairo,
}

impl Output {
    pub(super) fn new(mode: &Transport, overlay: &gtk4::Overlay) -> Self {
        if matches!(mode, Transport::Cairo) {
            return Self::Cairo;
        }
        let image = gtk4::Picture::builder()
            .can_target(false)
            .can_shrink(true)
            .accessible_role(gtk4::AccessibleRole::Presentation)
            .content_fit(gtk4::ContentFit::Fill)
            .build();
        overlay.add_overlay(&image);
        Self::Memory(image)
    }

    pub(super) fn paint(
        &self,
        ground: &Ground,
        pixels: Vec<u8>,
        size: (u32, u32),
    ) -> Result<(), String> {
        if let Self::Memory(picture) = self {
            let size = if pixels.len() == 4 { (1, 1) } else { size };
            picture.set_paintable(Some(&Ground::texture(pixels, size)));
            return Ok(());
        }
        let node = if pixels.len() == 4 {
            Ground::background(pixels, size)
        } else {
            let (w, h) = (size.0 as i32, size.1 as i32);
            let bounds = graphene::Rect::new(0., 0., w as f32, h as f32);
            let node = gsk::CairoNode::new(&bounds);
            let ctx = node.draw_context();
            let image =
                cairo::ImageSurface::create_for_data(pixels, cairo::Format::Rgb24, w, h, w * 4)
                    .map_err(|e| e.to_string())?;
            ctx.set_source_surface(&image, 0., 0.)
                .and_then(|_| ctx.paint())
                .map_err(|e| e.to_string())?;
            node.upcast()
        };
        ground.imp().node.replace(Some(node));
        Ok(())
    }
}

pub(super) fn install(
    window: &Window,
    overlay: &gtk4::Overlay,
    fixed: &Fixed,
    ground: &DrawingArea,
    receipt: Rc<Cell<Receipt>>,
    tx: Sender<Action>,
) {
    use gtk4::EventSequenceState::{Claimed, Denied};
    use Phase::*;
    let pointer = Rc::new(Pointer {
        tx,
        drag: RefCell::default(),
        previous: RefCell::default(),
        last: Cell::default(),
        keys: RefCell::default(),
    });
    if cfg!(feature = "plant-trial") {
        keyboard(window, &pointer, receipt.clone());
    }
    let gesture = gtk4::GestureDrag::new();
    gesture.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let p = pointer.clone();
    let fixed = fixed.downgrade();
    let ground = ground.downgrade();
    let shown = receipt.clone();
    gesture.connect_drag_begin(move |g, x, y| {
        let Some(key) = shown.get().canvas else {
            g.set_state(Denied);
            return;
        };
        let hit = g
            .widget()
            .and_then(|o| o.pick(x, y, gtk4::PickFlags::DEFAULT));
        // A press on any GTK control belongs to that control. Only the bare
        // background and the transparent positioning layer expose the game.
        if hit.is_none()
            || (hit != fixed.upgrade().map(|w| w.upcast())
                && hit != ground.upgrade().map(|w| w.upcast()))
            || p.previous.borrow().upgrade().is_some()
        {
            g.set_state(Denied);
            return;
        }
        if !g.set_state(Claimed) {
            return;
        }
        let drag = Arc::new(Drag {
            key,
            motion: Mutex::default(),
        });
        p.last.set([x, y]);
        p.previous.replace(Arc::downgrade(&drag));
        p.drag.replace(Some(drag.clone()));
        p.send(Down, Some(drag));
    });
    let p = pointer.clone();
    gesture.connect_drag_update(move |g, dx, dy| {
        let Some((x, y)) = g.start_point() else {
            return;
        };
        let Some(drag) = p.drag.borrow().clone() else {
            return;
        };
        p.last.set([x + dx, y + dy]);
        // One move may wait behind presentation. Leave the terminal event
        // its own place and accept another drag only once that place clears.
        if drag.motion.lock().unwrap().replace(p.last.get()).is_none() {
            p.send(Move, Some(drag.clone()));
        }
    });
    let p = pointer.clone();
    gesture.connect_drag_end(move |g, dx, dy| {
        if let Some((x, y)) = g.start_point() {
            p.last.set([x + dx, y + dy]);
        }
        p.end(Up);
    });
    let p = pointer.clone();
    gesture.connect_cancel(move |_, _| p.end(Cancel));
    overlay.add_controller(gesture);
    let p = pointer.clone();
    let shown = receipt.clone();
    window.connect_is_active_notify(move |w| {
        if shown.get().canvas.is_some() {
            p.notice(if w.is_active() { Focus } else { Blur });
        }
    });
    let hidden = Cell::new(false);
    let visibility = Rc::new(move |w: &Window| {
        if receipt.get().canvas.is_none() {
            return;
        }
        let suspended = w
            .surface()
            .and_downcast::<gdk::Toplevel>()
            .is_some_and(|s| {
                s.state()
                    .intersects(gdk::ToplevelState::MINIMIZED | gdk::ToplevelState::SUSPENDED)
            });
        let off = !w.is_mapped() || suspended;
        if hidden.replace(off) != off {
            pointer.notice(if off { Hide } else { Show });
        }
    });
    let changed = visibility.clone();
    window.connect_unmap(move |w| changed(w));
    let changed = visibility.clone();
    window.connect_map(move |w| changed(w));
    window.connect_realize(move |w| {
        if let Some(surface) = w.surface().and_downcast::<gdk::Toplevel>() {
            let weak = w.downgrade();
            let changed = visibility.clone();
            surface.connect_state_notify(move |_| {
                if let Some(w) = weak.upgrade() {
                    changed(&w);
                }
            });
        }
    });
}

pub struct Prompt(glib::SendWeakRef<Window>);

impl Prompt {
    pub(super) fn new(window: &Window) -> Self {
        Self(window.downgrade().into())
    }

    pub fn archive(&self) -> Result<bool, String> {
        self.choose(
            "Saved game unavailable",
            "The save is damaged. Keep it untouched and close, or archive it and start a new game.",
            ["Close", "Archive and start over"],
            true,
        )
    }

    pub fn discard(&self, closing: bool) -> Result<bool, String> {
        self.choose(
            "Could not save progress",
            "Check free space and access to the data directory, then try again.",
            [
                "Retry",
                if closing {
                    "Close without saving"
                } else {
                    "Skip this save"
                },
            ],
            false,
        )
    }

    fn choose(
        &self,
        message: &'static str,
        detail: &'static str,
        buttons: [&'static str; 2],
        close_on_cancel: bool,
    ) -> Result<bool, String> {
        let parent = self.0.clone();
        let (tx, rx) = mpsc::channel();
        glib::idle_add_once(move || {
            glib::MainContext::default().spawn_local(async move {
                let Some(window) = parent.upgrade() else {
                    return;
                };
                let alert = gtk4::AlertDialog::builder()
                    .message(message)
                    .detail(detail)
                    .buttons(buttons)
                    .cancel_button(0)
                    .default_button(0)
                    .build();
                if let Ok(i) = alert.choose_future(Some(&window)).await {
                    if close_on_cancel && i == 0 {
                        window.close();
                    }
                    let _ = tx.send(i == 1);
                }
            });
        });
        rx.recv().map_err(|_| "game save dialog closed".into())
    }
}

pub fn directory(app: &str, world: &str) -> Result<std::path::PathBuf, String> {
    for name in [app, world] {
        if name.is_empty()
            || name.starts_with('.')
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
        {
            return Err("invalid game identity".into());
        }
    }
    Ok(super::data_root()?.join("trials").join(app).join(world))
}

pub trait Canvas {
    fn save(&mut self, closing: bool) -> Result<(), String>;
    fn event(&mut self, at: u64, code: u8, point: Point) -> Result<(), String>;
    fn key(&mut self, at: u64, code: &str, down: bool) -> Result<(), String>;
    fn post(&mut self, at: u64, text: &str) -> Result<(), String>;
    fn draw(
        &mut self,
        size: (u32, u32),
        at: u64,
        period: u64,
    ) -> Result<(crate::Frame, String), String>;
}

struct Mounted<C> {
    host: Host,
    world: C,
    origin: Instant,
    held: Option<Point>,
    held_keys: std::collections::BTreeSet<String>,
    keep: bool,
    last_activity: Instant,
    hidden: bool,
    next: Option<f64>,
    awaiting: bool,
    due: bool,
    last: String,
}

pub enum Transport {
    Memory,
    Cairo,
}

pub fn show<C: Canvas>(
    name: String,
    plan: exact_plan::Plan,
    images: api::Images,
    dev: bool,
    transport: Transport,
    keep: bool,
    open: impl FnOnce(Prompt) -> Result<Option<C>, String> + Send + 'static,
) -> Result<(), String> {
    let (send, prompt) = mpsc::channel();
    window(
        name,
        Options {
            dev,
            drain_on_close: true,
            game: Some((transport, send)),
            ..Default::default()
        },
        move |font, channels| {
            let Ok(Action::Size(w, h)) = channels.events.recv() else {
                return Ok(());
            };
            let row = font.row;
            let host: Host = Host::open_measured(
                plan,
                "/",
                (),
                (),
                worker::dimensions(w, h)?,
                api::desktop_links(),
                Box::new(font.measurer()),
            )?;
            let Some(world) = open(prompt.recv().map_err(|_| "missing game window")?)? else {
                return Ok(());
            };
            let origin = Instant::now();
            let mounted = Mounted {
                origin,
                held: None,
                held_keys: Default::default(),
                hidden: false,
                host,
                world,
                keep,
                last_activity: origin,
                next: None,
                awaiting: false,
                due: true,
                last: String::new(),
            };
            worker::drive::<false, _>(
                mounted,
                Default::default(),
                Default::default(),
                images,
                row,
                origin,
                channels,
                #[cfg(feature = "signed-live")]
                None,
            )
        },
    )
}

impl<C: Canvas> Mounted<C> {
    fn send(&mut self, kind: Phase, point: Point) -> Result<(), String> {
        self.world
            .event(self.origin.elapsed().as_nanos() as u64, kind as u8, point)
    }
    fn messages(&mut self, at: u64) -> Result<(), String> {
        for command in self.host.engine.take_surface_messages() {
            if command.target != "world" {
                return Err("unknown surface".into());
            }
            self.world.post(at, &command.text)?;
        }
        Ok(())
    }
    fn save(&mut self, closing: bool) -> Result<(), String> {
        if self.keep {
            self.messages(self.origin.elapsed().as_nanos() as u64)?;
            self.world.save(closing)?;
            self.last_activity = Instant::now();
        }
        Ok(())
    }

    fn cancel(&mut self) -> Result<(), String> {
        if let Some(point) = self.held.take() {
            self.send(Phase::Cancel, point)?;
        }
        Ok(())
    }
    fn event(&mut self, event: Signal) -> Result<(), String> {
        use Phase::*;
        let mut point = event.point;
        match event.kind {
            Down if !self.hidden => self.held = Some(point),
            Move if self.held.is_some() => {
                let drag = event.drag.unwrap();
                point = drag.motion.lock().unwrap().take().unwrap();
                self.held = Some(point);
            }
            Up | Cancel if self.held.take().is_some() => {}
            Hide if !self.hidden => {
                self.cancel()?;
                self.hidden = true;
            }
            Show if self.hidden => self.hidden = false,
            Blur | Focus => self.cancel()?,
            _ => return Ok(()),
        }
        self.due = true;
        self.last_activity = Instant::now();
        self.send(event.kind, point)?;
        if matches!(event.kind, Blur | Hide) {
            self.save(false)?;
        }
        Ok(())
    }
}
impl<C: Canvas> Backend for Mounted<C> {
    fn close(&mut self) -> Result<(), String> {
        self.cancel()?;
        self.save(true)
    }

    fn surface(&self) -> Surface<'_> {
        Backend::surface(&self.host)
    }
    #[cfg(feature = "commands")]
    fn pick_files(&mut self, target: Target, wire: &str) -> Result<bool, String> {
        Backend::pick_files(&mut self.host, target, wire)
    }
    fn provider(&self) -> &impl Http {
        self.host.provider()
    }
    fn stale(&self) -> bool {
        !self.hidden && self.host.stale()
    }
    fn settle(&mut self) -> Result<(), String> {
        self.host.settle()
    }
    fn hold(&mut self) {
        self.awaiting = true;
        self.host.hold_presentation()
    }
    fn present(
        &mut self,
        painted: crate::Painted,
        sizes: &[exact_image_api::ImageSize],
    ) -> Result<(), String> {
        self.awaiting = false;
        Backend::present(&mut self.host, painted, sizes)
    }
    fn input(&mut self, action: Action) -> Result<(), String> {
        if let Action::Canvas(event) = action {
            match event {
                Event::Surface(signal) => return self.event(signal),
                Event::Key(name, down) => {
                    if self.hidden {
                        return Ok(());
                    }
                    self.last_activity = Instant::now();
                    self.due = true;
                    if down {
                        self.held_keys.insert(name.clone());
                    } else {
                        self.held_keys.remove(&name);
                    }
                    return self
                        .world
                        .key(self.origin.elapsed().as_nanos() as u64, &name, down);
                }
            }
        }
        if let Action::Size(w, h) = action {
            self.cancel()?;
            // Publish size and record in one revision. Taking either alone
            // would leave the HUD one frame behind a continuously changing world.
            self.host.set_viewport(worker::dimensions(w, h)?, 1.);
            return Ok(());
        }
        if matches!(action, Action::Press(_)) {
            self.last_activity = Instant::now();
            self.due = true;
        }
        Backend::input(&mut self.host, action)
    }
    fn deadline(&mut self) -> Option<f64> {
        // Drain queued input before requesting another continuous frame.
        if self.awaiting || self.hidden {
            None
        } else {
            self.next
        }
    }
    fn wake(&mut self, _now: f64) -> Result<(), String> {
        self.due = true;
        self.next = None;
        Ok(())
    }
    fn picture(&mut self, now: f64) -> Result<Option<crate::Frame>, String> {
        if self.hidden || (!self.due && !self.stale()) {
            return Ok(None);
        }
        const PERIOD: u64 = 16_666_667;
        let at = (now * 1e6) as u64;
        self.messages(at)?;
        let size = self.host.view().size;
        let (frame, json) = self.world.draw(size, at, PERIOD)?;
        if (frame.width, frame.height) != size
            || frame.pixels.len() != size.0 as usize * size.1 as usize
        {
            return Err("world picture and display differ".into());
        }
        if self.last != json {
            if self.host.engine.set_surface_record("world", Some(&json)) != Verdict::Accepted {
                return Err("HUD refused the world record".into());
            }
            self.last = json;
        }
        self.host.settle()?;
        if self.keep
            && self.held.is_none()
            && self.held_keys.is_empty()
            && self.last_activity.elapsed().as_secs() >= 15
        {
            self.save(false)?;
        }
        self.due = false;
        self.next = Some(now + PERIOD as f64 / 1e6);
        Ok(Some(frame))
    }
}
