//! End-to-end Slice 1 verification: `apps/notes/terminal.contract` booted on
//! `exact-terminal` (`CoreEngine` + `exact-scene` + `TerminalCompanion` + `vt100`)
//! using the existing `apps/notes/data/` HTTP fixtures (LLP 1211 D7).

use exact_plan::Plan;
use exact_terminal::{FixtureHttp, Host, Key, Mode, Vt};
use std::path::PathBuf;

fn notes_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes")
}

fn notes_fixtures() -> FixtureHttp {
    let data = notes_dir().join("data");
    let mut http = FixtureHttp::default();
    http.on(
        "GET",
        "https://notes.example/notes",
        200,
        std::fs::read_to_string(data.join("notes.json")).unwrap(),
    );
    http.on(
        "GET",
        "https://notes.example/notes/1",
        200,
        std::fs::read_to_string(data.join("note-1.json")).unwrap(),
    );
    http.on(
        "GET",
        "https://notes.example/notes/2",
        200,
        std::fs::read_to_string(data.join("note-2.json")).unwrap(),
    );
    http
}

#[test]
fn notes_terminal_compiles_decodes_and_navigates_in_vt100() {
    let entry = notes_dir().join("terminal.contract");
    let compiled = contract::compile_path_terminal(&entry)
        .unwrap_or_else(|errs| panic!("compile terminal.contract failed: {errs:?}"));
    let encoded = compiled.encode();

    // GUI decoder must refuse terminal plan fail-closed (LLP 1211 D1).
    assert!(
        Plan::decode(&encoded).is_err(),
        "GUI Plan::decode must reject terminal surface plans"
    );
    let plan =
        Plan::decode_terminal(&encoded).expect("Plan::decode_terminal accepts terminal plan");

    let mut host = Host::boot(plan, "/", (), notes_fixtures(), Mode::Fullscreen, 80, 24)
        .expect("boot apps/notes/terminal.contract on CoreEngine");
    let mut vt = Vt::new(&host);
    let first_bytes = vt.render(&mut host);
    assert!(!first_bytes.is_empty(), "initial render writes ANSI frame");

    let screen = vt.text(false);
    assert!(screen.contains("Notes"), "header rendered:\n{screen}");
    assert!(screen.contains("Groceries"), "note 1 rendered:\n{screen}");
    assert!(screen.contains("Ideas"), "note 2 rendered:\n{screen}");

    // Navigate to Note #2 via its row button (Tab to row-2, Enter to push `/notes/2`).
    let row2 = host.find_by_test_id("row-2").expect("row-2 mounted");
    host.press_node(row2).expect("open note 2");
    vt.render(&mut host);
    let detail_screen = vt.text(false);
    assert!(
        detail_screen.contains("Note #2"),
        "detail route pushed:\n{detail_screen}"
    );
    assert!(
        detail_screen.contains("Ideas"),
        "detail loaded Ideas:\n{detail_screen}"
    );

    // Edit the title field, swap the list fixture to the saved state, press Save, then Back.
    let title_field = host.find_by_test_id("title").expect("title input mounted");
    host.set_field_text(title_field, "Ideas, sorted".into())
        .expect("edit title");
    let save = host.find_by_test_id("save").unwrap();
    let url = "https://notes.example/notes/2";
    host.http_mut().on("PATCH", url, 503, "{}");
    host.press_node(save).expect("failed save");
    vt.render(&mut host);
    let recovery = vt.text(false);
    assert!(
        recovery.contains("Retry save") && recovery.contains("Ideas, sorted"),
        "{recovery}"
    );
    host.http_mut().on(
        "PATCH",
        url,
        200,
        std::fs::read_to_string(notes_dir().join("data/note-2-saved.json")).unwrap(),
    );
    host.http_mut().on(
        "GET",
        "https://notes.example/notes",
        200,
        std::fs::read_to_string(notes_dir().join("data/notes-saved.json")).unwrap(),
    );
    let save_btn = host.find_by_test_id("save").expect("save button mounted");
    host.press_node(save_btn).expect("save note");
    vt.render(&mut host);

    assert!(!vt.text(false).contains("Retry save"));

    // Press Escape -> Event::Back -> returns to NotesList with refreshed title.
    host.handle_key(Key::Named("Escape"))
        .expect("back via Escape");
    vt.render(&mut host);
    let back_screen = vt.text(false);
    assert!(
        back_screen.contains("Ideas, sorted"),
        "list refreshed after save + back:\n{back_screen}"
    );

    // Deep-link directly to an unknown route -> NotFound renders cleanly.
    host.open_url_route("/missing").expect("open /missing");
    vt.render(&mut host);
    let nf = vt.text(false);
    assert!(nf.contains("Page not found"), "NotFound rendered:\n{nf}");
}
