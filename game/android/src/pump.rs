//! The frame thread's carrier from the shell's crossing to the mount (LLP 1183.014
//! N4, N5, N6, N8).
//!
//! What the crossing hands over goes to the mount in the order it happened: a
//! batch's lifecycle edges are placed among its inputs by their input-clock
//! stamps. The shell stamps each edge on both clocks, the input clock to order
//! it and the wall clock for what it does, such as a save; inputs and focus
//! records carry the input clock's stamp. The input clock does not run in deep
//! sleep and the wall clock does, so only the input clock orders them. A start
//! precedes the focus it brings and the inputs after it, and a start, a stop or
//! an end follows the focus loss and the inputs before it, which reach the
//! mount first. The end goes after every input. The mount takes the queue in
//! order as it has room. Further inputs wait in the bounded adapter, which
//! refuses and counts presses when full and keeps room for releases.
//!
//! Focus loss, stop and end drop and count samples the world has no room
//! for so that saving never waits for a display tick. A controller removal
//! for a pad the mount has seen survives a stop. It lets focus loss use its
//! reserved slot and retries before the next ordinary input. A view's new
//! facts and a pressure level do not wait for the inputs the adapter holds.
//!
//! The shell's wake asks the mount's next turn not to wait: a turn that armed
//! its wake after the shell's signal still sees the request, so a window's end
//! the frame thread did not see before its turn ends that turn's wait at once.
//!
//! The shell's window stays here until the mount has released the lease it was
//! given: the mount detaches the surface and drops its lease, and only then is the
//! shell's window dropped, which answers the holder waiting in `surfaceDestroyed`.

use crate::hosted::{host_facts, posted};
use crate::input::AndroidInputAdapter;
use crate::pressure::PressureTracker;
use exact_android_shell::{
    Batch, FrameHandle, Input, KeySample, Lifecycle, PointerSample, StampedLifecycle, Window,
};
use exact_game_host::{HostTime, Level, Next, Refusal, ViewFacts, WallTime, MAX_INPUTS};
use exact_game_hosted::DeviceEvent;
use exact_game_mount::{
    FrameHost, Handle, Mount, NoticeWake, Posted, Reading, Turn, Unsent, UnsentKind, WindowId,
};
use exact_game_session::Pad;
use exact_gpu_device::{Device, Presentation, SubmissionId};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;

/// A turn's bound, and a window end's wait (B2).
pub const BOUND: Duration = Duration::from_secs(1);

/// Notices posted between two turns: the mount's queue holds twice the
/// world's inputs, and the mount takes every notice each turn.
const NOTICES: usize = 2 * MAX_INPUTS;

/// How long the frame thread waits, while inputs wait here, for a turn
/// whose mount names no deadline.
const RETRY: Duration = Duration::from_millis(2);

/// The mount's window: the shell window's owner, shared, and a mark set when
/// the mount drops it.
pub struct Lease<W> {
    owner: W,
    released: Arc<AtomicBool>,
}

impl<W> Lease<W> {
    pub fn owner(&self) -> &W {
        &self.owner
    }
}

impl<W> Drop for Lease<W> {
    fn drop(&mut self) {
        self.released.store(true, Ordering::Release);
    }
}

struct Held<W: Send + 'static> {
    shell: Window<W>,
    id: WindowId,
    released: Arc<AtomicBool>,
    ending: bool,
}

/// What a batch did that the product acts on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pumped {
    /// The Activity ended: the mount will be told to save and unmount once
    /// everything before the end has reached it.
    pub ended: bool,
    /// Edges the crossing refused; the mount ends and a new crossing is made.
    pub overflow: usize,
}

impl Pumped {
    /// Refuses a batch whose crossing dropped lifecycle edges.
    pub fn refuse_overflow(&self) -> Result<(), Refusal> {
        if self.overflow == 0 {
            return Ok(());
        }
        Err(Refusal(
            "the shell refused lifecycle edges; fix: end the Activity and open a new one".into(),
        ))
    }
}

/// What the display did with the first picture the mount gave it that it did
/// not skip, which the launch reports as its readiness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pictured {
    /// The display said it showed a picture, and when.
    Presented,
    /// The display took a picture's present and gave no time for it
    /// (`NotReported`, as where the platform reports no presentation times, or
    /// a receipt that expired): the picture was queued, and is not known to
    /// have been shown.
    Queued,
}

