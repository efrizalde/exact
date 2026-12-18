//! The data split's acceptance check (LLP 1191 D2.3), run on `apps/notes`, the routed fixture
//! and a routed app that only reads data, with the seeds it refuses.
use crate::census::{Census, PublicationWork};
use crate::{build_for, drawing, Build, ColdEntries, Envelope};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const NOTES: &str = "apps/notes";
const ROUTED: &str = "apps/web-fixture/routes";
const READ: &str = "web/tests/route-loading/read-routes";
const STACK_ROUTES: &str = "web/tests/route-loading/stack-routes";

fn publish(app: &str, cold: ColdEntries, work: PublicationWork) -> (Envelope, tempfile::TempDir) {
    publish_at(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(app),
        cold,
        work,
    )
}

fn publish_at(
    app: &Path,
    cold: ColdEntries,
    work: PublicationWork,
) -> (Envelope, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let mut census = Census::default();
    census.publication_work = std::rc::Rc::new(work);
    let app = app.display().to_string();
    let build = Build {
        app: PathBuf::from(&app),
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    };
    let result = build_for(
        &build,
        None,
        cold,
        drawing::Transport::Worker,
        crate::Measure::RawOnly,
        &mut census,
    );
    assert_eq!(result.exit_code, 0, "{app}: {:?}", result.findings);
    (result, temp)
}

