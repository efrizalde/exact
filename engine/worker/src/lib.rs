//! A bounded host handle; only `sync` and `turns` wait for engine execution.
#![forbid(unsafe_code)]
use exact_engine_api::*;
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::sync::{mpsc, Arc, Condvar, Mutex};
/// The sequence returned by an accepted enqueue, scoped to this worker.
pub type Sequence = u64;
type Enqueued = Result<Sequence, Verdict>;
/// A posted call's result, or the terminal report after stop or panic.
#[derive(Debug)]
pub enum Notification {
    Verdict {
        sequence: Sequence,
        verdict: Verdict,
    },
    Opened {
        sequence: Sequence,
        result: Result<String, Refusal>,
    },
    /// Includes the call interrupted by a panic, if any. Keep a mailbox to read after drop.
    Stopped {
        unrun: Vec<Sequence>,
        panicked: bool,
    },
}
/// One atomic mailbox drain. A revision remains in flight until explicitly settled.
pub struct Published<C> {
    pub revision: Result<Option<Revision>, String>,
    /// Last input included in the take that produced this revision.
    pub revision_through: Sequence,
    pub work: Vec<Work<C>>,
    pub cancelled: Vec<Ticket>,
    pub notifications: Vec<Notification>,
}
impl<C> Default for Published<C> {
    fn default() -> Self {
        Self {
            revision: Ok(None),
            revision_through: 0,
            work: vec![],
            cancelled: vec![],
            notifications: vec![],
        }
    }
}
/// Window changes share the input queue so later events see the reported state.
pub enum WindowEvent {
    Page {
        focused: bool,
        kept: bool,
        restores: u16,
    },
    ResizeWithInsets(Viewport, SafeAreaInsets, Option<WindowInsets>),
    #[cfg(any(exact_host_appkit, test))]
    Owner(ContentOwnerId, Option<OwnerSample>),
    #[cfg(any(exact_host_appkit, test))]
    ScrollGeometry(u64, ContentOwnerId, Option<ScrollMeasurement>),
    #[cfg(any(exact_host_appkit, test))]
    Sheet(ContentOwnerId, OwnerSample, Box<SheetGeometry>),
    #[cfg(any(exact_host_appkit, test))]
    Inspector(u64, ContentOwnerId, bool),
    #[cfg(any(exact_host_appkit, test))]
    Column(
        ContentOwnerId,
        OwnerSample,
        Box<(SheetGeometry, WindowFrames)>,
    ),
    #[cfg(exact_host_appkit)]
    TextScale(f32),
    PresentedDialogs(Vec<Node>),
}
enum Call<C> {
    Post(Event, Option<Arrival>),
    ReservedScrollEnd(Event, Option<Arrival>),
    Deliver(C, Reply),
    Resize(Viewport),
    Window(WindowEvent),
    Acknowledge(Acknowledgement),
    Refuse(Acknowledgement),
    Open(String),
    Sync(Question, mpsc::Sender<Result<Answered, Verdict>>),
    Turns(u64, mpsc::Sender<Vec<Turn>>),
}
#[derive(PartialEq)]
enum Admission {
    Synchronous,
    Ordinary,
    ReserveSettlement,
    CoalesceScroll,
    ReserveOrWake,
    CoalescePointer,
    #[cfg(any(test, exact_geometry_observers))]
    BeforeRevision,
}

impl<C> Call<C> {
    fn scroll(&self) -> Option<&Observation> {
        match self {
            Self::Post(Event::Observed { record, .. }, _)
            | Self::ReservedScrollEnd(Event::Observed { record, .. }, _)
                if record.kind == Observed::Scroll as u32
                    && (record.phase == Phase::Changed as u32
                        || record.phase == Phase::Completed as u32) =>
            {
                Some(record)
            }
            _ => None,
        }
    }

    fn changed_scroll(&self) -> Option<&Observation> {
        self.scroll().filter(|r| r.phase == Phase::Changed as u32)
    }

    #[cfg(exact_host_appkit)]
    fn motion_observer(&self) -> bool {
        match self {
            Self::Deliver(..)
            | Self::Window(
                WindowEvent::ScrollGeometry(..)
                | WindowEvent::Owner(..)
                | WindowEvent::Sheet(..)
                | WindowEvent::Column(..)
                | WindowEvent::Inspector(..),
            ) => true,
            #[cfg(exact_native)]
            Self::Post(Event::Observed { record, .. }, _) => {
                record.kind == Observed::Placement as u32
            }
            #[cfg(exact_native)]
            Self::Post(event, _) => matches!(
                match event {
                    Event::Shown { input, .. } => &**input,
                    other => other,
                },
                Event::Native {
                    kind: exact_scene::NativeEvent::PointerMove
                        | exact_scene::NativeEvent::HoverEnter
                        | exact_scene::NativeEvent::HoverLeave,
                    ..
                }
            ),
            _ => false,
        }
    }

