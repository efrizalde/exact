use super::*;
use exact_apple_tool::{
    build::{self, Options, Product},
    simulator::{simctl, Events, Seen},
    Result,
};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, os::unix::fs::PermissionsExt, path::Path};

const MARKS: [&str; 8] = [
    "process_start",
    "delegate_init",
    "will_connect",
    "will_enter_foreground",
    "open_turn",
    "first_pump",
    "first_commit",
    "first_content_commit",
];
const URL: &str = "/notes/7";
const REPLY: &[u8] = br#"{"title":"Reply seven"}"#;
const OTHER_URL: &str = "/notes/8";
const OTHER_REPLY: &[u8] = br#"{"title":"Reply eight"}"#;

fn answer_for(path: &str, swapped: bool) -> &'static [u8] {
    assert!(matches!(path, URL | OTHER_URL), "unexpected request {path}");
    if (path == URL) != swapped {
        REPLY
    } else {
        OTHER_REPLY
    }
}

fn product(app: &str, source: &Path, development: bool) -> Result<Product> {
    build::build_app_from(
        Options {
            simulator: true,
            development,
            reference: false,
        },
        app,
        source,
    )
}

fn audited_product(app: &str, source: &Path) -> Result<Product> {
    build::build_app_with_launch_audit(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        app,
        source,
        &root().join("apple/tool/tests/carrier/launch/Audit.swift"),
    )
}

fn launch(
    device: &mut Simulator,
    events: &Events,
    product: &Product,
    server: &mut server::Server,
    sessions: usize,
    url: &str,
) -> Result<Value> {
    launch_with(device, events, product, server, sessions, url, None)
}

fn launch_with(
    device: &mut Simulator,
    events: &Events,
    product: &Product,
    server: &mut server::Server,
    sessions: usize,
    url: &str,
    extra: Option<&str>,
) -> Result<Value> {
    let mut arguments = vec![
        "--url",
        url,
        "--transport-origin",
        &server.origin,
        "--launch-audit",
    ];
    if sessions == 2 {
        arguments.push("--two");
    }
    arguments.extend(extra);
    let pid = device.start(product, &arguments)?;
    let result = (|| -> Result<Value> {
        let count = match extra {
            Some("--launch-no-request") => 0,
            Some("--launch-with-early-request") => sessions + 1,
            _ => sessions,
        };
        let mut requests = Vec::new();
        for _ in 0..count {
            let (path, mut socket) = server.next();
            let arrived = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs_f64();
            requests.push(json!({"path":path,"arrival":arrived}));
            std::thread::sleep(Duration::from_millis(80));
            let body = answer_for(&path, extra == Some("--swap-launch-replies"));
            server::Server::answer(&mut socket, 200, body);
        }
        let until = Instant::now() + Duration::from_secs(8);
        let mut marks = Vec::new();
        let mut records = Vec::new();
        let mut audits = Vec::new();
        let mut witness = Value::Null;
        let expected_witness = match extra {
            Some("--launch-lifecycle") => "launch-lifetime",
            Some("--launch-held-ack") => "launch-held-ack",
            _ => "",
        };
        while audits.len() < sessions || !expected_witness.is_empty() && witness.is_null() {
            let event = match events.next(until, "launch audit") {
                Err(exact_apple_tool::Failure::Internal(detail))
                    if detail.starts_with("app event is not JSON (")
                        && detail.contains(r#""event":"resized""#) =>
                {
                    continue
                }
                result => result?,
            };
            if let Seen::App(row, source) = event {
                if source != pid {
                    continue;
                }
                if row["event"] == "launch-mark" {
                    marks.push(row);
                } else if row["event"] == "launch" {
                    let values = row["marks"].as_array().expect("complete launch record");
                    assert!(matches!(values.len(), 7 | 8), "{row}");
                    marks.extend(MARKS.iter().zip(values).map(|(name, time)| {
                        json!({
                            "name":name, "ms":time, "session":row["session"]
                        })
                    }));
                    records.push(row);
                } else if row["event"] == "launch-audit" {
                    audits.push(row);
                } else if row["event"] == expected_witness {
                    witness = row;
                }
            }
        }
        Ok(
            json!({"marks":marks,"records":records,"audits":audits,"witness":witness,"requests":requests}),
        )
    })();
    device.stop(pid)?;
    result
}

fn check(
    row: &Value,
    session: u64,
    labels: usize,
    url: &str,
) -> std::result::Result<(), &'static str> {
    let audit = row["audits"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["session"] == session))
        .ok_or("missing session launch audit")?;
    if audit["opens"] != json!([url]) {
        return Err("Open must run once at the launch URL");
    }
    let rows: Vec<_> = row["marks"]
        .as_array()
        .ok_or("launch marks must be an array")?
        .iter()
        .filter(|r| r["session"] == 0 || r["session"] == session)
        .collect();
    if !rows.iter().map(|r| r["name"].as_str()).eq(MARKS.map(Some)) {
        return Err("expected eight launch marks");
    }
    let marks: Vec<_> = rows.iter().filter_map(|r| r["ms"].as_f64()).collect();
    if let [start, delegate, connect, foreground, open, pump, commit, content] = marks.as_slice() {
        let record = launch_record(row, session)?;
        let first_wait = record["firstWait"].as_f64().ok_or("missing first wait")?;
        let first_start = record["firstStart"].as_f64().ok_or("missing wire start")?;
        let origin = record["origin"].as_f64().ok_or("missing process start")?;
        let requests = row["requests"]
            .as_array()
            .ok_or("missing server requests")?;
        if first_start < *open
            || requests.iter().any(|request| {
                request["path"] == if url == "/" { URL } else { url }
                    && request["arrival"]
                        .as_f64()
                        .is_some_and(|time| time < origin + open / 1000.)
            })
        {
            return Err("the carrier sent before Open");
        }
        if *pump >= first_wait {
            return Err("first pump must precede beforeWaiting");
        }
        if *commit < first_wait {
            return Err("first commit must follow beforeWaiting");
        }
        if !(start <= delegate
            && delegate <= connect
            && connect <= foreground
            && connect <= open
            && open <= pump
            && pump <= commit
            && commit <= content)
        {
            return Err("launch marks violate lifecycle order");
        }
    } else {
        return Err("launch marks must be numeric");
    }
    let expected: Value =
        serde_json::from_slice(answer_for(if url == "/" { URL } else { url }, false)).unwrap();
    if audit["texts"]
        .as_array()
        .is_none_or(|a| a.len() != labels || !a.contains(&expected["title"]))
    {
        return Err("the first content commit must present its own URL's reply");
    }
    Ok(())
}