fn base64url(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

/// Each inline script a document runs or reads as its import map, with its attributes.
fn inline_scripts(html: &str) -> Vec<(&str, &str)> {
    let mut scripts = Vec::new();
    let mut rest = html;
    while let Some(open) = rest.find("<script") {
        let tag_end = open + rest[open..].find('>').unwrap();
        let close = tag_end + rest[tag_end..].find("</script>").unwrap();
        let attributes = &rest[open + "<script".len()..tag_end];
        if !attributes.contains("src=") {
            scripts.push((attributes, &rest[tag_end + 1..close]));
        }
        rest = &rest[close..];
    }
    scripts
}

/// Each `eval` or `Function` named as code: an identifier that a call or `new` follows.
fn evaluations(source: &str) -> usize {
    ["eval", "Function"]
        .iter()
        .map(|name| {
            source
                .match_indices(name)
                .filter(|(at, _)| {
                    let before = source[..*at].chars().next_back();
                    let after = source[at + name.len()..].trim_start();
                    !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.')
                        && after.starts_with('(')
                })
                .count()
        })
        .sum()
}

/// The shared library the runtime declares: the body of `regionLibrary`, without its return.
fn library_of(runtime: &str) -> Option<&str> {
    let start = runtime.find("function regionLibrary($c){")? + "function regionLibrary($c){".len();
    let end = runtime[start..].find("const regionLoaded=")? + start;
    let body = runtime[start..end].strip_suffix('}')?;
    Some(&body[..body.rfind("return{")?])
}

/// The top-level statements of an activation body.
fn statements(body: &str) -> Vec<String> {
    let module = format!("export default function(regionScript){{{body}}}");
    super::super::data_library::statement_texts(&module).unwrap()
}

/// `text` with each read through a handle written back as the plain name it replaced:
/// `(0,$c.f)` and a property `f:$c.f` as `f`, and `$c.x` as `x`.
fn unhandled(text: &str) -> String {
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut text = text.to_owned();
    for handle in ["$c.", "$l.", "$a."] {
        // Each name read through the handle, as `(before, name, after)` offsets.
        let reads = |text: &str| -> Vec<(usize, usize, usize)> {
            let mut found = vec![];
            let mut from = 0;
            while let Some(at) = text[from..].find(handle) {
                let start = from + at + handle.len();
                let end = start + text[start..].find(|c: char| !ident(c)).unwrap_or(0);
                found.push((from + at, start, end));
                from = end.max(start);
            }
            found
        };
        for (at, start, end) in reads(&text).into_iter().rev() {
            let name = text[start..end].to_owned();
            let next = text[end..].chars().next();
            if text[..at].ends_with("(0,") && next == Some(')') {
                text.replace_range(at - 3..=end, &name);
            } else if text[..at].ends_with(&format!("{name}:"))
                && !text[..at - name.len() - 1].ends_with(ident)
                && matches!(next, Some(',' | '}'))
            {
                text.replace_range(at - 1..end, "");
            } else {
                text.replace_range(at..start, "");
            }
        }
    }
    text
}

#[derive(Debug, Default)]
struct Reading {
    documents: usize,
    modules: usize,
    /// The routes whose module holds their view.
    views: BTreeSet<String>,
}

/// Every failure of a publication against the data split's claims, in one pass.
fn data_split_failures(result: &Envelope, out: &Path) -> Result<Reading, Vec<String>> {
    let mut failures = Vec::new();
    let regions = &result.result["regions"];
    if regions["data"] != Value::Bool(true) {
        return Err(vec![format!("the data split did not apply: {regions}")]);
    }
    let read = |url: &str| std::fs::read(out.join(url.trim_start_matches('/'))).unwrap();
    let continuation = regions["continuation"].as_str().unwrap();
    let templates: BTreeMap<String, String> =
        serde_json::from_value(regions["templates"].clone()).unwrap();
    let mut modules: BTreeSet<&str> = templates.values().map(String::as_str).collect();
    modules.insert(continuation);
    let mut smallest = usize::MAX;
    for url in &modules {
        let bytes = read(url);
        let name = url.trim_start_matches("/regions/").trim_end_matches(".js");
        if base64url(&bytes) != name {
            failures.push(format!("{url} names a module with a different digest"));
        }
        let source = String::from_utf8(bytes).unwrap();
        if evaluations(&source) != 0 {
            failures.push(format!("{url} evaluates text"));
        }
        if *url != continuation {
            smallest = smallest.min(source.len());
        }
    }
    // The runtime names each route's module first, as the host reads it.
    let runtime = String::from_utf8(read(continuation)).unwrap();
    // It holds the code every route shares, and no route module repeats it.
    match library_of(&runtime) {
        None => failures.push("the runtime holds no shared library".into()),
        Some(library) => {
            let shared: Vec<String> = statements(library)
                .into_iter()
                .filter(|statement| statement.len() >= 64)
                .collect();
            for url in templates.values() {
                let module = String::from_utf8(read(url)).unwrap();
                if !module.starts_with("export default function(regionScript,regionLibrary){") {
                    failures.push(format!("{url} does not receive the shared library"));
                }
                if shared
                    .iter()
                    .any(|s| module.contains(s.as_str()) || module.contains(&unhandled(s)))
                {
                    failures.push(format!("{url} repeats the shared runtime"));
                }
            }
        }
    }
    let paths = runtime
        .strip_prefix("const regionPaths=")
        .and_then(|rest| {
            serde_json::Deserializer::from_str(rest)
                .into_iter::<BTreeMap<String, String>>()
                .next()?
                .ok()
        })
        .unwrap_or_default();
    let named: BTreeMap<_, _> = paths
        .iter()
        .map(|(route, path)| (route.clone(), format!("/{path}")))
        .collect();
    if named != templates {
        failures.push(format!(
            "the runtime names {named:?}, the envelope {templates:?}"
        ));
    }
    let entries = regions["entries"].as_object().unwrap();
    for (file, entry) in entries {
        let html = String::from_utf8(read(file)).unwrap();
        let scripts = inline_scripts(&html);
        let maps: Vec<_> = scripts
            .iter()
            .filter(|(attributes, _)| attributes.contains("importmap"))
            .collect();
        if maps.len() != 1 {
            failures.push(format!("{file} has {} import maps", maps.len()));
            continue;
        }
        let map: Value = serde_json::from_str(maps[0].1).unwrap();
        for url in &modules {
            let digest = url.trim_start_matches("/regions/").trim_end_matches(".js");
            if map["integrity"][*url] != Value::String(format!("sha256-{digest}")) {
                failures.push(format!("{file} omits integrity for {url}"));
            }
        }
        if entry["template"] != Value::String(templates[entry["route"].as_str().unwrap()].clone()) {
            failures.push(format!("{file} names another route's module"));
        }
        let boot = format!("import({:?})", continuation.trim_start_matches('/'));
        // The least a document's activation can be: the runtime and its route's module.
        let activation = runtime.len() + smallest;
        if !scripts.iter().any(|(_, body)| body.contains(&boot)) {
            failures.push(format!("{file} has no boot that opens the runtime"));
        }
        if scripts.iter().any(|(_, body)| body.contains("beforeinput")) {
            failures.push(format!("{file} refuses text typed before activation"));
        }
        for (_, body) in &scripts {
            if body.len() * 4 > activation {
                failures.push(format!("{file} carries an activation inline"));
            }
        }
        let policy = regions["policies"][file].as_str().unwrap_or_default();
        for refused in ["'unsafe-eval'", "'unsafe-inline'", "blob:"] {
            if policy.contains(refused) {
                failures.push(format!("{file}'s policy admits {refused}"));
            }
        }
        let hashes: BTreeSet<String> = scripts
            .iter()
            .map(|(_, body)| {
                use base64::Engine;
                let digest = base64::engine::general_purpose::STANDARD
                    .encode(Sha256::digest(body.as_bytes()));
                format!("'sha256-{digest}'")
            })
            .collect();
        let named: BTreeSet<String> = policy
            .split_whitespace()
            .filter(|token| token.starts_with("'sha256-"))
            .map(|token| token.trim_end_matches(';').to_owned())
            .collect();
        if !policy.starts_with("script-src 'self' ") || named != hashes {
            failures.push(format!("{file}'s policy does not name its inline scripts"));
        }
    }
    if failures.is_empty() {
        Ok(Reading {
            documents: entries.len(),
            modules: modules.len(),
            views: super::super::data_arms::armed(&runtime),
        })
    } else {
        Err(failures)
    }
}

fn site(temp: &tempfile::TempDir) -> PathBuf {
    temp.path().join("site")
}

/// Each app's documents share authenticated modules, and each route whose view is worth a
/// fetch of its own draws it from its module, not the runtime.
#[test]
fn routed_data_apps_share_authenticated_modules() {
    for (app, documents, views) in [
        (NOTES, 3, &["note", "notes", "notfound"][..]),
        (ROUTED, 4, &["item"]),
        (READ, 4, &["item"]),
        (STACK_ROUTES, 3, &["about", "home", "item", "notfound"]),
    ] {
        let (result, temp) = publish(app, ColdEntries::Automatic, Default::default());
        let reading = data_split_failures(&result, &site(&temp))
            .unwrap_or_else(|failures| panic!("{app}: {}", failures.join("\n")));
        assert!(
            reading.documents >= documents && reading.modules >= 2,
            "{app}: {reading:?}"
        );
        let views: BTreeSet<String> = views.iter().map(|v| v.to_string()).collect();
        assert_eq!(reading.views, views, "{app}");
        println!("{app}: {reading:?}");
    }
}

/// A seed that leaves every view in the runtime is refused by the views check.
#[test]
fn the_views_check_refuses_views_left_in_the_runtime() {
    let work = PublicationWork {
        keep_data_views: true,
        ..Default::default()
    };
    let (result, temp) = publish(NOTES, ColdEntries::Automatic, work);
    let reading = data_split_failures(&result, &site(&temp)).unwrap();
    assert!(reading.views.is_empty(), "{reading:?}");
}

/// An app that only reads data is admitted by the data rule.
#[test]
fn a_routed_app_that_only_reads_is_admitted() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../")
        .join(READ)
        .join("app.contract");
    let checked = contract::compile_path_mapped_with_omissions(&path, false).unwrap();
    let plan = crate::plan::Plan::new(&checked.0);
    assert!(!plan.resources.is_empty() && plan.mutations.is_empty());
    assert!(crate::regions::data_eligible(&plan));
}

