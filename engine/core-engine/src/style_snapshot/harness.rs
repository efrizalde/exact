//! Dispatch, navigation, and explicit-landing hooks on [`CoreEngine`] for SSR and test harnesses
//! (compiled only under the opt-in `ssr` feature; 0 B in native/mobile products).
use crate::{journal, refusal, routing, Capability, CoreEngine, DataPath};
use exact_core_plan::Session;
use exact_engine_api::{Cause, Event, Node, Reply, Verdict};
use exact_plan::Value;

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Dispatch an authored event kind directly to a mounted `CoreEngine` node ID,
    /// returning `Ok(())` on commit or `Err(reason)` on refusal.
    pub fn dispatch_node_event(
        &mut self,
        node: Node,
        kind: exact_plan::EventKind,
        payload: Option<Value>,
    ) -> Result<(), String> {
        let slot = {
            let session = self.session.as_ref().ok_or("session ended")?;
            self.view
                .numbers
                .resolve(&session.reader(), node)
                .ok_or_else(|| format!("unknown node {node}"))?
        };
        let mut writes = Vec::new();
        let verdict = self.deliver_action(slot, kind, payload, &mut writes);
        if verdict == Verdict::Accepted {
            Ok(())
        } else {
            let detail = self
                .log
                .refused
                .last()
                .map(|(_, r)| format!("{r:?}"))
                .unwrap_or_else(|| format!("{verdict:?}"));
            Err(detail)
        }
    }

    /// Dispatch an authored event directly to a mounted node resolved by `testId`.
    pub fn dispatch_test_id_event(
        &mut self,
        test_id: &str,
        kind: exact_plan::EventKind,
        payload: Option<Value>,
    ) -> Result<(), String> {
        let slot = {
            let session = self.session.as_ref().ok_or("session ended")?;
            session
                .target(test_id)
                .ok_or_else(|| format!("unknown testId `{test_id}`"))?
        };
        let mut writes = Vec::new();
        let verdict = self.deliver_action(slot, kind, payload, &mut writes);
        if verdict == Verdict::Accepted {
            Ok(())
        } else {
            let detail = self
                .log
                .refused
                .last()
                .map(|(_, r)| format!("{r:?}"))
                .unwrap_or_else(|| format!("{verdict:?}"));
            Err(detail)
        }
    }

    /// Dispatch a multi-argument event directly to a mounted `CoreEngine` node ID.
    pub fn dispatch_node_event_args(
        &mut self,
        node: Node,
        kind: exact_plan::EventKind,
        args: &[Value],
    ) -> Result<(), String> {
        let slot = {
            let session = self.session.as_ref().ok_or("session ended")?;
            self.view
                .numbers
                .resolve(&session.reader(), node)
                .ok_or_else(|| format!("unknown node {node}"))?
        };
        let sample = self.sample_turn_clock();
        let session = self.session.as_mut().ok_or("session ended")?;
        let changed = session
            .dispatch_at_args(slot, kind, args, sample)
            .map_err(|e| format!("{e:?}"))?;
        let routed = ROUTES && self.plan.router.is_some_and(|s| changed.contains(&s));
        if routed {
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
        self.view.status.changed(routed);
        self.apply_window_commit(routed, did_reset, opened);
        Ok(())
    }

    /// Drain pending host commands emitted by committed actions.
    pub fn drain_session_commands(&mut self) -> Vec<(String, Vec<Value>)> {
        self.session
            .as_mut()
            .map_or_else(Vec::new, Session::drain_commands)
    }

    /// Apply a host-initiated navigation to `location` (bypasses `navigate` action).
    pub fn host_navigate_go(&mut self, location: &str) -> Verdict {
        let mut writes = Vec::new();
        let verdict = self.go(location, &mut writes);
        self.record(Cause::Open(self.url.clone()), verdict, writes);
        verdict
    }

    /// Apply a host-initiated back step on the current router stack.
    pub fn host_navigate_back(&mut self) -> Verdict {
        let mut writes = Vec::new();
        let verdict = self.back(&mut writes);
        self.record(Cause::Event(Event::Back), verdict, writes);
        verdict
    }

    /// Set the committed router directly (used by reload/carry test harnesses).
    pub fn set_committed_router(&mut self, router: exact_route::Router) -> Verdict {
        let mut writes = Vec::new();
        let verdict = self.set_router_value(router, &mut writes);
        self.record(Cause::Open(self.url.clone()), verdict, writes);
        verdict
    }

    /// Return the committed router struct when the plan declares a router.
    pub fn committed_router(&self) -> Option<exact_route::Router> {
        let (routes, value) = self.session.as_ref()?.route()?;
        routes.router(value)
    }

    /// Mark a mutation's queued head as deferred (stalled) or ready again.
    pub fn defer_due_mutation(&mut self, index: usize, deferred: bool) -> bool {
        self.session
            .as_mut()
            .is_some_and(|s| s.defer_due_mutation(index, deferred))
    }

    /// Snapshot of root slots, derives, and resources used to detect whether a
    /// standing commit changed state since a stalled queue head refused.
    pub fn queue_stall_basis(&self) -> Vec<Value> {
        self.session
            .as_ref()
            .map_or_else(Vec::new, Session::queue_stall_basis)
    }

    /// Run any queued `then` / `queue` continuation currently due at `now_ms`,
    /// stopping at the first refusal (matching `web/src/mutation.js` `land()`).
    /// Returns `(verdict, refused_queue_index)` so explicit-landing harnesses can
    /// stall a refused queue head until a standing commit changes state.
    pub fn land_due_now(&mut self) -> (Verdict, Option<usize>) {
        let now = self.now_ms();
        let mut any_routed = false;
        let mut any_reset = false;
        let mut due_opened = Vec::new();
        let mut result = Verdict::Accepted;
        let mut stalled_queue = None;
        while let Some((at, due)) = self.session.as_ref().and_then(Session::due) {
            if at > now
                || !matches!(
                    due,
                    exact_core_plan::Due::Then(_) | exact_core_plan::Due::Queue(_)
                )
            {
                break;
            }
            let session = self.session.as_mut().unwrap();
            let index = self.log.forgotten + self.log.turns.len() as u64;
            match session.run_due_at(false, now) {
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
                            journal::write(
                                &self.plan,
                                id,
                                session.slot(id).expect("committed slot"),
                            )
                        })
                        .collect();
                    journal::record_with_arrival(
                        &mut self.log.turns,
                        index,
                        &self.url,
                        Cause::Event(Event::Clock { by_ms: Some(0.) }),
                        Verdict::Accepted,
                        writes,
                        session.take_work_events(),
                        None,
                    );
                }
                Err(error) => {
                    let action = match due {
                        exact_core_plan::Due::Then(i) => self.plan.mutations[i].then,
                        exact_core_plan::Due::Queue(i) => {
                            stalled_queue = Some(i);
                            None
                        }
                        _ => None,
                    };
                    let (reason, verdict) = refusal::Reason::delivery(action, error);
                    self.log.refused.push((index, reason));
                    journal::record_with_arrival(
                        &mut self.log.turns,
                        index,
                        &self.url,
                        Cause::Event(Event::Clock { by_ms: Some(0.) }),
                        verdict,
                        Vec::new(),
                        session.take_work_events(),
                        None,
                    );
                    result = verdict;
                    break;
                }
            }
        }
        self.apply_window_commit(any_routed, any_reset, due_opened);
        (result, stalled_queue)
    }

    /// Deliver an HTTP/call reply without automatically draining `Due::Then` / `Due::Queue`
    /// continuations (used by explicit-landing `saves` differential tests).
    pub fn deliver_unlanded(&mut self, capability: &Capability, reply: Reply) -> Verdict {
        self.deliver_reply_unlanded(capability, reply)
    }

    /// Return the canonical asked arguments held for root resource `name`, if any.
    pub fn resource_args_by_name(&self, name: &str) -> Option<&[Value]> {
        self.session.as_ref()?.resource_asked_by_name(name)
    }
}
