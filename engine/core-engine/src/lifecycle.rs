//! Foreground/background session lifecycle wrapper for [`CoreEngine`].
use super::*;
use alloc::collections::{BTreeSet, VecDeque};

/// Select at construction when the host posts foreground and background activity.
pub struct Lifecycle<E, P = ()> {
    engine: E,
    publisher: P,
    activity: SessionActivity,
    presented: bool,
    records: Vec<SessionRecord>,
    spent_wakes: BTreeSet<u64>,
    viewports: VecDeque<PostedViewport>,
    events_before_viewports: usize,
}

struct PostedViewport {
    viewport: Viewport,
    events_before: usize,
}

impl<E> Lifecycle<E> {
    pub fn select(engine: E) -> Self {
        Self::with_publisher(engine, ())
    }
}

impl<E, P> Lifecycle<E, P> {
    #[doc(hidden)]
    pub fn with_publisher(engine: E, publisher: P) -> Self {
        Self {
            engine,
            publisher,
            activity: SessionActivity::Running,
            presented: false,
            records: Vec::new(),
            spent_wakes: BTreeSet::new(),
            viewports: VecDeque::new(),
            events_before_viewports: 0,
        }
    }

    /// Activity records in arrival order.
    pub fn session_records(&self) -> &[SessionRecord] {
        &self.records
    }

    pub fn engine(&self) -> &E {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut E {
        &mut self.engine
    }

    fn suspended(&self) -> bool {
        self.activity == SessionActivity::Suspended
    }
}

/// Core engine hooks required by [`Lifecycle`].
pub trait CoreLifecycle: Engine {
    fn lifecycle_session(&self) -> u64;
    fn lifecycle_posted_len(&self) -> usize;
    fn lifecycle_clock_selected(&self) -> bool;
    fn lifecycle_queued_wake_owner(&self) -> Option<u64>;
    fn lifecycle_turns_from_mut(&mut self, from: u64) -> &mut [Turn];

    fn apply_posted_viewport(&mut self, viewport: Viewport) -> Verdict {
        self.resize(viewport)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> CoreLifecycle
    for CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn lifecycle_session(&self) -> u64 {
        self.session_id()
    }

    fn lifecycle_posted_len(&self) -> usize {
        self.posted_len()
    }

    fn lifecycle_clock_selected(&self) -> bool {
        self.clock_selected()
    }

    fn lifecycle_queued_wake_owner(&self) -> Option<u64> {
        self.queued_wake_owner()
    }

    fn lifecycle_turns_from_mut(&mut self, from: u64) -> &mut [Turn] {
        self.turns_from_mut(from)
    }

    fn apply_posted_viewport(&mut self, viewport: Viewport) -> Verdict {
        self.resize_viewport_posted(viewport)
    }
}

/// The dispatch and publication operations of a selected presenter.
#[doc(hidden)]
pub trait LifecyclePublisher<E: CoreLifecycle> {
    type Publication;
    const SCOPED_INPUT: bool;

    fn run(&mut self, engine: &mut E) -> Verdict;
    fn take(&mut self, engine: &mut E) -> Result<Option<Self::Publication>, String>;
    fn acknowledge(&mut self, engine: &mut E, shown: Acknowledgement) -> Verdict;
    fn refuse(&mut self, engine: &mut E, shown: Acknowledgement) -> Verdict;

    fn take_scene(&mut self, _: &mut E) -> Result<Option<Revision>, String> {
        Err("take the scene through its selected publisher with take_publication".into())
    }
}

impl<E: CoreLifecycle> LifecyclePublisher<E> for () {
    type Publication = Revision;
    const SCOPED_INPUT: bool = false;

    fn run(&mut self, engine: &mut E) -> Verdict {
        engine.run()
    }

    fn take(&mut self, engine: &mut E) -> Result<Option<Revision>, String> {
        engine.take_revision()
    }

    fn acknowledge(&mut self, engine: &mut E, shown: Acknowledgement) -> Verdict {
        engine.acknowledge(shown)
    }

    fn refuse(&mut self, engine: &mut E, shown: Acknowledgement) -> Verdict {
        engine.refuse(shown)
    }

