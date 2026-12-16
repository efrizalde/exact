use super::*;

const NOTE_APP: &str = r#"type Note = {
  id: string,
  title: string,
}
collection notes: Note key id origin:
  order (id)
"#;

fn open(source: &str) -> (tempfile::TempDir, Collecting, OriginInterim<'static>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.contract");
    std::fs::write(&path, [NOTE_APP, source].concat()).unwrap();
    std::fs::write(
        dir.path().join("app.json"),
        format!(r#"{{"app":{{"id":{APP:?},"name":"Notes"}}}}"#),
    )
    .unwrap();
    let compiled = contract::compile_path_collection_mapped(&path).unwrap();
    let plan = CollectionPlan::decode_flat(&compiled.envelope, Admission::Open).unwrap();
    let selection = CollectionLinks::FLAT.select(plan).unwrap();
    let mut engine =
        Collecting::opened_selected(selection, 7, DEFAULT_VIEWPORT, origin(), |plan, _| {
            let compiled = Compiled::mapped(plan, &compiled.map, compiled.directory.clone())?;
            CoreEngine::compiled(&compiled, 7)
        })
        .unwrap();
    let writer = port(&compiled);
    engine.open("/").unwrap();
    present(&mut engine);
    (dir, engine, writer)
}

fn app(source: &str) -> (tempfile::TempDir, Collecting, OriginInterim<'static>) {
    let (dir, mut engine, mut writer) = open(source);
    assert_eq!(
        serve(&mut engine, &mut writer),
        [CollectionKind::Open, CollectionKind::Read]
    );
    (dir, engine, writer)
}

fn press(engine: &mut Collecting, id: &str) {
    let node = node(engine, id);
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    present(engine);
}

fn owe(engine: &mut Collecting, writer: &mut OriginInterim<'_>) -> Ticket {
    writer.uncertain_next(exact_collection_api::origin::Uncertain::Applied);
    press(engine, "add");
    let [work]: [_; 1] = engine.take_collection_work().try_into().unwrap();
    let CollectionOp::Edit(edit) = work.op else {
        panic!("one edit must be released");
    };
    assert_eq!(
        engine.deliver_collection(&work.capability, CollectionReply::Edited(writer.edit(edit))),
        Verdict::CommitRefused
    );
    Collecting::collection_info(&work.capability).ticket
}

fn failed(message: &str) -> Reply {
    Reply::Called(Err(CallFailure::new(CallFailureKind::Unavailable, message)))
}

fn published(engine: &Collecting, from: u64, owed: Ticket) {
    let turns = engine.turns(from);
    assert_eq!(turns.len(), 2, "{turns:?}");
    assert_eq!(turns[1].cause, Cause::Deliver(owed));
    assert_eq!(turns[1].verdict, Verdict::Accepted);
    assert!(engine
        .engine()
        .screen()
        .unwrap()
        .iter()
        .any(|line| line == "Collection failed"));
}

fn response(body: &[u8]) -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![],
        body: body.to_vec(),
    }
}