/// A publication's region envelope and every file it writes, by path.
fn published(app: &Path, work: PublicationWork) -> (serde_json::Value, BTreeMap<PathBuf, Vec<u8>>) {
    let (result, temp) = publish_at(app, ColdEntries::Automatic, work);
    let mut files = BTreeMap::new();
    let mut pending = vec![site(&temp)];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => pending.push(path),
                false => drop(files.insert(
                    path.strip_prefix(site(&temp)).unwrap().to_owned(),
                    std::fs::read(&path).unwrap(),
                )),
            }
        }
    }
    (result.result["regions"].clone(), files)
}

#[test]
fn a_read_the_route_does_not_address_keeps_every_byte() {
    // The clock reads a resource of local state; the route-requests fixture renders a route
    // per request. Neither has route-shaped data to share.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for app in ["apps/web-fixture/clock", "web/tests/route-requests"] {
        let app = root.join(app);
        let (regions, whole) = published(&app, Default::default());
        assert!(regions.is_null(), "{}: {regions}", app.display());
        let refused = PublicationWork {
            exclude_data_regions: true,
            ..Default::default()
        };
        assert!(
            published(&app, refused).1 == whole,
            "{}: bytes changed",
            app.display()
        );
        let seeded = PublicationWork {
            admit_local_reads: true,
            ..Default::default()
        };
        assert!(
            published(&app, seeded).0["data"] == true,
            "{}: the seed that admits every read was not refused",
            app.display()
        );
    }
}

