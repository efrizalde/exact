use super::*;
use exact_op::Verdict;
use std::path::Path;

#[path = "../tests/support/bun.rs"]
pub(crate) mod bun;

fn options(app: &Path, out: &Path) -> Build {
    Build {
        app: app.into(),
        out: out.into(),
        development: false,
        fragment: None,
    }
}

fn hello() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/hello")
}

#[test]
fn source_to_document_and_provenance() {
    let temp = tempfile::tempdir().unwrap();
    let mut dev = options(&hello(), &temp.path().join("dev"));
    dev.development = true;
    let result = build(&dev);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let release = options(&hello(), &temp.path().join("release"));
    assert_eq!(build(&release).verdict, Verdict::Pass);
    let bytes = std::fs::read(dev.out.join("index.html")).unwrap();
    assert_ne!(
        bytes,
        std::fs::read(release.out.join("index.html")).unwrap()
    );
    assert!(!release.out.join("provenance.json").exists());
    let html = String::from_utf8(bytes).unwrap();
    assert!(html.contains("Hello world</div>"), "{html}");
    assert!(html.contains("r.sessionHost="));
    let release_bytes = std::fs::read(release.out.join("index.html")).unwrap();
    eprintln!(
        "HELLO_SURFACE_BYTES={} development={} release={}",
        html.len() - release_bytes.len(),
        html.len(),
        release_bytes.len()
    );
    let source = std::fs::read_to_string(hello().join("app.contract")).unwrap();
    let range = why(&dev.out, "/#0").unwrap();
    assert_eq!(&source[range.start..range.end], "text \"Hello world\"");
    assert_eq!(range.file, "hello/app.contract");
    assert!(why(&release.out, "/#0").unwrap_err().contains("--dev"));
    assert_eq!(
        result.receipt.input["inputs_sha256"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
    assert_eq!(result.artifacts.len(), 3);
}

#[test]
fn icons_and_install_manifest_publish_with_or_without_an_empty_head() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    let request = options(app, &app.join("site"));
    std::fs::copy(hello().join("app.contract"), app.join("app.contract")).unwrap();
    std::fs::create_dir(app.join("assets")).unwrap();
    let icon = br#"<svg xmlns="http://www.w3.org/2000/svg"/>"#;
    std::fs::write(app.join("assets/icon.svg"), icon).unwrap();
    let publish = |web: serde_json::Value| {
        let manifest = json!({
            "app": {"id": "dev.exact.test", "name": "Test"},
            "start_url": "/",
            "icons": [{"src": "assets/icon.svg"}],
            "host": {"web": web},
        });
        std::fs::write(app.join("app.json"), manifest.to_string()).unwrap();
        prepare(&request).unwrap().files
    };
    let files = publish(json!({}));
    let empty = publish(json!({"head": []}));
    assert!(
        files == empty,
        "omitted head produced {:?}, empty head produced {:?}",
        files.keys(),
        empty.keys()
    );

    let html = std::str::from_utf8(&files["index.html"]).unwrap();
    let href = |rel: &str| {
        let prefix = format!(r#"rel="{rel}" href="/"#);
        let (_, url) = html.split_once(&prefix).unwrap();
        url.split_once('"').unwrap().0
    };
    assert_eq!(files[href("icon")], icon);
    let install: serde_json::Value = serde_json::from_slice(&files[href("manifest")]).unwrap();
    assert_eq!(install["icons"][0]["src"], format!("/{}", href("icon")));
}

#[test]
fn handler_refusal_names_command_range_and_fix_and_preserves_output() {
    let temp = tempfile::tempdir().unwrap();
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/active");
    let request = options(&app, &temp.path().join("site"));
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Findings);
    let d = &result.findings[0];
    assert_eq!(d.id, "web.static-required", "{d:?}");
    assert!(d.message.contains("Command focus"), "{d:?}");
    assert_eq!(d.actual.as_deref(), Some("handler:0"));
    let range = d.range.as_ref().unwrap();
    assert!(range.file.ends_with("active.contract"));
    let imported = std::fs::read_to_string(app.join("active.contract")).unwrap();
    assert_eq!(&imported[range.start..range.end], "focus");
    assert!(!d.fixes.is_empty());
    assert!(!request.out.exists());
    let repaired = temp.path().join("app");
    std::fs::create_dir(&repaired).unwrap();
    std::fs::copy(app.join("app.json"), repaired.join("app.json")).unwrap();
    std::fs::copy(app.join("repaired.contract"), repaired.join("app.contract")).unwrap();
    assert_eq!(
        build(&options(&repaired, &request.out)).verdict,
        Verdict::Pass
    );
    std::fs::copy(app.join("app.contract"), repaired.join("app.contract")).unwrap();
    std::fs::write(
        repaired.join("active.contract"),
        "component Active\n  view\n    text missing\n",
    )
    .unwrap();
    let invalid = build(&options(&repaired, &temp.path().join("invalid")));
    assert_eq!(invalid.verdict, Verdict::Findings);
    assert_eq!(
        invalid.findings[0].range.as_ref().unwrap().file,
        "active.contract"
    );
}

#[test]
fn authored_css_stays_css_and_markup_is_escaped() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"<Title>","lang":"fr","app":{"id":"dev.exact.test","name":"Test"}}"#,
    )
    .unwrap();
    std::fs::write(app.join("app.contract"), "component App\n  view\n    column width=\"50%\" padding=12\n      text \"<script> & hello\" font-size=\"2rem\"\n").unwrap();
    let request = options(&app, &temp.path().join("out"));
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    for expected in [
        "width:50%;",
        "padding:12px;",
        "font-size:2rem;",
        "&lt;script&gt; &amp; hello",
        "lang=\"fr\"",
        "&lt;Title&gt;",
    ] {
        assert!(html.contains(expected), "{expected}: {html}");
    }
}

