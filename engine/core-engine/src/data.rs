use super::*;
#[cfg(all(feature = "app-modules", not(exact_core_no_std)))]
mod subscriptions;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_core::door::DoorVerdict;
use exact_core::CoreVerdict;
use exact_core_plan::{ActionError, TicketState, WorkCapability};

#[derive(Clone, Debug)]
pub struct Capability {
    pub(super) record: WorkCapability,
    info: CapabilityInfo,
    stamp: reply_authority::ReplyStamp,
}

impl Capability {
    pub fn ticket(&self) -> Ticket {
        self.record.ticket()
    }

    pub fn info(&self) -> CapabilityInfo {
        self.info.clone()
    }
}

/// Products without sources link no delivery, release or replay handlers.
pub trait DataPath {
    /// Check the owner before handing queued HTTP work to a transport in the same turn.
    fn http_owner(&self, _: &Capability) -> Option<HttpOwner<'_>> {
        None
    }
    fn deliver_reply(&mut self, cap: &Capability, reply: Reply) -> Verdict;
    #[cfg(feature = "ssr")]
    fn deliver_reply_unlanded(&mut self, cap: &Capability, reply: Reply) -> Verdict;
    fn check_reply_admitted(&self, cap: &Capability) -> Result<(), Verdict>;
    #[cfg(not(exact_core_no_std))]
    fn replay_delivered(
        &mut self,
        cap: &Capability,
        reply: Reply,
        arrival: Option<Arrival>,
    ) -> Verdict;
    fn issued_deadline(&self) -> Option<Deadline>;
    fn clock_due(&mut self, by_ms: Option<f64>) -> Option<Verdict>;
    #[cfg(not(exact_core_no_std))]
    fn clock_due_armed(
        &mut self,
        arm: &ArmedDeadline,
        end: f64,
        arrival: Option<Arrival>,
    ) -> (Verdict, bool);
    fn live_due(&mut self, arrival_ms: f64);
    fn released_http(&mut self) -> Vec<Work<Capability>>;
    fn released_calls(&mut self) -> Vec<Call<Capability>>;
    fn cancelled_work(&mut self) -> Vec<Ticket>;
    fn work_events(&mut self) -> exact_core_plan::WorkEvents;
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32> DataPath
    for CoreEngine<false, EDITS, ROUTES, SELECT>
{
    fn deliver_reply(&mut self, _: &Capability, _: Reply) -> Verdict {
        Verdict::UnknownCapability
    }
    #[cfg(feature = "ssr")]
    fn deliver_reply_unlanded(&mut self, _: &Capability, _: Reply) -> Verdict {
        Verdict::UnknownCapability
    }
    fn check_reply_admitted(&self, cap: &Capability) -> Result<(), Verdict> {
        Err(if cap.info.session != self.view.scene.session() {
            Verdict::WrongSession
        } else {
            Verdict::UnknownCapability
        })
    }
    #[cfg(not(exact_core_no_std))]
    fn replay_delivered(&mut self, _: &Capability, _: Reply, _: Option<Arrival>) -> Verdict {
        Verdict::UnknownCapability
    }
    fn issued_deadline(&self) -> Option<Deadline> {
        if const { SELECT & (exact_core_plan::TIMERS | exact_core_plan::CARRIED) != 0 } {
            self.session_deadline()
        } else {
            None
        }
    }
    fn clock_due(&mut self, by_ms: Option<f64>) -> Option<Verdict> {
        if const { SELECT & (exact_core_plan::TIMERS | exact_core_plan::CARRIED) != 0 } {
            self.run_clock_due(by_ms)
        } else {
            None
        }
    }
    #[cfg(not(exact_core_no_std))]
    fn clock_due_armed(
        &mut self,
        arm: &ArmedDeadline,
        end: f64,
        arrival: Option<Arrival>,
    ) -> (Verdict, bool) {
        if const { SELECT & (exact_core_plan::TIMERS | exact_core_plan::CARRIED) != 0 } {
            self.drive_due_with_live(end, Some((arm, arrival)), None)
        } else {
            (Verdict::Accepted, false)
        }
    }
    fn live_due(&mut self, arrival_ms: f64) {
        if const { SELECT & (exact_core_plan::TIMERS | exact_core_plan::CARRIED) != 0 } {
            self.run_live_due(arrival_ms);
        }
    }
    fn released_http(&mut self) -> Vec<Work<Capability>> {
        Vec::new()
    }
    fn released_calls(&mut self) -> Vec<Call<Capability>> {
        Vec::new()
    }
    fn cancelled_work(&mut self) -> Vec<Ticket> {
        Vec::new()
    }
    fn work_events(&mut self) -> exact_core_plan::WorkEvents {
        exact_core_plan::WorkEvents::default()
    }
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32> DataPath
    for CoreEngine<true, EDITS, ROUTES, SELECT>
{
    fn deliver_reply(&mut self, cap: &Capability, reply: Reply) -> Verdict {
        CoreEngine::deliver_reply(self, cap, reply)
    }
    #[cfg(feature = "ssr")]
    fn deliver_reply_unlanded(&mut self, cap: &Capability, reply: Reply) -> Verdict {
        CoreEngine::deliver_reply_with_land(self, cap, reply, false)
    }
    fn check_reply_admitted(&self, cap: &Capability) -> Result<(), Verdict> {
        CoreEngine::check_reply_admitted_data(self, cap)
    }
    fn http_owner(&self, cap: &Capability) -> Option<HttpOwner<'_>> {
        self.live_http(cap)
    }
    #[cfg(not(exact_core_no_std))]
    fn replay_delivered(
        &mut self,
        cap: &Capability,
        reply: Reply,
        arrival: Option<Arrival>,
    ) -> Verdict {
        CoreEngine::replay_deliver_reply(self, cap, reply, arrival)
    }
    fn issued_deadline(&self) -> Option<Deadline> {
        self.session_deadline()
    }
    fn clock_due(&mut self, by_ms: Option<f64>) -> Option<Verdict> {
        self.run_clock_due(by_ms)
    }
    #[cfg(not(exact_core_no_std))]
    fn clock_due_armed(
        &mut self,
        arm: &ArmedDeadline,
        end: f64,
        arrival: Option<Arrival>,
    ) -> (Verdict, bool) {
        self.drive_due_with_live(end, Some((arm, arrival)), None)
    }
    fn live_due(&mut self, arrival_ms: f64) {
        self.run_live_due(arrival_ms);
    }
    fn released_http(&mut self) -> Vec<Work<Capability>> {
        CoreEngine::released_http(self)
    }
    fn released_calls(&mut self) -> Vec<Call<Capability>> {
        Calls::take_calls(self)
    }
    fn cancelled_work(&mut self) -> Vec<Ticket> {
        let cancelled = self
            .session
            .as_mut()
            .map_or_else(Vec::new, |s| s.take_cancelled());
        if let Some(store) = self.kept.as_deref_mut() {
            for ticket in &cancelled {
                store.conditional.remove(ticket);
            }
        }
        cancelled
    }
    fn work_events(&mut self) -> exact_core_plan::WorkEvents {
        self.session
            .as_mut()
            .map_or_else(exact_core_plan::WorkEvents::default, |s| s.work_events())
    }
}

