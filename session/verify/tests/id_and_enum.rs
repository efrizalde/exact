//! S2 seeded-fault and acceptance suite for opaque `Id<T>` carriers,
//! payload-bearing `enum`, Notes migration wire parity, and gated `Id<T>`
//! orbit symmetry (LLP 1196 D2).

use exact_core_engine::{Compiled, CoreEngine};
use exact_engine_api::{Answered, Engine, Event, Question, Reply, Verdict};
use exact_session_verify::api::{Evidence, Fact, Merge, Outcome};
use exact_session_verify::symmetry::{analyze_file, canonicalize_orbit, OrbitState, OrbitValue};
use std::path::Path;

fn compile_err(src: &str) -> contract::CompileError {
    contract::compile(src).expect_err("expected compile refusal")
}

#[test]
fn id_illegal_operations_refuse_with_structured_diagnostics() {
    // 1. Passing Id<User> where Id<Note> is expected.
    let e = compile_err(
        r#"
type User = {
  id: Id<User>,
}
type Note = {
  id: Id<Note>,
}
fn sameNote(a: Id<Note>, b: Id<Note>) -> bool = a == b
component App:
  resource u = getUser() as shape User else empty()
  resource n = getNote() as shape Note else empty()
  derive bad = sameNote(u.id, n.id)
  view:
    text `${bad}`
"#,
    );
    assert!(e.message.contains("User") && e.message.contains("Note"), "{e}");

    // 2. Passing string-carried Id<Note, string> where number-carried Id<Note, number> is expected.
    let e = compile_err(
        r#"
type Note = {
  id: Id<Note, number>,
}
fn takesNum(id: Id<Note, number>) -> bool = id == id
component App:
  state s = parseId<Note, string>("1")
  derive bad = takesNum(s)
  view:
    text `${bad}`
"#,
    );
    assert!(e.message.contains("number") && e.message.contains("string"), "{e}");

    // 3. Ordering `<` on Id<Note>.
    let e = compile_err(
        r#"
component App
  state a = parseId<Note, number>(1)
  state b = parseId<Note, number>(2)
  derive bad = a < b
  view
    text `${bad}`
"#,
    );
    assert_eq!(e.id, "type-id-op", "{e}");

    // 4. Arithmetic `id + 1` on Id<Note, number>.
    let e = compile_err(
        r#"
component App
  state a = parseId<Note, number>(1)
  derive bad = a + 1
  view
    text `${bad}`
"#,
    );
    assert_eq!(e.id, "type-id-op", "{e}");

    // 5. `.length` on Id<Note, string>.
    let e = compile_err(
        r#"
component App
  state a = parseId<Note, string>("abc")
  derive bad = a.length
  view
    text `${bad}`
"#,
    );
    assert!(e.message.contains("formatId"), "{e}");

    // 6. Direct template interpolation `${id}` without `formatId`.
    let e = compile_err(
        r#"
component App
  state a = parseId<Note, string>("abc")
  view
    text `${a}`
"#,
    );
    assert_eq!(e.id, "type-template-part", "{e}");
    assert!(e.message.contains("formatId"), "{e}");

    // 7. `sortBy` on raw Id<Note>.
    let e = compile_err(
        r#"
type Note = {
  id: Id<Note, number>,
  title: string,
}
component App:
  resource notes = allNotes() as shape Note[] else empty()
  derive bad = sortBy(notes, n => n.id)
  view:
    text `${bad.length}`
"#,
    );
    assert_eq!(e.id, "type-id-op", "{e}");

    // 8. Comparing Id<Note> directly with raw string.
    let e = compile_err(
        r#"
component App
  state a = parseId<Note, string>("1")
  derive bad = a == "1"
  view
    text `${bad}`
"#,
    );
    assert_eq!(e.id, "type-id-raw", "{e}");
}

#[test]
fn payload_enum_missing_match_arm_names_missing_variant() {
    let e = compile_err(
        r#"
enum Draft = Clean | Editing(noteId: Id<Note, string>, text: string)
component App:
  state draft = Draft.Clean
  derive label = match draft { case Clean => "ok" }
  view:
    text label
"#,
    );
    assert_eq!(e.id, "type-match-nonexhaustive", "{e}");
    assert!(e.message.contains("Editing"), "{e}");
}