fn launch_record(row: &Value, session: u64) -> std::result::Result<&Value, &'static str> {
    row["records"]
        .as_array()
        .and_then(|records| records.iter().find(|r| r["session"] == session))
        .ok_or("missing launch record")
}

fn replace_once(source: &str, from: &str, to: &str) -> String {
    assert_eq!(
        source.matches(from).count(),
        1,
        "launch seed anchor {from:?}"
    );
    source.replacen(from, to, 1)
}

#[test]
#[ignore = "holds URLSession construction while the engine retires a POST"]
fn retired_post_does_not_reach_the_server() -> Result<()> {
    let _build_lock = byte_build_lock();
    build_archive();
    let plan =
        &fs::read_to_string(root().join("apple/tool/tests/carrier/launch/app.contract")).unwrap();
    let plan = contract::compile(&replace_once(
        plan,
        "  url \"https://notes.example/notes/{id}\"",
        "  url \"https://notes.example/notes/{id}\"\n  method \"POST\"",
    ))
    .unwrap();
    let directory = root().join("target/carrier");
    fs::write(directory.join("post.plan"), plan.encode()).unwrap();
    let carrier = fs::read_to_string(root().join("apple/transport/Carrier.swift")).unwrap();
    let carrier = replace_once(
        &carrier,
        "      let configuration = URLSessionConfiguration.ephemeral",
        "      precondition(constructionGate.wait(timeout: .now() + 5) == .success)\n      let configuration = URLSessionConfiguration.ephemeral",
    );
    let carrier = replace_once(
        &carrier,
        "c.tasks.removeValue(forKey: ticket)?.cancel()",
        "Thread.sleep(forTimeInterval: 2); c.tasks.removeValue(forKey: ticket)?.cancel()",
    );
    let carrier = replace_once(
        &carrier,
        "      client.invalidateAndCancel()",
        "      Thread.sleep(forTimeInterval: 2)\n      client.invalidateAndCancel()",
    );
    let mut device =
        Simulator::named_for_automation(&format!("retired-post-{}", std::process::id()))?;
    let path = directory.join("RetiredPostCarrier.swift");
    for seeded in [false, true] {
        let input = if seeded {
            replace_once(
                &carrier,
                "guard live.contains(ticket) else { return false }",
                "if false { return false }",
            )
        } else {
            carrier.clone()
        };
        fs::write(&path, input).unwrap();
        link_comparison(path.to_str().unwrap(), "retired-post");
        for action in ["keep", "cancel", "discard"] {
            let mut server = server::Server::new();
            let mut host =
                Host::spawn_fixture(action, &server.origin, &device, "retired-post", "post.plan");
            host.boot()?;
            let row = host.step(json!({"retireBeforeSend":action}));
            assert_eq!(row["released"].as_array().unwrap().len(), 1, "{row}");
            assert_eq!(row["released"][0]["method"], "POST", "{row}");
            assert_eq!(
                row["cancelled"].as_array().unwrap().len(),
                usize::from(action == "cancel"),
                "{row}"
            );
            if let Some((path, mut socket)) = server.next_within(Duration::from_secs(1)) {
                assert_eq!(path, URL);
                assert_eq!(server.received[0]["method"], "POST");
                server::Server::answer(&mut socket, 200, REPLY);
            }
            let observed = server.received.len();
            eprintln!("POST on wire after {action}, seeded={seeded}: {observed}");
            assert_eq!(
                observed,
                usize::from(seeded || action == "keep"),
                "{action}: {row}"
            );
        }
    }
    device.delete()
}

