use super::*;
use std::collections::BTreeMap;

fn rich_codec_spec() -> CodecSpec {
    let compiled = contract::compile(
        r#"enum TaskFilter = All | Open | Closed
enum Mode = Read | Edit
enum Role = Guest | Staff

routes nav:
  home "/" ?tab: TaskFilter = All:
    item "/items/:id: uint/:offset: int" ?preview: bool = false & mode: Mode = Read
    admin "/admin/:section" ?role: Role = Guest
    login "/login"
component App:
  view:
    text top(nav).url
"#,
    )
    .unwrap();
    let mut spec = CodecSpec::from_plan(&Plan::new(&compiled));
    // Exercise scoped queries in isolation. Contract also puts each name
    // in the shared list, which would admit the home query on the item route.
    spec.shared_queries.clear();
    // Exercise two destination parameters bound to the same source capture.
    spec.redirects.push(StaticRedirect {
        from_pattern: "/legacy/:oldId".into(),
        to_route: "item".into(),
        param_map: vec![
            ("id".into(), "oldId".into()),
            ("offset".into(), "oldId".into()),
        ],
        status: 308,
    });
    spec
}

fn resolve_rich_url(
    raw: &str,
) -> Result<exact_location::ResolvedRedirect, exact_location::Refusal> {
    use exact_location::{
        Kind, Param, Place, Presentation, Redirect, RedirectTable, Route, Routes,
    };
    let param = |name, kind, required| Param {
        name,
        kind,
        required,
    };
    let home = [param("tab", Kind::Enum(&["All", "Open", "Closed"]), false)];
    let item = [
        param("id", Kind::SafeUint, true),
        param("offset", Kind::SafeInt, true),
        param("preview", Kind::Bool, false),
        param("mode", Kind::Enum(&["Read", "Edit"]), false),
    ];
    let admin = [
        param("section", Kind::Text, true),
        param("role", Kind::Enum(&["Guest", "Staff"]), false),
    ];
    let route = |name, pattern, params| Route {
        name,
        pattern,
        params,
        places: &[Place::Main],
        contexts: &[],
        default_context: None,
        outlets: &[],
        parent: (name != "home").then_some("home"),
        presentation: Presentation::Column,
    };
    let rows = [
        route("home", "/", &home),
        route("item", "/items/:id/:offset", &item),
        route("admin", "/admin/:section", &admin),
        route("login", "/login", &[]),
    ];
    let routes = Routes::new(&rows).unwrap();
    let redirects = [Redirect {
        from_pattern: "/legacy/:oldId",
        to_route: "item",
        param_map: &[("id", "oldId"), ("offset", "oldId")],
        status: 308,
    }];
    RedirectTable::new(&routes, &redirects)
        .unwrap()
        .resolve(raw)
}

#[test]
fn browser_urls_keep_pluses_distinct_from_encoded_spaces() {
    let mut spec = rich_codec_spec();
    spec.routes[0].types.remove("tab").unwrap();
    let raw = "/?tab=a+b%2Bc%20d";
    let result = eval_js_codec(&emit_codec(&spec), &[(raw, true), (raw, false)]);
    assert_eq!(result[0]["url"], "/?tab=a%2Bb%2Bc%20d");
    assert_eq!(result[1]["url"], result[0]["url"]);
}