    #[cfg(exact_host_appkit)]
    fn motion_tail(&self, active: &Observation) -> bool {
        (active.phase == Phase::Changed as u32 && self.follows_scroll(Some(active)))
            || self.motion_observer()
    }

    fn follows_scroll(&self, previous: Option<&Observation>) -> bool {
        let (Some(next), Some(held)) = (self.changed_scroll(), previous) else {
            return false;
        };
        held.session == next.session
            && held.generation == next.generation
            && held.node == next.node
            && held.node_generation == next.node_generation
            && held.revision <= next.revision
    }

    #[cfg(exact_native)]
    fn moved_pointer(&self) -> Option<(u64, exact_scene::Target)> {
        let Self::Post(event, _) = self else {
            return None;
        };
        let Event::Shown {
            revision, input, ..
        } = event
        else {
            return None;
        };
        let Event::Native { target, kind, .. } = **input else {
            return None;
        };
        (kind == exact_scene::NativeEvent::PointerMove).then_some((*revision, target))
    }
}

const QUEUE_TRIM_HIGH_WATER: usize = 32;
const QUEUE_TRIM_KEEP: usize = 16;
const QUEUE_TRIM_IDLE_TURNS: u16 = 16;
const PUBLISHED_TRIM_HIGH_WATER: usize = 64;
const PUBLISHED_TRIM_KEEP: usize = 16;

fn trim_published_vec<T>(v: &mut Vec<T>) {
    v.clear();
    if v.capacity() > PUBLISHED_TRIM_HIGH_WATER {
        v.shrink_to(PUBLISHED_TRIM_KEEP);
    }
}

struct State<C> {
    queue: VecDeque<(Sequence, Call<C>)>,
    capacity: usize,
    reserved_ends: usize,
    next: Sequence,
    active: Option<Sequence>,
    in_turn: bool,
    worker_sleeping: bool,
    sync_waiters: usize,
    empty_pops: u16,
    #[cfg(any(test, exact_geometry_observers))]
    taking: bool,
    stopping: bool,
    notified: bool,
    pending_revision: bool,
    waiting_to_deliver: bool,
    url: Option<String>,
    published: Published<C>,
    #[cfg(test)]
    seed: tests::Seed,
}
impl<C> State<C> {
    fn full(&self, reserve: bool) -> bool {
        let reserved = usize::from(reserve) + usize::from(reserve && self.active.is_some());
        let full = self.queue.len() - self.reserved_ends + reserved >= self.capacity;
        #[cfg(test)]
        let full = full && self.seed != tests::Seed::Unbounded;
        full
    }

    fn push(&mut self, call: Call<C>, synchronous: bool) -> Sequence {
        let sequence = if synchronous {
            0
        } else {
            self.next += 1;
            self.next
        };
        self.queue.push_back((sequence, call));
        #[cfg(test)]
        tests::after_enqueue(self);
        sequence
    }
}
struct Shared<C> {
    state: Mutex<State<C>>,
    ready: Condvar,
}
/// Cloneable publication access, independent of the handle's lifetime.
/// Locks protect transfers only; engine calls and the wake never hold them.
pub struct Mailbox<C> {
    shared: Arc<Shared<C>>,
}
impl<C> Clone for Mailbox<C> {
    fn clone(&self) -> Self {
        Self {
            shared: self.shared.clone(),
        }
    }
}
impl<C> Mailbox<C> {
    /// A sibling window changed shared app state. Schedule a take on the owner
    /// even when there are no input slots left. An unread frame keeps its turn.
    pub fn request_revision(&self) {
        let wake = {
            let mut state = self.shared.state.lock().unwrap();
            if state.stopping {
                return;
            }
            state.pending_revision = true;
            state.worker_sleeping
        };
        if wake {
            self.shared.ready.notify_one();
        }
    }

    /// Check without waiting for execution. A take can still be publishing
    /// after the last input left the queue, even for a sibling refresh.
    pub fn is_settled(&self) -> bool {
        let s = self.shared.state.lock().unwrap();
        !s.stopping
            && !s.in_turn
            && s.queue.is_empty()
            && !s.pending_revision
            && !s.waiting_to_deliver
            && matches!(s.published.revision, Ok(None))
            && s.published.work.is_empty()
            && s.published.cancelled.is_empty()
    }

    /// Drain all availability and rearm the coalesced wake atomically.
    pub fn drain(&self) -> Published<C> {
        let (published, wake) = {
            let mut s = self.shared.state.lock().unwrap();
            s.notified = false;
            #[cfg(test)]
            tests::after_drain(&mut s);
            let occupied = !matches!(s.published.revision, Ok(None));
            let published = std::mem::take(&mut s.published);
            let wake = occupied && s.pending_revision && s.queue.is_empty() && s.worker_sleeping;
            (published, wake)
        };
        if wake {
            self.shared.ready.notify_one();
        }
        published
    }

