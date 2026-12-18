//! The native host (LLP 1183 D10, §8 S0 c): one world in a window.
//!
//! The window's event loop runs on the main thread and only forwards plain values
//! ([`Event`]) down a channel. A world thread owns the session (the `Sim`, the
//! `Renderer`, the view, the clock), the device and the surface; it waits for the display,
//! then admits input, ticks, encodes and presents, serially, and sends one
//! [`Note`] back when it ends. A
//! resize is a value like any other: the world applies the last size of a turn
//! between frames, so the frame in flight finishes on the old target, which is
//! destroyed by the next submission, in queue order.
//!
//! `--held` runs a script with no window and no clock, drawing offscreen, so an
//! agent or a check gets the same frames from every run of one script.
#![forbid(unsafe_code)]

#[cfg(all(
    not(feature = "wgpu"),
    not(any(target_os = "macos", target_os = "linux"))
))]
compile_error!("the native host needs a screen: enable its wgpu feature, or build for macOS or Linux, where a native screen serves");

#[cfg(all(any(target_os = "macos", target_os = "linux"), feature = "wgpu"))]
mod chosen;
mod display;
mod durable;
pub mod held;
#[cfg(target_os = "macos")]
pub mod metal;
#[cfg(debug_assertions)]
pub mod reload;
mod screens;
mod shelf;
mod start;
#[cfg(target_os = "linux")]
pub mod vulkan;
mod window;
mod world;

#[cfg(feature = "wgpu")]
pub use display::Wgpu;
pub use display::{shared, Executor, Gpu, Handed, Presented, Renewal, Screen, Shared, Surfaces};
pub use durable::{DirectorySeed, DirectoryStore};
pub use exact_game_input::Bindings;
pub use exact_game_session::{Clock, Reader, Renderer, Session};
pub use start::{default_store, Run, Start};
pub use window::Overlay;
pub use window::Side;
pub use world::{
    Capture, Consume, Consumer, Display, Event, Got, Held, Next, Note, Shown, Summary, Surface,
    Time, Timed, Wake,
};
pub use world::{World, VIEW};

use exact_game_core::Game;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

macro_rules! seeds {
    ($($seed:ident),* $(,)?) => {
        /// A mutation a check must refuse, kept as a test (LLP 1177.010 W1). It has
        /// an effect only in a development build, where `--seed <Name>` gives one.
        #[doc(hidden)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Seed {
            $($seed,)*
            #[cfg(all(test, debug_assertions))]
            DropRightRelease,
            #[cfg(all(test, debug_assertions))]
            SkipBatchDemand,
            #[cfg(all(test, debug_assertions))]
            ForgetContact,
        }

        impl Seed {
            fn named(name: &str) -> Option<Seed> {
                [$(Seed::$seed),*].into_iter().find(|s| format!("{s:?}") == name)
            }

            /// The session's seed of the same mutation, for those the session makes.
            #[cfg(debug_assertions)]
            pub(crate) fn shared(self) -> Option<exact_game_session::Seed> {
                use exact_game_session::Seed as S;
                Some(match self {
                    Seed::WallPhase => S::WallPhase,
                    Seed::TargetInPoints => S::TargetInPoints,
                    Seed::ResizeIgnoresScale => S::ResizeIgnoresScale,
                    Seed::LoadStartsOver => S::LoadStartsOver,
                    Seed::IdentityDropped => S::IdentityDropped,
                    Seed::LoadAnyIdentity => S::LoadAnyIdentity,
                    Seed::CapsTheSum => S::CapsTheSum,
                    Seed::ReadsGoBack => S::ReadsGoBack,
                    Seed::DigestUnchecked => S::DigestUnchecked,
                    Seed::ShowsArriving => S::ShowsArriving,
                    Seed::LayersNotReplayed => S::LayersNotReplayed,
                    Seed::OpensAtCopy => S::OpensAtCopy,
                    Seed::RebuildLeavesGateOpen => S::RebuildLeavesGateOpen,
                    _ => return None,
                })
            }
        }
    };
}