/// One authored route publishes no split, whatever documents its declared entries add: its
/// bytes are those of a publication the data rule refuses. A seed that counts documents
/// splits it and is refused. The stack view's `notfound` route is the compiler's (LLP
/// 1116.009 D2), so it adds no authored route, whether the view's screen is in the root file or
/// imported from another: a seed that counts it splits the stack view and is refused.
#[test]
fn one_authored_route_keeps_every_byte() {
    let temp = tempfile::tempdir().unwrap();
    for (name, files, seed) in [
        (
            "single",
            &[("app.contract", SINGLE)][..],
            "count_data_documents",
        ),
        (
            "stack",
            &[("app.contract", STACK)],
            "count_written_notfound",
        ),
        (
            "imported",
            &[("app.contract", IMPORTING), ("ui.contract", IMPORTED)],
            "count_written_notfound",
        ),
    ] {
        let app = temp.path().join(name);
        std::fs::create_dir(&app).unwrap();
        std::fs::write(
            app.join("app.json"),
            r#"{"name":"Single","app":{"id":"dev.exact.web.single","name":"Single"},"web_entries":["/?q=a","/?q=b"]}"#,
        )
        .unwrap();
        for (file, contract) in files {
            std::fs::write(app.join(file), contract).unwrap();
        }
        let bytes = |work| published(&app, work);
        let (regions, published) = bytes(Default::default());
        assert!(regions.is_null(), "{name}: {regions}");
        assert!(published.len() >= 4, "{name}: {:?}", published.keys());
        let refused = PublicationWork {
            exclude_data_regions: true,
            ..Default::default()
        };
        assert!(
            bytes(refused).1 == published,
            "{name}: one route's bytes changed"
        );
        let seeded = PublicationWork {
            count_data_documents: seed == "count_data_documents",
            count_written_notfound: seed == "count_written_notfound",
            ..Default::default()
        };
        let (regions, split) = bytes(seeded);
        assert!(
            regions["data"] == true && split != published,
            "{name}: the seed {seed} was not refused"
        );
    }
}

const SINGLE: &str = r#"// One authored route, published for two declared queries.
routes nav:
  home "/"

type Item = {
  id: string,
  title: string,
}

source read(id: string) -> Item:
  url "https://single.example/items/{id}"

component Single:
  derive query = searchParam(top(nav), "q")
  resource item = read(query) when query != "" as shape Item else empty()
  mutation saved as shape Item refreshes item
  action save:
    send saved = read(query)
  view:
    column:
      text query testId="query"
      text item.title testId="title"
      button press=save testId="save":
        text "Save"
"#;

const STACK: &str = r#"// One authored route drawn by a stack view, which the compiler gives a not-found route.
routes nav:
  home "/"

type Item = {
  id: string,
  title: string,
}

source read(id: string) -> Item:
  url "https://single.example/items/{id}"

component Single:
  derive query = searchParam(top(nav), "q")
  resource item = read(query) when query != "" as shape Item else empty()
  mutation saved as shape Item refreshes item
  action save:
    send saved = read(query)
  action back:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` position="absolute" inset=0:
            text query testId="query"
            text item.title testId="title"
            button press=save testId="save":
              text "Save"
            button press=back testId="back":
              text "Back"
"#;

const IMPORTING: &str = r#"// One authored route drawn by a stack view whose screen is imported.
use HomeScreen from "./ui.contract"

routes nav:
  home "/"

type Item = {
  id: string,
  title: string,
}

source read(id: string) -> Item:
  url "https://single.example/items/{id}"

component Single:
  derive query = searchParam(top(nav), "q")
  resource item = read(query) when query != "" as shape Item else empty()
  mutation saved as shape Item refreshes item
  action save:
    send saved = read(query)
  action back:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` position="absolute" inset=0:
            HomeScreen(query=query)
            text item.title testId="title"
            button press=save testId="save":
              text "Save"
            button press=back testId="back":
              text "Back"
"#;

const IMPORTED: &str = r#"// The home screen's text, drawn inside the root file's stack view.
component HomeScreen
  props
    query: string
  view
    text query testId="query"
"#;

/// Admission takes whether the compiler wrote the `notfound` route from the source map alone
/// (LLP 1116.009 D2). The stack view's plan and documents, a home entry and one no route
/// matches, are held fixed while the map changes: with the stack view's own map they serve one
/// authored route and are refused; with a map that says no `notfound` was written, though the
/// entry parsed alone says one was, the compiler's `notfound` counts as authored and they
/// are admitted.
#[test]
fn admission_follows_the_maps_notfound_decision() {
    let temp = tempfile::tempdir().unwrap();
    let compile = |name: &str, contract: &str| {
        let app = temp.path().join(name);
        std::fs::create_dir(&app).unwrap();
        std::fs::write(app.join("app.contract"), contract).unwrap();
        contract::compile_path_mapped_with_omissions(&app.join("app.contract"), false).unwrap()
    };
    let (stack, written) = compile("stack", STACK);
    let (_, unwritten) = compile("single", SINGLE);
    let entry = contract_syntax::parse_source(STACK, 0).unwrap();
    assert!(contract_syntax::implicit_notfound(&entry));
    assert!(written.wrote_notfound() && !unwritten.wrote_notfound());
    let plan = crate::plan::Plan::new(&stack);
    let documents = ["/?q=a", "/nowhere"].map(|url| (url.to_owned(), String::new()));
    assert!(!super::admitted(&plan, &documents, &written));
    assert!(super::admitted(&plan, &documents, &unwritten));
}

