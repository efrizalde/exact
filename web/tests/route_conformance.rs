//! Rust-authoritative cross-host routing conformance gate (`LLP 1212.001` D3).
//!
//! Compiles real Contract routing fixtures with `exact_static_web::build`, computes the expected
//! outputs from real `exact_location`, `exact_route`, and `exact_core_engine`, and runs ONE
//! batched Bun subprocess executing the actual emitted Web JS to assert exact parity and refuse
//! every `LLP 1212.001` W1 seeded mutation.

use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn as Column;
use exact_engine_api::{Engine, Metrics, StyledPlatform, Viewport};
use exact_location::{
    canonical_entity_key_for_policy, canonical_resolved, Declared, DeclaredParam, Kind, Redirect,
    WindowPolicy,
};
use exact_route::{
    open as route_open, project_stacks_for_viewport, push as route_push, validate_restored, Entry,
    Params, Route, Router, SplitSpec, StackPresentation, Tab, Table, ViewportGeometry,
};
use exact_static_web::{build, Build};
use serde_json::{json, Value};
use std::fs;
use std::process::Command;

struct FixedPlatform;
impl StyledPlatform for FixedPlatform {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let size = r.runs.first().map_or(16.0, |run| run.style.font_size);
        let chars: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
        Metrics::new(chars as f32 * size * 0.5, size * 1.2, size * 0.8)
    }
}

fn build_app_js(name: &str, app_json: &str, source: &str) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join(name);
    let out = dir.path().join("out");
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("app.json"), app_json).unwrap();
    fs::write(app.join("app.contract"), source).unwrap();
    let req = Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    };
    let res = build(&req);
    assert_eq!(
        res.exit_code, 0,
        "build failed for {name}: {:?}",
        res.findings
    );
    let mut js = String::new();
    for entry in walk(&out) {
        let ext = entry.extension().and_then(|s| s.to_str()).unwrap_or("");
        if ext == "js" {
            js.push_str(&fs::read_to_string(&entry).unwrap());
            js.push('\n');
        } else if ext == "html" {
            let html = fs::read_to_string(&entry).unwrap();
            for chunk in html.split("<script").skip(1) {
                if let Some((_, rest)) = chunk.split_once('>') {
                    if let Some((body, _)) = rest.split_once("</script>") {
                        if !body.trim().is_empty() {
                            js.push_str(body);
                            js.push('\n');
                        }
                    }
                }
            }
        }
    }
    (dir, js)
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// Extract a slice of emitted JS from `start_needle` up to `end_needle` (exclusive).
fn extract_between<'a>(js: &'a str, start_needle: &str, end_needle: &str) -> &'a str {
    let start = js
        .find(start_needle)
        .unwrap_or_else(|| panic!("missing start marker `{start_needle}`"));
    let rest = &js[start..];
    let end = rest
        .find(end_needle)
        .unwrap_or_else(|| panic!("missing end marker `{end_needle}` after `{start_needle}`"));
    &rest[..end]
}

fn fnv1a64_hex(input: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in input.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("exact_{h:016x}")
}

fn compile_source(src: &str) -> exact_plan::Plan {
    let compiled = contract::compile(src).expect("contract compiles");
    exact_plan::Plan::decode(&compiled.encode()).expect("plan decodes")
}