seeds! {
    WallPhase, TargetInPoints, ScreenshotFlipped, AlwaysDraws, StampLate, FocusKeepsHeld,
    PointerInPixels, ResizeIgnoresScale, RebuildSkipped, PanicKeepsTicking, LoadStartsOver,
    PresentAssumed, CoveredDraws, IdentityDropped, LoadAnyIdentity, CapsTheSum,
    ReadsGoBack, PausedEndsQuietly, PointerBeforeSize, PointerRoundsAway, FocusKeepsButtons,
    HoverDropped, IgnoresDisconnect, NoJoin, RecoveryGivesUp, PacedByTicks, TakeBeforeCheck,
    PollsAtRest, ContactKeepsPress, ResumeUnchecked, StaleOutcome, ReadbackDone, RenewsUnasked,
    RenewalFailureKept, RetiredKept, QueuedKept, ConstructionDrops, ClosesEarly, WaitsAfterEncode,
    BlitTransposed, HoldKept, OutcomeDropped, TicksTwice, TicksSkipped, HeldSkipsReady,
    InputDropped, MailboxUnpaced, AcquireLossStops, StaleAcquire, RestsOwed, QueueAlways,
    HeldMakesTwice, UnstatedTakesInput, PadsNotWritten, DecodesItself, DigestUnchecked, ShowsArriving,
    DrawsArriving, LayersNotReplayed, LoadsBare, OpensAtCopy, RebuildLeavesGateOpen,
}

/// What a game gives the host: its title, its start, its bindings and its view's
/// size in points. The command line adds the rest.
pub struct Options<G: Game> {
    pub title: &'static str,
    pub start: Start<G>,
    /// The game's statement of its bindings: none takes no device input, and
    /// `Some` of empty bindings takes pointer contacts and binds no action.
    pub bindings: Option<Bindings>,
    pub size: [f32; 2],
}

/// The command line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Command {
    pub held: bool,
    pub ticks: u64,
    pub input: Option<PathBuf>,
    pub screenshot: Option<PathBuf>,
    pub report: Option<PathBuf>,
    /// Each frame shown, whole and encoded as every host encodes it, a
    /// little-endian `u32` length before each: what a page's frames are compared with.
    pub frames: Option<PathBuf>,
    pub hash: bool,
    pub save: Option<PathBuf>,
    pub load: Option<PathBuf>,
    pub size: Option<[f32; 2]>,
    pub scale: Option<f32>,
    pub seconds: Option<f64>,
    pub offscreen: bool,
    /// A held run presented to a window.
    pub window: bool,
    #[doc(hidden)]
    pub seed: Option<Seed>,
    /// Development-only `O14` stdio reload controller (`LLP 1183.009`, `LLP 1229` D4 Slice 3).
    #[cfg(debug_assertions)]
    pub reload_stdio: bool,
    /// All ticks in a grouped inspection, including the final `ticks` target.
    #[cfg(debug_assertions)]
    pub capture_at: Vec<u64>,
}

const USAGE: &str = "fix: use --held [--window] [--ticks N] [--input FILE] [--screenshot PNG] [--report JSON] [--frames FILE] [--hash] [--save FILE] [--load FILE], --offscreen, --seconds T [--input FILE], --size WxH, --scale S";

