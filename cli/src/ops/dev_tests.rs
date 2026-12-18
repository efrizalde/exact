use super::*;
use std::io::{Read, Write};
use std::net::TcpStream;

fn temp_dir(tag: &str) -> PathBuf {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("exact3-dev-{tag}-{}-{now}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn dev_products_stay_out_of_gate_inputs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let runner = MacosRunner::new(root.join("apps/hello"));
    assert_eq!(
        runner.cache_dir,
        root.join("target/dev-macos/apps/hello/host")
    );
    let nested = root.join("apps/group/hello");
    assert_ne!(runner.cache_dir, dev_cache(&nested, "dev-macos"));
    let external = Path::new("other/apps/hello");
    assert_eq!(
        dev_cache(external, "dev-web"),
        external.join(".exact/dev-web")
    );
}

pub(super) fn replace_preserving_time(staged: &Path, path: &Path) {
    let before = fs::metadata(path).unwrap();
    let time = before.modified().unwrap();
    assert_eq!(before.len(), fs::metadata(staged).unwrap().len());
    fs::File::options()
        .write(true)
        .open(staged)
        .unwrap()
        .set_modified(time)
        .unwrap();
    fs::rename(staged, path).unwrap();
    assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), time);
}

pub(super) fn http_get(port: u16, path: &str) -> (u16, String, String) {
    http_get_on(TcpStream::connect(("127.0.0.1", port)).unwrap(), path)
}

fn http_get_on(mut stream: TcpStream, path: &str) -> (u16, String, String) {
    let port = stream.peer_addr().unwrap().port();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    (status, head.to_string(), body.to_string())
}

const SAMPLE_MANIFEST: &str =
    r#"{"name":"Example","app":{"id":"com.exact.example","name":"Example"}}"#;

const SAMPLE_APP: &str = r#"component Example
  view
    text "Hello dev" testId="greeting"
"#;

const ROUTED_APP: &str = r#"routes nav:
  home "/" render=build:
    about "/about" render=build
    item "/items/:id"
  notfound render=build
  redirect "/old/:id" -> item
  redirect "/info" -> about

component Example:
  view:
    main:
      if top(nav).name == "home":
        text "Home screen"
      elif top(nav).name == "about":
        text "About screen"
      elif top(nav).name == "item":
        text "Item detail"
      else:
        text "Not found"
"#;