/// The earliest submission whose picture the display did not skip, and what it
/// said of it.
pub type FirstPicture = Option<(SubmissionId, Pictured)>;

impl Pictured {
    /// What the display said of one present; none for a skipped one.
    fn of(outcome: &Presentation) -> Option<Self> {
        match outcome {
            Presentation::Presented { .. } => Some(Self::Presented),
            Presentation::NotReported => Some(Self::Queued),
            Presentation::PresentSkipped => None,
        }
    }

    /// Keeps in `first` the earliest submission a reading says the display
    /// took, whatever order the readings of one turn come in.
    pub fn latch(first: &mut FirstPicture, reading: &Reading) {
        let Reading::Picture { id, outcome, .. } = reading else {
            return;
        };
        let Some(pictured) = Self::of(outcome) else {
            return;
        };
        if first.is_none_or(|(earliest, _)| id.0 < earliest.0) {
            *first = Some((*id, pictured));
        }
    }

    /// What the earliest picture the display took among `readings` was.
    pub fn first<'a>(readings: impl IntoIterator<Item = &'a Reading>) -> Option<Self> {
        let mut first = None;
        for reading in readings {
            Self::latch(&mut first, reading);
        }
        first.map(|(_, pictured)| pictured)
    }

    /// The first picture, once no picture submitted before it is unsettled:
    /// `unsettled` is the earliest the mount still holds
    /// (`Mount::unsettled_picture`). Until then an earlier one may still be
    /// taken, and be the first.
    pub fn settled(first: FirstPicture, unsettled: Option<SubmissionId>) -> Option<Self> {
        let (id, pictured) = first?;
        unsettled
            .is_none_or(|earliest| earliest.0 > id.0)
            .then_some(pictured)
    }
}

/// A frame host that keeps the first picture its readings name
/// ([`Pictured::latch`]), which `Pump::drive` reports once every picture
/// before it has settled.
pub trait Pictures {
    /// The first picture ([`Pictured::settled`]), given the earliest picture
    /// the mount has not settled.
    fn first_picture(&self, unsettled: Option<SubmissionId>) -> Option<Pictured>;
}

/// One thing for the mount, in the order it happened.
enum Out {
    Size(WindowId, ViewFacts),
    Start(WallTime),
    Stop(WallTime),
    Pressure(Level, Level),
    Input(Posted<DeviceEvent>),
    Destroy(WallTime),
}

/// Carries each drained batch to the mount's handle: the window and its facts
/// at once, then the lifecycle's edges and the inputs in the order they happened.
pub struct Pump<W: Send + Clone + 'static> {
    input: AndroidInputAdapter,
    pressure: PressureTracker,
    held: Vec<Held<W>>,
    next: u64,
    outbox: VecDeque<Out>,
    /// Only a pad whose sample reached the mount can owe a deferred removal.
    pads: BTreeSet<u32>,
    removals: VecDeque<Posted<DeviceEvent>>,
    /// Notices posted since the last turn.
    posted: usize,
    /// The mount was told to stop and not to start since.
    stopped: bool,
    /// Focus losses, stops and ends still waiting in `outbox` for a save.
    saves: usize,
    /// The Activity's end is queued; nothing after it is taken.
    destroyed: bool,
    dropped: u64,
    /// Set by every wake of the shell since the frame thread last cleared it.
    woken: Arc<AtomicBool>,
}

