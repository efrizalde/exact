const _: &str = include_str!("../ratchets/requests_branches.toml");
const _: &str = include_str!("../ratchets/requests_index.toml");
const _: &str = include_str!("../ratchets/requests_resource.toml");
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::*;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
};
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("apps/hello/app.contract").is_file())
        .expect("repository root")
        .to_path_buf()
}
const SOURCE: &str = include_str!("../../apps/web-fixture/requests/app.contract");
struct Mono;
impl StyledPlatform for Mono {
    fn measure(&self, r: &Measurement<'_>) -> Metrics {
        let len: usize = r.runs.iter().map(|run| run.text.len()).sum();
        let size = r.runs[0].style.font_size;
        Metrics {
            width: len as f32 * size / 2.,
            height: size,
            baseline: size * 0.8,
        }
    }
}
fn boot(source: &str) -> CoreEngine {
    CoreEngine::new(
        contract::compile(source).unwrap(),
        1,
        HostInputs {
            viewport: Viewport {
                width: 390.,
                height: 844.,
                font: 17.,
            },
            platform: Box::new(Mono),
            column: exact_kernel_style::style::metrics::column(),
        },
    )
    .unwrap()
}
fn texts(e: &mut CoreEngine) -> BTreeMap<String, String> {
    [
        "draft", "answer", "reading", "busy", "broken", "failure", "saved",
    ]
    .into_iter()
    .map(|id| {
        let text = match e.sync(Question::Find { test_id: id.into() }).unwrap() {
            Answered::Node(Some(node)) => match e.sync(Question::Text { node }).unwrap() {
                Answered::Texts(t) => t.join(""),
                _ => panic!("text"),
            },
            _ => "missing".into(),
        };
        (id.into(), text)
    })
    .collect()
}
fn request<C>(w: &Work<C>) -> Value {
    let authority = w.url.find("://").unwrap() + 3;
    let path = w.url[authority..]
        .find('/')
        .map_or("/", |i| &w.url[authority + i..]);
    json!({"method":w.method,"url":w.url,"path":path,
        "headers":w.headers.iter().map(|(n,v)|(n.to_ascii_lowercase(),v.clone())).collect::<BTreeMap<_,_>>(),
        "body":String::from_utf8(w.body.clone()).unwrap()})
}