    fn take_scene(&mut self, engine: &mut E) -> Result<Option<Revision>, String> {
        self.take(engine)
    }
}

#[doc(hidden)]
pub trait LifecycleDialogs<E: CoreLifecycle>: LifecyclePublisher<E> {
    fn acknowledge_dialogs(
        &mut self,
        engine: &mut E,
        shown: Acknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict>;
    fn set_presented_dialogs(&mut self, engine: &mut E, open: &[Node]);
}

impl<E: CoreLifecycle + DialogCommands> LifecycleDialogs<E> for () {
    fn acknowledge_dialogs(
        &mut self,
        engine: &mut E,
        shown: Acknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        engine.acknowledge_dialogs(shown)
    }

    fn set_presented_dialogs(&mut self, engine: &mut E, open: &[Node]) {
        engine.set_presented_dialogs(open)
    }
}

impl<E: CoreLifecycle, P: LifecyclePublisher<E>> Lifecycle<E, P> {
    pub fn take_publication(&mut self) -> Result<Option<P::Publication>, String> {
        self.publisher.take(&mut self.engine)
    }

    fn record(&mut self, input: SessionInput, verdict: Verdict) -> Verdict {
        self.records.push(SessionRecord {
            after_turns: self.engine.next_turn_index(),
            input,
            verdict,
        });
        verdict
    }

    #[allow(dead_code)]
    pub(crate) fn is_suspended(&self) -> bool {
        self.suspended()
    }

    #[allow(dead_code)]
    pub(crate) fn mark_presented(&mut self) {
        self.presented = true;
    }

    fn refuse_while_suspended(&mut self, session: u64, input: SessionInput) -> Verdict {
        if self.engine.lifecycle_session() != session {
            return Verdict::WrongSession;
        }
        self.record(input, Verdict::Suspended)
    }

    fn reply(
        &mut self,
        capability: &E::Capability,
        admit: impl FnOnce(&mut E) -> Verdict,
    ) -> Verdict {
        if self.suspended() {
            let info = E::info(capability);
            return self.refuse_while_suspended(info.session, SessionInput::Reply(info.ticket));
        }
        admit(&mut self.engine)
    }

    fn drive<T>(&mut self, run: impl FnOnce(&mut E, &mut P) -> T) -> T {
        if !self.engine.lifecycle_clock_selected() {
            return run(&mut self.engine, &mut self.publisher);
        }
        let before = self.engine.next_turn_index();
        let result = run(&mut self.engine, &mut self.publisher);
        for turn in self.engine.lifecycle_turns_from_mut(before) {
            if let Cause::ClockFired(firing) = &turn.cause {
                if firing.step.is_some_and(|step| step.scheduled_ms.is_some())
                    && matches!(turn.verdict, Verdict::Accepted | Verdict::CommitRefused)
                {
                    self.spent_wakes.insert(firing.arm.owner);
                }
            }
        }
        result
    }

    fn wake_verdict(&self, owner: Option<u64>, verdict: Verdict) -> Verdict {
        if verdict == Verdict::OwnerGone
            && owner.is_some_and(|owner| self.spent_wakes.contains(&owner))
        {
            Verdict::Consumed
        } else {
            verdict
        }
    }

    fn run_publisher(&mut self) -> Verdict {
        let owner = self.engine.lifecycle_queued_wake_owner();
        let verdict = self.drive(|engine, publisher| publisher.run(engine));
        self.wake_verdict(owner, verdict)
    }

    fn reconcile_posted_events(&mut self, pending: usize) {
        if self.events_before_viewports <= pending {
            return;
        }
        let mut drained = self.events_before_viewports - pending;
        self.events_before_viewports = pending;
        for vp in &mut self.viewports {
            let take = vp.events_before.min(drained);
            vp.events_before -= take;
            drained -= take;
            if drained == 0 {
                break;
            }
        }
    }

    fn run_next(&mut self) -> Verdict {
        let before = self.engine.lifecycle_posted_len();
        self.reconcile_posted_events(before);
        let Some(next) = self.viewports.front() else {
            return self.run_publisher();
        };
        if next.events_before == 0 {
            let next = self
                .viewports
                .pop_front()
                .expect("the next posted viewport");
            return self.drive(|engine, _| engine.apply_posted_viewport(next.viewport));
        }
        let verdict = self.run_publisher();
        let after = self.engine.lifecycle_posted_len();
        if after < before {
            let mut consumed = (before - after).min(self.events_before_viewports);
            self.events_before_viewports -= consumed;
            for vp in &mut self.viewports {
                let take = vp.events_before.min(consumed);
                vp.events_before -= take;
                consumed -= take;
                if consumed == 0 {
                    break;
                }
            }
        }
        verdict
    }

