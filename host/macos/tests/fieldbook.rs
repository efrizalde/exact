//! Fieldbook's app calls from independent window workers in one library.
mod storage {
    include!("../../../apps/fieldbook/store.rs");

    #[test]
    fn draft_ownership_ends_with_the_window_even_with_a_duplicate_handle() {
        use super::{draft, page, send};

        let dir = tempfile::tempdir().unwrap();
        let open = || Store::open(dir.path().to_owned()).unwrap();
        let mut author = open();
        send(&mut author, "checkpointDraft", vec![draft("Later")]).unwrap();
        // A descriptor can outlive the worker that owns the draft.
        let duplicate = author.lease.try_clone().unwrap();
        let mut sibling = open();
        assert_eq!(page(&mut sibling, "Later", 0, 0.)[2], Number(0.));
        drop(author);
        let mut reopened = open();
        assert_eq!(page(&mut reopened, "Later", 0, 0.)[2], Number(1.));
        send(&mut reopened, "checkpointDraft", vec![draft("Next")]).unwrap();
        drop(duplicate);
        assert_eq!(page(&mut open(), "Next", 0, 0.)[2], Number(0.));
        drop(reopened);
        let mut again = open();
        assert_eq!(page(&mut again, "Later", 0, 0.)[2], Number(1.));
        assert_eq!(page(&mut again, "Next", 0, 0.)[2], Number(1.));
    }
}

use exact_core_engine::{CoreEngine, ExactApp, HostInputs};
use exact_engine_api::{
    Acknowledgement, Answered, Calls, Engine, Event, Metrics, Question, Reply, StyledPlatform,
    Verdict, Viewport, WindowIntent,
};

use exact_plan::Value::{self, Bool, Number, Record};
use storage::Store;

fn send(store: &mut Store, name: &str, args: Vec<Value>) -> Result<Value, String> {
    match store.call(name, &Value::list(args).to_bytes()) {
        Reply::Called(Ok(bytes)) => Ok(Value::from_bytes(&bytes).unwrap()),
        Reply::Called(Err(e)) => Err(e.message),
        other => panic!("unexpected {other:?}"),
    }
}

fn page(store: &mut Store, query: &str, number: u32, selected: f64) -> Vec<Value> {
    let Record(result) = send(
        store,
        "listNotes",
        vec![
            "all".into(),
            query.into(),
            Number(number as f64),
            Number(selected),
        ],
    )
    .unwrap() else {
        panic!("missing page")
    };
    result.to_vec()
}

fn save(store: &mut Store, entry: Value) -> Result<f64, String> {
    send(store, "saveNote", vec![entry]).map(|v| {
        let Record(receipt) = v else { panic!() };
        receipt[0].as_number().unwrap()
    })
}

fn draft(title: &str) -> Value {
    Value::record(vec![
        Number(0.),
        Number(0.),
        title.into(),
        "body".into(),
        "work".into(),
        "notes".into(),
        Bool(false),
        Bool(false),
    ])
}

#[test]
fn reopens_utf8_edits_and_rejects_stale_writes_and_deletes_across_windows() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Store::open(dir.path().to_owned()).unwrap();
    let mut left = open();
    let mut right = open();
    let id = save(&mut left, draft("Friday")).unwrap();
    let Record(before) = page(&mut right, "", 0, id)[1].clone() else {
        panic!()
    };
    let mut edited = before.to_vec();
    edited[3] = "✅ Café\n漢字".into();
    assert_eq!(save(&mut left, Value::record(edited)).unwrap(), id);
    drop(left);
    assert!(save(&mut right, Record(before.clone())).is_err());
    assert!(send(
        &mut right,
        "removeNote",
        vec![Number(id), before[1].clone()]
    )
    .is_err());
    let mut reopened = open();
    let Record(after) = page(&mut reopened, "CAFÉ", 0, 0.)[1].clone() else {
        panic!()
    };
    assert_eq!(after[3].text(), "✅ Café\n漢字");
    send(
        &mut reopened,
        "removeNote",
        vec![Number(id), after[1].clone()],
    )
    .unwrap();
    assert_eq!(page(&mut right, "Friday", 0, 0.)[2], Number(0.));
    assert!(save(&mut right, Record(after)).is_err());
}