fn journey(source: &str) -> Value {
    let mut e = boot(source);
    e.open("/").unwrap();
    let mut work = e.take_work();
    assert_eq!(work.len(), 1);
    let mut requests = vec![request(&work[0])];
    let mut frames = vec![texts(&mut e)];
    let steps = json!([{"reply":"first"},{"press":"save"},{"reply":"saved"},{"reply":"fresh"},
        {"press":"save"},{"reply":"denied","status":403},{"reply":"after-failure"},{"press":"save"},{"reply":"again"},{"reply":"last"}]);
    for step in steps.as_array().unwrap() {
        if let Some(id) = step["press"].as_str() {
            let Answered::Node(Some(node)) = e.sync(Question::Find { test_id: id.into() }).unwrap()
            else {
                panic!("button")
            };
            assert_eq!(e.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(e.run(), Verdict::Accepted);
        } else {
            assert_eq!(work.len(), 1, "one pending source");
            let w = work.remove(0);
            assert_eq!(
                e.deliver(
                    &w.capability,
                    Reply::Response {
                        status: step["status"].as_u64().unwrap_or(200) as u16,
                        headers: vec![],
                        body: json!({"data":{"answer":{"title":step["reply"]}}})
                            .to_string()
                            .into_bytes()
                    }
                ),
                Verdict::Accepted
            );
        }
        let next = e.take_work();
        requests.extend(next.iter().map(request));
        work.extend(next);
        frames.push(texts(&mut e));
    }
    assert!(work.is_empty());
    assert_eq!(requests.len(), 7);
    assert_eq!(frames.len(), 11);
    assert_eq!(frames[3]["saved"], "saved");
    assert_eq!(frames[10]["saved"], "again");
    json!({"requests":requests,"frames":frames,"steps":steps})
}
fn publication(source: &str) -> (exact_op::Envelope, PathBuf, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    std::fs::copy(
        root().join("apps/web-fixture/requests/app.json"),
        dir.path().join("app.json"),
    )
    .unwrap();
    let out = dir.path().join("site");
    let result = exact_static_web::build(&exact_static_web::Build {
        app: dir.path().into(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    (result, out, dir)
}
fn page(html: &str, steps: &Value) -> Value {
    page_seed(html, steps, None)
}
fn page_seed(html: &str, steps: &Value, mutation: Option<usize>) -> Value {
    page_input(&json!({"html":html,"steps":steps,"mutation":mutation}))
}
fn page_input(input: &Value) -> Value {
    let mut child = std::process::Command::new("bun")
        .arg(root().join("web/tests/sources-page.mjs"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).unwrap()
}
// Publish the shifted index too, so the browser loads both sets of hashed route modules.
fn joined_indices(out: &Path, shifted: &str, body: &str, probe: &str) -> Value {
    let (result, shifted_out, _dir) = publication(shifted);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let run = std::process::Command::new("bun")
        .arg(root().join("web/tests/joined-index.mjs"))
        .arg(out)
        .arg(shifted_out)
        .args([body, probe])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    serde_json::from_slice(&run.stdout).unwrap()
}
fn compare(want: &Value, seen: &Value) -> bool {
    want["requests"] == seen["requests"] && want["frames"] == seen["frames"]
}
fn document_cost(result: &exact_op::Envelope, name: &str) {
    let document = result.result["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["file"] == "index.html")
        .unwrap();
    if name == "requests_index"
        && std::env::var("EXACT_REQUESTS_INDEX_RECORD").as_deref() == Ok("1")
    {
        let path = root().join("web/ratchets/requests_index.toml");
        let old = std::fs::read_to_string(&path).unwrap();
        let (reason, _) = old
            .split_once("\nraw = ")
            .expect("requests_index raw byte row");
        std::fs::write(
            path,
            format!(
                "{reason}\nraw = {}\nbrotli = {}\n",
                document["raw"], document["brotli"]
            ),
        )
        .unwrap();
    } else {
        let limits: toml::Value = crate::recorded::ratchets();
        for key in ["raw", "brotli"] {
            assert!(
                document[key].as_u64().unwrap() <= limits[name][key].as_integer().unwrap() as u64,
                "{key}: {document}"
            );
        }
    }
    println!("REQUESTS_BYTES={name}: {document}");
}
#[path = "../../engine/core-engine/tests/support/pages.rs"]
mod pages;

#[test]
fn paginated_requests_keep_their_cursor_after_unread_host_facts_are_removed() {
    for (unused, after, releases) in [
        ("exactTime()", "", &[0, 2][..]),
        (
            "exactViewport() as shape Window",
            "  resource other = read(\"other\") when feed.length == 2 else empty()\n",
            &[0, 2, 3],
        ),
    ] {
        let source = format!(
            r#"type Window = {{ width: number }}
source read(after: string) -> string:
  url "https://requests.example/{{after}}"
component App:
  resource unused = {unused}
  resource feed = read(cursor ?? "first")
    pages cursor: string
    next p => some(p)
    limit 3
{after}  action advance:
    more feed
  view:
    column:
      text feed.join(",") testId="state"
      button "More" press=advance testId="more"
"#
        );
        let steps = json!([
            {"deliver":0,"body":"next"},
            {"press":"more"},
            {"deliver":1,"body":"last"}
        ]);
        let frames = compare_page_dependencies(&source, steps, &[], releases);
        assert_eq!(frames[3]["state"], "next,last");
    }
}

#[test]
fn paginated_requests_use_the_browser_platform_after_an_unread_page_is_removed() {
    let source = r#"type Window = { hasFocus: bool }
type Host = { platform: string }
source read(host: string, after: string) -> string:
  url "https://requests.example/{host}/{after}"
component App:
  resource unused = exactPage() as shape Window
  resource device = exactPage() as shape Host
  resource feed = read(device.platform, cursor ?? "first")
    pages cursor: string
    next p => some(p)
    limit 2
  action advance:
    more feed
  view:
    column:
      text feed.join(",") testId="state"
      button "More" press=advance testId="more"
"#;
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let observed = page_input(&json!({
        "html": html,
        "ids": ["state"],
        "steps": [{"deliver":0,"body":"next"}, {"press":"more"}, {"deliver":1,"body":"last"}]
    }));
    assert_eq!(observed["releases"], json!([0, 2]));
    assert_eq!(observed["requests"][0]["path"], "/web/first");
    assert_eq!(observed["requests"][1]["path"], "/web/next");
    assert_eq!(observed["frames"][3]["state"], "next,last");
}

#[test]
fn paginated_requests_distinguish_signed_zero_in_the_query_key() {
    let steps = json!([
        {"press":"flip"},
        {"deliver":0,"body":"stale"},
        {"deliver":1,"body":"current"}
    ]);
    let frames = compare_page_dependencies(pages::SIGNED_ZERO, steps, &[[1, 0]], &[0, 1]);
    assert_eq!(frames[2]["state"], "0");
    assert_eq!(frames[3]["state"], "1");
}

#[test]
fn paginated_requests_close_with_their_dependency_and_report_invalid_headers() {
    let source = r#"
type Page = { token: string? }
source lookup() -> number:
  url "https://requests.example/meta"
source catalog(after: string) -> Page:
  url "https://requests.example/catalog"
  header "X-After" "{after}"
  method "POST"
  body json
component App:
  resource meta = lookup()
  resource feed = catalog(cursor ?? "")
    pages cursor: string
    next page => page.token
    limit 3
    when !pending(meta)
  action update:
    refresh meta
  action advance:
    more feed
  view:
    column:
      text `${pending(meta)} ${feed.length} ${pendingMore(feed)} ${failedMore(feed)}` testId="state"
      button "Update" press=update testId="update"
      button "More" press=advance testId="more"
"#;
    let steps = json!([
        {"deliver":0,"body":1},
        {"deliver":1,"body":{"token":"a"}},
        {"press":"more"},
        {"press":"update"},
        {"deliver":3,"body":2},
        {"deliver":2,"body":{"token":null}},
        {"deliver":4,"body":{"token":"two\nlines"}},
        {"press":"more"}
    ]);
    let frames = compare_page_dependencies(source, steps, &[[4, 2]], &[0, 1, 3, 4, 5]);
    assert_eq!(frames[4]["state"], "true 0 false false");
    assert_eq!(frames.last().unwrap()["state"], "false 1 false true");
}

#[test]
fn paginated_requests_invalidate_a_scalar_reading_the_page_count() {
    let source = r#"
type Page = { token: string? }
type Count = { value: number }
source lookup(n: number) -> Count:
  url "https://requests.example/count/{n}"
source catalog(after: string?) -> Page:
  url "https://requests.example/catalog"
  method "POST"
  body json
component App:
  state shown = true
  resource feed = catalog(cursor)
    pages cursor: string
    next page => page.token
    limit 3
    when shown
  resource count = lookup(feed.length) when current(feed) else empty()
  action toggle:
    shown = !shown
  action advance:
    more feed
  view:
    column:
      text `${feed.length} ${pending(count)} ${count.value}` testId="state"
      button "More" press=advance testId="more"
      button "Toggle" press=toggle testId="toggle"
"#;
    let steps = json!([
        {"deliver":0,"body":{"token":"a"}},
        {"press":"more"},
        {"deliver":2,"body":{"token":null}},
        {"deliver":1,"body":{"value":1}},
        {"deliver":3,"body":{"value":2}},
        {"press":"toggle"},
        {"press":"toggle"},
        {"deliver":4,"body":{"token":null}},
        {"press":"toggle"},
        {"deliver":5,"body":{"value":1}}
    ]);
    let frames = compare_page_dependencies(source, steps, &[[3, 1], [9, 5]], &[0, 1, 2, 3, 7, 8]);
    assert_eq!(frames[4]["state"], "2 true 0");
    assert_eq!(frames[5]["state"], "2 false 2");

    // A changed argument need not change the in-flight HTTP request.
    let shared = source.replace("/count/{n}", "/count");
    let steps = json!([
        {"deliver":0,"body":{"token":"a"}},
        {"press":"more"},
        {"deliver":2,"body":{"token":null}},
        {"deliver":1,"body":{"value":2}}
    ]);
    let frames = compare_page_dependencies(&shared, steps, &[], &[0, 1, 2]);
    assert_eq!(frames[4]["state"], "2 false 2");
}

#[test]
fn paginated_requests_keep_the_tail_when_a_later_dependency_preserves_the_gate() {
    let source = r#"
type Page = { token: string? }
source catalog(after: string) -> Page:
  url "https://requests.example/catalog/{after}"
source lookup() -> number:
  url "https://requests.example/meta"
component App:
  state pinned = true
  resource feed = catalog(cursor ?? "first")
    pages cursor: string
    next page => page.token
    limit 3
    when visible
  resource meta = lookup()
  derive visible = pinned || pending(meta)
  action advance:
    more feed
  action update:
    pinned = false
    refresh meta
  view:
    column:
      text `${feed.length} ${pendingMore(feed)} ${pending(meta)}` testId="state"
      button "More" press=advance testId="more"
      button "Update" press=update testId="update"
"#;
    let steps = json!([
        {"deliver":0,"body":{"token":"next"}},
        {"deliver":1,"body":1},
        {"press":"more"},
        {"press":"update"},
        {"deliver":2,"body":{"token":null}},
        {"deliver":3,"body":2}
    ]);
    let frames = compare_page_dependencies(source, steps.clone(), &[], &[0, 0, 3, 4]);
    assert_eq!(frames[4]["state"], "1 true true");
    assert_eq!(frames[5]["state"], "2 false true");
    assert_eq!(frames[6]["state"], "0 false false");
    let routed = format!(
        "routes nav:\n  home \"/\"\n{}",
        source.replace("    column:", "    column:\n      text top(nav).url")
    );
    let keyed = source.replace(
        "  derive visible",
        "  resource spare = lookup() for id in feed.map(p => p.token ?? \"end\").filter(id => false) as shape number\n  derive visible",
    );
    for variant in [routed, keyed] {
        assert_eq!(
            compare_page_dependencies(&variant, steps.clone(), &[], &[0, 0, 3, 4]),
            frames
        );
    }
}

#[test]
fn paginated_requests_release_scalars_and_pages_before_members() {
    let source = r#"
type Page = { label: string, token: string? }
source lookup() -> number:
  url "https://requests.example/meta"
source catalog(after: string) -> Page:
  url "https://requests.example/catalog/{after}"
source detail(label: string) -> number:
  url "https://requests.example/detail/{label}"
component App:
  resource meta = lookup()
  resource feed = catalog(cursor ?? "first")
    pages cursor: string
    next page => page.token
    limit 3
  resource labels = detail(label) for label in feed.map(p => p.label) as shape number
  action advance:
    refresh meta
    more feed
  view:
    column:
      text `${pending(meta)} ${feed.length} ${labels.length} ${pending(labels)}` testId="state"
      button "More" press=advance testId="more"
"#;
    let steps = json!([
        {"deliver":0,"body":1},
        {"deliver":1,"body":{"label":"a","token":"next"}},
        {"deliver":2,"body":10},
        {"press":"more"},
        {"deliver":4,"body":{"label":"b","token":null}},
        {"deliver":3,"body":2},
        {"deliver":5,"body":20}
    ]);
    let releases = &[0, 0, 2, 4, 4, 5];
    let frames = compare_page_dependencies(source, steps.clone(), &[], releases);
    assert_eq!(frames[4]["state"], "true 1 1 false");
    assert_eq!(frames[7]["state"], "false 2 2 false");
    let routed = format!(
        "routes nav:\n  home \"/\"\n{}",
        source.replace("    column:", "    column:\n      text top(nav).url")
    );
    assert_eq!(
        compare_page_dependencies(&routed, steps, &[], releases),
        frames
    );
}

#[test]
fn paginated_requests_bound_continuation_work_before_committing_the_page() {
    let source = r#"
type Page = { n: number }
source catalog(n: number) -> Page:
  url "https://requests.example/catalog/{n}"
component App:
  state width = 2
  derive offset = range(width).length
  resource feed = catalog(cursor ?? 0)
    pages cursor: number
    next page => some(range(page.n).length)
    limit 3
  action advance:
    more feed
  action again:
    retry feed
  view:
    column:
      text `${feed.length} ${pendingMore(feed)} ${failedMore(feed)}` testId="state"
      button "More" press=advance testId="more"
      button "Retry" press=again testId="retry"
"#;
    for (expr, limit) in [
        ("range(page.n).length", 65536),
        ("range(page.n).length + offset", 65536),
        ("range(page.n).length + range(page.n).length", 32768),
        ("range(page.n).map(i => i).length", 32768),
        ("range(page.n).filter(i => i >= 0).length", 32768),
        ("range(page.n).map(i => range(2).length).length", 16384),
        ("range(page.n).slice(0, page.n).length", 32768),
        ("range(page.n).concat(range(page.n)).length", 16384),
        ("[range(page.n)].flat().length", 32767),
        ("sum(range(page.n))", 32768),
        ("range(page.n).includes(-1) ? 0 : page.n", 32768),
        ("range(page.n).indexOf(page.n - 1)", 32768),
        (r#"range(page.n).join(",").length"#, 32768),
        (r#"range(page.n).length + "a,b".split(",").length"#, 65534),
    ] {
        let source = source.replace("range(page.n).length", expr);
        let steps = json!([
            {"deliver":0,"body":{"n":limit}},
            {"press":"more"},
            {"deliver":1,"body":{"n":limit+1},"refused":true},
            {"press":"retry"},
            {"deliver":2,"body":{"n":1}}
        ]);
        let frames = compare_page_dependencies(&source, steps, &[], &[0, 2, 4]);
        assert_eq!(frames[1]["state"], "1 false false", "{expr}");
        assert_eq!(frames[3]["state"], "1 false true", "{expr}");
        assert_eq!(frames[5]["state"], "2 false false", "{expr}");
    }
}

#[test]
fn paginated_requests_bound_dependent_inputs() {
    let source = r#"
type Page = { n: number, token: number? }
source catalog(n: number) -> Page:
  url "https://requests.example/catalog/{n}"
component App:
  resource feed = catalog(cursor ?? 0)
    pages cursor: number
    next page => page.token
    limit 3
  resource detail = catalog(total) when current(feed) else empty()
  action again:
    retry feed
  view:
    column:
      text `${feed.length} ${failed(feed)} ${pending(detail)}` testId="state"
      button "Retry" press=again testId="retry"
"#;
    let count = "range(first(feed)?.n ?? 0).map(i => i).length";
    let steps = json!([
        {"deliver":0,"body":{"n":32769,"token":null},"refused":true},
        {"press":"retry"},
        {"deliver":1,"body":{"n":32768,"token":null}}
    ]);
    let cached = source
        .replace("  resource detail", &format!("  derive total = {count}\n  resource detail"))
        .replace("      button", "      text total.toString()\n      button")
        .replace("catalog(total) when current(feed) else empty()", "catalog(cursor ?? total) pages cursor: number next page => page.token limit 3 when current(feed)");
    for source in [
        cached,
        source.replace("total", count),
        source
            .replace("total", "1")
            .replace("current(feed)", &format!("current(feed) && {count} > 0")),
    ] {
        let frames = compare_page_dependencies(&source, steps.clone(), &[], &[0, 2, 3]);
        assert_eq!(frames[1]["state"], "0 true false");
        assert_eq!(frames[3]["state"], "1 false true");
    }
}

#[test]
fn paginated_requests_measure_the_page_list_returned_by_a_map_callback() {
    let source = r#"
type Page = { n: number, label: string, token: number? }
source catalog(n: number) -> Page:
  url "https://requests.example/catalog/{n}"
component App:
  resource prior = catalog(cursor ?? 0)
    pages cursor: number
    next page => page.token
    limit 3
  resource feed = catalog(cursor ?? 1)
    pages cursor: number
    next page => some(range(page.n).map(i => prior).length)
    limit 3
    when current(prior)
  action again:
    retry feed
  view:
    column:
      text `${feed.length} ${failed(feed)}` testId="state"
      button "Retry" press=again testId="retry"
"#;
    let steps = json!([
        {"deliver":0,"body":{"n":0,"label":"a".repeat(4096),"token":null}},
        {"deliver":1,"body":{"n":16385,"label":"","token":null},"refused":true},
        {"press":"retry"},
        {"deliver":2,"body":{"n":16384,"label":"","token":null}}
    ]);
    let frames = compare_page_dependencies(source, steps, &[], &[0, 1, 3]);
    assert_eq!(frames[2]["state"], "0 true");
    assert_eq!(frames[4]["state"], "1 false");
}

#[test]
fn paginated_requests_refuse_nonfinite_arguments_before_dispatch() {
    let source = r#"
type Page = { token: number? }
source catalog(n: number) -> Page:
  url "https://requests.example/catalog/{n}"
component App:
  resource feed = catalog(1 / (cursor ?? 1))
    pages cursor: number
    next page => page.token
    limit 3
  action advance:
    more feed
  action update:
    refresh feed
  view:
    column:
      text `${feed.length} ${pendingMore(feed)} ${failedMore(feed)}` testId="state"
      button "More" press=advance testId="more"
      button "Update" press=update testId="update"
"#;
    let steps = json!([
        {"deliver":0,"body":{"token":0}},
        {"press":"more","refused":true},
        {"press":"update"},
        {"deliver":1,"body":{"token":2}},
        {"press":"more"},
        {"deliver":2,"body":{"token":null}}
    ]);
    let frames = compare_page_dependencies(source, steps, &[], &[0, 3, 5]);
    assert_eq!(frames[2]["state"], "1 false false");
    assert_eq!(frames[6]["state"], "2 false false");
}

#[test]
fn paginated_requests_keep_the_page_when_a_dependent_header_is_invalid() {
    let source = r#"
type Page = { label: string, token: string? }
source lookup(label: string) -> number:
  url "https://requests.example/meta"
  header "X-Label" "{label}"
source catalog(after: string?) -> Page:
  url "https://requests.example/catalog"
  method "POST"
  body json
component App:
  resource feed = catalog(cursor)
    pages cursor: string
    next page => page.token
    limit 3
  resource meta = lookup(first(feed)?.label ?? "") when current(feed) else empty()
  action update:
    refresh feed
  view:
    column:
      text `${feed.length} ${failed(feed)} ${pending(meta)} ${failed(meta)}` testId="state"
      button "Update" press=update testId="update"
"#;
    let steps = json!([
        {"deliver":0,"body":{"label":"two\nlines","token":null}},
        {"press":"update"},
        {"deliver":1,"body":{"label":"valid","token":null}},
        {"deliver":2,"body":1}
    ]);
    let frames = compare_page_dependencies(source, steps.clone(), &[], &[0, 2, 3]);
    assert_eq!(frames[1]["state"], "1 false false true");
    assert_eq!(frames[4]["state"], "1 false false false");
    let keyed = source.replace(
        "lookup(first(feed)?.label ?? \"\") when current(feed) else empty()",
        "lookup(label) for label in feed.map(p => p.label) as shape number",
    );
    let routed = format!(
        "routes nav:\n  home \"/\"\n{}",
        source.replace("    column:", "    column:\n      text top(nav).url")
    );
    for variant in [keyed, routed] {
        assert_ne!(variant, source);
        assert_eq!(
            compare_page_dependencies(&variant, steps.clone(), &[], &[0, 2, 3]),
            frames
        );
    }
}

fn compare_page_dependencies(
    source: &str,
    steps: Value,
    cancelled: &[[usize; 2]],
    released: &[usize],
) -> Vec<Value> {
    let mut core = pages::boot(source);
    let mut work = Vec::<Work<_>>::new();
    let mut frames = Vec::new();
    let mut releases = Vec::new();
    let mut aborts = Vec::<[usize; 2]>::new();
    for (turn, step) in std::iter::once(&Value::Null)
        .chain(steps.as_array().unwrap())
        .enumerate()
    {
        if let Some(id) = step["press"].as_str() {
            if step["refused"] == true {
                let Answered::Node(Some(node)) =
                    core.sync(Question::Find { test_id: id.into() }).unwrap()
                else {
                    panic!("missing {id}")
                };
                assert_eq!(core.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(core.run(), Verdict::CommitRefused);
            } else {
                pages::press(&mut core, id);
            }
        } else if let Some(id) = step["deliver"].as_u64() {
            let reply = Reply::Response {
                status: 200,
                headers: vec![],
                body: serde_json::to_vec(&step["body"]).unwrap(),
            };
            let expected = if aborts.iter().any(|&[_, i]| i == id as usize) {
                Verdict::Cancelled
            } else if step["refused"] == true {
                Verdict::CommitRefused
            } else {
                Verdict::Accepted
            };
            assert_eq!(core.deliver(&work[id as usize].capability, reply), expected);
        }
        for request in core.take_work() {
            releases.push(turn);
            work.push(request);
        }
        for ticket in core.take_cancelled() {
            let index = work
                .iter()
                .position(|w| w.capability.ticket() == ticket)
                .unwrap();
            aborts.push([turn, index]);
        }
        pages::present(&mut core);
        let Answered::Node(Some(node)) = core
            .sync(Question::Find {
                test_id: "state".into(),
            })
            .unwrap()
        else {
            panic!("missing state")
        };
        let Answered::Texts(text) = core.sync(Question::Text { node }).unwrap() else {
            panic!("missing text")
        };
        frames.push(json!({"state":text.join("")}));
    }
    assert_eq!(aborts, cancelled);
    assert_eq!(releases, released);
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let observed = page_input(&json!({"html":html,"steps":steps,"ids":["state"]}));
    assert_eq!(observed["aborts"], json!(aborts));
    assert_eq!(observed["releases"], json!(releases));
    assert_eq!(observed["frames"], json!(frames));
    for (index, request) in work.iter().enumerate() {
        assert_eq!(observed["requests"][index]["url"], request.url);
    }
    frames
}

#[test]
fn paginated_requests_match_core_engine() {
    let expected = pages::journey();
    let (result, out, _dir) = publication(pages::APP);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let steps = expected["steps"].as_array().unwrap();
    let replay = |html: &str, steps: &[Value]| {
        page_input(&json!({"html": html, "steps": steps, "ids": ["state"]}))
    };
    let observed = replay(&html, steps);
    let requests: Vec<Value> = observed["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|request| {
            assert_eq!(request["method"], "POST");
            assert_eq!(request["url"], "https://requests.example/catalog");
            serde_json::from_str(request["body"].as_str().unwrap()).unwrap()
        })
        .collect();
    assert_eq!(json!(requests), expected["requests"]);
    for field in ["releases", "aborts", "frames"] {
        assert_eq!(observed[field], expected[field], "{field}");
    }

    // Dropping obsolete replies can preserve every frame even if the
    // transport never stops. The signal comparison must catch that defect.
    let no_abort = html.replace(
        "new AbortController()",
        "new (class extends AbortController { abort() {} })()",
    );
    let seeded = replay(&no_abort, steps);
    assert_eq!(seeded["frames"], expected["frames"]);
    assert_ne!(seeded["aborts"], expected["aborts"]);

    // Stop at the first incorrect append before later request indices diverge.
    let repeated = steps
        .iter()
        .position(|s| s["body"]["items"][0] == "bad")
        .unwrap();
    let guard = "if(tail&&!failure&&equal(next,entry.cursor))";
    assert_eq!(html.matches(guard).count(), 1);
    let stuck = html.replace(guard, "if(false)");
    let seeded = replay(&stuck, &steps[..=repeated]);
    let frame = &seeded["frames"][repeated + 1];
    assert!(frame["state"].as_str().unwrap().contains("[A,bad]"));
    assert_ne!(frame, &expected["frames"][repeated + 1]);
}

#[test]
#[ignore = "hourly: requests match engine"]
fn requests_match_engine() {
    let source = std::env::var("EXACT_REQUESTS_ORIGIN").map_or_else(
        |_| SOURCE.to_owned(),
        |origin| SOURCE.replace("https://requests.example", &origin),
    );
    let want = journey(&source);
    let (result, out, _dir) = publication(&source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    if source == SOURCE {
        document_cost(&result, "requests");
    }
    let seen = page(&html, &want["steps"]);
    assert!(compare(&want, &seen), "want {want}\nseen {seen}");
    if let Some(path) = std::env::var_os("EXACT_REQUESTS_RECORD") {
        std::fs::write(path, json!({"html":html,"engine":want}).to_string() + "\n").unwrap();
    }
    println!("REQUESTS_MATCH=7 requests, 11 frames");
}

#[test]
#[ignore = "hourly: seeded requests comparison refuses wire and status defects"]
fn seeded_requests_comparison_refuses_wire_and_status_defects() {
    let want = journey(SOURCE);
    let (result, out, _dir) = publication(SOURCE);
    assert_eq!(result.exit_code, 0);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    for seed in 0..8 {
        assert!(
            !compare(&want, &page_seed(&html, &want["steps"], Some(seed))),
            "seed {seed}"
        );
    }
    println!("REQUESTS_SEEDS=8 refused by request bytes or text frames");
}

#[test]
#[ignore = "hourly: requests nested arguments and constant state match engine"]
fn requests_nested_arguments_and_constant_state_match_engine() {
    let source=SOURCE.replace("type Payload = {", "type Nested = { names: string[], enabled: bool }\n\ntype Payload = {")
        .replace("  zeta: string,\n", "  nested: Nested,\n  matrix: number[][],\n  maybe: option<Answer[]>,\n  zeta: string,\n")
        .replace("Payload(zeta=", "Payload(nested=Nested(names=[\"a\", \"b\"], enabled=true), matrix=[[1], [2, 3]], maybe=some([Answer(title=\"constant\")]), zeta=");
    let want = journey(&source);
    let (result, out, _dir) = publication(&source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    assert!(compare(
        &want,
        &page(
            &std::fs::read_to_string(out.join("index.html")).unwrap(),
            &want["steps"]
        )
    ));
}
#[test]
#[ignore = "hourly: requests argument headers match engine"]
fn requests_argument_headers_match_engine() {
    let source = SOURCE.replace(
        "header \"X-Schema\" \"one\"",
        "header \"X-Schema\" \"{zeta} {alpha}\"",
    );
    let want = journey(&source);
    let (result, out, _dir) = publication(&source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    assert!(compare(
        &want,
        &page(
            &std::fs::read_to_string(out.join("index.html")).unwrap(),
            &want["steps"]
        )
    ));
}

#[test]
#[ignore = "hourly: requests statement branches match engine"]
fn requests_statement_branches_match_engine() {
    let source = include_str!("../../apps/web-fixture/requests/branches.contract");
    let want = journey(source);
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    document_cost(&result, "requests_branches");
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(
        compare(&want, &page(&html, &want["steps"])),
        "branch effects and following statements"
    );
    assert_eq!(html.matches("if(s0)").count(), 1);
    assert!(!compare(
        &want,
        &page(&html.replace("if(s0)", "if(!s0)"), &want["steps"])
    ));
}

#[test]
#[ignore = "hourly: requests index inside a joined visit matches engine"]
fn requests_index_inside_a_joined_visit_matches_engine() {
    let source = include_str!("../../apps/web-fixture/requests/joined-index.contract");
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let mut e = boot(source);
    e.open("/").unwrap();
    let work = e.take_work();
    assert_eq!(work.len(), 1);
    let body = r#"[{"id":1,"title":"first"},{"id":2,"title":"second"}]"#;
    assert_eq!(
        e.deliver(
            &work[0].capability,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: body.as_bytes().to_vec()
            }
        ),
        Verdict::Accepted
    );
    let mut expected = BTreeMap::new();
    for id in ["index-1", "index-2"] {
        let Answered::Node(Some(node)) = e.sync(Question::Find { test_id: id.into() }).unwrap()
        else {
            panic!("index row")
        };
        let Answered::Texts(text) = e.sync(Question::Text { node }).unwrap() else {
            panic!("index text")
        };
        expected.insert(id.to_string(), text.join(""));
    }
    let shifted = source.replace("${i}", "${i + 1}");
    let seen = joined_indices(&out, &shifted, body, "text");
    assert_eq!(seen[0], json!(expected));
    assert_ne!(seen[1], seen[0]);
    assert_eq!(seen[1], json!({"index-1":"1","index-2":"2"}));
    document_cost(&result, "requests_index");
}

#[test]
fn plain_retry_only_reissues_a_failed_request() {
    let source = include_str!("../../apps/web-fixture/requests/resource.contract")
        .replace("  view:", "  action again:\n    retry answer\n  view:")
        + "      button press=again testId=\"again\":\n        text \"Retry\"\n";
    let (result, out, _dir) = publication(&source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let steps = json!([
        {"press":"again"},
        {"status":503,"reply":"offline"},
        {"press":"again"},
        {"reply":"recovered"},
        {"press":"again"}
    ]);
    let seen = page(&html, &steps);
    assert_eq!(seen["requests"].as_array().unwrap().len(), 2);
    let frames = seen["frames"].as_array().unwrap();
    assert_eq!(frames[0], frames[1]);
    assert_eq!(frames[2]["reading"], "false");
    assert_eq!(frames[3]["reading"], "true");
    assert_eq!(frames[4]["answer"], "recovered");
    assert_eq!(frames[4], frames[5]);
}

#[test]
#[ignore = "hourly: requests resource record matches engine"]
fn requests_resource_record_matches_engine() {
    let source = include_str!("../../apps/web-fixture/requests/resource.contract");
    single_read(source, r#"{"data":{"answer":{"title":"reply"}}}"#);
}
fn single_read(source: &str, body: &str) {
    let mut e = boot(source);
    e.open("/").unwrap();
    let work = e.take_work();
    assert_eq!(work.len(), 1);
    let before = texts(&mut e);
    assert_eq!(
        e.deliver(
            &work[0].capability,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: body.as_bytes().to_vec()
            }
        ),
        Verdict::Accepted
    );
    let after = texts(&mut e);
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    if source == include_str!("../../apps/web-fixture/requests/resource.contract") {
        document_cost(&result, "requests_resource");
    }
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let seen = page_input(&json!({"html":html,"steps":[{"reply":"reply"}],"replyBody":body}));
    assert_eq!(seen["requests"], json!([request(&work[0])]));
    assert_eq!(seen["frames"], json!([before, after]));
}

#[test]
#[ignore = "hourly: requests resource row types and constant placeholders match engine"]
fn requests_resource_row_types_and_constant_placeholders_match_engine() {
    use exact_plan::TypeKind;
    let original = include_str!("../../apps/web-fixture/requests/resource.contract");
    let mut accepted = 0;
    for kind in TypeKind::ALL {
        let (ty, present, body) = match kind {
            TypeKind::String => ("string", "(answer + \"\")", json!("reply")),
            TypeKind::Number => (
                "number",
                "(answer == 1.5 ? \"value\" : \"zero\")",
                json!(1.5),
            ),
            TypeKind::Bool => ("bool", "(answer ? \"yes\" : \"no\")", json!(true)),
            TypeKind::Option => (
                "option<Answer>",
                "(match answer { case some(a) => a.title, case none => \"none\" })",
                json!({"title":"reply"}),
            ),
            TypeKind::List => ("Answer[]", "`${answer.length}`", json!([{"title":"reply"}])),
            TypeKind::Record => ("Answer", "answer.title", json!({"title":"reply"})),
            TypeKind::Unit => continue, // The source row table names the missing authored unit field form.
        };
        let source = original
            .replace("-> Answer:", &format!("-> {ty}:"))
            .replace("as shape Answer", &format!("as shape {ty}"))
            .replace("text answer.title", &format!("text {present}"));
        single_read(&source, &json!({"data":{"answer":body}}).to_string());
        accepted += 1;
    }
    assert_eq!(
        accepted, 6,
        "all authored source type rows must be accepted"
    );
    let source=original.replace("  title: string,","  title: string,\n  items: number[],\n  label: option<string>,")
        .replace("read(draft) as shape Answer","read(draft) as shape Answer else empty(title=\"waiting\", items=[2,3], label=some(\"seed\"))")
        .replace("      text answer.title", "      text `${answer.items.length}` testId=\"draft\"\n      text (match answer.label { case some(s) => s, case none => \"none\" }) testId=\"saved\"\n      text answer.title");
    single_read(
        &source,
        r#"{"data":{"answer":{"title":"reply","items":[1],"label":null}}}"#,
    );
}

#[test]
fn seeded_requests_scalar_failed_turn_is_spent_once() {
    let source = include_str!("../../apps/web-fixture/requests/scalar.contract");
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let hook = "scan(true);schedule();";
    assert_eq!(html.matches(hook).count(), 1);
    let broken=html.replace(hook,"globalThis.scans=(globalThis.scans||0)+1;if(globalThis.scans>1)throw Error('source scheduling failed');scan(true);schedule();");
    let input = |html: &str| json!({"html":html,"steps":[{"reply":"rows"}],"replyBody":"[]"});
    let seen = page_input(&input(&broken));
    assert_eq!(seen["scans"], 2);
    assert_eq!(seen["frames"][1]["failure"], "source scheduling failed");
    let retry = "?(failedTurn(apply)";
    assert_eq!(broken.matches(retry).count(), 1);
    let seen = page_input(&input(&broken.replace(
        retry,
        "?(turn(apply({failure:['error',turn.error.message,'']}))",
    )));
    assert_eq!(seen["scans"], 3);
}

#[test]
#[ignore = "hourly: requests index used only by a joined handler matches engine"]
fn requests_index_used_only_by_a_joined_handler_matches_engine() {
    let source = include_str!("../../apps/web-fixture/requests/joined-handler-index.contract");
    let mut e = boot(source);
    e.open("/").unwrap();
    let work = e.take_work();
    assert_eq!(work.len(), 1);
    let body = r#"[{"id":1,"title":"first"},{"id":2,"title":"second"}]"#;
    e.deliver(
        &work[0].capability,
        Reply::Response {
            status: 200,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        },
    );
    let Answered::Node(Some(node)) = e
        .sync(Question::Find {
            test_id: "row-2".into(),
        })
        .unwrap()
    else {
        panic!("row")
    };
    e.post(Event::Press { node });
    assert_eq!(e.run(), Verdict::Accepted);
    let Answered::Node(Some(node)) = e
        .sync(Question::Find {
            test_id: "chosen".into(),
        })
        .unwrap()
    else {
        panic!("chosen")
    };
    let Answered::Texts(expected) = e.sync(Question::Text { node }).unwrap() else {
        panic!("text")
    };
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let shifted = source.replace("pick(i)", "pick(i + 1)");
    let seen = joined_indices(&out, &shifted, body, "handler");
    assert_eq!(seen[0]["chosen"], expected.join(""));
    assert_ne!(seen[1], seen[0]);
    assert_eq!(seen[1]["chosen"], "2");
}

#[test]
#[ignore = "hourly: requests numeric wire matches runner"]
fn requests_numeric_wire_matches_runner() {
    let fixture = include_str!("request-values.contract");
    let origin =
        std::env::var("EXACT_REQUESTS_ORIGIN").unwrap_or("https://requests.example".into());
    let mut cases = Vec::new();
    let mut failures = Vec::new();
    for (literal, number) in [
        ("24", "24"),
        ("24.5", "24.5"),
        ("-0", "0"),
        ("9007199254740993", "9007199254740992"),
        ("1000000000000000100", "1000000000000000100"),
        ("1e21", "1e+21"),
        ("1e20", "100000000000000000000"),
        ("1e16", "10000000000000000"),
        ("1e-5", "0.00001"),
        ("1e-6", "0.000001"),
        ("1e-7", "1e-7"),
        ("-24", "-24"),
    ] {
        let source = fixture
            .replace("https://requests.example", &origin)
            .replace("${24}", &format!("${{{literal}}}"))
            .replace("values=[24, 24.5]", &format!("values=[{literal}, 24.5]"))
            .replace(
                "draft, 24, draft.absent",
                &format!("draft, {literal}, draft.absent"),
            );
        let mut engine = boot(&source);
        engine.open("/").unwrap();
        let work = engine.take_work();
        assert_eq!(work.len(), 1);
        let native = request(&work[0]);
        let Answered::Node(Some(node)) = engine
            .sync(Question::Find {
                test_id: "numeric-text".into(),
            })
            .unwrap()
        else {
            panic!("numeric text")
        };
        let Answered::Texts(text) = engine.sync(Question::Text { node }).unwrap() else {
            panic!("numeric text")
        };
        assert_eq!(text.join(""), number);
        let expected = format!(
            r#"{{"after":null,"alpha":{number},"payload":{{"absent":null,"present":"yes","values":[{number},24.5],"zeta":"quote\" slash\\ line\n tab\t é"}},"zeta":"a/b ?"}}"#
        );
        let (result, out, _dir) = publication(&source);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let html = std::fs::read_to_string(out.join("index.html")).unwrap();
        let seen = page_input(&json!({"html":html,"steps":[]}));
        if native["body"] != expected || seen["requests"][0]["body"] != expected {
            failures.push(format!(
                "{literal}: expected {expected}; runner {}; page {}",
                native["body"], seen["requests"][0]["body"]
            ));
        }
        let history = if ["24", "24.5", "1e21"].contains(&literal) {
            let source = include_str!("request-history.contract")
                .replace("amount = 24", &format!("amount = {literal}"));
            let (result, out, _dir) = publication(&source);
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
            Some(std::fs::read_to_string(out.join("index.html")).unwrap())
        } else {
            None
        };
        cases.push(json!({"literal":literal,"number":number,"html":html,"history":history,"request":native,"body":expected}));
    }
    if let Some(path) = std::env::var_os("EXACT_REQUEST_VALUES_RECORD") {
        std::fs::write(path, json!(cases).to_string()).unwrap();
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    println!("REQUEST_VALUES=12 raw bodies match runner and finite-number reference");
}

#[test]
fn requests_graphql_native_variables_keep_integer_tokens() {
    let source = include_str!("request-values.contract")
        .replace("  method \"POST\"\n", "")
        .replace(
            "  body json",
            "  graphql \"query($alpha: Int!) { answer(first: $alpha) { title } }\"",
        );
    let mut e = boot(&source);
    e.open("/").unwrap();
    let work = e.take_work();
    assert_eq!(work.len(), 1);
    let body = String::from_utf8(work[0].body.clone()).unwrap();
    assert!(
        body.contains(r#""variables":{"after":null,"alpha":24,"payload":{"absent":null"#),
        "{body}"
    );
    assert!(!body.contains("24.0"));
    assert!(body.starts_with(r#"{"query":"query($alpha: Int!)"#));
}

/// The engine's requests and frames when `body` answers the read, the write the button
/// sends, and the refresh a saved write starts.
fn graphql_journey(source: &str, body: &str) -> Value {
    let mut e = boot(source);
    e.open("/").unwrap();
    let mut work = e.take_work();
    let mut requests: Vec<_> = work.iter().map(request).collect();
    let mut frames = vec![texts(&mut e)];
    let mut steps = vec![];
    let mut pressed = false;
    loop {
        if !work.is_empty() {
            let reply = Reply::Response {
                status: 200,
                headers: vec![],
                body: body.as_bytes().to_vec(),
            };
            assert_eq!(
                e.deliver(&work.remove(0).capability, reply),
                Verdict::Accepted
            );
            steps.push(json!({"reply":"body"}));
        } else if !pressed {
            pressed = true;
            let Answered::Node(Some(node)) = e
                .sync(Question::Find {
                    test_id: "save".into(),
                })
                .unwrap()
            else {
                panic!("button")
            };
            assert_eq!(e.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(e.run(), Verdict::Accepted);
            steps.push(json!({"press":"save"}));
        } else {
            break;
        }
        let next = e.take_work();
        requests.extend(next.iter().map(request));
        work.extend(next);
        frames.push(texts(&mut e));
    }
    json!({"requests":requests,"frames":frames,"steps":steps})
}

#[test]
fn requests_graphql_operations_and_errors_match_engine() {
    let source = include_str!("request-graphql.contract");
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    for (body, read, saved) in [
        (
            r#"{"data":{"answer":{"title":"reply"},"rename":{"title":"renamed"}}}"#,
            "",
            "",
        ),
        (
            r#"{"errors":[{"message":"No such answer","extensions":{"code":"NOT_FOUND"}},{"message":"second"}],"data":null}"#,
            "read: No such answer|NOT_FOUND",
            "write: No such answer|NOT_FOUND",
        ),
        (
            r#"{"errors":[{"extensions":{"code":7}}],"data":{"answer":{"title":"partial"},"rename":{"title":"partial"}}}"#,
            "read: the GraphQL operation failed|",
            "write: the GraphQL operation failed|",
        ),
        (
            r#"{"errors":[],"data":{"answer":{"title":"none failed"},"rename":{"title":"renamed"}}}"#,
            "",
            "",
        ),
    ] {
        let want = graphql_journey(source, body);
        let last = want["frames"].as_array().unwrap().last().unwrap();
        assert_eq!(
            (last["failure"].as_str(), last["broken"].as_str()),
            (Some(read), Some(saved))
        );
        let query = want["requests"][0]["body"].as_str().unwrap();
        assert!(query.starts_with(
            r#"{"query":"query($first: Int!) { answer(first: $first, note: \"</script>\")"#
        ));
        assert!(query.ends_with(r#""variables":{"first":24}}"#), "{query}");
        let seen = page_input(&json!({"html":html,"steps":want["steps"],"replyBody":body}));
        assert!(compare(&want, &seen), "want {want}\nseen {seen}");
    }
    assert_eq!(
        html.matches("</script>").count(),
        html.matches("<script>").count()
    );
}

#[test]
#[ignore = "hourly: seeded requests number work is one format per numeric leaf"]
fn seeded_requests_number_work_is_one_format_per_numeric_leaf() {
    fn attach(text: &str, from: &str, to: &str) -> Result<String, &'static str> {
        if text.matches(from).count() != 1 {
            return Err("counter hook needs exactly one match");
        }
        Ok(text.replace(from, to))
    }
    for missing in ["absent", "return String(n)return String(n)"] {
        assert!(attach(missing, "return String(n)", "return $number(n)").is_err());
    }
    // One request formats N list numbers and its one scalar, independent of M
    // retained values. A repeated format is excess work even if bytes agree.
    for count in [8, 64] {
        for retained in [8, 512] {
            let numbers = vec!["24"; count].join(",");
            let kept = vec!["0"; retained].join(",");
            let source = include_str!("request-values.contract")
                .replace("values=[24, 24.5]", &format!("values=[{numbers}]"))
                .replace(
                    "  state draft",
                    &format!("  state kept = [{kept}]\n  state draft"),
                )
                .replace(
                    "      text answer.title",
                    "      text `${kept.length}` testId=\"retained\"\n      text answer.title",
                );
            let (result, out, _dir) = publication(&source);
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
            let html = std::fs::read_to_string(out.join("index.html")).unwrap();
            let anchor = "return String(n)";
            assert_eq!(html.matches(anchor).count(), 1);
            assert_eq!(html.matches("function $jsonNumber").count(), 1);
            let instrument = "function $number(n){globalThis.numberWrites=(globalThis.numberWrites||0)+1;return String(n)}";
            let measured = attach(
                &attach(&html, anchor, "return $number(n)").unwrap(),
                "function $jsonNumber",
                &(instrument.to_owned() + "function $jsonNumber"),
            )
            .unwrap();
            let start = std::time::Instant::now();
            let seen = page_input(&json!({"html":measured,"steps":[],"ids":["retained"]}));
            assert_eq!(seen["frames"][0]["retained"], retained.to_string());
            assert_eq!(seen["requests"].as_array().unwrap().len(), 1);
            assert_eq!(seen["numberWrites"], count + 1);
            let bad = page_input(
                &json!({"html":attach(&measured,"return $number(n)","return ($number(n),$number(n))").unwrap(),"steps":[]}),
            );
            assert_eq!(seen["requests"], bad["requests"]);
            assert!(bad["numberWrites"].as_u64().unwrap() > (count + 1) as u64);
            println!("REQUEST_NUMBER_WORK=N:{count}, M:{retained}, formats:{}, bound:{}, elapsed_ms:{:.3}, excess seed refused", seen["numberWrites"], count+1, start.elapsed().as_secs_f64()*1000.);
        }
    }
}

#[test]
#[ignore = "hourly: requests present optional and missing argument follow runner admission"]
fn requests_present_optional_and_missing_argument_follow_runner_admission() {
    let source = include_str!("request-values.contract")
        .replace("draft, 24, draft.absent", "draft, 24, draft.present");
    let mut e = boot(&source);
    e.open("/").unwrap();
    let work = e.take_work();
    let body = String::from_utf8(work[0].body.clone()).unwrap();
    assert!(body.starts_with(r#"{"after":"yes","alpha":24,"#));
    let (result, out, _dir) = publication(&source);
    assert_eq!(result.exit_code, 0);
    let seen = page_input(
        &json!({"html":std::fs::read_to_string(out.join("index.html")).unwrap(),"steps":[]}),
    );
    assert_eq!(seen["requests"][0]["body"], body);
    let plan = contract::compile(&source).unwrap();
    let args = [
        exact_plan::Value::str("a"),
        exact_plan::Value::Record(
            vec![
                exact_plan::Value::str("nested"),
                exact_plan::Value::List(vec![exact_plan::Value::Number(24.)].into()),
                exact_plan::Value::Option(None),
                exact_plan::Value::Option(Some(exact_plan::Value::str("yes").into())),
            ]
            .into(),
        ),
        exact_plan::Value::Number(24.),
    ];
    // Missing is refused before transport; it is distinct from the typed none above.
    assert!(
        matches!(exact_data_seam::declared_request(&plan, "read", &args, |_| None),
        Err(exact_data_seam::DataError::BadArguments(message)) if message.contains("argument 4 is missing"))
    );
}

#[test]
#[ignore = "hourly: requests mutation numeric forms match runner"]
fn requests_mutation_numeric_forms_match_runner() {
    for number in ["24", "24.5", "1e21"] {
        let source = SOURCE.replace("draft, 1)", &format!("draft, {number})"));
        let want = journey(&source);
        let (result, out, _dir) = publication(&source);
        assert_eq!(result.exit_code, 0);
        let html = std::fs::read_to_string(out.join("index.html")).unwrap();
        assert!(
            compare(&want, &page(&html, &want["steps"])),
            "{number}: raw read and mutation bodies"
        );
    }
}
