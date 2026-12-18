//! Acceptance for the record's reader (LLP 1172.025 A3): the built `exact`, one process
//! per verb, through a notes walk that navigates, cancels a request by Back, types a draft
//! three times, is refused one input, and sends a mutation that is answered. `exact record`
//! reads the walk back as text, compared whole with `record/notes.txt`, and two sessions
//! give the same bytes. `exact why` answers for a cancelled, an answered and an outstanding
//! request, and for a state path written more than once, from the record; a subject it
//! does not answer and another session's ticket are refused by name. No read moves the
//! checkpoint. The seeds run the same walk through a carrier that mutates the record or
//! the answer, and are refused at a named step.
mod support;

use serde_json::Value;
use std::path::{Path, PathBuf};
use support::walk::{passes, refused, run, Wrong};
use support::{Scratch, Seed};

const EXPECTED: &str = "tests/record/notes.txt";

/// What a walk leaves for the checks after it: the checkpoints it read, by turns.
struct Walked {
    /// `at[n]` is the checkpoint after `n` turns that moved the session: a refused input
    /// stands at the checkpoint before it (LLP 1172.005 E12).
    at: Vec<String>,
}

/// One step of the walk: a passing envelope, one turn more than the last; its checkpoint.
fn step(
    app: &Path,
    at: &mut Vec<String>,
    name: &str,
    words: &[&str],
    ok: fn(&Value) -> bool,
) -> Result<(), Wrong> {
    let e = run(app, name, words)?;
    at.push(passes(name, &e, at.len() as u64, ok)?);
    Ok(())
}

/// The walk: twelve turns, each checked by its envelope.
fn walk(app: &Path) -> Result<Walked, Wrong> {
    let mut at = vec![String::new()];
    let at = &mut at;
    step(app, at, "open /", &["open", "/"], |_| true)?;
    step(
        app,
        at,
        "answer the list",
        &["answer", "1", "--body", "data/notes.json"],
        |_| true,
    )?;
    let name = "why a state path nothing wrote since launch";
    let holds = [
        "state draft",
        "not written since launch: [\"Clean\",\"\",\"\"] at turn 0",
        "declared at app.contract:31:3",
    ];
    reads(app, name, &["why", "draft"], &at[2], &holds)?;
    step(app, at, "press a row", &["press", "row-2"], |r| {
        r["url"] == "/notes/2"
    })?;
    step(app, at, "Back", &["back"], |r| {
        r["cancelled"] == serde_json::json!([2])
    })?;
    step(app, at, "press the row again", &["press", "row-2"], |_| {
        true
    })?;
    step(
        app,
        at,
        "answer the note",
        &["answer", "3", "--body", "data/note-2.json"],
        |_| true,
    )?;
    for text in ["Ideas, sorted", "Draft", "Ideas, sorted"] {
        step(
            app,
            at,
            "type a draft",
            &["type", "title", "--text", text],
            |_| true,
        )?;
    }
    let name = "type into the button: refused";
    let e = run(app, name, &["type", "save", "--text", "x"])?;
    refused(name, &e, "session.refused", 9)?;
    if e["result"]["checkpoint"] != at[9] {
        return Err((format!("{name}: moved the checkpoint"), e.to_string()));
    }
    step(app, at, "press save", &["press", "save"], |_| true)?;
    let name = "the save lands";
    step(
        app,
        at,
        name,
        &["answer", "4", "--body", "data/note-2-saved.json"],
        |_| true,
    )?;
    Ok(Walked { at: at.clone() })
}

/// A read that passes, leaves the checkpoint at `checkpoint` and prints `text` holding
/// every one of `holds`.
fn reads(app: &Path, name: &str, words: &[&str], at: &str, holds: &[&str]) -> Result<Value, Wrong> {
    let e = run(app, name, words)?;
    let fine = e["verdict"] == "pass"
        && e["result"]["checkpoint"] == at
        && holds.iter().all(|h| text(&e).contains(h));
    fine.then_some(e.clone())
        .ok_or((name.into(), e.to_string()))
}

/// The text form of a passing read: its result's `text`.
fn text(e: &Value) -> String {
    e["result"]["text"].as_str().unwrap_or_default().to_string()
}

/// The record of the whole walk, as `record <first>` and `record --since <first>` print it.
fn whole(app: &Path, w: &Walked) -> Result<String, Wrong> {
    let last = w.at.last().unwrap();
    let first = reads(
        app,
        "record the first turn",
        &["record", &w.at[1]],
        last,
        &[],
    )?;
    let rest = ["record", "--since", &w.at[1]];
    let rest = reads(app, "record since the first turn", &rest, last, &[])?;
    Ok(text(&first) + &text(&rest))
}