#[test]
fn notes_dual_carrier_and_noncanonical_string_wire_parity() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/app.contract");
    let compiled = Compiled::new(&root).expect("notes compiles");
    let find_node = |engine: &mut CoreEngine, id: &str| match engine
        .sync(Question::Find { test_id: id.into() })
    {
        Ok(Answered::Node(Some(n))) => n,
        other => panic!("missing {id}: {other:?}"),
    };

    // (i) Dual-carrier parity at /notes/1: reply {"id":1,"title":"Groceries"}, PATCH {"id":"1","title":"Groceries"}.
    let mut engine = CoreEngine::compiled(&compiled, 1).expect("boot");
    engine.open("/notes/1").expect("open /notes/1");
    let work = engine.take_work();
    let detail = work
        .iter()
        .find(|w| w.url == "https://notes.example/notes/1")
        .expect("detail request for /notes/1");
    let reply = Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"{"id":1,"title":"Groceries"}"#.to_vec(),
    };
    assert_eq!(engine.deliver(&detail.capability, reply), Verdict::Accepted);
    engine.run();
    // Press save without editing: detail.id (number 1) == openId (string "1") -> loaded == true -> PATCH sent!
    let save_node = find_node(&mut engine, "save");
    engine.post(Event::Press { node: save_node });
    engine.run();
    let patch_work = engine.take_work();
    let patch = patch_work
        .iter()
        .find(|w| w.method == "PATCH")
        .expect("PATCH released for matching /notes/1");
    assert_eq!(patch.url, "https://notes.example/notes/1");
    assert_eq!(patch.body.as_slice(), r#"{"id":"1","title":"Groceries"}"#.as_bytes());

    // (ii) Noncanonical string `/notes/01`: request URL is `.../notes/01`,
    // `Id<Note, number>(1) != Id<Note, string>("01")` so unedited Save sends NO PATCH,
    // and after typing an edit, PATCH goes to `.../notes/01` with `{"id":"01","title":"Edited"}`.
    let mut engine01 = CoreEngine::compiled(&compiled, 2).expect("boot 01");
    engine01.open("/notes/01").expect("open /notes/01");
    let work01 = engine01.take_work();
    let detail01 = work01
        .iter()
        .find(|w| w.url == "https://notes.example/notes/01")
        .expect("detail request keeps noncanonical /notes/01");
    let reply01 = Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"{"id":1,"title":"Groceries"}"#.to_vec(),
    };
    assert_eq!(engine01.deliver(&detail01.capability, reply01), Verdict::Accepted);
    engine01.run();
    let save01 = find_node(&mut engine01, "save");
    let title01 = find_node(&mut engine01, "title");
    // Unedited save: detail.id (1) != openId ("01") => loaded is false => NO request!
    engine01.post(Event::Press { node: save01 });
    engine01.run();
    assert!(
        engine01.take_work().iter().all(|w| w.method != "PATCH"),
        "Id<Note, number>(1) must NOT compare equal to Id<Note, string>(\"01\")"
    );
    // Typing an edit sets Draft.Editing(openId="01", "Edited"), then Save sends exact "01"!
    assert_eq!(
        engine01.post(Event::Text { node: title01, text: "Edited".into() }),
        Verdict::Queued
    );
    assert_eq!(engine01.run(), Verdict::Accepted);
    assert_eq!(engine01.post(Event::Press { node: save01 }), Verdict::Queued);
    assert_eq!(engine01.run(), Verdict::Accepted);
    let patch01 = engine01
        .take_work()
        .into_iter()
        .find(|w| w.method == "PATCH")
        .expect("PATCH released after edit at /notes/01");
    assert_eq!(patch01.url, "https://notes.example/notes/01");
    assert_eq!(patch01.body.as_slice(), r#"{"id":"01","title":"Edited"}"#.as_bytes());

    // (iii) Non-finite numeric ID fails `conforms` admission at the runner seam.
    let mut engine_bad = CoreEngine::compiled(&compiled, 3).expect("boot bad");
    engine_bad.open("/notes/1").expect("open");
    let detail_bad = engine_bad
        .take_work()
        .into_iter()
        .find(|w| w.url == "https://notes.example/notes/1")
        .expect("detail request");
    let nan_reply = Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"{"id":1e400,"title":"Bad"}"#.to_vec(),
    };
    // `1e400` is non-finite / rejected at reply admission, so detail fails and unedited save emits no PATCH.
    let _ = engine_bad.deliver(&detail_bad.capability, nan_reply);
    engine_bad.run();
    let save_bad = find_node(&mut engine_bad, "save");
    engine_bad.post(Event::Press { node: save_bad });
    engine_bad.run();
    assert!(
        engine_bad.take_work().iter().all(|w| w.method != "PATCH"),
        "non-finite numeric Id<Note, number> must fail admission"
    );
}