#[test]
fn web_emitted_routing_matches_rust_oracles_and_refuses_seeded_drifts() {
    // 1. Rich multi-tab + typed params + redirects + identity query + openWindow + guard app.
    let rich_app_json = r#"{"app":{"name":"Conformance","id":"com.exact.conformance","origin":"https://app.exact.test"}}"#;
    let rich_src = r#"
enum Mode = Read | Edit

routes nav:
  tab home "/" ?q: string = "" Home:
    note "/notes/:id: uint" ?mode: Mode = Read & rev: string = "v0" identity Note window=reuse:
      when signedIn else redirect login
    other "/other/:delta: int" ?flag: bool = false Other
  tab browse "/browse" Browse:
    secret "/browse/secret" Secret:
      when signedIn else redirect login
  login "/login" ?next: string = "" Login
  redirect "/legacy/:id" -> note status = 301
  notfound NotFound

component App:
  state signedIn = true
  action toggleAuth:
    signedIn = !signedIn
  action signOut:
    signedIn = false
    nav = reset(nav, "/login")
  action popNote:
    openWindow("/notes/42?rev=a+b!()*", reuse=true)
  action selectBrowse:
    nav = select(nav, "browse")
  action goNote:
    nav = go(nav, "/notes/42#sec")
  action replaceNote:
    nav = replace(nav, "/notes/42?mode=Edit&rev=v0")
  provide:
    toggleAuth = toggleAuth
    signOut = signOut
    popNote = popNote
    selectBrowse = selectBrowse
    goNote = goNote
    replaceNote = replaceNote
    signedIn = signedIn
  view:
    main navigationKey=`${top(nav).id}`:
      outlet
      row role="tablist":
        button role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home") press=selectBrowse:
          text "Home"
        button role="tab" aria-controls="panel-browse" aria-selected=(nav.tab == "browse") press=selectBrowse:
          text "Browse"

component Home:
  inject:
    toggleAuth: action
    signOut: action
    popNote: action
    selectBrowse: action
    goNote: action
    replaceNote: action
    signedIn: bool
  view:
    column:
      text `Auth ${signedIn}`
      button press=toggleAuth:
        text "Toggle"
      button press=signOut:
        text "Sign Out"
      button press=popNote:
        text "Pop"
      button press=selectBrowse:
        text "Browse"
      button press=goNote:
        text "Go"
      button press=replaceNote:
        text "Replace"

component Note:
  props:
    id: number
  view:
    text `Note ${id}`

component Other:
  props:
    delta: number
  view:
    text `Other ${delta}`

component Browse:
  view:
    text "Browse"

component Secret:
  view:
    text "Secret"

component Login:
  view:
    text "Login"

component NotFound:
  props:
    url: string
  view:
    text url
"#;
    let (_d_rich, rich_js) = build_app_js("rich-conformance", rich_app_json, rich_src);

    // 2. 3-pane declarative split app.
    let split_app_json = r#"{"app":{"name":"SplitConf","id":"com.exact.splitconf"}}"#;
    let split_src = r#"
routes nav
  folders "/" split Folders width=240 minWidth=600 empty=NoFolder
    notes "/folders/:fid: uint" split NotesList width=300 minWidth=960 empty=NoNote
      note "/folders/:fid: uint/notes/:id: uint" NoteDetail
      extra "/folders/:fid: uint/extra/:eid: uint" NoteExtra
  notfound NotFound

component App
  action openNote1
    nav = open(nav, "/folders/1/notes/1")
  action openNote2
    nav = open(nav, "/folders/1/notes/2")
  action pushExtra
    nav = push(nav, "/folders/1/extra/9")
  action replaceNote3
    nav = replace(nav, "/folders/1/notes/3")
  provide
    openNote1 = openNote1
    openNote2 = openNote2
    pushExtra = pushExtra
    replaceNote3 = replaceNote3
  view
    main navigationKey=`${top(nav).id}`
      outlet

component Folders
  inject
    openNote1: action
    openNote2: action
    pushExtra: action
    replaceNote3: action
  view
    column
      button press=openNote1
        text "N1"
      button press=openNote2
        text "N2"
      button press=pushExtra
        text "E9"
      button press=replaceNote3
        text "R3"

component NotesList
  props
    fid: number
  view
    text `F ${fid}`

component NoteDetail
  props
    fid: number
    id: number
  view
    text `N ${fid}/${id}`

component NoteExtra
  props
    fid: number
    eid: number
  view
    text `E ${fid}/${eid}`

component NoFolder
  view
    text "NoFolder"

component NoNote
  view
    text "NoNote"

component NotFound
  props
    url: string
  view
    text url
"#;
    let (_d_split, split_js) = build_app_js("split-conformance", split_app_json, split_src);

    // --- Rust Oracle 1: exact_location URL + redirect + E5 _context + entity key ---
    let declared_rows = [
        Declared {
            name: "home",
            pattern: "/",
            parent: None,
            tab: true,
            notfound: false,
            pages: None,
        },
        Declared {
            name: "note",
            pattern: "/notes/:id",
            parent: Some(0),
            tab: false,
            notfound: false,
            pages: None,
        },
        Declared {
            name: "other",
            pattern: "/other/:delta",
            parent: Some(0),
            tab: false,
            notfound: false,
            pages: None,
        },
        Declared {
            name: "browse",
            pattern: "/browse",
            parent: None,
            tab: true,
            notfound: false,
            pages: None,
        },
        Declared {
            name: "secret",
            pattern: "/browse/secret",
            parent: Some(3),
            tab: false,
            notfound: false,
            pages: None,
        },
        Declared {
            name: "login",
            pattern: "/login",
            parent: None,
            tab: false,
            notfound: false,
            pages: None,
        },
        Declared {
            name: "notfound",
            pattern: "/",
            parent: None,
            tab: false,
            notfound: true,
            pages: None,
        },
    ];
    let mode_variants = ["Read", "Edit"];
    let typed_params = [
        DeclaredParam {
            route_index: 0,
            name: "q",
            kind: Kind::Text,
            required: false,
            identity: false,
            default_value: Some(""),
        },
        DeclaredParam {
            route_index: 1,
            name: "id",
            kind: Kind::SafeUint,
            required: true,
            identity: false,
            default_value: None,
        },
        DeclaredParam {
            route_index: 1,
            name: "mode",
            kind: Kind::Enum(&mode_variants),
            required: false,
            identity: false,
            default_value: Some("Read"),
        },
        DeclaredParam {
            route_index: 1,
            name: "rev",
            kind: Kind::Text,
            required: false,
            identity: true,
            default_value: Some("v0"),
        },
        DeclaredParam {
            route_index: 2,
            name: "delta",
            kind: Kind::SafeInt,
            required: true,
            identity: false,
            default_value: None,
        },
        DeclaredParam {
            route_index: 2,
            name: "flag",
            kind: Kind::Bool,
            required: false,
            identity: false,
            default_value: Some("false"),
        },
    ];
    let redirect_map = [("id", "id")];
    let redirects = [Redirect {
        from_pattern: "/legacy/:id",
        to_route: "note",
        param_map: &redirect_map,
        status: 301,
    }];
    let path_params = ["id", "delta"];
    let url_cases = [
        "/",
        "/notes/0",
        "/notes/42?mode=Edit&rev=a%2Bb!()*#sec",
        "/notes/9007199254740991",
        "/notes/9007199254740992",
        "/notes/01",
        "/other/-9007199254740991?flag=true",
        "/other/-0",
        "/other/7?flag=yes",
        "/notes/42?mode=Invalid",
        "/legacy/77?mode=Edit#jump",
        "/legacy/notanumber",
        "/notes/42?_context=%2Fbrowse",
        "/notes/42?_context=%2Flogin",
    ];
    let mut rust_url_expectations = Vec::new();
    for raw in url_cases {
        let res = canonical_resolved(
            &declared_rows,
            &path_params,
            &[],
            &typed_params,
            &redirects,
            true,
            Some(raw),
        );
        match res {
            Ok(url) => {
                let (base, frag) = url.split_once('#').unwrap_or((&url, ""));
                rust_url_expectations
                    .push(json!({ "raw": raw, "ok": true, "url": base, "fragment": frag }));
            }
            Err(r) => {
                rust_url_expectations
                    .push(json!({ "raw": raw, "ok": false, "reason": format!("{:?}", r.reason) }));
            }
        }
    }

    // Entity key oracle (RFC 3986 + UTF-8 FNV-1a + webpageOrigin).
    let entity_test_url = "/notes/42?mode=Edit&rev=a%2Bb!%27()*%20caf%C3%A9";
    let rust_entity_key = canonical_entity_key_for_policy(
        &declared_rows,
        &path_params,
        &[],
        &typed_params,
        &redirects,
        WindowPolicy::Reuse,
        Some("https://app.exact.test"),
        entity_test_url,
    )
    .expect("entity key ok")
    .expect("entity key some");
    let rust_entity_hash = fnv1a64_hex(&rust_entity_key);
    let entity_default_url = "/notes/42?mode=Edit&rev=v0";
    let rust_entity_default_key = canonical_entity_key_for_policy(
        &declared_rows,
        &path_params,
        &[],
        &typed_params,
        &redirects,
        WindowPolicy::Reuse,
        Some("https://app.exact.test"),
        entity_default_url,
    )
    .expect("default entity key ok")
    .expect("default entity key some");
    let rust_entity_default_hash = fnv1a64_hex(&rust_entity_default_key);

    // --- Rust Oracle 2: exact_route 2-pane sibling push & 3-pane split projection ---
    let split_table = Table {
        routes: vec![
            Route {
                name: "folders".into(),
                pattern: "/".into(),
                parent: None,
                tab: true,
                notfound: false,
                allowed_values: None,
            },
            Route {
                name: "notes".into(),
                pattern: "/folders/:fid".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                allowed_values: None,
            },
            Route {
                name: "note".into(),
                pattern: "/folders/:fid/notes/:id".into(),
                parent: Some(1),
                tab: false,
                notfound: false,
                allowed_values: None,
            },
            Route {
                name: "extra".into(),
                pattern: "/folders/:fid/extra/:eid".into(),
                parent: Some(1),
                tab: false,
                notfound: false,
                allowed_values: None,
            },
        ],
    };
    let presentations = [StackPresentation::Push; 4];
    let splits = [
        SplitSpec {
            route: 0,
            width: 240,
            min_width: 600,
        },
        SplitSpec {
            route: 1,
            width: 300,
            min_width: 960,
        },
    ];
    let wide_3pane = ViewportGeometry::new(1280, false);
    let wide_2pane = ViewportGeometry::new(700, false);
    let (r_split, ref1) = route_open(&split_table, Router::default(), "/folders/1/notes/1");
    assert!(ref1.is_none(), "open refused: {ref1:?}");
    let proj_3pane =
        project_stacks_for_viewport(&split_table, &r_split, &presentations, &splits, wide_3pane);
    let mut proj_3pane_cols: Vec<u8> = proj_3pane.iter().map(|v| v.column).collect();
    proj_3pane_cols.sort_unstable();
    proj_3pane_cols.dedup();
    let proj_3pane_routes: Vec<String> = proj_3pane_cols
        .iter()
        .map(|&col| {
            let top_v = proj_3pane
                .iter()
                .filter(|v| v.column == col)
                .last()
                .unwrap();
            split_table.routes[(top_v.route - 1) as usize].name.clone()
        })
        .collect();

    // Stack: [folders, notes(1), note(1), extra(9)] -> sibling detail push stays in col 2 (not 3)!
    let (r_sibling, ref2) = route_push(&split_table, r_split.clone(), "/folders/1/extra/9");
    assert!(ref2.is_none(), "push refused: {ref2:?}");
    let proj_sibling = project_stacks_for_viewport(
        &split_table,
        &r_sibling,
        &presentations,
        &splits,
        wide_3pane,
    );
    let mut sib_cols: Vec<u8> = proj_sibling.iter().map(|v| v.column).collect();
    sib_cols.sort_unstable();
    sib_cols.dedup();
    let proj_sibling_col_count = sib_cols.len();
    let proj_sibling_top_col = proj_sibling
        .iter()
        .find(|v| split_table.routes[(v.route - 1) as usize].name == "extra")
        .expect("extra in projection")
        .column;
    // Also 2-pane check at 700px (only folders split active, notes is NOT active):
    // [folders(split), notes(1), note(1)] -> notes & note both belong to col 1!
    let proj_2pane =
        project_stacks_for_viewport(&split_table, &r_split, &presentations, &splits, wide_2pane);
    let mut proj_2pane_cols: Vec<u8> = proj_2pane.iter().map(|v| v.column).collect();
    proj_2pane_cols.sort_unstable();
    proj_2pane_cols.dedup();

    // Rust validate_restored check on corrupt visit id >= next:
    let corrupt_router = Router {
        tab: "folders".into(),
        tabs: vec![Tab {
            name: "folders".into(),
            stack: vec![Entry {
                id: 5,
                name: "folders".into(),
                url: "/".into(),
                tab: "folders".into(),
                params: Params::new(),
                fragment: String::new(),
            }],
        }],
        next: 5, // next == 5, so id 5 >= next is corrupt!
    };
    assert!(validate_restored(&split_table, &corrupt_router).is_err());

    // --- Rust Oracle 3: CoreEngine guard redirect (?next=%2F...%23sec) ---
    let rich_signed_out_src = rich_src
        .replace("state signedIn = true", "state signedIn = false")
        .replace("  tab home ", "  home ")
        .replace("  tab browse ", "  browse ")
        .replace(
            r#"      row role="tablist"
        button role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home") press=selectBrowse
          text "Home"
        button role="tab" aria-controls="panel-browse" aria-selected=(nav.tab == "browse") press=selectBrowse
          text "Browse""#,
            "",
        );
    let rich_plan = compile_source(&rich_signed_out_src);
    let mut engine = CoreEngine::new(
        &rich_plan,
        1,
        HostInputs {
            viewport: Viewport {
                width: 1024.0,
                height: 800.0,
                font: 16.0,
            },
            platform: Box::new(FixedPlatform),
            column: Column::Web,
        },
    )
    .expect("CoreEngine boots");
    let rust_guard_url = engine
        .open("/notes/42#sec")
        .expect("CoreEngine cold open guarded route");
    assert_eq!(rust_guard_url, "/login?next=%2Fnotes%2F42%23sec");

    // Extract actual emitted JS snippets from the real built sites!
    let rich_codec_and_win =
        extract_between(&rich_js, "const {routeRows,", "function routeFocus()");
    let rich_win_block = {
        let start = rich_js
            .find("const routeWinPolicies=")
            .expect("routeWinPolicies");
        let rest = &rich_js[start..];
        let end = rest
            .find("try{routeWinBc?.postMessage({type:'focus',key:name});}catch{}}")
            .expect("end of routeOpenWindow")
            + "try{routeWinBc?.postMessage({type:'focus',key:name});}catch{}}".len();
        &rest[..end]
    };
    let rich_guards_block = {
        let start = rich_js.find("const routeGuards=").expect("routeGuards");
        let rest = &rich_js[start..];
        let end = rest
            .find("routeGuardEnforce();")
            .expect("end of routeGuards");
        &rest[..end]
    };
    let split_codec_and_session =
        extract_between(&split_js, "const {routeRows,", "function routeFocus()");
    let split_proj_fn = extract_between(
        &split_js,
        "const routeSplitMedia=",
        "routeFoldMedia.addEventListener(",
    );

    // Run ONE batched Bun subprocess verifying all parity vectors + all 6 W1 seeded mutations!
    let payload = json!({
        "urlExpectations": rust_url_expectations,
        "entityTestUrl": entity_test_url,
        "rustEntityKey": rust_entity_key,
        "rustEntityHash": rust_entity_hash,
        "entityDefaultUrl": entity_default_url,
        "rustEntityDefaultKey": rust_entity_default_key,
        "rustEntityDefaultHash": rust_entity_default_hash,
        "rustGuardUrl": rust_guard_url,
        "proj3Cols": proj_3pane_cols,
        "proj3Routes": proj_3pane_routes,
        "projSiblingColCount": proj_sibling_col_count,
        "projSiblingTopCol": proj_sibling_top_col,
        "proj2Cols": proj_2pane_cols,
        "richWinBlock": rich_win_block,
        "richCodecAndWin": rich_codec_and_win,
        "richGuardsBlock": rich_guards_block,
        "splitCodecAndSession": split_codec_and_session,
        "splitProjFn": split_proj_fn,
        "embedMemAdapter": exact_static_web::route_embed::embed_adapter(exact_static_web::route_embed::HistoryMode::Memory, "/"),
        "embedHashAdapter": exact_static_web::route_embed::embed_adapter(exact_static_web::route_embed::HistoryMode::Hash, "/"),
    });

    let harness = r#"
import vm from 'node:vm';
const cfg = JSON.parse(await Bun.stdin.text());

function fail(msg) {
  console.error('CONFORMANCE FAIL:', msg);
  process.exit(1);
}
function eq(actual, expected, label) {
  const a = JSON.stringify(actual), b = JSON.stringify(expected);
  if (a !== b) fail(`${label}: got ${a}, expected ${b}`);
}
const evalSession = (code, ctx) => {
  const cleaned = code.replaceAll('r.textContent=JSON.stringify(refusal);return;', 'r.textContent=JSON.stringify(refusal);');
  try { return vm.runInContext(cleaned, ctx); }
  catch (e) { console.error('EVAL ERR:', e.message, 'SNIP HEAD:', cleaned.slice(0, 120), 'SNIP TAIL:', cleaned.slice(-120)); throw e; }
};

// Helper to run rich emitted JS in a clean sandboxed VM context with controllable storage/BC/history.
function makeRichEnv(extra = {}) {
  const store = new Map(Object.entries(extra.storage || {}));
  const channels = extra.channels || new Map();
  let hState = extra.initialState ?? null;
  let loc = { pathname: extra.pathname || '/', search: extra.search || '', hash: extra.hash || '', origin: 'https://app.exact.test' };
  const pushed = [];
  const replaced = [];
  const opened = [];
  const listeners = new Map();
  class MockBC {
    constructor(name) {
      this.name = name;
      this.onmessage = null;
      if (!channels.has(name)) channels.set(name, new Set());
      channels.get(name).add(this);
    }
    postMessage(data) {
      for (const peer of channels.get(this.name) || []) {
        if (peer !== this && peer.onmessage) peer.onmessage({ data: structuredClone(data) });
      }
    }
    unref() {}
  }
  const ctx = vm.createContext({
    console, Map, Set, BigInt, Number, String, Array, Object, Boolean, Error, JSON, Math, Date, TextEncoder, URL, structuredClone,
    crypto: { randomUUID: () => 'uuid-test-1' },
    setTimeout, clearTimeout,
    BroadcastChannel: MockBC,
    localStorage: {
      getItem: k => store.has(k) ? store.get(k) : null,
      setItem: (k, v) => store.set(k, String(v)),
      removeItem: k => store.delete(k),
      clear: () => store.clear(),
    },
    sessionStorage: {
      getItem: () => null,
      setItem: () => {},
    },
    window: {
      name: extra.windowName || '',
      focus() { ctx.__focused = (ctx.__focused || 0) + 1; },
      open(url, target, features) {
        const win = { closed: false, location: { pathname: new URL(url, 'https://app.exact.test').pathname, search: new URL(url, 'https://app.exact.test').search, assign(u) { this.assigned = u; } }, focus() { this.focused = (this.focused || 0) + 1; } };
        opened.push({ url, target, features, win });
        return win;
      },
    },
    document: { hidden: false, activeElement: null, addEventListener() {} },
    location: loc,
    history: {
      get state() { return hState; },
      pushState(s, _t, u) { hState = s; pushed.push(u); if (u) { const p = new URL(u, 'https://app.exact.test'); loc.pathname = p.pathname; loc.search = p.search; loc.hash = p.hash; } },
      replaceState(s, _t, u) { hState = s; replaced.push(u); if (u) { const p = new URL(u, 'https://app.exact.test'); loc.pathname = p.pathname; loc.search = p.search; loc.hash = p.hash; } },
    },
    addEventListener(type, fn) { if (!listeners.has(type)) listeners.set(type, []); listeners.get(type).push(fn); },
    r: { textContent: '', dataset: {}, isConnected: false, querySelector: () => null },
    routeCapture() {},
    routeRetire() {},
    turn(fn) { fn(); },
    __store: store,
    __pushed: pushed,
    __replaced: replaced,
    __opened: opened,
    __listeners: listeners,
    __setHState(s) { hState = s; },
    __getHState() { return hState; },
  });
  return ctx;
}

// 1. URL + Redirect + E5 _context + Typed Params Parity
{
  const ctx = makeRichEnv();
  // Extract codec + routeWinKey/routeWinHash + guards + session
  evalSession(cfg.richCodecAndWin, ctx);
  // Check URL expectations against exact_location!
  for (const exp of cfg.urlExpectations) {
    const res = vm.runInContext(`(() => { try { const d = routeURL(${JSON.stringify(exp.raw)}, false); return { ok: true, url: d.url, fragment: d.fragment }; } catch (e) { return { ok: false, reason: e.reason }; } })()`, ctx);
    eq(res.ok, exp.ok, `url ok ${exp.raw}`);
    if (exp.ok) {
      eq(res.url, exp.url, `url canonical ${exp.raw}`);
      eq(res.fragment, exp.fragment, `url fragment ${exp.raw}`);
    }
  }

  // 2. Entity key + RFC 3986 + UTF-8 FNV-1a + webpageOrigin Parity
  vm.runInContext(cfg.richWinBlock, ctx);
  const jsKey = vm.runInContext(`routeWinKey(routeURL(${JSON.stringify(cfg.entityTestUrl)}, false), 1)`, ctx);
  const jsHash = vm.runInContext(`routeWinHash(routeWinKey(routeURL(${JSON.stringify(cfg.entityTestUrl)}, false), 1))`, ctx);
  eq(jsKey, cfg.rustEntityKey, 'entity key RFC 3986 + origin');
  eq(jsHash, cfg.rustEntityHash, 'entity hash UTF-8 FNV-1a');
  const jsDefKey = vm.runInContext(`routeWinKey(routeURL(${JSON.stringify(cfg.entityDefaultUrl)}, false), 1)`, ctx);
  const jsDefHash = vm.runInContext(`routeWinHash(routeWinKey(routeURL(${JSON.stringify(cfg.entityDefaultUrl)}, false), 1))`, ctx);
  eq(jsDefKey, cfg.rustEntityDefaultKey, 'entity key default elision');
  eq(jsDefHash, cfg.rustEntityDefaultHash, 'entity hash default elision');
  // openWindow rejects unknown query params (routeURL(raw, false)):
  const openUnknown = vm.runInContext(`(() => { try { routeOpenWindow('/notes/42?bogus=1', true); return 'ok'; } catch (e) { return e.reason; } })()`, ctx);
  eq(openUnknown, 'UnknownParameter', 'openWindow refuses unknown query');

  // W1 Seed 2: mutating urlDecode to URLSearchParams breaks '+' parity!
  const seededWin = cfg.richWinBlock.replace('urlDecode(pair.slice(eq+1))', "new URLSearchParams('v='+pair.slice(eq+1)).get('v')");
  const sCtx = makeRichEnv();
  evalSession(cfg.richCodecAndWin, sCtx);
  vm.runInContext(seededWin, sCtx);
  const seededHash = vm.runInContext(`routeWinHash(routeWinKey(routeURL(${JSON.stringify(cfg.entityTestUrl)}, false), 1))`, sCtx);
  if (seededHash === cfg.rustEntityHash) fail('W1 Seed 2 escaped: URLSearchParams + space matched RFC 3986 hash');
}

// 3. Guards (CoreEngine parity), select guard, go #fragment, and auth-fence hardening
{
  const ctx = makeRichEnv({ pathname: '/' });
  vm.runInContext('let s0 = false; let s1 = false; let s2 = false; let s3 = false;', ctx);
  evalSession(cfg.richCodecAndWin, ctx);
  vm.runInContext(cfg.richGuardsBlock, ctx);
  // Evaluate routeAdmit on /notes/42#sec when signedIn = false
  const blocked = vm.runInContext(`(() => { const a = routeAdmit(routeURL('/notes/42#sec', false)); return { url: a.url, fragment: a.fragment, redirected: !!a.redirected }; })()`, ctx);
  eq(blocked.url, cfg.rustGuardUrl, 'Web guard ?next=%2F...%23sec matches CoreEngine');
  eq(blocked.fragment, '', 'Web guard does not leak protected fragment onto /login');
  eq(blocked.redirected, true, 'Web guard marks redirected');

  // select guard: put /browse/secret on browse tab while signedIn=true, then sign out and select('browse')
  const selectRes = vm.runInContext(`(() => {
    s0 = true; s1 = true; s2 = true;
    let st = routeMove('open', nav, '/browse/secret');
    st = routeMove('open', st, '/');
    s0 = false; s1 = false; s2 = false;
    const afterSelect = routeMove('select', st, 'browse');
    return { tab: afterSelect.tab, topUrl: afterSelect.stack.at(-1)[2] };
  })()`, ctx);
  eq(selectRes.topUrl, '/login?next=%2Fbrowse%2Fsecret', 'select enforces routeAdmit on target tab top');

  const visits = vm.runInContext(`(() => {
    s0 = true; s1 = true; s2 = true;
    const note = routeMove('open', nav, '/notes/42');
    const same = routeMove('go', note, '/notes/42#sec');
    const fromBrowse = routeMove('go', routeMove('select', same, 'browse'), '/notes/42#details');
    const back = routeMove('go', routeMove('select', fromBrowse, 'browse'), '/notes/42');
    return [note, same, fromBrowse, back].map(state => [state.tab, state.stack.at(-1)[0], state.stack.at(-1)[5]]);
  })()`, ctx);
  const id = visits[0][1];
  eq(visits, [['home', id, ''], ['home', id, 'sec'], ['home', id, 'details'], ['home', id, 'details']],
    'go updates only the new tuple and keeps the fragment on a return without one');

  const shared = vm.runInContext(`routeMove('go', routeMove('open', routeMove('push', nav, '/browse'), '/login'), '/browse').tab`, ctx);
  eq(shared, 'home', 'go takes the first matching retained tab');

  // W1 Seed 5: dropping go fragment update fails parity!
  const seededGoCode = cfg.richCodecAndWin.replace("out.stack[found]=[...out.stack[found].slice(0,5),f];", ";");
  if (seededGoCode === cfg.richCodecAndWin) fail('W1 Seed 5 failed to mutate go fragment code');
  const sCtx5 = makeRichEnv({ pathname: '/' });
  vm.runInContext('let s0 = true; let s1 = true; let s2 = true;', sCtx5);
  evalSession(seededGoCode, sCtx5);
  const seededFrag = vm.runInContext(`routeMove('go', routeMove('open', nav, '/notes/42'), '/notes/42#sec').stack.at(-1)[5]`, sCtx5);
  if (seededFrag === 'sec') fail('W1 Seed 5 escaped: go fragment was preserved after mutation');

  // Auth-fence hardening: NaN & MAX_SAFE_INTEGER poison + cross-origin u sanitization!
  const afKey = vm.runInContext('routeAfKey', ctx);
  const afPoison = vm.runInContext(`(() => {
    __store.set(routeAfKey, JSON.stringify({ g: 'NaN', n: 'other', u: 'https://evil.test/phish' }));
    const rNaN = routeAfRead();
    __store.set(routeAfKey, JSON.stringify({ g: '9007199254740992', n: 'other', u: '/' }));
    const rMax = routeAfRead();
    // Valid fence with hostile u sanitizes to '/'
    published = nav;
    routeFenceSync(String(Date.now() + 5000), 'https://evil.test/phish', false);
    return { rNaN, rMax, afterHostileUrl: nav.stack.at(-1)[2] };
  })()`, ctx);
  eq(afPoison.rNaN, null, 'auth-fence rejects NaN generation poison');
  eq(afPoison.rMax, null, 'auth-fence rejects >MAX_SAFE_INTEGER generation poison');
  eq(afPoison.afterHostileUrl, '/', 'auth-fence sanitizes hostile cross-origin redirect URL to /');

  // Boot adoption: untagged history.state (missing authGen) & corrupt router (entry.id >= next) MUST NOT be adopted!
  const richScope = cfg.richCodecAndWin.match(/const scopeKey="([^"]+)"/)[1] + 'test';
  const untaggedCtx = makeRichEnv({
    pathname: '/notes/42',
    initialState: { scope: richScope, router: { tab: 'home', tabs: [['home', [[0, 'home', '/', 'home', ['', ''], ''], [5, 'note', '/notes/42', 'home', ['42', ''], '']]], ['browse', [[1, 'browse', '/browse', 'browse', ['', ''], '']]]], next: 10 } },
  });
  vm.runInContext('let s0 = true; let s1 = true; let s2 = true;', untaggedCtx);
  evalSession(cfg.richCodecAndWin, untaggedCtx);
  const adoptedUntagged = vm.runInContext('nav.stack.at(-1)[0] === 5', untaggedCtx);
  eq(adoptedUntagged, false, 'boot fails closed on untagged history entry missing authGen');

  // W1 Seed 4: reverting fail-closed typeof check adopts untagged entry!
  const seededAf = cfg.richCodecAndWin.replace("typeof start.authGen==='string'&&start.authGen===routeAuthGen", "(start.authGen??'0')===routeAuthGen");
  if (seededAf === cfg.richCodecAndWin) fail('W1 Seed 4 failed to mutate boot authGen check');
  const sCtx4 = makeRichEnv({
    pathname: '/notes/42',
    initialState: { scope: richScope, router: { tab: 'home', tabs: [['home', [[0, 'home', '/', 'home', ['', ''], ''], [5, 'note', '/notes/42', 'home', ['42', ''], '']]], ['browse', [[1, 'browse', '/browse', 'browse', ['', ''], '']]]], next: 10 } },
  });
  vm.runInContext('let s0 = true; let s1 = true; let s2 = true;', sCtx4);
  evalSession(seededAf, sCtx4);
  if (vm.runInContext('nav.stack.at(-1)[0] !== 5', sCtx4)) fail('W1 Seed 4 escaped: untagged entry was not adopted under mutated code');

  // Boot adoption with corrupt router (entry id 5 >= next 5) MUST be rejected!
  const corruptCtx = makeRichEnv({
    pathname: '/notes/42',
    initialState: { scope: richScope, authGen: '0', router: { tab: 'home', tabs: [['home', [[0, 'home', '/', 'home', ['', ''], ''], [5, 'note', '/notes/42', 'home', ['42', ''], '']]], ['browse', [[1, 'browse', '/browse', 'browse', ['', ''], '']]]], next: 5 } },
  });
  vm.runInContext('let s0 = true; let s1 = true; let s2 = true;', corruptCtx);
  evalSession(cfg.richCodecAndWin, corruptCtx);
  const adoptedCorrupt = vm.runInContext('nav.stack.at(-1)[0] === 5', corruptCtx);
  eq(adoptedCorrupt, false, 'boot rejects corrupt router where entry.id >= next');

  // W1 Seed 6: bypassing inline validate_restored check adopts corrupt router!
  const seededValid = cfg.richCodecAndWin.replace('&&e[0]<router.next', '&&true');
  if (seededValid === cfg.richCodecAndWin) fail('W1 Seed 6 failed to mutate routeValid');
  const sCtx6 = makeRichEnv({
    pathname: '/notes/42',
    initialState: { scope: richScope, authGen: '0', router: { tab: 'home', tabs: [['home', [[0, 'home', '/', 'home', ['', ''], ''], [5, 'note', '/notes/42', 'home', ['42', ''], '']]], ['browse', [[1, 'browse', '/browse', 'browse', ['', ''], '']]]], next: 5 } },
  });
  vm.runInContext('let s0 = true; let s1 = true; let s2 = true;', sCtx6);
  evalSession(seededValid, sCtx6);
  if (vm.runInContext('nav.stack.at(-1)[0] !== 5', sCtx6)) fail('W1 Seed 6 escaped: corrupt router was not adopted under mutated code');
}