/// The text of each file a cold `/` fetches, and of each route module by route.
fn cold_home(app: &str, work: PublicationWork) -> (String, BTreeMap<String, String>) {
    let (result, temp) = publish(app, ColdEntries::Automatic, work);
    let regions = &result.result["regions"];
    let read =
        |url: &str| std::fs::read_to_string(site(&temp).join(url.trim_start_matches('/'))).unwrap();
    let templates: BTreeMap<String, String> =
        serde_json::from_value(regions["templates"].clone()).unwrap();
    let cold = [
        read("index.html"),
        read(regions["continuation"].as_str().unwrap()),
        read(&templates["home"]),
    ];
    let modules = templates
        .iter()
        .map(|(route, path)| (route.clone(), read(path)));
    (cold.concat(), modules.collect())
}

#[test]
fn local_state_routes_leave_other_screens_out_of_the_cold_load() {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.json"),
        r#"{"app":{"id":"test.local.routes","name":"Routes"}}"#,
    )
    .unwrap();
    let mut source = String::from("routes nav:\n  home \"/\" render=client\n");
    for i in 1..8 {
        source.push_str(&format!("  page{i} \"/page{i}\" render=client\n"));
    }
    source.push_str(
        r#"component App:
  state count = 0
  action increment:
    count = count + 1
  action visit(url: string):
    nav = push(nav, url)
  view:
    main navigationKey=top(nav).id.toString() navigate=visit:
      button count.toString() press=increment
      button "Next" press=visit("/page1")
      if top(nav).name == "home":
        text "Welcome"
"#,
    );
    for i in 1..8 {
        source.push_str(&format!("      if top(nav).name == \"page{i}\":\n"));
        for row in 0..20 {
            source.push_str(&format!("        text \"Screen {i} row {row}\"\n"));
        }
    }
    std::fs::write(app.path().join("app.contract"), source).unwrap();
    let (cold, modules) = cold_home(app.path().to_str().unwrap(), Default::default());
    assert!(!cold.contains("Screen "), "home fetches another screen");
    assert!(cold.contains("routeRows"));
    for i in 1..8 {
        let module = &modules[&format!("page{i}")];
        assert!(module.contains(&format!("Screen {i} row 0")));
        assert_eq!(module.matches("Screen ").count(), 20);
        assert!(!module.contains("routeRows"), "page {i} repeats the router");
    }
}

#[test]
fn shared_start_keeps_global_reads_outside_the_loaders_scope() {
    let start = "export default function(regionScript,regionLibrary){regionModule(regionScript)}";
    let mut modules = BTreeMap::from([("home", start.to_owned()), ("item", start.to_owned())]);
    let mut library = String::new();
    super::share_start(&mut library, &mut modules).unwrap();
    assert!(library.is_empty());
    assert!(modules.values().all(|module| module == start));
}

/// A route drawn by two separate branches draws both from its module: neither is in what a
/// cold `/` fetches. A seed that moves only one arm a route selects is refused.
#[test]
fn a_route_draws_every_branch_from_its_module() {
    let markers = ["First item view", "Second item view"];
    let (cold, modules) = cold_home(READ, Default::default());
    for marker in markers {
        assert!(!cold.contains(marker), "a cold / fetches {marker:?}");
        assert!(
            modules["item"].contains(marker),
            "the item module draws {marker:?}"
        );
    }
    let seeded = PublicationWork {
        one_data_arm: true,
        ..Default::default()
    };
    let (cold, _) = cold_home(READ, seeded);
    assert!(
        markers.iter().any(|marker| cold.contains(marker)),
        "the seed that moves one arm was not refused"
    );
}

/// In a stack view the compiler gives a `notfound` screen, each authored branch stands in the
/// `else` of that screen and reads its entry one frame out (LLP 1116.009 D2). Both branches
/// of the item route still draw from its module, and neither is in what a cold `/` fetches. A
/// seed that reads the entry only from the `each` the branch stands in is refused.
#[test]
fn a_stack_route_behind_the_written_notfound_draws_from_its_module() {
    let markers = ["First stack item view", "Second stack item view"];
    let (cold, modules) = cold_home(STACK_ROUTES, Default::default());
    for marker in markers {
        assert!(!cold.contains(marker), "a cold / fetches {marker:?}");
        assert!(
            modules["item"].contains(marker),
            "the item module draws {marker:?}"
        );
    }
    let seeded = PublicationWork {
        item_frame_zero: true,
        ..Default::default()
    };
    let (cold, _) = cold_home(STACK_ROUTES, seeded);
    assert!(
        markers.iter().all(|marker| cold.contains(marker)),
        "the seed that reads the entry at frame zero was not refused"
    );
}

