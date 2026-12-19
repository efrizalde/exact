//! The development entries on [`Collecting`] that need no compiler: a title typed through
//! [`Collecting::type_from_host`] and an add through the ordinary dispatch reach the door as
//! one edit and the read its answer demands, a publication left due is run before the
//! entry returns, and app/HTTP replies retry owed collection publications. The seed is an
//! entry that skips the publish.

use super::*;
use exact_collection_api::origin::OriginInterim;
use exact_collection_door::OriginPort;
use exact_core_engine::Compiled;
use std::path::Path;

const APP: &str = "dev.exact.notes";
pub(super) const NOTES: &str = r#"type Note = {
  id: string,
  title: string,
}
collection notes: Note key id origin:
  order (id)
component Notes:
  state draft = ""
  action typeTitle(v: string):
    draft = v
  action add:
    write notes.add(Note(title=draft))
  view:
    column:
      input value=draft input=typeTitle aria-label="New title" testId="draft"
      button "Add note" press=add testId="add"
      list virtualized=true height=384 estimated-item-height=48 testId="notes":
        for n in notes:
          row height=48 testId=`row-${n.id}`:
            text n.title
"#;

type Typing = fn(&mut Collecting, &str, String) -> Result<Option<bool>, Verdict>;

/// The seed: the inner engine's typing, with no publication after it.
fn unpublished(me: &mut Collecting, test_id: &str, text: String) -> Result<Option<bool>, Verdict> {
    me.engine.type_from_host(test_id, text)
}

fn compiled() -> (tempfile::TempDir, contract::CompiledCollection) {
    compiled_from(NOTES)
}

/// `source` compiled as an app's `app.contract`, with its development map.
pub(super) fn compiled_from(source: &str) -> (tempfile::TempDir, contract::CompiledCollection) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    let app = contract::compile_path_collection_mapped(&dir.path().join("app.contract"));
    (dir, app.unwrap())
}

#[test]
fn paged_collection_window_loads_the_new_slot_after_the_original_code() {
    let (_dir, app) = compiled();
    let opened = CollectionPlan::decode_flat(&app.envelope, Admission::Open).unwrap();
    let mut plan = opened.plan().clone();
    plan.code_mut().resize(65_537, Opcode::Return as u8);
    let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(opened.declaration())).unwrap();
    let opened = CollectionPlan::decode_flat(&bytes, Admission::Open).unwrap();
    let original = opened.plan();
    assert!(original.is_code_paged());
    let mut inner = original.clone();
    let declaration = opened.declaration();
    let window = feed_window(&mut inner, declaration).unwrap();
    let subject = inner.region(declaration.region).subject;
    assert_eq!(subject.offset as usize, original.code_len());
    let mut load = vec![Opcode::LoadSlot as u8];
    load.extend(window.0.to_le_bytes());
    load.push(Opcode::Return as u8);
    assert_eq!(inner.code_at(subject), load);
    assert_eq!(inner.code_len(), original.code_len() + load.len());
    assert_eq!(Plan::decode(&inner.encode()).unwrap(), inner);
    assert_eq!(original, &plan);
    assert!(!original.is_code_materialized());
}

/// An engine opened from `app` with its map, as the development package's
/// `Development::compiled` opens one.
pub(super) fn mapped(app: &contract::CompiledCollection) -> Collecting {
    mapped_at(app, origin()).unwrap()
}

/// [`mapped`] under `origin`, or why the envelope does not open.
pub(super) fn mapped_at(
    app: &contract::CompiledCollection,
    origin: Origin,
) -> Result<Collecting, String> {
    let directory = app.directory.clone();
    let inner = |plan, _: &CollectionPlan| {
        let compiled = Compiled::mapped(plan, &app.map, directory)?;
        CoreEngine::compiled(&compiled, 7)
    };
    Collecting::opened(&app.envelope, 7, DEFAULT_VIEWPORT, origin, inner)
}

pub(super) fn origin() -> Origin {
    let mut next = 0u8;
    let draws = Draws::Live(Box::new(move || {
        next += 1;
        [next; 16]
    }));
    let app_id = APP.into();
    Origin {
        app_id,
        epoch: 1,
        draws,
    }
}

/// The port the door's work is answered by, over the catalog the plan declares.
pub(super) fn port(app: &contract::CompiledCollection) -> OriginInterim<'static> {
    let catalog = Box::leak(Box::new(descriptor(&app.plan, APP).unwrap()));
    OriginInterim::admit(catalog, APP, "notes").unwrap()
}