#[test]
fn corpus_symmetry_qualification_and_guard_seeds() {
    // 1. Measure corpus qualification count over in-tree apps.
    let apps_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps");
    let mut total_apps = 0usize;
    let mut apps_with_ids = 0usize;
    let mut eligible_apps = 0usize;
    for entry in std::fs::read_dir(&apps_dir).unwrap().flatten() {
        let contract_path = entry.path().join("app.contract");
        if !contract_path.exists() {
            continue;
        }
        total_apps += 1;
        let src = std::fs::read_to_string(&contract_path).unwrap();
        if let Ok(file) = contract_syntax::parse(&src) {
            let report = analyze_file(&file, true, false);
            if !report.entities.is_empty() {
                apps_with_ids += 1;
            }
            if report.eligible() {
                eligible_apps += 1;
            }
            if entry.file_name() == "notes" {
                assert!(
                    !report.eligible(),
                    "apps/notes must NOT qualify for ID symmetry (uses parseId, formatId, e.url)"
                );
                assert!(
                    report.disabled_reasons.iter().any(|r| r.contains("guard (i)")),
                    "{:?}",
                    report.disabled_reasons
                );
                assert!(
                    report.disabled_reasons.iter().any(|r| r.contains("guard (ii)")),
                    "{:?}",
                    report.disabled_reasons
                );
            }
        }
    }
    assert!(total_apps >= 2);
    assert!(apps_with_ids >= 1);
    eprintln!(
        "D2a corpus symmetry census: {eligible_apps}/{apps_with_ids} ID-bearing apps eligible ({total_apps} apps scanned)"
    );

    // 2. Seed (i): literal ID via `parseId` or `/notes/1` disables symmetry.
    let with_parse_id = contract_syntax::parse(
        r#"
type Item = {
  id: Id<Item>,
}
component App:
  state picked = parseId<Item>("literal-1")
  view:
    text "ok"
"#,
    )
    .unwrap();
    let r1 = analyze_file(&with_parse_id, true, false);
    assert!(!r1.eligible());
    assert!(r1.disabled_reasons.iter().any(|r| r.contains("parseId")));

    let with_literal_route = contract_syntax::parse(
        r#"
routes nav:
  home "/"
  item "/items/:id"
  notfound
type Item = {
  id: Id<Item>,
}
component App:
  action jump:
    nav = push(nav, "/items/1")
  view:
    button press=jump:
      text "Jump"
"#,
    )
    .unwrap();
    let r_route = analyze_file(&with_literal_route, true, false);
    assert!(!r_route.eligible());
    assert!(r_route.disabled_reasons.iter().any(|r| r.contains("literal route ID")));

    // 3. Seed (ii): URL-length representation-escape seed disables symmetry AND
    // under ExactState keeps differing-length URLs distinct.
    let url_escape_src = r#"
routes nav:
  home "/"
  item "/items/:id"
  notfound
type Item = {
  id: Id<Item>,
}
component App:
  derive longUrl = top(nav).url.length > 10
  view:
    column:
      text (longUrl ? "long" : "short") testId="tag"
"#;
    let url_escape_file = contract_syntax::parse(url_escape_src).unwrap();
    let r_escape = analyze_file(&url_escape_file, true, false);
    assert!(!r_escape.eligible());
    assert!(r_escape
        .disabled_reasons
        .iter()
        .any(|r| r.contains("guard (ii)") && r.contains(".url")));

    let tmp = std::env::temp_dir().join("exact3-1196-url-escape-test");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("app.contract"), url_escape_src).unwrap();
    let compiled = Compiled::new(&tmp.join("app.contract")).unwrap();
    let mut e_short = CoreEngine::compiled(&compiled, 10).unwrap();
    let mut e_long = CoreEngine::compiled(&compiled, 11).unwrap();
    e_short.open("/items/1").unwrap();
    e_long.open("/items/123456789").unwrap();
    let c_short = e_short.canonical(Default::default());
    let c_long = e_long.canonical(Default::default());
    assert_ne!(
        c_short.bytes, c_long.bytes,
        "differing-length ID URLs must remain distinct when `.url.length` is observed"
    );
    let _ = std::fs::remove_dir_all(&tmp);

    // 4. Seed (iii): Eligible ID-bearing app passes all 4 guards; swapped IDs yield
    // identical orbit representatives while `a == b` vs `a != b` never merge.
    let eligible_src = r#"
type Item = {
  id: Id<Item>,
  label: string,
}
enum Choice = Empty | Picked(first: Id<Item>, second: Id<Item>)
source allItems() -> Item[]:
  url "https://items.example/items"