impl<W: Send + Clone + 'static> Pump<W> {
    /// `api_level` chooses the memory trim mapping (N8).
    pub fn new(api_level: u32) -> Self {
        Self {
            input: AndroidInputAdapter::new(1.0),
            pressure: PressureTracker::new(api_level),
            held: Vec::new(),
            next: 0,
            outbox: VecDeque::new(),
            pads: BTreeSet::new(),
            removals: VecDeque::new(),
            posted: 0,
            stopped: false,
            saves: 0,
            destroyed: false,
            dropped: 0,
            woken: Arc::new(AtomicBool::new(false)),
        }
    }

    /// A pump for a world restored from a save, whose focus it does not know:
    /// the first focus the platform reports reaches the world.
    pub fn restoring(mut self) -> Self {
        self.input.forget_world_focus();
        self
    }

    /// Registers the shell's wake ([`Self::shell_wake`]) for this thread, the
    /// frame thread.
    pub fn register_wake(&self, frame: &FrameHandle<W>, wake: NoticeWake) {
        frame.register_wake(self.shell_wake(wake));
    }

    /// The shell's wake for the calling thread, the frame thread: it marks this
    /// pump woken, asks the mount's next turn not to wait, which also ends an
    /// executor's wait for the display, and unparks the frame thread.
    ///
    /// The request is `replies_ready`, which latches until a turn takes it
    /// after arming its wake. A bare signal made after `settle` read the
    /// shell's window ends and before the turn armed its wake would be counted
    /// by the arm, and the turn would wait out its bound for a display that
    /// gives no update.
    pub fn shell_wake(&self, wake: NoticeWake) -> Arc<dyn Fn() + Send + Sync> {
        let (woken, thread) = (self.woken.clone(), std::thread::current());
        Arc::new(move || {
            woken.store(true, Ordering::SeqCst);
            wake.replies_ready();
            thread.unpark();
        })
    }

    /// Clears the wake's mark before the frame thread drains the crossing.
    pub fn clear_wake(&self) {
        self.woken.store(false, Ordering::SeqCst);
    }

    /// Parks the frame thread unless the shell woke it since the mark was cleared.
    pub fn park(&self) {
        if !self.woken.load(Ordering::SeqCst) {
            std::thread::park();
        }
    }

    /// The windows this pump still holds for their holders.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// Inputs and edges taken and not yet given to the mount, here and in the
    /// adapter.
    pub fn waiting(&self) -> usize {
        self.outbox.len() + self.input.waiting() + self.removals.len()
    }

    /// Presses the adapter refused: unfocused, or with no room while inputs
    /// waited for the world's.
    pub fn refused_presses(&self) -> u64 {
        self.input.dropped_downs
    }

    /// Inputs dropped because the world had no room for them and no turn
    /// would make it before the mount took what follows them: the mount was
    /// stopped or had no window, or a save waited behind them.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Takes the launch window out of `batch`, for `Launch::window` and
    /// `Launch::facts`; none until the shell has handed a window over. Take the
    /// rest of the batch with `take`, and `flush` once the mount is open.
    pub fn opening(
        &mut self,
        batch: &mut Batch<W>,
    ) -> Result<Option<(Lease<W>, ViewFacts, WallTime)>, Refusal> {
        if self.next != 0 {
            return Err(Refusal("the mount is open; apply the batch to it".into()));
        }
        Ok(self
            .lease(batch)?
            .map(|(_, lease, facts, at)| (lease, facts, at)))
    }

    /// Takes a batch and gives the mount what it has room for (`take`, `flush`).
    pub fn apply(
        &mut self,
        batch: Batch<W>,
        handle: &mut Handle<DeviceEvent, Lease<W>>,
    ) -> Result<Pumped, Refusal> {
        let (window, pumped) = self.taking(batch)?;
        if let Some((id, lease, facts, at)) = window {
            handle
                .window(id, lease, facts, at)
                .map_err(|Unsent { why, .. }| why)?;
        }
        self.flush(handle)?;
        Ok(pumped)
    }

    /// Takes a batch before the mount opens. Its window, if any, is refused:
    /// only `opening` takes one then.
    pub fn take(&mut self, batch: Batch<W>) -> Result<Pumped, Refusal> {
        let (window, pumped) = self.taking(batch)?;
        if window.is_some() {
            return Err(Refusal("open the mount on the first window".into()));
        }
        Ok(pumped)
    }

    #[allow(clippy::type_complexity)]
    fn taking(
        &mut self,
        mut batch: Batch<W>,
    ) -> Result<(Option<(WindowId, Lease<W>, ViewFacts, WallTime)>, Pumped), Refusal> {
        let mut pumped = Pumped {
            overflow: batch.lifecycle_overflow,
            ended: self.destroyed,
        };
        if self.destroyed {
            return Ok((None, pumped));
        }
        let window = self.lease(&mut batch)?;
        if let Some((shell_id, derived)) =
            batch.facts.and_then(|(id, raw)| Some((id, raw.derive()?)))
        {
            if let Some(held) = self.held.iter().find(|held| held.shell.id() == shell_id) {
                self.input.set_density(derived.density);
                self.outbox
                    .push_back(Out::Size(held.id, host_facts(derived)));
            }
        }
        // An edge goes before each input stamped after it on the input clock:
        // at one stamp, a start before the gain it brings and a stop after the
        // loss it follows. The end goes after every input.
        let mut edges = batch.lifecycle.into_iter().peekable();
        for input in batch.inputs {
            let (at, loss) = match input {
                Input::Focus { focused, at_ns, .. } => (at_ns, !focused),
                Input::Key(KeySample { at_ns, .. })
                | Input::Pointer(PointerSample { at_ns, .. })
                | Input::PadButton(exact_android_shell::PadButtonSample { at_ns, .. })
                | Input::PadAxis(exact_android_shell::PadAxisSample { at_ns, .. })
                | Input::PadRemoved { at_ns, .. }
                | Input::Cancel { at_ns } => (at_ns, false),
            };
            while let Some(edge) = edges.next_if(|edge| {
                edge.edge != Lifecycle::Destroy
                    && (edge.input_ns < at || (!loss && edge.input_ns == at))
            }) {
                self.edge(edge);
            }
            self.input.on_shell_input(input);
            if loss {
                self.inputs_out();
            }
        }
        for edge in edges {
            self.edge(edge);
        }
        pumped.ended = self.destroyed;
        Ok((window, pumped))
    }

    /// Moves the adapter's admitted events behind what is queued; a gain the
    /// adapter held back for room follows them. Called when nothing waits in
    /// the queue, on focus loss and before a start, stop or end.
    fn inputs_out(&mut self) {
        if self.destroyed {
            return;
        }
        loop {
            let drained = self.input.drain();
            let more = self.input.has_pending();
            for event in drained {
                let input = posted(event);
                if matches!(input, Posted::Focus { focused: false, .. }) {
                    self.saves += 1;
                }
                self.outbox.push_back(Out::Input(input));
            }
            if !more {
                return;
            }
        }
    }

    /// Queues an edge. A start, a stop or an end follows every input taken
    /// before it: an input before a start reaches the stopped world, which
    /// releases it. A pressure level does not wait for inputs the adapter
    /// still holds: levels say nothing of input. An input the world has no
    /// room for is dropped, not waited for, while the world is stopped or a
    /// stop or an end waits behind it (`flush`), so a start after a stop does
    /// not wait for a tick either.
    fn edge(&mut self, edge: StampedLifecycle) {
        if self.destroyed {
            return;
        }
        let at = WallTime(edge.at_ns);
        let levels = match edge.edge {
            Lifecycle::Start => {
                self.inputs_out();
                self.outbox.push_back(Out::Start(at));
                Some(self.pressure.on_start())
            }
            Lifecycle::Stop => {
                self.inputs_out();
                self.outbox.push_back(Out::Stop(at));
                self.saves += 1;
                None
            }
            Lifecycle::Destroy => {
                self.inputs_out();
                self.outbox.push_back(Out::Destroy(at));
                self.destroyed = true;
                self.saves += 1;
                None
            }
            Lifecycle::TrimMemory(level) => Some(self.pressure.on_trim(level)),
            Lifecycle::Thermal(status) => Some(self.pressure.on_thermal(status)),
            // Focus reaches the world as the crossing's derived focus records.
            Lifecycle::Pause | Lifecycle::Resume | Lifecycle::WindowFocus(_) => None,
        };
        if let Some((memory, thermal)) = levels {
            self.outbox.push_back(Out::Pressure(memory, thermal));
        }
    }

    /// Whether the mount can take no frame, and so free no room for input:
    /// it was stopped, or it has no window that is not ending.
    fn idle(&self) -> bool {
        self.stopped || self.held.iter().all(|held| held.ending)
    }

    /// Offers deferred controller removals first, then the outbox and adapter.
    /// When the mount is idle or a save waits, drop and count other inputs
    /// the world cannot take. Each save releases the affected controls.
    pub fn flush(&mut self, handle: &mut Handle<DeviceEvent, Lease<W>>) -> Result<(), Refusal> {
        // Only a tick can free ordinary slots. Retry removals before any new
        // sample can reuse a device ID, allowing focus loss its reserved slot.
        while self.posted < NOTICES {
            let Some(removal) = self.removals.pop_front() else {
                break;
            };
            if let Err(unsent) = handle.input(removal) {
                self.removals.push_front(unsent.value);
                break;
            }
            self.posted += 1;
        }
        while self.posted < NOTICES {
            if self.outbox.is_empty() {
                self.inputs_out();
            }
            let Some(out) = self.outbox.pop_front() else {
                return Ok(());
            };
            match out {
                Out::Input(
                    value @ Posted::Device {
                        event: DeviceEvent::Pad(id, Pad::Left),
                        ..
                    },
                ) => {
                    if !self.pads.remove(&id) {
                        continue;
                    }
                    if let Err(unsent) = handle.input(value) {
                        self.removals.push_back(unsent.value);
                        continue;
                    }
                }
                Out::Input(value) => {
                    // A restored queue may already hold the reserved loss.
                    // Only a later save can supersede this one while active.
                    let loss = usize::from(matches!(value, Posted::Focus { focused: false, .. }));
                    let pad = match value {
                        Posted::Device {
                            event: DeviceEvent::Pad(id, _),
                            ..
                        } => Some(id),
                        _ => None,
                    };
                    if let Err(Unsent { value, .. }) = handle.input(value) {
                        if !self.idle() && self.saves == loss {
                            self.outbox.push_front(Out::Input(value));
                            return Ok(());
                        }
                        // A gain the world never saw leaves its focus unknown.
                        if matches!(value, Posted::Focus { focused: true, .. }) {
                            self.input.forget_world_focus();
                        }
                        self.dropped += 1;
                    } else if let Some(id) = pad {
                        self.pads.insert(id);
                    }
                    self.saves -= loss;
                }
                Out::Size(id, facts) => handle.size(id, facts)?,
                Out::Start(at) => {
                    handle.start(at)?;
                    self.stopped = false;
                }
                Out::Stop(at) => {
                    self.saves -= 1;
                    handle.stop(at)?;
                    self.stopped = true;
                }
                Out::Pressure(memory, thermal) => handle.pressure(memory, thermal)?,
                Out::Destroy(at) => {
                    self.saves = 0;
                    handle.unmount(at, true)?;
                    self.outbox.clear();
                    self.removals.clear();
                }
            }
            self.posted += 1;
        }
        Ok(())
    }

    /// The batch's new window under a lease of its owner, with its first facts,
    /// which travel in the batch that hands it over. The shell's window is held
    /// here until the lease is released.
    #[allow(clippy::type_complexity)]
    fn lease(
        &mut self,
        batch: &mut Batch<W>,
    ) -> Result<Option<(WindowId, Lease<W>, ViewFacts, WallTime)>, Refusal> {
        let Some(shell) = batch.window.take() else {
            return Ok(None);
        };
        let facts = batch
            .facts
            .take_if(|(id, _)| *id == shell.id())
            .and_then(|(_, raw)| raw.derive())
            .ok_or_else(|| Refusal("the shell's window came without its facts".into()))?;
        let at = WallTime(shell.opened_at_ns());
        self.next += 1;
        let id = WindowId(self.next);
        let released = Arc::new(AtomicBool::new(false));
        let lease = Lease {
            owner: shell.owner().clone(),
            released: released.clone(),
        };
        self.input.set_density(facts.density);
        self.held.push(Held {
            shell,
            id,
            released,
            ending: false,
        });
        Ok(Some((id, lease, host_facts(facts), at)))
    }

    /// Asks the mount to end each window whose holder ended it, and releases to
    /// its holder each one the mount no longer holds. Call after every turn;
    /// it answers whether it asked for an end.
    pub fn settle(&mut self, handle: &Handle<DeviceEvent, Lease<W>>) -> Result<bool, Refusal> {
        self.posted = 0;
        let mut asked = false;
        for held in &mut self.held {
            if held.shell.end_requested() && !held.ending {
                let at = held.shell.end_requested_at_ns().unwrap_or(0);
                held.ending = true;
                asked = true;
                match handle.end_window(held.id, WallTime(at)) {
                    Ok(_) => {}
                    // A window the mount already gave up needs no end.
                    Err(_) if held.released.load(Ordering::Acquire) => {}
                    Err(why) => return Err(why),
                }
            }
        }
        // The mount dropped the lease after its detach, or for a newer window:
        // the shell's window is released, which answers its holder.
        self.held
            .retain(|held| !held.released.load(Ordering::Acquire));
        Ok(asked)
    }

    /// The frame thread's loop until the mount ends. Each pass clears the wake's
    /// mark, gives the mount the shell's next batch and the window ends its
    /// holders asked for, turns it, and settles again. It parks only on a wait
    /// with nothing left for the mount and no wake since the mark was cleared;
    /// a shell wake also ends the executor's wait for the display. `pictured`
    /// is called once, after the display first took a picture and every
    /// picture submitted before that one has settled, with what it said of
    /// the earliest it took.
    pub fn drive<D: Device, H: FrameHost<D, Window = Lease<W>> + Pictures>(
        &mut self,
        mount: &mut Mount<DeviceEvent, D, H>,
        frame: &mut FrameHandle<W>,
        handle: &mut Handle<DeviceEvent, Lease<W>>,
        pictured: impl FnMut(Pictured),
    ) -> Result<(), Refusal> {
        let empty = exact_android_shell::PostInbox::new();
        self.drive_with_surface(mount, frame, handle, pictured, &empty, None)
    }

    pub fn drive_with_surface<D: Device, H: FrameHost<D, Window = Lease<W>> + Pictures>(
        &mut self,
        mount: &mut Mount<DeviceEvent, D, H>,
        frame: &mut FrameHandle<W>,
        handle: &mut Handle<DeviceEvent, Lease<W>>,
        pictured: impl FnMut(Pictured),
        posts: &exact_android_shell::PostInbox,
        on_record: Option<&(dyn Fn(&str) + Send + Sync)>,
    ) -> Result<(), Refusal> {
        self.drive_with_surface_and_audio(mount, frame, handle, pictured, posts, on_record, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn drive_with_surface_and_audio<
        D: Device,
        H: FrameHost<D, Window = Lease<W>> + Pictures,
    >(
        &mut self,
        mount: &mut Mount<DeviceEvent, D, H>,
        frame: &mut FrameHandle<W>,
        handle: &mut Handle<DeviceEvent, Lease<W>>,
        mut pictured: impl FnMut(Pictured),
        posts: &exact_android_shell::PostInbox,
        on_record: Option<&(dyn Fn(&str) + Send + Sync)>,
        mut audio: Option<&mut crate::MobileAudioController>,
    ) -> Result<(), Refusal> {
        let mut reported = false;
        let mut pending_posts: Vec<(u64, Box<str>)> = Vec::new();
        if let Some(cb) = on_record {
            if let Some(snap) = handle.take_record() {
                cb(&snap.text);
            }
        }
        loop {
            self.clear_wake();
            let mut has_unsent_posts = false;
            if self.destroyed {
                posts.close();
                self.flush(handle)?;
            } else {
                self.apply(frame.drain(), handle)?.refuse_overflow()?;
                pending_posts.clear();
                posts.take_batch(&mut pending_posts);
                let mut iter = pending_posts.drain(..);
                let mut unsent = Vec::new();
                while let Some((at_ns, text)) = iter.next() {
                    if let Err(Unsent { value, why, kind }) = handle.input(Posted::Post {
                        at: HostTime(at_ns),
                        text,
                    }) {
                        match kind {
                            UnsentKind::Closed => {
                                posts.close();
                                posts.finish_batch(Vec::new(), false);
                                return Err(why);
                            }
                            UnsentKind::Invalid => continue,
                            UnsentKind::Capacity | UnsentKind::NotReady => {
                                let Posted::Post { at, text } = value else {
                                    unreachable!()
                                };
                                unsent.push((at.0, text));
                                unsent.extend(iter);
                                has_unsent_posts = true;
                                break;
                            }
                        }
                    }
                }
                posts.finish_batch(unsent, false);
            }
            self.settle(handle)?;
            if let Some(ctrl) = audio.as_deref_mut() {
                ctrl.set_foreground(!self.stopped && !self.destroyed && !self.held.is_empty());
                ctrl.poll();
            }
            let turn = mount.turn(BOUND).map_err(|failed| failed.why)?;
            if let Some(cb) = on_record {
                if let Some(snap) = handle.take_record() {
                    cb(&snap.text);
                }
            }
            let asked = self.settle(handle)?;
            let unsettled = mount.unsettled_picture();
            if let Some(first) = mount.host().first_picture(unsettled).filter(|_| !reported) {
                pictured(first);
                reported = true;
            }
            let Turn::Wait(next) = turn else {
                if let Turn::Ended = turn {
                    if let Some(ctrl) = audio.as_deref_mut() {
                        ctrl.stop();
                    }
                    return Ok(());
                }
                continue;
            };
            if asked || self.woken.load(Ordering::SeqCst) {
                continue;
            }
            let audio_retry = audio
                .as_deref()
                .and_then(crate::MobileAudioController::next_retry_delay);
            let deadline = match next {
                Next::Sleep(HostTime(at)) => {
                    let now = mount.host().monotonic().0;
                    let sleep = Duration::from_nanos(at.saturating_sub(now));
                    Some(audio_retry.map_or(sleep, |retry| sleep.min(retry)))
                }
                Next::Rest => audio_retry,
                Next::Frame => continue,
            };
            // A stopped or windowless world needs a shell wake to tick again.
            let waiting = !self.outbox.is_empty()
                || self.input.waiting() != 0
                || (!self.removals.is_empty() && !self.idle());
            match (deadline, !waiting && !has_unsent_posts) {
                (Some(wait), _) => std::thread::park_timeout(wait),
                (None, true) => std::thread::park(),
                (None, false) => std::thread::park_timeout(RETRY),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_game_host::FrameClock;
    use exact_game_mount::{FrameTiming, TargetKind};

    fn picture(id: u64, outcome: Presentation) -> Reading {
        Reading::Picture {
            id: SubmissionId(id),
            update: FrameTiming {
                clock: FrameClock {
                    began: HostTime(id),
                    target: HostTime(id),
                    period: 0,
                },
                kind: TargetKind::Display,
            },
            outcome,
        }
    }

    fn shown(id: u64) -> Reading {
        picture(id, Presentation::Presented { at: id })
    }

    fn queued(id: u64) -> Reading {
        picture(id, Presentation::NotReported)
    }

    fn skipped(id: u64) -> Reading {
        picture(id, Presentation::PresentSkipped)
    }

    /// The readings of one turn, in the order the mount gives them: the
    /// earliest submission the display took names the first picture,
    /// whichever receipt came first, and skipped presents name none.
    fn check(first: fn(&[Reading]) -> Option<Pictured>) -> Result<(), String> {
        let input = Reading::Input {
            stamp: HostTime(1),
            shown: HostTime(2),
        };
        let cases = [
            (vec![queued(1), shown(2)], Some(Pictured::Queued)),
            (vec![shown(1), queued(2)], Some(Pictured::Presented)),
            (vec![shown(2), queued(1)], Some(Pictured::Queued)),
            (
                vec![skipped(1), input, shown(2), queued(3)],
                Some(Pictured::Presented),
            ),
            (
                vec![skipped(1), queued(2), shown(3)],
                Some(Pictured::Queued),
            ),
            (vec![skipped(1), skipped(2)], None),
            (vec![], None),
        ];
        for (readings, want) in cases {
            let got = first(&readings);
            if got != want {
                return Err(format!("{readings:?} read as {got:?}, not {want:?}"));
            }
        }
        Ok(())
    }

    #[test]
    fn the_first_picture_is_the_earliest_the_display_took_in_either_order() {
        check(|readings| Pictured::first(readings)).unwrap();
    }

    /// Counts the turn's outcomes, as the mount's totals do, and reads any
    /// shown present as the first picture.
    fn seeded_by_counts(readings: &[Reading]) -> Option<Pictured> {
        let outcomes = readings.iter().filter_map(|reading| match reading {
            Reading::Picture { outcome, .. } => Pictured::of(outcome),
            _ => None,
        });
        outcomes.max_by_key(|pictured| *pictured == Pictured::Presented)
    }

    #[test]
    fn seeded_a_first_picture_read_from_the_turns_counts_is_refused() {
        let why = check(seeded_by_counts).unwrap_err();
        assert!(
            why.contains("read as Some(Presented), not Some(Queued)"),
            "{why}"
        );
    }

    /// Reads every present the display took as shown.
    fn seeded_shown_when_taken(readings: &[Reading]) -> Option<Pictured> {
        Pictured::first(readings).map(|_| Pictured::Presented)
    }

    #[test]
    fn seeded_a_reading_that_counts_a_queued_present_as_shown_is_refused() {
        let why = check(seeded_shown_when_taken).unwrap_err();
        assert!(
            why.contains("read as Some(Presented), not Some(Queued)"),
            "{why}"
        );
    }
}