    /// Drain all availability into reusable buffers and rearm the coalesced wake atomically.
    pub fn drain_into(&self, target: &mut Published<C>) {
        target.revision = Ok(None);
        target.revision_through = 0;
        trim_published_vec(&mut target.work);
        trim_published_vec(&mut target.cancelled);
        trim_published_vec(&mut target.notifications);
        let wake = {
            let mut s = self.shared.state.lock().unwrap();
            s.notified = false;
            #[cfg(test)]
            tests::after_drain(&mut s);
            let occupied = !matches!(s.published.revision, Ok(None));
            target.revision = std::mem::replace(&mut s.published.revision, Ok(None));
            target.revision_through = std::mem::take(&mut s.published.revision_through);
            std::mem::swap(&mut target.work, &mut s.published.work);
            std::mem::swap(&mut target.cancelled, &mut s.published.cancelled);
            std::mem::swap(&mut target.notifications, &mut s.published.notifications);
            occupied && s.pending_revision && s.queue.is_empty() && s.worker_sleeping
        };
        if wake {
            self.shared.ready.notify_one();
        }
    }
    /// Last canonical URL; `None` means construction has not published yet.
    pub fn url(&self) -> Option<String> {
        self.shared.state.lock().unwrap().url.clone()
    }
    /// Taking individual fields does not rearm the wake: finish each host turn with `drain`.
    pub fn take_revision(&self) -> Result<Option<Revision>, String> {
        let (revision, wake) = {
            let mut s = self.shared.state.lock().unwrap();
            let revision = std::mem::replace(&mut s.published.revision, Ok(None));
            let wake = !matches!(revision, Ok(None))
                && s.pending_revision
                && s.queue.is_empty()
                && s.worker_sleeping;
            (revision, wake)
        };
        if wake {
            self.shared.ready.notify_one();
        }
        revision
    }
    /// Poll both lists at the same instant so a cancellation cannot overtake its request.
    pub fn take_requests(&self) -> (Vec<Work<C>>, Vec<Ticket>) {
        let mut state = self.shared.state.lock().unwrap();
        (
            std::mem::take(&mut state.published.work),
            std::mem::take(&mut state.published.cancelled),
        )
    }
    pub fn take_work(&self) -> Vec<Work<C>> {
        std::mem::take(&mut self.shared.state.lock().unwrap().published.work)
    }
    pub fn take_cancelled(&self) -> Vec<Ticket> {
        std::mem::take(&mut self.shared.state.lock().unwrap().published.cancelled)
    }
}
/// One engine and platform, constructed and destroyed on one owned thread.
/// Nothing that does not construct a worker links its scheduling code.
pub struct Worker<E: Engine> {
    mailbox: Mailbox<E::Capability>,
    engine: PhantomData<fn() -> E>,
    sample: Option<Box<dyn Fn() -> f64 + Send + Sync>>,
    handle: Option<std::thread::JoinHandle<()>>,
}
type PostAt<E> = fn(&mut E, Event, f64) -> Verdict;
impl<E: Engine> std::ops::Deref for Worker<E> {
    type Target = Mailbox<E::Capability>;
    fn deref(&self) -> &Self::Target {
        &self.mailbox
    }
}
impl<E: Engine + 'static> Worker<E>
where
    E::Capability: Send + 'static,
{
    /// Starts without waiting for construction. A zero capacity is refused.
    /// `wake` schedules a host turn; it must return promptly and must not wait for the host.
    pub fn start(
        capacity: usize,
        construct: impl FnOnce() -> E + Send + 'static,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        Self::start_with_window_events(capacity, construct, wake, None)
    }

    /// Deliver window changes on the owning thread in the same FIFO as typing and opens.
    pub fn start_with_window_events(
        capacity: usize,
        construct: impl FnOnce() -> E + Send + 'static,
        wake: impl Fn() + Send + Sync + 'static,
        window: Option<fn(&mut E, WindowEvent) -> Verdict>,
    ) -> std::io::Result<Self> {
        Self::start_with_host(capacity, move |_| construct(), wake, window, |_| false)
    }

    /// Publish additional host output on the engine thread before each mailbox handover.
    /// Return true when the output needs a host turn. It shares the mailbox's coalesced wake.
    pub fn start_with_host(
        capacity: usize,
        construct: impl FnOnce(Mailbox<E::Capability>) -> E + Send + 'static,
        wake: impl Fn() + Send + Sync + 'static,
        window: Option<fn(&mut E, WindowEvent) -> Verdict>,
        output: impl Fn(&mut E) -> bool + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::start_worker(capacity, construct, wake, None, None, window, output)
    }

    /// Start a worker whose posts carry the host's clock reading at admission.
    /// `sample` reads the same session clock as the engine and must return promptly.
    /// `post_at` adapts engines that do not provide their own worker receiver.
    pub fn start_with_clock(
        capacity: usize,
        construct: impl FnOnce() -> E + Send + 'static,
        wake: impl Fn() + Send + Sync + 'static,
        sample: impl Fn() -> f64 + Send + Sync + 'static,
        post_at: PostAt<E>,
    ) -> std::io::Result<Self> {
        Self::start_worker(
            capacity,
            move |_| construct(),
            wake,
            Some(Box::new(sample)),
            Some(post_at),
            None,
            |_| false,
        )
    }

    fn start_worker(
        capacity: usize,
        construct: impl FnOnce(Mailbox<E::Capability>) -> E + Send + 'static,
        wake: impl Fn() + Send + Sync + 'static,
        sample: Option<Box<dyn Fn() -> f64 + Send + Sync>>,
        post_at: Option<PostAt<E>>,
        window: Option<fn(&mut E, WindowEvent) -> Verdict>,
        output: impl Fn(&mut E) -> bool + Send + 'static,
    ) -> std::io::Result<Self> {
        if capacity == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "supply a positive queue capacity",
            ));
        }
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                queue: VecDeque::new(),
                capacity,
                reserved_ends: 0,
                next: 0,
                active: None,
                in_turn: true,
                worker_sleeping: false,
                sync_waiters: 0,
                empty_pops: 0,
                #[cfg(any(test, exact_geometry_observers))]
                taking: false,
                stopping: false,
                notified: false,
                pending_revision: false,
                waiting_to_deliver: false,
                url: None,
                published: Published::default(),
                #[cfg(test)]
                seed: tests::Seed::None,
            }),
            ready: Condvar::new(),
        });
        let thread = shared.clone();
        let handle = std::thread::Builder::new()
            .name("exact.engine".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut e = construct(Mailbox {
                        shared: thread.clone(),
                    });
                    let mut held = publish(&thread, &mut e, None, None, true, &wake, &output);
                    #[cfg(exact_host_appkit)]
                    let mut active_scroll: Option<Observation> = None;
                    loop {
                        let (next, wake_sync) = {
                            let mut s = held.take().unwrap_or_else(|| thread.state.lock().unwrap());
                            while s.queue.is_empty()
                                && !(s.pending_revision && matches!(s.published.revision, Ok(None)))
                                && !s.stopping
                            {
                                s.worker_sleeping = true;
                                s = thread.ready.wait(s).unwrap();
                                s.worker_sleeping = false;
                            }
                            if s.stopping {
                                break;
                            }
                            s.in_turn = true;
                            if let Some(item) = s.queue.pop_front() {
                                if matches!(item.1, Call::ReservedScrollEnd(..)) {
                                    s.reserved_ends -= 1;
                                }
                                let cap = s.queue.capacity();
                                if cap > QUEUE_TRIM_HIGH_WATER {
                                    if s.queue.is_empty() {
                                        if cap > QUEUE_TRIM_HIGH_WATER * 2
                                            || s.empty_pops >= QUEUE_TRIM_IDLE_TURNS
                                        {
                                            s.queue.shrink_to(QUEUE_TRIM_KEEP);
                                            s.empty_pops = 0;
                                        } else {
                                            s.empty_pops = s.empty_pops.saturating_add(1);
                                        }
                                    } else if s.queue.len() > QUEUE_TRIM_KEEP {
                                        s.empty_pops = 0;
                                    }
                                }
                                s.active = (item.0 != 0).then_some(item.0);
                                (Some(item), s.sync_waiters > 0)
                            } else {
                                s.pending_revision = false;
                                (None, false)
                            }
                        };
                        if wake_sync {
                            thread.ready.notify_all();
                        }
                        let Some((sequence, call)) = next else {
                            held = publish(&thread, &mut e, None, None, true, &wake, &output);
                            continue;
                        };
                        #[cfg(exact_host_appkit)]
                        let motion = {
                            let ack = matches!(call, Call::Acknowledge(_));
                            if !ack && !call.motion_observer() {
                                active_scroll = call.scroll().copied();
                            }
                            // A completion can still owe a refill behind the previous frame.
                            if ack
                                && active_scroll.is_some_and(|r| r.phase == Phase::Completed as u32)
                            {
                                active_scroll.take()
                            } else {
                                active_scroll
                            }
                        };
                        #[cfg(not(exact_host_appkit))]
                        let motion: Option<Observation> = None;
                        let refresh_url = !matches!(
                            call,
                            Call::Acknowledge(_) | Call::Refuse(_) | Call::Resize(_)
                        );
                        let verdict = match call {
                            Call::Post(event, arrival)
                            | Call::ReservedScrollEnd(event, arrival) => {
                                let v =
                                    e.post_worker(event, arrival).unwrap_or_else(|event| {
                                        match (arrival, post_at) {
                                            (Some(at), Some(post)) => post(&mut e, event, at.ms()),
                                            (None, _) => e.post(event),
                                            _ => {
                                                unreachable!("a stamped worker post has a receiver")
                                            }
                                        }
                                    });
                                if v == Verdict::Queued {
                                    e.run()
                                } else {
                                    v
                                }
                            }
                            Call::Deliver(c, r) => e.deliver(&c, r),
                            Call::Resize(v) => e.resize(v),
                            Call::Window(event) => {
                                window.map_or(Verdict::AppRefused, |apply| apply(&mut e, event))
                            }
                            Call::Acknowledge(a) => e.acknowledge(a),
                            Call::Refuse(a) => e.refuse(a),
                            Call::Open(url) => {
                                let result = e.open(&url);
                                let opened = Notification::Opened { sequence, result };
                                held = publish(
                                    &thread,
                                    &mut e,
                                    Some(opened),
                                    None,
                                    true,
                                    &wake,
                                    &output,
                                );
                                continue;
                            }
                            Call::Sync(q, answer) => {
                                let result = e.sync(q);
                                drop(publish(&thread, &mut e, None, None, true, &wake, &output));
                                let _ = answer.send(result);
                                continue;
                            }
                            Call::Turns(from, answer) => {
                                let result = e.turns(from);
                                drop(publish(&thread, &mut e, None, None, false, &wake, &output));
                                let _ = answer.send(result);
                                continue;
                            }
                        };
                        held = publish(
                            &thread,
                            &mut e,
                            Some(Notification::Verdict { sequence, verdict }),
                            motion.as_ref(),
                            refresh_url,
                            &wake,
                            &output,
                        );
                    }
                    while !e.retire_step() {
                        std::thread::yield_now();
                    }
                }));
                let mut s = thread.state.lock().unwrap();
                s.stopping = true;
                let mut unrun: Vec<_> = s.active.take().into_iter().collect();
                let queued = std::mem::take(&mut s.queue);
                unrun.extend(queued.iter().filter_map(|(n, _)| (*n != 0).then_some(*n)));
                s.published.notifications.push(Notification::Stopped {
                    unrun,
                    panicked: result.is_err(),
                });
                let notify = !s.notified;
                s.notified = true;
                thread.ready.notify_all();
                drop(s);
                if notify {
                    wake();
                }
                // Payload destruction may call back into this mailbox.
                drop(queued);
            })?;
        Ok(Self {
            mailbox: Mailbox { shared },
            engine: PhantomData,
            sample,
            handle: Some(handle),
        })
    }
    pub fn mailbox(&self) -> Mailbox<E::Capability> {
        self.mailbox.clone()
    }
    fn enqueue(&self, call: Call<E::Capability>, admission: Admission) -> Enqueued {
        self.enqueue_replacing(call, admission)
            .map(|(sequence, _)| sequence)
    }
    fn enqueue_replacing(
        &self,
        mut call: Call<E::Capability>,
        admission: Admission,
    ) -> Result<(Sequence, bool), Verdict> {
        let synchronous = admission == Admission::Synchronous;
        let reserve = !matches!(admission, Admission::Synchronous | Admission::Ordinary);
        let mut s = self.mailbox.shared.state.lock().unwrap();
        while synchronous && s.queue.len() >= s.capacity && !s.stopping {
            s.sync_waiters += 1;
            s = self.mailbox.shared.ready.wait(s).unwrap();
            s.sync_waiters -= 1;
        }
        if s.stopping {
            return Err(Verdict::Ended);
        }
        #[cfg(any(test, exact_geometry_observers))]
        if admission == Admission::BeforeRevision
            && (s.taking || !matches!(s.published.revision, Ok(None)))
        {
            return Err(Verdict::Dropped);
        }
        let replace = s.queue.back().is_some_and(|(_, tail)| match admission {
            Admission::CoalesceScroll | Admission::ReserveOrWake => {
                call.follows_scroll(tail.changed_scroll())
            }
            #[cfg(exact_native)]
            Admission::CoalescePointer => tail
                .moved_pointer()
                .zip(call.moved_pointer())
                .is_some_and(|((held, previous), (revision, next))| {
                    previous.node == next.node
                        && previous.generation == next.generation
                        && held <= revision
                }),
            _ => false,
        });
        if !synchronous && !replace && s.full(reserve) {
            // A resting offset cannot be superseded. Keep its sequence here so
            // later presses and acknowledgements cannot pass it during a drain.
            // The reserve is bounded to one queue's worth of completions.
            call = match call {
                Call::Post(event @ Event::Observed { record, .. }, arrival)
                    if reserve
                        && s.reserved_ends < s.capacity
                        && record.kind == Observed::Scroll as u32
                        && record.phase == Phase::Completed as u32 =>
                {
                    Call::ReservedScrollEnd(event, arrival)
                }
                _ => {
                    if admission == Admission::ReserveOrWake && s.capacity > 1 {
                        s.waiting_to_deliver = true;
                    }
                    return Err(Verdict::QueueFull);
                }
            };
        }
        if let Call::Post(_, arrival) | Call::ReservedScrollEnd(_, arrival) = &mut call {
            if let Some(sample) = &self.sample {
                *arrival = Some(Arrival::try_from(sample()).map_err(|_| Verdict::AppRefused)?);
            }
        }
        if replace {
            // Only replace after validating the clock. The queued call already has a wake.
            let (seq, tail) = s.queue.back_mut().unwrap();
            *tail = call;
            return Ok((*seq, true));
        }
        #[cfg(test)]
        let seed = s.seed;
        if matches!(call, Call::ReservedScrollEnd(..)) {
            s.reserved_ends += 1;
        }
        let sequence = s.push(call, synchronous);
        let wake = s.worker_sleeping;
        drop(s);
        if wake {
            self.mailbox.shared.ready.notify_one();
        }
        #[cfg(test)]
        if seed == tests::Seed::Wait && !synchronous {
            self.turns(0)?;
        }
        Ok((sequence, false))
    }
    /// Nonblocking admission. `QueueFull` enqueues nothing; retry after a host drain.
    /// The notification carries the eventual turn verdict, rather than `Queued`.
    pub fn post(&self, event: Event) -> Enqueued {
        self.enqueue(Call::Post(event, None), Admission::Ordinary)
    }
    /// Admit input while reserving one queue slot for settlement, counting active work too.
    pub fn post_reserving_slot(&self, event: Event) -> Enqueued {
        self.enqueue(Call::Post(event, None), Admission::ReserveSettlement)
    }
    /// Reserve settlement and enqueue before the next take. A take in progress
    /// or an unread revision returns Dropped so the host can sample again.
    #[cfg(any(test, exact_geometry_observers))]
    pub fn post_before_revision(&self, event: Event) -> Enqueued {
        self.enqueue(Call::Post(event, None), Admission::BeforeRevision)
    }
    /// Like post_reserving_slot, but a pointer move replaces a move for the same
    /// shown node at the queue's tail. True when it replaced that queued move.
    pub fn post_pointer_coalesced(&self, event: Event) -> Result<(Sequence, bool), Verdict> {
        self.enqueue_replacing(Call::Post(event, None), Admission::CoalescePointer)
    }
    /// Only the contiguous tail for the same scroll target may be replaced.
    /// A completion keeps its own sequence even under pressure (LLP 1250.001 D2).
    pub fn post_scroll_coalesced(&self, event: Event) -> Enqueued {
        self.enqueue(Call::Post(event, None), Admission::CoalesceScroll)
    }
    /// Like post_scroll_coalesced, but on QueueFull wake the host to sample
    /// the live view again when another input fits, even after a quiet turn.
    pub fn post_scroll_or_wake(&self, event: Event) -> Enqueued {
        self.enqueue(Call::Post(event, None), Admission::ReserveOrWake)
    }
    pub fn deliver(&self, capability: E::Capability, reply: Reply) -> Enqueued {
        self.enqueue(Call::Deliver(capability, reply), Admission::Ordinary)
    }
    /// Move as many completed replies as fit without taking the settlement
    /// slot. Drain the next wake and retry any remaining replies in order.
    pub fn deliver_pending(
        &self,
        pending: &mut VecDeque<(E::Capability, Reply)>,
    ) -> Result<(), Verdict> {
        let mut s = self.mailbox.shared.state.lock().unwrap();
        if s.stopping {
            return Err(Verdict::Ended);
        }
        if s.capacity < 2 {
            return Err(Verdict::QueueFull);
        }
        let before = pending.len();
        while !pending.is_empty() && !s.full(true) {
            let (capability, reply) = pending.pop_front().unwrap();
            s.push(Call::Deliver(capability, reply), false);
        }
        s.waiting_to_deliver |= !pending.is_empty();
        let wake = pending.len() < before && s.worker_sleeping;
        drop(s);
        if wake {
            self.mailbox.shared.ready.notify_one();
        }
        Ok(())
    }

    /// Deliver one reply without pushing to `pending` on the fast path, preserving
    /// `deliver_pending`'s settlement-slot reservation and ordering semantics.
    pub fn deliver_or_push(
        &self,
        pending: &mut VecDeque<(E::Capability, Reply)>,
        capability: E::Capability,
        reply: Reply,
    ) -> Result<(), Verdict> {
        let wake = {
            let mut s = self.mailbox.shared.state.lock().unwrap();
            if s.stopping {
                return Err(Verdict::Ended);
            }
            if s.capacity < 2 {
                return Err(Verdict::QueueFull);
            }
            if pending.is_empty() && !s.full(true) {
                s.push(Call::Deliver(capability, reply), false);
                s.worker_sleeping
            } else {
                pending.push_back((capability, reply));
                let before = pending.len();
                while !pending.is_empty() && !s.full(true) {
                    let (cap, rep) = pending.pop_front().unwrap();
                    s.push(Call::Deliver(cap, rep), false);
                }
                s.waiting_to_deliver |= !pending.is_empty();
                pending.len() < before && s.worker_sleeping
            }
        };
        if wake {
            self.mailbox.shared.ready.notify_one();
        }
        Ok(())
    }
    pub fn set_window_page(&self, focused: bool, kept: bool, restores: u16) -> Enqueued {
        let page = WindowEvent::Page {
            focused,
            kept,
            restores,
        };
        self.window(page, Admission::Ordinary)
    }
    fn window(&self, event: WindowEvent, admission: Admission) -> Enqueued {
        self.enqueue(Call::Window(event), admission)
    }
    pub fn set_presented_dialogs(&self, open: Vec<Node>) -> Enqueued {
        let event = WindowEvent::PresentedDialogs(open);
        self.window(event, Admission::ReserveSettlement)
    }
    #[cfg(exact_host_appkit)]
    pub fn set_text_scale(&self, scale: f32) -> Enqueued {
        self.window(WindowEvent::TextScale(scale), Admission::ReserveSettlement)
    }

    /// An owner can stop resizing after a refused report. Wake the host
    /// when it can retry without taking the settlement slot.
    #[cfg(any(exact_host_appkit, test))]
    pub fn update_owner(&self, owner: ContentOwnerId, sample: Option<OwnerSample>) -> Enqueued {
        self.window(WindowEvent::Owner(owner, sample), Admission::ReserveOrWake)
    }

    #[cfg(any(exact_host_appkit, test))]
    pub fn update_scroll_geometry(
        &self,
        revision: u64,
        owner: ContentOwnerId,
        sample: Option<ScrollMeasurement>,
    ) -> Enqueued {
        let event = WindowEvent::ScrollGeometry(revision, owner, sample);
        self.window(event, Admission::ReserveOrWake)
    }

    #[cfg(any(exact_host_appkit, test))]
    pub fn update_sheet(
        &self,
        owner: ContentOwnerId,
        sample: OwnerSample,
        geometry: SheetGeometry,
    ) -> Enqueued {
        let event = WindowEvent::Sheet(owner, sample, Box::new(geometry));
        self.window(event, Admission::ReserveOrWake)
    }

    #[cfg(any(exact_host_appkit, test))]
    pub fn attach_inspector(&self, visit: u64, owner: ContentOwnerId, attached: bool) -> Enqueued {
        self.window(
            WindowEvent::Inspector(visit, owner, attached),
            Admission::ReserveOrWake,
        )
    }

    #[cfg(any(exact_host_appkit, test))]
    pub fn update_column(
        &self,
        owner: ContentOwnerId,
        sample: OwnerSample,
        geometry: SheetGeometry,
        frames: WindowFrames,
    ) -> Enqueued {
        let event = WindowEvent::Column(owner, sample, Box::new((geometry, frames)));
        self.window(event, Admission::ReserveOrWake)
    }

    pub fn resize_with_insets(&self, viewport: Viewport, insets: SafeAreaInsets) -> Enqueued {
        self.resize_with_window_insets(viewport, insets, None)
    }

    pub fn resize_with_window_insets(
        &self,
        viewport: Viewport,
        insets: SafeAreaInsets,
        window: Option<WindowInsets>,
    ) -> Enqueued {
        let event = WindowEvent::ResizeWithInsets(viewport, insets, window);
        self.window(event, Admission::ReserveSettlement)
    }
    pub fn resize(&self, viewport: Viewport) -> Enqueued {
        self.enqueue(Call::Resize(viewport), Admission::Ordinary)
    }
    pub fn acknowledge(&self, a: Acknowledgement) -> Enqueued {
        self.enqueue(Call::Acknowledge(a), Admission::Ordinary)
    }
    pub fn refuse(&self, a: Acknowledgement) -> Enqueued {
        self.enqueue(Call::Refuse(a), Admission::Ordinary)
    }
    pub fn open(&self, url: impl Into<String>) -> Enqueued {
        self.enqueue(Call::Open(url.into()), Admission::Ordinary)
    }
    /// Waits behind all earlier calls. Presenters must not call this on a thread that must stay live.
    pub fn sync(&self, question: Question) -> Result<Answered, Verdict> {
        let (tx, rx) = mpsc::channel();
        self.enqueue(Call::Sync(question, tx), Admission::Synchronous)?;
        rx.recv().unwrap_or(Err(Verdict::Ended))
    }
    /// Waits behind all earlier calls. Presenters must not call this on a thread that must stay live.
    pub fn turns(&self, from: u64) -> Result<Vec<Turn>, Verdict> {
        let (tx, rx) = mpsc::channel();
        self.enqueue(Call::Turns(from, tx), Admission::Synchronous)?;
        rx.recv().map_err(|_| Verdict::Ended)
    }
    /// Signal the worker thread to stop and wait until it has exited.
    pub fn stop_and_join(mut self) {
        {
            self.mailbox.shared.state.lock().unwrap().stopping = true;
            self.mailbox.shared.ready.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            if handle.thread().id() != std::thread::current().id() {
                let _ = handle.join();
            }
        }
    }
}
impl<E: Engine> Drop for Worker<E> {
    fn drop(&mut self) {
        self.mailbox.shared.state.lock().unwrap().stopping = true;
        self.mailbox.shared.ready.notify_all();
    }
}
fn publish<'a, E: Engine>(
    shared: &'a Shared<E::Capability>,
    e: &mut E,
    notification: Option<Notification>,
    motion: Option<&Observation>,
    refresh_url: bool,
    wake: &impl Fn(),
    output: &impl Fn(&mut E) -> bool,
) -> Option<std::sync::MutexGuard<'a, State<E::Capability>>> {
    // Queued calls coalesce before a take; an unread handover keeps its slot and
    // marks pending_revision so draining the occupied slot wakes a deferred take.
    let take = {
        let mut s = shared.state.lock().unwrap();
        // A continuous stream of samples can keep the queue nonempty.
        // Only the call that finished belongs to this frame.
        #[cfg(exact_host_appkit)]
        let continuous = motion.is_some_and(|m| s.queue.iter().all(|(_, c)| c.motion_tail(m)));
        #[cfg(not(exact_host_appkit))]
        let continuous = {
            let _ = motion;
            false
        };
        let through = if s.queue.is_empty() {
            Some(s.next)
        } else if continuous {
            s.active
        } else {
            None
        };
        if through.is_some() {
            s.pending_revision = !matches!(s.published.revision, Ok(None));
        }
        let take = through.filter(|_| !s.pending_revision);
        #[cfg(any(test, exact_geometry_observers))]
        {
            s.taking = take.is_some();
        }
        take
    };
    let revision = if take.is_some() {
        e.take_revision()
    } else {
        Ok(None)
    };
    let work = e.take_work();
    let cancelled = e.take_cancelled();
    let host_output = output(e);
    let url = refresh_url.then(|| e.url());
    let actionable = match notification.as_ref() {
        Some(Notification::Verdict { verdict, .. }) => !matches!(
            verdict,
            Verdict::Accepted | Verdict::Queued | Verdict::Idle | Verdict::Dropped
        ),
        Some(Notification::Opened { .. } | Notification::Stopped { .. }) => true,
        None => false,
    };
    let mut s = shared.state.lock().unwrap();
    #[cfg(test)]
    let actionable = actionable && !tests::quiet_delay(s.seed, notification.as_ref());
    s.active = None;
    s.in_turn = false;
    #[cfg(any(test, exact_geometry_observers))]
    {
        s.taking = false;
    }
    let retry = s.waiting_to_deliver && !s.full(true);
    if retry {
        s.waiting_to_deliver = false;
    }
    let available = retry
        || !matches!(revision, Ok(None))
        || !work.is_empty()
        || !cancelled.is_empty()
        || actionable
        || host_output;
    #[cfg(test)]
    let available = available || tests::wake_on_acceptance(s.seed, notification.as_ref());
    if let Some(url) = url {
        s.url = Some(url);
    }
    if !matches!(revision, Ok(None)) {
        s.published.revision = revision;
        s.published.revision_through = take.expect("only a take publishes a revision");
    }
    if !work.is_empty() {
        if s.published.work.is_empty() {
            s.published.work = work;
        } else {
            s.published.work.extend(work);
        }
    }
    if !cancelled.is_empty() {
        if s.published.cancelled.is_empty() {
            s.published.cancelled = cancelled;
        } else {
            s.published.cancelled.extend(cancelled);
        }
    }
    if let Some(n) = notification {
        s.published.notifications.push(n);
    }
    let notify = available && !s.notified;
    #[cfg(test)]
    let notify = notify || (available && s.seed == tests::Seed::PerItem);
    s.notified |= available;
    if notify {
        drop(s);
        wake();
        None
    } else {
        Some(s)
    }
}
#[cfg(test)]
mod tests;