fn eval_js_codec(codec_js: &str, cases: &[(&str, bool)]) -> Vec<serde_json::Value> {
    let script = format!(
        r#"{codec_js}
const cases = {cases_json};
const out = cases.map(([raw, ext]) => {{
  try {{
    const d = routeURL(raw, ext);
    return {{ ok: true, route: d.row.name, url: d.url, fragment: d.fragment, redirected: !!d.redirected, status: d.status ?? null, params: d.params }};
  }} catch (e) {{
    return {{ ok: false, reason: e.reason, detail: e.detail }};
  }}
}});
console.log(JSON.stringify(out));
"#,
        cases_json = serde_json::to_string(cases).unwrap(),
    );
    let output = crate::tests::bun::run(&script);
    assert!(
        output.status.success(),
        "bun failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("json output from bun")
}

#[test]
fn compiled_codec_matches_location_for_fragments_typed_params_scoped_queries_and_redirects() {
    let spec = rich_codec_spec();
    assert!(spec.has_typed_params());
    assert!(spec.has_route_scoped_queries());
    let js = emit_codec(&spec);

    let cases: Vec<(&str, bool)> = vec![
        ("/#top", false),
        ("/# a\tb\nc \"<>`café ", false),
        ("/items/42/-7?preview=true&mode=Edit#sec-1", false),
        ("/items/0/0", false),
        ("/items/9007199254740991/-9007199254740991", false),
        ("/items/9007199254740992/0", false),
        ("/items/42/-0", false),
        ("/items/01/0", false),
        ("/items/42/1?preview=yes", false),
        ("/items/42/1?mode=invalid", false),
        ("/?tab=Open", false),
        ("/?tab=open", false),
        ("/?tab=bad", false),
        ("/items/1/2?tab=Open", false),
        ("/items/1/2?tab=Open", true),
        ("/legacy/99?mode=Read#jump", false),
        ("/legacy/notanumber", false),
        ("/admin/users?role=Staff#row-1", false),
    ];

    let js_results = eval_js_codec(&js, &cases);
    for ((raw, ext), js_res) in cases.iter().zip(&js_results) {
        // External entry ignores the home query on the item route.
        let input = if *ext {
            exact_location::web_entry_query(raw, |k| matches!(k, "preview" | "mode")).unwrap()
        } else {
            raw.to_string()
        };
        match resolve_rich_url(&input) {
            Ok(expected) => {
                assert_eq!(js_res["ok"], json!(true), "raw={raw} ext={ext}: {js_res}");
                assert_eq!(
                    js_res["route"],
                    expected.location.destination().route(),
                    "raw={raw}"
                );
                let (url, fragment) = expected.url.split_once('#').unwrap_or((&expected.url, ""));
                assert_eq!(js_res["url"], url, "raw={raw}");
                assert_eq!(js_res["fragment"], fragment, "raw={raw}");
                assert_eq!(
                    js_res["redirected"],
                    json!(expected.redirected),
                    "raw={raw}"
                );
                assert_eq!(js_res["status"], json!(expected.status), "raw={raw}");
            }
            Err(why) => {
                assert_eq!(
                    js_res["ok"],
                    json!(false),
                    "raw={raw} ext={ext} expected Rust Err({why}), got JS {js_res}"
                );
                assert_eq!(js_res["reason"], json!(why.reason), "raw={raw}");
            }
        }
    }
}

#[test]
fn seeded_compiled_route_codec_refuses_type_drift() {
    let spec = rich_codec_spec();
    let js = emit_codec(&spec);
    let bad_uint = js.replace("||Number(v)>9007199254740991", "");
    assert_ne!(bad_uint, js);
    let out = eval_js_codec(&bad_uint, &[("/items/9007199254740992/0", false)]);
    assert_eq!(out[0]["ok"], json!(true));
    assert_eq!(
        resolve_rich_url("/items/9007199254740992/0")
            .unwrap_err()
            .reason,
        exact_location::Reason::Type
    );
}

#[test]
fn guarded_literal_routes_only_encode_a_declared_next_query() {
    for (query, expected) in [
        ("", "/"),
        (r#" ?next: string = """#, "/?next=%2Fadmin%23top"),
    ] {
        let source = format!(
            r#"routes nav:
  home "/"{query}:
    admin "/admin":
      when allowed else redirect home
component App:
  state allowed = false
  view:
    text top(nav).name
"#
        );
        let compiled = contract::compile(&source).unwrap();
        let plan = Plan::new(&compiled);
        let js = emit_for_plan(&plan);
        assert_eq!(js.contains("const urlEncode="), !query.is_empty());
        assert_eq!(prelude_encodes(&plan), !query.is_empty());
        let guards = emit_guards(&plan, &crate::active::reached(&plan)).unwrap();
        assert_eq!(guards.contains("urlEncode("), !query.is_empty());
        let script = format!(
            r#"{js}
let s0 = false;
{guards}
const page = routeURL('/admin#top');
if (routeAdmit(page).url !== '{expected}') throw Error('redirect');
s0 = true;
if (routeAdmit(page) !== page) throw Error('admit');
"#
        );
        let result = crate::tests::bun::run(&script);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

#[test]
fn compiled_plan_codec_and_session_verbs_execute_typed_params_redirects_guards_reset_and_replace() {
    let src = r#"
enum SortOrder = Relevance | Newest

routes nav:
  notes "/" NotesList:
    newNote "/notes/new" modal NewNote
    note "/notes/:id: uint" ?edit: bool = false & sort: SortOrder = Relevance & rev: string = "" identity NoteDetail:
      when signedIn && !locked else redirect login
  login "/login" ?next: string = "" Login
  redirect "/n/:id: uint" -> note status = 301
  notfound NotFound

component App:
  state signedIn = true
  state locked = false
  action openNote(n: number):
    nav = push(nav, path("note", n))
  action swapNote(n: number):
    nav = replace(nav, path("note", n))
  action signOut:
    signedIn = false
    nav = reset(nav, "/login")
  view:
    main:
      outlet

component NotesList:
  view:
    text "Notes"

component NewNote:
  view:
    text "New"

component NoteDetail:
  props:
    id: number
    edit: bool
    sort: string
    rev: string
  view:
    text `${id}`

component Login:
  view:
    text "Login"

component NotFound:
  view:
    text "404"
"#;

    let compiled = contract::compile(src).expect("declarative routes compile");
    let plan = Plan::new(&compiled);
    let spec = CodecSpec::from_plan(&plan);
    assert!(spec.has_typed_params());
    assert!(spec.has_route_scoped_queries());
    assert_eq!(spec.redirects.len(), 1);
    assert_eq!(plan.route_guards.len(), 1);
    assert_eq!(spec.identity_queries, vec!["rev".to_string()]);

    let codec_js = emit_for_plan(&plan);
    let reached = crate::active::reached(&plan);
    let guards_js = emit_guards(&plan, &reached).expect("emit_guards");
    let signed_in_idx = plan
        .slots
        .iter()
        .position(|s| plan.str(s.name) == "signedIn")
        .expect("signedIn slot") as u32;
    let signed_in_var = reached
        .iter()
        .position(|id| *id == signed_in_idx)
        .expect("signedIn in reached slots");

    let locked_idx = plan
        .slots
        .iter()
        .position(|s| plan.str(s.name) == "locked")
        .expect("locked slot") as u32;
    let locked_var = reached
        .iter()
        .position(|id| *id == locked_idx)
        .expect("locked in reached slots");

    // 1. Verify routeURL stays 100% pure over (Table, URL), while routeAdmit enforces
    //    compiled compound predicate bytecode (`signedIn and not locked`) after slot declarations
    //    with `?next=` forwarding.
    let guard_script = format!(
        r#"{codec_js}
let s{signed_in_var} = false;
let s{locked_var} = false;
{guards_js}
const pureWhenSignedOut = routeURL('/notes/42#sec');
const blocked = routeAdmit(routeURL('/notes/42#sec'));
const blockedRedir = routeAdmit(routeURL('/n/42#sec'));
s{signed_in_var} = true;
s{locked_var} = true;
const blockedLocked = routeAdmit(routeURL('/notes/42#sec'));
s{locked_var} = false;
const allowed = routeAdmit(routeURL('/notes/42?edit=true&sort=Newest&rev=v1#sec'));
const literalNew = routeAdmit(routeURL('/notes/new'));
const redirAllowed = routeAdmit(routeURL('/n/42#sec'));
let badOverflow = null;
try {{ routeURL('/notes/9007199254740992'); }} catch (e) {{ badOverflow = e.reason; }}
let badEnum = null;
try {{ routeURL('/notes/42?sort=Invalid'); }} catch (e) {{ badEnum = e.reason; }}
console.log(JSON.stringify({{
  pureWhenSignedOut: {{ route: pureWhenSignedOut.row.name, url: pureWhenSignedOut.url, fragment: pureWhenSignedOut.fragment }},
  blocked: {{ route: blocked.row.name, url: blocked.url, redirected: !!blocked.redirected, status: blocked.status, fragment: blocked.fragment }},
  blockedLocked: {{ route: blockedLocked.row.name, url: blockedLocked.url, redirected: !!blockedLocked.redirected }},
  blockedRedir: {{ route: blockedRedir.row.name, url: blockedRedir.url, redirected: !!blockedRedir.redirected }},
  allowed: {{ route: allowed.row.name, url: allowed.url, redirected: !!allowed.redirected, fragment: allowed.fragment }},
  literalNew: {{ route: literalNew.row.name, url: literalNew.url }},
  redirAllowed: {{ route: redirAllowed.row.name, url: redirAllowed.url, redirected: !!redirAllowed.redirected, status: redirAllowed.status, fragment: redirAllowed.fragment }},
  badOverflow,
  badEnum,
}}));
"#
    );
    let output = crate::tests::bun::run(&guard_script);
    assert!(
        output.status.success(),
        "bun failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let res: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(res["pureWhenSignedOut"]["route"], "note");
    assert_eq!(res["pureWhenSignedOut"]["url"], "/notes/42");
    assert_eq!(res["blocked"]["route"], "login");
    assert_eq!(res["blocked"]["url"], "/login?next=%2Fnotes%2F42%23sec");
    assert_eq!(res["blocked"]["redirected"], true);
    assert_eq!(res["blocked"]["fragment"], "");
    assert_eq!(res["blockedLocked"]["route"], "login");
    assert_eq!(
        res["blockedLocked"]["url"],
        "/login?next=%2Fnotes%2F42%23sec"
    );
    assert_eq!(res["blockedLocked"]["redirected"], true);
    assert_eq!(res["blockedRedir"]["route"], "login");
    assert_eq!(res["allowed"]["route"], "note");
    assert_eq!(res["allowed"]["fragment"], "sec");
    assert_eq!(res["literalNew"]["route"], "newNote");
    assert_eq!(res["redirAllowed"]["route"], "note");
    assert_eq!(res["redirAllowed"]["url"], "/notes/42");
    assert_eq!(res["redirAllowed"]["redirected"], true);
    assert_eq!(res["redirAllowed"]["status"], 301);
    assert_eq!(res["redirAllowed"]["fragment"], "sec");
    assert_eq!(res["badOverflow"], "Type");
    assert_eq!(res["badEnum"], "Type");

    // 2. Verify emitted routeMove entity-aware `replace` (VisitId minted on path or identity-query
    //    change, preserved on ordinary query/fragment update) and `reset` (clears stacks and mints
    //    strictly fresh VisitIds above prior `next`).
    let session_js = crate::routes::session(&plan, true, false, false, (false, false)).unwrap();
    // Extract routeMove & helpers by running in a tiny stubbed environment.
    let session_script = format!(
        r#"((pathname) => {{
{codec_js}
const r = {{ isConnected: false, querySelector: () => null,
  set textContent(text) {{ throw Error('session refused the initial URL: '+text); }}
}};
globalThis.navigation = {{
  currentEntry: {{ key: 'k0', index: 0, getState: () => ({{}}) }},
  entries: () => [],
  updateCurrentEntry() {{}},
  addEventListener() {{}},
}};
const location = {{ pathname, search: '', hash: '', origin: 'http://localhost' }};
const history = {{ pushState() {{}}, replaceState() {{}} }};
const addEventListener = () => {{}};
const routeRetire = () => {{}};
const turn = fn => fn();
{session_js}
let s{signed_in_var} = false;
let s{locked_var} = false;
{guards_js}
routeGuardEnforce();
if(pathname==='/notes/1'){{
  if(routeTop()[1]!=='login'||routeTop()[2]!=='/login?next=%2Fnotes%2F1')
    throw Error('signed-out initial URL did not redirect: '+JSON.stringify(routeTop()));
  return;
}}
if(routeTop()[1]!=='notes')throw Error('a guarded detail prevented opening the root');
if(routeMove('open',nav,'/notes/1').stack.at(-1)[1]!=='login')throw Error('signed-out visit admitted');
s{signed_in_var} = true;
let st = routeMove('open', nav, '/notes/1?edit=false&rev=a#h1');
const v1 = st.stack.at(-1)[0];
const frag1 = st.stack.at(-1)[5];
// Ordinary query + fragment update keeps VisitId!
st = routeMove('replace', st, '/notes/1?edit=true&rev=a#h2');
const v1Same = st.stack.at(-1)[0];
const frag2 = st.stack.at(-1)[5];
// Identity query change mints fresh VisitId at same depth!
const depthBefore = st.stack.length;
st = routeMove('replace', st, '/notes/1?edit=true&rev=b');
const v1NewRev = st.stack.at(-1)[0];
const depthAfterRev = st.stack.length;
// Path param change mints fresh VisitId at same depth!
st = routeMove('replace', st, '/notes/2?edit=true&rev=b');
const v2 = st.stack.at(-1)[0];
const depthAfterPath = st.stack.length;
// Reset discards stack and mints strictly fresh VisitId above prior next!
const nextBeforeReset = st.next;
st = routeMove('reset', st, '/login');
const vReset = st.stack.at(-1)[0];
console.log(JSON.stringify({{ v1, frag1, v1Same, frag2, v1NewRev, v2, depthBefore, depthAfterRev, depthAfterPath, nextBeforeReset, vReset, resetLen: st.stack.length }}));
}})
"#
    );
    let session_script =
        format!("const openSession = {session_script}; openSession('/notes/1'); openSession('/');");
    let out2 = crate::tests::bun::run(&session_script);
    assert!(
        out2.status.success(),
        "bun session failed: {}{}",
        String::from_utf8_lossy(&out2.stdout),
        String::from_utf8_lossy(&out2.stderr)
    );
    let sres: serde_json::Value = serde_json::from_slice(&out2.stdout).unwrap();
    assert_eq!(sres["frag1"], "h1");
    assert_eq!(
        sres["v1Same"], sres["v1"],
        "ordinary query/fragment replace must keep VisitId"
    );
    assert_eq!(sres["frag2"], "h2");
    assert!(
        sres["v1NewRev"].as_u64().unwrap() > sres["v1"].as_u64().unwrap(),
        "identity query replace must mint fresh VisitId: {sres}"
    );
    assert_eq!(sres["depthAfterRev"], sres["depthBefore"]);
    assert!(
        sres["v2"].as_u64().unwrap() > sres["v1NewRev"].as_u64().unwrap(),
        "path param replace must mint fresh VisitId: {sres}"
    );
    assert_eq!(sres["depthAfterPath"], sres["depthBefore"]);
    assert!(
        sres["vReset"].as_u64().unwrap() >= sres["nextBeforeReset"].as_u64().unwrap(),
        "reset must mint VisitId >= prior next: {sres}"
    );
    assert_eq!(sres["resetLen"], 1);
}

#[test]
fn tabs_without_query_keys_encode_just_the_checked_context() {
    let source = include_str!("../tests/workloads/routes.contract");
    let single = contract::compile(source).unwrap();
    let sole = CodecSpec::from_plan(&Plan::new(&single));
    let source = source.replace("  notfound", "    saved \"/saved\"\n  notfound");
    let compiled = contract::compile(&source).unwrap();
    let plan = Plan::new(&compiled);
    let spec = CodecSpec::from_plan(&plan);
    let cases = [
        ("/items/7", false),
        ("/items/7?_context=%2F", false),
        ("/items/7?_context=%2Fother#part", false),
        ("/items/7?extra=1&_context=%2Fother", true),
        ("/items/7?extra=1", false),
        ("/items/7?id=8", false),
        ("/items/7?_context=%2F&_context=%2Fother", false),
        ("/items/7?_context=%2Fitems%2F1", false),
        ("/saved?_context=%2Fother", false),
        ("/saved?_context=%2F", false),
        ("/other?_context=%2F", false),
    ];
    for opening in [false, true] {
        let js = emit(&spec, opening);
        let decoded = eval_js_codec(&js, &cases);
        assert_eq!(decoded[0]["url"], "/items/7");
        assert_eq!(decoded[1]["url"], decoded[0]["url"]);
        assert_eq!(decoded[2]["url"], "/items/7?_context=%2Fother");
        assert_eq!(decoded[3]["url"], decoded[2]["url"]);
        if !opening {
            assert_eq!(decoded[2]["fragment"], "part");
        }
        assert_eq!(decoded[4]["reason"], "UnknownParameter");
        assert_eq!(decoded[5]["reason"], "Duplicate");
        assert_eq!(decoded[6]["reason"], "Duplicate");
        assert_eq!(decoded[7]["reason"], "Placement");
        assert_eq!(decoded[8]["url"], "/saved");
        assert_eq!(decoded[9]["url"], "/saved?_context=%2F");
        assert_eq!(decoded[10]["reason"], "Placement");
        assert_eq!(js.matches(r#"["home","other"]"#).count(), 1);
        assert!(emit(&sole, opening).contains(r#""contexts":["home","other"]"#));
        let mut detached = spec.clone();
        detached
            .routes
            .iter_mut()
            .find(|r| r.name == "saved")
            .unwrap()
            .parent = None;
        let entry = eval_js_codec(&emit(&detached, opening), &[cases[8]]);
        assert_eq!(entry[0]["url"], "/saved?_context=%2Fother");
        assert!(!js.contains("const qPairs="));
    }
}

#[test]
fn cross_host_rust_and_emitted_js_agree_on_contexts_redirects_fragments_and_types() {
    let source = r#"routes nav
  tab home "/"
    product "/product/:id: uint" ?variant: string = ""
  tab search "/search" ?q: string = ""
  redirect "/p/:id: uint" -> product

component App
  view
    text top(nav).url
"#;
    let compiled = contract::compile(source).expect("compile shop-like routes");
    let plan = Plan::new(&compiled);
    let codec_js = emit_for_plan(&plan);
    let cases = [
        "/product/42",
        "/product/42?_context=%2F",
        "/product/42?_context=%2Fsearch",
        "/product/42?_context=%2Fsearch%3Fq%3Dchair&variant=oak#specs",
        "/p/42?_context=%2Fsearch#top",
        "/product/01",
        "/p/01",
        "/product/42?_context=%2Fproduct%2F1",
    ];
    let script = format!(
        r#"{codec_js}
const cases = {cases_json};
const out = cases.map(raw => {{
  try {{
    const d = routeURL(raw);
    return {{ ok: d.url + (d.fragment ? '#' + d.fragment : '') }};
  }} catch (e) {{
    return {{ err: e.reason || String(e) }};
  }}
}});
console.log(JSON.stringify(out));
"#,
        cases_json = serde_json::to_string(&cases).unwrap()
    );
    let out = crate::tests::bun::run(&script);
    assert!(
        out.status.success(),
        "bun difftest failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let js_results: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
    for (raw, js_res) in cases.iter().zip(&js_results) {
        let rust_res = crate::routes::address(&plan, raw);
        match (rust_res, js_res.get("ok").and_then(|v| v.as_str())) {
            (Ok(rust_url), Some(js_url)) => {
                assert_eq!(rust_url, js_url, "Rust vs JS mismatch on {raw}");
            }
            (Err(rust_err), None) => {
                let js_reason = js_res.get("err").and_then(|v| v.as_str()).unwrap_or("");
                assert!(
                    rust_err.starts_with(js_reason),
                    "Rust vs JS error reason mismatch on {raw}: rust={rust_err:?}, js={js_reason:?}"
                );
            }
            (rust_res, js_ok) => {
                panic!(
                    "Rust vs JS outcome mismatch on {raw}: rust={rust_res:?}, js={js_ok:?} ({js_res})"
                );
            }
        }
    }
    // Verify routes.json includes static redirect rows.
    let (_, routes_json_bytes, _) = crate::routes::documents(&plan, false).expect("documents");
    let routes_json: Vec<serde_json::Value> = serde_json::from_slice(&routes_json_bytes).unwrap();
    assert!(
        routes_json
            .iter()
            .any(|row| row["pattern"] == "/p/:id" && row["redirect"] == "/product/:id"),
        "routes.json must include static redirect rows: {routes_json:?}"
    );
}

#[test]
fn guarded_tab_selection_uses_the_writes_of_the_same_turn() {
    check_guarded_tabs(
        r#"routes nav:
  tab home "/"
  tab other "/other":
    when allowed else redirect home

component App:
  state allowed = false
  action visit:
    allowed = true
    nav = select(nav, "other")
  view:
    button top(nav).name press=visit
"#,
        &[
            ("/", false),
            ("/", true),
            ("/other", false),
            ("/other", true),
        ],
        r#"function expectTab(name, url) {
  routeGuardEnforce();
  const top = routeTop();
  if (nav.tab !== name || top[1] !== name || top[2] !== url)
    throw Error('expected ' + name + ' from ' + pathname + ', got ' + JSON.stringify(top));
}
expectTab('home', '/');
// A transactional action stages its slot writes until the body returns.
edits.push([0, grant]);
nav = routeMove('select', nav, 'other');
for (const [, value] of edits) s0 = value;
if (grant) expectTab('other', '/other');
else expectTab('home', '/');
"#,
    );
}

#[test]
fn guard_redirect_prunes_the_tab_it_leaves_before_the_next_selection() {
    check_guarded_tabs(
        r#"routes nav:
  tab home "/"
  tab library "/library":
    details "/library/details":
      when allowed else redirect home
    shelf "/library/shelf":
      item "/library/shelf/item":
        when allowed else redirect home
        preview "/library/shelf/item/preview"

component App:
  state allowed = true
  action visit:
    nav = select(nav, "library")
  view:
    button top(nav).name press=visit
"#,
        &[
            ("/library/details", true),
            ("/library/shelf/item/preview", true),
        ],
        r#"s0 = grant;
routeGuardEnforce();
const deep = pathname.endsWith('/preview');
const expected = deep ? '/library/shelf' : '/library';
const before = nav;
const keep = deep ? 2 : 1;
const lastAllowed = before.stack[keep - 1];
if (routeTop()[2] !== pathname || lastAllowed[2] !== expected) throw Error('wrong initial stack');
s0 = false;
routeGuardEnforce();
if (nav.tab !== 'home' || routeTop()[2] !== '/') throw Error('missed redirect');
if (before.stack.length !== (deep ? 4 : 2)) throw Error('changed previous navigation snapshot');
const retained = routeTab(nav.tabs, 'library')[1];
if (retained.length !== keep || retained.some((entry, i) => entry !== before.stack[i])) throw Error('stale library history');
nav = routeMove('select', nav, 'library');
routeGuardEnforce();
if (routeTop() !== lastAllowed || routeTop()[2] !== expected) throw Error('lost first selection');
"#,
    );
}

fn check_guarded_tabs(source: &str, cases: &[(&str, bool)], check: &str) {
    let cases = serde_json::to_string(cases).unwrap();
    let compiled = contract::compile(source).unwrap();
    let mut script = String::new();
    for development in [true, false] {
        let mut plan = Plan::new(&compiled);
        plan.facts.development = development;
        let reached = crate::active::reached(&plan);
        assert_eq!(reached.len(), 1);
        assert_eq!(plan.str(plan.slots[reached[0] as usize].name), "allowed");
        let codec = emit_for_plan(&plan);
        let session = crate::routes::session(&plan, false, false, false, (false, false)).unwrap();
        let guards = emit_guards(&plan, &reached).unwrap();
        script.push_str(&format!(
            r#"for (const [pathname, grant] of {cases}) (() => {{
const location = {{pathname, search: '', hash: '', origin: 'http://localhost'}};
const history = {{state: null}}, addEventListener = () => {{}};
const BroadcastChannel = null, localStorage = null, sessionStorage = null;
const r = {{set textContent(text) {{ throw Error('initial URL refused: ' + text); }} }};
{codec}
{session}
let s0 = false;
const edits = [];
{guards}
{check}
}})();
"#
        ));
    }
    let output = crate::tests::bun::run(&script);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn web_session_boots_without_navigation_api_and_fences_reload_after_reset() {
    let source = r#"routes nav
  notes "/" NotesList
    note "/notes/:id: uint" NoteDetail
      when signedIn else redirect login
  login "/login" ?next: string = "" Login

component App
  state signedIn = true
  action openNote(id: number)
    nav = push(nav, path("note", id))
  action signOut
    signedIn = false
    nav = reset(nav, "/login")
  view
    main
      outlet

component NotesList
  view
    text "Notes"

component NoteDetail
  props
    id: number
  view
    text `Note ${id}`

component Login
  props
    next: string
  view
    text "Login"
"#;
    let compiled = contract::compile(source).expect("compile");
    let plan = Plan::new(&compiled);
    let codec_js = emit_for_plan(&plan);
    let session_js = crate::routes::session(&plan, false, false, false, (false, false)).unwrap();
    let script = format!(
        r#"(() => {{
// Simulate a browser/WebView with NO `window.navigation` API!
const store = new Map();
globalThis.sessionStorage = {{ getItem: k => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)) }};
let hState = null;
globalThis.location = {{ pathname: '/', search: '', hash: '', href: 'https://example.test/' }};
globalThis.history = {{ get state() {{ return hState; }}, pushState(s, _, u) {{ hState = s; }}, replaceState(s, _, u) {{ hState = s; }} }};
globalThis.document = {{ activeElement: null }};
globalThis.addEventListener = () => {{}};
globalThis.crypto = {{ randomUUID: () => 'u1' }};
const r = {{ textContent: '', dataset: {{}} }};
const routeRetire = () => {{}};
const routeAdmit = d => d;
const turn = fn => fn();
{codec_js}
{session_js}
// Boot succeeded without ReferenceError! Now push, capture history state, then reset!
nav = routeMove('push', nav, '/notes/7');
stamp('/notes/7', true);
const savedBeforeReset = structuredClone(hState);
const visitBeforeReset = nav.stack.at(-1)[0];
const genBefore = routeAuthGen;
nav = routeMove('reset', nav, '/login');
const genAfter = routeAuthGen;
// Simulate a cold reload whose history.state still carries the pre-reset authGen.
let adoptedStaleVisit = null;
(() => {{
  hState = savedBeforeReset;
  globalThis.location = {{ pathname: '/notes/7', search: '', hash: '', href: 'https://example.test/notes/7' }};
  {session_js}
  adoptedStaleVisit = nav.stack.at(-1)[0] === visitBeforeReset;
}})();
console.log(JSON.stringify({{
  bootUrl: nav.stack.at(-1)[2],
  genBefore,
  genAfter,
  savedAuthGen: savedBeforeReset?.authGen,
  adoptedStaleVisit,
  globalNavUntouched: typeof globalThis.navigation === 'undefined',
}}));
}})();"#,
    );
    let out = crate::tests::bun::run(&script);
    assert!(
        out.status.success(),
        "bun fallback test failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let res: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(res["bootUrl"], "/login");
    assert_eq!(res["genBefore"], "0");
    let gen_after: u64 = res["genAfter"]
        .as_str()
        .expect("genAfter string")
        .parse()
        .expect("genAfter numeric");
    assert!(
        gen_after > 0,
        "expected monotonic authGen > 0, got {gen_after}"
    );
    assert_eq!(res["savedAuthGen"], "0");
    assert_eq!(res["adoptedStaleVisit"], false);
    assert_eq!(res["globalNavUntouched"], true);
}