#[test]
fn fieldbook_app_declares_the_workspace_and_receives_storage_calls() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let (plan, _) = exact_macos::build::compile_app_plan(&app).unwrap();
    let names: Vec<_> = plan.sources.iter().map(|s| plan.str(s.name)).collect();
    for name in ["listNotes", "saveNote", "removeNote", "writingStats"] {
        assert!(names.contains(&name), "{name} not requested");
    }
    let config = exact_macos::MacosAppConfig::load(&app).unwrap();
    let selection = exact_macos::select::select_for_plan(&plan, &config, true);
    assert!(selection.multi_window && selection.form_controls);
    assert!(config.store);
    assert!(config.workspace.is_some());
    config.validate_workspace(&plan).unwrap();
    assert_eq!(config.store_sources.len(), 6);
    assert!(!config.store_sources.iter().any(|s| s == "writingStats"));
    let admitted = exact_macos::admit_plan(&plan, &app, false);
    if exact_js_ts_build::Tools::resolve().is_ok() {
        admitted.unwrap();
    } else {
        assert!(admitted.unwrap_err()[0]
            .message
            .contains("EXACT_TS_TOOLS_DIR"));
    }
}

struct FixedMeasure;

impl StyledPlatform for FixedMeasure {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let size = r.runs.first().map_or(13., |run| run.style.font_size);
        let chars: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
        Metrics::new(chars as f32 * size * 0.5, size * 1.2, size * 0.8)
    }
}

struct Window {
    scene: exact_scene::Snapshot,
    engine: CoreEngine,
    store: Store,
    ibex: exact_js_ibex::IbexAppCarrier,
}

impl Window {
    fn open(app: &std::sync::Arc<ExactApp>, dir: &std::path::Path, id: u64) -> Self {
        let inputs = HostInputs {
            viewport: Viewport {
                width: 1160.,
                height: 760.,
                font: 13.,
            },
            platform: Box::new(FixedMeasure),
            column: exact_core_plan::StyleColumn::Web,
        };
        let mut engine = CoreEngine::new(app.plan(), id, inputs).unwrap();
        engine.attach_app(app.clone(), id == 1, || {});
        engine.open("/").unwrap();
        let module = exact_js_ibex_compile::compile_module(
            "writing.ts",
            include_str!("../../../apps/fieldbook/writing.ts"),
        )
        .unwrap();
        let ibex = exact_js_ibex::IbexAppCarrier::from_bytes(
            &app.plan().encode(),
            module.bytes,
            Default::default(),
        )
        .unwrap();
        let mut win = Self {
            ibex,
            engine,
            scene: exact_scene::Snapshot::default(),
            store: Store::open(dir.to_owned()).unwrap(),
        };
        win.drain();
        win
    }

    fn drain(&mut self) {
        for _ in 0..10 {
            if let Some(rev) = self.engine.take_revision().unwrap() {
                self.scene.apply(&rev).unwrap();
                let h = rev.header;
                assert_eq!(
                    self.engine.acknowledge(Acknowledgement::new(
                        h.session,
                        h.revision,
                        h.generation
                    )),
                    Verdict::Accepted
                );
            }
            let calls = self.engine.take_calls();
            if calls.is_empty() {
                return;
            }
            for call in calls {
                let stats = call.source == "writingStats";
                let reply = if stats {
                    self.ibex.answer(&call)
                } else {
                    self.store.call(&call.source, &call.args)
                };
                let verdict = self.engine.deliver(&call.capability, reply);
                // Loading a note may supersede the empty editor's in-flight statistics.
                assert!(
                    verdict == Verdict::Accepted || (stats && verdict == Verdict::Cancelled),
                    "{}: {verdict:?}",
                    call.source
                );
            }
        }
        panic!("storage calls never settled");
    }

    fn find(&mut self, id: &str) -> Option<u32> {
        let Answered::Node(node) = self
            .engine
            .sync(Question::Find { test_id: id.into() })
            .unwrap()
        else {
            panic!("invalid node reply");
        };
        node
    }

    fn label(&mut self, id: &str) -> String {
        let node = self.find(id).unwrap_or_else(|| panic!("missing {id}"));
        self.scene.row::<exact_scene::Text>(node).unwrap().1.clone()
    }

    fn selected(&mut self, id: &str) -> bool {
        let row = self.find(id).unwrap();
        self.scene
            .row::<exact_scene::Authored>(row)
            .is_some_and(|(row, _)| row.state & exact_scene::state::PRESSED != 0)
    }

    fn event(&mut self, id: &str, text: Option<&str>) {
        let node = self.find(id).unwrap_or_else(|| panic!("missing {id}"));
        let event = match text {
            Some(value) => Event::Text {
                node,
                text: value.into(),
            },
            None => Event::Press { node },
        };
        assert_eq!(self.engine.post(event), Verdict::Queued);
        assert_eq!(self.engine.run(), Verdict::Accepted);
        self.drain();
    }
}