impl Command {
    /// Reads the arguments after the program's name; refuses an unknown one.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Command, String> {
        let (mut c, mut args) = (Command::default(), args.into_iter());
        let mut ticks = None;
        while let Some(flag) = args.next() {
            let bad = || format!("{flag} needs a value it can read; {USAGE}");
            let mut value = || args.next().ok_or_else(bad);
            let number = |v: &str| {
                v.parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .ok_or_else(bad)
            };
            match flag.as_str() {
                "--held" => c.held = true,
                "--hash" => c.hash = true,
                "--offscreen" => c.offscreen = true,
                "--window" => c.window = true,
                "--seed" if cfg!(debug_assertions) => {
                    c.seed = Some(Seed::named(&value()?).ok_or_else(bad)?)
                }
                #[cfg(debug_assertions)]
                "--reload-stdio" => c.reload_stdio = true,
                #[cfg(debug_assertions)]
                "--capture-at" if c.capture_at.is_empty() => {
                    for tick in value()?.split(',') {
                        c.capture_at.push(tick.parse().map_err(|_| bad())?);
                    }
                }
                "--ticks" => ticks = Some(value()?.parse().map_err(|_| bad())?),
                "--input" => c.input = Some(value()?.into()),
                "--screenshot" => c.screenshot = Some(value()?.into()),
                "--report" => c.report = Some(value()?.into()),
                "--frames" => c.frames = Some(value()?.into()),
                "--save" => c.save = Some(value()?.into()),
                "--load" => c.load = Some(value()?.into()),
                "--scale" => c.scale = Some(number(&value()?)? as f32),
                "--seconds" => c.seconds = Some(number(&value()?)?),
                "--size" => {
                    let value = value()?;
                    let (w, h) = value.split_once('x').ok_or_else(bad)?;
                    c.size = Some([number(w)? as f32, number(h)? as f32]);
                }
                _ => return Err(format!("{flag} is not an option; {USAGE}")),
            }
        }
        #[cfg(debug_assertions)]
        if let Some(&last) = c.capture_at.last() {
            if ticks.is_some() || c.capture_at.windows(2).any(|w| w[0] >= w[1]) {
                return Err("--capture-at supplies all ticks; fix: omit --ticks and list distinct ticks in increasing order".into());
            }
            ticks = Some(last);
            if !c.held
                || !c.hash
                || c.screenshot.is_none()
                || c.window
                || c.reload_stdio
                || c.load.is_some()
                || c.save.is_some()
                || c.frames.is_some()
            {
                return Err("--capture-at is for grouped inspection; fix: use --held --hash --screenshot without a window, reload, save, load or frame recording".into());
            }
        }
        c.ticks = ticks.unwrap_or_default();
        let capture =
            ticks.is_some() || c.screenshot.is_some() || c.report.is_some() || c.frames.is_some();
        if (capture || c.hash || c.save.is_some() || c.load.is_some() || c.window) && !c.held {
            return Err(
                "capture needs a held clock; fix: add --held and omit --seconds and --offscreen"
                    .into(),
            );
        }
        if c.input.is_some() && !c.held && c.seconds.is_none() {
            return Err(
                "--input needs a run length; fix: use --held --ticks N or --seconds T".into(),
            );
        }
        #[cfg(debug_assertions)]
        if c.reload_stdio && !c.held && c.input.is_some() {
            return Err(
                "reload controls its own input; fix: omit --reload-stdio to time a script".into(),
            );
        }
        if c.held && (c.seconds.is_some() || c.offscreen) {
            return Err(
                "--seconds and --offscreen run a live clock; fix: drop them or --held".into(),
            );
        }
        Ok(c)
    }

    /// Whether the run makes a device: a held run that asks for no picture and
    /// has no window makes none.
    #[cfg(all(any(target_os = "macos", target_os = "linux"), feature = "wgpu"))]
    fn displays(&self) -> bool {
        !self.held || self.window || self.screenshot.is_some() || self.report.is_some()
    }
}

/// A Metal-only app can use the same entry as a development window.
/// An explicit bundle takes precedence over the app's own resource.
#[cfg(all(target_os = "macos", not(feature = "wgpu")))]
pub fn run<G: Game<Args: Send>>(mut options: Options<G>) -> ExitCode {
    if options.start.bundle().is_none() {
        let bundle = std::env::current_exe()
            .and_then(|exe| std::fs::read(exe.with_file_name("../Resources/game.shaders")));
        match bundle {
            Ok(bytes) => options.start = options.start.shaders(bytes),
            Err(e) => return ended(Err(format!(
                "cannot load Metal shaders ({e}); fix: supply Start::shaders or package Contents/Resources/game.shaders"
            ))),
        }
    }
    metal::run(options)
}

/// Runs a game in a window, offscreen, or held. On macOS and Linux a game
/// that gives its shader bundle draws on the native device if it admits the
/// game and accepts its target (LLP 1187 D1). Otherwise the game runs on wgpu.
/// The first line names the chosen screen and gives the cause of a fallback.
/// `run_with` selects a single executor.
#[cfg(feature = "wgpu")]
pub fn run<G: Game<Args: Send>>(options: Options<G>) -> ExitCode {
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    return run_with::<Wgpu, G>(options);
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let started = Instant::now();
        let command = Command::parse(std::env::args().skip(1));
        ended(command.and_then(|command| chosen::run(options, command, started)))
    }
}

/// Runs a game from the command line on executor `E`: in a window, offscreen, or
/// held.
pub fn run_with<E: Executor, G: Game<Args: Send>>(options: Options<G>) -> ExitCode {
    let started = Instant::now();
    let command = Command::parse(std::env::args().skip(1));
    ended(command.and_then(|command| run_command::<E, G>(options, command, started, None)))
}

/// Runs a game on executor `E` with a main-thread UI overlay (e.g. Exact Contract UI).
pub fn run_with_overlay<E: Executor, G: Game<Args: Send>>(
    options: Options<G>,
    overlay: Box<dyn Overlay>,
) -> ExitCode {
    let started = Instant::now();
    let command = Command::parse(std::env::args().skip(1));
    ended(command.and_then(|command| run_command::<E, G>(options, command, started, Some(overlay))))
}

