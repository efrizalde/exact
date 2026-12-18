use super::*;

#[test]
fn seeded_scroller_mount_template_rejects_an_absent_or_duplicate_part() {
    let source = include_str!("mutation-dom.js");
    let part = "/*control.mount*/";
    let values = [("mount", "routeScrollAdd(node);")];
    assert!(crate::control_emission::parts(source, &values).is_ok());
    for seed in ["".into(), part.repeat(2)] {
        let changed = source.replace(part, &seed);
        let refusal = crate::control_emission::parts(&changed, &values).unwrap_err();
        assert!(refusal.contains(part), "{refusal}");
    }
}

#[test]
fn seeded_only_a_single_permanent_scroller_can_stop_at_the_first_match() {
    let source = include_str!("../tests/workloads/routes.contract");
    let scroll = "      scroll height=80\n        text \"Title\"\n";
    for (extra, single) in [
        (scroll.to_owned(), true),
        (scroll.repeat(2), false),
        (
            "      for n in range(8) key=n\n        scroll height=80\n          text `${n}`\n"
                .into(),
            false,
        ),
        (
            "      if count == 0\n        scroll height=80\n          text \"Child\"\n".into(),
            false,
        ),
    ] {
        let page = crate::expr_tests::build(&format!("{source}{extra}")).unwrap();
        assert_eq!(page.contains("recentPush?.visit===id"), single, "{extra}");
        assert!(
            !page.contains("old.focusVisit===fields.focusVisit"),
            "{extra}"
        );
        assert_eq!(
            page.contains("routeScrollRestore(true,true);"),
            single,
            "{extra}"
        );
        if single {
            assert!(!page.contains("node.scrollLeft=0;node.scrollTop=0;"));
        }
        // A recorded visible owner receives its saved pair without first
        // scrolling to the origin. Missing records still reset the sole owner.
        for step in [
            "nodes:routeScrollers().map(n=>",
            "let [owner]=routeScrollers();",
            "if(routeShown(node)){if(owner===node)owner=null;node.scrollLeft=x;",
            "if(owner)owner.scrollTop=owner.scrollLeft=0;",
        ] {
            assert_eq!(page.contains(step), single, "{extra}: {step}");
        }
        assert_eq!(
            page.contains("r.querySelector(routeScrollQuery)"),
            single,
            "{extra}"
        );
        assert_eq!(
            page.contains("r.querySelectorAll(routeScrollQuery)"),
            !single,
            "{extra}"
        );
    }
}

#[test]
fn seeded_navigation_hooks_refuse_missing_and_duplicate_anchors() {
    let original = include_str!("route-links.js");
    for anchor in [
        "/*action*/",
        "/*owner*/",
        "/*listener*/",
        "/*startup*/",
        "/*fragment*/\n",
    ] {
        assert_route_hook_seeds(original, anchor, &[(anchor, "")]);
    }
}

fn assert_route_hook_seeds(source: &str, anchor: &str, hooks: &[(&str, &str)]) {
    assert!(checked_route_hooks(source.into(), hooks).is_ok());
    for replacement in [String::new(), anchor.repeat(2)] {
        let changed = source.replace(anchor, &replacement);
        let refusal = checked_route_hooks(changed, hooks).unwrap_err();
        assert!(refusal.contains(&format!("{anchor:?}")), "{refusal}");
        eprintln!("{refusal}");
    }
}
#[test]
fn seeded_shared_route_hooks_refuse_missing_and_duplicate_anchors() {
    let session = include_str!("route-session.js");
    for anchor in ["/*route.path*/", "/*route.valid*/", "/*route.ancestor*/"] {
        assert_route_hook_seeds(session, anchor, &[(anchor, "")]);
    }
    let valid = "/*route.valid*/";
    assert_route_hook_seeds(include_str!("region-capture.js"), valid, &[(valid, "")]);
}

