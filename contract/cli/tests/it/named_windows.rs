//! LLP 1030.004 D1: a literal `target` is HTML's (empty, or one of its four
//! keywords in any case) or a window's name. A name that starts with `_` and
//! is not a keyword, and `window-<n>`, the agent's label for a window without
//! a name, are refused. D2: the page's `name` is the window's from the first
//! settle, and a window opened at a route launches rooted there.
use crate::exact_runner::time::{launching_with, Launch};
use crate::exact_runner::{DataError, DataSource, Kernel, Runner, Value};
use exact_engine_api::Engine;

struct NoData;
impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        panic!("host fact reached data: {source}")
    }
}

fn boot(source: &str, launch: Launch, location: &str) -> Runner<NoData> {
    let plan = contract::bake(contract::compile(source).unwrap(), NoData).unwrap();
    launching_with(launch, || {
        Runner::boot(
            plan,
            NoData,
            Kernel::with_monospace(),
            Default::default(),
            location,
        )
    })
    .unwrap()
}

fn text(r: &Runner<NoData>, id: &str) -> String {
    let key = r.kernel().find_by_test_id(id)[0];
    let node = r.kernel().node_by_key(key).unwrap();
    node.props
        .str(exact_kernel_style::PropId::Text)
        .unwrap_or("")
        .to_string()
}

fn named(name: Option<&str>, rooted: bool) -> Launch {
    Launch {
        window_name: name.map(String::from),
        rooted,
        ..Launch::NONE
    }
}

#[test]
fn a_target_is_a_keyword_or_a_window_name() {
    let compile = |t: &str| {
        contract::compile(&format!(
            "component A\n  view\n    link href=\"/x\" target=\"{t}\"\n      text \"x\"\n"
        ))
    };
    for t in [
        "",
        "_blank",
        "_self",
        "_parent",
        "_top",
        "_BLANK",
        "_Self",
        "compose",
        "settings",
        "main",
        "Window-2",
        "window-",
        "window-a",
        "inspector_2",
    ] {
        compile(t).unwrap_or_else(|e| panic!("{t:?}: {e}"));
    }
    for t in ["_foo", "_", "_blanks", "window-2", "window-10"] {
        let e = compile(t).expect_err(t).to_string();
        assert!(
            e.contains("`target` accepts") && e.contains(&format!("given \"{t}\"")),
            "{t:?}: {e}"
        );
    }
}

/// A bound `target` is resolved at the press, so the compiler does not check it.
#[test]
fn a_bound_target_compiles() {
    contract::compile(
        "component A\n  state t = \"_foo\"\n  view\n    link href=\"/x\" target=t\n      text \"x\"\n",
    )
    .unwrap();
}

/// `name` is `main` unless the host names the window, and a task gated on
/// it is armed, or not, from the boot.
#[test]
fn the_pages_name_is_the_windows_from_the_first_settle() {
    const APP: &str = "type Page = {\n  name: string,\n}\ncomponent App:\n  state n = 0\n  resource page = exactPage() as shape Page\n  task poll when page.name == \"main\":\n    every(1000, step)\n  action step:\n    n = n + 1\n  view:\n    text page.name testId=\"name\"\n";
    let main = boot(APP, Launch::NONE, "/");
    assert_eq!(text(&main, "name"), "main");
    assert_eq!(main.timer_due_ms(), Some(1000.0));
    let compose = boot(APP, named(Some("compose"), false), "/");
    assert_eq!(text(&compose, "name"), "compose");
    assert_eq!(compose.timer_due_ms(), None);
    assert_eq!(text(&boot(APP, named(Some(""), false), "/"), "name"), "");
}

const ROUTES: &str = "routes nav\n  tab inbox \"/\"\n    message \"/m/:id\"\n    compose \"/compose\"\n  tab settings \"/settings\"\n    pane \"/settings/:pane\"\ncomponent App\n  action follow(url: string)\n    nav = go(nav, url)\n  action pick(tab: string)\n    nav = select(nav, tab)\n  action pop\n    nav = back(nav)\n  view\n    main navigationKey=`${top(nav).id}` navigate=follow\n      text `${nav.tab} ${stack(nav).map(e => e.name).join(\",\")}` testId=\"where\"\n";