fn link_launch_variant(label: std::ffi::OsString) -> Result<()> {
    let label = label.to_str().unwrap();
    let source = std::path::PathBuf::from(env::var_os("EXACT_TEST_LAUNCH_SOURCE").unwrap());
    let development = env::var_os("EXACT_TEST_LAUNCH_DEVELOPMENT").unwrap() == "1";
    let linked = if development {
        audited_product(label, &source)?
    } else {
        product(label, &source, false)?
    };
    println!("LAUNCH_PRODUCT {}", serde_json::to_string(&linked).unwrap());
    Ok(())
}

fn variant(label: &str, file: &str, changes: &[(&str, &str)]) -> Product {
    variant_from(
        label,
        &root().join("apple/tool/tests/carrier/launch/app.contract"),
        true,
        file,
        changes,
    )
}

fn variant_from(
    label: &str,
    source: &Path,
    development: bool,
    file: &str,
    changes: &[(&str, &str)],
) -> Product {
    let dir = root().join("target/carrier").join(label);
    fs::create_dir_all(&dir).unwrap();
    let input = root().join(file);
    let mut swift = fs::read_to_string(&input).unwrap();
    for (from, to) in changes {
        swift = replace_once(&swift, from, to);
    }
    let replacement = dir.join(input.file_name().unwrap());
    fs::write(&replacement, swift).unwrap();
    let receipt = dir.join("attachment");
    fs::write(&receipt, "").unwrap();
    let xcrun = dir.join("xcrun");
    fs::write(
        &xcrun,
        r#"#!/bin/bash
if [[ "$1" != swiftc && "$3" != swiftc ]]; then exec /usr/bin/xcrun "$@"; fi
count=0
args=()
for arg; do
    if [[ "$arg" == "$EXACT_TEST_SWIFT_FILE" ]]; then
        ((count+=1))
        args+=("$EXACT_TEST_SWIFT_REPLACEMENT")
    else
        args+=("$arg")
    fi
done
if [[ "$count" -gt 1 ]]; then echo "Expected one Swift source, got $count" >&2; exit 2; fi
if [[ "$count" == 1 ]]; then printf '%s\n' attached >> "$EXACT_TEST_SWIFT_RECEIPT"; fi
exec /usr/bin/xcrun "${args[@]}"
"#,
    )
    .unwrap();
    fs::set_permissions(xcrun, fs::Permissions::from_mode(0o755)).unwrap();
    let path = env::var_os("PATH").unwrap();
    let path = env::join_paths(std::iter::once(dir).chain(env::split_paths(&path))).unwrap();
    let result = Command::new(env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "launch::launch_at_detail_pumps_in_the_open_turn",
            "--nocapture",
        ])
        .env("PATH", path)
        .env("EXACT_TEST_SWIFT_FILE", input)
        .env("EXACT_TEST_SWIFT_RECEIPT", &receipt)
        .env("EXACT_TEST_SWIFT_REPLACEMENT", replacement)
        .env("EXACT_TEST_LAUNCH_VARIANT", label)
        .env("EXACT_TEST_LAUNCH_SOURCE", source)
        .env(
            "EXACT_TEST_LAUNCH_DEVELOPMENT",
            if development { "1" } else { "0" },
        )
        .output()
        .unwrap();
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(
        result.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(fs::read_to_string(receipt).unwrap(), "attached\n");
    let receipt = stdout
        .lines()
        // A single-threaded harness prints the test's name before this line.
        .find_map(|line| Some(line.split_once("LAUNCH_PRODUCT ")?.1))
        .unwrap();
    serde_json::from_str(receipt).unwrap()
}