#[test]
fn picking_the_current_timer_duration_keeps_the_countdown_running() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let (plan, _) = exact_macos::build::compile_app_plan(&app).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut window = Window::open(&ExactApp::new(plan), dir.path(), 1);
    window.event("timer-toggle", None);
    window.tick();
    assert_eq!(window.label("timer-display"), "24:59");
    window.event("mode-focus", None);
    window.tick();
    assert_eq!(window.label("timer-display"), "24:58");
    window.event("mode-short", None);
    window.tick();
    assert_eq!(window.label("timer-display"), "05:00");
    window.event("mode-long", None);
    assert_eq!(window.label("timer-display"), "15:00");
    window.event("timer-toggle", None);
    window.tick();
    window.event("timer-reset", None);
    window.tick();
    assert_eq!(window.label("timer-display"), "15:00");
}

#[test]
fn edit_save_recover_a_stale_draft_and_reopen_through_the_real_contract() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let (plan, _) = exact_macos::build::compile_app_plan(&app).unwrap();
    let app = ExactApp::new(plan);
    let dir = tempfile::tempdir().unwrap();
    let mut first = Window::open(&app, dir.path(), 1);
    first.event("new-note-btn", None);
    first.event("sheet-title-input", Some("Spring"));
    first.event("sheet-create", None);
    assert!(first.find("unsaved-indicator").is_none());
    first.event("new-window", None);
    assert!(matches!(first.engine.take_window_intents().as_slice(),
        [WindowIntent::Open { url, reuse: false, .. }] if url == "/"));
    let mut second = Window::open(&app, dir.path(), 2);
    second.event("editor-body", Some("My pending draft"));
    first.event("editor-title", Some("Spring field observations"));
    first.event("editor-body", Some("# Day one\n- ✅ Café\n- 漢字"));
    first.event("pin-btn", None);
    first.event("editor-tags", Some("travel, flora"));
    first.event("assign-folder-ideas", None);
    first.event("preview-btn", None);
    assert!(first.find("markdown-preview").is_some());
    first.event("preview-btn", None);
    assert!(first.find("unsaved-indicator").is_some());
    first.event("save-note", None);
    assert!(first.find("unsaved-indicator").is_none());
    second.event("save-note", None);
    assert!(second.find("save-error").is_some());
    assert!(second.find("unsaved-indicator").is_some());
    second.event("duplicate-btn", None);
    assert!(second.find("unsaved-indicator").is_none());
    drop((first, second));

    let mut reopened = Window::open(&app, dir.path(), 3);
    reopened.event("search-input", Some("Café"));
    assert!(reopened.find("editor-title").is_some());
    let Record(saved) = page(&mut reopened.store, "café", 0, 0.)[1].clone() else {
        panic!()
    };
    assert_eq!(saved[2].text(), "Spring field observations");
    assert_eq!(saved[3].text(), "# Day one\n- ✅ Café\n- 漢字");
    assert_eq!(saved[4].text(), "ideas");
    assert_eq!(saved[5].text(), "travel, flora");
    assert_eq!(saved[6], Bool(true));
    assert_eq!(
        page(&mut reopened.store, "pending draft", 0, 0.)[2],
        Number(1.)
    );
    reopened.event("editor-title", Some("Discard me"));
    reopened.event("revert-note", None);
    assert!(reopened.find("unsaved-indicator").is_none());
    reopened.event("delete-btn", None);
    reopened.event("delete-confirm-btn", None);
    assert_eq!(page(&mut reopened.store, "", 0, 0.)[2], Number(1.));
}

#[test]
fn thousand_notes_page_search_and_edit_without_truncation() {
    check_library(25);
}

#[test]
#[ignore = "Large library exercise creates and reopens 10,000 files"]
fn ten_thousand_notes_page_search_and_edit_without_truncation() {
    check_library(250);
}