/// A rooted launch shows its screen alone; a link pushes above it, Back
/// returns to it, `select` seeds another tab, and a retarget from elsewhere
/// makes another screen the only visit.
#[test]
fn a_window_opened_at_a_route_is_rooted_there() {
    let mut r = boot(ROUTES, named(Some("compose"), true), "/compose");
    assert_eq!(text(&r, "where"), "inbox compose");
    r.act("follow", vec![Value::str("/m/4")]).unwrap();
    assert_eq!(text(&r, "where"), "inbox compose,message");
    r.act("pop", vec![]).unwrap();
    assert_eq!(text(&r, "where"), "inbox compose");
    r.act("pop", vec![]).unwrap();
    assert_eq!(text(&r, "where"), "inbox compose", "no Back from the root");
    r.act("pick", vec![Value::str("settings")]).unwrap();
    assert_eq!(text(&r, "where"), "settings settings");
    r.act("pick", vec![Value::str("inbox")]).unwrap();
    assert_eq!(text(&r, "where"), "inbox compose");
    assert!(r.host_root("/settings/general").unwrap().is_some());
    assert_eq!(text(&r, "where"), "settings pane");
    assert!(r.host_root("/nowhere").unwrap().is_none());
    assert_eq!(r.journal().filter(|l| l.contains("host root")).count(), 1);
    // The same location unrooted is the whole app there.
    let whole = boot(ROUTES, named(Some("compose"), false), "/compose");
    assert_eq!(text(&whole, "where"), "inbox inbox,compose");
}

/// A dev reload carries a rooted window's router, a stack that starts at
/// its screen and only the tabs it selected, and launches rooted again
/// when the table no longer fits it.
#[test]
fn a_rooted_router_survives_a_reload() {
    let mut r = boot(ROUTES, named(Some("compose"), true), "/compose");
    r.act("follow", vec![Value::str("/m/4")]).unwrap();
    let carried = r.carry();
    let reload = |source: &str, rooted: bool| {
        let plan = contract::bake(contract::compile(source).unwrap(), NoData).unwrap();
        let next = launching_with(named(Some("compose"), rooted), || {
            Runner::boot_carrying(
                plan,
                NoData,
                Kernel::with_monospace(),
                &carried,
                Default::default(),
                "/compose",
            )
        })
        .unwrap();
        let turns = next.engine.turns(0);
        assert_eq!(turns.len(), 1, "no intermediate launch at /compose");
        assert_eq!(turns[0].url, "/m/4");
        next
    };
    let kept = reload(ROUTES, true);
    assert_eq!(text(&kept, "where"), "inbox compose,message");
    assert_eq!(kept.engine.committed_router(), carried.router);
    // Unrooted, the same value is no router this table makes: launched again at its top.
    assert_eq!(text(&reload(ROUTES, false), "where"), "inbox inbox,message");
    let renamed = ROUTES.replace("message \"/m/:id\"", "letter \"/m/:id\"");
    assert_eq!(text(&reload(&renamed, true), "where"), "inbox letter");
    let changed_root = ROUTES.replace("compose \"/compose\"", "draft \"/compose\"");
    assert_eq!(text(&reload(&changed_root, true), "where"), "inbox message");
    let changed_param = ROUTES.replace(":id", ":number");
    let rebound = reload(&changed_param, true);
    assert_eq!(text(&rebound, "where"), "inbox compose,message");
    let router = rebound.engine.committed_router().unwrap();
    assert_eq!(exact_route::top(&router).unwrap().params["number"], "4");
}

#[test]
fn retargeting_replaces_the_root_with_a_fresh_visit_in_the_snapshot() {
    let mut r = boot(ROUTES, named(Some("compose"), true), "/compose");
    let first = r.engine.committed_router().unwrap();
    let visit = exact_route::top(&first).unwrap().id;
    let snapshot = r.engine.style_snapshot().unwrap();
    assert_eq!(snapshot.visit_location(visit).as_deref(), Some("/compose"));

    r.host_root("/settings/general").unwrap().unwrap();
    let snapshot = r.engine.style_snapshot().unwrap();
    assert_eq!(snapshot.visit_location(visit), None);
    assert_eq!(
        snapshot.visit_location(first.next).as_deref(),
        Some("/settings/general")
    );
}