    fn drain_before_direct(&mut self) -> Result<(), Verdict> {
        while !self.viewports.is_empty() {
            let pending = self.viewports.len() + self.events_before_viewports;
            let verdict = self.run_next();
            if self.viewports.len() + self.events_before_viewports == pending {
                return Err(verdict);
            }
        }
        if P::SCOPED_INPUT {
            let mut before = self.engine.lifecycle_posted_len();
            while before != 0 {
                let verdict = self.run_next();
                let after = self.engine.lifecycle_posted_len();
                if after >= before {
                    return Err(verdict);
                }
                before = after;
            }
        }
        Ok(())
    }
}

impl<E: CoreLifecycle, P: LifecyclePublisher<E>> SessionLifecycle for Lifecycle<E, P> {
    fn post_session_activity(&mut self, activity: SessionActivity) -> Verdict {
        if activity == SessionActivity::Suspended && !self.presented {
            return Verdict::OutOfOrder;
        }
        if self.activity != activity {
            self.activity = activity;
            return self.record(SessionInput::Activity(activity), Verdict::Accepted);
        }
        Verdict::Accepted
    }

    fn post_viewport(&mut self, viewport: Viewport) -> Verdict {
        if !matches!(sample(viewport), Ok(Some(_))) {
            return Verdict::AppRefused;
        }
        if self.viewports.len() >= QUEUE_BOUND {
            return Verdict::QueueFull;
        }
        let pending = self.engine.lifecycle_posted_len();
        self.reconcile_posted_events(pending);
        self.viewports.push_back(PostedViewport {
            viewport,
            events_before: pending.saturating_sub(self.events_before_viewports),
        });
        self.events_before_viewports = pending;
        Verdict::Queued
    }
}

impl<E: CoreLifecycle, P: LifecyclePublisher<E>> Engine for Lifecycle<E, P> {
    type Capability = E::Capability;

    fn info(capability: &Self::Capability) -> CapabilityInfo {
        E::info(capability)
    }
    fn post(&mut self, event: Event) -> Verdict {
        self.engine.post(event)
    }
    fn post_worker(&mut self, event: Event, arrival: Option<Arrival>) -> Result<Verdict, Event> {
        self.engine.post_worker(event, arrival)
    }
    fn run(&mut self) -> Verdict {
        if self.suspended() {
            return Verdict::Suspended;
        }
        self.run_next()
    }
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        if self.suspended() {
            return Err(Verdict::Suspended);
        }
        self.drain_before_direct()?;
        self.drive(|engine, _| engine.sync(question))
    }
    fn completions_held(&self) -> bool {
        self.suspended()
    }
    fn deliver(&mut self, capability: &Self::Capability, reply: Reply) -> Verdict {
        self.reply(capability, |engine| engine.deliver(capability, reply))
    }
    fn replay_delivery(
        &mut self,
        capability: &Self::Capability,
        reply: Reply,
        arrival: Option<Arrival>,
    ) -> Verdict {
        self.reply(capability, |engine| {
            engine.replay_delivery(capability, reply, arrival)
        })
    }
    fn take_work(&mut self) -> Vec<Work<Self::Capability>> {
        if self.suspended() {
            return Vec::new();
        }
        self.engine.take_work()
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        self.engine.take_cancelled()
    }
    fn resize(&mut self, viewport: Viewport) -> Verdict {
        if self.suspended() {
            return Verdict::Suspended;
        }
        if let Err(verdict) = self.drain_before_direct() {
            return verdict;
        }
        self.drive(|engine, _| engine.resize(viewport))
    }
    fn resize_recorded(
        &mut self,
        viewport: Viewport,
        recorded: Option<Arrival>,
    ) -> (Verdict, Option<Arrival>) {
        if self.suspended() {
            return (Verdict::Suspended, None);
        }
        if let Err(verdict) = self.drain_before_direct() {
            return (verdict, None);
        }
        self.drive(|engine, _| engine.resize_recorded(viewport, recorded))
    }
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        let verdict = self.publisher.acknowledge(&mut self.engine, shown);
        self.presented |= verdict == Verdict::Accepted;
        verdict
    }
    fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
        self.publisher.refuse(&mut self.engine, shown)
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        self.publisher.take_scene(&mut self.engine)
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        if self.suspended() {
            return Err(Refusal {
                reason: Reason::Table,
                detail: "Suspended".into(),
                fix: Verdict::Suspended.fix(),
            });
        }
        self.engine.open(url)
    }
    fn url(&self) -> String {
        self.engine.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.engine.turns(from)
    }
    fn next_turn_index(&self) -> u64 {
        self.engine.next_turn_index()
    }
    fn forget_turns(&mut self, before: u64) {
        self.engine.forget_turns(before);
    }
    fn retire_step(&mut self) -> bool {
        self.engine.retire_step()
    }
}

