//! The world's side: plain events in, then the world ticked, drawn and presented,
//! serially, on a thread of its own.
use crate::display::Presented;
use crate::{held, start, DirectoryStore, Seed};
use exact_game_core::{PointerPhase as Phase, Sim, ViewId};
use exact_game_durable::Store;
pub use exact_game_session::Held;
use exact_game_session::{At, Bindings, DeviceEvent, Pad, PointerButton};
use exact_game_session::{PlayerSettings, Reader, Session, Turn, Unread};
use exact_gpu_device::Frame;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

const NANOS_PER_SECOND: u64 = 1_000_000_000;

fn nanos(time: Duration) -> u64 {
    time.as_secs()
        .saturating_mul(NANOS_PER_SECOND)
        .saturating_add(u64::from(time.subsec_nanos()))
}

fn from_nanos(nanos: u128) -> Duration {
    const BILLION: u128 = NANOS_PER_SECOND as u128;
    let seconds = nanos / BILLION;
    if seconds > u128::from(u64::MAX) {
        return Duration::MAX;
    }
    Duration::new(seconds as u64, (nanos % BILLION) as u32)
}

fn next_deadline(previous: Option<Duration>, now: Duration, period: Duration) -> Duration {
    let Some(previous) = previous else {
        return now.saturating_add(period);
    };
    if previous > now {
        return previous;
    }
    let period = period.as_nanos().max(1);
    let expired = now.saturating_sub(previous).as_nanos() / period + 1;
    from_nanos(
        previous
            .as_nanos()
            .saturating_add(period.saturating_mul(expired)),
    )
}

/// The one view a native host draws.
pub const VIEW: ViewId = ViewId(0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Capture {
    Lock(bool),
    Motion([f64; 2]),
    Wheel([f64; 2], f64),
}

/// What the window's thread forwards to the world: plain values only.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A key by its W3C `code` name (`KeyW`, `Space`), and whether it went down.
    Key(String, bool),
    /// A pointer button, and whether it went down.
    Button(PointerButton, bool),
    /// The cursor at `[x, y]` pixels from the view's top left, inside it or not.
    Pointer([f64; 2], Phase),
    /// A capture report from a window, stamped when its gesture was admitted.
    Captured(u32, Capture),
    PointerLock(bool),
    Motion([f64; 2]),
    Wheel([f64; 2]),
    WheelPixels([f64; 2], f64),
    /// The view's `[width, height]` in pixels and its pixels a point; a zero side
    /// is a minimised window, which draws nothing.
    Size([u32; 2], f64),
    Focus(bool),
    /// Gamepad `index`'s event, from a library the window does not hold.
    Pad(u32, Pad),
    /// The game's bindings changed: applied at the next tick.
    Rebind(Bindings),
    /// Whether any of the window can be seen; a covered window draws nothing.
    Visible(bool),
    /// The time between frames of the display the window is on.
    Period(Duration),
    /// The window asks to be drawn: a frame owed is drawn, a shown one is not.
    Redraw,
    /// The app left the foreground (true) or came back: a suspended world does not
    /// tick or draw, and the time away is not played (LLP 1183.000 F8).
    Suspend(bool),
    /// An inbound message posted from an overlay UI (e.g. Contract `postMessage`).
    Message(String, Vec<u8>),
    /// The consumer has news from a thread of its own (an output opened or went
    /// away): it is served at once, at rest or suspended too.
    Serve,
    Close,
}

/// A presented frame of a timing run. Times are since the run began, on its clock.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timed {
    /// When the turn began, before any wait for the display; when it read input
    /// and the clock; when its present returned.
    pub start: Duration,
    pub read: Duration,
    pub presented: Duration,
    /// The work of advancing and encoding, on the machine's clock.
    pub encode: Duration,
    /// The tick that input read then is stamped with, and the ticks run when the
    /// frame was drawn: the frame shows the input of every tick before the second.
    pub ticks: [u64; 2],
    /// The phase the frame was drawn at.
    pub phase: f32,
    /// Width and height of the drawable in pixels.
    pub pixels: [u32; 2],
}

/// What a live world did, for a timing report. Only a timing run (`--seconds`)
/// keeps each frame's times; the rest are counts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub times: Vec<Timed>,
    /// The simulation at `ticks` after a timed input script finished.
    pub script_hash: Option<u64>,
    /// The display's period when the world ended.
    pub period: Duration,
    pub first: Option<Instant>,
    /// Frames presented, turns, turns that ran no tick and presented nothing,
    /// and turns that ended at rest, waiting on events.
    pub frames: u64,
    pub ticks: u64,
    pub turns: u64,
    pub idle: u64,
    pub resting: u64,
    pub display: String,
}

/// What the world tells the window's thread.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// The session asks for capture on a gesture, or releases its request.
    PointerWanted((bool, u32)),
    /// The world published a newer whole surface record into the shared slot.
    Surface,
    /// The world closed when asked, or when nothing could reach it.
    Closed(Summary),
    /// The world stopped on a panic or a refusal, with its message. Sent once.
    Stopped(String),
    /// The window's surface is lost: make one again for the display.
    Renew,
    /// The display gave surfaces back: drop them.
    Retired,
}

/// Where a live world reads the time and waits for events: the machine's clock, or
/// a check's simulated one.
pub trait Time {
    /// The time since any fixed start.
    fn now(&mut self) -> Duration;
    /// The next event, waiting at most `wait`.
    fn wait(&mut self, events: &Receiver<Event>, wait: Duration) -> Got;
}

/// An event, or why none came.
pub type Got = Result<Event, RecvTimeoutError>;

impl Time for Instant {
    fn now(&mut self) -> Duration {
        self.elapsed()
    }
    fn wait(&mut self, events: &Receiver<Event>, wait: Duration) -> Got {
        events.recv_timeout(wait)
    }
}