/// Runs a game with a main-thread UI overlay on the platform's direct GPU screen
/// (Metal on macOS, Vulkan on Linux, or wgpu where enabled).
pub fn run_overlay<G: Game<Args: Send>>(
    options: Options<G>,
    overlay: Box<dyn Overlay>,
) -> ExitCode {
    #[cfg(target_os = "macos")]
    {
        metal::run_with_overlay(options, overlay)
    }
    #[cfg(target_os = "linux")]
    {
        vulkan::run_with_overlay(options, overlay)
    }
    #[cfg(all(feature = "wgpu", not(any(target_os = "macos", target_os = "linux"))))]
    {
        run_with_overlay::<Wgpu, G>(options, overlay)
    }
}

/// Runs `command` on executor `E`.
fn run_command<E: Executor, G: Game<Args: Send>>(
    options: Options<G>,
    command: Command,
    started: Instant,
    overlay: Option<Box<dyn Overlay>>,
) -> Result<(), String> {
    #[cfg(debug_assertions)]
    if command.reload_stdio {
        return reload::run_stdio::<E, G>(&options, &command);
    }
    match command {
        Command { held: true, .. } if !command.window => held::run_with::<E, G>(&options, &command)
            .and_then(|(mut world, drawn)| held::write(&command, &mut world, &drawn))
            .map(|out| print!("{out}")),
        Command {
            offscreen: true, ..
        } => offscreen::<E, G>(options, command, started),
        _ => window::main_with_overlay::<E, G>(options, command, started, overlay),
    }
}

/// A run's exit: a refusal is printed and fails.
fn ended(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if !error.is_empty() {
                eprintln!("{error}");
            }
            ExitCode::FAILURE
        }
    }
}

/// The world, live, on an offscreen target presented to at 60 Hz; it closes after
/// `--seconds`, or never.
fn offscreen<E: Executor, G: Game<Args: Send>>(
    options: Options<G>,
    command: Command,
    started: Instant,
) -> Result<(), String> {
    let make = |pixels| Ok(Box::new(E::offscreen(pixels)?) as Box<dyn Display>);
    offscreen_by(options, command, started, make)
}

/// Runs as `offscreen` does, on the target `make` makes on the world's thread.
fn offscreen_by<G: Game<Args: Send>>(
    options: Options<G>,
    command: Command,
    started: Instant,
    make: impl FnOnce([u32; 2]) -> Result<Box<dyn Display>, String> + Send + 'static,
) -> Result<(), String> {
    let ((events, rx), (notes, note)) = (mpsc::channel(), mpsc::channel());
    let events = std::sync::Arc::new(events);
    let wake = Some(Wake::new(&events));
    let tell = move |told: Told| {
        if !matches!(told, Ok(Note::PointerWanted(_) | Note::Surface)) {
            drop(notes.send(told.unwrap_or_else(Note::Stopped)));
        }
    };
    let make = move |pixels, _: Option<()>| make(pixels);
    let world = spawn_by::<G, ()>(options, &command, make, rx, wake, tell, None, None)?;
    let note = wait_offscreen(&events, &note, command.seconds);
    let _ = world.join();
    report(note.ok_or("the world ended without a note")?, started)
}

fn wait_offscreen(
    events: &mpsc::Sender<Event>,
    note: &Receiver<Note>,
    seconds: Option<f64>,
) -> Option<Note> {
    let wait = seconds.map_or(Duration::MAX, Duration::from_secs_f64);
    match note.recv_timeout(wait) {
        Ok(ended) => Some(ended),
        Err(mpsc::RecvTimeoutError::Disconnected) => None,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            let _ = events.send(Event::Close);
            note.recv().ok()
        }
    }
}

#[test]
fn a_refused_offscreen_run_ends_before_the_timer_requests_close() {
    let (events, rx) = mpsc::channel();
    let (notes, note) = mpsc::channel();
    let stopped = Note::Stopped("invalid script".into());
    notes.send(stopped.clone()).unwrap();
    assert_eq!(wait_offscreen(&events, &note, Some(0.0)), Some(stopped));
    assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));
}