/// The home view's branch on `query == "about"` compares a query with a route's name and
/// selects no route: it stays in what every document fetches, and no route module holds it.
/// A seed that takes every comparison with a route's name for a selector is refused.
#[test]
fn a_query_compared_with_a_route_name_selects_no_route() {
    let marker = "Asked about: the query names a route";
    let (cold, modules) = cold_home(READ, Default::default());
    assert!(cold.contains(marker), "a cold / lacks the query's branch");
    for (route, module) in &modules {
        assert!(
            !module.contains(marker),
            "the {route} module holds the query's branch"
        );
    }
    let seeded = PublicationWork {
        any_route_test: true,
        ..Default::default()
    };
    let (_, modules) = cold_home(READ, seeded);
    assert!(
        modules["about"].contains(marker),
        "the seed that takes any comparison for a selector was not refused"
    );
}

#[test]
fn notes_is_admitted_by_the_data_rule() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notes/app.contract");
    let checked = contract::compile_path_mapped_with_omissions(&path, false).unwrap();
    let plan = crate::plan::Plan::new(&checked.0);
    assert!(!plan.resources.is_empty() && !plan.mutations.is_empty());
    assert!(crate::regions::data_eligible(&plan));
    assert!(
        !crate::regions::eligible(&plan),
        "the continuation split refuses notes"
    );
}

/// The views the route modules hold: each module's `regionArm` statements, once per file.
fn views(modules: impl Iterator<Item = String>) -> Vec<String> {
    let export = super::super::data_arms::ARM_EXPORT;
    let files: BTreeSet<String> = modules.collect();
    let mut views = vec![];
    for module in files {
        if let Some(at) = module.find(export) {
            let arms = &module[at + export.len()..module.rfind("return{").unwrap()];
            views.extend(statements(arms));
        }
    }
    views
}

/// The library's statements as the activation had them: without the stubs that draw a moved
/// view and the code that loads it, and with the turn they wrap under its own name.
fn unwrapped(library: Vec<String>) -> Vec<String> {
    let added = [
        "function turn(...a){",
        "let regionScope",
        "addEventListener('popstate',",
        "const regionArms=",
        "function regionArm(name){",
    ];
    library
        .into_iter()
        .filter(|s| {
            !s.contains("(...a){return regionArm(") && !added.iter().any(|a| s.starts_with(a))
        })
        .map(|s| s.replacen("function regionTurn(", "function turn(", 1))
        .collect()
}

/// A route module, the runtime's library and the views the route modules hold together run
/// the document's own activation: the monolithic publication's script, its statements each
/// where the split moved it, bound to the boot in place of `document.currentScript`. What the
/// cold entry reads from its URL (a query, a malformed escape) is therefore read by the same
/// code.
#[test]
fn a_route_module_and_the_library_are_the_monolithic_activation() {
    for app in [NOTES, ROUTED, READ] {
        let (split, split_temp) = publish(app, ColdEntries::Automatic, Default::default());
        let (whole, whole_temp) = publish(app, ColdEntries::Full, Default::default());
        assert!(whole.result["regions"].is_null(), "{app}");
        let regions = &split.result["regions"];
        let read = |url: &str| {
            std::fs::read_to_string(site(&split_temp).join(url.trim_start_matches('/'))).unwrap()
        };
        let runtime = read(regions["continuation"].as_str().unwrap());
        let library = unwrapped(statements(library_of(&runtime).unwrap()));
        let templates = regions["templates"].as_object().unwrap().values();
        let views = views(templates.map(|path| read(path.as_str().unwrap())));
        let mut compared = 0;
        for (file, entry) in regions["entries"].as_object().unwrap() {
            let module = read(entry["template"].as_str().unwrap());
            let export = super::super::data_arms::ARM_EXPORT;
            let module = &module[..module.find(export).unwrap_or(module.len())];
            let html = std::fs::read_to_string(site(&whole_temp).join(file)).unwrap();
            let activation = inline_scripts(&html)
                .into_iter()
                .map(|(_, body)| body)
                .max_by_key(|body| body.len())
                .unwrap();
            let body = activation
                .strip_prefix("(()=>{")
                .and_then(|rest| rest.strip_suffix("})();"))
                .unwrap();
            let route_body = module
                .strip_prefix("export default function(regionScript,regionLibrary){")
                .and_then(|rest| rest.strip_suffix('}'))
                .unwrap();
            let mut route = statements(route_body);
            assert!(
                route[0].contains("regionLibrary({"),
                "{app} {file}: {}",
                route[0]
            );
            route.remove(0);
            let normal = |s: &String| {
                unhandled(s)
                    .replace(
                        "regionScript.parentElement",
                        "document.currentScript.parentElement",
                    )
                    .replace("regionScript.remove()", "document.currentScript.remove()")
                    .trim_end_matches(';')
                    .to_owned()
            };
            let mut joined: Vec<String> = route
                .iter()
                .chain(&library)
                .chain(&views)
                .map(normal)
                .collect();
            let mut monolithic: Vec<String> = statements(body)
                .iter()
                .map(|s| s.trim_end_matches(';').to_owned())
                .collect();
            joined.sort();
            monolithic.sort();
            assert_eq!(joined, monolithic, "{app} {file}");
            compared += 1;
        }
        assert!(compared >= 3, "{app}: {compared} documents compared");
    }
}