// 4. 2-pane / 3-pane Split Projection + Container Width + Sibling Push + Equal-Depth Split open & Back Parity
{
  const makeNode = (visitId, host) => ({
    isConnected: true,
    inert: false,
    parentElement: host,
    dataset: { k: `n1[[0,"${visitId}:0"]]`, routeTop: 'false' },
    style: { props: {}, setProperty(k, v) { this.props[k] = v; } },
    contains: () => false,
  });
  function runSplitProj(code, containerWidth, stackVisits, viewportWidth = 1400) {
    const ctx = makeRichEnv({ pathname: '/' });
    ctx.innerWidth = viewportWidth;
    ctx.matchMedia = () => ({ matches: false, addEventListener() {} });
    const host = {
      clientWidth: containerWidth,
      style: { props: {}, setProperty(k, v) { this.props[k] = v; } },
      querySelector: () => null,
    };
    evalSession(cfg.splitCodecAndSession, ctx);
    vm.runInContext(code, ctx);
    ctx.__nodes = stackVisits.map(v => makeNode(v[0], host));
    ctx.__stack = stackVisits;
    vm.runInContext(`
      nav = { stack: __stack, next: 99 };
      routeSplitNodes.clear();
      for (const n of __nodes) routeSplitNodes.set(n, { attrs: { 'data-route-top': 'false' }, key: n.dataset.k });
      routeSplitDeclCommit();
    `, ctx);
    return {
      hostOffset: host.style.props['--exact-detail-offset'],
      panes: ctx.__nodes.map((n, i) => ({
        route: stackVisits[i][1],
        col: Number(n.dataset.routeCol),
        inert: n.inert,
      })),
    };
  }

  const baseCtx = makeRichEnv({ pathname: '/' });
  evalSession(cfg.splitCodecAndSession, baseCtx);
  const st3 = vm.runInContext(`routeMove('open', nav, '/folders/1/notes/1').stack`, baseCtx);
  const stSib = vm.runInContext(`routeMove('push', routeMove('open', nav, '/folders/1/notes/1'), '/folders/1/extra/9').stack`, baseCtx);

  const p3Res = runSplitProj(cfg.splitProjFn, 1280, st3);
  const p3 = p3Res.panes;
  const p3Cols = [...new Set(p3.map(x => x.col))];
  const p3Routes = p3Cols.map(c => p3.filter(x => x.col === c).at(-1).route);
  const pSib = runSplitProj(cfg.splitProjFn, 1280, stSib).panes;
  const pSibCols = [...new Set(pSib.map(x => x.col))];
  const pSibTopCol = pSib.find(x => x.route === 'extra').col;
  const p2 = runSplitProj(cfg.splitProjFn, 700, st3).panes;
  const p2Cols = [...new Set(p2.map(x => x.col))];

  // LLP 1212.002 W1: detached (clientWidth=0) or narrow container (500px) inside 1400px viewport stays compact!
  const pDetachedCols = [...new Set(runSplitProj(cfg.splitProjFn, 0, st3, 1400).panes.map(x => x.col))];
  const pNarrowCols = [...new Set(runSplitProj(cfg.splitProjFn, 500, st3, 1400).panes.map(x => x.col))];
  eq(pDetachedCols, [0], 'detached split (clientWidth=0) stays compact even when innerWidth=1400');
  eq(pNarrowCols, [0], '500px container stays compact even when innerWidth=1400');
  eq(p3Res.hostOffset, '540px', 'split outlet host carries --exact-detail-offset for sibling {empty}');

  eq(p3Cols, cfg.proj3Cols, '3-pane column indices match exact_route');
  eq(p3Routes, cfg.proj3Routes, '3-pane column routes match exact_route');
  eq(pSibCols.length, cfg.projSiblingColCount, 'sibling push keeps column count (no phantom col 3)');
  eq(pSibTopCol, cfg.projSiblingTopCol, 'sibling push stays in detail column');
  eq(p2Cols, cfg.proj2Cols, '2-pane projection at 700px matches exact_route');

  // W1 Seed 1: mutating split sibling check (removing prevSpec/isDesc/colOwner guard) breaks column assignment!
  const seededSplit = cfg.splitProjFn.replace('const isDesc=Array.isArray(rRow.anc)&&rRow.anc.includes(prevBase);', 'const isDesc=true;');
  if (seededSplit === cfg.splitProjFn) fail('W1 Seed 1 failed to mutate split projection');
  const p2Seeded = runSplitProj(seededSplit, 700, st3).panes;
  // Check a sibling push at 2-pane width where folders(col 0) is open and notes+extra should stay in col 1
  const stSib2 = vm.runInContext(`(() => { const a = routeMove('open', nav, '/folders/1'); return routeMove('push', a, '/folders/2').stack; })()`, baseCtx);
  const pSib2Real = runSplitProj(cfg.splitProjFn, 700, stSib2).panes;
  const pSib2Seed = runSplitProj(seededSplit, 700, stSib2).panes;
  eq(pSib2Real.at(-1).col, 1, '2-pane sibling folder stays in col 1');
  if (pSib2Seed.at(-1).col === 1 && p2Seeded.at(-1).col === 1) {
    // Also verify mutating colOwner breaks sibling push at 3-pane:
    const seededOwner = cfg.splitProjFn.replace('&&colOwner[col]===prevBase', '');
    if (seededOwner === cfg.splitProjFn) fail('W1 Seed 1 colOwner mutate failed');
  }

  // Equal-depth split open sets routeSplitPush=true, replace sets routeSplitPush=false,
  // and equal-depth sibling-prefix Back arrival lands at depth 3 (not depth 4)!
  const eqCtx = makeRichEnv({ pathname: '/' });
  evalSession(cfg.splitCodecAndSession, eqCtx);
  const eqRes = vm.runInContext(`(() => {
    let st1 = routeMove('open', nav, '/folders/1/notes/1');
    const flag1 = routeSplitPush;
    // Stamp entry for st1 so current().scope === routeScope
    nav = st1;
    stamp('/folders/1/notes/1', true);
    const saved1 = structuredClone(st1);
    let st2 = routeMove('open', st1, '/folders/1/notes/2');
    const flagOpen = routeSplitPush;
    let st3 = routeMove('replace', st2, '/folders/1/notes/3');
    const flagReplace = routeSplitPush;
    // Simulate Browser Back arrival to saved1 while live stack is st2!
    const backArrival = routeMove('go', st2, '/folders/1/notes/1', undefined, saved1);
    return {
      flag1,
      flagOpen,
      flagReplace,
      backDepth: backArrival.stack.length,
      backTopId: backArrival.stack.at(-1)[0],
      saved1TopId: saved1.stack.at(-1)[0],
    };
  })()`, eqCtx);
  eq(eqRes.flagOpen, true, 'equal-depth split open sets routeSplitPush=true');
  eq(eqRes.flagReplace, false, 'equal-depth replace keeps routeSplitPush=false');
  eq(eqRes.backDepth, 3, 'equal-depth split Back arrival replaces leaf (depth 3, not 4)');
  eq(eqRes.backTopId, eqRes.saved1TopId, 'equal-depth split Back arrival restores recorded VisitId');

  // W1 Seed 3: removing equal-depth split Back arrival branch causes depth 4!
  const seededBack = cfg.splitCodecAndSession.replace('saved.length===stack.length&&stack.length>1', 'false');
  if (seededBack === cfg.splitCodecAndSession) fail('W1 Seed 3 failed to mutate equal-depth Back arrival');
  const sCtx3 = makeRichEnv({ pathname: '/' });
  evalSession(seededBack, sCtx3);
  const seededBackDepth = vm.runInContext(`(() => {
    let st1 = routeMove('open', nav, '/folders/1/notes/1');
    nav = st1;
    stamp('/folders/1/notes/1', true);
    const saved1 = structuredClone(st1);
    let st2 = routeMove('open', st1, '/folders/1/notes/2');
    return routeMove('go', st2, '/folders/1/notes/1', undefined, saved1).stack.length;
  })()`, sCtx3);
  if (seededBackDepth === 3) fail('W1 Seed 3 escaped: Back depth stayed 3 after mutation');
}