fn drawable_sizes(times: &[Timed]) -> String {
    use std::fmt::Write;
    let mut sizes = String::new();
    let mut frame = 1;
    for run in times.chunk_by(|a, b| a.pixels == b.pixels) {
        let [width, height] = run[0].pixels;
        writeln!(sizes, "drawable {width}x{height} pixels from frame {frame}").unwrap();
        frame += run.len();
    }
    sizes
}

/// Prints what a live run measured. A world that stopped has said why already.
pub(crate) fn report(note: Note, started: Instant) -> Result<(), String> {
    let Note::Closed(summary) = note else {
        return Err(String::new());
    };
    if let Some(hash) = summary.script_hash {
        println!("script tick {}, hash {hash:016x}", summary.ticks);
    }
    if summary.turns == 0 {
        return Ok(());
    }
    let first = |at: Instant| (at - started).as_secs_f64() * 1e3;
    let (first, s) = (summary.first.map_or(f64::NAN, first), &summary);
    println!(
        "{}\nframes {}, the first {first:.1} ms after start; turns {}, idle {}, at rest {}; display period {:.3} ms",
        s.display, s.frames, s.turns, s.idle, s.resting, s.period.as_secs_f64() * 1e3
    );
    print!("{}", drawable_sizes(&s.times));
    let periods = |d: Duration| d.as_secs_f64() / summary.period.as_secs_f64();
    let names = [
        "turn start to present returned, periods",
        "input read to present returned, periods",
        "advance and encode, ms",
    ];
    for (span, name) in names.into_iter().enumerate() {
        let read = |t: &Timed| {
            [
                periods(t.presented - t.start),
                periods(t.presented - t.read),
                t.encode.as_secs_f64() * 1e3,
            ][span]
        };
        let mut all: Vec<f64> = summary.times.iter().map(read).collect();
        all.sort_by(f64::total_cmp);
        let at = |p: f64| all.get(((all.len().max(1) - 1) as f64 * p).round() as usize);
        let [low, median, high, p99, max] =
            [0.05, 0.5, 0.95, 0.99, 1.0].map(|p| at(p).copied().unwrap_or(f64::NAN));
        println!("{name}: 5% {low:.3}, median {median:.3}, 95% {high:.3}, 99% {p99:.3}, max {max:.3}, {} frames", all.len());
    }
    Ok(())
}

/// Starts the world thread. The display, the world and its device are made there,
/// once each; `tell` carries the world's notes to the window's thread. A start's
/// consumer is made there too, served by the world's loop, and woken by `wake`.
#[doc(hidden)]
#[cfg(feature = "wgpu")]
pub fn spawn<G: Game<Args: Send>>(
    options: Options<G>,
    command: &Command,
    display: impl FnOnce([u32; 2]) -> Result<Box<dyn Display>, String> + Send + 'static,
    events: Receiver<Event>,
    wake: Option<Wake>,
    tell: impl Fn(Note) + Send + 'static,
) -> Result<std::thread::JoinHandle<()>, String> {
    spawn_with::<Wgpu, G>(options, command, display, events, wake, tell)
}

/// Starts the world thread as `spawn` does, for a binary on executor `E`.
#[doc(hidden)]
pub fn spawn_with<E: Executor, G: Game<Args: Send>>(
    options: Options<G>,
    command: &Command,
    display: impl FnOnce([u32; 2]) -> Result<Box<dyn Display>, String> + Send + 'static,
    events: Receiver<Event>,
    wake: Option<Wake>,
    tell: impl Fn(Note) + Send + 'static,
) -> Result<std::thread::JoinHandle<()>, String> {
    let display = move |pixels, _: Option<()>| display(pixels);
    let tell = move |told: Told| tell(told.unwrap_or_else(Note::Stopped));
    spawn_by::<G, ()>(options, command, display, events, wake, tell, None, None)
}

/// A world thread that made its screen before its world. The default entry
/// uses it on platforms where the binary holds both screens.
#[cfg(all(any(target_os = "macos", target_os = "linux"), feature = "wgpu"))]
pub(crate) type Early<S> = chosen::Early<S>;
#[cfg(not(all(any(target_os = "macos", target_os = "linux"), feature = "wgpu")))]
pub(crate) type Early<S> = (std::convert::Infallible, std::marker::PhantomData<S>);

