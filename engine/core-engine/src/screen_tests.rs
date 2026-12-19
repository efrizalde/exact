//! A hostless session for the screen reducers.
use crate::{Compiled, CoreEngine};
use exact_engine_api::{Acknowledgement, Answered, Engine, Event, Question, Verdict};

pub(crate) struct App {
    _dir: tempfile::TempDir,
    pub(crate) engine: CoreEngine,
}

impl App {
    pub(crate) fn unopened(source: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("app.contract");
        std::fs::write(&entry, source).unwrap();
        let app = Compiled::new(&entry).unwrap();
        let engine = CoreEngine::compiled_for_test(&app, 1, false).unwrap();
        Self { _dir: dir, engine }
    }

    pub(crate) fn new(source: &str) -> Self {
        let mut app = Self::unopened(source);
        app.engine.open("/").unwrap();
        app.present();
        app
    }

    /// Take and acknowledge the next revision, as a host that shows it does.
    pub(crate) fn present(&mut self) {
        if let Some(revision) = self.engine.take_revision().unwrap() {
            let h = revision.header;
            let shown = Acknowledgement::new(h.session, h.revision, h.generation);
            assert_eq!(self.engine.acknowledge(shown), Verdict::Accepted);
        }
    }

    /// Take the next revision and refuse it, as a host that cannot show it does: the
    /// revision after is published whole.
    pub(crate) fn refuse(&mut self) {
        let revision = self.engine.take_revision().unwrap().expect("a revision");
        let h = revision.header;
        let shown = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(self.engine.refuse(shown), Verdict::Accepted);
    }

    pub(crate) fn node(&mut self, id: &str) -> u32 {
        let found = self.engine.sync(Question::Find { test_id: id.into() });
        let Ok(Answered::Node(Some(node))) = found else {
            panic!("no node {id}: {found:?}");
        };
        node
    }

    pub(crate) fn post(&mut self, event: Event) -> Verdict {
        assert_eq!(self.engine.post(event), Verdict::Queued);
        self.engine.run()
    }

    pub(crate) fn press(&mut self, id: &str) {
        let node = self.node(id);
        assert_eq!(self.post(Event::Press { node }), Verdict::Accepted, "{id}");
        self.present();
    }
}