#[test]
fn numbered_queries_preserve_values_and_keep_other_names_closed() {
    let mut spec = rich_codec_spec();
    spec.shared_queries.push("tag".into());
    spec.numbered_queries.push("tag".into());
    let js = emit_codec(&spec);
    let cases = [
        ("/?tag-327=%26&tag-1=one", true),
        ("/?tag-1=one", false),
        ("/?tag-01=bad&tag-0=bad&other-1=bad", true),
        ("/?tag-any=bad", false),
        ("/?tag-2=a&tag-2=b", false),
    ];
    let result = eval_js_codec(&js, &cases);
    assert_eq!(result[0]["url"], "/?tag-1=one&tag-327=%26");
    assert_eq!(result[1]["url"], "/?tag-1=one");
    assert_eq!(result[2]["url"], "/");
    assert_eq!(result[3]["ok"], false);
    assert_eq!(result[4]["ok"], false);
}

#[test]
fn reserved_literal_refuses_a_captured_destination_with_the_same_path() {
    let compiled = contract::compile(
        r#"routes nav:
  home "/"
    create "/items/new"
    item "/items/:id"
component App:
  view:
    text top(nav).name
"#,
    )
    .unwrap();
    let mut plan = Plan::new(&compiled);
    read_options(&mut plan, &json!({"web_routes":{"reserved_literals":true}})).unwrap();
    let mut js = emit_for_plan(&plan);
    js.push_str(
        r#"
const item=routeRows.find(row=>row.name==='item');
if(routeURL('/items/%6Eew').row.name!=='create')throw Error('lost literal');
if(routeURL(routePathname(item,{id:'newer'})).row!==item)throw Error('lost capture');
let refused;
try{routePathname(item,{id:'new'});}catch(error){refused=error;}
if(refused?.reason!=='UnknownRoute'||refused.detail!=='item')throw Error('shadowed destination');
"#,
    );
    let output = crate::tests::bun::run(&js);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn reserved_literal_precedence_is_opt_in_and_both_codecs_agree_on_back() {
    let compiled = contract::compile(
        r#"routes nav:
  home "/"
    create "/items/new"
    item "/items/:id"
      edit "/items/:id/edit"
component App:
  view:
    text top(nav).name
"#,
    )
    .unwrap();

    // Without web_routes.reserved_literals, literal-over-capture overlap is refused.
    let plain_plan = Plan::new(&compiled);
    let plain_params = super::super::location_params(&plain_plan);
    let plain_rows = super::super::location_rows(&plain_plan, &plain_params);
    assert!(exact_location::Routes::new(&plain_rows).is_err());
    assert!(!CodecSpec::from_plan(&plain_plan).reserve_literals);
    assert!(!emit_for_plan(&plain_plan).contains("reservedPaths"));

    // With web_routes.reserved_literals enabled, literal wins its exact URL, shadowed capture
    // cannot generate that URL, and both Rust and browser codecs agree on Back (omitting the
    // shadowed ancestor for /items/new/edit while keeping it for /items/newer/edit).
    let mut plan = Plan::new(&compiled);
    read_options(&mut plan, &json!({"web_routes":{"reserved_literals":true}})).unwrap();
    assert!(CodecSpec::from_plan(&plan).reserve_literals);
    let params = super::super::location_params(&plan);
    let rows = super::super::location_rows(&plan, &params);
    let table = exact_location::Routes::with_reserved_literals(&rows).unwrap();

    assert_eq!(
        table.open("/items/new").unwrap().destination().route(),
        "create"
    );
    assert_eq!(
        table.open("/items/newer").unwrap().destination().route(),
        "item"
    );
    let shadowed = [(
        "id".to_owned(),
        exact_location::Parameter::Text("new".to_owned()),
    )]
    .into();
    let refusal = table.destination("item", shadowed).unwrap_err();
    assert_eq!(refusal.reason, exact_location::Reason::UnknownRoute);
    assert_eq!(refusal.detail, "item");

    let rust_chain = |url: &str| -> Vec<(String, String)> {
        let loc = table.open(url).unwrap();
        table
            .declared_chain(&loc)
            .unwrap()
            .into_iter()
            .map(|d| {
                let route = d.route().to_owned();
                let step = table.location(d, None, BTreeMap::new()).unwrap();
                (route, table.url(&step).unwrap())
            })
            .collect()
    };
    let rust_shadowed_back = rust_chain("/items/new/edit");
    let rust_normal_back = rust_chain("/items/newer/edit");
    assert_eq!(
        rust_shadowed_back,
        vec![
            ("home".into(), "/".into()),
            ("edit".into(), "/items/new/edit".into()),
        ]
    );
    assert_eq!(
        rust_normal_back,
        vec![
            ("home".into(), "/".into()),
            ("item".into(), "/items/newer".into()),
            ("edit".into(), "/items/newer/edit".into()),
        ]
    );

    let mut js = emit_for_plan(&plan);
    js.push('\n');
    js.push_str(include_str!("route-ancestor.js"));
    js.push_str(
        r#"
function browserChain(raw) {
  const d = routeURL(raw);
  const chain = [[d.row.name, d.url]];
  for (let row = routeRows[d.row.parent]; row; row = routeRows[row.parent]) {
    const anc = routeAncestor(row, d.params);
    if (anc) chain.push([anc.row.name, anc.url]);
  }
  return chain.reverse();
}
if (routeURL('/items/new').row.name !== 'create') throw Error('literal did not win');
const item = routeRows.find(r => r.name === 'item');
let refused;
try { routePathname(item, { id: 'new' }); } catch (e) { refused = e; }
if (refused?.reason !== 'UnknownRoute' || refused.detail !== 'item') throw Error('shadowed capture allowed');
console.log(JSON.stringify({
  shadowed: browserChain('/items/new/edit'),
  normal: browserChain('/items/newer/edit'),
}));
"#,
    );
    let output = crate::tests::bun::run(&js);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: Json = serde_json::from_slice(&output.stdout).unwrap();
    let to_pairs = |key: &str| -> Vec<(String, String)> {
        parsed[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (e[0].as_str().unwrap().into(), e[1].as_str().unwrap().into()))
            .collect()
    };
    assert_eq!(to_pairs("shadowed"), rust_shadowed_back);
    assert_eq!(to_pairs("normal"), rust_normal_back);
}

#[test]
fn a_tabbed_reserved_literal_opens_directly_and_a_free_capture_round_trips() {
    let compiled = contract::compile(
        r#"routes nav:
  tab home "/"
  tab shop "/shop":
    bookmarks "/shop/bookmarks"
    category "/shop/:category"
component App:
  view:
    text top(nav).name
"#,
    )
    .unwrap();
    let mut plan = Plan::new(&compiled);
    read_options(&mut plan, &json!({"web_routes":{"reserved_literals":true}})).unwrap();
    let literal = "/shop/bookmarks";
    let capture = "/shop/figures";
    let other_tab = "/shop/figures?_context=%2F";
    let links = [literal, capture, other_tab];
    for url in links {
        assert_eq!(crate::routes::href(&plan, url).unwrap(), url);
    }
    assert_eq!(
        crate::routes::hint_routes(&plan, links.map(String::from).into()),
        Ok(["bookmarks".to_owned(), "category".to_owned()].into())
    );
    assert_eq!(
        crate::routes::href(&plan, "/shop/figures?_context=%2Fshop").unwrap(),
        capture
    );
    assert!(crate::routes::href(&plan, "/shop/figures?_context=%2Fshop%2Fbookmarks").is_err());
    let mut js = emit_for_plan(&plan);
    js.push_str(
        r#"
const category=routeRows.find(row=>row.name==='category');
if(routeURL('/shop/bookmarks').row.name!=='bookmarks')throw Error('lost literal');
const figures=routePathname(category,{category:'figures'});
if(figures!=='/shop/figures'||routeURL(figures).row!==category)throw Error('lost capture');
let refused;
try{routePathname(category,{category:'bookmarks'});}catch(error){refused=error;}
if(refused?.reason!=='UnknownRoute'||refused.detail!=='category')throw Error('shadowed destination');
"#,
    );
    let output = crate::tests::bun::run(&js);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