/// What a frame did on the display.
#[derive(Debug)]
pub enum Shown {
    /// Presented, with the target's pixels when they were asked for.
    Done(Option<Vec<u8>>),
    /// Not presented (covered, outdated, slow, a surface lost, or a recovery to
    /// retry): draw again when the display is ready.
    Again,
    /// The device was lost and recovered into this generation; nothing was shown.
    Lost(u32),
}

/// Where the world presents: a window, an offscreen target, or a test's double.
pub trait Display {
    fn show(&mut self, frame: Frame, read: bool) -> Result<Shown, String>;
    /// The submitting session can identify a producer if compilation fails.
    fn show_for(
        &mut self,
        frame: Frame,
        read: bool,
        _session: Option<&Session>,
    ) -> Result<Shown, String> {
        self.show(frame, read)
    }
    /// Whether a frame may be shown: not while a lost surface is made again.
    /// Refuses when it cannot be.
    fn ready(&mut self) -> Result<bool, String> {
        Ok(true)
    }
    /// States visibility to displays that manage a view's drawables.
    fn set_visible(&mut self, _visible: bool) -> Result<(), String> {
        Ok(())
    }
    fn resize(&mut self, pixels: [u32; 2]) -> Result<(), String>;
    /// Whether the display's acquire paces the world, handing out at most one
    /// texture a refresh. Otherwise a timer at the display's period does, and
    /// the acquire follows it (an offscreen target's acquires nothing; a
    /// mailbox's may hand out more than one texture a refresh).
    fn paced(&self) -> bool;
    /// Waits until the display can take a frame and holds a texture for it, so
    /// that the turn after reads input as late as the display allows: `Shown`
    /// when one is held or none is to be (no window, or a surface or device being
    /// made again), else what became of the wait.
    fn acquire(&mut self) -> Result<Presented, String> {
        Ok(Presented::Shown)
    }
    /// Discards a texture held and not presented.
    fn release(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Times the surface was configured or replaced, each discarding a texture
    /// held: an acquire made at another count holds nothing.
    fn configured(&self) -> u64 {
        0
    }
    /// The adapter and the surface, for a report.
    fn describe(&self) -> String;
    /// Whether the display's device compiles shader source; one that does not is
    /// sent keys (`World::shaders`). A display answers what its device does.
    fn compiles_source(&self) -> bool;
    /// Registers a shader bundle's executor manifest with the display's device.
    fn register_shaders(&mut self, _manifest: &[u8]) -> Result<(), String> {
        Err(
            "this display's device takes no shader bundle; fix: give a bundle only where \
             the device compiles no source"
                .into(),
        )
    }
}

/// Runs `f`, turning a panic into its message. A refusal is shown here on standard
/// error; a panic, by the panic hook too.
pub(crate) fn caught<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let text = |p: &dyn std::any::Any| -> Option<String> {
        let text = p.downcast_ref::<String>().cloned();
        text.or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
    };
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Err(refusal)) => {
            eprintln!("the world stopped: {refusal}");
            Err(refusal)
        }
        Ok(done) => done,
        Err(p) => Err(text(&*p).unwrap_or_else(|| "a panic with no message".into())),
    }
}

/// What the world does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Rest: nothing runs until an event arrives.
    Wait,
    /// Another turn, paced by the display.
    Frame,
    /// Another turn after this long, or at an event.
    Sleep(Duration),
    Stop,
}

/// What holds of a world between turns.
#[derive(Default)]
struct On {
    /// A frame was drawn that did not reach the screen.
    owed: bool,
    covered: bool,
    minimised: bool,
    suspended: bool,
    closed: bool,
    /// The display's period, and the last size given, not yet followed.
    period: Duration,
    size: Option<([u32; 2], f64)>,
    /// When the turn began, if before it was given the time; what its wait for
    /// the display came to, and on the surface as configured when.
    start: Option<Duration>,
    acquired: Option<(Presented, u64)>,
}

impl On {
    fn visible(&self) -> bool {
        !(self.covered || self.minimised || self.suspended)
    }
}

/// What a window's loop hands what left the world, once a turn, after the ticks
/// it ran are confirmed: a sound device, say. It is made on the world's thread. A
/// closure that reads is one, which neither pauses nor writes anything.
pub trait Consume {
    /// Reads what it has not; returns a note the host reports.
    fn take(&mut self, sim: &Sim, unread: Unread<'_>) -> Option<String>;
    /// A committed player setting in thousandths, on attachment and on change.
    fn volume(&mut self, bus: u64, level: u16);
    /// The window left the foreground (true) or came back.
    fn suspend(&mut self, on: bool);
    /// What a held run writes with its other outputs, at its end.
    fn finish(&mut self) -> Option<String>;
    /// What wakes the loop when a thread of the consumer's has news; a consumer
    /// with none keeps no `wake`.
    fn wake_by(&mut self, wake: Wake) {
        let _ = wake;
    }
}

/// What wakes a world's loop from another thread: an [`Event::Serve`] on the
/// loop's own channel. It keeps no sender alive, so a loop whose window is gone
/// ends as it would, and waking it then does nothing.
#[derive(Clone, Debug)]
pub struct Wake(Weak<Sender<Event>>);

impl Wake {
    /// Wakes the loop that `events` reaches, while something else holds `events`.
    pub fn new(events: &Arc<Sender<Event>>) -> Wake {
        Wake(Arc::downgrade(events))
    }