component App:
  resource items = allItems() as shape Item[] else empty()
  state sel = Choice.Empty
  derive same = match sel { case Empty => false, case Picked(a, b) => a == b }
  action pick(id: Id<Item>):
    sel = match sel { case Empty => Choice.Picked(id, id), case Picked(a, _) => Choice.Picked(a, id) }
  view:
    column:
      for it in items key=it.id:
        button press=pick(it.id) testId=it.label:
          text it.label
      text (same ? "same" : "different") testId="status"
"#;
    let eligible_file = contract_syntax::parse(eligible_src).unwrap();
    let r_ok = analyze_file(&eligible_file, true, false);
    assert!(
        r_ok.eligible(),
        "clean opaque-ID app should qualify for symmetry: {:?}",
        r_ok.disabled_reasons
    );

    let id = |s: &str| OrbitValue::Id { entity: "Item".into(), spelling: s.into() };
    let state_ab = OrbitState {
        slots: vec![OrbitValue::Record(vec![
            OrbitValue::Plain(exact_plan::Value::str("Picked")),
            id("alpha"),
            id("beta"),
        ])],
        url_params: vec![("id".into(), id("alpha"))],
        requests: vec![("getItem".into(), vec![id("beta")])],
        world_events: vec![("delivered".into(), vec![id("alpha")])],
    };
    let state_renamed = OrbitState {
        slots: vec![OrbitValue::Record(vec![
            OrbitValue::Plain(exact_plan::Value::str("Picked")),
            id("omega"),
            id("gamma"),
        ])],
        url_params: vec![("id".into(), id("omega"))],
        requests: vec![("getItem".into(), vec![id("gamma")])],
        world_events: vec![("delivered".into(), vec![id("omega")])],
    };
    let state_equal = OrbitState {
        slots: vec![OrbitValue::Record(vec![
            OrbitValue::Plain(exact_plan::Value::str("Picked")),
            id("alpha"),
            id("alpha"),
        ])],
        url_params: vec![("id".into(), id("alpha"))],
        requests: vec![("getItem".into(), vec![id("alpha")])],
        world_events: vec![("delivered".into(), vec![id("alpha")])],
    };

    let rep_ab = canonicalize_orbit(&state_ab);
    let rep_renamed = canonicalize_orbit(&state_renamed);
    let rep_equal = canonicalize_orbit(&state_equal);

    assert_eq!(rep_ab.digest, rep_renamed.digest);
    assert_eq!(rep_ab.bytes, rep_renamed.bytes);
    assert_ne!(
        rep_ab.bytes, rep_equal.bytes,
        "distinct equality topologies (a != b vs a == b) must NEVER merge"
    );
    let scope = rep_ab.receipt_scope();
    assert!(
        scope.contains("bounded; symmetric in Id<Item> up to k=2, <= 5 stored ids")
            && scope.contains("assumes runner equivariance"),
        "{scope}"
    );

    // Also confirm `eligible_src` compiles and exports cleanly to Lean!
    let lean = contract::lean::lean(eligible_src, "eligibleIdEnum").expect("Lean export");
    assert!(lean.contains("def eligibleIdEnum : Contract.Program"), "{lean}");
    assert!(lean.contains("Choice"), "{lean}");

    // End-to-end runner parity under renamed IDs: running the same suffix with
    // swapped IDs produces identical observable outcome ("same" then "different").
    let tmp_elig = std::env::temp_dir().join("exact3-1196-eligible-id-test");
    let _ = std::fs::remove_dir_all(&tmp_elig);
    std::fs::create_dir_all(&tmp_elig).unwrap();
    std::fs::write(tmp_elig.join("app.contract"), eligible_src).unwrap();
    let compiled_elig = Compiled::new(&tmp_elig.join("app.contract")).unwrap();
    let run_with_ids = |id1: &str, id2: &str, sid: u64| {
        let mut engine = CoreEngine::compiled(&compiled_elig, sid).expect("boot");
        engine.open("/").expect("open /");
        let req = engine
            .take_work()
            .into_iter()
            .find(|w| w.url == "https://items.example/items")
            .expect("items request");
        let body = format!(r#"[{{"id":"{id1}","label":"one"}},{{"id":"{id2}","label":"two"}}]"#);
        assert_eq!(
            engine.deliver(
                &req.capability,
                Reply::Response { status: 200, headers: vec![], body: body.into_bytes() }
            ),
            Verdict::Accepted
        );
        engine.run();
        let find_node = |eng: &mut CoreEngine, tid: &str| -> exact_engine_api::Node {
            match eng.sync(Question::Find { test_id: tid.into() }) {
                Ok(Answered::Node(Some(id))) => id,
                other => panic!("missing {tid}: {other:?}"),
            }
        };
        let status_text = |eng: &mut CoreEngine| -> String {
            let status_id = find_node(eng, "status");
            match eng.sync(Question::Text { node: status_id }) {
                Ok(Answered::Texts(mut ts)) if !ts.is_empty() => ts.remove(0),
                other => panic!("missing status text: {other:?}"),
            }
        };
        let b1 = find_node(&mut engine, "one");
        engine.post(Event::Press { node: b1 });
        engine.run();
        let after_first = status_text(&mut engine);
        let b2 = find_node(&mut engine, "two");
        engine.post(Event::Press { node: b2 });
        engine.run();
        let after_second = status_text(&mut engine);
        (after_first, after_second)
    };
    let out1 = run_with_ids("alpha", "beta", 20);
    let out2 = run_with_ids("omega", "gamma", 21);
    assert_eq!(out1, out2);
    assert_eq!(out1, ("same".to_string(), "different".to_string()));
    let _ = std::fs::remove_dir_all(&tmp_elig);

    // Guard (iv): store/collection read disables symmetry.
    let r_coll = analyze_file(&eligible_file, true, true);
    assert!(!r_coll.eligible());
    assert!(r_coll.disabled_reasons.iter().any(|r| r.contains("guard (iv)")));
}