#[test]
fn a_changed_failure_message_wakes_a_projection_with_the_same_retained_value() {
    for retained in [1, 8] {
        let (_dir, mut engine, mut writer) = app(r#"component Notes:
  state zero = 0
  resource label = heading() as shape string else empty()
  derive message = match failure(label) { case some(f) => f.message, case none => "" }
  action refresh:
    refresh label
  action add:
    write notes.add(Note(title=label))
  view:
    column:
      button "Add" press=add testId="add"
      button "Refresh" press=refresh testId="refresh"
      if failed(notes):
        if message != "denied":
          for i in range(1 / zero) key=i:
            text "never"
        text "Collection failed"
      list virtualized=true height=192 estimated-item-height=48:
        for n in notes:
          text n.title height=48
"#);
        let [first]: [_; 1] = engine.take_calls().try_into().unwrap();
        assert_eq!(
            engine.deliver(&first.capability, label_reply("one")),
            Verdict::Accepted
        );
        for _ in 0..retained {
            press(&mut engine, "add");
            assert_eq!(
                serve(&mut engine, &mut writer).first(),
                Some(&CollectionKind::Edit)
            );
        }
        press(&mut engine, "refresh");
        let [offline]: [_; 1] = engine.take_calls().try_into().unwrap();
        assert_eq!(
            engine.deliver(&offline.capability, failed("offline")),
            Verdict::Accepted
        );
        let owed = owe(&mut engine, &mut writer);
        press(&mut engine, "refresh");
        let [denied]: [_; 1] = engine.take_calls().try_into().unwrap();
        let from = engine.next_turn_index();
        assert_eq!(
            engine.deliver(&denied.capability, failed("denied")),
            Verdict::Accepted
        );
        published(&engine, from, owed);
        assert_eq!(engine.resource("label"), Some(&Value::str("one")));
    }
}

#[test]
fn a_failed_app_mutation_wakes_a_projection_without_writing_a_result() {
    let (_dir, mut engine, mut writer) = app(r#"component Notes:
  state zero = 0
  mutation saved as shape string
  action sendNote:
    send saved = save()
  action add:
    write notes.add(Note(title="one"))
  view:
    column:
      button "Add" press=add testId="add"
      button "Send" press=sendNote testId="send"
      if failed(notes):
        if pending(saved):
          for i in range(1 / zero) key=i:
            text "never"
        text "Collection failed"
      list virtualized=true height=192 estimated-item-height=48:
        for n in notes:
          text n.title height=48
"#);
    press(&mut engine, "send");
    let [save]: [_; 1] = engine.take_calls().try_into().unwrap();
    assert_eq!(save.target, "saved");
    let owed = owe(&mut engine, &mut writer);
    let from = engine.next_turn_index();
    assert_eq!(
        engine.deliver(&save.capability, failed("denied")),
        Verdict::Accepted
    );
    published(&engine, from, owed);
    assert_eq!(engine.slot("saved"), Some(&Value::Option(None)));
}

#[test]
fn an_equal_http_reply_wakes_the_projection() {
    let (_dir, mut engine, mut writer) = app(r#"source heading() -> string:
  url "https://example.test/heading"
component Notes:
  state zero = 0
  resource label = heading() as shape string else empty()
  action refresh:
    refresh label
  action add:
    write notes.add(Note(title=label))
  view:
    column:
      button "Add" press=add testId="add"
      button "Refresh" press=refresh testId="refresh"
      if failed(notes):
        if pending(label):
          for i in range(1 / zero) key=i:
            text "never"
        text "Collection failed"
      list virtualized=true height=192 estimated-item-height=48:
        for n in notes:
          text n.title height=48
"#);
    let first = engine.take_work();
    assert_eq!(first.len(), 1);
    assert_eq!(
        engine.deliver(&first[0].capability, response(br#""one""#)),
        Verdict::Accepted
    );
    press(&mut engine, "refresh");
    let equal = engine.take_work();
    assert_eq!(equal.len(), 1);
    let owed = owe(&mut engine, &mut writer);
    let from = engine.next_turn_index();
    assert_eq!(
        engine.deliver(&equal[0].capability, response(br#""one""#)),
        Verdict::Accepted
    );
    published(&engine, from, owed);
    assert_eq!(engine.resource("label"), Some(&Value::str("one")));
}

#[test]
fn an_equal_reply_can_unblock_the_projection_by_starting_another_request() {
    let (_dir, mut engine, mut writer) = app(r#"source heading() -> string:
  url "https://example.test/heading"
source details() -> string:
  url "https://example.test/details"
component Notes:
  state zero = 0
  state enabled = false
  resource label = heading() as shape string else empty()
  resource detail = details() when enabled && !pending(label) as shape string else empty()
  action refresh:
    enabled = true
    refresh label
  action add:
    write notes.add(Note(title=label))
  view:
    column:
      button "Add" press=add testId="add"
      button "Refresh" press=refresh testId="refresh"
      if failed(notes):
        if !pending(detail):
          for i in range(1 / zero) key=i:
            text "never"
        text "Collection failed"
      list virtualized=true height=192 estimated-item-height=48:
        for n in notes:
          text n.title height=48
"#);
    let [first]: [_; 1] = engine.take_work().try_into().unwrap();
    assert_eq!(
        engine.deliver(&first.capability, response(br#""one""#)),
        Verdict::Accepted
    );
    press(&mut engine, "refresh");
    let [equal]: [_; 1] = engine.take_work().try_into().unwrap();
    assert_eq!(equal.target, "label");
    let owed = owe(&mut engine, &mut writer);
    let from = engine.next_turn_index();
    assert_eq!(
        engine.deliver(&equal.capability, response(br#""one""#)),
        Verdict::Accepted
    );
    published(&engine, from, owed);
    let [started]: [_; 1] = engine.take_work().try_into().unwrap();
    assert_eq!(started.target, "detail");
}

#[test]
fn an_equal_reply_retries_a_nonfinite_derive() {
    equal_reply_retries_refused_window(
        "  derive divisor = 1 / (current(notes) && pending(label) ? zero : 1)\n",
    );
}

#[test]
fn an_equal_reply_retries_a_trapping_task_key() {
    equal_reply_retries_refused_window(
        "  task gated when current(notes) && pending(label) key=range(1 / zero).length:\n    after(10, add)\n",
    );
}

fn equal_reply_retries_refused_window(refusal: &str) {
    let source = format!(
        r#"source heading() -> string:
  url "https://example.test/heading"
component Notes:
  state zero = 0
  resource label = heading() as shape string else empty()
  action refresh:
    refresh label
  action add:
    write notes.add(Note(title=label))
{refusal}  view:
    column:
      button "Refresh" press=refresh testId="refresh"
      if current(notes):
        text "Window ready"
      list virtualized=true height=192 estimated-item-height=48:
        for n in notes:
          text n.title height=48
"#
    );
    let (_dir, mut engine, mut writer) = open(&source);
    let [first]: [_; 1] = engine.take_work().try_into().unwrap();
    assert_eq!(
        engine.deliver(&first.capability, response(br#""one""#)),
        Verdict::Accepted
    );
    press(&mut engine, "refresh");
    let [label]: [_; 1] = engine.take_work().try_into().unwrap();
    let [opening]: [_; 1] = engine.take_collection_work().try_into().unwrap();
    let CollectionOp::Open { app_id, name } = opening.op else {
        panic!("collection open")
    };
    assert_eq!(
        engine.deliver_collection(
            &opening.capability,
            CollectionReply::Opened(writer.open(&app_id, &name))
        ),
        Verdict::Accepted
    );
    let [reading]: [_; 1] = engine.take_collection_work().try_into().unwrap();
    let CollectionOp::Read { from, limit } = reading.op else {
        panic!("initial window")
    };
    assert_eq!(
        engine.deliver_collection(
            &reading.capability,
            CollectionReply::Read(writer.read(&from, false, limit))
        ),
        Verdict::CommitRefused,
        "{refusal}"
    );
    let owed = Collecting::collection_info(&reading.capability).ticket;
    let from = engine.next_turn_index();
    let publications = engine.counts().publications;
    assert_eq!(
        engine.deliver(&label.capability, response(br#""one""#)),
        Verdict::Accepted
    );
    let turns = engine.turns(from);
    assert_eq!(turns.len(), 2, "{refusal}: {turns:?}");
    assert_eq!(
        (turns[1].cause.clone(), turns[1].verdict),
        (Cause::Deliver(owed), Verdict::Accepted)
    );
    assert_eq!(engine.counts().publications - publications, 1);
    assert!(engine
        .engine()
        .screen()
        .unwrap()
        .iter()
        .any(|line| line == "Window ready"));
}

/// A wrong-shaped reply whose failure settlement is refused still lets its target go: the
/// status the owed projection read changed, so the projection is retried and stands.
#[test]
fn a_refused_failure_settlement_retries_the_projection_it_unblocks() {
    let (_dir, mut engine, mut writer) = app(r#"component Notes:
  state zero = 0
  resource label = heading() as shape string else empty()
  action refresh:
    refresh label
  action add:
    write notes.add(Note(title=label))
  view:
    column:
      button "Add" press=add testId="add"
      button "Refresh" press=refresh testId="refresh"
      if failed(label):
        if !failed(notes):
          for i in range(1 / zero) key=i:
            text "never"
      if failed(notes):
        if pending(label):
          for i in range(1 / zero) key=i:
            text "never"
        text "Collection failed"
      list virtualized=true height=192 estimated-item-height=48:
        for n in notes:
          text n.title height=48
"#);
    let [first]: [_; 1] = engine.take_calls().try_into().unwrap();
    assert_eq!(
        engine.deliver(&first.capability, label_reply("one")),
        Verdict::Accepted
    );
    press(&mut engine, "refresh");
    let [again]: [_; 1] = engine.take_calls().try_into().unwrap();
    let owed = owe(&mut engine, &mut writer);
    let from = engine.next_turn_index();
    let wrong = Reply::Called(Ok(Value::Number(12.).to_bytes()));
    assert_eq!(
        engine.deliver(&again.capability, wrong),
        Verdict::ReplyRefused
    );
    assert_eq!(engine.turns(from)[0].verdict, Verdict::ReplyRefused);
    published(&engine, from, owed);
}