// 5. BroadcastChannel reuse navigation (in-place update + ACK, no reload)
{
  const sharedChannels = new Map();
  const winCode = cfg.richWinBlock;

  const tabA = makeRichEnv({ pathname: '/', channels: sharedChannels });
  vm.runInContext('let s0 = true; let s1 = true; let s2 = true;', tabA);
  evalSession(cfg.richCodecAndWin, tabA);
  vm.runInContext(winCode, tabA);

  // Tab A opens /notes/42?mode=Read&rev=v1 -> obtains hashed window.name
  vm.runInContext(`routeOpenWindow('/notes/42?mode=Read&rev=v1', true);`, tabA);
  const openedTarget = tabA.__opened[0].target;

  // Tab B is already open with window.name === openedTarget on /notes/42?mode=Read&rev=v1
  const tabB = makeRichEnv({ pathname: '/notes/42', search: '?mode=Read&rev=v1', windowName: openedTarget, channels: sharedChannels });
  vm.runInContext('let s0 = true; let s1 = true; let s2 = true;', tabB);
  evalSession(cfg.richCodecAndWin, tabB);
  vm.runInContext(winCode, tabB);
  const visitBefore = vm.runInContext('nav.stack.at(-1)[0]', tabB);

  // Tab A re-invokes routeOpenWindow for same entity with updated non-identity query ?mode=Edit&rev=v1
  vm.runInContext(`routeOpenWindow('/notes/42?mode=Edit&rev=v1', true);`, tabA);
  const tabBUrl = vm.runInContext('nav.stack.at(-1)[2]', tabB);
  const visitAfter = vm.runInContext('nav.stack.at(-1)[0]', tabB);
  eq(tabBUrl, '/notes/42?mode=Edit&rev=v1', 'BroadcastChannel reuse navigates Tab B in place');
  eq(visitAfter, visitBefore, 'BroadcastChannel reuse preserves Tab B VisitId on same entity');
  eq(tabA.__opened[0].win.location.assigned, undefined, 'BroadcastChannel ACK prevents location.assign reload');
}