pub(super) fn present(engine: &mut Collecting) {
    while let Some(revision) = engine.take_revision().unwrap() {
        let h = revision.header;
        let shown = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    }
}

/// Answer every released item until none is released; the kinds answered, in order.
pub(super) fn serve(
    engine: &mut Collecting,
    port: &mut OriginInterim<'static>,
) -> Vec<CollectionKind> {
    let mut kinds = Vec::new();
    loop {
        let work = engine.take_collection_work();
        if work.is_empty() {
            return kinds;
        }
        for CollectionWork { capability, op } in work {
            kinds.push(op.kind());
            let reply = match op {
                CollectionOp::Open { app_id, name } => {
                    CollectionReply::Opened(port.open(&app_id, &name))
                }
                CollectionOp::Edit(edit) => CollectionReply::Edited(port.edit(edit)),
                CollectionOp::Read { from, limit } => {
                    CollectionReply::Read(port.read(&from, false, limit))
                }
                CollectionOp::Replace { .. } | CollectionOp::CommitPage(_) => {
                    panic!("an origin collection replaces nothing and commits no page")
                }
            };
            assert_eq!(
                engine.deliver_collection(&capability, reply),
                Verdict::Accepted
            );
            present(engine);
        }
    }
}

/// Type `title` into the draft and press add, as a host does.
pub(super) fn typed(engine: &mut Collecting, title: &str) {
    let typed = engine.type_from_host("draft", title.into());
    assert_eq!(typed, Ok(Some(false)));
    let add = node(engine, "add");
    assert_eq!(engine.post(Event::Press { node: add }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    present(engine);
}

fn node(engine: &mut Collecting, test_id: &str) -> Node {
    let find = Question::Find {
        test_id: test_id.into(),
    };
    match engine.sync(find) {
        Ok(Answered::Node(Some(node))) => node,
        other => panic!("find {test_id}: {other:?}"),
    }
}

fn label_reply(label: &str) -> Reply {
    Reply::Called(Ok(Value::str(label).to_bytes()))
}

#[test]
fn a_wrong_type_reply_reports_refusal_and_publishes_owed_rows() {
    app_reply_with_owed_rows(
        "!failed(label)",
        Reply::Called(Ok(Value::Number(12.).to_bytes())),
        Verdict::Accepted,
    );
}

#[test]
fn a_changed_app_reply_retries_the_owed_collection_failure() {
    app_reply_with_owed_rows(
        "label != \"ready\" && !failed(label)",
        label_reply("ready"),
        Verdict::Accepted,
    );
}

#[test]
fn an_equal_app_reply_retries_owed_rows_when_the_resource_status_changes() {
    for read in ["pending(label)", "!current(label)"] {
        app_reply_with_owed_rows(read, label_reply("one"), Verdict::Accepted);
    }
}

#[test]
fn an_app_failure_with_the_same_value_retries_the_owed_collection_failure() {
    let failed = || {
        Reply::Called(Err(CallFailure::new(
            CallFailureKind::Unavailable,
            "heading is unavailable",
        )))
    };
    app_reply_with_owed_rows("!failed(label)", failed(), Verdict::Accepted);
    app_reply_with_owed_rows(
        "pending(label) || current(label) || failed(label)",
        failed(),
        Verdict::CommitRefused,
    );
}

fn app_reply_with_owed_rows(trap_when: &str, answer: Reply, retry: Verdict) {
    for retained in [1, 8] {
        app_reply_with_retained_rows(trap_when, answer.clone(), retry, retained);
    }
}

fn app_reply_with_retained_rows(trap_when: &str, answer: Reply, retry: Verdict, retained: usize) {
    let source = format!(
        r#"type Note = {{
  id: string,
  title: string,
}}
collection notes: Note key id origin:
  order (id)
component Notes:
  state requested = false
  state armed = true
  state zero = 0
  resource label = heading(requested) as shape string else empty()
  action refresh:
    requested = true
  action add:
    write saved = notes.add(Note(title=label))
  action disarm:
    armed = false
  action check:
    if pending(label):
      zero = zero
  view:
    column:
      text label
      button "Refresh" press=refresh testId="refresh"
      button "Add" press=add testId="add"
      button "Disarm" press=disarm testId="disarm"
      button "Check" press=check testId="check"
      if pending(label):
        text "Loading label"
      if armed:
        if failed(notes):
          if {trap_when}:
            for i in range(1 / zero) key=i:
              text "never"
      if failed(notes):
        text "Collection failed"
      if failed(label):
        text "Label failed"
      list virtualized=true height=192 estimated-item-height=48:
        for n in notes:
          text n.title height=48
"#
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.contract");
    std::fs::write(&path, source).unwrap();
    std::fs::write(
        dir.path().join("app.ts"),
        "export function heading(_: boolean): string { return 'one'; }",
    )
    .unwrap();
    let app = contract::compile_path_collection_mapped(&path).unwrap();
    let plan = CollectionPlan::decode_flat(&app.envelope, Admission::Open).unwrap();
    let selection = CollectionLinks::FLAT.select(plan).unwrap();
    let mut engine =
        Collecting::opened_selected(selection, 7, DEFAULT_VIEWPORT, origin(), |plan, _| {
            let compiled = Compiled::mapped(plan, &app.map, app.directory.clone())?;
            CoreEngine::compiled(&compiled, 7)
        })
        .unwrap();
    let mut port = port(&app);
    engine.open("/").unwrap();
    present(&mut engine);
    assert_eq!(
        serve(&mut engine, &mut port),
        [CollectionKind::Open, CollectionKind::Read]
    );
    let first = engine.take_calls().pop().unwrap();
    assert_eq!(
        engine.deliver(&first.capability, label_reply("one")),
        Verdict::Accepted
    );
    let press = |engine: &mut Collecting, id| {
        let node = node(engine, id);
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted, "{id}");
        present(engine);
    };
    for _ in 0..retained {
        press(&mut engine, "add");
        assert_eq!(
            serve(&mut engine, &mut port).first(),
            Some(&CollectionKind::Edit)
        );
    }
    let rows = engine.slot("notes");
    assert!(matches!(rows, Some(Value::List(rows)) if rows.len() == retained));
    press(&mut engine, "refresh");
    let calls = engine.take_calls();
    let [echo] = calls.as_slice() else {
        panic!("one refresh call")
    };
    assert_eq!(
        Value::from_bytes(&echo.args).unwrap(),
        Value::list(vec![Value::Bool(true)])
    );

    port.uncertain_next(exact_collection_api::origin::Uncertain::Applied);
    press(&mut engine, "add");
    let work = engine.take_collection_work();
    let [CollectionWork {
        capability,
        op: CollectionOp::Edit(edit),
    }] = work.as_slice()
    else {
        panic!("one edit")
    };
    let collection_answer = CollectionReply::Edited(port.edit(edit.clone()));
    assert_eq!(
        engine.deliver_collection(capability, collection_answer),
        Verdict::CommitRefused
    );
    let before = engine.slot("notes").unwrap().clone();

    let from = engine.next_turn_index();
    let publications = engine.counts().publications;
    let wrong_type = matches!(&answer, Reply::Called(Ok(bytes)) if
        matches!(Value::from_bytes(bytes), Ok(Value::Number(_))));
    assert_eq!(
        engine.deliver(&echo.capability, answer.clone()),
        if wrong_type {
            Verdict::ReplyRefused
        } else {
            Verdict::Accepted
        }
    );
    assert_eq!(
        engine.counts().publications - publications,
        1,
        "{trap_when}, {retained} retained rows"
    );
    let turns = engine.turns(from);
    let ticket = Collecting::collection_info(capability).ticket;
    assert_eq!(
        turns.len(),
        2,
        "an app reply must retry the owed publication"
    );
    assert_eq!(turns[1].cause, Cause::Deliver(ticket));
    assert_eq!(turns[1].verdict, retry, "{trap_when}");
    let screen = engine.engine().screen().unwrap();
    let label = if answer == label_reply("ready") {
        "ready"
    } else {
        "one"
    };
    assert!(screen.iter().any(|text| text == label));
    assert_eq!(
        screen.iter().any(|text| text == "Collection failed"),
        retry == Verdict::Accepted,
    );
    if wrong_type {
        assert!(screen.iter().any(|text| text == "Label failed"));
    }
    if retry == Verdict::Accepted {
        return;
    }
    assert_eq!(engine.slot("notes"), Some(&before));

    let from = engine.next_turn_index();
    press(&mut engine, "disarm");
    let turns = engine.turns(from);
    assert_eq!(
        turns.len(),
        2,
        "a slot write must still retry the publication"
    );
    assert_eq!(turns[1].verdict, Verdict::Accepted);
    assert_eq!(turns[1].cause, Cause::Deliver(ticket));
}

