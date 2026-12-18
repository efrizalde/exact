use super::*;
use exact_core_engine::{Compiled, CoreEngine};
use exact_engine_api::{Call, Cause, Engine, Event, Reply, TestClock, Turn, Verdict, Viewport};

/// Thin test wrapper around [`CoreEngine`] that records an extra aborted `Cause::Deliver`
/// turn immediately ahead of a live delivery, verifying [`State`] pairs the admitted reply
/// with the live ticket instead of the aborted sibling.
struct AbortingSibling {
    inner: CoreEngine,
    abort_before_deliver: Option<Ticket>,
    extra: Vec<Turn>,
    detail_reads: std::cell::Cell<usize>,
}

impl Engine for AbortingSibling {
    type Capability = exact_core_engine::Capability;
    fn open(&mut self, url: &str) -> Result<String, exact_engine_api::Refusal> {
        self.inner.open(url)
    }
    fn url(&self) -> String {
        self.inner.url()
    }
    fn resize(&mut self, viewport: Viewport) -> Verdict {
        self.inner.resize(viewport)
    }
    fn post(&mut self, event: Event) -> Verdict {
        self.inner.post(event)
    }
    fn run(&mut self) -> Verdict {
        self.inner.run()
    }
    fn sync(
        &mut self,
        question: exact_engine_api::Question,
    ) -> Result<exact_engine_api::Answered, Verdict> {
        self.inner.sync(question)
    }
    fn take_revision(&mut self) -> Result<Option<exact_engine_api::Revision>, String> {
        self.inner.take_revision()
    }
    fn acknowledge(&mut self, shown: exact_engine_api::Acknowledgement) -> Verdict {
        self.inner.acknowledge(shown)
    }
    fn refuse(&mut self, shown: exact_engine_api::Acknowledgement) -> Verdict {
        self.inner.refuse(shown)
    }
    fn take_work(&mut self) -> Vec<exact_engine_api::Work<Self::Capability>> {
        self.inner.take_work()
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        let mut cancelled = self.inner.take_cancelled();
        if let Some(ticket) = self.abort_before_deliver.take() {
            cancelled.push(ticket);
        }
        cancelled
    }
    fn deliver(&mut self, capability: &Self::Capability, reply: Reply) -> Verdict {
        self.inner.deliver(capability, reply)
    }
    fn info(capability: &Self::Capability) -> exact_engine_api::CapabilityInfo {
        <CoreEngine as Engine>::info(capability)
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        let mut out = self.inner.turns(0);
        if !self.extra.is_empty() {
            let insert_at = out.len().saturating_sub(1);
            out.splice(insert_at..insert_at, self.extra.iter().cloned());
            for (i, turn) in out.iter_mut().enumerate() {
                turn.index = i as u64;
            }
        }
        out.into_iter().filter(|t| t.index >= from).collect()
    }
    fn next_turn_index(&self) -> u64 {
        self.inner.next_turn_index() + self.extra.len() as u64
    }
    fn forget_turns(&mut self, through: u64) {
        self.inner.forget_turns(through);
    }
}

impl crate::Carries for AbortingSibling {
    fn test_clock(&mut self, step: TestClock) -> Result<Option<TestClock>, String> {
        self.inner.test_clock(step)
    }
    fn take_calls(&mut self) -> Vec<Call<Self::Capability>> {
        self.inner.take_calls()
    }
    fn dispatch_type(&mut self, test_id: &str, text: String) -> Result<Option<bool>, Verdict> {
        self.inner.dispatch_type(test_id, text)
    }
    fn replay_event(
        &mut self,
        event: Event,
        arrival: Option<exact_engine_api::Arrival>,
        admitted_observation: bool,
    ) -> Verdict {
        self.inner
            .replay_journal_event(event, arrival, admitted_observation)
    }
    fn replay_clock_step(&mut self, firing: &exact_engine_api::ClockFiring) -> Verdict {
        self.inner.replay_clock_step(firing)
    }
    fn finish_journal_replay(&mut self) -> bool {
        self.inner.finish_journal_replay()
    }
    fn deliver_recorded(
        &mut self,
        capability: &Self::Capability,
        reply: Reply,
        admitted: impl FnOnce(&Reply),
    ) -> Result<Verdict, Verdict> {
        if let Some(aborted) = self.abort_before_deliver {
            self.extra.push(Turn {
                index: self.inner.next_turn_index(),
                cause: Cause::Deliver(aborted),
                reads: vec![],
                writes: vec![],
                verdict: Verdict::Accepted,
                released: vec![],
                cancelled: vec![aborted],
                url: self.inner.url(),
                arrival: None,
            });
        }
        self.inner.deliver_recorded(capability, reply, admitted)
    }
}