fn specimens() -> [(&'static str, Product); 4] {
    [
        (
            "Open must run once at the launch URL",
            variant(
                "launch-notes-root-seed",
                "apple/swift/App.swift",
                &[(
                    "session.open(location, launching: true)",
                    "session.open(\"/\")\n        session.open(location, launching: true)",
                )],
            ),
        ),
        (
            "first pump must precede beforeWaiting",
            variant(
                "launch-notes-idle-seed",
                "apple/transport/TransportHost.swift",
                &[("  view.transport?.carrier.pump()\n", "")],
            ),
        ),
        (
            "the carrier sent before Open",
            variant(
                "launch-notes-early-seed",
                "apple/swift/App.swift",
                &[(
                    "    prepareAppTransport(controller)",
                    r#"    let ready = DispatchSemaphore(value: 0)
    let origin = argument("--transport-origin")!
    URLSession.shared.dataTask(with: URL(string: origin + "/notes/7")!) { _, _, _ in
      ready.signal()
    }.resume()
    _ = ready.wait(timeout: .now() + 3)
    prepareAppTransport(controller)"#,
                )],
            ),
        ),
        (
            "first commit must follow beforeWaiting",
            variant(
                "launch-notes-apply-seed",
                "apple/development/LaunchObservation.swift",
                &[
                    (
                        "  afterFrameCommit { [weak view, weak launch] in",
                        "  { [weak view, weak launch] in",
                    ),
                    (
                        "    writeLaunch(view)\n  }\n}",
                        "    writeLaunch(view)\n  }()\n}",
                    ),
                ],
            ),
        ),
    ]
}

fn source_with(
    source: &Path,
    name: &str,
    transform: impl FnOnce(&str) -> String,
) -> std::path::PathBuf {
    let dir = root().join("target/carrier").join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::copy(source.with_file_name("app.json"), dir.join("app.json")).unwrap();
    let code = fs::read_to_string(source).unwrap();
    let fixture = dir.join("app.contract");
    fs::write(&fixture, transform(&code)).unwrap();
    fixture
}

fn paired_sessions(source: &Path, development: bool) -> Product {
    variant_from(
        "launch-notes-distinct-urls",
        source,
        development,
        "apple/swift/App.swift",
        &[(
            "session.open(location, launching: true)",
            "session.open(i == 0 ? location : \"/notes/8\", launching: true)",
        )],
    )
}

fn release(device: &mut Simulator, source: &Path, server: &mut server::Server) -> Result<()> {
    let fixture = source_with(source, "release-source", |code| {
        replace_once(code, "https://notes.example", &server.origin)
    });
    let release = product("launch-notes", &fixture, false)?;
    fs::write(release.bundle.join("walk.json"), "[{}]").unwrap();
    run(
        "/usr/bin/codesign",
        &strings(&["--force", "--sign", "-", release.bundle.to_str().unwrap()]),
    )?;
    device.install(&release)?;
    let dir = device.documents(&release)?;
    let pid = device.start(
        &release,
        &[
            "--url",
            URL,
            "--tree",
            "release.json",
            "--navigation-walk",
            "walk.json",
        ],
    )?;
    let mut socket = server.accept(URL);
    let before = device.tree_in(&dir, "release.json.0", pid)?;
    assert!(
        !before.to_string().contains("Reply seven"),
        "reply was held at the server"
    );
    server::Server::answer(&mut socket, 200, REPLY);
    std::thread::sleep(Duration::from_millis(250));
    fs::write(dir.join("release.json.0.advance"), "").unwrap();
    let after = device.tree_in(&dir, "release.json", pid)?;
    device.stop(pid)?;
    assert!(
        after["walk"][1]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["text"] == "Reply seven" && n["shown"] == true),
        "{after}"
    );
    assert_eq!(server.received.len(), 1);
    assert!(
        !server.contacted(),
        "release sent a duplicate launch request"
    );
    let symbols = fs::read_to_string(release.bundle.parent().unwrap().join("symbols.txt")).unwrap();
    for name in [
        "LaunchAppDelegate",
        "LaunchObservation",
        "didPump",
        "didWait",
        "didStart",
        "didDeliver",
    ] {
        assert!(!symbols.contains(name), "release transport linked {name}");
    }
    let two = paired_sessions(&fixture, false);
    fs::write(two.bundle.join("walk.json"), "[{}]").unwrap();
    run(
        "/usr/bin/codesign",
        &strings(&["--force", "--sign", "-", two.bundle.to_str().unwrap()]),
    )?;
    device.install(&two)?;
    let dir = device.documents(&two)?;
    for swap in [false, true] {
        let name = if swap { "swapped.json" } else { "paired.json" };
        let step = format!("{name}.0");
        let pid = device.start(
            &two,
            &[
                "--two",
                "--url",
                URL,
                "--tree",
                name,
                "--navigation-walk",
                "walk.json",
            ],
        )?;
        let mut sockets = server.pair(URL, OTHER_URL);
        device.tree_in(&dir, &step, pid)?;
        for (socket, url) in sockets.iter_mut().zip([URL, OTHER_URL]) {
            server::Server::answer(socket, 200, answer_for(url, swap));
        }
        std::thread::sleep(Duration::from_millis(250));
        fs::write(dir.join(format!("{step}.advance")), "").unwrap();
        let row = device.tree_in(&dir, name, pid)?;
        device.stop(pid)?;
        for (index, url) in [URL, OTHER_URL].into_iter().enumerate() {
            let nodes = row["sessions"][index]["nodes"].as_array().unwrap();
            let own: Value = serde_json::from_slice(answer_for(url, false)).unwrap();
            let supplied: Value = serde_json::from_slice(answer_for(url, swap)).unwrap();
            let has_title = |title: &Value| nodes.iter().any(|node| node["text"] == *title);
            assert_eq!(has_title(&own["title"]), !swap, "{row}");
            assert!(has_title(&supplied["title"]), "{row}");
        }
        assert!(!server.contacted(), "release sent a duplicate request");
        eprintln!("two release sessions, replies crossed={swap}");
    }
    Ok(())
}

