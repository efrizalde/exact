//! Dispatch, navigation, and explicit-landing hooks on [`CoreEngine`] for SSR and test harnesses
//! (compiled only under the opt-in `ssr` feature; 0 B in native/mobile products).
use crate::{input::WindowCommit, Capability, CoreEngine, DataPath};
use exact_core_plan::{Session, WorkTarget};
use exact_engine_api::{Call, Cause, Event, Node, Reply, Verdict};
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
        let slot = self.node_slot(node)?;
        self.dispatch_slot(slot, kind, payload)
    }

    fn node_slot(&self, node: Node) -> Result<exact_core::SlotId, String> {
        let session = self.session.as_ref().ok_or("session ended")?;
        self.view
            .numbers
            .resolve(&session.reader(), node)
            .ok_or_else(|| format!("unknown node {node}"))
    }

    /// Dispatch an authored event directly to a mounted node resolved by `testId`.
    pub fn dispatch_test_id_event(
        &mut self,
        test_id: &str,
        kind: exact_plan::EventKind,
        payload: Option<Value>,
    ) -> Result<(), String> {
        let session = self.session.as_ref().ok_or("session ended")?;
        let slot = session
            .target(test_id)
            .ok_or_else(|| format!("unknown testId `{test_id}`"))?;
        self.dispatch_slot(slot, kind, payload)
    }

    fn dispatch_slot(
        &mut self,
        slot: exact_core::SlotId,
        kind: exact_plan::EventKind,
        payload: Option<Value>,
    ) -> Result<(), String> {
        let verdict = self.deliver_action(slot, kind, payload, &mut Vec::new());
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
        let slot = self.node_slot(node)?;
        let sample = self.sample_turn_clock();
        let session = self.session.as_mut().ok_or("session ended")?;
        let changed = session
            .dispatch_at_args(slot, kind, args, sample)
            .map_err(|e| format!("{e:?}"))?;
        let windows = self.project_changes(&changed, false);
        self.apply_changes(windows);
        Ok(())
    }

    /// Journal entries kept by the session across style snapshots.
    pub fn session_journal(&self) -> &[String] {
        self.session.as_ref().map_or(&[], Session::journal)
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
        self.record(Cause::Open(self.url.clone()), verdict, writes)
    }

    /// Apply a host-initiated back step on the current router stack.
    pub fn host_navigate_back(&mut self) -> Verdict {
        let mut writes = Vec::new();
        let verdict = self.back(&mut writes);
        self.record(Cause::Event(Event::Back), verdict, writes)
    }

    /// Seed a fresh session with the visits retained across a development reload.
    pub fn open_carrying_router(
        &mut self,
        url: &str,
        router: exact_route::Router,
    ) -> Result<String, exact_engine_api::Refusal> {
        if self.session.is_some() {
            return Err(exact_engine_api::Refusal {
                reason: exact_location::Reason::Table,
                detail: "session is already open".into(),
                fix: "reload into a fresh session",
            });
        }
        self.admitted.reload_router = Some(Box::new(router));
        let opened = self.open_with_seed(url, None);
        self.admitted.reload_router = None;
        opened
    }

    /// Commit the host's next router through the session's route checks.
    pub fn set_committed_router(&mut self, router: exact_route::Router) -> Verdict {
        let mut writes = Vec::new();
        let verdict = self.set_router_value(router, &mut writes);
        self.record(Cause::Open(self.url.clone()), verdict, writes)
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
        let mut windows = WindowCommit::default();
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
            let (verdict, writes) = self.run_firing(due, false, now, &mut windows);
            let cause = Cause::Event(Event::Clock { by_ms: Some(0.) });
            result = self.record_turn(cause, verdict, writes, None);
            if result != Verdict::Accepted {
                if let exact_core_plan::Due::Queue(i) = due {
                    stalled_queue = Some(i);
                }
                break;
            }
        }
        self.apply_changes(windows);
        (result, stalled_queue)
    }

    /// Deliver an HTTP/call reply without automatically draining `Due::Then` / `Due::Queue`
    /// continuations (used by explicit-landing `saves` differential tests).
    pub fn deliver_unlanded(&mut self, capability: &Capability, reply: Reply) -> Verdict {
        self.deliver_reply_unlanded(capability, reply)
    }

    pub fn visit_baked(&mut self, adopt: impl FnMut(&str, &[Value], &Value)) {
        if let Some(session) = &mut self.session {
            session.visit_baked(adopt);
        }
    }

    /// Return the canonical asked arguments held for root resource `name`, if any.
    pub fn resource_args_by_name(&self, name: &str) -> Option<&[Value]> {
        self.session.as_ref()?.resource_asked_by_name(name)
    }
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<true, EDITS, ROUTES, SELECT>
{
    /// Publish optimistic values through the same graph as the answers they cover.
    pub fn overlay_resources(&mut self, values: Vec<(usize, Value)>) -> Result<(), String> {
        let session = self.session.as_mut().ok_or("session ended")?;
        let changed = session
            .overlay_resources(values)
            .map_err(|e| format!("{e:?}"))?;
        let windows = self.project_changes(&changed, false);
        self.apply_changes(windows);
        Ok(())
    }

    /// An app source can decide which HTTP request to send only after the call is released.
    pub fn take_source_calls(&mut self) -> Vec<(Call<Capability>, bool, Option<WorkTarget>)> {
        self.map_calls(|engine, call, forced| {
            let target = engine
                .session
                .as_ref()
                .and_then(|s| s.work_target(call.capability.record));
            (call, forced, target)
        })
    }
}
