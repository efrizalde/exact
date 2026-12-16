//! End-to-end Web publication checks for `LLP 1209` D4 (`1209/compiled-web-codec`,
//! `1209/zero-unrouted-cost`).

use std::path::PathBuf;

fn build_contract_source(name: &str, src: &str) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    std::fs::copy(
        root.join("apps/hello/app.json"),
        dir.path().join("app.json"),
    )
    .expect("copy app.json");
    std::fs::write(dir.path().join("app.contract"), src).expect("write contract");
    let out = dir.path().join("dist");
    let env = exact_static_web::build(&exact_static_web::Build {
        app: dir.path().to_path_buf(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        env.exit_code, 0,
        "build failed for {name}: {:?}",
        env.findings
    );
    let mut html = std::fs::read_to_string(out.join("index.html")).expect("read index.html");
    // A split publication carries its activation in its route modules.
    if let Ok(modules) = std::fs::read_dir(out.join("regions")) {
        let mut paths: Vec<_> = modules.map(|entry| entry.unwrap().path()).collect();
        paths.sort();
        for path in paths {
            html.push_str(&std::fs::read_to_string(path).expect("read route module"));
        }
    }
    (dir, html)
}

#[test]
fn unrouted_hello_and_interactive_apps_emit_zero_router_or_codec_bytes() {
    // 1. apps/hello emits zero script bytes and zero router symbols.
    let hello = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../apps/hello");
    let out_dir = tempfile::tempdir().expect("tempdir");
    let hello_out = out_dir.path().join("site");
    let env = exact_static_web::build(&exact_static_web::Build {
        app: hello,
        out: hello_out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        env.exit_code, 0,
        "apps/hello web build failed: {:?}",
        env.findings
    );
    let hello_html =
        std::fs::read_to_string(hello_out.join("index.html")).expect("hello index.html");
    assert!(
        !hello_html.contains("<script"),
        "hello must emit 0 script bytes"
    );
    for sym in [
        "routeURL",
        "routeMove",
        "routeRows",
        "routeRedirects",
        "routeGuards",
    ] {
        assert!(!hello_html.contains(sym), "hello must not contain {sym}");
    }

    // 2. An interactive stateful unrouted app emits its interactive script but ZERO router/codec bytes.
    let counter = r#"
component App
  state count = 0
  action inc
    count = count + 1
  view
    column
      text `Count: ${count}` testId="count"
      button "Add" press=inc testId="add"
"#;
    let (_tmp, html) = build_contract_source("counter", counter);
    assert!(
        html.contains("<script"),
        "interactive counter emits runtime script"
    );
    for sym in [
        "routeURL",
        "routeMove",
        "routeRows",
        "routeRedirects",
        "routeGuards",
        "routePathname",
        "identityQueries",
    ] {
        assert!(
            !html.contains(sym),
            "unrouted interactive app must link 0 bytes of {sym}"
        );
    }
}

#[test]
fn declarative_routed_app_publishes_compiled_codec_with_zero_precommit_dependency() {
    let app = r#"
routes nav
  notes "/" NotesList
    note "/notes/:id: uint" ?edit: bool = false NoteDetail
      when signedIn else redirect login
  login "/login" Login
  redirect "/n/:id: uint" -> note status=301
  notfound NotFound

component App
  state signedIn = true
  action openNote(n: number)
    nav = push(nav, path("note", n))
  action signOut
    signedIn = false
    nav = reset(nav, "/login")
  view
    main
      button "Open 42" press=openNote(42) testId="open-42"
      button "Sign out" press=signOut testId="sign-out"
      outlet

component NotesList
  view
    text "Notes"

component NoteDetail
  props
    id: number
    edit: bool
  view
    text `${id}`

component Login
  view
    text "Login"

component NotFound
  view
    text "404"
"#;
    let (_tmp, html) = build_contract_source("routed1209", app);
    assert!(
        html.contains("routeURL"),
        "routed build emits compiled routeURL codec"
    );
    assert!(
        html.contains("routeRedirects"),
        "routed build emits static redirects table"
    );
    assert!(
        html.contains("routeGuards"),
        "routed build emits synchronous guards table"
    );
    assert!(
        html.contains("routeCheckType"),
        "routed build emits typed parameter checks"
    );
    assert!(
        !html.contains("precommitHandler") && !html.contains("NavigationPrecommitController"),
        "routed build must have zero precommitHandler dependency"
    );
}

#[test]
fn visit_owned_route_resources_and_typed_path_queries_publish_on_web() {
    let app = r#"
routes nav:
  notes "/" NotesList:
    note "/notes/:id: uint" ?edit: bool = false NoteDetail

type Note = {
  id: number,
  title: string,
}

source oneNote(id: number) -> Note:
  url "https://notes.example/notes/{id}"

component App:
  view:
    main navigationKey=`${top(nav).id}`:
      outlet

component NotesList:
  props:
    visitId: string
  action openOne:
    nav = push(nav, path("note", 1, edit=true))
  view:
    column navigationKey=visitId:
      button "Open" press=openOne testId="open-1"

component NoteDetail:
  props:
    id: number
    edit: bool
    visitId: string
  state draft = ""
  action setDraft(v: string):
    draft = v
  action goBack:
    nav = back(nav)
  view:
    column navigationKey=visitId:
      NoteSection(note=id)
      text draft testId="draft"
      text (edit ? "editing" : "viewing") testId="mode"
      button "Type" press=setDraft("hi") testId="type"
      button "Back" press=goBack testId="back"

component NoteSection:
  props:
    note: number
  resource detail = oneNote(note) as shape Note else empty()
  view:
    text detail.title testId="title"
"#;
    let (_tmp, html) = build_contract_source("visit_owned_res", app);
    assert!(
        html.contains("routeURL") && html.contains("resourceKey"),
        "visit-owned route resource publishes compiled codec and keyed resource table"
    );
    assert!(
        html.contains("encodeURIComponent"),
        "typed path(...) query argument emits encodeURIComponent"
    );
}

#[test]
fn a_link_only_outlet_publishes_its_parameterized_route() {
    let (dir, home) = build_contract_source(
        "link-only outlet",
        r#"routes nav:
  home "/" Home:
    item "/items/:id" Item
component App:
  view:
    main navigationKey=`${top(nav).id}`:
      outlet
component Home:
  view:
    link "Open" href="/items/1"
component Item:
  view:
    text "Details"
"#,
    );
    assert!(home.contains("/items/1"));
    let routes = std::fs::read_to_string(dir.path().join("dist/routes.json")).unwrap();
    assert!(routes.contains("/items/:id"));
}