fn paired_launches(
    device: &mut Simulator,
    events: &Events,
    server: &mut server::Server,
    before: &Product,
    after: &Product,
    url: &str,
) -> Result<()> {
    let mut samples = [Vec::new(), Vec::new()];
    for pair in 0..10 {
        let mut ordered = [(0, before), (1, after)];
        if pair % 2 != 0 {
            ordered.reverse();
        }
        for (side, app) in ordered {
            device.install(app)?;
            let row = launch(device, events, app, server, 1, url)?;
            if side == 1 {
                assert_eq!(check(&row, 1, 1, url), Ok(()), "{row}");
            }
            eprintln!(
                "launch sample {url} {pair} {}: {row}",
                ["before", "after"][side]
            );
            samples[side].push(row);
        }
    }
    eprintln!("{url}, 10 alternating pairs, ms from process start");
    eprintln!("| Mark | Before median (IQR) | After median (IQR) | Median change |");
    eprintln!("| --- | ---: | ---: | ---: |");
    let delta = MARKS.map(|name| {
        let [(before, before_iqr), (after, after_iqr)] = samples.each_ref().map(|side| {
            statistics(side.iter().map(|row| mark(row, name)).collect())
        });
        let change = after - before;
        eprintln!(
            "| `{name}` | {before:.2} ({before_iqr:.2}) | {after:.2} ({after_iqr:.2}) | {change:+.2} |"
        );
        change
    });
    let reading = |met| if met { "met" } else { "not met" };
    let commit = if url == "/" { 6 } else { 7 };
    eprintln!(
        "Simulator bars at {url}: lower first_pump {}; {} within 3 ms {}",
        reading(delta[5] < 0.),
        MARKS[commit],
        reading(delta[commit] <= 3.)
    );
    Ok(())
}

fn statistics(mut samples: Vec<f64>) -> (f64, f64) {
    samples.sort_by(f64::total_cmp);
    let quantile = |p: f64| {
        let rank = p * (samples.len() - 1) as f64;
        let low = samples[rank.floor() as usize];
        let high = samples[rank.ceil() as usize];
        low + (high - low) * rank.fract()
    };
    (quantile(0.5), quantile(0.75) - quantile(0.25))
}

#[test]
fn paired_launch_statistics_use_both_middle_samples_and_interpolate_quartiles() {
    assert_eq!(
        statistics((1..=10).rev().map(f64::from).collect()),
        (5.5, 4.5)
    );
}

fn read_paired_launches(
    device: &mut Simulator,
    events: &Events,
    server: &mut server::Server,
    bundle: std::path::PathBuf,
    routed: &Product,
    source: &Path,
) -> Result<()> {
    let plist_str = |plist: &str, key: &str| -> Option<String> {
        let needle = format!("<key>{key}</key><string>");
        let tail = plist.split_once(&needle)?.1;
        Some(tail.split_once("</string>")?.0.to_owned())
    };
    let control = |bundle: std::path::PathBuf, app: &Product| {
        let exec_name = fs::read_to_string(bundle.join("Info.plist"))
            .ok()
            .and_then(|plist| plist_str(&plist, "CFBundleExecutable"))
            .unwrap_or_else(|| "Hello".into());
        Product {
            executable: bundle.join(exec_name),
            bundle,
            identifier: app.identifier.clone(),
            executable_bytes: 0,
            bundle_bytes: 0,
            ledger: Default::default(),
        }
    };
    let before = control(bundle.clone(), routed);
    let fixture = source_with(&source, "root-reading", |code| {
        replace_once(
            &replace_once(
                &replace_once(code, "top(nav).params.id", "\"7\""),
                " when detail as",
                " as",
            ),
            "      if detail\n        text answer.title\n      else\n        text \"Home\"",
            "      text answer.title",
        )
    });
    let at_root = audited_product("launch-notes-root", &fixture)?;
    let bundle_name = bundle
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "Hello.app".into());
    let copied = root().join("target/carrier/root-reading").join(bundle_name);
    fs::create_dir_all(&copied).unwrap();
    run(
        "/bin/cp",
        &strings(&[
            "-R",
            &format!("{}/.", bundle.display()),
            copied.to_str().unwrap(),
        ]),
    )?;
    for name in ["hello.plan", "hello.sites"] {
        fs::copy(at_root.bundle.join(name), copied.join(name)).unwrap();
    }
    // Keep the control binary's own executable and Swift scene delegate class when adopting
    // `at_root`'s bundle identifier and URL schemes.
    let old_plist = fs::read_to_string(copied.join("Info.plist")).unwrap();
    let mut new_plist = fs::read_to_string(at_root.bundle.join("Info.plist")).unwrap();
    for key in ["CFBundleExecutable", "UISceneDelegateClassName"] {
        if let (Some(old), Some(new)) = (plist_str(&old_plist, key), plist_str(&new_plist, key)) {
            let from = format!("<key>{key}</key><string>{new}</string>");
            let to = format!("<key>{key}</key><string>{old}</string>");
            new_plist = new_plist.replacen(&from, &to, 1);
        }
    }
    fs::write(copied.join("Info.plist"), new_plist).unwrap();
    run(
        "/usr/bin/codesign",
        &strings(&["--force", "--sign", "-", copied.to_str().unwrap()]),
    )?;
    let root_control = control(copied, &at_root);
    paired_launches(device, events, server, &root_control, &at_root, "/")?;
    paired_launches(device, events, server, &before, routed, URL)
}