/// What the door and the window show after typing through `typing` and adding.
fn typed_then_added(typing: Typing) -> Result<(), String> {
    use CollectionKind::{Open, Read};
    let (_dir, app) = compiled();
    let mut engine = mapped(&app);
    let mut port = port(&app);
    engine.open("/").map_err(|e| format!("{e:?}"))?;
    present(&mut engine);
    assert_eq!(serve(&mut engine, &mut port), [Open, Read]);
    // A title typed through the entry, then an add through the ordinary dispatch.
    assert_eq!(
        typing(&mut engine, "draft", "first".into()),
        Ok(Some(false))
    );
    let add = node(&mut engine, "add");
    assert_eq!(engine.post(Event::Press { node: add }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    present(&mut engine);
    let work = engine.take_collection_work();
    let edits: Vec<_> = (work.iter())
        .filter_map(|w| match &w.op {
            CollectionOp::Edit(edit) => Some(edit.writes.clone()),
            _ => None,
        })
        .collect();
    let title = records::Value::Text("first".into());
    let added = matches!(&edits[..], [writes] if matches!(&writes[..],
        [Write::Add(row)] if row.fields.get(1) == Some(&title)));
    if work.len() != 1 || !added {
        return Err(format!(
            "the typed title and the add are one edit: {edits:?}"
        ));
    }
    let answer = |port: &mut OriginInterim<'static>, op: &CollectionOp| match op {
        CollectionOp::Edit(edit) => CollectionReply::Edited(port.edit(edit.clone())),
        other => panic!("an edit, not {other:?}"),
    };
    for CollectionWork { capability, op } in work {
        let reply = answer(&mut port, &op);
        assert_eq!(
            engine.deliver_collection(&capability, reply),
            Verdict::Accepted
        );
    }
    present(&mut engine);
    let demanded: Vec<_> = (engine.take_collection_work().into_iter())
        .map(|w| w.op.kind())
        .collect();
    if demanded != [Read] {
        return Err(format!("the edit's answer demands one read: {demanded:?}"));
    }
    // A publication left due is run before the entry returns, as `run` runs it.
    let due = |engine: &Collecting| engine.hook.as_ref().unwrap().borrow().due;
    for typed in ["second", "third"] {
        engine.hook.as_ref().unwrap().borrow_mut().due = true;
        let turns = engine.next_turn_index();
        assert_eq!(typing(&mut engine, "draft", typed.into()), Ok(Some(false)));
        let published = engine.next_turn_index() - turns;
        if due(&engine) || published != 2 {
            return Err(format!(
                "the publication due is run before the entry returns: due {}, {published} turns",
                due(&engine)
            ));
        }
    }
    let draft = engine.engine().state(&["draft".into()]);
    assert_eq!(draft, Ok(vec!["\"third\"".into()]));
    Ok(())
}

#[test]
fn a_typed_title_and_an_add_reach_the_door_as_one_edit_and_its_read() {
    assert_eq!(typed_then_added(Collecting::type_from_host), Ok(()));
}

#[test]
fn an_entry_that_skips_the_publish_is_refused() {
    let refused = typed_then_added(unpublished).expect_err("the seed is refused");
    assert!(refused.contains("before the entry returns"), "{refused}");
}

#[path = "reply_tests.rs"]
mod reply_tests;

#[test]
fn running_plan_opens_the_compiled_account_envelope() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contract/tests/fixtures/account/app.contract");
    let compiled = contract::compile_path_collection_mapped(&fixture).unwrap();
    let plan = Collecting::running_plan(&compiled.envelope).unwrap();
    assert_eq!(plan.app_id, compiled.plan.plan().app_id);
    assert!(plan
        .resources
        .iter()
        .any(|r| plan.str(r.source) == "exactAccount"));
    let inner = compiled.plan.plan();
    let declaration = compiled.plan.declaration();
    assert_eq!(plan.slots.len(), inner.slots.len() + 1);
    let window = plan.slots.last().unwrap();
    assert_eq!(plan.str(window.name), declaration.name);
    let region = declaration.region.0 as usize;
    assert_eq!(window.init, inner.regions[region].subject);
    let (subject, _) = plan.read_code_at(plan.regions[region].subject);
    let mut expected = vec![Opcode::LoadSlot as u8];
    expected.extend((inner.slots.len() as u32).to_le_bytes());
    expected.push(Opcode::Return as u8);
    assert_eq!(subject, expected);
}