#[test]
fn notes_still_earns_exhaustive_under_exact_state_after_id_and_enum_migration() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes");
    let opts = exact_session_verify::Options { merge: Merge::ExactState, ..Default::default() };
    let receipt = exact_session_verify::verify(&app, &opts, exact_session::built_carrier(), None)
        .expect("notes verifies");
    match receipt.claim(Fact::NoRuntimeError).outcome() {
        Outcome::Held { evidence: Evidence::Exhaustive(w) } => {
            assert_eq!(w.cut, 0, "{w:?}");
            assert!(w.exact_degraded.is_empty(), "{w:?}");
        }
        other => panic!("expected Exhaustive on migrated notes, got {other:?}"),
    }
}

#[test]
fn notes_dropped_save_guards_are_caught() {
    let notes_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes");
    let orig =
        std::fs::read_to_string(notes_dir.join("app.contract")).expect("read notes app.contract");
    let forma = std::fs::read_to_string(notes_dir.join("app.forma")).expect("read app.forma");
    let full = "let loaded = !pending(detail) && !failed(detail) && detail.id == openId";
    assert!(orig.contains(full), "expected save guard line in apps/notes");

    let run_case = |label: &str, replacement: &str, reply: Option<(u16, u64)>| -> bool {
        let mutated = orig.replace(full, replacement);
        let tmp =
            std::env::temp_dir().join(format!("exact3-1196-guard-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("app.contract"), mutated).unwrap();
        std::fs::write(tmp.join("app.forma"), &forma).unwrap();
        let compiled = Compiled::new(&tmp.join("app.contract")).expect("mutated notes compiles");
        let mut engine = CoreEngine::compiled(&compiled, 30).expect("boot");
        engine.open("/notes/1").expect("open /notes/1");
        let detail = engine
            .take_work()
            .into_iter()
            .find(|w| w.url == "https://notes.example/notes/1")
            .expect("detail request");
        if let Some((status, id)) = reply {
            let body = format!(r#"{{"id":{id},"title":"Other"}}"#).into_bytes();
            assert_eq!(
                    engine.deliver(
                        &detail.capability,
                        Reply::Response { status, headers: vec![], body },
                    ),
                    Verdict::Accepted
                );
            engine.run();
        }
        let save = match engine.sync(Question::Find { test_id: "save".into() }) {
            Ok(Answered::Node(Some(n))) => n,
            other => panic!("missing save: {other:?}"),
        };
        assert_eq!(engine.post(Event::Press { node: save }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let sent_patch = engine.take_work().iter().any(|w| w.method == "PATCH");
        let _ = std::fs::remove_dir_all(&tmp);
        sent_patch
    };

    // Baseline: none of the unsafe states emits PATCH.
    assert!(!run_case("base-pending", full, None));
    assert!(!run_case("base-failed", full, Some((500, 1))));
    assert!(!run_case("base-wrong-id", full, Some((200, 99))));

    // W1 mutants: dropping each guard lets an unsafe PATCH slip through.
    assert!(
        run_case("drop-pending", "let loaded = !failed(detail)", None),
        "dropping pending guard must be observable"
    );
    assert!(
        run_case("drop-failed", "let loaded = !pending(detail)", Some((500, 1))),
        "dropping failed guard must be observable"
    );
    assert!(
        run_case("drop-id-eq", "let loaded = !pending(detail) && !failed(detail)", Some((200, 99))),
        "dropping detail.id == openId guard must let wrong-id PATCH slip through"
    );
}
