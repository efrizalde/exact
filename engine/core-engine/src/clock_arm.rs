//! Armed deadlines, live-clock ordering, and journal replay for [`CoreEngine`].
use super::*;
use exact_core_plan::MAX_CLOCK;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum PostedOrder {
    #[default]
    Arrival,
    Worker(f64),
    Untimed,
    Replay,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum ClockMode {
    #[default]
    Default,
    Plain,
    Captured,
    Disabled,
}

/// Opaque queue carrier for transferring posted inputs across engine wrappers.
pub struct PostedInputs {
    items: Vec<QueuedInput>,
    #[cfg(exact_back_fence_active)]
    fences: Vec<(usize, Option<u64>)>,
    #[cfg(exact_back_fence_active)]
    auth_epoch: u64,
}

impl PostedInputs {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[derive(Default)]
pub(super) struct ClockArm {
    serial: u64,
    active: bool,
    pub(super) selected: bool,
    pub(super) mode: ClockMode,
    pub(super) uncaptured_live: bool,
    pub(super) before_open: Option<Box<dyn FnMut() -> f64>>,
    last_arrival: Option<f64>,
    pub(super) turn_sample: Option<f64>,
}

impl ClockArm {
    pub(super) fn retire(&mut self) {
        self.active = false;
    }

    pub(super) fn commit_arrival(&mut self, arrival: Option<Arrival>) {
        if let Some(at) = arrival {
            let ms = at.ms();
            self.last_arrival = Some(self.last_arrival.map_or(ms, |l| l.max(ms)));
        }
    }

    pub(super) fn owner(&self) -> Option<u64> {
        self.active.then_some(self.serial)
    }

    fn lease(&mut self) -> u64 {
        if !self.active {
            self.serial = self
                .serial
                .checked_add(1)
                .expect("clock arm identities exhausted");
            self.active = true;
        }
        self.serial
    }
}

pub(super) fn clamp_clock(sample: f64, floor: f64) -> f64 {
    if (floor..=MAX_CLOCK).contains(&sample) {
        sample
    } else {
        floor
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(super) fn session_id(&self) -> u64 {
        self.view.scene.session()
    }

    /// Number of posted inputs currently waiting in the queue.
    pub fn posted_len(&self) -> usize {
        self.queue.len()
    }

    /// Whether the posted input queue is empty.
    pub fn posted_is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Drain all currently queued inputs, preserving arrivals, shown capture flags, and fences.
    pub fn take_posted(&mut self) -> Result<PostedInputs, Verdict> {
        #[cfg(exact_back_fence_active)]
        let fences = if self.back_fences.1.is_empty() {
            Vec::new()
        } else {
            let (base, len) = (self.back_fences.0, self.queue.len());
            self.back_fences
                .1
                .drain(..)
                .filter_map(|(k, want)| {
                    let rel = usize::try_from(k.wrapping_sub(base)).ok()?;
                    (rel < len).then_some((rel, want))
                })
                .collect()
        };
        Ok(PostedInputs {
            items: self.queue.drain(..).collect(),
            #[cfg(exact_back_fence_active)]
            fences,
            #[cfg(exact_back_fence_active)]
            auth_epoch: self.window.seen_auth_epoch,
        })
    }

    /// Restore previously taken inputs onto an empty queue, refusing carriers that predate an
    /// intervening auth-fence reset when fence tracking is linked.
    pub fn restore_posted(&mut self, inputs: PostedInputs) -> Result<(), Verdict> {
        #[cfg(exact_back_fence_active)]
        {
            self.sync_auth_fence();
            if inputs.auth_epoch != self.window.seen_auth_epoch {
                return Err(Verdict::Dropped);
            }
        }
        if !self.queue.is_empty() {
            return Err(Verdict::OutOfOrder);
        }
        self.queue.extend(inputs.items);
        #[cfg(exact_back_fence_active)]
        {
            self.back_fences.1.clear();
            if !inputs.fences.is_empty() {
                let base = self.back_fences.0;
                self.back_fences.1.extend(
                    inputs
                        .fences
                        .into_iter()
                        .map(|(rel, want)| (base.wrapping_add(rel as u64), want)),
                );
            }
        }
        Ok(())
    }

    /// Configure captured clock/shown input selection explicitly.
    pub fn set_captured_mode(&mut self, clock: bool, shown: bool) {
        self.timing.arm.selected = false;
        self.timing.arm.mode = if clock {
            ClockMode::Captured
        } else if shown {
            ClockMode::Disabled
        } else {
            ClockMode::Plain
        };
        self.receiver.captured = false;
    }

    /// Configure legacy seek-only clock mode (no armed deadlines or `post_at`).
    pub fn set_plain_clock(&mut self) {
        self.timing.arm.selected = false;
        self.timing.arm.mode = ClockMode::Plain;
    }

    pub(super) fn clock_selected(&self) -> bool {
        self.timing.arm.selected || self.timing.clock.is_some()
    }

    pub(super) fn queued_wake_owner(&self) -> Option<u64> {
        self.queue
            .front()
            .and_then(|item| item.wake.map(|(arm, _)| arm.owner))
    }

    pub(super) fn turns_from_mut(&mut self, from: u64) -> &mut [Turn] {
        let start = usize::try_from(from.saturating_sub(self.log.forgotten)).unwrap_or(usize::MAX);
        self.log.turns.get_mut(start..).unwrap_or(&mut [])
    }

    pub(super) fn retire_clock_arm(&mut self) {
        self.timing.arm.retire();
    }

    pub(super) fn install_before_open_clock(&mut self) {
        if let Some(clock) = self.timing.arm.before_open.take() {
            self.timing.clock = Some(clock);
            self.timing.arm.retire();
        }
    }

    pub(super) fn lend_clock(&mut self, clock: Box<dyn FnMut() -> f64>) -> Verdict {
        if self.session.is_none() {
            self.timing.arm.before_open = Some(clock);
            return Verdict::Accepted;
        }
        self.timing.clock = Some(clock);
        self.timing.arm.retire();
        Verdict::Accepted
    }

    pub(super) fn refuses_raw_clock(&self, event: &Event) -> bool {
        matches!(event, Event::Clock { .. })
            && match self.timing.arm.mode {
                ClockMode::Plain => false,
                ClockMode::Disabled => true,
                ClockMode::Captured | ClockMode::Default => {
                    self.timing.arm.selected && self.timing.clock.is_some()
                }
            }
    }

    pub(super) fn clock_floor(&self) -> f64 {
        let now = self.session.as_ref().map_or(0., Session::now);
        let committed = self
            .timing
            .arm
            .last_arrival
            .map_or(now, |last| last.max(now));
        self.queue
            .iter()
            .filter_map(|item| item.arrival.map(Arrival::ms))
            .fold(committed, f64::max)
    }

    /// Read the live clock, clamped only against the committed session clock.
    pub(super) fn read_live_now(&mut self) -> Option<f64> {
        let floor = self.session.as_ref().map_or(0., Session::now);
        let sample = self.timing.clock.as_mut()?();
        Some(clamp_clock(sample, floor))
    }

    pub(super) fn capture_arm(&mut self) -> Option<ArmedDeadline> {
        if matches!(self.timing.arm.mode, ClockMode::Plain | ClockMode::Disabled) {
            return None;
        }
        self.timing.arm.selected = true;
        self.internal_arm()
    }

    pub(super) fn internal_arm(&mut self) -> Option<ArmedDeadline> {
        let Some(time) = self.issued_deadline() else {
            self.timing.arm.retire();
            return None;
        };
        let construction = self.receiver.epoch.construction(self.view.scene.session());
        Some(ArmedDeadline {
            time,
            construction,
            owner: self.timing.arm.lease(),
        })
    }

    fn check_wake(&self, arm: &ArmedDeadline, end: f64) -> Result<(), Verdict> {
        if matches!(self.timing.arm.mode, ClockMode::Plain | ClockMode::Disabled) {
            return Err(Verdict::AppRefused);
        }
        self.receiver.epoch.check_construction(
            self.view.scene.session(),
            &arm.construction,
            |_| true,
        )?;
        if self.timing.arm.owner() != Some(arm.owner) {
            return Err(Verdict::OwnerGone);
        }
        let now = self.session.as_ref().ok_or(Verdict::Ended)?.now();
        if !end.is_finite() || end < now || end < arm.time.at_ms || end > MAX_CLOCK {
            return Err(Verdict::AppRefused);
        }
        Ok(())
    }

    pub(super) fn queue_deadline(&mut self, arm: ArmedDeadline, now_ms: f64) -> Verdict {
        if let Err(verdict) = self.check_wake(&arm, now_ms) {
            return verdict;
        }
        if self.queue.len() >= QUEUE_BOUND {
            return Verdict::QueueFull;
        }
        let arrival = Arrival::try_from(now_ms).ok();
        self.queue.push_back(QueuedInput {
            arrival_ms: None,
            event: Event::Clock { by_ms: None },
            #[cfg(exact_native)]
            secure: false,
            captured: false,
            wake: Some((arm, now_ms)),
            arrival,
            order: PostedOrder::Arrival,
        });
        Verdict::Queued
    }

    pub(super) fn fire_deadline(&mut self, arm: ArmedDeadline, end: f64) -> Verdict {
        if let Err(verdict) = self.check_wake(&arm, end) {
            return verdict;
        }
        let arrival = Arrival::try_from(end).ok();
        let before = self.recorded();
        let (verdict, halted) = self.clock_due_armed(&arm, end, arrival);
        self.timing.arm.retire();
        if self.timing.clock.is_none() {
            if !halted && self.recorded() == before {
                let session = self.session.as_mut().expect("open session");
                let remaining = (end - session.now()).max(0.);
                let _ = session.advance(remaining);
                let now_ms = session.now();
                let firing = ClockFiring {
                    arm,
                    now_ms,
                    step: Some(ClockStep {
                        scheduled_ms: None,
                        by_ms: remaining,
                    }),
                    live: None,
                    arrival,
                };
                self.record_with_arrival(
                    Cause::ClockFired(Box::new(firing)),
                    Verdict::Accepted,
                    Vec::new(),
                    arrival,
                );
            } else if !halted {
                let session = self.session.as_mut().expect("open session");
                let remaining = (end - session.now()).max(0.);
                if remaining > 0. {
                    let _ = session.advance(remaining);
                    let now_ms = session.now();
                    let firing = ClockFiring {
                        arm,
                        now_ms,
                        step: Some(ClockStep {
                            scheduled_ms: None,
                            by_ms: remaining,
                        }),
                        live: None,
                        arrival,
                    };
                    self.record_with_arrival(
                        Cause::ClockFired(Box::new(firing)),
                        Verdict::Accepted,
                        Vec::new(),
                        arrival,
                    );
                }
            }
        }
        verdict
    }

    /// Post a new event with the host's reading on the selected session clock.
    pub fn post_at(&mut self, event: Event, at_ms: f64) -> Verdict {
        if matches!(self.timing.arm.mode, ClockMode::Plain | ClockMode::Disabled) {
            return Verdict::AppRefused;
        }
        self.sync_auth_fence();
        if !at_ms.is_finite() || at_ms < 0. || at_ms > MAX_CLOCK {
            return Verdict::AppRefused;
        }
        let floor = self.clock_floor();
        if at_ms < floor {
            return Verdict::AppRefused;
        }
        let Ok(arrival) = Arrival::try_from(at_ms) else {
            return Verdict::AppRefused;
        };
        if let Some(refused) = self.refuse_posted(&event) {
            return refused;
        }
        if self.queue.len() >= QUEUE_BOUND {
            return Verdict::QueueFull;
        }
        self.push_input(event, false, false, Some(arrival), PostedOrder::Arrival)
    }

    /// Post a shown input with the host's reading on the selected session clock.
    pub fn post_shown_at(
        &mut self,
        identity: ShownIdentity,
        revision: u64,
        generation: u32,
        input: impl Into<ShownInput>,
        at_ms: f64,
    ) -> Verdict {
        if matches!(self.timing.arm.mode, ClockMode::Plain | ClockMode::Disabled) {
            return Verdict::AppRefused;
        }
        if !at_ms.is_finite() || at_ms < 0. || at_ms > MAX_CLOCK || at_ms < self.clock_floor() {
            return Verdict::AppRefused;
        }
        let Ok(arrival) = Arrival::try_from(at_ms) else {
            return Verdict::AppRefused;
        };
        self.queue_shown(identity, revision, generation, input.into(), Some(arrival))
    }

    /// Replay a journaled event through ordinary dispatch and restore its recorded arrival.
    #[doc(hidden)]
    pub fn replay_event(&mut self, event: Event, arrival: Option<Arrival>) -> Verdict {
        if !self.queue.is_empty() {
            return Verdict::OutOfOrder;
        }
        let captured = matches!(&event, Event::Shown { .. });
        let posted = self.push_input(event, false, captured, arrival, PostedOrder::Replay);
        if posted != Verdict::Queued {
            return posted;
        }
        self.run()
    }

    /// Replay one journaled clock step against the session's schedule.
    #[doc(hidden)]
    pub fn replay_clock_step(&mut self, firing: &ClockFiring) -> Verdict {
        if self.timing.clock.is_some() {
            return Verdict::AppRefused;
        }
        if firing.arm.construction.session != self.view.scene.session() {
            return Verdict::WrongSession;
        }
        if self.session.is_none() {
            return Verdict::Ended;
        }
        let Some(step) = firing.step else {
            return Verdict::AppRefused;
        };
        if firing
            .arrival
            .is_some_and(|at| !(0. ..=MAX_CLOCK).contains(&at.ms()))
        {
            return Verdict::AppRefused;
        }
        let verdict = self.replay_single_clock_step(firing, step);
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        self.apply_authored_offsets();
        verdict
    }

    pub(super) fn post_worker_input(
        &mut self,
        event: Event,
        stamp: Option<Arrival>,
    ) -> Result<Verdict, Event> {
        self.sync_auth_fence();
        if self.queue.len() >= QUEUE_BOUND {
            return Err(event);
        }
        if let Some(refused) = self.refuse_posted(&event) {
            return Ok(refused);
        }
        let (arrival, order) = if self.timing.clock.is_some() {
            let floor_ms = self.clock_floor();
            let floor = Arrival::try_from(floor_ms).ok();
            match stamp {
                None => (floor, PostedOrder::Untimed),
                Some(s) if s.ms() > MAX_CLOCK => return Ok(Verdict::AppRefused),
                Some(s) if s.ms() < floor_ms => (floor, PostedOrder::Worker(s.ms())),
                Some(s) => (Some(s), PostedOrder::Arrival),
            }
        } else {
            match stamp {
                None => (None, PostedOrder::Untimed),
                Some(s) if s.ms() > MAX_CLOCK => return Ok(Verdict::AppRefused),
                Some(s) => (Some(s), PostedOrder::Arrival),
            }
        };
        Ok(self.push_input(event, false, false, arrival, order))
    }

    pub(super) fn push_input(
        &mut self,
        event: Event,
        _secure: bool,
        captured: bool,
        mut arrival: Option<Arrival>,
        order: PostedOrder,
    ) -> Verdict {
        if self.queue.len() == QUEUE_BOUND {
            return Verdict::QueueFull;
        }
        #[cfg(exact_native)]
        let secure = _secure || self.secure(&event);
        let mut arrival_ms = None;
        if arrival.is_none()
            && order == PostedOrder::Arrival
            && !matches!(event, Event::Clock { .. })
        {
            if self.timing.clock.is_some() {
                if !self.timing.arm.uncaptured_live || self.timing.arm.selected {
                    if let Some(now) = self.read_live_now() {
                        let stamped = now.max(self.clock_floor());
                        arrival = Arrival::try_from(stamped).ok();
                    }
                } else if DATA && self.links.data.is_some_and(|links| links.has_schedule()) {
                    arrival_ms = self.timing.clock.as_mut().map(|sample| sample());
                }
            } else if self.timing.arm.last_arrival.is_some()
                || self.queue.iter().any(|item| item.arrival.is_some())
            {
                arrival = Arrival::try_from(self.clock_floor()).ok();
            }
        }
        self.queue.push_back(QueuedInput {
            arrival_ms,
            event,
            #[cfg(exact_native)]
            secure,
            captured,
            wake: None,
            arrival,
            order,
        });
        Verdict::Queued
    }

    pub(super) fn refuse_posted(&self, event: &Event) -> Option<Verdict> {
        let is_shown = matches!(event, Event::Shown { .. });
        #[cfg(exact_native)]
        let is_shown = is_shown || matches!(event, Event::Native { .. });
        if self.receiver.captured && is_shown {
            return Some(Verdict::WrongSession);
        }
        #[cfg(exact_native)]
        if self.view.sites.submit && matches!(event, Event::Submit { .. }) {
            return Some(Verdict::WrongSession);
        }
        if self.refuses_raw_clock(event) {
            return Some(Verdict::AppRefused);
        }
        self.refused_at_posting(event)
    }

    /// Settle live due work prior to a queued timed input, caching its sampled live time and
    /// setting the session's change key for the duration of the turn.
    pub(super) fn settle_timed_arrival(
        &mut self,
        arrival: &mut Option<Arrival>,
        order: PostedOrder,
    ) -> Verdict {
        let Some(base) = *arrival else {
            return Verdict::Accepted;
        };
        if order == PostedOrder::Replay {
            let target = base.observed_ms().unwrap_or(base.ms());
            if let Some(session) = self.session.as_mut() {
                let by = (target - session.now()).max(0.);
                if by > 0. {
                    let _ = session.advance(by);
                }
                session.set_change_key(Some(base.ms()));
            }
            return Verdict::Accepted;
        }
        let Some(live) = self.read_live_now() else {
            if let Some(session) = self.session.as_mut() {
                session.set_change_key(Some(base.ms()));
            }
            return Verdict::Accepted;
        };
        if let Ok(observed) = base.with_observation(live) {
            *arrival = Some(observed);
        }
        let mut due_verdict = Verdict::Accepted;
        let cutoff = match order {
            PostedOrder::Untimed | PostedOrder::Replay => None,
            PostedOrder::Arrival => Some(base.ms().min(live)),
            PostedOrder::Worker(stamp_ms) => Some(stamp_ms.min(live)),
        };
        if let Some(cutoff) = cutoff {
            if self.issued_deadline().is_some_and(|d| d.at_ms <= cutoff) {
                if let Some(arm) = self.internal_arm() {
                    let (verdict, _) =
                        self.drive_due_with_live(cutoff, Some((&arm, *arrival)), Some(live));
                    due_verdict = verdict;
                    self.timing.arm.retire();
                }
            }
        }
        if let Some(session) = self.session.as_mut() {
            session.set_change_key(Some(base.ms()));
        }
        self.timing.arm.turn_sample = Some(live);
        due_verdict
    }

    pub(super) fn finish_timed_arrival(&mut self, committed: bool) {
        let sample = self.timing.arm.turn_sample.take();
        if let Some(session) = self.session.as_mut() {
            if committed {
                if let Some(live) = sample {
                    let by = (live - session.now()).max(0.);
                    if by > 0. {
                        let _ = session.advance(by);
                    }
                }
            }
            session.set_change_key(None);
        }
    }
}