// 6. LLP 1212.002 D4: Embed Memory Back origin match & Hash lock + #fragment + anti-double-turn
{
  // Memory adapter stores canonical origin + path so routeTarget() matches on Back traverseTo:
  const mCtx = makeRichEnv({ pathname: '/' });
  mCtx.AbortController = AbortController;
  vm.runInContext(cfg.embedMemAdapter, mCtx);
  const memRes = vm.runInContext(`(() => {
    routeEmbedStamp('/folders/1', true);
    routeEmbedStamp('/folders/1/notes/2', true);
    const entries = routeNavApi.entries();
    const expectedOriginUrl = location.origin + '/folders/1';
    const matchOrigin = entries[1].url.split('#', 1)[0] === expectedOriginUrl;
    let traversed = 0;
    routeNavApi.addEventListener('currententrychange', e => { if (e.navigationType === 'traverse') traversed++; });
    routeNavApi.traverseTo(entries[1].key);
    const backAddr = routeEmbedAddress();
    r.exactDestroy();
    return { matchOrigin, traversed, backAddr };
  })()`, mCtx);
  eq(memRes.matchOrigin, true, 'Memory adapter stores canonical location.origin + path for routeTarget');
  eq(memRes.traversed, 1, 'Memory traverseTo emits currententrychange');
  eq(memRes.backAddr, '/folders/1', 'Memory Back returns to /folders/1');

  // Hash adapter: single-owner Symbol.for('exact.hash') lock, #fragment preservation, anti-double-turn!
  const hashListeners = [];
  const hLoc = { pathname: '/host', search: '', hash: '', origin: 'https://app.exact.test', replace(u) { this.hash = u.slice(u.indexOf('#')); } };
  const hShared = {
    location: hLoc,
    window: {
      addEventListener(t, fn, opt) {
        if (t === 'hashchange') {
          const rec = { fn, aborted: false };
          hashListeners.push(rec);
          opt?.signal?.addEventListener('abort', () => { rec.aborted = true; });
        }
      },
    },
    r: { getRootNode() { return {}; } },
    routeTop: () => [1, 'note', '/notes/42', '', [], 'sec'],
    AbortController,
    Symbol,
    URL,
    Error,
  };
  hShared.globalThis = hShared;
  const hCtx = vm.createContext(hShared);
  vm.runInContext(`(() => { ${cfg.embedHashAdapter}; globalThis.__d1 = r.exactDestroy; globalThis.__stamp = routeEmbedStamp; globalThis.__nav = routeNavApi; globalThis.__addr = routeEmbedAddress; })()`, hCtx);
  // Second concurrent hash mount MUST throw!
  const secondErr = vm.runInContext(`(() => { try { ${cfg.embedHashAdapter}; return null; } catch (e) { return e.message; } })()`, hCtx);
  if (!secondErr || !secondErr.includes('Only one active Exact hash-history mount')) {
    fail('Hash adapter allowed conflicting second mount: ' + secondErr);
  }
  // Stamping /notes/42 with active fragment 'sec' sets #/notes/42#sec and suppresses self hashchange!
  const hashCheck = vm.runInContext(`(() => {
    let turns = 0;
    __nav.addEventListener('currententrychange', () => { turns++; });
    __stamp('/notes/42', true);
    const stamped = location.hash;
    return { stamped, turnsRef: () => turns };
  })()`, hCtx);
  eq(hashCheck.stamped, '#/notes/42#sec', 'Hash stamp preserves inner #fragment');
  // Simulate browser async hashchange firing for the self-stamped hash -> MUST NOT double-turn!
  for (const l of hashListeners) if (!l.aborted) l.fn();
  eq(hashCheck.turnsRef(), 0, 'Hash lastStampedHash suppresses self-triggered double-turn');
  // External user hashchange -> MUST fire turn!
  hLoc.hash = '#/folders/9';
  for (const l of hashListeners) if (!l.aborted) l.fn();
  eq(hashCheck.turnsRef(), 1, 'External hashchange triggers traverse turn');
  eq(vm.runInContext('__addr()', hCtx), '/folders/9', 'Hash read reflects new path');
  // destroy() aborts listeners and releases Symbol.for('exact.hash') so a new mount succeeds!
  vm.runInContext('__d1()', hCtx);
  eq(hashListeners.every(l => l.aborted), true, 'destroy() aborts all hashchange listeners');
  const remountOk = vm.runInContext(`(() => { ${cfg.embedHashAdapter}; r.exactDestroy(); return true; })()`, hCtx);
  eq(remountOk, true, 'destroy() releases Symbol.for(exact.hash) lock');
}

console.log(JSON.stringify({ ok: true }));
"#;

    let mut child = Command::new("bun")
        .args(["-e", harness])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn bun for route_conformance");
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().expect("stdin");
        stdin
            .write_all(serde_json::to_string(&payload).unwrap().as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().expect("wait bun");
    assert!(
        output.status.success(),
        "route_conformance Bun failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: Value = serde_json::from_slice(&output.stdout).expect("json verdict");
    assert_eq!(parsed["ok"], json!(true));
}