#[test]
fn seeded_plain_heading_hooks_refuse_missing_and_duplicate_anchors() {
    let plan =
        contract::compile(include_str!("../../apps/web-fixture/routes/app.contract")).unwrap();
    let plan = Plan::new(&plan);
    let retained = crate::route_scroll::enabled(&plan);
    let kinds = scroll_kinds(&plan);
    let source =
        scroll_session(&plan, &kinds, retained, true, false, false, (false, false)).unwrap();
    let emitted = session(&plan, false, false, false, (false, false)).unwrap();
    assert!(emitted.contains("function routeHeading(node)"));
    for &(anchor, _) in PLAIN_HEADING {
        assert_route_hook_seeds(&source, anchor, PLAIN_HEADING);
    }
    assert_route_hook_seeds(&source, HEADING_CHILD, &[(HEADING_CHILD, "")]);
}
#[test]
fn routed_helpers_hold_their_raw_and_brotli_ceilings() {
    use std::io::Write;
    let links = contract::compile(include_str!(
        "../../apps/web-fixture/routes/links/app.contract"
    ))
    .unwrap();
    let navigate = contract::compile(include_str!(
        "../../apps/web-fixture/routes/navigate/app.contract"
    ))
    .unwrap();
    let (links, navigate) = (Plan::new(&links), Plan::new(&navigate));
    let view = crate::resource::children(&links, None, None, &mut Census::default()).unwrap();
    let ink = view
        .split_once("((v)=>{if(v==='inherit')")
        .map(|(_, tail)| {
            [
                "((v)=>{if(v==='inherit')",
                tail.split_once("})(").unwrap().0,
                "})",
            ]
            .concat()
        })
        .unwrap_or_default();
    let links_script = navigation_helpers(&links, false, false, false, false, false).unwrap();
    let navigate_script = navigation_helpers(&navigate, false, false, false, false, false).unwrap();
    let helpers = [
        ("routed_link_ink", ink),
        ("routed_link_input", links_script),
        ("navigate_input", navigate_script),
        (
            "navigate_attachment",
            crate::active::events::runtime(&navigate, false),
        ),
        ("routed_href", include_str!("route-href.js").into()),
        (
            "fragment_href",
            crate::sanitize::fragment_href_runtime_js(&[]),
        ),
    ];
    let limits: toml::Value = crate::recorded::ratchets();
    let mut failures = vec![];
    for (name, source) in helpers {
        let mut compressed = vec![];
        {
            let mut encoder = brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22);
            encoder.write_all(source.as_bytes()).unwrap();
        }
        println!(
            "HELPER_BYTES {name} {}/{} raw/Brotli",
            source.len(),
            compressed.len()
        );
        for (key, size) in [("raw", source.len()), ("brotli", compressed.len())] {
            let limit = limits[name][key].as_integer().unwrap() as usize;
            let accepts = |size| size <= limit;
            if !accepts(size) {
                failures.push(format!("{name}.{key}: {size}/{limit}"));
            }
            assert!(!accepts(limit + 1), "growth seed");
            assert!(accepts(0), "shrinkage");
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn seeded_instance_commit_requires_one_patch() {
    let commit = "patch(r,prepared);";
    let wire = |tail| kept::wire(tail, commit, true);
    let runtime = include_str!("mutation.js");
    let wired = wire(runtime.into()).unwrap();
    assert!(wired.contains("patch(r,prepared);keptFinish();"));
    for seed in [String::new(), commit.repeat(2)] {
        let error = wire(runtime.replace(commit, &seed)).unwrap_err();
        assert!(error.contains(commit), "{error}");
    }
}

#[test]
fn seeded_initializer_hooks_refuse_missing_and_duplicate_anchors() {
    for own in [false, true] {
        let runtime = select_template(include_str!("route-instances.js"), "mixed-kept", own);
        let runtime = select_template(&runtime, "owner-kept", own);
        for (from, to) in [
            (
                "function routeLocal(slot,key){",
                "function routeLocal(slot,key,init){",
            ),
            ("{value:read()[slot]}", "{value:init?init():read()[slot]}"),
        ] {
            assert_route_hook_seeds(&runtime, from, &[(from, to)]);
        }
    }
}

#[test]
fn seeded_fallback_root_hook_refuses_missing_and_duplicate_anchors() {
    let anchor = "/*fallback.root*/";
    for expanded in [false, true] {
        let source = select_template(include_str!("route-session.js"), "fallback", true);
        let source = select_template(&source, "tabs", expanded);
        assert_route_hook_seeds(&source, anchor, &[(anchor, "routeRows[0]")]);
    }
}

#[test]
fn fragment_link_tracks_page_failure_messages() {
    let compiled = contract::compile(
        r#"component App:
  resource feed = read(cursor)
    pages cursor: string
    next page => some(page)
    limit 3
    as shape string
  derive message = match failureMore(feed) { case some(f) => f.message, case none => "" }
  derive status = failedMore(feed)
  view:
    text message
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    assert!(fragment_link(&plan, plan.derives[0].body));
    assert!(!fragment_link(&plan, plan.derives[1].body));
}

#[test]
fn seeded_fragment_href_hook_refuses_missing_and_duplicate_names() {
    let source = include_str!("route-href.js");
    let anchor = "function routeHref(";
    assert!(fragment_href(source).is_ok());
    for replacement in [String::new(), anchor.repeat(2)] {
        assert!(fragment_href(&source.replace(anchor, &replacement)).is_err());
    }
}

#[test]
fn seeded_route_frame_requires_one_node() {
    let source = "key:'n7'+k,attrs:{";
    assert!(route_frame(source.into(), 7).is_ok());
    assert!(route_frame(String::new(), 7).is_err());
    assert!(route_frame(source.repeat(2), 7).is_err());
}

#[test]
fn a_key_reading_only_an_outer_item_does_not_select_the_framed_heading_walk() {
    let plan = contract::compile(
        r#"routes nav
  home "/"
    detail "/detail"
component App
  state count = 0
  action open
    nav = push(nav, "/detail")
  action follow(url: string)
    nav = go(nav, url)
  view
    column navigationKey=`${top(nav).id}` navigate=follow
      button press=open
        text `${count}`
      for visit in stack(nav) key=visit.id
        for item in [1] key=item
          column navigationKey=`${visit.id}`
            text `${item}`
"#,
    )
    .unwrap();
    let plan = Plan::new(&plan);
    assert!(!plan.nodes.iter().any(|node| entry_frame(&plan, &node)));
    let script = session(&plan, false, false, false, (false, false)).unwrap();
    assert!(
        script.contains("function routeHeading(node)"),
        "plain heading walk"
    );
    assert!(
        script.contains("r.querySelector(`[data-k$="),
        "keyed arrival pane"
    );
}

#[test]
fn visit_params_follow_the_published_continuation() {
    let source = include_str!("../tests/routes/cold-visit-reload.contract");
    let compiled = contract::compile(source).unwrap();
    let mut plan = Plan::new(&compiled);
    assert!(crate::regions::eligible(&plan) && crate::regions::can_defer(&plan));
    fn emits_params(plan: &Plan<'_>, deferred: bool, continuation: bool) -> bool {
        session(plan, deferred, continuation, false, (false, false))
            .unwrap()
            .contains("const mint=(row,url,params")
    }
    assert!(!emits_params(&plan, false, false), "full entry");
    assert!(emits_params(&plan, true, true), "published continuation");
    plan.facts.development = true;
    assert!(!emits_params(&plan, false, false), "development entry");
    let forced = source
        .replace(
            "  view:\n",
            "  action pushDetail:\n    nav = push(nav, \"/detail\")\n  view:\n",
        )
        .replace(
            "      if top(nav).name == \"other\":",
            "      button press=pushDetail:\n        text \"Push detail\"\n      if top(nav).name == \"other\":",
        );
    let compiled = contract::compile(&forced).unwrap();
    let plan = Plan::new(&compiled);
    assert!(crate::regions::eligible(&plan) && !crate::regions::can_defer(&plan));
    assert!(!emits_params(&plan, true, false), "inline fallback");
    assert!(emits_params(&plan, true, true), "forced continuation");
}

#[test]
fn a_live_single_stack_uses_the_open_branch_only_for_open() {
    let compiled = contract::compile(include_str!(
        "../../apps/web-fixture/routes/links/app.contract"
    ))
    .unwrap();
    let mut plan = Plan::new(&compiled);
    let guard = "op==='open'||!stack.length";
    assert!(!session(&plan, false, false, false, (false, false))
        .unwrap()
        .contains(guard));
    plan.facts.development = true;
    assert!(session(&plan, false, false, false, (false, false))
        .unwrap()
        .contains(guard));
}

fn sized_routes_contract(count: usize) -> String {
    assert!(count >= 4);
    let mut routes = String::from(
        "routes nav\n  home \"/\" render=build\n  item \"/items/:id\" render=request\n  about \"/about\" render=build\n",
    );
    for i in 0..(count - 3) {
        routes.push_str(&format!("  extra{i} \"/extra/{i}\" render=build\n"));
    }
    let mut arms = String::from(
        r#"component App
  state count = 0
  action increment
    count = count + 1
  view
    column
      if top(nav).name == "home"
        link href=path("item", "one") testId="open"
          text "Open item"
      if top(nav).name == "item"
        text "Item" testId="item"
        link href=path("about") testId="about-link"
          text "About"
      if top(nav).name == "about"
        text "About" testId="about"
        link href=path("item", "one") testId="item-link"
          text "Item"
        link href=path("extra0") testId="extra-link"
          text "Extra"
      if top(nav).name == "extra0"
        text "Extra 0" testId="extra"
        link href=path("item", "one") testId="extra-item"
          text "Item"
"#,
    );
    for i in 1..(count - 3) {
        arms.push_str(&format!(
            "      if top(nav).name == \"extra{i}\"\n        text \"Extra {i}\"\n"
        ));
    }
    arms.push_str(
        "      button press=increment testId=\"increment\"\n        text count.toString() testId=\"count\"\n",
    );
    format!("{routes}\n{arms}")
}

/// Verifies per-press router tab lookup is O(1) in route count across 8, 64, and 512 routes
/// with zero linear `Array.prototype.find` scans, and multi-route publishing splits cleanly.
#[test]
fn route_tab_lookup_is_constant_time_and_multi_route_publishes() {
    let manifest = r#"{"name":"Scale","app":{"id":"dev.exact.fixture.scale","name":"Scale"}}"#;
    let count = 8usize;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.json"), manifest).unwrap();
    std::fs::write(
        dir.path().join("app.contract"),
        sized_routes_contract(count),
    )
    .unwrap();
    let out = dir.path().join("site");
    let built = crate::build_with_cold_entries(
        &crate::Build {
            app: dir.path().into(),
            out: out.clone(),
            development: false,
            fragment: None,
        },
        crate::ColdEntries::CompareDeferred,
    );
    assert_eq!(built.exit_code, 0, "count={count}: {:?}", built.findings);
    let templates = built.result["regions"]["templates"]
        .as_object()
        .expect("split templates");
    assert_eq!(templates.len(), count);

    // Verify O(1) tab lookup across 8, 64, and 512 routes using the actual route-session.js source.
    let session_src = include_str!("route-session.js");
    let tab_block = session_src
        .strip_prefix("/*tabs{*/")
        .and_then(|rest| rest.split_once("/*}else{*/"))
        .map(|(yes, _)| yes)
        .expect("route-session.js tabs block");
    assert!(
        tab_block.contains("routeTabIndex") && tab_block.contains("routeTab("),
        "route-session.js must define indexed O(1) tab lookup"
    );
    assert!(
        !session_src.contains("this.tabs.find("),
        "routeShape must not linearly scan this.tabs on every stack read/write"
    );
    let probe = format!(
        r#"
const origFind = Array.prototype.find;
let findCalls = 0;
Array.prototype.find = function(...args) {{ findCalls++; return origFind.apply(this, args); }};
function testSize(n) {{
  const routeRows = Array.from({{length: n}}, (_, i) => ({{ name: 'tab' + i, parts: ['tab' + i], parent: null, notfound: false }}));
  {tab_block}
  const tabs = routeRows.map((r, i) => [r.name, [[i, r.name, '/' + r.name, r.name, [], '']]]);
  const nav = routeShape({{ tabs, tab: 'tab' + (n - 1), next: n }});
  findCalls = 0;
  for (let iter = 0; iter < 50; iter++) {{
    const target = 'tab' + ((iter * 17) % n);
    nav.tab = target;
    const top = nav.stack.at(-1);
    if (top[1] !== target) throw Error('mismatch ' + top[1] + ' vs ' + target);
    const chosen = routeTab(nav.tabs, target);
    if (chosen[0] !== target) throw Error('select mismatch');
  }}
  return findCalls;
}}
const counts = [8, 64, 512].map(testSize);
console.log(JSON.stringify(counts));
if (counts.some(c => c !== 0)) process.exit(1);
"#
    );
    let output = std::process::Command::new("bun")
        .args(["-e", &probe])
        .output()
        .expect("run bun O(1) tab lookup check");
    assert!(
        output.status.success(),
        "O(1) tab lookup failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn check_route_source_contract(
    src_root: &std::path::Path,
    repo_root: &std::path::Path,
    extra_text: Option<&str>,
) -> Vec<String> {
    let mut violations = Vec::new();
    let forbidden_tokens = ["precommitHandler", "NavigationPrecommitController"];
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e, "rs" | "js" | "mjs"))
            {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(src_root, &mut files);
    for file in files {
        if file.file_name().and_then(|n| n.to_str()) == Some("routes_tests.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        for token in forbidden_tokens {
            if text.contains(token) {
                violations.push(format!("{}: contains forbidden `{token}`", file.display()));
            }
        }
    }
    if let Some(extra) = extra_text {
        for token in forbidden_tokens {
            if extra.contains(token) {
                violations.push(format!("seeded: contains forbidden `{token}`"));
            }
        }
    }
    let routes_rs = std::fs::read_to_string(src_root.join("routes.rs")).unwrap();
    if routes_rs.contains("exact_route::canonical") {
        violations.push("web/src/routes.rs: still uses exact_route::canonical".into());
    }
    for retired in [
        "web/src/route-url.js",
        "host/web-js/router.js",
        "host/web/navigation/routes.js",
    ] {
        if repo_root.join(retired).exists() {
            violations.push(format!("retired legacy file still exists: {retired}"));
        }
    }
    violations
}

/// Source-contract test (LLP 1212 D4):
/// - zero `precommitHandler` / `NavigationPrecommitController` references in `web/src/`
/// - zero `exact_route::canonical` in `web/src/routes.rs`
/// - `web/src/route-url.js`, `host/web-js/router.js`, and `host/web/navigation/routes.js` deleted
#[test]
fn seeded_route_source_contract_forbids_precommit_and_legacy_routers() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let src_root = manifest_dir.join("src");
    let repo_root = manifest_dir.parent().unwrap();
    let violations = check_route_source_contract(&src_root, repo_root, None);
    assert!(
        violations.is_empty(),
        "route source contract violated:\n{}",
        violations.join("\n")
    );
    // Seeded failures: injecting precommitHandler or NavigationPrecommitController must be caught.
    for seed in [
        "event.intercept({async precommitHandler(c){}})",
        "typeof NavigationPrecommitController==='function'",
    ] {
        let seeded = check_route_source_contract(&src_root, repo_root, Some(seed));
        assert!(
            !seeded.is_empty(),
            "contract check must refuse seeded `{seed}`"
        );
    }
}

#[test]
fn search_param_lowering_preserves_embedded_question_and_equals() {
    let source = "routes nav\n  home \"/\"\ncomponent App\n  view\n    text searchParam(top(nav), \"next\")\n";
    let compiled = contract::compile(source).unwrap();
    let plan = Plan::new(&compiled);
    let mut stack = vec!["routeTop()".to_string(), "\"next\"".to_string()];
    let emitted = call(&plan, exact_plan::Stdlib::SearchParam, &mut stack).unwrap();
    let probe = format!(
        "const routeTop=()=>[0,0,'/new?next=a+b%2Bc?d=e&next=later#end'];if({emitted}!=='a b+c?d=e')throw Error('query');"
    );
    assert!(crate::tests::bun::run(&probe).status.success());
    let session_js = include_str!("route-session.js");
    assert!(
        session_js.contains("const routeQ=(u,k)=>{const q=u.indexOf('?');"),
        "routeQ must use indexOf('?')"
    );
}

/// `routeAncestor` validates synthesized ancestor URLs against `routeURL` so literal sibling
/// routes shadowing a parameterized parent are never fabricated on the stack, embedded `routeArrive`
/// respects host top-layer `dialog:modal` overlays, and `queueHover` ignores touch pointer taps
/// (LLP 1245 Wave 3).
#[test]
fn route_ancestor_and_modal_arrival_guards_are_present_in_templates() {
    let session_js = session_template().unwrap();
    assert!(
        session_js.contains("routeURL(url).row!==row"),
        "routeAncestor must skip shadowed parameterized ancestors"
    );
    let hover_js = include_str!("hover.js");
    assert!(
        hover_js.contains("event.pointerType==='touch'"),
        "queueHover must guard against spurious touch hover transitions"
    );
    let modules_rs = include_str!("modules.rs");
    assert!(
        modules_rs.contains("$modReady.then(h=>h?.command(ext,op,args),()=>{{}})"),
        "moduleCommand must attach a rejection handler to $modReady"
    );
    let routes_rs = include_str!("routes.rs");
    assert!(
        routes_rs.contains("document.querySelector?.('dialog:modal')&&!r.closest?.('dialog:modal')"),
        "embedded routeArrive must check host top-layer dialog:modal before focusing background pane"
    );
}
