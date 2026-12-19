const _: &str = include_str!("../ratchets/hello.toml");
const _: &str = include_str!("../ratchets/two_copies.toml");
#[path = "support/feed.rs"]
mod feed;
#[allow(dead_code)]
#[path = "support/records.rs"]
mod recorded;
#[allow(dead_code)]
#[path = "support/refusals.rs"]
mod refusals;
#[path = "support/repeated.rs"]
mod repeated;
#[path = "support/saves.rs"]
mod saves;
#[path = "support/saves_product.rs"]
mod saves_product;
mod support;

use exact_plan_analysis::viewport::Viewport;
use recorded::assert_script_free;
#[path = "support/core_engine.rs"]
mod core_engine;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

fn oracle(path: &str) -> Vec<u8> {
    let values: Vec<f32> = path
        .split_once('?')
        .unwrap()
        .1
        .split('&')
        .map(|pair| pair.split_once('=').unwrap().1.parse().unwrap())
        .collect();
    let [width, height, advance, line]: [f32; 4] = values.try_into().unwrap();
    let plan = contract::compile_path(&support::hello().join("app.contract")).unwrap();
    let snap = exact_core_engine::project_static_snapshot(&plan, &[]).unwrap();
    let tree = snap.tree();
    let snap_root = tree.roots()[0];
    let mut frames = std::collections::HashMap::new();
    contract::testing::compute_layout_with_text(
        tree,
        snap_root,
        width,
        height,
        Some((advance, line)),
        &mut frames,
    )
    .unwrap();
    let frame = frames.get(&snap_root).copied().unwrap_or_default();
    serde_json::to_vec(
        &serde_json::json!({"x":frame.x,"y":frame.y,"width":frame.width,"height":frame.height}),
    )
    .unwrap()
}