fn publication_bytes(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => publication_bytes(&path),
                false => std::fs::metadata(&path).unwrap().len() as usize,
            }
        })
        .sum()
}

/// The split publication transfers less in all than the monolithic one: the runtime is
/// published once, not repeated in each route's module. A runtime repeated in each is refused.
#[test]
fn split_notes_publishes_fewer_bytes_than_the_monolithic_one() {
    let (_, whole) = publish(NOTES, ColdEntries::Full, Default::default());
    let whole = publication_bytes(&site(&whole));
    for (work, smaller) in [
        (PublicationWork::default(), true),
        (
            PublicationWork {
                duplicate_data_runtime: true,
                ..Default::default()
            },
            false,
        ),
    ] {
        let (_, split) = publish(NOTES, ColdEntries::Automatic, work);
        let split = publication_bytes(&site(&split));
        assert_eq!(
            split < whole,
            smaller,
            "split {split} B, monolithic {whole} B"
        );
        println!("split {split} B, monolithic {whole} B");
    }
}

#[test]
fn the_check_refuses_each_seed() {
    let seeds = [
        (
            PublicationWork {
                exclude_data_regions: true,
                ..Default::default()
            },
            "the data split did not apply",
        ),
        (
            PublicationWork {
                omit_data_integrity: true,
                ..Default::default()
            },
            "omits integrity for /regions/",
        ),
        (
            PublicationWork {
                evaluate_in_data_module: true,
                ..Default::default()
            },
            "evaluates text",
        ),
        (
            PublicationWork {
                duplicate_data_runtime: true,
                ..Default::default()
            },
            "repeats the shared runtime",
        ),
    ];
    for (work, reason) in seeds {
        let (result, temp) = publish(NOTES, ColdEntries::Automatic, work);
        let failures = data_split_failures(&result, &site(&temp))
            .expect_err("the check accepted a seeded publication");
        assert!(
            failures.iter().any(|failure| failure.contains(reason)),
            "{reason}: {failures:?}"
        );
        println!("seed refused: {}", failures.join("; "));
    }
}