/// The checks on a walked session: the record's reads and `why`.
fn checks(app: &Path, w: &Walked) -> Result<String, Wrong> {
    let last = w.at.last().unwrap().clone();
    let refused_turn = ["record", "--since", &w.at[9]];
    let name = "the refused turn's record";
    let holds = [
        "turn 9 ",
        "input type save \"x\"",
        "commit refused: ",
        "nothing changed",
    ];
    reads(app, name, &refused_turn, &last, &holds)?;
    let walked = whole(app, w)?;
    let expected = std::fs::read_to_string(EXPECTED).unwrap_or_default();
    if std::env::var_os("EXACT_BLESS").is_some() {
        std::fs::write(EXPECTED, &walked).unwrap();
    } else if walked != expected {
        return Err(("the record, whole".into(), walked));
    }
    reads(
        app,
        "the last turn by default",
        &["record"],
        &last,
        &["turn 11 ", "completed 4"],
    )?;
    let name = "why the cancelled request";
    let holds = [
        "request 2",
        "cancelled by turn 3",
        "input back",
        "left the route",
    ];
    reads(app, name, &["why", "2"], &last, &holds)?;
    let name = "why the answered request";
    let holds = [
        "request 4",
        "issued by turn 10",
        "completed by turn 11",
        "input deliver 4",
    ];
    reads(app, name, &["why", "4"], &last, &holds)?;
    let name = "why the outstanding request";
    reads(
        app,
        name,
        &["why", "5"],
        &last,
        &["request 5", "issued by turn 11", "outstanding"],
    )?;
    let name = "why draft names the last write";
    let holds = [
        "state draft",
        "written by turn 8",
        "[\"Editing\",\"2\",\"Draft\"] -> [\"Editing\",\"2\",\"Ideas, sorted\"]",
        "at app.contract:59:5",
    ];
    let why = reads(app, name, &["why", "draft"], &last, &holds)?;
    let earlier = format!("turn 7 at {}", w.at[8]);
    let name = "the earlier write is reachable by its checkpoint";
    (text(&why).contains(&earlier))
        .then_some(())
        .ok_or((name.to_string(), text(&why)))?;
    let holds = [
        "turn 7 ",
        "write draft [\"Editing\",\"2\",\"Ideas, sorted\"] -> [\"Editing\",\"2\",\"Draft\"]",
    ];
    reads(app, name, &["record", &w.at[8]], &last, &holds)?;
    let name = "why a state path a delivery wrote";
    let holds = [
        "state saved",
        "written by turn 11",
        "input deliver 4",
        "null -> [2,\"Ideas, sorted\"] at absent",
    ];
    reads(app, name, &["why", "saved"], &last, &holds)?;
    let name = "why a row's title names the turn that mounted it";
    let mounted = format!(
        "mounted by turn 1 at {}: input deliver 1 response 200",
        w.at[2]
    );
    let holds = [
        "node title-2 (node ",
        "site 5 [0, 2])",
        "declared at app.contract:87:11",
        &mounted,
        "handler lands list at app.contract:35:3",
    ];
    reads(app, name, &["why", "title-2"], &last, &holds)?;
    let name = "why the save's error is absent names the condition that keeps it out";
    let holds = [
        "absent error",
        "declared at app.contract:107:9",
        "excluded by the condition at app.contract:106:7, false now",
        "    state saved",
        "      written by turn 11",
    ];
    reads(app, name, &["why", "error"], &last, &holds)?;
    let name = "record a checkpoint not on the journal";
    let e = run(app, name, &["record", "99.0000000000000000"])?;
    refused(name, &e, "session.unknown-checkpoint", 11)?;
    let name = "why a subject the record does not answer";
    let e = run(app, name, &["why", "nothing-declares-this"])?;
    refused(name, &e, "session.why-unanswered", 11)?;
    Ok(walked)
}

fn copied(scratch: &Scratch, name: &str) -> PathBuf {
    let app = scratch.0.join(name);
    support::copy_app(&app);
    app
}

fn close(app: &Path) {
    let _ = exact_session::close(&exact_session::default_dir(app).unwrap());
}

#[test]
fn record_cli() {
    let scratch = Scratch::new("record");
    let (one, two) = (copied(&scratch, "one"), copied(&scratch, "two"));
    let result = (|| {
        let (a, b) = (walk(&one)?, walk(&two)?);
        let (first, second) = (checks(&one, &a)?, whole(&two, &b)?);
        let name = "two sessions give the same bytes";
        (first == second)
            .then_some(())
            .ok_or((name.to_string(), second))?;
        let theirs = exact_session::id(&two).unwrap();
        let name = "why another session's ticket";
        let e = run(&one, name, &["why", &format!("{theirs}/2")])?;
        refused(name, &e, "session.why-unanswered", 11)?;
        let message = e["findings"][0]["message"].as_str().unwrap_or_default();
        let named = message.contains(&format!("session {theirs}"));
        named.then_some(()).ok_or((name.to_string(), e.to_string()))
    })();
    close(&one);
    close(&two);
    assert_eq!(result, Ok(()));
}