impl<E: CoreLifecycle + Calls, P: LifecyclePublisher<E>> Calls for Lifecycle<E, P> {
    fn take_calls(&mut self) -> Vec<Call<Self::Capability>> {
        if self.suspended() {
            return Vec::new();
        }
        self.engine.take_calls()
    }
}

impl<E: CoreLifecycle + ShownInputs, P: LifecyclePublisher<E>> ShownInputs for Lifecycle<E, P> {
    fn shown_identity(&mut self) -> ShownIdentity {
        self.engine.shown_identity()
    }

    fn post_shown(
        &mut self,
        identity: ShownIdentity,
        revision: u64,
        generation: u32,
        input: impl Into<ShownInput>,
    ) -> Verdict {
        self.engine
            .post_shown(identity, revision, generation, input)
    }
}

impl<E: CoreLifecycle + Deadlines, P: LifecyclePublisher<E>> Deadlines for Lifecycle<E, P> {
    fn live_clock(&mut self, now_ms: Box<dyn FnMut() -> f64>) -> Verdict {
        if self.suspended() {
            return Verdict::Suspended;
        }
        self.engine.live_clock(now_ms)
    }

    fn deadline(&self) -> Option<Deadline> {
        self.engine.deadline()
    }

    fn armed_deadline(&mut self) -> Option<ArmedDeadline> {
        if self.suspended() {
            return None;
        }
        self.engine.armed_deadline()
    }

    fn post_deadline(&mut self, arm: ArmedDeadline, now_ms: f64) -> Verdict {
        if self.suspended() {
            return self.refuse_while_suspended(
                arm.construction.session,
                SessionInput::Wake { arm, now_ms },
            );
        }
        let verdict = self.engine.post_deadline(arm, now_ms);
        self.wake_verdict(Some(arm.owner), verdict)
    }
}

impl<E: CoreLifecycle, P: LifecycleDialogs<E>> DialogCommands for Lifecycle<E, P> {
    fn acknowledge_dialogs(
        &mut self,
        shown: Acknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        let commands = self
            .publisher
            .acknowledge_dialogs(&mut self.engine, shown)?;
        self.presented = true;
        Ok(commands)
    }

    fn set_presented_dialogs(&mut self, open: &[Node]) {
        self.publisher.set_presented_dialogs(&mut self.engine, open)
    }
}

impl<E: CoreLifecycle + InsetViewport, P: LifecyclePublisher<E>> InsetViewport for Lifecycle<E, P> {
    fn resize_with_insets(&mut self, viewport: Viewport, insets: SafeAreaInsets) -> Verdict {
        if self.suspended() {
            return Verdict::Suspended;
        }
        if let Err(verdict) = self.drain_before_direct() {
            return verdict;
        }
        self.drive(|engine, _| engine.resize_with_insets(viewport, insets))
    }

    fn resize_with_window_insets(
        &mut self,
        viewport: Viewport,
        insets: SafeAreaInsets,
        window: exact_engine_api::WindowInsets,
    ) -> Verdict {
        if self.suspended() {
            return Verdict::Suspended;
        }
        if let Err(verdict) = self.drain_before_direct() {
            return verdict;
        }
        self.drive(|engine, _| engine.resize_with_window_insets(viewport, insets, window))
    }
}

impl<E: CoreLifecycle + exact_engine_api::EnvViewport, P: LifecyclePublisher<E>>
    exact_engine_api::EnvViewport for Lifecycle<E, P>
{
    fn resize_with_sample(&mut self, sample: exact_engine_api::ViewportSample) -> Verdict {
        if self.suspended() {
            return Verdict::Suspended;
        }
        if let Err(verdict) = self.drain_before_direct() {
            return verdict;
        }
        self.drive(|engine, _| engine.resize_with_sample(sample))
    }
}