fn mark(row: &Value, name: &str) -> f64 {
    row["marks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|mark| mark["name"] == name)
        .unwrap()["ms"]
        .as_f64()
        .unwrap()
}

fn launch_races(
    device: &mut Simulator,
    events: &Events,
    app: &Product,
    server: &mut server::Server,
) -> Result<()> {
    let slow = variant(
        "launch-notes-slow-wire",
        "apple/transport/Carrier.swift",
        &[(
            "      let configuration = URLSessionConfiguration.ephemeral",
            "      Thread.sleep(forTimeInterval: 0.7)\n      let configuration = URLSessionConfiguration.ephemeral",
        )],
    );
    device.install(&slow)?;
    let row = launch(device, events, &slow, server, 1, URL)?;
    assert_eq!(check(&row, 1, 1, URL), Ok(()), "{row}");
    let main = mark(&row, "first_commit") - mark(&row, "first_pump");
    let waiting = mark(&row, "first_content_commit") - mark(&row, "first_commit");
    assert!(
        main < 150.0 && waiting > 400.0,
        "main {main} ms, reply {waiting} ms: {row}"
    );
    eprintln!("wire build held 700 ms: pump to main apply {main:.2} ms, apply to reply content {waiting:.2} ms");

    let held = variant(
        "launch-notes-held-ack",
        "apple/swift/ApplierTake.swift",
        &[
            (
                "  func take() {",
                r#"  func take() {
    if acknowledgement != nil && transport?.launch?.replyReady == true {
      logEvent(["event": "launch-held-ack"])
    }"#,
            ),
            (
                "    acknowledgement = CFRunLoopObserverCreateWithHandler(",
                r#"    let held = revision.header.revision == 1 ? CACurrentMediaTime() + 0.45 : 0
    if held > 0 { DispatchQueue.main.asyncAfter(deadline: .now() + 0.45) {} }
    acknowledgement = CFRunLoopObserverCreateWithHandler("#,
            ),
            (
                "      self.layoutIfNeeded()",
                "      self.layoutIfNeeded()\n      if CACurrentMediaTime() < held { return }",
            ),
        ],
    );
    device.install(&held)?;
    let row = launch_with(
        device,
        events,
        &held,
        server,
        1,
        URL,
        Some("--launch-held-ack"),
    )?;
    assert_eq!(check(&row, 1, 1, URL), Ok(()), "{row}");
    assert!(
        mark(&row, "first_content_commit") - mark(&row, "first_commit") >= 400.0,
        "{row}"
    );
    eprintln!("reply accepted with first acknowledgement held: {row}");

    let leaked = variant(
        "launch-notes-unclosed",
        "apple/transport/TransportHost.swift",
        &[("  deinit { carrier.close() }\n", "")],
    );
    for (product, alive) in [(app, false), (&leaked, true)] {
        device.install(product)?;
        let row = launch_with(
            device,
            events,
            product,
            server,
            1,
            URL,
            Some("--launch-lifecycle"),
        )?;
        assert_eq!(check(&row, 1, 1, URL), Ok(()), "{row}");
        let lifetime = &row["witness"];
        assert_eq!(lifetime["made"], true, "{lifetime}");
        assert_eq!(lifetime["carrierAlive"], alive, "{lifetime}");
        assert_eq!(lifetime["sessionAlive"], alive, "{lifetime}");
        eprintln!("discarded before first layout: {lifetime}");
    }
    Ok(())
}

const OPEN_CLOCK_LEND: &str = r#"    #if CLOCK && !RESIDENT
      if !wake.live {
        guard exact_session_live_clock(session, { hostNow() }) else {
          return refuse(sessionError())
        }
        wake.live = true
      }
    #endif
"#;

fn launch_events(device: &Simulator, pid: i32) -> Result<Vec<Value>> {
    let predicate = format!(
        "processIdentifier == {pid} AND (eventMessage BEGINSWITH \"Exact refused\" OR subsystem == \"org.exact.launch\")"
    );
    // The fresh PID scopes the lookback to this process, including events before the first tree.
    let log = simctl(&[
        "spawn",
        &device.id,
        "log",
        "show",
        "--style",
        "json",
        "--last",
        "1m",
        "--predicate",
        &predicate,
    ])?;
    serde_json::from_str(&log)
        .map_err(|error| format!("read launch events for PID {pid}: {error}").into())
}

fn reported_missing_url(events: &[Value]) -> bool {
    events.iter().any(|event| {
        event["eventMessage"].as_str().is_some_and(|line| {
            line.starts_with("Exact refused: unknown location exact3:///missing:")
        })
    })
}

#[test]
#[ignore = "reads the presented fallback and a real UIKit clock on a simulator"]
fn refused_cold_launch_starts_the_fallback_clock() -> Result<()> {
    let _build_lock = byte_build_lock();
    hourly::catalogue(true)?;
    let source = root().join("apple/tool/tests/carrier/launch/app.contract");
    let fixture = source_with(&source, "refused-clock", |_| {
        r#"component Clock
  state ticks = 0
  action tick
    ticks = ticks + 1
  task clock mount
    after(10, tick)
  view
    text `Root ${ticks}`
"#
        .into()
    });
    let mut device =
        Simulator::named_for_automation(&format!("refused-clock-{}", std::process::id()))?;
    for development in [true, false] {
        let app = product("refused-clock", &fixture, development)?;
        device.install(&app)?;
        let (tree, pid) =
            device.launch(&app, "refused-clock.json", &["--url", "exact3:///missing"])?;
        let session = &tree["sessions"][0];
        assert!(
            session["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|node| node["text"] == "Root 1"),
            "{session}"
        );
        let events = launch_events(&device, pid)?;
        assert!(
            reported_missing_url(&events),
            "the fallback did not report the refused launch URL: {events:?}"
        );
        assert!(
            events
                .iter()
                .all(|row| row["subsystem"] != "org.exact.launch"),
            "{events:?}"
        );
        eprintln!("fallback reported the refusal and showed a live clock, development={development}: {session}");
        device.stop(pid)?;
    }
    first_requests_read_launch_clock(&mut device, &source)?;
    device.delete()
}

fn first_requests_read_launch_clock(device: &mut Simulator, source: &Path) -> Result<()> {
    let mut server = server::Server::new();
    let fixture = source_with(source, "launch-clock", |_| {
        format!(
            r#"source readClock(tag: string) as shape string
  url "{}/clock/{{tag}}"
component Clock
  resource answer = readClock(performanceNow() > 0 ? "live" : "zero") as shape string else empty()
  state ticks = 0
  action tick
    ticks = ticks + 1
  task clock mount
    after(10, tick)
  view
    column
      text `Root ${{ticks}}`
      text answer
"#,
            server.origin
        )
    });
    for development in [true, false] {
        let app = product("launch-clock", &fixture, development)?;
        assert_eq!(
            check_launch_clock(device, &app, &mut server)?,
            [Ok(()), Ok(()), Ok(())],
            "development={development}"
        );
    }
    let seed = variant_from(
        "launch-clock-late",
        &fixture,
        true,
        "apple/swift/Applier.swift",
        &[
            (OPEN_CLOCK_LEND, ""),
            (
                "    if launching { pumpAppTransport(self) }",
                &format!("{OPEN_CLOCK_LEND}    if launching {{ pumpAppTransport(self) }}"),
            ),
        ],
    );
    assert_eq!(
        check_launch_clock(device, &seed, &mut server)?,
        std::array::from_fn(|_| Err("/clock/zero".into()))
    );
    Ok(())
}

fn check_launch_clock(
    device: &mut Simulator,
    app: &Product,
    server: &mut server::Server,
) -> Result<[std::result::Result<(), String>; 3]> {
    device.install(app)?;
    let mut verdicts = [Ok(()), Ok(()), Ok(())];
    let launches = [
        ("cold", "exact3:///"),
        ("relaunch", "exact3:///"),
        ("refused fallback", "exact3:///missing"),
    ];
    for ((phase, url), verdict) in launches.into_iter().zip(&mut verdicts) {
        let (tree, pid) = device.launch(app, "launch-clock.json", &["--url", url])?;
        let (path, mut socket) = server.next();
        server::Server::answer(&mut socket, 200, br#""Clock reply""#);
        let session = &tree["sessions"][0];
        assert!(
            session["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|node| node["text"] == "Root 1"),
            "{phase}: {session}"
        );
        let events = launch_events(device, pid)?;
        assert_eq!(
            reported_missing_url(&events),
            phase == "refused fallback",
            "{phase}: {events:?}"
        );
        let extra_request = server.contacted();
        eprintln!("{} {phase}: {path}", app.identifier);
        if path == "/clock/live" {
            assert!(!extra_request, "{phase} sent an extra request");
        } else {
            eprintln!("{phase} rejected the first request {path}, expected /clock/live");
            *verdict = Err(path);
        }
        device.stop(pid)?;
    }
    Ok(verdicts)
}

#[test]
#[ignore = "links development launch marks with the iPhone SDK"]
fn device_development_links_launch_marks() -> Result<()> {
    hourly::catalogue(false)?;
    let app = build::build_app_from(
        Options {
            simulator: false,
            development: true,
            reference: false,
        },
        "launch-notes",
        &root().join("apple/tool/tests/carrier/launch/app.contract"),
    )?;
    let symbols = fs::read_to_string(app.bundle.parent().unwrap().join("symbols.txt")).unwrap();
    assert!(symbols.contains("LaunchObservation") && symbols.contains("exact_process_start"));
    eprintln!(
        "development device launch recorder: {} bytes",
        app.executable_bytes
    );
    Ok(())
}

#[test]
#[ignore = "launches a routed UIKit app with a delayed loopback reply"]
fn launch_at_detail_pumps_in_the_open_turn() -> Result<()> {
    if let Some(label) = env::var_os("EXACT_TEST_LAUNCH_VARIANT") {
        return link_launch_variant(label);
    }
    let _build_lock = byte_build_lock();
    hourly::catalogue(true)?;
    let source = root().join("apple/tool/tests/carrier/launch/app.contract");
    let plain = product("launch-notes", &source, true)?;
    let symbols = plain.bundle.parent().unwrap().join("symbols.txt");
    let unselected = fs::read_to_string(&symbols).unwrap();
    assert!(
        !unselected.contains("auditDiscardedTransport"),
        "{symbols:?}"
    );
    let app = audited_product("launch-notes", &source)?;
    let selected = fs::read_to_string(symbols).unwrap();
    assert!(selected.contains("auditDiscardedTransport"));
    let mut device = Simulator::named_for_automation(&format!("launch-{}", std::process::id()))?;
    device.install(&app)?;
    let events = device.events()?;
    let mut server = server::Server::new();
    for phase in ["cold", "relaunch"] {
        let before = server.received.len();
        let row = launch(&mut device, &events, &app, &mut server, 1, URL)?;
        eprintln!("{phase} launch observation: {row}");
        assert_eq!(check(&row, 1, 1, URL), Ok(()), "{row}");
        let record = launch_record(&row, 1)?;
        assert!(
            record["firstStart"].as_f64().unwrap() < record["firstWait"].as_f64().unwrap(),
            "the first request must start before the first wait: {row}"
        );
        assert_eq!(server.received.len() - before, 1);
        assert!(!server.contacted(), "duplicate launch request");
    }
    let row = launch_with(
        &mut device,
        &events,
        &app,
        &mut server,
        1,
        "/",
        Some("--launch-no-request"),
    )?;
    assert_eq!(row["records"][0]["content"], "none", "{row}");
    assert_eq!(row["marks"].as_array().unwrap().len(), 7, "{row}");
    assert!(row["records"][0]["firstStart"].is_null(), "{row}");
    assert_eq!(row["audits"][0]["texts"], json!(["Home"]), "{row}");
    assert!(!server.contacted(), "local root launch sent a request");
    eprintln!("root launch without a reply: {row}");

    if let Some(bundle) = env::var_os("EXACT_TEST_LAUNCH_CONTROL") {
        read_paired_launches(
            &mut device,
            &events,
            &mut server,
            bundle.into(),
            &app,
            &source,
        )?;
    }

    let two = paired_sessions(&source, true);
    device.install(&two)?;
    for swap in [false, true] {
        let row = launch_with(
            &mut device,
            &events,
            &two,
            &mut server,
            2,
            URL,
            swap.then_some("--swap-launch-replies"),
        )?;
        let requests = row["requests"].as_array().unwrap();
        for (identity, url) in [(1, URL), (2, OTHER_URL)] {
            assert_eq!(
                requests
                    .iter()
                    .filter(|request| request["path"] == url)
                    .count(),
                1,
                "{row}"
            );
            let expected = if swap {
                Err("the first content commit must present its own URL's reply")
            } else {
                Ok(())
            };
            assert_eq!(check(&row, identity, 1, url), expected, "{row}");
        }
        eprintln!("two launch URLs, swapped={swap}: {row}");
    }

    let wide_source = source_with(&source, "wide-source", |code| {
        replace_once(
            code,
            "    column\n",
            "    column\n      for row in range(7) key=row\n        text `pumpAppTransport ${row}`\n",
        )
    });
    let wide = audited_product("launch-notes-wide", &wide_source)?;
    device.install(&wide)?;
    let before = server.received.len();
    let row = launch(&mut device, &events, &wide, &mut server, 1, URL)?;
    assert_eq!(check(&row, 1, 8, URL), Ok(()), "{row}");
    assert!(row["audits"][0]["texts"]
        .as_array()
        .unwrap()
        .contains(&json!("pumpAppTransport 0")));
    assert_eq!(server.received.len() - before, 1);
    assert!(!server.contacted(), "retained rows caused extra requests");
    eprintln!("eight-label launch: {row}");

    for (kind, node) in [
        (
            "image",
            "      image \"symbol:sf/star.fill\" width=24 height=24\n",
        ),
        (
            "vector",
            "      svg width=24 height=24 viewBox=\"0 0 24 24\"\n        circle cx=12 cy=12 r=6\n",
        ),
    ] {
        let fixture = source_with(&source, kind, |code| {
            replace_once(code, "    column\n", &format!("    column\n{node}"))
        });
        let routed = audited_product(&format!("launch-notes-{kind}"), &fixture)?;
        device.install(&routed)?;
        let row = launch(&mut device, &events, &routed, &mut server, 1, URL)?;
        assert_eq!(check(&row, 1, 1, URL), Ok(()), "{kind}: {row}");
        assert!(!server.contacted(), "{kind} opened a second request");
        eprintln!("routed {kind}: {row}");
    }

    launch_races(&mut device, &events, &app, &mut server)?;
    for (refusal, seeded) in specimens() {
        device.install(&seeded)?;
        let extra =
            (refusal == "the carrier sent before Open").then_some("--launch-with-early-request");
        let row = launch_with(&mut device, &events, &seeded, &mut server, 1, URL, extra)?;
        assert_eq!(check(&row, 1, 1, URL), Err(refusal), "{row}");
        eprintln!("launch seed refused: {refusal}");
    }
    release(&mut device, &source, &mut server::Server::new())?;
    device.delete()
}