fn layout_defaults_site(site: &std::path::Path) {
    let app = support::hello()
        .with_file_name("web-fixture")
        .join("layout-defaults");
    let plan = contract::compile_path(&app.join("app.contract")).unwrap();
    let frames = [("/", true), ("/rebuilt", false)].map(|(route, change)| {
        let mut runner = core_engine::TestRunner::boot(
            plan.clone(),
            (),
            Viewport {
                width: 800.into(),
                height: 600.into(),
                ..Default::default()
            },
            route,
        )
        .unwrap();
        let node = |runner: &core_engine::TestRunner<()>, name| {
            let key = runner.kernel().find_first_by_test_id(name).unwrap();
            runner.kernel().node_by_key(key).unwrap().id
        };
        if change {
            assert!(runner.kernel().find_first_by_test_id("heading").is_none());
            assert!(runner.kernel().find_first_by_test_id("bordered").is_none());
            runner
                .dispatch(
                    node(&runner, "change"),
                    core_engine::TestEvent::Input("After".into()),
                )
                .unwrap();
        }
        let root = runner.kernel().roots()[0];
        let frames = runner.layout_frames(root, 800., 600.).unwrap();
        let frame = |name| {
            runner
                .kernel()
                .find_by_test_id(name)
                .into_iter()
                .filter_map(|key| frames.get(&key).copied())
                .find(|frame| frame.height > 0.)
                .unwrap_or_else(|| panic!("no visible {name} on {route} after change={change}"))
        };
        [
            frame("heading-row").height,
            frame("bordered").width,
            frame("bordered").height,
            frame("below").y - frame("heading-row").y,
            frame("spaced-row").height,
            frame("budgeted").width,
        ]
    });
    std::fs::write(
        site.join("layout-defaults.json"),
        serde_json::to_vec(&frames).unwrap(),
    )
    .unwrap();
    let embed = site.join("layout-embed-source");
    std::fs::create_dir(&embed).unwrap();
    std::fs::copy(app.join("app.json"), embed.join("app.json")).unwrap();
    std::fs::write(
        embed.join("app.contract"),
        include_str!("fixtures/layout-embed.contract"),
    )
    .unwrap();
    for (mode, development) in [("release", false), ("development", true)] {
        let mut options = support::options(&app, &site.join("layout-defaults").join(mode));
        options.development = development;
        let result = exact_static_web::build(&options);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);

        options.app = embed.clone();
        options.out = site.join("layout-embed").join(mode);
        options.fragment = Some("mount".into());
        let result = exact_static_web::build(&options);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let fragment = std::fs::read_to_string(options.out.join("index.html")).unwrap();
        std::fs::write(
            options.out.join("index.html"),
            format!(
                r#"<!doctype html><meta charset="utf-8"><style>
:where(#mount [data-testid=embed-heading]){{margin-block:12px}}
:where(#mount [data-testid=embed-button]){{box-sizing:border-box}}
:where(#mount [data-testid=spaced]){{margin-block:32px}}
</style><div id="mount"><h2 id="ordinary" data-layout="h">Ordinary HTML</h2>{fragment}</div>"#
            ),
        )
        .unwrap();
    }
}

#[test]
#[ignore = "Bun's browser test starts this std-only server in its own test process"]
fn std_site() {
    let temp = tempfile::tempdir().unwrap();
    let site = temp.path().join("site");
    let result = exact_static_web::build(&support::options(&support::hello(), &site));
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    std::fs::write(site.join("two.html"), support::two_copies(temp.path())).unwrap();
    layout_defaults_site(&site);
    let counter = support::counter_site(temp.path());
    for name in ["index.html", "counter/index.html"] {
        let target = site.join(name);
        if name != "index.html" {
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::copy(counter.join(name), target).unwrap();
        }
    }
    let mut fragments = Vec::new();
    for root in ["left", "right"] {
        let mut request = support::options(
            &support::counter(),
            &temp.path().join(format!("active-{root}")),
        );
        request.fragment = Some(root.into());
        let result = exact_static_web::build(&request);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        fragments.push(std::fs::read_to_string(request.out.join("counter/index.html")).unwrap());
    }
    let two = include_str!("two-copies.html")
        .replace("{{left}}", &fragments[0])
        .replace("{{right}}", &fragments[1]);
    std::fs::write(site.join("active-two.html"), two).unwrap();
    std::fs::write(
        site.join("slice.json"),
        serde_json::to_vec(
            &toml::from_str::<toml::Value>(
                &std::fs::read_to_string(support::counter().join("slice.toml")).unwrap(),
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let variant = support::variant(temp.path());
    let output = support::options(&variant, &site.join("variant"));
    assert_eq!(exact_static_web::build(&output).exit_code, 0);
    std::fs::write(
        output.out.join("slice.json"),
        serde_json::to_vec(
            &toml::from_str::<toml::Value>(
                &std::fs::read_to_string(variant.join("slice.toml")).unwrap(),
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let nested = support::nested(&temp.path().join("nested-app"));
    let output = support::options(&nested, &site.join("nested"));
    assert_eq!(exact_static_web::build(&output).exit_code, 0);
    let plan = contract::compile_path(&nested.join("app.contract")).unwrap();
    let mut engine =
        core_engine::TestRunner::boot(plan, (), Default::default(), "/counter").unwrap();
    let button = engine
        .kernel()
        .find_first_by_test_id("counter-increment")
        .unwrap();
    let button = engine.kernel().node_by_key(button).unwrap().id;
    engine
        .dispatch(button, core_engine::TestEvent::Press)
        .unwrap();
    let count = engine
        .kernel()
        .find_first_by_test_id("counter-value")
        .unwrap();
    let count = engine
        .kernel()
        .node_by_key(count)
        .unwrap()
        .props
        .str(exact_kernel_style::PropId::Text)
        .unwrap();
    std::fs::write(
        site.join("nested-state.json"),
        serde_json::to_vec(count).unwrap(),
    )
    .unwrap();
    let products =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/products");
    let result = exact_static_web::build(&support::options(&products, &site.join("products-site")));
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    std::fs::write(
        site.join("products-slice.json"),
        serde_json::to_vec(
            &toml::from_str::<toml::Value>(
                &std::fs::read_to_string(products.join("slice.toml")).unwrap(),
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let draft = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/draft");
    let result = exact_static_web::build(&support::options(&draft, &site.join("draft-site")));
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    std::fs::write(
        site.join("draft-slice.json"),
        serde_json::to_vec(
            &toml::from_str::<toml::Value>(
                &std::fs::read_to_string(draft.join("slice.toml")).unwrap(),
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let result = exact_static_web::build(&support::options(&feed::app(), &site.join("feed-site")));
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let mut development = support::options(&feed::app(), &site.join("feed-development"));
    development.development = true;
    let result = exact_static_web::build(&development);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    std::fs::write(
        site.join("feed.plan"),
        contract::compile_path(&feed::app().join("app.contract"))
            .unwrap()
            .encode(),
    )
    .unwrap();
    let repeated = repeated::app(temp.path());
    let result = exact_static_web::build(&support::options(&repeated, &site.join("repeated-site")));
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    std::fs::write(
        site.join("repeated.json"),
        serde_json::to_vec(&repeated::trace(&repeated)).unwrap(),
    )
    .unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    if let Some(file) = std::env::var_os("EXACT_WEB_READY") {
        std::fs::write(file, &address).unwrap();
    }
    println!("SITE_URL={address}");
    std::io::stdout().flush().unwrap();
    listen(listener, &site);
}

fn listen(listener: TcpListener, site: &std::path::Path) {
    let stopping = Arc::new(AtomicBool::new(false));
    let mut connections = Vec::new();
    let mut sockets = Vec::new();
    for connection in listener.incoming() {
        let stream = connection.unwrap();
        if stopping.load(Ordering::Acquire) {
            break;
        }
        sockets.push(stream.try_clone().unwrap());
        let site = site.to_owned();
        let stopping = stopping.clone();
        let address = listener.local_addr().unwrap();
        connections.push(std::thread::spawn(move || {
            if serve(stream, &site) {
                stopping.store(true, Ordering::Release);
                let _ = TcpStream::connect(address);
            }
        }));
    }
    for socket in sockets {
        let _ = socket.shutdown(std::net::Shutdown::Both);
    }
    for thread in connections {
        thread.join().unwrap();
    }
}

fn serve(mut stream: TcpStream, site: &std::path::Path) -> bool {
    let mut request = Vec::new();
    let mut chunk = [0u8; 1024];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        let Some(n) = connected(stream.read(&mut chunk)) else {
            return false;
        };
        if n == 0 {
            return false;
        }
        request.extend_from_slice(&chunk[..n]);
        assert!(request.len() < 16_384);
    }
    let request = String::from_utf8(request).unwrap();
    let path = request.split_whitespace().nth(1).unwrap_or("/");
    let stop = path == "/__stop";
    let (status, mime, bytes) = if stop {
        (200, "text/plain", b"Stopped".to_vec())
    } else if path == "/__stdout" {
        println!("FIXTURE_OUTPUT");
        std::io::stdout().flush().unwrap();
        (200, "text/plain", b"Output remains open".to_vec())
    } else if path == "/refusals" {
        let mut payloads = refusals::payloads(&refusals::product());
        payloads.extend(refusals::seeded());
        (
            200,
            "application/json",
            serde_json::to_vec(&payloads).unwrap(),
        )
    } else if path == "/saves-product" {
        (
            200,
            "application/json",
            serde_json::to_vec(&saves_product::product()).unwrap(),
        )
    } else if let Some(hex) = path.strip_prefix("/__saves?") {
        let bytes: Vec<_> = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
            .collect();
        let scenario: saves_product::Scenario = serde_json::from_slice(&bytes).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("app");
        std::fs::create_dir(&app).unwrap();
        std::fs::copy(saves_product::app().join("app.json"), app.join("app.json")).unwrap();
        std::fs::write(app.join("app.contract"), saves_product::source(&scenario)).unwrap();
        let mut options = support::options(&app, &temp.path().join("site"));
        options.development = true;
        let result = exact_static_web::build(&options);
        let mut payload = if result.exit_code == 0 {
            saves::trace(&scenario)
        } else {
            serde_json::json!({})
        };
        payload["html"] = std::fs::read_to_string(options.out.join("index.html"))
            .ok()
            .into();
        payload["findings"] = serde_json::to_value(result.findings).unwrap();
        (
            200,
            "application/json",
            serde_json::to_vec(&payload).unwrap(),
        )
    } else if let Some(hex) = path.strip_prefix("/__product?") {
        let bytes: Vec<_> = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
            .collect();
        let scenario: feed::Scenario = serde_json::from_slice(&bytes).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("app");
        std::fs::create_dir(&app).unwrap();
        std::fs::copy(feed::app().join("app.json"), app.join("app.json")).unwrap();
        std::fs::write(app.join("app.contract"), feed::source(&scenario)).unwrap();
        let plan = contract::compile_path(&app.join("app.contract"))
            .unwrap()
            .encode();
        let options = support::options(&app, &temp.path().join("site"));
        let result = exact_static_web::build(&options);
        let html = std::fs::read_to_string(options.out.join("index.html")).ok();
        (200,"application/json",serde_json::to_vec(&serde_json::json!({"html":html,"findings":result.findings,"expected":feed::trace_keys(&plan,&scenario.steps,scenario.keys)})).unwrap())
    } else if path == "/feed-product" {
        (
            200,
            "application/json",
            serde_json::to_vec(&feed::product()).unwrap(),
        )
    } else if let Some(hex) = path.strip_prefix("/__feed?") {
        let bytes: Vec<_> = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
            .collect();
        let steps: Vec<feed::Step> = serde_json::from_slice(&bytes).unwrap();
        (
            200,
            "application/json",
            serde_json::to_vec(&feed::trace(
                &std::fs::read(site.join("feed.plan")).unwrap(),
                &steps,
            ))
            .unwrap(),
        )
    } else if path == "/feed-schedules" {
        (
            200,
            "application/json",
            serde_json::to_vec(&feed::schedules(4)).unwrap(),
        )
    } else if path == "/layout-defaults.json" {
        (
            200,
            "application/json",
            std::fs::read(site.join("layout-defaults.json")).unwrap(),
        )
    } else if let Some((route, mode)) =
        path.split_once("?layout-defaults=")
            .filter(|(route, mode)| {
                matches!(*route, "/" | "/rebuilt" | "/embed")
                    && matches!(*mode, "release" | "development")
            })
    {
        let root = if route == "/embed" {
            "layout-embed"
        } else {
            "layout-defaults"
        };
        let file = site
            .join(root)
            .join(mode)
            .join(if route == "/embed" {
                ""
            } else {
                route.trim_start_matches('/')
            })
            .join("index.html");
        (
            200,
            "text/html; charset=utf-8",
            std::fs::read(file).unwrap(),
        )
    } else if path.starts_with("/__kernel?") {
        (200, "application/json", oracle(path))
    } else if path == "/products-slice.json" {
        (
            200,
            "application/json",
            std::fs::read(site.join("products-slice.json")).unwrap(),
        )
    } else if let Some(file) = serde_json::from_slice::<std::collections::BTreeMap<String, String>>(
        &std::fs::read(site.join("products-site/routes.json")).unwrap(),
    )
    .unwrap()
    .get(path)
    .filter(|_| path.starts_with("/products"))
    {
        (
            200,
            "text/html; charset=utf-8",
            std::fs::read(site.join("products-site").join(file)).unwrap(),
        )
    } else {
        let name = match path {
            "/" => "index.html",
            "/feed" => "feed-site/index.html",
            "/feed-development" => "feed-development/index.html",
            "/repeated" => "repeated-site/index.html",
            "/repeated.json" => "repeated.json",
            "/draft" => "draft-site/index.html",
            "/draft-slice.json" => "draft-slice.json",
            "/two.html" => "two.html",
            "/counter" => "counter/index.html",
            "/active-two.html" => "active-two.html",
            "/slice.json" => "slice.json",
            "/variant/counter" => "variant/counter/index.html",
            "/variant/slice.json" => "variant/slice.json",
            "/nested/counter" => "nested/counter/index.html",
            "/nested-state.json" => "nested-state.json",
            _ => "404.html",
        };
        (
            if name == "404.html" { 404 } else { 200 },
            "text/html; charset=utf-8",
            std::fs::read(site.join(name)).unwrap(),
        )
    };
    let sent = (|| -> std::io::Result<()> {
        write!(stream, "HTTP/1.1 {status} {}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        if status == 200 {"OK"} else {"Not Found"}, bytes.len())?;
        stream.write_all(&bytes)
    })();
    connected(sent);
    let _ = stream.shutdown(std::net::Shutdown::Both);
    stop
}

fn connected<T>(result: std::io::Result<T>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
            ) =>
        {
            None
        }
        Err(error) => panic!("fixture connection: {error}"),
    }
}

#[test]
fn seeded_idle_client_does_not_block_server_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let site = dir.path().to_owned();
    let (finished, done) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        listen(listener, &site);
        finished.send(()).unwrap();
    });
    let mut idle = TcpStream::connect(address).unwrap();
    idle.write_all(b"GET /").unwrap();
    let mut normal = TcpStream::connect(address).unwrap();
    normal
        .set_read_timeout(Some(std::time::Duration::from_secs(2)))
        .unwrap();
    normal
        .write_all(b"GET /__stdout HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    let mut delivered = Vec::new();
    let complete = normal.read_to_end(&mut delivered);
    drop(normal);
    let mut stop = TcpStream::connect(address).unwrap();
    stop.set_read_timeout(Some(std::time::Duration::from_secs(2)))
        .unwrap();
    stop.write_all(b"GET /__stop HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    let mut response = Vec::new();
    stop.read_to_end(&mut response).unwrap();
    let stopped = done.recv_timeout(std::time::Duration::from_secs(2)).is_ok();
    drop(idle);
    server.join().unwrap();
    assert!(
        complete.is_ok(),
        "a completed response closes even while shutdown holds a socket handle"
    );
    assert!(delivered.ends_with(b"Output remains open"));
    assert!(response.ends_with(b"Stopped"));
    assert!(
        stopped,
        "an idle owned connection must not keep the fixture alive after stop"
    );
}

#[test]
fn seeded_client_hangup_keeps_the_next_request_alive() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("index.html"), vec![b'x'; 16 * 1024 * 1024]).unwrap();
    std::fs::create_dir(temp.path().join("products-site")).unwrap();
    std::fs::write(temp.path().join("products-site/routes.json"), "{}").unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let site = temp.path().to_owned();
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            assert!(!serve(listener.accept().unwrap().0, &site));
        }
    });
    let mut abandoned = TcpStream::connect(address).unwrap();
    abandoned
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    let mut prefix = [0; 128];
    assert!(abandoned.read(&mut prefix).unwrap() > 0);
    abandoned.shutdown(std::net::Shutdown::Both).unwrap();
    drop(abandoned);
    let mut next = TcpStream::connect(address).unwrap();
    next.set_read_timeout(Some(std::time::Duration::from_secs(2)))
        .unwrap();
    next.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    let mut response = Vec::new();
    let answered = next.read_to_end(&mut response);
    let alive = server.join();
    assert!(
        alive.is_ok(),
        "a closed client must not end the fixture server"
    );
    answered.unwrap();
    assert!(response.starts_with(b"HTTP/1.1 200 OK"));
    assert!(response.ends_with(&vec![b'x'; 16 * 1024 * 1024]));
}

#[test]
fn byte_ratchets_bound_the_delivered_closure() {
    let temp = tempfile::tempdir().unwrap();
    let site = temp.path().join("site");
    let result = exact_static_web::build(&support::options(&support::hello(), &site));
    assert_eq!(result.exit_code, 0);
    let hello = std::fs::read(site.join("index.html")).unwrap();
    let two = support::two_copies(temp.path());
    let ratchets: toml::Value = recorded::ratchets();
    for (name, bytes) in [("hello", hello), ("two_copies", two)] {
        assert_script_free(&bytes);
        let compressed = check_bytes(name, &bytes, &ratchets);
        if name == "hello" {
            let envelope_bytes = result.result["files"]
                .as_array()
                .unwrap()
                .iter()
                .find(|file| file["file"] == "index.html")
                .unwrap();
            assert_eq!(envelope_bytes["brotli"], compressed.len());
        }
    }
}

fn check_bytes(name: &str, bytes: &[u8], ratchets: &toml::Value) -> Vec<u8> {
    let mut compressed = Vec::new();
    {
        let mut encoder = brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22);
        encoder.write_all(bytes).unwrap();
    }

    for (measure, value) in [("raw", bytes.len()), ("brotli", compressed.len())] {
        assert!(value <= ratchets[name][measure].as_integer().unwrap() as usize,
            "{name}.{measure} changed: write {value} in web/ratchets/; a growth needs a recorded exception");
    }
    assert_eq!(ratchets[name]["script"].as_integer(), Some(0));
    compressed
}

fn seed_refused(f: impl FnOnce(), message: &str) {
    let panic =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).expect_err("mutant passed");
    let text = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap();
    assert!(text.contains(message), "{text}");
    println!("seed refused: {message}");
}

#[test]
fn seeded_script_free_document() {
    let temp = tempfile::tempdir().unwrap();
    let request = support::options(&support::hello(), &temp.path().join("site"));
    assert_eq!(exact_static_web::build(&request).exit_code, 0);
    let mut bytes = std::fs::read(request.out.join("index.html")).unwrap();
    assert_script_free(&bytes);
    bytes.extend_from_slice(b"<script>0</script>");
    seed_refused(
        || assert_script_free(&bytes),
        "static document contains script",
    );
}

#[test]
fn seeded_delivered_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let request = support::options(&support::hello(), &temp.path().join("site"));
    assert_eq!(exact_static_web::build(&request).exit_code, 0);
    let mut bytes = std::fs::read(request.out.join("index.html")).unwrap();
    let ratchets = recorded::ratchets();
    check_bytes("hello", &bytes, &ratchets);
    check_bytes("hello", b"", &ratchets);
    bytes.push(b' ');
    seed_refused(
        || {
            check_bytes("hello", &bytes, &ratchets);
        },
        "hello.raw changed: write 287",
    );
}

#[test]
fn seeded_exact_render_admission() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::copy(support::hello().join("app.json"), app.join("app.json")).unwrap();
    let source = "component App\n  view\n    text \"Hello world\"\n";
    std::fs::write(app.join("app.contract"), source).unwrap();
    assert_eq!(
        exact_static_web::build(&support::options(&app, &temp.path().join("control"))).exit_code,
        0
    );
    // PressScale is Behaviour: it needs the host's held-press state.
    std::fs::write(
        app.join("app.contract"),
        source.replace(
            "text \"Hello world\"",
            "text \"Hello world\"\n      :active\n        scale=0.9",
        ),
    )
    .unwrap();
    let request = support::options(&app, &temp.path().join("mutant"));
    let result = exact_static_web::build(&request);
    assert_eq!(result.exit_code, 1, "{result:?}");
    let refusal = &result.findings[0];
    assert_eq!(refusal.id, "web.static-required");
    assert!(
        refusal.message == "The web publisher cannot emit the press_scale style",
        "{refusal:?}"
    );
    assert_eq!(
        refusal.fixes[0].title,
        "Remove the named requirement or add its web lowering"
    );
    assert!(!request.out.exists());
    println!("seed refused: {}", refusal.message);
}

#[test]
fn seeded_text_geometry() {
    for mutant in [false, true] {
        let mut command = std::process::Command::new("bun");
        command
            .current_dir(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .unwrap(),
            )
            .args([
                "test",
                "./web/tests/browser.test.mjs",
                "--test-name-pattern",
                "matches the copied kernel|layout defaults match the kernel",
            ])
            .env_remove("EXACT_WEB_GEOMETRY_SEED");
        if mutant {
            command.env("EXACT_WEB_GEOMETRY_SEED", "1");
        }
        let output = command.output().unwrap();
        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.success(), !mutant, "{log}");
        if mutant {
            assert!(log.contains("phone x: browser=1, kernel=0"), "{log}");
            println!("seed refused: phone x: browser=1, kernel=0");
        }
    }
}

#[test]
fn counter_engine_steps() {
    let mut engine =
        support::core_engine::from_path(&support::counter().join("app.contract"), 1).unwrap();
    let report = exact_engine_slice::run(&mut engine, &support::counter()).unwrap();
    assert!(report.failures().is_empty(), "{:?}", report.failures());
    let temp = tempfile::tempdir().unwrap();
    let app = support::variant(temp.path());
    let mut engine = support::core_engine::from_path(&app.join("app.contract"), 2).unwrap();
    let report = exact_engine_slice::run(&mut engine, &app).unwrap();
    assert!(report.failures().is_empty(), "{:?}", report.failures());
}

#[test]
fn seeded_active_browser_steps() {
    let output = std::process::Command::new("bun")
        .current_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap(),
        )
        .args([
            "test",
            "./web/tests/browser.test.mjs",
            "--test-name-pattern",
            "counter|products|draft|feed blocking|feed widened|feed seeded|feed foreign|repeated",
        ])
        .env("EXACT_WEB_TEST_BINARY", std::env::current_exe().unwrap())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    println!("{}", String::from_utf8_lossy(&output.stdout));
}