fn check_library(pages: u32) {
    let count = pages as u64 * 40;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("generation"), count.to_le_bytes()).unwrap();
    for id in 1..=count {
        let Record(entry) = draft(&format!("Observation {id}")) else {
            panic!()
        };
        let mut fields = entry.to_vec();
        fields[0] = Number(id as f64);
        fields[1] = Number(id as f64);
        if id == 1 {
            fields[3] = format!("{}雪", "a".repeat(10_000)).into();
        }
        std::fs::write(
            root.join(format!("{id}.note")),
            Value::record(fields).to_bytes(),
        )
        .unwrap();
    }
    let mut store = Store::open(root.to_owned()).unwrap();
    let first = page(&mut store, "", 0, 0.);
    let Value::List(rows) = &first[0] else {
        panic!()
    };
    assert_eq!(rows.len(), 40);
    assert_eq!(first[2], Number(count as f64));
    assert_eq!(first[4], Number((pages - 1) as f64));
    let last = page(&mut store, "", 0, 1.);
    assert_eq!(last[3], Number((pages - 1) as f64));
    let Value::List(rows) = &last[0] else {
        panic!()
    };
    let Record(row) = &rows[39] else { panic!() };
    assert_eq!(row[3].text().len(), 85);
    let Record(detail) = &last[1] else { panic!() };
    assert!(detail[3].text().ends_with('雪'));
    assert_eq!(page(&mut store, "雪", 0, 0.)[2], Number(1.));
    let mut edited = detail.to_vec();
    edited[6] = Bool(true);
    save(&mut store, Value::record(edited)).unwrap();
    save(&mut store, draft("New note")).unwrap();
    let mut reopened = Store::open(root.to_owned()).unwrap();
    let updated = page(&mut reopened, "", 0, 0.);
    let Record(pinned) = &updated[1] else {
        panic!()
    };
    assert_eq!(pinned[0], Number(1.));
    assert_eq!(pinned[3], detail[3]);
    assert_eq!(updated[2], Number((count + 1) as f64));
    let Value::List(end) = &page(&mut reopened, "", pages, 0.)[0] else {
        panic!()
    };
    assert_eq!(end.len(), 1);
    if pages == 250 {
        let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
        let (plan, _) = exact_macos::build::compile_app_plan(&app).unwrap();
        let mut win = Window::open(&ExactApp::new(plan), root, 1);
        assert!(win.find("note-row-1").is_some());
        win.event("next-page", None);
        assert!(win.find("note-row-1").is_none());
        win.event("previous-page", None);
        win.event("search-input", Some("雪"));
        assert!(win.find("note-row-1").is_some());
        win.event("editor-title", Some("Edited the oldest note"));
        win.event("save-note", None);
        let Record(edited) = page(&mut reopened, "oldest", 0, 0.)[1].clone() else {
            panic!()
        };
        assert_eq!(edited[3], detail[3]);
    }
}

#[test]
fn simultaneous_creates_do_not_collide_and_unreadable_notes_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let start = std::sync::Barrier::new(2);
    let create = || {
        let mut store = Store::open(root.to_owned()).unwrap();
        start.wait();
        save(&mut store, draft("Open in two windows")).unwrap()
    };
    std::thread::scope(|scope| {
        let sibling = scope.spawn(create);
        assert_ne!(create(), sibling.join().unwrap());
    });
    let mut store = Store::open(root.to_owned()).unwrap();
    assert_eq!(page(&mut store, "", 0, 0.)[2], Number(2.));
    let note = root.join("1.note");
    std::fs::write(&note, b"truncated").unwrap();
    let mut reopened = Store::open(root.to_owned()).unwrap();
    assert!(save(&mut reopened, draft("Do not reset the library")).is_err());
    assert_eq!(std::fs::read(note).unwrap(), b"truncated");
    assert!(!root.join("3.note").exists());
}

#[test]
fn seeded_duplicate_switches_highlight_and_editor_identity_even_for_equal_text() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let (plan, _) = exact_macos::build::compile_app_plan(&app).unwrap();
    let app = ExactApp::new(plan);
    let dir = tempfile::tempdir().unwrap();
    let mut window = Window::open(&app, dir.path(), 1);
    window.event("new-note-btn", None);
    window.event("sheet-create", None);
    assert!(window.selected("note-row-1"));
    let body = window.find("editor-body").unwrap();
    let generation = window.scene.item(body).unwrap().node.generation;
    window.event("duplicate-btn", None);
    assert!(window.selected("note-row-2"));
    assert!(!window.selected("note-row-1"));
    let copy = window.find("editor-body").unwrap();
    assert_ne!(
        (body, generation),
        (copy, window.scene.item(copy).unwrap().node.generation)
    );
}

impl Window {
    fn tick(&mut self) {
        assert_eq!(
            self.engine.post(Event::Clock { by_ms: Some(1000.) }),
            Verdict::Queued
        );
        assert_eq!(self.engine.run(), Verdict::Accepted);
        self.drain();
    }

    fn editor(&mut self) -> (u32, u32) {
        let node = self.find("editor-body").expect("editor remains mounted");
        (node, self.scene.item(node).unwrap().node.generation)
    }

    fn body(&mut self) -> String {
        let node = self.editor().0;
        self.scene.row::<exact_scene::Text>(node).unwrap().1.clone()
    }
}