impl crate::Resolved for AbortingSibling {
    fn state(&self, paths: &[String]) -> Result<Vec<String>, String> {
        self.inner.state(paths)
    }
    fn state_schema(&self) -> Result<String, String> {
        self.inner.state_schema()
    }
    fn screen(&self) -> Result<Vec<String>, String> {
        self.inner.screen()
    }
    fn resolved(&self) -> Result<Option<exact_scene::Tables>, String> {
        self.inner.resolved()
    }
    fn style_trace(
        &mut self,
        node: u32,
        property: &str,
    ) -> Result<exact_style_api::StyleTrace, String> {
        self.inner.style_trace(node, property)
    }
}

impl crate::Provenance for AbortingSibling {
    fn detail(&self, turn: u64) -> Option<exact_core_engine::Detail> {
        self.detail_reads.set(self.detail_reads.get() + 1);
        self.inner.detail(turn).cloned()
    }
    fn declared(&self, kind: exact_core_engine::Declaration, name: &str) -> Option<String> {
        crate::Provenance::declared(&self.inner, kind, name)
    }
    fn place(&self, source: exact_engine_api::Source) -> Option<String> {
        crate::Provenance::place(&self.inner, source)
    }
    fn mounted(&self, sites: &[u64]) -> Vec<exact_engine_api::Mounted> {
        self.inner.mounted(sites)
    }
    fn mounted_at(
        &self,
        at: &exact_session_host::SourcePosition,
    ) -> Option<exact_session_host::Located> {
        crate::Provenance::mounted_at(&self.inner, at)
    }
    fn enclosing_callers(&self, use_id: u32) -> Option<Vec<exact_session_host::selection::Place>> {
        crate::Provenance::enclosing_callers(&self.inner, use_id)
    }
    fn development_locations(&self) -> Option<crate::DevelopmentLocations<'_>> {
        self.inner.development_locations()
    }
    fn plain_mounts(&self) -> Option<Vec<(u64, Vec<String>)>> {
        self.inner.plain_mounts()
    }
    fn scene(&self) -> Vec<exact_engine_api::Mounted> {
        self.inner.scene()
    }
    fn selection_scene(&self) -> Vec<exact_core_engine::SelectionMount> {
        self.inner.selection_scene()
    }
    fn located(&mut self, kind: u8, id: u64) -> Option<String> {
        crate::Provenance::located(&mut self.inner, kind, id)
    }
    fn excluded(&self, test_id: &str) -> Option<Vec<exact_core_engine::Exclusion>> {
        self.inner.excluded(test_id)
    }
}

#[test]
fn the_live_reply_is_journaled_after_its_aborted_sibling() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app.contract");
    let source = r#"source first() -> string:
  url "https://example.test/first"
source second() -> string:
  url "https://example.test/second"
component Notes:
  resource a = first() as shape string else empty()
  resource b = second() as shape string else empty()
  view:
    column:
      text a
      text b
"#;
    std::fs::write(&app, source).unwrap();
    let compiled = Compiled::new(&app).unwrap();
    let engine = AbortingSibling {
        inner: CoreEngine::compiled(&compiled, 7).unwrap(),
        abort_before_deliver: None,
        extra: Vec::new(),
        detail_reads: Default::default(),
    };
    let mut state = State::new(engine, Box::new(|| unreachable!()), None, String::new());
    assert!(matches!(
        state.handle(Op::Open("/".into())).unwrap(),
        Answer::Opened(Ok(_))
    ));
    let Answer::Work(work) = state.handle(Op::TakeWork).unwrap() else {
        panic!("expected request work")
    };
    let [first, second]: [_; 2] = work.try_into().unwrap();
    assert_eq!((&*first.target, &*second.target), ("a", "b"));
    let (aborted, live) = (first.capability.ticket, second.capability.ticket);
    state.engine.abort_before_deliver = Some(aborted);
    let from = state.journal.len();
    let reply = Reply::Response {
        status: 200,
        headers: vec![],
        body: b"\"ready\"".to_vec(),
    };
    assert_eq!(
        state.answer(second.capability, reply.clone()),
        Verdict::Accepted
    );
    let [cancelled, answered] = &state.journal[from..] else {
        panic!("abort and live delivery")
    };
    assert!(
        matches!(cancelled, Entry::Deliver(ticket, None) if *ticket == aborted),
        "{cancelled:?}"
    );
    assert!(
        matches!(answered, Entry::Deliver(ticket, Some(answer)) if *ticket == live && answer == &reply),
        "{answered:?}"
    );
    assert!(!state.test_live(aborted));
    assert!(!state.test_live(live));

    state.engine.detail_reads.set(0);
    let last = state.record(&crate::api::Range::Last).unwrap();
    assert_eq!(last[0].completed, Some(live));
    assert_eq!(state.engine.detail_reads.get(), 1);
}