/// `apps/shop` (tabbed app with `showModal("cart-alert")` in an async reply turn) splits cleanly
/// into authenticated shared modules (`LLP 1243.001` D2/D4), with every tab route drawing its
/// view from its own module and cold `/` well under 350 KB raw.
#[test]
fn shop_splits_into_authenticated_modules_and_stays_compact() {
    let temp = tempfile::tempdir().unwrap();
    let out = site(&temp);
    let result = crate::build_unmeasured(&Build {
        app: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("apps/shop"),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let reading = data_split_failures(&result, &out)
        .unwrap_or_else(|failures| panic!("apps/shop: {}", failures.join("\n")));
    assert_eq!(reading.documents, 5, "apps/shop: {reading:?}");
    assert_eq!(reading.modules, 6, "apps/shop: {reading:?}");
    let expected: BTreeSet<String> = ["home", "collection", "product", "search", "cart"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(reading.views, expected, "apps/shop route views");
    let regions = &result.result["regions"];
    let runtime = out.join(
        regions["continuation"]
            .as_str()
            .unwrap()
            .trim_start_matches('/'),
    );
    assert!(
        std::fs::read_to_string(&runtime)
            .unwrap()
            .contains("__exactLoaded.has("),
        "Shop must defer the unopened tab panels"
    );
    let home = out.join(
        regions["templates"]["home"]
            .as_str()
            .unwrap()
            .trim_start_matches('/'),
    );
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let cold_bytes = html.len() as u64
        + std::fs::metadata(&runtime).unwrap().len()
        + std::fs::metadata(&home).unwrap().len();
    assert!(
        cold_bytes <= 350 * 1024,
        "apps/shop cold / exceeded 350 KB: {cold_bytes} B"
    );
    // Also verify `apps/shop` emits compiled-once `_cN` factories and passes chunk ratchets.
    let mut modules = Vec::new();
    for entry in std::fs::read_dir(out.join("regions")).unwrap().flatten() {
        let p = entry.path();
        if matches!(p.extension().and_then(|e| e.to_str()), Some("mjs" | "js")) {
            let text = std::fs::read_to_string(&p).unwrap();
            let spans = crate::component_factories::tests::collect_function_spans(&text);
            crate::chunk_api::check_chunk_ratchets(text.len(), &spans)
                .unwrap_or_else(|e| panic!("ratchet failed on {}: {e:?}", p.display()));
            modules.push((p, text));
        }
    }
    assert!(
        (0..10).any(|i| {
            let name = format!("function _c{i}(");
            modules.iter().any(|(_, text)| text.contains(&name))
        }),
        "expected compiled-once component factories (_cN) in apps/shop modules"
    );
    let in_script = |marker: &str| {
        modules.iter().any(|(path, text)| {
            path.extension().is_some_and(|ext| ext == "js") && text.contains(marker)
        })
    };
    assert!(
        !html.contains("exact:kept:v1:"),
        "the inline document must omit the repeat-visit storage key"
    );
    for marker in ["exact:kept:v1:", "keptPersist(", "keptHydrate("] {
        assert!(in_script(marker), "Shop modules omitted {marker}");
    }
    for hint in ["fetchpriority:\"high\"", "loading:\"eager\""] {
        assert!(
            html.contains(hint) || in_script(hint),
            "Shop’s featured hero banner omitted {hint}"
        );
    }
}

/// Interactive `pages="@static"` apps share a single content-addressed module across all
/// concrete documents, keeping strict CSP/SRI without duplicating runtime+data per page
/// (`LLP 1243.001` D4).
#[test]
fn interactive_static_pages_share_one_authenticated_module() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("blog");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Blog","app":{"id":"dev.exact.web.blog","name":"Blog"}}"#,
    )
    .unwrap();
    let articles: Vec<serde_json::Value> = (0..16)
        .map(|i| {
            serde_json::json!({
                "slug": format!("post-{i:02}"),
                "title": format!("Post {i}"),
                "body": format!("Body text for post {i}.")
            })
        })
        .collect();
    std::fs::write(
        app.join("articles.json"),
        serde_json::to_string(&articles).unwrap(),
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        r#"type Article = {
  slug: string,
  title: string,
  body: string,
}
data articles: Article[] from "./articles.json"
routes nav:
  home "/" render=build
  article "/articles/:slug" render=build pages=articles.map(a => a.slug)
  notfound render=build
component App:
  state likes = 0
  action like:
    likes = likes + 1
  provide:
    likes = likes
    like = like
  view:
    column:
      if top(nav).name == "home":
        h1("Home")
      if top(nav).name == "article":
        ArticlePage(slug=top(nav).params.slug)
      if top(nav).name == "notfound":
        h1("Not found")
component ArticlePage(slug: string):
  inject:
    likes: number
    like: action
  derive article = articles.find(a => a.slug == slug)
  view:
    match article:
      some(a):
        article:
          h1(a.title)
          text(a.body)
          button(press=like):
            text(`Likes: ${likes}`)
      none:
        main:
          h1("Missing")
"#,
    )
    .unwrap();
    let (result, out_temp) = publish_at(&app, ColdEntries::Automatic, Default::default());
    let regions = &result.result["regions"];
    assert_eq!(regions["data"], Value::Bool(true), "{regions}");
    let entries = regions["entries"].as_object().unwrap();
    assert_eq!(entries.len(), 16, "all 16 interactive articles split");
    let templates = regions["templates"].as_object().unwrap();
    assert_eq!(templates.len(), 1, "one shared module for all 16 articles");
    let total = publication_bytes(&site(&out_temp));
    let (_, whole_temp) = publish_at(&app, ColdEntries::Full, Default::default());
    let whole = publication_bytes(&site(&whole_temp));
    assert!(
        total * 2 < whole,
        "shared module publication ({total} B) must be < half of monolithic ({whole} B)"
    );
}

#[test]
fn nested_tab_stacks_read_the_tab_beyond_the_panel_and_condition() {
    let source = r#"routes nav
  tab home "/"
  tab next "/next"
component App
  state visible = true
  view
    main
      for tab in nav.tabs key=tab.name
        column role="tabpanel"
          for panel in ["left", "right"] key=panel
            if visible
              for visit in tab.stack key=visit.id
                text visit.name
"#;
    let gates = |source: &str| {
        let compiled = contract::compile(source).unwrap();
        let plan = crate::plan::Plan::new(&compiled);
        (0..plan.regions.len())
            .filter_map(|i| {
                let id = exact_plan::RegionsId(i as u32);
                let scope = crate::expr::Scope::at_arm(&plan, plan.region(id).arm?);
                super::tab_panel_active_expr(&plan, id, &scope, true)
            })
            .collect::<Vec<_>>()
    };
    let panel = gates(source);
    assert_eq!(panel.len(), 1);
    assert!(panel[0].contains("nav[0]===items[2][0]||items[2][1].some("));
    let visible = source.replace(" role=\"tabpanel\"", "");
    assert!(
        gates(&visible).is_empty(),
        "an ordinary list shows every visit"
    );
}