    /// Wakes the loop; false when nothing is left to wake.
    pub fn wake(&self) -> bool {
        let events = self.0.upgrade();
        events.is_some_and(|e| e.send(Event::Serve).is_ok())
    }
}

impl<F: FnMut(&Sim, Unread<'_>)> Consume for F {
    fn take(&mut self, sim: &Sim, unread: Unread<'_>) -> Option<String> {
        self(sim, unread);
        None
    }
    fn volume(&mut self, _: u64, _: u16) {}
    fn suspend(&mut self, _: bool) {}
    fn finish(&mut self) -> Option<String> {
        None
    }
}

pub type Consumer = Box<dyn Consume>;

/// Produces plain-value surface records (e.g. JSON for Contract `exactSurface`)
/// on the world thread whenever observed state changes.
pub trait Surface: Send {
    fn record(&mut self, sim: &Sim, unread: Unread<'_>) -> Option<String>;
}

/// Shared single-slot handoff from the world thread to main (LLP 1187.000 A7).
pub(crate) type SurfaceSlot = Arc<std::sync::Mutex<Option<String>>>;

/// Slot and wake notification passed into the world thread.
pub(crate) type SurfaceWake = (SurfaceSlot, Box<dyn Fn() + Send + 'static>);

struct SurfaceBridge {
    reader: Reader,
    producer: Box<dyn Surface>,
    slot: SurfaceSlot,
    wake: Box<dyn Fn() + Send>,
}

/// A world: the session, which takes its devices' events under the game's
/// bindings, and where it presents. A repaint is owed from a frame that was not
/// presented until one is.
pub struct World {
    pub session: Session,
    pub display: Box<dyn Display>,
    /// Keep each frame's times (a bounded timing run).
    pub timing: bool,
    pub(crate) script: Option<VecDeque<(u64, Event)>>,
    /// Where each frame shown is kept, whole and encoded (`--frames`).
    pub frames: Option<Vec<u8>>,
    on: On,
    summary: Summary,
    consumer: Option<(Reader, Consumer)>,
    surface: Option<SurfaceBridge>,
    turned: Option<Turn>,
    /// Whether the game stated bindings, so the session takes device events.
    takes: bool,
    store: Option<DirectoryStore>,
    losses_without_frame: u8,
    #[doc(hidden)]
    pub seed: Option<Seed>,
}

impl World {
    /// The world `session` holds, with a view attached, shown on `display`: under
    /// `bindings`, or taking no device event when the game states none.
    /// Gives the world its game's shader bundle where the display's device compiles
    /// no source: the session checks the bundle's table against its registrations,
    /// the device registers the bundle's manifest, and only then does the session
    /// install the keys, which cannot fail; a refusal by either leaves both as they
    /// were. A device that compiles source keeps being sent text and needs none;
    /// one that does not and is given none is refused with the fix. Before the
    /// first frame, so before `arrive`.
    pub fn shaders(&mut self, bundle: Option<&[u8]>) -> Result<(), String> {
        if self.display.compiles_source() {
            return Ok(());
        }
        let bundle = bundle.ok_or(
            "this device runs only baked shaders and the game gave no shader bundle; fix: \
             build the game's bundle (gpu/census README, \"A game's shader bundle\") and give \
             it to Start::shaders",
        )?;
        let (keys, manifest) = exact_game_render_core::ShaderKeys::decode(bundle)?;
        let prepared = self.session.prepare_shader_keys(keys)?;
        self.display.register_shaders(manifest)?;
        self.session.commit_shader_keys(prepared);
        Ok(())
    }

    pub fn new(
        mut session: Session,
        bindings: Option<Bindings>,
        display: Box<dyn Display>,
    ) -> Result<Self, String> {
        let on = On {
            period: Duration::from_nanos(16_666_667),
            ..On::default()
        };
        let takes = bindings.is_some();
        if let Some(bindings) = bindings {
            if session.settings().bindings().is_none() {
                session.devices(bindings)?;
            }
        }
        let summary = Summary {
            display: display.describe(),
            ..Summary::default()
        };
        Ok(World {
            session,
            display,
            timing: false,
            script: None,
            frames: None,
            on,
            summary,
            consumer: None,
            surface: None,
            turned: None,
            takes,
            store: None,
            losses_without_frame: 0,
            seed: None,
        })
    }

    pub(crate) fn keeping(mut self, store: Option<DirectoryStore>) -> Self {
        self.store = store;
        self
    }

    /// Replaces the kept world, preserving committed settings (the durable store rule).
    /// Store operations run synchronously under this world's exclusive borrow.
    pub fn persist(&mut self) -> Result<(), String> {
        let Some(mut store) = self.store.take() else {
            return Ok(());
        };
        let done = (|| {
            let save = self.session.save()?;
            let previous = store.get(start::SAVE).map_err(|e| e.to_string())?;
            let settings = match &previous {
                Some(blob) => held::kept_parts(blob)?.1.to_vec(),
                None => self.session.settings().encode(),
            };
            let blob = held::envelope(&save, &settings);
            store.put(start::SAVE, &blob).map_err(|e| e.to_string())
        })();
        self.store = Some(store);
        done
    }

    /// Changes one bus volume and persists settings without changing the world.
    pub fn volume(&mut self, bus: u64, level: u16) -> Result<(), String> {
        let mut settings = self.session.settings();
        settings.set_volume(bus, level)?;
        self.persist_settings(Some(&settings))?;
        self.session.restore_volumes(settings);
        if let Some((_, consumer)) = &mut self.consumer {
            consumer.volume(bus, level);
        }
        Ok(())
    }

    /// Removes the kept world, preserving committed settings; refuses a failed write.
    pub fn forget(&mut self) -> Result<(), String> {
        self.persist_settings(None)
    }

    fn persist_settings(&mut self, next: Option<&PlayerSettings>) -> Result<(), String> {
        let Some(store) = &mut self.store else {
            return Ok(());
        };
        let previous = store.get(start::SAVE).map_err(|e| e.to_string())?;
        let (save, settings) = match &previous {
            Some(blob) => held::kept_parts(blob)?,
            None => (&[][..], &[][..]),
        };
        let blob = match next {
            Some(next) => held::envelope(save, &next.encode()),
            None if previous.is_some() => held::envelope(&[], settings),
            None => held::envelope(&[], &self.session.settings().encode()),
        };
        store.put(start::SAVE, &blob).map_err(|e| e.to_string())
    }

    /// The world with `seed`, and its session with the same mutation where the
    /// session makes it.
    #[doc(hidden)]
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    pub fn seeded(mut self, seed: Option<Seed>) -> Self {
        #[cfg(debug_assertions)]
        {
            use exact_game_session::Seed as S;
            let shared = match seed {
                Some(Seed::StampLate) => Some(S::StampLate),
                Some(Seed::FocusKeepsHeld) => Some(S::FocusKeepsHeld),
                Some(Seed::PointerRoundsAway) => Some(S::PointerRoundsAway),
                Some(Seed::ContactKeepsPress) => Some(S::ContactKeepsPress),
                _ => None,
            };
            self.session.seed = shared.or(self.session.seed);
            if seed == Some(Seed::UnstatedTakesInput) && !self.takes {
                let installed = self.session.devices(Bindings::new());
                self.takes = installed.is_ok();
            }
        }
        World { seed, ..self }
    }

    pub(crate) fn is(&self, seed: Seed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    /// The world the session holds.
    ///
    /// # Panics
    /// Once a panic poisoned the session.
    pub fn sim(&self) -> &Sim {
        self.session.sim().expect("a world, not poisoned")
    }

    /// Makes a reader of what leaves the world (LLP 1183.000 F2): each confirmed
    /// message and cue, once, as the browser's shell gives it.
    pub fn reader(&mut self) -> Reader {
        self.session.reader()
    }

    /// Installs what the loop hands each turn's deliveries to, as `reader`, which
    /// is its alone. A world given none makes no reader and keeps nothing.
    pub fn consume(&mut self, reader: Reader, mut consumer: Consumer) {
        for volume in self.session.volumes() {
            consumer.volume(volume.bus, volume.level);
        }
        self.consumer = Some((reader, consumer));
    }

    /// Attaches a surface-record producer writing into a coalescing single slot.
    pub(crate) fn attach_surface(
        &mut self,
        reader: Reader,
        producer: Box<dyn Surface>,
        slot: SurfaceSlot,
        wake: impl Fn() + Send + 'static,
    ) {
        self.surface = Some(SurfaceBridge {
            reader,
            producer,
            slot,
            wake: Box::new(wake),
        });
    }

    /// Hands the consumer, if there is one, what it has not read, and reports its note.
    pub(crate) fn serve(&mut self) -> Result<(), String> {
        if self.is(Seed::QueueAlways) && self.consumer.is_none() {
            self.session.reader();
        }
        if let Some((reader, consumer)) = &mut self.consumer {
            let mut note = None;
            self.session
                .take(reader, &mut |s, u| note = consumer.take(s, u))?;
            if let Some(note) = note {
                eprintln!("{note}");
            }
        }
        if let Some(bridge) = &mut self.surface {
            let mut produced = None;
            self.session.take(&bridge.reader, &mut |s, u| {
                produced = bridge.producer.record(s, u)
            })?;
            if let Some(json) = produced {
                let was_empty = {
                    let mut guard = bridge.slot.lock().unwrap_or_else(|e| e.into_inner());
                    let empty = guard.is_none();
                    *guard = Some(json);
                    empty
                };
                if was_empty {
                    (bridge.wake)();
                }
            }
        }
        Ok(())
    }

    /// What the consumer writes at the end of a held run.
    pub fn finish(&mut self) -> Option<String> {
        self.consumer.as_mut().and_then(|(_, c)| c.finish())
    }

    /// What the last turn's reading of the live clock did; none if it read none.
    pub fn turned(&self) -> Option<Turn> {
        self.turned
    }

    /// Hands `reader` what it has not read, in order.
    pub fn read(
        &mut self,
        reader: &Reader,
        f: &mut dyn FnMut(&Sim, Unread<'_>),
    ) -> Result<(), String> {
        Ok(self.session.take(reader, f)?)
    }

    /// The controls held down, each as the session last read them.
    pub fn held(&self) -> &[Held] {
        self.session.held()
    }

    /// Hands a device event to the session, which admits what it means at the
    /// next tick; a game that states no bindings is handed none. A pointer is in
    /// pixels of the view, at the view's scale.
    fn admit(&mut self, event: Event) -> Result<(), String> {
        if !self.takes {
            return Ok(());
        }
        let device = match event {
            Event::Captured(epoch, event) => {
                if epoch != self.session.device_epoch() {
                    return Ok(());
                }
                match event {
                    Capture::Lock(on) => DeviceEvent::PointerLock(on),
                    Capture::Motion(v) => DeviceEvent::Motion(v),
                    Capture::Wheel(v, d) => return Ok(self.session.wheel_pixels(v, d)?),
                }
            }
            Event::Key(code, down) => DeviceEvent::Key(code, down),
            Event::Button(button, down) => DeviceEvent::Button(button, down),
            Event::Pointer(at, phase) => {
                let scale = self.session.seat(VIEW)?.scale as f64;
                let ratio = [scale, 1.0][usize::from(self.is(Seed::PointerInPixels))];
                let (view, origin) = (VIEW, [0.0; 2]);
                DeviceEvent::Pointer(At {
                    view,
                    at,
                    origin,
                    ratio,
                    phase,
                })
            }
            Event::Motion(v) => DeviceEvent::Motion(v),
            Event::Wheel(v) => DeviceEvent::Wheel(v),
            Event::WheelPixels(v, distance) => {
                return Ok(self.session.wheel_pixels(v, distance)?)
            }
            Event::PointerLock(on) => DeviceEvent::PointerLock(on),
            Event::Focus(focused) => DeviceEvent::Focus(focused),
            Event::Pad(index, pad) => DeviceEvent::Pad(index, pad),
            Event::Rebind(bindings) => {
                self.session.rebind(bindings)?;
                return self.persist_settings(Some(&self.session.settings()));
            }
            _ => return Ok(()),
        };
        Ok(self.session.device(device)?)
    }

    /// Takes one event. Sizes are coalesced: the last before a turn or a pointer
    /// event applies, so a pointer is read at the scale that came before it.
    pub fn apply(&mut self, event: Event) -> Result<(), String> {
        let was_visible = self.on.visible();
        match event {
            Event::Size(pixels, scale) => {
                self.on.minimised = pixels.contains(&0);
                if !self.on.minimised {
                    self.on.size = Some((pixels, scale));
                }
            }
            Event::Visible(visible) => self.on.covered = !visible,
            Event::Period(period) => self.on.period = period,
            Event::Redraw => {}
            Event::Message(topic, payload) => {
                let tick = self.session.next_tick().unwrap_or(exact_game_core::Tick(0));
                self.session.input(exact_game_core::InputEvent {
                    at: tick,
                    player: exact_game_core::Player(0),
                    kind: exact_game_core::InputKind::Message(exact_game_core::Inbound {
                        topic,
                        payload,
                    }),
                })?;
                self.session.wake();
            }
            Event::Serve => self.serve()?,
            Event::Close => self.on.closed = true,
            Event::Suspend(on) => {
                self.on.suspended = on;
                if let Some((_, consumer)) = &mut self.consumer {
                    consumer.suspend(on);
                }
                self.session.stop();
                self.session.wake();
                if on && self.script.is_none() {
                    self.apply(Event::Focus(false))?;
                }
            }
            event => {
                let pointer = matches!(event, Event::Pointer(..));
                if pointer && !self.is(Seed::PointerBeforeSize) {
                    self.follow()?;
                }
                if !self.is(Seed::InputDropped) {
                    self.admit(event)?;
                }
            }
        }
        if self.on.visible() != was_visible {
            self.display.set_visible(self.on.visible())?;
        }
        Ok(())
    }

    /// Starts a live window with no physical control held, reconciling at its next tick.
    pub fn resume_live(&mut self) -> Result<(), String> {
        Ok(self.session.resume_live()?)
    }

    /// Follows the last size given: the view, then the surface.
    pub fn follow(&mut self) -> Result<(), String> {
        if let Some((pixels, scale)) = self.on.size.take() {
            let points = pixels.map(|v| (v as f64 / scale) as f32);
            let pixels = self.session.resize(VIEW, points, scale as f32)?;
            self.display.resize(pixels)?;
            self.on.owed = true;
        }
        Ok(())
    }

    /// Draws the view at `phase`: what the host made or retired, then the frame,
    /// in one submission. `inspect` sees the frame first, without what was made. A
    /// loss rebuilds the host and shows nothing. A refused frame takes nothing from
    /// the host.
    pub fn draw(
        &mut self,
        phase: f32,
        read: bool,
        inspect: &mut dyn FnMut(&Frame),
    ) -> Result<Shown, String> {
        if self.is(Seed::TakeBeforeCheck) {
            self.session.made();
        }
        let (mut frame, made) = self.session.frame(VIEW, phase)?;
        if made == 0 {
            inspect(&frame);
        } else {
            let commands = frame.commands.split_off(made);
            let bytes = std::mem::take(&mut frame.bytes);
            let drawn = Frame { commands, bytes };
            inspect(&drawn);
            frame.commands.extend(drawn.commands);
            frame.bytes = drawn.bytes;
        }
        if let Some(kept) = &mut self.frames {
            let encoded = exact_gpu_device::encode(&frame);
            kept.extend((encoded.len() as u32).to_le_bytes());
            kept.extend(encoded);
        }
        let shown = self.display.show_for(frame, read, Some(&self.session))?;
        self.observe(&shown, true)?;
        if let (Shown::Lost(generation), false) = (&shown, self.is(Seed::RebuildSkipped)) {
            self.session.rebuild(*generation)?;
        }
        Ok(shown)
    }

    /// Writes every record of `start` to the device before the first frame: a
    /// step of arrival and its upload at a time (LLP 1183.006 B7).
    pub fn arrive(&mut self) -> Result<(), String> {
        while !self.session.arrived() {
            self.session.advance(0)?;
            self.upload()?;
        }
        Ok(())
    }

    /// Submits the rows the last step of arrival wrote, which shows nothing, and
    /// keeps it with the frames kept. A loss rebuilds the host, and the rows kept
    /// are written again.
    fn upload(&mut self) -> Result<(), String> {
        let frame = self.session.upload()?;
        if let Some(kept) = &mut self.frames {
            let encoded = exact_gpu_device::encode(&frame);
            kept.extend((encoded.len() as u32).to_le_bytes());
            kept.extend(encoded);
        }
        if frame.commands.is_empty() {
            return Ok(());
        }
        let shown = self.display.show_for(frame, false, Some(&self.session))?;
        self.observe(&shown, false)?;
        if let (Shown::Lost(generation), false) = (&shown, self.is(Seed::RebuildSkipped)) {
            self.session.rebuild(*generation)?;
        }
        Ok(())
    }

    fn observe(&mut self, shown: &Shown, frame: bool) -> Result<(), String> {
        match shown {
            Shown::Lost(_) => {
                self.losses_without_frame = self.losses_without_frame.saturating_add(1);
                if self.losses_without_frame >= 5 {
                    return Err("the device was lost five times with no frame shown between; fix: restart the game".into());
                }
            }
            Shown::Done(_) if frame => self.losses_without_frame = 0,
            Shown::Done(_) | Shown::Again => {}
        }
        Ok(())
    }

    fn pending_input(&self) -> bool {
        self.script.as_ref().is_some_and(|s| !s.is_empty())
    }

    fn live(&mut self, now: u64) -> Result<Turn, String> {
        if !self.pending_input() {
            return Ok(self.session.live(now)?);
        }
        // A slow frame can span both edges of a tap. Split only where input
        // changes, keeping one clock reading and one presentation per turn.
        let (due, phase, _) = self.session.live_due(now)?;
        let mut script = self.script.take().unwrap();
        let mut remaining = due;
        while remaining > 0 {
            let at = self.sim().tick().0;
            while let Some((_, event)) = script.pop_front_if(|(tick, _)| *tick == at) {
                self.apply(event)?;
            }
            let step = script
                .front()
                .map_or(remaining, |(next, _)| remaining.min(next - at));
            self.session.advance(step)?;
            if self.sim().tick().0 - at != step {
                return Err(
                    "the game paused during timed input; fix: use --held to script a resume".into(),
                );
            }
            remaining -= step;
        }
        self.script = Some(script);
        Ok(self.session.live_turn(due, phase)?)
    }

    /// One turn: follow the size, run the ticks due at `now`, and draw if the view
    /// changed or a frame is owed, when the window can be seen. A world with nothing
    /// changing, no input and nothing owed that can be shown waits on events; a
    /// covered world that moves ticks at the game's rate and draws nothing.
    pub fn turn(&mut self, now: Duration) -> Result<Next, String> {
        if self.on.closed {
            return Ok(Next::Stop);
        }
        self.follow()?;
        self.turned = None;
        self.summary.turns += 1;
        if self.on.suspended {
            self.summary.idle += 1;
            return Ok(Next::Wait);
        }
        let always = self.is(Seed::AlwaysDraws);
        let seen = self.is(Seed::CoveredDraws);
        // A wait for the display that held nothing, or whose texture a configure
        // since discarded, owes the frame, drawn at the next; ticks run anyway. A
        // device lost there owes it too, and the draw recovers the device.
        let ready = self.display.ready()?;
        let stale = !self.is(Seed::StaleAcquire);
        let stale =
            stale && matches!(self.on.acquired, Some((_, at)) if at != self.display.configured());
        let acquired = self.on.acquired.take().map_or(Presented::Shown, |a| a.0);
        let failed = matches!(acquired, Presented::Again | Presented::Lost) || stale;
        self.on.owed |= failed || acquired == Presented::Device;
        let shows = seen || !(self.on.covered || self.on.minimised || !ready);
        let owed = always || (self.on.owed && shows);
        // A view that cannot be shown keeps the stamp of its last frame, so what it
        // wants says nothing of motion: a world at rest stays at rest until it can.
        let wants = shows && self.session.wants_frame(VIEW)?;
        let resting = self.session.clock().resting();
        if resting && !self.session.nudged() && !owed && !wants {
            self.summary.idle += 1;
            // A deferred replacement has no main-thread request to wake a resting view.
            if acquired == Presented::Again && !ready && !self.on.covered && !self.on.minimised {
                return Ok(Next::Sleep(self.on.period));
            }
            return Ok(Next::Wait);
        }
        let start = self.on.start.take().unwrap_or(now);
        let read = self.sim().tick().0;
        let started = Instant::now();
        if failed && self.is(Seed::TicksSkipped) {
            self.session.stop();
        }
        let turn = self.live(nanos(now))?;
        if failed && self.is(Seed::TicksTwice) {
            self.session.advance(turn.ticks)?;
        }
        self.turned = Some(turn);
        self.serve()?;
        // While `start` arrives a turn writes a step of it to the device and draws
        // nothing: a frame owed stays owed.
        let arriving = !self.session.arrived();
        if arriving {
            self.upload()?;
        }
        let draws = !arriving || self.is(Seed::DrawsArriving);
        let (due, phase, wants) = (turn.ticks, turn.phase, turn.draw);
        let (mut shown, mut encoded) = (None, Duration::ZERO);
        if draws && shows && !failed && (owed || wants) {
            shown = Some(self.draw(phase, false, &mut |_| encoded = started.elapsed())?);
        }
        let done = matches!(shown, Some(Shown::Done(_)));
        let assumed = self.is(Seed::PresentAssumed);
        self.on.owed = (self.on.owed || shown.is_some()) && !done && !assumed;
        if done && self.timing {
            let (ticks, encode) = ([read, self.sim().tick().0], encoded);
            let (read, presented) = (now, now);
            self.summary.times.push(Timed {
                start,
                read,
                presented,
                encode,
                ticks,
                phase,
                pixels: self.session.view(VIEW)?.size_pixels(),
            });
        }
        self.summary.frames += u64::from(done);
        self.summary.first = self.summary.first.or(done.then(Instant::now));
        self.summary.idle += u64::from(due == 0 && !done);
        let again = acquired == Presented::Again || matches!(shown, Some(Shown::Again));
        let owed = self.on.owed && shows && !self.is(Seed::RestsOwed);
        Ok(match shown {
            Some(Shown::Done(_) | Shown::Lost(_)) => Next::Frame,
            _ if again => Next::Sleep(self.on.period),
            _ if owed => Next::Frame,
            _ if always || !self.session.rest(wants || self.pending_input()) => {
                Next::Sleep(self.session.clock().until_next())
            }
            _ => {
                self.summary.resting += 1;
                Next::Wait
            }
        })
    }

    /// Runs turns on the machine's clock until a close, or until no sender is
    /// left; at rest it blocks on events. A panic or a refusal stops the world and
    /// is returned once, as its message.
    pub fn run(self, events: Receiver<Event>) -> Note {
        self.run_notifying(events, |_| {})
    }

    pub(crate) fn run_notifying(
        mut self,
        events: Receiver<Event>,
        request: impl FnMut((bool, u32)),
    ) -> Note {
        let note = self.run_loop(events, Instant::now(), request);
        if matches!(note, Note::Closed(_)) {
            if let Err(error) = self.persist() {
                return Note::Stopped(error);
            }
        }
        note
    }

    /// Runs turns as `run` does, reading the time and waiting for events by `time`.
    /// Before each turn it waits: at rest for an event, after a frame for the
    /// display, else as the last turn asked. It takes the events that came, and
    /// the acquire's outcome for the turn to use once; then the turn ticks,
    /// encodes and presents. A texture the turn did not present is given back
    /// before the next wait.
    ///
    /// The wait for the display paces when a frame is submitted, not when it is
    /// seen: the compositor shows a submitted frame at a refresh of its own. A
    /// first-in-first-out window's wait is its acquire, which returns when a
    /// texture leaves the screen at a refresh. A mailbox window's acquire does
    /// not wait, so a timer at the display's period comes first, and then the
    /// acquire. That costs latency: an input that arrives just after the timer
    /// starts is applied at once, but starts no turn until the deadline, nearly
    /// a period later than a mailbox submitted to at once would show it.
    ///
    /// An acquisition is the surface's as it was configured then. A size that
    /// came during the wait discards the texture held, so it is followed and
    /// the texture acquired again before input is read. A surface replaced
    /// after the acquire (a renewal the turn takes) is not drawn to by that
    /// turn: it ticks, owes the repaint, and the next turn acquires on the new
    /// surface before it reads input.
    pub fn run_by(&mut self, events: Receiver<Event>, time: impl Time) -> Note {
        self.run_loop(events, time, |_| {})
    }
    fn run_loop(
        &mut self,
        events: Receiver<Event>,
        mut time: impl Time,
        mut request: impl FnMut((bool, u32)),
    ) -> Note {
        let mut requested = (false, 0);
        let mut publish = |world: &Self| {
            let wanted = (world.session.wants_pointer(), world.session.device_epoch());
            if world.script.is_none() && wanted != requested {
                requested = wanted;
                request(wanted);
            }
        };
        let (mut timer, mut next) = (None::<Duration>, Next::Sleep(Duration::ZERO));
        loop {
            let turn = caught(|| {
                publish(self);
                let by_ticks = self.is(Seed::PacedByTicks);
                let period = [self.on.period, self.session.clock().period()][usize::from(by_ticks)];
                let unpaced = self.is(Seed::MailboxUnpaced);
                let paced = !by_ticks && (self.display.paced() || unpaced);
                let now = time.now();
                let until = match next {
                    Next::Stop => return Ok(false),
                    Next::Wait => None,
                    Next::Frame if paced => Some(now),
                    Next::Frame => {
                        let deadline = next_deadline(timer, now, period);
                        timer = Some(deadline);
                        Some(deadline)
                    }
                    Next::Sleep(wait) => Some(now.saturating_add(wait)),
                };
                let until = [until, Some(now)][usize::from(self.is(Seed::PollsAtRest))];
                let kept = self.is(Seed::IgnoresDisconnect);
                if !self.take(&events, &mut time, until, next == Next::Frame, &mut publish)?
                    && !kept
                {
                    return Ok(false);
                }
                let hidden = |on: &On| on.covered || on.minimised;
                let late = self.is(Seed::WaitsAfterEncode);
                let draws = next != Next::Wait || self.session.nudged() || self.on.owed;
                // A size that came during the wait discards the texture held: it is
                // followed, and the texture acquired again, before input is read.
                let mut acquires =
                    draws && !(self.on.closed || hidden(&self.on) || late || by_ticks);
                while std::mem::take(&mut acquires) {
                    self.follow()?;
                    let acquired = Some((self.display.acquire()?, self.display.configured()));
                    self.on.acquired = acquired.filter(|_| !self.is(Seed::OutcomeDropped));
                    if !self.take(
                        &events,
                        &mut time,
                        Some(Duration::ZERO),
                        false,
                        &mut publish,
                    )? && !kept
                    {
                        return Ok(false);
                    }
                    let stale = self.is(Seed::StaleAcquire);
                    acquires =
                        self.on.size.is_some() && !(self.on.closed || hidden(&self.on) || stale);
                }
                let frames = self.summary.times.len();
                next = self.turn(time.now())?;
                if let Some(timed) = self.summary.times.get_mut(frames) {
                    timed.presented = time.now();
                }
                self.on.start = (next == Next::Frame).then(|| time.now());
                if !self.is(Seed::HoldKept) {
                    self.display.release()?;
                }
                Ok(true)
            });
            match turn {
                Ok(true) => {}
                Ok(false) => return caught(|| self.close()).unwrap_or_else(Note::Stopped),
                Err(message) if !self.is(Seed::PanicKeepsTicking) => return Note::Stopped(message),
                Err(_) => {}
            }
        }
    }

    fn close(&mut self) -> Result<Note, String> {
        if let Some(script) = &self.script {
            if let Some((at, _)) = script.front() {
                return Err(format!(
                    "timing ended before input at tick {at}; fix: increase --seconds"
                ));
            }
            self.summary.script_hash = Some(self.session.hash()?);
        }
        self.summary.ticks = self.session.next_tick().map_or(0, |t| t.0);
        self.summary.period = self.on.period;
        Ok(Note::Closed(std::mem::take(&mut self.summary)))
    }

    /// Applies the events that come until `until` (none: until the first), then
    /// those already come; `keep` waits out `until` whatever comes. False when no
    /// sender is left; a close ends the wait.
    fn take(
        &mut self,
        events: &Receiver<Event>,
        time: &mut impl Time,
        until: Option<Duration>,
        keep: bool,
        publish: &mut impl FnMut(&Self),
    ) -> Result<bool, String> {
        #[cfg(all(test, debug_assertions))]
        let mut publish = |world: &Self| {
            if !world.is(Seed::SkipBatchDemand) {
                publish(world);
            }
        };
        let left =
            |time: &mut _| until.map_or(Duration::MAX, |at| at.saturating_sub(Time::now(time)));
        let mut wait = left(time);
        while !self.on.closed {
            match time.wait(events, wait) {
                Ok(event) => {
                    // The window still owns the surface and its lifetime.
                    if self.script.is_none()
                        || matches!(
                            event,
                            Event::Size(..)
                                | Event::Visible(_)
                                | Event::Period(_)
                                | Event::Redraw
                                | Event::Suspend(_)
                                | Event::Serve
                                | Event::Close
                        )
                    {
                        self.apply(event)?;
                    }
                    publish(self);
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Ok(false),
            }
            wait = [Duration::ZERO, left(time)][usize::from(keep)];
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::next_deadline;
    use std::time::Duration;

    #[test]
    fn timed_input_preserves_a_tap_inside_one_slow_frame() -> Result<(), String> {
        use crate::{live_world, Event, Next, Note, Options, Start};
        use exact_game_web_fixture::{Args, Drift, IDENTITY};

        let options = Options {
            title: "Drift",
            start: Start::<Drift>::new(
                IDENTITY,
                Args {
                    rest: true,
                    ..Args::default()
                },
            ),
            bindings: Some(exact_game_drift::bindings()),
            size: [320.0, 180.0],
        };
        let make = || live_world(&options, Box::new(()), options.size, 1.0, None);
        let key = |down| Event::Key("KeyD".into(), down);
        let mut reference = make()?;
        reference.session.advance(4)?;
        reference.apply(key(true))?;
        reference.session.advance(1)?;
        reference.apply(key(false))?;
        reference.session.advance(1)?;
        let expected = reference.session.hash()?;

        let run = |release, suspend| -> Result<_, String> {
            let mut world = make()?;
            world.script = Some([(4, key(true)), (release, key(false))].into());
            assert!(world.close().unwrap_err().contains("tick 4"));
            // A physical key arriving through the window must not steer the replay.
            let (send, events) = std::sync::mpsc::channel();
            send.send(Event::Key("KeyA".into(), true)).unwrap();
            world.take(
                &events,
                &mut std::time::Instant::now(),
                Some(Duration::ZERO),
                false,
                &mut |_| {},
            )?;
            for ms in [0, 17, 34, 51] {
                assert_ne!(world.turn(Duration::from_millis(ms))?, Next::Wait);
            }
            assert_eq!(world.sim().tick().0, 3);
            let mut end = Duration::from_millis(101);
            if suspend {
                // Stop between the press and release without inventing a focus loss.
                let at = Duration::from_millis(84);
                let away = Duration::from_secs(1);
                world.turn(at)?;
                world.apply(Event::Suspend(true))?;
                assert_eq!(world.turn(at + away)?, Next::Wait);
                world.apply(Event::Suspend(false))?;
                world.turn(at + away)?;
                assert!(world.held().contains(&crate::Held::Key("KeyD".into())));
                end += away;
            }
            world.turn(end)?;
            let Note::Closed(summary) = world.close()? else {
                unreachable!()
            };
            assert_eq!(summary.ticks, 6);
            Ok(summary.script_hash)
        };
        assert_eq!(run(5, false)?, Some(expected));
        assert_eq!(run(5, true)?, Some(expected));
        // Moving the release onto the press erases the tap.
        assert_ne!(run(4, false)?, Some(expected));
        Ok(())
    }

    #[test]
    fn timings_show_the_first_frame_at_each_drawable_size() -> Result<(), String> {
        use crate::{drawable_sizes, live_world, Event, Options, Start};
        use exact_game_web_fixture::{Args, Drift, IDENTITY};

        let options = Options {
            title: "Drift",
            start: Start::<Drift>::new(IDENTITY, Args::default()),
            bindings: None,
            size: [320.0, 180.0],
        };
        let mut world = live_world(&options, Box::new(()), options.size, 2.0, None)?;
        world.timing = true;
        world.turn(Duration::ZERO)?;
        world.apply(Event::Size([640, 360], 1.0))?;
        world.turn(Duration::from_millis(17))?;
        world.apply(Event::Size([800, 600], 2.0))?;
        world.turn(Duration::from_millis(34))?;
        assert_eq!(
            drawable_sizes(&world.summary.times),
            "drawable 640x360 pixels from frame 1\ndrawable 800x600 pixels from frame 3\n"
        );
        Ok(())
    }

    fn accepts_deadline(next: impl Fn(Option<Duration>, Duration, Duration) -> Duration) {
        let period = Duration::from_nanos(16_666_667);
        let previous = period;
        let now = Duration::from_millis(102);
        assert!(next(Some(previous), now, period) > now);
    }

    #[test]
    fn an_overdue_deadline_advances_to_a_future_period() {
        accepts_deadline(next_deadline);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn seeded_overdue_deadline_clamped_to_now_is_refused() {
        let seeded = |previous: Option<Duration>, now, period| {
            previous.map_or(now + period, |at| (at + period).max(now))
        };
        assert!(std::panic::catch_unwind(|| accepts_deadline(seeded)).is_err());
    }
}