#[test]
fn autosave_preserves_edits_made_during_io_and_refreshes_an_idle_sibling() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let (plan, _) = exact_macos::build::compile_app_plan(&app).unwrap();
    let app = ExactApp::new(plan);
    let dir = tempfile::tempdir().unwrap();
    let mut seed = Store::open(dir.path().to_owned()).unwrap();
    save(&mut seed, draft("Journal")).unwrap();
    let mut author = Window::open(&app, dir.path(), 1);
    let mut reader = Window::open(&app, dir.path(), 2);
    let editor = author.editor();
    author.event("editor-body", Some("Before a delayed save"));
    let save_node = author.find("save-note").unwrap();
    assert_eq!(
        author.engine.post(Event::Press { node: save_node }),
        Verdict::Queued
    );
    assert_eq!(author.engine.run(), Verdict::Accepted);
    let calls = author.engine.take_calls();
    let save = calls.iter().find(|c| c.source == "saveNote").unwrap();
    author.event("editor-body", Some("Typing continues ☕️"));
    let reply = author.store.call(&save.source, &save.args);
    assert_eq!(
        author.engine.deliver(&save.capability, reply),
        Verdict::Accepted
    );
    author.drain();
    assert_eq!(author.editor(), editor);
    assert_eq!(author.body(), "Typing continues ☕️");
    assert!(author.find("unsaved-indicator").is_some());
    author.tick();
    author.tick();
    assert!(author.find("unsaved-indicator").is_none());
    assert_eq!(author.editor(), editor);
    assert_eq!(author.body(), "Typing continues ☕️");
    reader.tick();
    assert_eq!(reader.body(), "Typing continues ☕️");
    reader.event("editor-body", Some("Local edits"));
    author.event("editor-body", Some("Sibling edits"));
    author.tick();
    author.tick();
    reader.tick();
    reader.tick();
    assert!(reader.find("save-error").is_some());
    assert_eq!(reader.body(), "Local edits");
    reader.event("revert-note", None);
    assert_eq!(reader.body(), "Sibling edits");
    drop((author, reader));
    let mut opened = Store::open(dir.path().to_owned()).unwrap();
    assert_eq!(page(&mut opened, "", 0, 0.)[2], Number(1.));
}

#[test]
fn only_abandoned_drafts_recover_and_never_overwrite_committed_work() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Store::open(dir.path().to_owned()).unwrap();
    let mut author = open();
    save(&mut author, draft("Original")).unwrap();
    let Record(entry) = page(&mut author, "", 0, 1.)[1].clone() else {
        panic!()
    };
    let mut fields = entry.to_vec();
    fields[3] = "Draft before interruption".into();
    send(&mut author, "checkpointDraft", vec![Value::record(fields)]).unwrap();
    let mut other = open();
    assert_eq!(page(&mut other, "", 0, 0.)[2], Number(1.));
    let mut changed = entry.to_vec();
    changed[3] = "Saved from another window".into();
    save(&mut other, Value::record(changed)).unwrap();
    drop(author);
    let mut recovered = open();
    assert_eq!(page(&mut recovered, "interruption", 0, 0.)[2], Number(1.));
    assert_eq!(page(&mut recovered, "saved from", 0, 0.)[2], Number(1.));
    drop(recovered);
    assert_eq!(page(&mut open(), "", 0, 0.)[2], Number(2.));
    send(
        &mut other,
        "checkpointDraft",
        vec![draft("Discard explicitly")],
    )
    .unwrap();
    send(&mut other, "discardDraft", vec![]).unwrap();
    drop(other);
    assert_eq!(page(&mut open(), "", 0, 0.)[2], Number(2.));
}

#[test]
fn revert_acknowledges_only_the_discarded_edit_and_recovers_later_typing() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let (plan, _) = exact_macos::build::compile_app_plan(&app).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let open = || Store::open(dir.path().to_owned()).unwrap();
    save(&mut open(), draft("Published")).unwrap();
    let mut window = Window::open(&ExactApp::new(plan), dir.path(), 1);
    window.event("editor-body", Some("Discard me"));
    let node = window.find("revert-note").unwrap();
    assert_eq!(window.engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(window.engine.run(), Verdict::Accepted);
    let calls = window.engine.take_calls();
    let discard = calls
        .iter()
        .find(|call| call.source == "discardDraft")
        .unwrap();
    let reply = window.store.call(&discard.source, &discard.args);
    window.event("editor-title", Some("New observations"));
    window.event("editor-body", Some("A later draft"));
    assert_eq!(
        window.engine.deliver(&discard.capability, reply),
        Verdict::Accepted
    );
    window.drain();
    assert_eq!(window.body(), "A later draft");
    assert!(window.find("unsaved-indicator").is_some());
    drop(window);

    let mut recovered = open();
    let Record(copy) = page(&mut recovered, "New observations", 0, 0.)[1].clone() else {
        panic!()
    };
    assert_eq!(copy[3].text(), "A later draft");
    assert_eq!(copy[4].text(), "inbox");
    let Record(original) = page(&mut recovered, "Published", 0, 0.)[1].clone() else {
        panic!()
    };
    assert_eq!(original[3].text(), "body");
}