#[test]
fn dev_refuses_missing_app_contract() {
    let dir = temp_dir("no-app");
    let env = crate::run(&["dev".into(), "--once".into()], &dir);
    assert_eq!(env.verdict, Verdict::Usage);
    assert_eq!(env.findings[0].id, "dev.no-app");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_refuses_pick_with_once_or_web() {
    let dir = temp_dir("pick-refused");
    fs::write(dir.join("app.contract"), SAMPLE_APP).unwrap();
    fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();

    let env_once = crate::run(&["dev".into(), "--once".into(), "--pick".into()], &dir);
    assert_eq!(env_once.verdict, Verdict::Environment);
    assert_eq!(env_once.findings[0].id, "dev.refused");

    let env_web = crate::run(
        &["dev".into(), "web".into(), "--pick".into(), "--once".into()],
        &dir,
    );
    assert_eq!(env_web.verdict, Verdict::Environment);
    assert_eq!(env_web.findings[0].id, "dev.refused");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_once_builds_and_returns_valid_envelope() {
    let dir = temp_dir("once");
    fs::write(dir.join("app.contract"), SAMPLE_APP).unwrap();
    fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();
    let env = crate::run(&["dev".into(), "--once".into()], &dir);
    assert_eq!(env.verdict, Verdict::Pass, "{:#?}", env.findings);
    assert_eq!(env.result["url"], Value::Null);
    assert_eq!(env.result["rebuilds"], json!(1));
    assert_eq!(env.result["interactive"], json!(false));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_server_serves_pages_routes_redirects_404_and_reload_script() {
    let dir = temp_dir("routes");
    fs::write(dir.join("app.contract"), ROUTED_APP).unwrap();
    fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();
    let mut server = DevServer::bind(dir.clone(), Some(0)).unwrap();
    let built = server.rebuild();
    assert!(built.passed, "{}", built.summary);

    let port = server.port();
    let (status, _, version1) = http_get(port, "/__exact_dev/version");
    assert_eq!(status, 200);
    assert_eq!(version1, built.revision);

    let (status, _, root_html) = http_get(port, "/");
    assert_eq!(status, 200);
    assert!(root_html.contains(&format!("/__exact_dev/version?{version1}")));

    let (status, _, item_html) = http_get(port, "/items/42");
    assert_eq!(status, 200);
    assert!(item_html.contains("/__exact_dev/version"));

    for (from, status, to) in [
        ("/%61%62%6F%75%74", 308, "/about"),
        ("/info", 302, "/about"),
        ("/old/red%20bag?q=2", 302, "/items/red%20bag?q=2"),
    ] {
        let (actual, headers, _) = http_get(port, from);
        assert_eq!(actual, status);
        assert!(headers
            .lines()
            .any(|line| line == format!("Location: {to}")));
    }

    let (status, _, not_found_html) = http_get(port, "/does/not/exist");
    assert_eq!(status, 404);
    assert!(not_found_html.contains("/__exact_dev/version"));

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_server_advances_version_on_error_and_recovers_on_fix() {
    let dir = temp_dir("error-recover");
    fs::write(dir.join("app.contract"), SAMPLE_APP).unwrap();
    fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();
    let mut server = DevServer::bind(dir.clone(), Some(0)).unwrap();
    let ok1 = server.rebuild();
    assert!(ok1.passed, "{}", ok1.summary);

    // Introduce a compile error and verify revision advances and 500 error page serves with reload hook.
    fs::write(
        dir.join("app.contract"),
        "component Broken\n  view\n    unknown_tag\n",
    )
    .unwrap();
    let fail = server.rebuild();
    assert!(!fail.passed);
    assert_ne!(fail.revision, ok1.revision);

    let (status, _, err_body) = http_get(server.port(), "/");
    assert_eq!(status, 500);
    assert!(err_body.contains("Exact dev: build failed"));
    assert!(err_body.contains(&format!("/__exact_dev/version?{}", fail.revision)));

    let previous = format!("/__exact_dev/version?{}", ok1.revision);
    let (_, _, ver_fail) = http_get(server.port(), &previous);
    assert_eq!(ver_fail, fail.revision);

    // Repair the file and verify the server recovers with a third revision.
    fs::write(dir.join("app.contract"), SAMPLE_APP).unwrap();
    let ok2 = server.rebuild();
    assert!(ok2.passed, "{}", ok2.summary);
    assert_ne!(ok2.revision, fail.revision);

    let (status, _, ok_body) = http_get(server.port(), "/");
    assert_eq!(status, 200);
    assert!(ok_body.contains(&format!("/__exact_dev/version?{}", ok2.revision)));

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_watch_detects_edits_and_new_optional_files() {
    let dir = temp_dir("watch");
    fs::write(dir.join("app.contract"), SAMPLE_APP).unwrap();
    let mut inputs = InputWatch::new(&dir);
    let mut builds = 0;
    inputs.rebuild(true, |_| {
        builds += 1;
        if builds == 1 {
            // Adding an optional input during a manual build needs one follow-up.
            fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();
        }
    });
    assert_eq!(builds, 2);

    let mut server = DevServer::bind(dir.clone(), Some(0)).unwrap();
    let mut publications = Vec::new();
    fs::create_dir_all(dir.join("components/strings")).unwrap();
    inputs.rebuild(false, |_| panic!("unrelated empty directory rebuilt"));

    let locales = dir.join("strings");
    fs::create_dir(&locales).unwrap();
    inputs.rebuild(false, |_| publications.push(server.rebuild()));
    fs::remove_dir(locales).unwrap();
    inputs.rebuild(false, |_| publications.push(server.rebuild()));
    assert_eq!(publications.len(), 2);
    assert!(!publications[0].passed);
    assert!(publications[0].summary.contains("strings/en.json"));
    assert!(publications[1].passed, "{}", publications[1].summary);
    drop(server);

    fs::create_dir_all(dir.join(".exact/dev-web")).unwrap();
    let staged = dir.join(".exact/dev-web/marker");
    fs::write(&staged, SAMPLE_MANIFEST.replace("Example", "Updated")).unwrap();
    inputs.rebuild(false, |_| panic!("build output triggered a reload"));

    let path = dir.join("app.json");
    replace_preserving_time(&staged, &path);
    inputs.rebuild(false, |_| builds += 1);
    assert_eq!(builds, 3);

    fs::remove_file(dir.join("app.json")).unwrap();
    let before = builds;
    inputs.rebuild(false, |_| builds += 1);
    assert_eq!(builds, before + 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_server_enforces_host_origin_line_bounds_symlinks_and_concurrency() {
    let dir = temp_dir("hardened");
    fs::write(dir.join("app.contract"), SAMPLE_APP).unwrap();
    fs::write(dir.join("app.json"), SAMPLE_MANIFEST).unwrap();
    let mut server = DevServer::bind(dir.clone(), Some(0)).unwrap();
    let built = server.rebuild();
    assert!(built.passed, "{}", built.summary);
    let port = server.port();

    let send_raw = |raw: &[u8]| -> u16 {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let _ = stream.write_all(raw);
        let mut resp = String::new();
        let _ = stream.read_to_string(&mut resp);
        resp.lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    };

    // 1. DNS-rebinding Host and cross-origin Origin headers are refused with 403.
    assert_eq!(
        send_raw(format!("GET / HTTP/1.1\r\nHost: evil.example:{port}\r\n\r\n").as_bytes()),
        403
    );
    assert_eq!(
        send_raw(
            format!(
                "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://evil.example\r\n\r\n"
            )
            .as_bytes()
        ),
        403
    );
    assert_eq!(send_raw(b"GET / HTTP/1.1\r\n\r\n"), 400);

    // 2. Oversized header line without newline is bounded and refused with 431.
    let mut huge = b"GET /".to_vec();
    huge.resize(16 * 1024, b'a');
    assert_eq!(send_raw(&huge), 431);

    // 3. Symlink inside gen-N pointing outside is refused (404).
    #[cfg(unix)]
    {
        let outside = dir.join("secret.txt");
        fs::write(&outside, "secret-data").unwrap();
        let gen1 = fs::read_dir(dir.join(".exact/dev-web"))
            .unwrap()
            .flatten()
            .map(|e| e.path().join("gen-1"))
            .find(|p| p.is_dir())
            .unwrap();
        std::os::unix::fs::symlink(&outside, gen1.join("leak.txt")).unwrap();
        let (status, _, body) = http_get(port, "/leak.txt");
        assert_eq!(status, 404);
        assert!(!body.contains("secret-data"));
    }

    // 4. An idle open TCP connection must not block another client for 2 seconds.
    let idle = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let t0 = std::time::Instant::now();
    let (status, _, version) = http_get(port, "/__exact_dev/version");
    assert_eq!(status, 200);
    assert_eq!(version, built.revision);
    assert!(
        t0.elapsed() < Duration::from_secs(1),
        "concurrent request stalled behind idle connection: {:?}",
        t0.elapsed()
    );
    // A browser can open a connection before an edit and send the request afterwards.
    let latest = server.rebuild();
    assert_eq!(http_get_on(idle, "/__exact_dev/version").2, latest.revision);

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn macos_publication_explains_the_last_build_without_running_it() {
    let dir = temp_dir("why-mac");
    let why = || crate::run(&["why".into(), "macos/publication".into()], &dir);
    assert_eq!(why().findings[0].id, "session.why-unanswered");
    let cache = dev_cache(&dir, "dev-macos");
    fs::create_dir_all(&cache).unwrap();
    let record = cache.join("host-decision.json");
    for action in ["reused", "dedicated", "rebuilt"] {
        let build = json!({"action":action, "missing":["store"], "reason":"archive"});
        fs::write(&record, build.to_string()).unwrap();
        let out = why();
        assert_eq!(out.verdict, Verdict::Pass, "{:?}", out.findings);
        assert_eq!(out.result["why"]["build"], build);
        assert_eq!(fs::read_to_string(&record).unwrap(), build.to_string());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_inexpensive_mac_scans_use_the_terminal_tick() {
    assert_eq!(
        poll_interval(true, Duration::from_micros(500)).as_millis(),
        100
    );
    assert_eq!(
        poll_interval(true, Duration::from_millis(2)).as_millis(),
        300
    );
    assert_eq!(poll_interval(false, Duration::ZERO).as_millis(), 300);
}
