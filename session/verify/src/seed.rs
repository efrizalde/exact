//! The engine with its panic restored, for the check that a panic makes no-runtime-error
//! false with a counterexample a fresh session replays (LLP 1177.010 W1): the interim, which
//! panics where the location table refuses a pushed URL, as it did before the router's check
//! moved into the commit.
use exact_core_engine::{Capability, CoreEngine, Declaration, Detail};
use exact_engine_api::*;
use exact_scene::Tables;

pub struct Panics(pub CoreEngine);

impl Panics {
    fn check_refusal(&self, verdict: Verdict) -> Verdict {
        let turn = self.0.turns(0).last().map(|t| t.index);
        let refusal = turn.and_then(|t| self.0.detail(t)).and_then(|d| d.refusal.clone());
        match refusal.filter(|r| r.contains("the location table refuses")) {
            Some(why) => panic!("router URL is refused: {why}"),
            None => verdict,
        }
    }
}

impl Engine for Panics {
    type Capability = Capability;
    fn info(capability: &Capability) -> CapabilityInfo {
        <CoreEngine as Engine>::info(capability)
    }
    fn post(&mut self, event: Event) -> Verdict {
        self.0.post(event)
    }
    fn run(&mut self) -> Verdict {
        let verdict = self.0.run();
        self.check_refusal(verdict)
    }
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        self.0.sync(question)
    }
    fn deliver(&mut self, capability: &Capability, reply: Reply) -> Verdict {
        self.0.deliver(capability, reply)
    }
    fn take_work(&mut self) -> Vec<Work<Capability>> {
        self.0.take_work()
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        self.0.take_cancelled()
    }
    fn resize(&mut self, viewport: Viewport) -> Verdict {
        self.0.resize(viewport)
    }
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        self.0.acknowledge(shown)
    }
    fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
        self.0.refuse(shown)
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        self.0.take_revision()
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        self.0.open(url)
    }
    fn url(&self) -> String {
        self.0.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.0.turns(from)
    }
}

impl exact_session::Carries for Panics {
    fn test_clock(&mut self, step: TestClock) -> Result<Option<TestClock>, String> {
        self.0.test_clock(step)
    }

    fn dispatch_type(
        &mut self,
        _: &str,
        _: String,
    ) -> Result<Option<bool>, exact_engine_api::Verdict> {
        Err(exact_engine_api::Verdict::Ended)
    }

    fn replay_event(
        &mut self,
        event: Event,
        arrival: Option<exact_engine_api::Arrival>,
        admitted_observation: bool,
    ) -> Verdict {
        let verdict = self.0.replay_journal_event(event, arrival, admitted_observation);
        self.check_refusal(verdict)
    }

    fn replay_clock_step(&mut self, firing: &ClockFiring) -> Verdict {
        self.0.replay_clock_step(firing)
    }

    fn finish_journal_replay(&mut self) -> bool {
        self.0.finish_journal_replay()
    }

    fn take_calls(&mut self) -> Vec<Call<Capability>> {
        vec![]
    }

    fn deliver_recorded(
        &mut self,
        capability: &Self::Capability,
        reply: Reply,
        admitted: impl FnOnce(&Reply),
    ) -> Result<Verdict, Verdict> {
        self.0.deliver_recorded(capability, reply, admitted)
    }
}

impl exact_session::Resolved for Panics {
    fn style_trace(
        &mut self,
        node: u32,
        property: &str,
    ) -> Result<exact_style_api::StyleTrace, String> {
        exact_session::Resolved::style_trace(&mut self.0, node, property)
    }
    fn state(&self, paths: &[String]) -> Result<Vec<String>, String> {
        self.0.state(paths)
    }
    fn state_schema(&self) -> Result<String, String> {
        self.0.state_schema()
    }
    fn screen(&self) -> Result<Vec<String>, String> {
        self.0.screen()
    }

    fn resolved(&self) -> Result<Option<Tables>, String> {
        self.0.walk()
    }
}

impl exact_session::Provenance for Panics {
    fn detail(&self, turn: u64) -> Option<Detail> {
        self.0.detail(turn).cloned()
    }
    fn declared(&self, kind: Declaration, name: &str) -> Option<String> {
        self.0.declared(kind, name).map(|p| p.to_string())
    }
    fn place(&self, source: Source) -> Option<String> {
        exact_session::Provenance::place(&self.0, source)
    }
    fn mounted(&self, sites: &[u64]) -> Vec<exact_engine_api::Mounted> {
        self.0.mounted(sites)
    }
    fn mounted_at(
        &self,
        at: &exact_session_host::SourcePosition,
    ) -> Option<exact_session_host::Located> {
        exact_session::Provenance::mounted_at(&self.0, at)
    }
    fn enclosing_callers(&self, use_id: u32) -> Option<Vec<exact_session_host::selection::Place>> {
        exact_session::Provenance::enclosing_callers(&self.0, use_id)
    }
    fn development_locations(&self) -> Option<exact_session::DevelopmentLocations<'_>> {
        None
    }
    fn plain_mounts(&self) -> Option<Vec<(u64, Vec<String>)>> {
        None
    }
    fn scene(&self) -> Vec<exact_engine_api::Mounted> {
        self.0.scene()
    }
    fn selection_scene(&self) -> Vec<exact_core_engine::SelectionMount> {
        self.0.selection_scene()
    }
    fn located(&mut self, kind: u8, id: u64) -> Option<String> {
        self.0.located(kind, id).map(|p| p.to_string())
    }
    fn excluded(&self, test_id: &str) -> Option<Vec<exact_core_engine::Exclusion>> {
        self.0.excluded(test_id)
    }
}

impl crate::walk::Inspect for Panics {
    fn pending_more(&self, name: &str) -> bool {
        self.0.pending_more(name)
    }
    fn scrollable(&self) -> Vec<u32> {
        self.0.scrollable()
    }
    fn deadline(&self) -> Option<exact_engine_api::Deadline> {
        exact_engine_api::Deadlines::deadline(&self.0)
    }
    fn scene(&mut self, schema: crate::key::Schema) -> Result<crate::key::Snapshot, String> {
        schema.read(&mut self.0)
    }
    fn failure_read(
        &mut self,
        target: crate::requests::Target,
        schema: crate::key::Schema,
    ) -> Result<bool, String> {
        crate::requests::failure_read(&mut self.0, target, schema)
    }
    fn canonical(
        &self,
        options: exact_core_engine::CanonicalCoreOptions,
    ) -> exact_core_engine::CanonicalCore {
        self.0.canonical(options)
    }
}