#[test]
fn an_open_delete_alert_cannot_follow_a_siblings_change_of_selection() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let (plan, _) = exact_macos::build::compile_app_plan(&app).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut sibling = Store::open(dir.path().to_owned()).unwrap();
    save(&mut sibling, draft("Keep this one")).unwrap();
    let id = save(&mut sibling, draft("Remove me")).unwrap();
    let mut window = Window::open(&ExactApp::new(plan), dir.path(), 1);
    assert!(window.selected("note-row-2"));
    window.event("delete-btn", None);
    send(&mut sibling, "removeNote", vec![Number(id), Number(id)]).unwrap();
    window.tick();
    window.event("delete-confirm-btn", None);
    assert_eq!(page(&mut sibling, "Keep this", 0, 0.)[2], Number(1.));
}

#[test]
fn embedded_pictures_keep_their_source_out_of_search_summaries_and_writing_counts() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let (plan, _) = exact_macos::build::compile_app_plan(&path).unwrap();
    let app = ExactApp::new(plan);
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().to_owned()).unwrap();
    let Record(entry) = draft("Album") else {
        panic!()
    };
    let mut note = entry.to_vec();
    let source = format!(
        "A ![rock pool](data:image/png;base64,{}) today",
        "aGVs".repeat(3000)
    );
    note[3] = source.clone().into();
    save(&mut store, Value::record(note)).unwrap();
    let listing = page(&mut store, "today", 0, 0.);
    let Value::List(rows) = &listing[0] else {
        panic!()
    };
    let Record(first) = &rows[0] else { panic!() };
    assert_eq!(first[3].as_str(), Some("A rock pool today"));
    assert_eq!(page(&mut store, "aGVs", 0, 0.)[2], Number(0.));
    drop(store);
    let mut win = Window::open(&app, dir.path(), 1);
    assert_eq!(win.body(), source);
    assert_eq!(win.label("char-count"), "17 chars");
    assert_eq!(win.label("word-count"), "4 words");
    win.event("preview-btn", None);
    assert_eq!(win.label("markdown-preview"), source);
}

#[test]
fn writing_stats_follow_edits_and_reopen_at_the_reading_time_boundary() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let (plan, _) = exact_macos::build::compile_app_plan(&path).unwrap();
    let app = ExactApp::new(plan);
    let dir = tempfile::tempdir().unwrap();
    let mut seed = Store::open(dir.path().to_owned()).unwrap();
    save(&mut seed, draft("Writing")).unwrap();
    let mut win = Window::open(&app, dir.path(), 1);
    win.event("editor-body", Some("  \n\t"));
    assert_eq!(win.label("word-count"), "0 words");
    assert!(win.find("reading-time").is_none());
    win.event("editor-body", Some("Café\u{a0}"));
    assert_eq!(win.label("word-count"), "1 word");
    let text = "hello ".repeat(199) + "世界";
    win.event("editor-body", Some(&text));
    assert_eq!(win.label("word-count"), "200 words");
    assert_eq!(win.label("reading-time"), "1 min read");
    win.event("editor-body", Some(&(text + "\u{3000}🌲")));
    win.event("save-note", None);
    drop(win);
    let mut win = Window::open(&app, dir.path(), 2);
    assert_eq!(win.label("word-count"), "201 words");
    assert_eq!(win.label("reading-time"), "2 min read");
    let long = "example ".repeat(10_000);
    let args = Value::list(vec![long.into()]).to_bytes();
    let bytes = win.ibex.invoke_bytes("writingStats", &args).unwrap().0;
    assert_eq!(
        Value::from_bytes(&bytes).unwrap(),
        Value::record(vec![Number(10_000.), Number(50.), Number(80_000.)])
    );
}