fn live_world<G: Game>(
    options: &Options<G>,
    display: Box<dyn Display>,
    points: [f32; 2],
    scale: f32,
    seed: Option<Seed>,
) -> Result<World, String> {
    let mut session = options.start.session(seed)?;
    let restored = options
        .start
        .restore(&mut session, options.bindings.clone())?;
    if let Some(reason) = &restored.refusal {
        eprintln!("{reason}");
    }
    session.attach(VIEW, points, scale)?;
    let mut world = World::new(session, restored.bindings, display)?
        .keeping(restored.store)
        .seeded(seed);
    world.shaders(options.start.bundle())?;
    world.arrive()?;
    world.resume_live()?;
    Ok(world)
}

/// What a world's thread tells when it ends: its note, or the refusal of a
/// start whose world never ran (its display, its session, its shaders).
pub(crate) type Told = Result<Note, String>;

/// Starts the world thread as `spawn` does, or gives the world to the thread
/// `early` started, whose display is made with what that thread made first.
/// The display is made before the session, and from the session on nothing
/// falls to another screen: a refusal there is told as the start's.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_by<G: Game<Args: Send>, S: 'static>(
    options: Options<G>,
    command: &Command,
    display: impl FnOnce([u32; 2], Option<S>) -> Result<Box<dyn Display>, String> + Send + 'static,
    events: Receiver<Event>,
    wake: Option<Wake>,
    tell: impl Fn(Told) + Send + 'static,
    early: Option<Early<S>>,
    surface: Option<world::SurfaceWake>,
) -> Result<std::thread::JoinHandle<()>, String> {
    let (points, scale) = (
        command.size.unwrap_or(options.size),
        command.scale.unwrap_or(1.0),
    );
    let (seed, timing, command) = (command.seed, command.seconds.is_some(), command.clone());
    // The display's size is validated on the caller's thread before transferring
    // any window surface onto the world thread.
    let pixels = start::sized(seed).pixels(points, scale)?;
    let body = move |first: Option<S>| {
        let ran = std::cell::Cell::new(false);
        let note = world::caught(|| {
            let twice = cfg!(debug_assertions) && seed == Some(Seed::HeldMakesTwice);
            let made = twice.then(|| options.start.session(seed)).transpose()?;
            let display = display(pixels, first)?;
            drop(made);
            if command.held {
                let (window, time) = (Some((display, &events)), &mut Instant::now());
                // The window's display is the one given.
                let none = &mut |_| Err("a held run in a window made a display".to_string());
                let (mut world, drawn) = held::run_on_by(&options, &command, window, time, none)?;
                print!("{}", held::write(&command, &mut world, &drawn)?);
                return Ok(Note::Closed(Summary::default()));
            }
            let script = if let Some(path) = command.input.as_deref() {
                if options.start.keeps_saves() {
                    return Err("a timed script could overwrite a persistent save; fix: use a start without a store".into());
                }
                Some(held::timed_input(held::read_script(path)?)?)
            } else {
                None
            };
            let mut world = live_world(&options, display, points, scale, seed)?;
            if script.is_some() {
                let [width, height] = points;
                println!("script view --size {width}x{height} --scale {scale}");
            }
            world.script = script;
            if let Some(make) = options.start.consumes() {
                let reader = world.reader();
                let mut consumer = world.session.read(|_| make(Run::Live, reader.clone()))?;
                if let Some(wake) = wake {
                    consumer.wake_by(wake);
                }
                world.consume(reader, consumer);
            }
            if let (Some(make_surface), Some((slot, notify))) = (options.start.surfaces(), surface)
            {
                let reader = world.reader();
                let producer = make_surface();
                world.attach_surface(reader, producer, slot, notify);
                // Push initial snapshot so the overlay renders immediately on first frame.
                world.serve()?;
            }
            world.timing = timing;
            ran.set(true);
            Ok(world.run_notifying(events, |on| tell(Ok(Note::PointerWanted(on)))))
        });
        tell(match note {
            Err(refusal) if !ran.get() => Err(refusal),
            note => Ok(note.unwrap_or_else(Note::Stopped)),
        });
    };
    let thread = match early {
        #[cfg(all(any(target_os = "macos", target_os = "linux"), feature = "wgpu"))]
        Some(early) => Ok(early.run(Box::new(move |first| body(Some(first))))),
        #[cfg(not(all(any(target_os = "macos", target_os = "linux"), feature = "wgpu")))]
        Some((never, _)) => match never {},
        None => std::thread::Builder::new()
            .name("world".into())
            .spawn(move || body(None)),
    };
    thread.map_err(|e| format!("no world thread: {e}; fix: free a thread"))
}