/// The walk and its checks with the session in this process and `seed`'s carrier where
/// `exact` looks: the step that refused it.
fn seeded(name: &str, seed: Seed) -> Option<String> {
    let scratch = Scratch::new(name);
    let app = copied(&scratch, "app");
    let (real, served) = (app.join(".exact/real"), app.clone());
    let started = exact_session::start(&real, move || exact_session::core_engine(&served));
    assert!(matches!(started, Ok(exact_session::Started::New(_))));
    support::proxy(&exact_session::default_dir(&app).unwrap(), &real, seed);
    let result = walk(&app).and_then(|w| checks(&app, &w));
    let _ = exact_session::close(&real);
    result.err().map(|(step, _)| step)
}

#[test]
fn seeded_a_record_that_omits_a_write() {
    let step = seeded("omits", Seed::OmitsWrite);
    assert_eq!(step.as_deref(), Some("the record, whole"));
}

#[test]
fn seeded_a_record_that_reports_a_refused_turn_as_accepted() {
    let step = seeded("accepts", Seed::AcceptsRefused);
    assert_eq!(step.as_deref(), Some("the refused turn's record"));
}

#[test]
fn seeded_a_nodes_mount_attributed_to_the_wrong_turn() {
    let step = seeded("mount", Seed::MountsAtLaunch);
    assert_eq!(
        step.as_deref(),
        Some("why a row's title names the turn that mounted it")
    );
}

#[test]
fn seeded_an_absent_node_explained_by_a_condition_that_is_true() {
    let step = seeded("true", Seed::ExcludedByATrueCondition);
    let name = "why the save's error is absent names the condition that keeps it out";
    assert_eq!(step.as_deref(), Some(name));
}

#[test]
fn seeded_a_why_answered_from_current_state() {
    let step = seeded("current", Seed::WhyFromCurrentState);
    assert_eq!(step.as_deref(), Some("why draft names the last write"));
}

#[test]
fn record_and_why_name_the_failure_settlement_of_an_invalid_reply() {
    use exact_engine_api::{Engine, Reply, Verdict};
    use exact_session::client::Client;
    use serde_json::json;

    let scratch = Scratch::new("invalid-record");
    let app = copied(&scratch, "notes");
    prepare_send(&app);
    let mut client = Client::connect(&exact_session::default_dir(&app).unwrap()).unwrap();
    let [send] = client
        .outstanding()
        .try_into()
        .expect("one outstanding save");
    let cause = "an app call's answer was delivered to HTTP work";
    assert_eq!(
        client.deliver(&send.capability, Reply::Called(Ok(vec![]))),
        Verdict::ReplyRefused
    );
    let [refresh] = client
        .outstanding()
        .try_into()
        .expect("one released refresh");
    let rendered = format!("reply refused as invalid: {cause}. Request settled as failed");
    let record = run(&app, "record the invalid reply", &["record"]).unwrap();
    let why = run(
        &app,
        "why the save ended",
        &["why", &send.capability.ticket.to_string()],
    )
    .unwrap();
    let recorded = &record["result"]["turns"][0];
    assert_eq!(recorded["completed"], json!(send.capability.ticket));
    assert_eq!(
        recorded["issued"][0]["ticket"],
        json!(refresh.capability.ticket)
    );
    assert_eq!(recorded["commit"], json!({"reply_refused":{"cause":cause}}));
    for envelope in [record, why] {
        let rendered_record = text(&envelope);
        assert!(rendered_record.contains(&rendered), "{rendered_record}");
    }
}

fn prepare_send(app: &Path) {
    for words in [
        &["open", "/"][..],
        &["answer", "1", "--body", "data/notes.json"],
        &["press", "row-2"],
        &["answer", "2", "--body", "data/note-2.json"],
        &["type", "title", "--text", "An edited note"],
        &["press", "save"],
    ] {
        let result = run(app, "prepare the pending save", words).unwrap();
        assert_eq!(result["verdict"], "pass", "{result}");
    }
}

#[test]
fn an_emitted_reply_refused_answer_satisfies_its_output_schema() {
    let scratch = Scratch::new("invalid-answer");
    let app = copied(&scratch, "notes");
    let real = app.join(".exact/engine");
    let served = app.clone();
    let started = exact_session::start(&real, move || exact_session::core_engine(&served));
    assert!(matches!(started, Ok(exact_session::Started::New(_))));
    let front = exact_session::default_dir(&app).unwrap();
    support::proxy(&front, &real, Seed::AnswersWithWrongReplyKind);
    prepare_send(&app);
    // The CLI sends a normal HTTP answer. The carrier substitutes the typed reply
    // before delivery to the real engine. The harness validates the emitted envelope.
    let answer = run(
        &app,
        "answer the save",
        &["answer", "3", "--body", "data/note-2-saved.json"],
    )
    .unwrap();
    assert_eq!(answer["result"]["commit"]["verdict"], "ReplyRefused");
    assert_eq!(
        answer["result"]["commit"]["cause"],
        "an app call's answer was delivered to HTTP work"
    );
}