#[test]
fn failed_checkpoint_does_not_resurrect_a_saved_then_deleted_note() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Store::open(dir.path().to_owned()).unwrap();
    let mut store = open();
    let stage = dir.path().join("drafts/0/pending");
    send(&mut store, "checkpointDraft", vec![draft("Old")]).unwrap();
    std::fs::create_dir(&stage).unwrap();
    assert!(send(&mut store, "checkpointDraft", vec![draft("Latest")]).is_err());
    assert!(save(&mut store, draft("Latest")).is_err());
    assert_eq!(page(&mut store, "", 0, 0.)[2], Number(0.));
    std::fs::remove_dir(&stage).unwrap();
    let id = save(&mut store, draft("Latest")).unwrap();
    assert_eq!(page(&mut store, "Latest", 0, 0.)[2], Number(1.));
    send(&mut store, "removeNote", vec![Number(id), Number(id)]).unwrap();
    drop(store);
    assert_eq!(page(&mut open(), "", 0, 0.)[2], Number(0.));
}

#[test]
fn failed_checkpoint_preserves_later_typing_but_honors_explicit_discard() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Store::open(dir.path().to_owned()).unwrap();
    let mut store = open();
    let stage = dir.path().join("drafts/0/pending");
    send(&mut store, "checkpointDraft", vec![draft("Submitted")]).unwrap();
    std::fs::create_dir(&stage).unwrap();
    assert!(send(&mut store, "checkpointDraft", vec![draft("Later")]).is_err());
    std::fs::remove_dir(&stage).unwrap();
    save(&mut store, draft("Submitted")).unwrap();
    let journal = std::fs::read(dir.path().join("drafts/0/draft")).unwrap();
    assert_eq!(Value::from_bytes(&journal).unwrap(), draft("Later"));
    drop(store);

    let mut reopened = open();
    assert_eq!(page(&mut reopened, "Later", 0, 0.)[2], Number(1.));
    assert_eq!(page(&mut reopened, "Submitted", 0, 0.)[2], Number(1.));
    std::fs::create_dir(&stage).unwrap();
    assert!(send(&mut reopened, "checkpointDraft", vec![draft("Discarded")]).is_err());
    send(&mut reopened, "discardDraft", vec![]).unwrap();
    std::fs::remove_dir(&stage).unwrap();
    save(&mut reopened, draft("New")).unwrap();
    drop(reopened);
    assert_eq!(page(&mut open(), "Discarded", 0, 0.)[2], Number(0.));
}

#[test]
fn native_typing_traits_select_field_hints_in_isolation() {
    let config = exact_macos::MacosAppConfig::defaults_for("Writing");
    for tag in ["input", "textarea"] {
        for attr in [
            "-exact-smart-quotes=false",
            "-exact-smart-dashes=false",
            "-exact-text-replacement=false",
            "spellcheck=false",
            r#"autocorrect="off""#,
        ] {
            let plan = contract::compile(&format!(
                "component App:\n  state draft = \"\"\n  view:\n    {tag} bind=draft aria-label=\"Draft\" {attr}\n"
            )).unwrap();
            let selected = exact_macos::select::select_for_plan(&plan, &config, true);
            assert!(selected.native_hints, "{tag} {attr}");
            assert_ne!(
                exact_core_plan::native_tables::selection_for_native(&plan, false),
                0
            );
        }
    }
}

#[test]
fn native_typing_traits_require_text_and_booleans() {
    for node in [
        "row -exact-smart-quotes=false",
        r#"input type="checkbox" aria-label="Done" -exact-smart-dashes=true"#,
        r#"textarea aria-label="Draft" -exact-text-replacement="off""#,
    ] {
        assert!(
            contract::compile(&format!("component App:\n  view:\n    {node}\n")).is_err(),
            "{node}"
        );
    }
}