/// Outbound `postMessage(text, target)` command emitted by a committed action (`LLP 1221.000` D4.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceMessage {
    pub target: String,
    pub text: String,
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<false, EDITS, ROUTES, SELECT>
{
    pub fn set_window_page(&mut self, _focused: bool, _kept: bool, _restores: u16) -> Verdict {
        Verdict::Accepted
    }

    pub fn set_window_focus(&mut self, _focused: bool) -> Verdict {
        Verdict::Accepted
    }

    /// Data-free products carry no `exactSurface(name)` records.
    pub fn set_surface_record(&mut self, _name: &str, _json: Option<&str>) -> Verdict {
        Verdict::Dropped
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Deliver each committed clipboard argument in action order.
    pub fn take_clipboard_writes(&mut self, mut write: impl FnMut(&str)) {
        if let Some(session) = self.session.as_mut() {
            let plan = &self.plan;
            let copy = |name: &str| exact_core_plan::clipboard_command(plan, name);
            for (name, args) in session.drain_matching_commands(copy) {
                let text = match (plan.module_named(&name), args.as_slice()) {
                    (None, [value]) => value.as_str(),
                    (Some(_), [exact_plan::Value::Record(fields)]) if fields.len() == 1 => {
                        fields[0].as_str()
                    }
                    _ => None,
                };
                if let Some(text) = text {
                    write(text);
                }
            }
        }
    }

    /// Deliver committed cues in action order as indices into [`exact_plan::HAPTIC_KINDS`].
    pub fn take_haptics(&mut self, mut emit: impl FnMut(u8)) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        for args in session.drain_named_commands("haptic") {
            let [kind] = args.as_slice() else { continue };
            let Some(kind) = kind.as_str() else { continue };
            // Computed strings can fall outside the vocabulary checked for literals.
            if let Some(code) = exact_plan::HAPTIC_KINDS
                .iter()
                .position(|&name| name == kind)
            {
                emit(code as u8);
            }
        }
    }

    /// Drains queued `postMessage(text, target)` commands in FIFO order (`LLP 1221.000` D4.3).
    pub fn take_surface_messages(&mut self) -> Vec<crate::SurfaceMessage> {
        core::mem::take(&mut self.window.surface_messages)
    }

    /// Pops the oldest queued `postMessage(text, target)` command in FIFO order.
    pub fn pop_surface_message(&mut self) -> Option<crate::SurfaceMessage> {
        if self.window.surface_messages.is_empty() {
            None
        } else {
            Some(self.window.surface_messages.remove(0))
        }
    }

    fn session_deadline(&self) -> Option<Deadline> {
        let session = self.session.as_ref()?;
        let (at_ms, _) = session.due_for_clock(self.timing.clock.is_some())?;
        Some(Deadline {
            at_ms,
            now_ms: session.now(),
            tolerance_ms: 0.,
        })
    }

    fn run_clock_due(&mut self, by_ms: Option<f64>) -> Option<Verdict> {
        let first = self.session_deadline()?;
        if by_ms.is_none() && self.timing.clock.is_some() {
            return None;
        }
        #[cfg_attr(exact_core_no_std, allow(unused_mut))]
        let mut end = self.timing.cutoff(first, by_ms)?;
        #[cfg(not(exact_core_no_std))]
        let live_end = if by_ms.is_some() && self.timing.clock.is_some() {
            if let Some(live) = self.read_live_now() {
                end = end.max(live);
            }
            Some(end)
        } else {
            None
        };
        #[cfg(exact_core_no_std)]
        let live_end = None;
        if first.at_ms > end {
            return None;
        }
        let (verdict, halted) = self.drive_due_with_live(end, None, live_end);
        if !halted {
            let session = self.session.as_mut().unwrap();
            let remaining = end - session.now();
            if remaining > 0. {
                session
                    .advance(remaining)
                    .expect("validated clock interval");
                self.record(
                    Cause::Event(Event::Clock {
                        by_ms: Some(remaining),
                    }),
                    Verdict::Accepted,
                    Vec::new(),
                );
            }
        }
        Some(verdict)
    }

    fn run_live_due(&mut self, arrival_ms: f64) {
        let Some(first) = self.session_deadline() else {
            return;
        };
        #[cfg(not(exact_core_no_std))]
        if self.timing.arm.uncaptured_live && !self.timing.arm.selected {
            let is_timer = self
                .session
                .as_ref()
                .and_then(|s| s.due_for_clock(true))
                .is_some_and(|(_, due)| {
                    !matches!(
                        due,
                        exact_core_plan::Due::Then(_) | exact_core_plan::Due::Queue(_)
                    )
                });
            if is_timer {
                return;
            }
        }
        if !(first.at_ms..=exact_core_plan::MAX_CLOCK).contains(&arrival_ms) {
            return;
        }
        let Some(sample) = self.timing.clock.as_mut().map(|clock| clock()) else {
            return;
        };
        let now = if (first.now_ms..=exact_core_plan::MAX_CLOCK).contains(&sample) {
            sample
        } else {
            first.now_ms
        };
        self.drive_due_with_live(arrival_ms.min(now), None, None);
    }

    pub(super) fn drive_due_with_live(
        &mut self,
        end: f64,
        armed: Option<(&ArmedDeadline, Option<Arrival>)>,
        pre_sampled_live: Option<f64>,
    ) -> (Verdict, bool) {
        let mut result = Verdict::Accepted;
        let mut halted = false;
        let live = self.timing.clock.is_some();
        #[cfg(not(exact_core_no_std))]
        let live_start = if live {
            pre_sampled_live.or_else(|| self.read_live_now())
        } else {
            None
        };
        #[cfg(exact_core_no_std)]
        let live_start: Option<f64> = {
            let _ = pre_sampled_live;
            None
        };
        let cutoff = live_start.map_or(end, |sample| end.min(sample));
        // Only a nonempty batch reads frames. Each firing sees the same publication.
        #[cfg(not(exact_core_no_std))]
        let mut first = true;
        let mut any_routed = false;
        let mut any_reset = false;
        let mut due_opened = Vec::new();
        let mut live_fired: Vec<(usize, exact_core_plan::Due, f64)> = Vec::new();
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        let mut dev_turns: Vec<(
            usize,
            u64,
            Option<String>,
            Vec<(String, String)>,
            Vec<Option<u64>>,
        )> = Vec::new();
        // Bound total commits across timestamps on `Event::Clock` seeks as well as live advances,
        // while keeping armed `post_deadline` seeks resumable up to their existing per-timestamp cap.
        let limit_total = live || armed.is_none();
        let seek = self.timing.authored_seek();
        let completed = self.session.as_mut().unwrap().visit_clock_batch(
            cutoff,
            limit_total,
            live,
            seek.map_or(0, |(_, fired)| fired),
            |session, at, due, through| {
                #[cfg(not(exact_core_no_std))]
                if first {
                    first = false;
                    Self::refresh_frames(session, &mut self.view, &self.inspect, &self.admitted);
                }
                let index = self.log.forgotten + self.log.turns.len() as u64;
                #[cfg(all(
                    feature = "development",
                    not(exact_core_no_std),
                    not(exact_core_product)
                ))]
                let (old_slots, handler_name) = if self.inspect.dev.is_some() {
                    let old = self
                        .plan
                        .slots
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.owner.is_none())
                        .filter_map(|(i, s)| {
                            let val = session.slot(exact_plan::SlotsId(i as u32))?;
                            let mut text = String::new();
                            exact_core_plan::untyped(val, &mut text);
                            Some((self.plan.str(s.name).to_string(), text))
                        })
                        .collect();
                    let handler = match due {
                        exact_core_plan::Due::Timer(i) => {
                            let a = self.plan.timers[i].action;
                            Some(self.plan.str(self.plan.action(a).name).to_owned())
                        }
                        exact_core_plan::Due::Then(i) => self.plan.mutations[i]
                            .then
                            .map(|a| self.plan.str(self.plan.action(a).name).to_owned()),
                        _ => None,
                    };
                    (old, handler)
                } else {
                    (Vec::new(), None)
                };
                #[cfg(not(exact_core_no_std))]
                session.clear_last_write_pcs();
                let by = (at - session.now()).max(0.);
                let target_now = live_start.unwrap_or(at);
                let advance_by = (target_now - session.now()).max(0.);
                session
                    .advance(advance_by)
                    .expect("validated clock interval");
                #[cfg(all(
                    feature = "development",
                    not(exact_core_no_std),
                    not(exact_core_product)
                ))]
                let mut write_pcs = Vec::new();
                let (verdict, writes) = match session.run_due_at(live, cutoff) {
                    Ok(slots) => {
                        let routed = ROUTES && self.plan.router.is_some_and(|s| slots.contains(&s));
                        if routed {
                            any_routed = true;
                            routing::reproject::<DATA, ROUTES, SELECT>(
                                &self.plan,
                                session,
                                self.window.split_geometry(),
                                &mut self.url,
                                &mut self.view.entries,
                                &self.view.covered,
                            );
                        }
                        let (did_reset, opened) =
                            Self::collect_window_commit(session, &mut self.view, &self.window);
                        any_reset |= did_reset;
                        due_opened.extend(opened);
                        self.view.status.changed(routed);
                        let writes = slots
                            .into_iter()
                            .map(|id| {
                                #[cfg(all(
                                    feature = "development",
                                    not(exact_core_no_std),
                                    not(exact_core_product)
                                ))]
                                write_pcs.push(session.last_write_pc(id));
                                journal::write(
                                    &self.plan,
                                    id,
                                    session.slot(id).expect("committed slot"),
                                )
                            })
                            .collect();
                        (Verdict::Accepted, writes)
                    }
                    Err(error) => {
                        let action = match due {
                            exact_core_plan::Due::Then(i) => self.plan.mutations[i].then,
                            exact_core_plan::Due::Queue(_) => None,
                            exact_core_plan::Due::Timer(i) => {
                                halted = true;
                                Some(self.plan.timers[i].action)
                            }
                            exact_core_plan::Due::Poll(_) | exact_core_plan::Due::LiveTime => None,
                        };
                        let (reason, verdict) = refusal::Reason::delivery(action, error);
                        self.log.refused.push((index, reason));
                        if result == Verdict::Accepted {
                            result = verdict;
                        }
                        (verdict, Vec::new())
                    }
                };
                let (cause, arrival) = match armed {
                    Some((arm, arrival)) => (
                        Cause::ClockFired(Box::new(ClockFiring {
                            arm: *arm,
                            now_ms: target_now,
                            step: Some(ClockStep {
                                scheduled_ms: Some(at),
                                by_ms: by,
                            }),
                            live: live_start.map(|s| exact_engine_api::LiveClockStep {
                                cutoff_ms: cutoff,
                                samples: vec![s],
                            }),
                            arrival,
                        })),
                        arrival,
                    ),
                    None => (Cause::Event(Event::Clock { by_ms: Some(by) }), None),
                };
                let turn_pos = self.log.turns.len();
                let effects = session.take_work_events();
                // Finish simultaneous callbacks before handing the work to the test host.
                if seek.is_some() && !effects.released.is_empty() {
                    *through = at;
                    halted = true;
                }
                journal::record_with_arrival(
                    &mut self.log.turns,
                    index,
                    &self.url,
                    cause,
                    verdict,
                    writes,
                    effects,
                    arrival,
                );
                #[cfg(all(
                    feature = "development",
                    not(exact_core_no_std),
                    not(exact_core_product)
                ))]
                if Self::dev_turn(&mut self.inspect, session, &mut self.view, &self.admitted) {
                    dev_turns.push((turn_pos, index, handler_name, old_slots, write_pcs));
                }
                #[cfg(not(exact_core_no_std))]
                self.timing.arm.commit_arrival(arrival);
                if live && verdict == Verdict::Accepted {
                    live_fired.push((turn_pos, due, at));
                }
                verdict == Verdict::Accepted
            },
        );
        #[cfg(not(exact_core_no_std))]
        if live && !live_fired.is_empty() {
            let done = pre_sampled_live.or_else(|| self.read_live_now());
            if let Some(done) = done {
                if let Some(session) = self.session.as_mut() {
                    let rem = (done - session.now()).max(0.);
                    if rem > 0. {
                        let _ = session.advance(rem);
                    }
                    for &(pos, due, at) in &live_fired {
                        session.reschedule_live_due(due, at, done, cutoff);
                        if let Some(turn) = self.log.turns.get_mut(pos) {
                            if let Cause::ClockFired(firing) = &mut turn.cause {
                                if let Some(live_info) = firing.live.as_mut() {
                                    live_info.samples.push(done);
                                }
                            }
                        }
                    }
                }
            }
        }
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        for (pos, index, handler_name, old_slots, write_pcs) in dev_turns {
            let mut writes = self
                .log
                .turns
                .get_mut(pos)
                .map(|t| core::mem::take(&mut t.writes))
                .unwrap_or_default();
            self.attach_write_sources(&mut writes, &write_pcs);
            let write_count = writes.len();
            if let Some(turn) = self.log.turns.get_mut(pos) {
                turn.writes = writes;
            }
            self.record_dev_detail(index, None, handler_name.clone(), write_count);
            self.patch_dev_detail(index, None, handler_name, old_slots, false);
        }
        self.apply_window_commit(any_routed, any_reset, due_opened);
        if !completed && result == Verdict::Accepted {
            result = Verdict::CommitRefused;
        }
        (result, !completed || halted)
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn replay_single_clock_step(
        &mut self,
        firing: &ClockFiring,
        step: ClockStep,
    ) -> Verdict {
        let live = firing.live.is_some();
        let (cutoff, start_now, end_now) = match &firing.live {
            Some(info) => {
                let [start, .., end] = info.samples.as_slice() else {
                    return Verdict::StaleGeneration;
                };
                (info.cutoff_ms, *start, *end)
            }
            None => (firing.now_ms, firing.now_ms, firing.now_ms),
        };
        self.sync_geometry_frames();
        let session = self.session.as_mut().expect("open session");
        let scheduled = session.due_for_clock(live).filter(|(at, _)| *at <= cutoff);
        if scheduled.map(|(at, _)| at) != step.scheduled_ms {
            return Verdict::StaleGeneration;
        }
        let advance_by = (start_now - session.now()).max(0.);
        if advance_by > 0. {
            let _ = session.advance(advance_by);
        }
        let index = self.log.forgotten + self.log.turns.len() as u64;
        let mut any_routed = false;
        let mut any_reset = false;
        let mut due_opened = Vec::new();
        #[cfg(all(feature = "development", not(exact_core_product)))]
        let mut write_pcs = Vec::new();
        #[cfg_attr(
            not(all(feature = "development", not(exact_core_product))),
            allow(unused_mut)
        )]
        let (verdict, mut writes) = if let Some((at, due)) = scheduled {
            session.clear_last_write_pcs();
            let outcome = match session.run_due_at(live, cutoff) {
                Ok(slots) => {
                    let routed = ROUTES && self.plan.router.is_some_and(|s| slots.contains(&s));
                    if routed {
                        any_routed = true;
                        routing::reproject::<DATA, ROUTES, SELECT>(
                            &self.plan,
                            session,
                            self.window.split_geometry(),
                            &mut self.url,
                            &mut self.view.entries,
                            &self.view.covered,
                        );
                    }
                    let (did_reset, opened) =
                        Self::collect_window_commit(session, &mut self.view, &self.window);
                    any_reset |= did_reset;
                    due_opened.extend(opened);
                    self.view.status.changed(routed);
                    let writes = slots
                        .into_iter()
                        .map(|id| {
                            #[cfg(all(feature = "development", not(exact_core_product)))]
                            write_pcs.push(session.last_write_pc(id));
                            journal::write(
                                &self.plan,
                                id,
                                session.slot(id).expect("committed slot"),
                            )
                        })
                        .collect();
                    (Verdict::Accepted, writes)
                }
                Err(error) => {
                    let action = match due {
                        exact_core_plan::Due::Then(i) => self.plan.mutations[i].then,
                        exact_core_plan::Due::Timer(i) => Some(self.plan.timers[i].action),
                        _ => None,
                    };
                    let (reason, verdict) = refusal::Reason::delivery(action, error);
                    self.log.refused.push((index, reason));
                    (verdict, Vec::new())
                }
            };
            if live && outcome.0 == Verdict::Accepted {
                let rem = (end_now - session.now()).max(0.);
                if rem > 0. {
                    let _ = session.advance(rem);
                }
                session.reschedule_live_due(due, at, end_now, cutoff);
            }
            outcome
        } else {
            let rem = (end_now - session.now()).max(0.);
            if rem > 0. {
                let _ = session.advance(rem);
            }
            (Verdict::Accepted, Vec::new())
        };
        let effects = session.take_work_events();
        #[cfg(all(feature = "development", not(exact_core_product)))]
        self.attach_write_sources(&mut writes, &write_pcs);
        journal::record_with_arrival(
            &mut self.log.turns,
            index,
            &self.url,
            Cause::ClockFired(Box::new(firing.clone())),
            verdict,
            writes,
            effects,
            firing.arrival,
        );
        self.timing.arm.commit_arrival(firing.arrival);
        self.apply_window_commit(any_routed, any_reset, due_opened);
        verdict
    }
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<true, EDITS, ROUTES, SELECT>
{
    pub(super) fn capability(&mut self, record: WorkCapability) -> Capability {
        let (info, stamp) = self
            .reply_epoch
            .as_mut()
            .expect("selected data carrier")
            .issue_for_owner(self.view.scene.session(), record.ticket(), record.ticket());
        Capability {
            record,
            info,
            stamp,
        }
    }

    /// A read-only check for hosts cancelling work as its owning screen retires.
    /// Delivery checks the capability again before applying a reply.
    pub fn accepts_reply(&self, cap: &Capability) -> bool {
        self.check_reply_admitted_data(cap).is_ok()
    }

    fn check_reply_admitted_data(&self, cap: &Capability) -> Result<(), Verdict> {
        if cap.info.session != self.view.scene.session() {
            return Err(Verdict::WrongSession);
        }
        let (Some(session), Some(epoch)) = (&self.session, &self.reply_epoch) else {
            return Err(Verdict::StaleGeneration);
        };
        let verdict = epoch.admit(self.view.scene.session(), &cap.info, &cap.stamp, |ticket| {
            let verdict = match session.work_state(cap.record) {
                TicketState::Live => Verdict::Queued,
                TicketState::Consumed => Verdict::Consumed,
                TicketState::Cancelled => Verdict::Cancelled,
                TicketState::Unknown => return None,
            };
            Some((ticket, verdict))
        });
        if verdict == Verdict::Queued {
            Ok(())
        } else {
            Err(verdict)
        }
    }

    pub(super) fn deliver_reply(&mut self, cap: &Capability, reply: Reply) -> Verdict {
        let ticket = cap.record.ticket();
        #[cfg(not(exact_core_no_std))]
        let live_reply = cap.info.session == self.view.scene.session()
            && self
                .session
                .as_ref()
                .is_some_and(|session| matches!(session.work_state(cap.record), TicketState::Live));
        #[cfg(not(exact_core_no_std))]
        let live_now = if live_reply {
            self.read_live_now()
        } else {
            None
        };
        #[cfg(exact_core_no_std)]
        let live_now = None;
        #[cfg(not(exact_core_no_std))]
        let arrival = live_now.and_then(|t| {
            Arrival::try_from(t)
                .ok()
                .and_then(|a| a.with_observation(t).ok())
        });
        #[cfg(not(exact_core_no_std))]
        let has_timer_or_poll_due = |engine: &Self, cutoff: f64| {
            engine
                .session
                .as_ref()
                .and_then(|s| s.due_for_clock(true))
                .is_some_and(|(at, due)| {
                    at <= cutoff
                        && !matches!(
                            due,
                            exact_core_plan::Due::Then(_) | exact_core_plan::Due::Queue(_)
                        )
                })
        };
        #[cfg(not(exact_core_no_std))]
        if let Some(now) = live_now {
            if has_timer_or_poll_due(self, now) {
                if let Some(arm) = self.internal_arm() {
                    let _ = self.drive_due_with_live(now, Some((&arm, arrival)), Some(now));
                    self.timing.arm.retire();
                }
            }
            if let Some(session) = self.session.as_mut() {
                let by = (now - session.now()).max(0.);
                if by > 0. {
                    let _ = session.advance(by);
                }
                session.set_change_key(Some(now));
            }
        }
        #[cfg(all(feature = "development", not(exact_core_product)))]
        let old_slots = self.dev_snapshot_slots();
        let (verdict, writes) = self.land_reply(cap, reply, live_now);
        #[cfg(not(exact_core_no_std))]
        if let Some(session) = self.session.as_mut() {
            session.set_change_key(None);
        }
        #[cfg(test)]
        if verdict == Verdict::CommitRefused
            && self.tests.seed == crate::Seed::RefusalDropsProjection
        {
            self.view.last = None;
        }
        #[cfg(all(test, not(exact_native)))]
        match (self.tests.seed, verdict, &mut self.view.last) {
            (crate::Seed::RefusalForgetsRoot, Verdict::CommitRefused, Some(last)) => {
                last.rows.remove(self.view.sites.roots[0]);
            }
            (crate::Seed::SpentDropsProjection, Verdict::Consumed, last) => *last = None,
            _ => {}
        }
        #[cfg(not(exact_core_no_std))]
        {
            self.record_with_arrival(Cause::Deliver(ticket), verdict, writes, arrival);
            #[cfg(all(feature = "development", not(exact_core_product)))]
            if let Some(old_slots) = old_slots {
                let turn = self.recorded() - 1;
                self.patch_dev_detail(turn, None, None, old_slots, false);
            }
            if verdict == Verdict::Accepted {
                if let Some(now) = live_now {
                    if has_timer_or_poll_due(self, now) {
                        if let Some(arm) = self.internal_arm() {
                            let _ = self.drive_due_with_live(now, Some((&arm, arrival)), Some(now));
                            self.timing.arm.retire();
                        }
                    }
                }
            }
        }
        #[cfg(exact_core_no_std)]
        self.record(Cause::Deliver(ticket), verdict, writes);
        verdict
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn replay_deliver_reply(
        &mut self,
        cap: &Capability,
        reply: Reply,
        arrival: Option<Arrival>,
    ) -> Verdict {
        let ticket = cap.record.ticket();
        let target = arrival.map(|a| a.observed_ms().unwrap_or(a.ms()));
        if let Some(session) = self.session.as_mut() {
            if let Some(now) = target {
                let by = (now - session.now()).max(0.);
                if by > 0. {
                    let _ = session.advance(by);
                }
            }
            session.set_change_key(arrival.map(|a| a.ms()));
        }
        #[cfg(all(feature = "development", not(exact_core_product)))]
        let old_slots = self.dev_snapshot_slots();
        let (verdict, writes) = self.land_reply(cap, reply, target);
        if let Some(session) = self.session.as_mut() {
            session.set_change_key(None);
        }
        self.record_with_arrival(Cause::Deliver(ticket), verdict, writes, arrival);
        #[cfg(all(feature = "development", not(exact_core_product)))]
        if let Some(old_slots) = old_slots {
            let turn = self.recorded() - 1;
            self.patch_dev_detail(turn, None, None, old_slots, false);
        }
        verdict
    }

    #[cfg(feature = "ssr")]
    pub(super) fn deliver_reply_with_land(
        &mut self,
        cap: &Capability,
        reply: Reply,
        auto_land: bool,
    ) -> Verdict {
        let ticket = cap.record.ticket();
        let (verdict, writes) = self.land_reply_mode(cap, reply, None, auto_land);
        self.record(Cause::Deliver(ticket), verdict, writes);
        verdict
    }

    pub(super) fn released_http(&mut self) -> Vec<Work<Capability>> {
        let work = self
            .session
            .as_mut()
            .map_or_else(Vec::new, |s| s.take_http());
        let mut out = Vec::with_capacity(work.len());
        for mut issued in work {
            let cap = self.capability(issued.capability);
            if !issued.work.forced {
                if let (Some(session), Some(store)) =
                    (self.session.as_ref(), self.kept.as_deref_mut())
                {
                    if let Some(exact_core_plan::WorkTarget::Resource(res_idx)) =
                        session.work_target(issued.capability)
                    {
                        if !session.is_resource_current(res_idx)
                            && exact_core_plan::kept::kept_declared(&self.plan, res_idx)
                        {
                            let has_cond = issued.work.request.headers.iter().any(|(k, _)| {
                                k.eq_ignore_ascii_case("if-none-match")
                                    || k.eq_ignore_ascii_case("if-modified-since")
                            });
                            if !has_cond {
                                if let Some(args) = session.resource_asked(res_idx) {
                                    if let Some(key) = exact_core_plan::kept::request_key_scoped(
                                        &self.plan,
                                        res_idx,
                                        args,
                                        store.image.account_key.as_deref(),
                                    ) {
                                        if let Some(entry) =
                                            store.image.entry_by_key(&self.plan, res_idx, key)
                                        {
                                            let mut attached = false;
                                            if let Some(etag) = &entry.etag {
                                                issued
                                                    .work
                                                    .request
                                                    .headers
                                                    .push(("If-None-Match".into(), etag.clone()));
                                                attached = true;
                                            }
                                            if let Some(lm) = &entry.last_modified {
                                                issued
                                                    .work
                                                    .request
                                                    .headers
                                                    .push(("If-Modified-Since".into(), lm.clone()));
                                                attached = true;
                                            }
                                            if attached {
                                                store
                                                    .conditional
                                                    .insert(cap.info.ticket, (res_idx, key));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            out.push(Work {
                capability: cap,
                target: issued.work.target,
                method: issued.work.request.method,
                url: issued.work.request.url,
                headers: issued.work.request.headers,
                body: issued.work.request.body,
                forced: issued.work.forced,
                cacheable: issued.work.cacheable,
            });
        }
        out
    }

    fn land_reply(
        &mut self,
        cap: &Capability,
        reply: Reply,
        sampled_now: Option<f64>,
    ) -> (Verdict, Vec<Write>) {
        self.land_reply_mode(cap, reply, sampled_now, true)
    }

    fn land_reply_mode(
        &mut self,
        cap: &Capability,
        reply: Reply,
        sampled_now: Option<f64>,
        auto_land: bool,
    ) -> (Verdict, Vec<Write>) {
        let mut writes = Vec::new();
        let empty = |verdict| (verdict, Vec::new());
        if let Err(verdict) = self.check_reply_admitted_data(cap) {
            return empty(verdict);
        }
        let Some(session) = self.session.as_mut() else {
            return empty(Verdict::StaleGeneration);
        };
        let http = session.is_http(cap.record);
        #[cfg(not(exact_core_no_std))]
        if !http {
            let extra = if self.calls.keep_finished.get() {
                self.calls.settled.get()
            } else {
                0
            };
            self.calls
                .ticket_visits
                .set(self.calls.ticket_visits.get() + 1 + extra);
            self.calls.settled.set(self.calls.settled.get() + 1);
        }
        use exact_core_plan::{WorkFailure, WorkTarget};
        #[cfg(not(exact_core_no_std))]
        session.clear_last_write_pcs();
        let target = session.work_target(cap.record).expect("admitted ticket");
        let (source, resource) = session.work_source(target);
        let mut invalid = false;
        let mut invalid_cause: Option<String> = None;
        let resp_headers: Vec<(String, String)> = match &reply {
            Reply::Response { headers, .. } if http => headers.clone(),
            _ => Vec::new(),
        };
        let forbids_keep = http && exact_core_plan::kept::forbids_keep(&resp_headers);
        let cond_kept = if http {
            self.kept
                .as_deref_mut()
                .and_then(|s| s.conditional.remove(&cap.info.ticket))
        } else {
            None
        };
        let asked_for_kept = if http {
            resource
                .filter(|&i| exact_core_plan::kept::kept_declared(&self.plan, i))
                .and_then(|i| session.resource_asked(i).map(|a| (i, a.to_vec())))
        } else {
            None
        };
        let mut resolved_from_304: Option<(usize, [u8; 32])> = None;
        let answer = match (http, reply) {
            (true, Reply::Response { status: 304, .. }) => {
                let matched = cond_kept.and_then(|(cond_res, expected_key)| {
                    if resource != Some(cond_res) {
                        return None;
                    }
                    let (_, args) = asked_for_kept.as_ref().filter(|(i, _)| *i == cond_res)?;
                    let store = self.kept.as_deref()?;
                    let current_key = exact_core_plan::kept::request_key_scoped(
                        &self.plan,
                        cond_res,
                        args,
                        store.image.account_key.as_deref(),
                    )?;
                    if current_key != expected_key {
                        return None;
                    }
                    let entry = store
                        .image
                        .entry_by_key(&self.plan, cond_res, expected_key)?;
                    Some((cond_res, expected_key, entry.value.clone()))
                });
                if let Some((cond_res, expected_key, val)) = matched {
                    resolved_from_304 = Some((cond_res, expected_key));
                    Ok(val)
                } else {
                    let row = self.plan.fetch_named(source).expect("declared HTTP source");
                    Err(WorkFailure::new(
                        "error",
                        &format!("{source}: HTTP 304 from {}", self.plan.str(row.origin)),
                        "",
                    ))
                }
            }
            (true, Reply::Response { status, body, .. }) if (200..300).contains(&status) => {
                session.http_answer(cap.record, &body)
            }
            (true, Reply::Response { status, .. }) => {
                let row = self.plan.fetch_named(source).expect("declared HTTP source");
                Err(WorkFailure::new(
                    "error",
                    &format!("{source}: HTTP {status} from {}", self.plan.str(row.origin)),
                    "",
                ))
            }
            (true, Reply::Failed { kind, message }) => {
                let code = match kind {
                    FailureKind::Network => "offline",
                    FailureKind::Timeout => "timeout",
                    FailureKind::Refused => "refused",
                    FailureKind::Status | FailureKind::Decode => "error",
                };
                Err(WorkFailure::new(code, &message, ""))
            }
            (false, Reply::Called(Err(error))) => {
                Err(WorkFailure::new(error.failure_code(), &error.message, ""))
            }
            (false, Reply::Called(Ok(bytes))) => {
                let ty = session
                    .call_type(cap.record)
                    .expect("live source signature");
                let decoded = match session.call_page_budget(cap.record) {
                    Some(room) => exact_plan::Value::from_bytes_bounded(&bytes, room),
                    None => exact_plan::Value::from_bytes(&bytes).map(Some),
                };
                match decoded.transpose() {
                    None => Err(WorkFailure::page_limit()),
                    Some(Ok(value)) if value.conforms(&self.plan, ty) => Ok(value),
                    Some(other) => {
                        invalid = true;
                        let seen = other.map_or_else(
                            |e| e.to_string(),
                            |v| {
                                let mut text = String::new();
                                exact_core_plan::untyped(&v, &mut text);
                                text
                            },
                        );
                        let why = format!(
                            "{source} answered a value that is not its declared type: {seen}"
                        );
                        invalid_cause = Some(why.clone());
                        Err(WorkFailure::new("error", &why, ""))
                    }
                }
            }
            (_, other) => {
                invalid = true;
                let why: String = if !http {
                    format!("{source} is an app call; {other:?} is not its answer")
                } else {
                    match other {
                        Reply::Called(_) => "an app call's answer was delivered to HTTP work",
                        Reply::Durable(_) => "a durable completion was delivered to HTTP work",
                        _ => "a canvas draw's answer was delivered to HTTP work",
                    }
                    .into()
                };
                invalid_cause = Some(why.clone());
                Err(WorkFailure::new("error", &why, ""))
            }
        };
        let value = answer.as_ref().ok().cloned();
        let now = sampled_now.or_else(|| self.timing.clock.as_mut().map(|clock| clock()));
        let receipt = match if auto_land {
            session.deliver_answer_at(cap.record, answer, now)
        } else {
            session.deliver_answer_unlanded(cap.record, answer, now)
        } {
            Ok(receipt) => receipt,
            Err(error) if matches!(session.work_state(cap.record), TicketState::Live) => {
                return empty(match error {
                    ActionError::Core(CoreVerdict::Door(DoorVerdict::Suspended)) => {
                        Verdict::Suspended
                    }
                    ActionError::Core(CoreVerdict::Door(_)) => Verdict::UnknownCapability,
                    _ => Verdict::QueueFull,
                });
            }
            Err(error) => {
                let reason = if invalid {
                    if let Some(why) = invalid_cause {
                        #[cfg(not(exact_core_no_std))]
                        self.calls.refusals.insert(cap.info.ticket, why.clone());
                        refusal::Reason::Message(why)
                    } else {
                        refusal::Reason::delivery(None, error).0
                    }
                } else {
                    refusal::Reason::delivery(None, error).0
                };
                self.log.refused.push((self.recorded(), reason));
                return empty(if invalid {
                    Verdict::ReplyRefused
                } else {
                    Verdict::CommitRefused
                });
            }
        };
        #[cfg(all(feature = "development", not(exact_core_product)))]
        let mut pcs = Vec::with_capacity(receipt.writes.len());
        for &slot in &receipt.writes {
            writes.push(journal::write(
                &self.plan,
                slot,
                session.slot(slot).expect("committed slot"),
            ));
            #[cfg(all(feature = "development", not(exact_core_product)))]
            pcs.push(session.last_write_pc(slot));
        }
        if let Some(answer) = value.as_ref().filter(|_| http && receipt.answer_committed) {
            if let Some((res_idx, args)) = asked_for_kept {
                if forbids_keep {
                    // `Cache-Control: no-store` or `Vary: *` forbids storage AND scrubs any stale
                    // on-disk entry for this resource (`LLP 1240.004` D2).
                    if let Some(store) = self.kept.as_deref_mut() {
                        if store.image.remove_resource(&self.plan, res_idx) {
                            store.dirty = true;
                        }
                    }
                } else if let Some((cond_res, expected_key)) = resolved_from_304 {
                    if cond_res == res_idx {
                        if let Some(store) = self.kept.as_deref_mut() {
                            if store.image.update_validators(
                                &self.plan,
                                res_idx,
                                expected_key,
                                &resp_headers,
                            ) {
                                store.dirty = true;
                            }
                        }
                    }
                } else {
                    let account_key = self
                        .kept
                        .as_deref()
                        .and_then(|s| s.image.account_key.as_deref());
                    if let Some(key) = exact_core_plan::kept::request_key_scoped(
                        &self.plan,
                        res_idx,
                        &args,
                        account_key,
                    ) {
                        let (etag, last_modified) =
                            exact_core_plan::kept::extract_validators(&resp_headers);
                        let store = self
                            .kept
                            .get_or_insert_with(|| Box::new(KeptStore::default()));
                        if store.image.record_with_validators(
                            &self.plan,
                            res_idx,
                            key,
                            answer.clone(),
                            etag,
                            last_modified,
                        ) {
                            store.dirty = true;
                        }
                    }
                }
            }
        }
        if let Some(answer) = value.as_ref().filter(|_| !http && receipt.answer_committed) {
            let landed = match target {
                WorkTarget::Member { family, .. } => {
                    session.member_call_write(family).map(|v| (family, v))
                }
                // A page reply belongs to the chain. It is never a scalar slot write.
                WorkTarget::Resource(index)
                    if SELECT & exact_core_plan::PAGINATED != 0
                        && self
                            .plan
                            .pagination(exact_plan::ResourcesId(index as u32))
                            .is_some() =>
                {
                    None
                }
                _ => resource.map(|i| (i, answer)),
            };
            if let Some((index, value)) = landed {
                let mut text = String::new();
                exact_core_plan::untyped(value, &mut text);
                writes.push(Write {
                    slot: self.plan.str(self.plan.resources[index].name).into(),
                    value: text,
                    source: None,
                });
            }
        }
        let routed =
            ROUTES && (self.plan.router).is_some_and(|slot| receipt.writes.contains(&slot));
        if routed {
            routing::reproject::<true, ROUTES, SELECT>(
                &self.plan,
                session,
                self.window.split_geometry(),
                &mut self.url,
                &mut self.view.entries,
                &self.view.covered,
            );
        }
        let (did_reset, opened) =
            Self::collect_window_commit(session, &mut self.view, &self.window);
        #[cfg(all(feature = "development", not(exact_core_product)))]
        if !pcs.is_empty() {
            self.attach_write_sources(&mut writes, &pcs);
        }
        self.view.status.changed(routed);
        self.apply_window_commit(routed, did_reset, opened);
        let verdict = if invalid {
            if let Some(why) = invalid_cause {
                #[cfg(not(exact_core_no_std))]
                self.calls.refusals.insert(cap.info.ticket, why.clone());
                self.log
                    .refused
                    .push((self.recorded(), refusal::Reason::Message(why)));
            }
            Verdict::ReplyRefused
        } else {
            receipt
                .refused
                .map_or(Verdict::Accepted, |(action, error)| {
                    let (reason, verdict) = refusal::Reason::delivery(action, error);
                    self.log.refused.push((self.recorded(), reason));
                    verdict
                })
        };
        (verdict, writes)
    }

    fn window_page(&self) -> exact_plan::page::Page {
        self.host
            .facts
            .as_ref()
            .and_then(|f| f.window_page)
            .unwrap_or_default()
    }

    /// Window activation is independent of the first responder and session activity.
    /// Keep the sample across opens, including a window opened in the background.
    pub fn set_window_focus(&mut self, focused: bool) -> Verdict {
        let page = self.window_page();
        self.set_window_page(focused, page.persisted, page.restores)
    }

    /// The host sends a complete sample. A retry can arrive after several restores.
    pub fn set_window_page(&mut self, focused: bool, kept: bool, restores: u16) -> Verdict {
        let current = self.window_page();
        let page = exact_plan::page::Page {
            has_focus: focused && !kept,
            hidden: kept,
            persisted: kept,
            restores,
            ..current
        };
        if current == page {
            return Verdict::Accepted;
        }
        if let Some(session) = self.session.as_mut() {
            match session.set_window_page(page) {
                Ok(false) => return Verdict::Accepted,
                Ok(true) => self.view.status.changed(false),
                Err(_) => return Verdict::CommitRefused,
            }
        } else if !self.plan.resources.iter().any(|row| {
            exact_core_plan::host_facts::reads_window(&self.plan, row, Some((current, page)))
        }) {
            return Verdict::Accepted;
        }
        self.host
            .facts
            .get_or_insert_with(Default::default)
            .window_page = Some(page);
        Verdict::Accepted
    }

    /// Transactionally update host-owned facts (`exactTime`, `exactDelivery`,
    /// `exactActivities`, `exactSurface`, and `<time datetime=...>` context) and
    /// re-settle any observing resources or live time elements.
    pub fn update_host_facts(
        &mut self,
        update: impl FnOnce(&mut exact_core_plan::host_facts::HostFacts),
    ) -> Verdict {
        let mut next = self
            .host
            .facts
            .as_deref()
            .or_else(|| self.session.as_ref().and_then(|s| s.host_facts()))
            .cloned()
            .unwrap_or_default();
        update(&mut next);
        let Some(session) = self.session.as_mut() else {
            self.host.facts = Some(Box::new(next));
            return Verdict::Accepted;
        };
        match session.update_host_facts(next.clone()) {
            Ok(changed) => {
                self.host.facts = Some(Box::new(next));
                if changed {
                    self.view.status.changed(false);
                }
                Verdict::Accepted
            }
            Err(_) => Verdict::CommitRefused,
        }
    }

    /// Update or clear one `exactSurface(name)` JSON record.
    ///
    /// Security invariants (LLP 1183.011 / LLP 1230 D8):
    /// - Refuses payloads over `MAX_SURFACE_BYTES` (16 MiB) before copying `json`.
    /// - When the active plan does not declare `exactSurface(name)`, ignores the update
    ///   with zero allocation / copy (unread records are not stored).
    /// - Validates JSON syntax, duplicate-key refusal, and schema conformance before storing,
    ///   preserving the previously committed record on refusal.
    pub fn set_surface_record(&mut self, name: &str, json: Option<&str>) -> Verdict {
        if let Some(text) = json {
            if text.len() > exact_core_plan::host_facts::MAX_SURFACE_BYTES {
                return Verdict::AppRefused;
            }
        }
        if !exact_core_plan::host_facts::plan_reads_surface(self.plan.as_ref(), name) {
            return Verdict::Accepted;
        }
        if let Some(text) = json {
            if !exact_core_plan::host_facts::validate_surface_record(self.plan.as_ref(), name, text)
            {
                return Verdict::AppRefused;
            }
        }
        self.update_host_facts(|facts| match json {
            Some(text) => {
                facts.surfaces.insert(name.into(), text.into());
            }
            None => {
                facts.surfaces.remove(name);
            }
        })
    }

    /// Update the wall-clock origin (`exactTime`).
    pub fn set_time(&mut self, epoch_at_zero: f64, utc_offset: f64) -> Verdict {
        if !(epoch_at_zero.is_finite()
            && epoch_at_zero >= 0.0
            && utc_offset.is_finite()
            && utc_offset.abs() <= 18.0 * 60.0)
        {
            return Verdict::AppRefused;
        }
        self.update_host_facts(|facts| {
            facts.epoch_at_zero = epoch_at_zero;
            facts.utc_offset = utc_offset;
        })
    }

    /// Update locale, time zone, and launch seed (`exactTime`).
    pub fn set_place(
        &mut self,
        locale: &str,
        format_locale: &str,
        time_zone: &str,
        seed: f64,
    ) -> Verdict {
        let whole_seed = exact_core_plan::vocab::f64_fract_is_zero(seed);
        if !(seed.is_finite() && seed >= 0.0 && whole_seed) {
            return Verdict::AppRefused;
        }
        self.update_host_facts(|facts| {
            facts.locale = locale.into();
            facts.format_locale = format_locale.into();
            facts.resolved_locale = locale.into();
            facts.time_zone = time_zone.into();
            facts.seed = seed;
        })
    }

    /// Update delivery metadata (`exactDelivery`).
    pub fn set_delivery(
        &mut self,
        delivery: exact_core_plan::host_facts::DeliveryFacts,
    ) -> Verdict {
        self.update_host_facts(|facts| facts.delivery = delivery)
    }

    /// Update activity linkage and live snapshot JSON (`exactActivities`).
    pub fn set_activities(&mut self, linked: bool, json: Option<&str>) -> Verdict {
        self.update_host_facts(|facts| {
            facts.activities_linked = linked;
            facts.activities_json = json.map(Into::into);
        })
    }
}