#[test]
fn refusal_precedes_existing_output_and_invalid_mount_changes() {
    let temp = tempfile::tempdir().unwrap();
    let mut request = options(&hello(), &temp.path().join("out"));
    std::fs::create_dir(&request.out).unwrap();
    std::fs::write(request.out.join("keep"), "kept").unwrap();
    assert_eq!(build(&request).verdict, Verdict::Environment);
    request.fragment = Some("x){}body{display:none}".into());
    assert_eq!(build(&request).verdict, Verdict::Usage);
    assert_eq!(
        std::fs::read_to_string(request.out.join("keep")).unwrap(),
        "kept"
    );
}

#[test]
fn literal_static_routes_have_their_own_documents() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::copy(hello().join("app.json"), app.join("app.json")).unwrap();
    std::fs::write(app.join("app.contract"), "routes nav\n  tab home \"/\" render=build\n  tab about \"/about\" render=build\n  notfound render=build\ncomponent App\n  view\n    text \"Hello world\"\n").unwrap();
    let request = options(&app, &temp.path().join("site"));
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    assert_eq!(
        std::fs::read(request.out.join("index.html")).unwrap(),
        std::fs::read(request.out.join("about/index.html")).unwrap()
    );
    assert!(request.out.join("404.html").is_file());
}

#[path = "../tests/support/standalone-actions.rs"]
mod standalone_actions;

#[test]
fn an_app_name_titles_a_package_free_publication() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    std::fs::copy(hello().join("app.contract"), app.join("app.contract")).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"example.hello","name":"Nested title"}}"#,
    )
    .unwrap();
    for (mode, development) in [("release", false), ("development", true)] {
        let out = app.join(mode);
        let mut request = options(app, &out);
        request.development = development;
        let result = build(&request);
        assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
        assert!(std::fs::read_to_string(out.join("index.html"))
            .unwrap()
            .contains("<title>Nested title</title>"));
    }
}

#[test]
fn counter_closure_ratchet() {
    use std::io::Write;
    let temp = tempfile::tempdir().unwrap();
    let app = recorded::root().join("apps/web-fixture/counter");
    let site = temp.path().join("site");
    let result = build(&options(&app, &site));
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    recorded::assert_script_free(&std::fs::read(site.join("index.html")).unwrap());
    let html = std::fs::read_to_string(site.join("counter/index.html")).unwrap();
    assert_eq!(html.matches("<script>").count(), 2);
    let script = recorded::inline_scripts(&html);
    let limits = &recorded::ratchets()["counter"];
    for (raw, brotli, source, bound) in [
        ("raw", "brotli", &html, 3072),
        ("script", "script_brotli", &script, 1024),
    ] {
        let mut compressed = Vec::new();
        brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22)
            .write_all(source.as_bytes())
            .unwrap();
        for (key, count) in [(raw, source.len()), (brotli, compressed.len())] {
            let limit = limits[key].as_integer().unwrap() as usize;
            println!("counter.{key} = {count}");
            assert!(count <= limit, "counter.{key} = {count} exceeds {limit}");
        }
        assert!(compressed.len() < bound);
    }
}

#[test]
fn read_only_bindings_omit_unused_transaction_helpers() {
    let temp = tempfile::tempdir().unwrap();
    let app = recorded::root().join("apps/web-fixture/state-inputs");
    let site = temp.path().join("site");
    let result = build_unmeasured(&options(&app, &site));
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(site.join("index.html")).unwrap();
    assert!(html.contains("function deliver(") && html.contains("function derived("));
    let dead = ["function region(", "function schedule(", "const equal="]
        .into_iter()
        .filter(|helper| html.contains(helper))
        .collect::<Vec<_>>();
    assert!(dead.is_empty(), "unused helpers {dead:?}");
}