#[test]
fn markdown_editor_selects_only_editable_markdown_plans() {
    let config = exact_macos::MacosAppConfig::defaults_for("Drafts");
    for (view, expected) in [
        (
            r#"textarea bind=draft markup="markdown" aria-label="Body""#,
            true,
        ),
        (
            r#"textarea bind=draft markup=(styled ? "markdown" : "none") aria-label="Body""#,
            true,
        ),
        (r#"textarea bind=draft aria-label="Body""#, false),
        (
            r#"textarea bind=draft markup="none" aria-label="Body""#,
            false,
        ),
        (r#"text "A **reader**" markup="markdown""#, false),
    ] {
        let src = format!(
            "component App:\n  state draft = \"\"\n  state styled = true\n  view:\n    {view}\n"
        );
        let plan = contract::compile(&src).unwrap();
        let selected = exact_macos::select::select_for_plan(&plan, &config, true);
        let (header, links) = exact_macos::links::emit_links(&selected);
        assert_eq!(header.contains("exact_mac_markdown("), expected, "{view}");
        assert_eq!(
            links.contains("class MacMarkdownEditor"),
            expected,
            "{view}"
        );
        assert_eq!(links.contains("class MacMarkdownArea:"), expected, "{view}");
        assert_eq!(links.contains("class MacInlineImage:"), expected, "{view}");
        assert_eq!(links.contains("import libxml2"), expected, "{view}");
        if expected {
            assert!(selected.native_hints && !selected.no_std);
            assert!(links.contains(r#"["http", "https", "mailto", "tel"].contains(scheme)"#));
            assert_ne!(
                exact_core_plan::native_tables::selection_for_native(&plan, false),
                0
            );
        }
    }
}

#[test]
fn window_focus_link_requires_a_page_with_the_field() {
    let config = exact_macos::MacosAppConfig::defaults_for("Window");
    for (field, ty, expected) in [
        ("hasFocus", "bool", true),
        ("persisted", "bool", true),
        ("restores", "number", true),
        ("visibilityState", "string", true),
        ("onLine", "bool", false),
    ] {
        let source = r#"
type Page = { FIELD: TYPE }
component App:
  resource page = exactPage() as shape Page
  view:
    text `Page ${page.FIELD}`
"#
        .replace("FIELD", field)
        .replace("TYPE", ty);
        let plan = contract::compile(&source).unwrap();
        let selected = exact_macos::select::select_for_plan(&plan, &config, true);
        let (header, links) = exact_macos::links::emit_links(&selected);
        assert_eq!(header.contains("exact_mac_window_page("), expected);
        assert_eq!(links.contains("exact_mac_window_page("), expected);
    }
}

#[test]
fn glass_link_covers_each_native_button_style_and_leaves_plain_boxes_alone() {
    let config = exact_macos::MacosAppConfig::defaults_for("Glass");
    let emit = |source: &str| {
        let plan = contract::compile(source).unwrap();
        let selected = exact_macos::select::select_for_plan(&plan, &config, true);
        exact_macos::links::emit_links(&selected).1
    };
    let plain = emit(
        "component App:\n  view:\n    column backgroundMaterial=\"none\":\n      text \"Title\"\n",
    );
    assert!(!plain.contains("NSGlassEffectView"));
    assert!(!plain.contains("ExactSceneMaterial"));
    assert!(!plain.contains("SceneTable.dialog"));
    assert!(!plain.contains("view is MacMaterialView"));
    assert!(!plain.contains("NSGlassEffectContainerView"));
    let dialog = r#"component App:
  action show:
    showModal("sheet")
  view:
    column:
      button press=show:
        text "New"
      dialog id="sheet" width=320 height=180 aria-label="New" backgroundMaterial="glass":
        input aria-label="Title"
        button commandfor="sheet" command="close":
          text "Cancel"
"#;
    let field_effect = "private var backgrounds: [UInt32: MacMaterialView]";
    let field =
        "component App:\n  view:\n    input aria-label=\"Title\" backgroundMaterial=\"chrome\"\n";
    assert!(emit(field).contains(field_effect));
    assert!(!emit(&field.replace("chrome", "none")).contains(field_effect));
    let panel = "class MacGlassPanel: NSPanel";
    let sheet = emit(dialog);
    assert!(sheet.contains(panel));
    assert!(sheet.contains("row.table == SceneTable.dialog.rawValue"));
    assert!(!emit(&dialog.replace(r#" backgroundMaterial="glass""#, "")).contains(panel));
    for (name, clear, prominent) in [
        ("glass", false, false),
        ("clear-glass", true, false),
        ("prominent-glass", false, true),
        ("prominent-clear-glass", true, true),
    ] {
        let source = format!(
            r#"component App:
  state show = false
  action toggle:
    show = !show
  view:
    button press=toggle buttonStyle="{name}":
      text "Open"
"#
        );
        let links = emit(&source);
        assert!(!links.contains(panel));
        assert!(!links.contains(field_effect));
        let clip = links.split_once("struct MacMaterialCapture").expect(name).1;
        assert!(clip.contains("view is MacMaterialView"), "{name}");
        let buttons = links.split_once("switch row.button_style").expect(name).1;
        let ordinal = exact_schema::BUTTON_STYLES
            .iter()
            .position(|s| *s == name)
            .unwrap()
            + 1;
        assert!(
            buttons.contains(&format!(
                "case {ordinal}: return .glass(clear: {clear}, prominent: {prominent})"
            )),
            "{name}"
        );
    }
}
