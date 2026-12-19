use super::*;

pub(super) enum WindowMode {
    Offscreen,
    Visible,
    Live,
}

pub(super) fn window_plist(
    shipped: &Path,
    contents: &Path,
    root: &Path,
    name: &str,
    mode: WindowMode,
) {
    let plist = contents.join("Info.plist");
    fs::copy(shipped.join("Info.plist"), &plist).unwrap();
    let stamp = |args: [&str; 4]| {
        assert!(Command::new("/usr/bin/plutil")
            .args(args)
            .arg(&plist)
            .status()
            .unwrap()
            .success());
    };
    let suite = format!(
        "test.{name}.{}",
        root.file_name().unwrap().to_string_lossy().replace('.', "")
    );
    stamp(["-replace", "CFBundleIdentifier", "-string", &suite]);
    // Text input can wait for the login session even with a deferred window.
    // Live bundles can be staged and launched again in the foreground.
    if matches!(mode, WindowMode::Offscreen) {
        stamp(["-insert", "LSBackgroundOnly", "-bool", "YES"]);
    }
}

#[test]
fn only_offscreen_fixtures_are_background_only() {
    let root = tempfile::tempdir().unwrap();
    let shipped = root.path();
    let config = exact_macos::MacosAppConfig::defaults_for("Sample");
    let info = exact_macos::plist::render_info_plist(&config).unwrap();
    fs::write(shipped.join("Info.plist"), &info).unwrap();
    let contents = shipped.join("fixture");
    fs::create_dir(&contents).unwrap();
    for mode in [WindowMode::Offscreen, WindowMode::Visible, WindowMode::Live] {
        let background = matches!(mode, WindowMode::Offscreen);
        window_plist(shipped, &contents, root.path(), "Sample", mode);
        let fixture = fs::read_to_string(contents.join("Info.plist")).unwrap();
        assert_eq!(fixture.contains("LSBackgroundOnly"), background);
        assert_eq!(
            fs::read_to_string(shipped.join("Info.plist")).unwrap(),
            info
        );
    }
}

#[test]
fn seeded_bundle_damage_preserves_the_previous_release() {
    check_damaged_bundle(false);
}

#[test]
#[ignore = "builds and verifies a real UDZO disk image with hdiutil"]
fn seeded_bundle_damage_preserves_a_verified_image() {
    check_damaged_bundle(true);
}

fn check_damaged_bundle(build_image: bool) {
    use exact_macos::{package::package_dmg, MacosProduct};
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("Sample.app");
    let executable = bundle.join("Contents/MacOS/Sample");
    fs::create_dir_all(executable.parent().unwrap()).unwrap();
    fs::copy("/usr/bin/true", &executable).unwrap();
    let plist = bundle.join("Contents/Info.plist");
    fs::write(
        &plist,
        r#"<plist version="1.0"><dict>
        <key>CFBundleIdentifier</key><string>test.sample</string>
        <key>CFBundleExecutable</key><string>Sample</string>
        <key>CFBundlePackageType</key><string>APPL</string></dict></plist>"#,
    )
    .unwrap();
    assert!(Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&bundle)
        .status()
        .unwrap()
        .success());
    let product = MacosProduct {
        bundle,
        executable,
        identifier: "test.sample".into(),
        signed: true,
        hardened_runtime: false,
        catalogue: String::new(),
        piece: String::new(),
        no_std: false,
        dsym_archive: None,
        executable_bytes: 0,
        bundle_bytes: 0,
        plan_digest: String::new(),
    };
    let dmg = dir.path().join("Sample.dmg");
    if build_image {
        let package = package_dmg(&product, dir.path(), None).unwrap();
        assert_eq!(package.dmg, dmg);
        assert_eq!(fs::metadata(&dmg).unwrap().len(), package.dmg_bytes);
    } else {
        fs::write(&dmg, b"previous release").unwrap();
    }
    let image = fs::read(&dmg).unwrap();
    assert!(!image.is_empty());
    fs::write(plist, b"invalid").unwrap();
    let failure = package_dmg(&product, dir.path(), None).unwrap_err();
    assert!(failure.contains("verify signature"), "{failure}");
    assert_eq!(fs::read(&dmg).unwrap(), image);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
#[ignore = "builds and signs a native macOS Origin app"]
fn dev_host_keeps_build_products_outside_disposable_generations() {
    let app = workspace_root().join("apps/notes/fixtures/local");
    let cache = tempfile::tempdir().unwrap();
    let dir = cache.path();
    let build =
        |n| exact_macos::build::build_or_stamp_dev_host_generation(&app, dir, Some(n)).unwrap();
    let first = build(1);
    assert!(dir.join("work").is_dir());
    let next = build(2);
    assert_ne!(first.bundle, next.bundle);
    assert!(first.executable.is_file() && next.executable.is_file());
    assert!(!dir.join("app-gen-2/work").exists());
    check_app_modules(dir);
    assert!(first.executable.is_file() && next.executable.is_file());
}

#[test]
#[ignore = "runs a signed development host with invalid capture destinations"]
fn seeded_probe_failures_do_not_claim_a_capture() {
    let cache = workspace_root().join("target/macos-probe-dev");
    let host =
        exact_macos::build::build_or_stamp_dev_host(&workspace_root().join("apps/hello"), &cache)
            .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let socket = root.join("control");
    let error = root.join("error");
    let run = |args: &[&str]| {
        let mut cmd = Command::new(&host.executable);
        cmd.current_dir(root)
            .args([
                "--exact-background",
                "--exact-exit-after-probe",
                "--exact-control-socket",
            ])
            .arg(&socket)
            .args(args)
            .stderr(fs::File::create(&error).unwrap());
        let status = run_probe_command(&host.executable, &mut cmd);
        assert!(!socket.exists(), "leaked control socket for {args:?}");
        (status, fs::read_to_string(&error).unwrap())
    };
    let report = root.join("report");
    fs::write(&report, b"previous").unwrap();
    let probe = "--exact-probe";
    let png = "--exact-snapshot-png";
    let refuse = |args: &[&str], expected: &str| {
        let (status, diagnostic) = run(args);
        assert_eq!(status.code(), Some(1), "{args:?}: {diagnostic}");
        assert!(diagnostic.contains(expected), "{args:?}: {diagnostic}");
        assert_eq!(fs::read(&report).unwrap(), b"previous");
    };
    refuse(&[probe, "report", png, "."], png);
    refuse(&[probe, "."], probe);
    refuse(&[probe, "report", png, "./report"], "distinct");
    std::os::unix::fs::symlink(root, root.join("alias")).unwrap();
    refuse(&[probe, "new", png, "alias/new"], "distinct");
    assert!(!root.join("new").exists());
    if root.join("Report").exists() {
        refuse(&[probe, "report", png, "Report"], "distinct");
    }
    refuse(&[probe, "report", png], png);
    refuse(&[probe, png, "shot.png"], probe);
    refuse(&[png, "shot.png"], probe);
    let (status, diagnostic) = run(&[probe, "report", png, "shot.png"]);
    assert!(status.success(), "{diagnostic}");
    let json: serde_json::Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert!(probe_texts(&json).iter().any(|s| s.contains("Hello world")));
    assert!(json.get("world_snapshot_captured").is_none());
    assert!(fs::read(root.join("shot.png"))
        .unwrap()
        .starts_with(b"\x89PNG\r\n\x1a\n"));
}

#[test]
#[ignore = "drives a packaged AppKit view that delivers its event on the next main queue turn"]
fn seeded_probe_waits_only_for_the_named_mount() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"org.example.probewait","name":"ProbeWait"},"modules":["sample-panel"]}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        r#"component App:
  state playing = false
  state ready = false
  state label = "Ready"
  action play:
    playing = true
  action receive(value: string):
    ready = value == "mounted"
  action step:
    label = "Resume"
  view:
    column:
      button "Play" testId="playtest" press=play
      sample-panel phase=playing message=receive width=50 height=50
      if ready:
        button "Step" testId="Step" press=step
      text label
"#,
    )
    .unwrap();
    fs::write(
        app.join("modules/apple/Panel.swift"),
        r#"import AppKit
let exactModule: ExactModule.Type = PanelModule.self
final class PanelModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    ["sample-panel": ExactNativeFactory(for: PanelModule.self, firstFrame: true) { _, _, events in
      Panel(events: events)
    }]
  }
}
final class Panel: ExactNativeInstance {
  let box = NSView()
  override var view: ExactNativeView { box }
  override func setProps(_ props: [String: String]) throws {
    DispatchQueue.main.async { [events] in events.message("mounted") }
  }
}
"#,
    )
    .unwrap();
    let cache = workspace_root().join("target/macos-probe-wait");
    let host = exact_macos::build::build_or_stamp_dev_host(app, &cache).unwrap();
    let run = |script: &str| {
        run_with_probe_and_script(&host.executable, &app.join("report"), Some(script))
    };

    // An already mounted target must not yield to the queued callback.
    let misses = [
        "press:Step",
        "wait-for:playtest",
        "wait-for:playtest:5001",
        "wait-for::25",
    ];
    let early = run(&format!(
        "press:playtest;wait-for:playtest:5000;{}",
        misses.join(";")
    ));
    let ready = run("press:playtest;wait-for:Step:2000;press:Step");
    let late = run("wait-for:Step:25;press:playtest;wait-for:Step:2000;press:Step");
    assert_eq!(
        early["script"]["missed"],
        serde_json::json!(misses),
        "{early}"
    );
    assert_eq!(early["script"]["steps"], 2);
    assert!(early["script"].get("timeouts").is_none());
    assert!(probe_texts(&early).contains(&"Ready"));
    assert_eq!(ready["script"]["missed"], serde_json::json!([]), "{ready}");
    assert_eq!(ready["script"]["steps"], 3);
    assert!(ready["script"].get("timeouts").is_none());
    assert!(probe_texts(&ready).contains(&"Resume"), "{ready}");
    assert_eq!(
        late["script"]["missed"],
        serde_json::json!(["wait-for:Step:25"]),
        "{late}"
    );
    let timeouts = late["script"]["timeouts"].as_array().unwrap();
    assert_eq!(timeouts.len(), 1);
    assert_eq!(timeouts[0]["test_id"], "Step");
    assert!(
        (25..2000).contains(&timeouts[0]["waited_ms"].as_u64().unwrap()),
        "{late}"
    );
    assert_eq!(late["script"]["steps"], 3);
    assert!(probe_texts(&late).contains(&"Resume"), "{late}");
}

#[test]
#[ignore = "packages a persisted counter and relaunches the same AppKit executable"]
fn seeded_probe_settings_stay_in_the_selected_directory() {
    use std::os::unix::fs::PermissionsExt;

    struct Domain(String);
    impl Drop for Domain {
        fn drop(&mut self) {
            let _ = Command::new("defaults").args(["delete", &self.0]).output();
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = format!(
        "org.example.settings.{}",
        root.file_name().unwrap().to_str().unwrap().replace('.', "")
    );
    fs::write(
        root.join("app.json"),
        format!(r#"{{"app":{{"id":"{id}","name":"Probe"}}}}"#),
    )
    .unwrap();
    fs::write(
        root.join("app.contract"),
        r#"component App:
  state n = 0 persist
  action inc():
    n = n + 1
  view:
    button(testId="inc", press=inc()):
      text `Count ${n}`
"#,
    )
    .unwrap();
    let product = build_app(
        root,
        &MacosBuildOptions {
            out_dir: Some(root.join("out")),
            unsigned: true,
            ..Default::default()
        },
    )
    .unwrap();
    let domain = Domain(id);
    let defaults = |op: &str, args: &[&str]| {
        let result = Command::new("defaults")
            .args([op, &domain.0, "exact.state.n"])
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        result.stdout
    };
    defaults("write", &["-string", "7"]);
    let report = root.join("report.json");
    let error = root.join("stderr");
    let run = |args: &[&str], press: bool, expected: Result<&str, &str>| {
        fs::write(&report, b"previous").unwrap();
        let mut cmd = Command::new(&product.executable);
        cmd.current_dir(root)
            .args(["--exact-background", "--exact-exit-after-probe"])
            .args(args)
            .stderr(fs::File::create(&error).unwrap());
        if press {
            cmd.args(["--exact-script", "press:inc"]);
        }
        let status = run_probe_command(&product.executable, &mut cmd);
        let diagnostic = fs::read_to_string(&error).unwrap();
        let bytes = fs::read(&report).unwrap();
        match expected {
            Ok(text) => {
                assert!(status.success(), "{diagnostic}");
                let scene = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(probe_texts(&scene), [text], "{args:?}");
            }
            Err(reason) => {
                assert_eq!(status.code(), Some(1), "{diagnostic}");
                assert!(diagnostic.contains(reason), "{diagnostic}");
                assert_eq!(bytes, b"previous");
            }
        }
    };
    let settings = "--exact-settings-dir";
    let probe = "--exact-probe";
    let in_dir =
        |dir, press, expected| run(&[probe, "report.json", settings, dir], press, expected);
    in_dir("A", true, Ok("Count 1"));
    in_dir("B", false, Ok("Count 0"));
    in_dir("A", false, Ok("Count 1"));
    run(&[probe, "report.json"], false, Ok("Count 7"));
    in_dir("app.json", true, Err(settings));
    assert_eq!(defaults("read", &[]), b"7\n");
    run(&[probe, "report.json", settings], true, Err(settings));
    run(&[settings, "A"], true, Err(probe));
    let slot = fs::read_dir(root.join("A"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(fs::read(&slot).unwrap(), b"1");
    for (size, text) in [(16384, "Count 1"), (16385, "Count 0")] {
        fs::write(&slot, format!("{:<size$}", 1)).unwrap();
        in_dir("A", false, Ok(text));
    }
    fs::remove_file(&slot).unwrap();
    std::os::unix::fs::symlink(root.join("app.json"), &slot).unwrap();
    in_dir("A", true, Err("read"));
    assert!(slot.is_symlink());

    let locked = root.join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    in_dir("locked", true, Err("save"));
    assert_eq!(defaults("read", &[]), b"7\n");
}

#[test]
#[ignore = "builds Shop and navigates to its AppKit entry control"]
fn shop_loads_local_modules_in_the_search_tab() {
    shop_search(false);
}

#[test]
#[ignore = "builds release Shop with the AppKit list worker and navigates to its entry control"]
fn shop_loads_local_modules_on_the_list_worker() {
    shop_search(true);
}

fn shop_search(release: bool) {
    let dir = tempfile::tempdir().unwrap();
    let product = build_app(
        &workspace_root().join("apps/shop"),
        &MacosBuildOptions {
            release,
            out_dir: Some(dir.path().join("out")),
            unsigned: true,
            ..Default::default()
        },
    )
    .unwrap();
    let receipt =
        fs::read_to_string(product.bundle.join("Contents/Resources/ExactModules.json")).unwrap();
    assert!(receipt.contains("local/item-entry") && receipt.contains("local/item-code"));
    let probe = run_with_probe_and_script(
        &product.executable,
        &dir.path().join("report.json"),
        Some("press:tab-search"),
    );
    assert!(
        probe_texts(&probe).contains(&"Search products by name."),
        "{probe}"
    );
}

fn check_app_modules(cache: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::write(app.join("app.contract"), include_str!("Panel.contract")).unwrap();
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(
        app.join("modules/apple/Panel.swift"),
        include_str!("../NativePanel.swift"),
    )
    .unwrap();
    fs::write(
        app.join("app.json"),
        r#"{
        "app":{"id":"org.example.launchparts","name":"LaunchParts"},
        "modules":["sample-panel","later-panel"],
        "launch":["reader","gate"],
        "host":{"macos":{"resources":[{"from":"sample","to":"Resources/Example/data.txt"}]}}
    }"#,
    )
    .unwrap();
    fs::write(app.join("sample"), "sample data").unwrap();
    for (name, source) in [
        (
            "reader",
            r#"import Foundation
enum ReaderLaunch: ExactLaunchPart {
  static func launch() throws -> () -> Void {
    let file = Bundle.main.resourceURL!.appendingPathComponent("Example/data.txt")
    print(try String(contentsOf: file, encoding: .utf8))
    return { print("reader closed") }
  }
}"#,
        ),
        (
            "gate",
            r#"import Foundation
enum GateLaunch: ExactLaunchPart {
  static func launch() throws -> () -> Void {
    print("gate open")
    if CommandLine.arguments.contains("--refuse") { throw CocoaError(.userCancelled) }
    return { print("gate closed") }
  }
}"#,
        ),
    ] {
        let root = app.join(format!("modules/{name}/apple/launch"));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(format!("{name}.swift")), source).unwrap();
    }
    let host = exact_macos::build::build_or_stamp_dev_host_generation(app, cache, Some(3)).unwrap();
    assert!(host.bundle.starts_with(cache.join("app-gen-3")));
    let log = app.join("events");
    for mode in ["--refuse", "--refuse-props", "normal", "--close-at-quit"] {
        let report = app.join(format!("{mode}.json"));
        let mut cmd = Command::new(&host.executable);
        cmd.current_dir(app)
            .env("CFFIXED_USER_HOME", app)
            .args([
                "--exact-background",
                "--exact-exit-after-probe",
                "--exact-probe",
            ])
            .arg(&report)
            .stdout(fs::File::create(&log).unwrap());
        if mode != "normal" {
            cmd.arg(mode);
        }
        if mode != "--refuse" {
            cmd.args([
                "--exact-script",
                "scroll:rows:900;scroll-settle:rows;press:other",
            ]);
        }
        let status = run_probe_command(&host.executable, &mut cmd);
        let events = fs::read_to_string(&log).unwrap();
        if mode == "--refuse" {
            assert!(!status.success() && !report.exists());
            assert_eq!(events, "sample data\ngate open\nreader closed\n");
        } else {
            assert!(status.success());
            let scene = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
            let labels = probe_texts(&scene);
            assert!(
                labels.contains(&"mounted") && !labels.contains(&"stale"),
                "{scene}"
            );
            assert_eq!(scene["script"]["steps"], 3, "{scene}");
            assert_eq!(scene["script"]["missed"], serde_json::json!([]), "{scene}");
            assert_eq!(scene["window_count"], 2, "{scene}");
            let recovery = if mode == "--refuse-props" {
                "panel recovered\n"
            } else {
                ""
            };
            assert_eq!(
                events,
                format!("sample data\ngate open\n{recovery}panel module closed\nauxiliary module closed\ngate closed\nreader closed\n")
            );
        }
    }
}

pub(super) fn check_image_results(app: &Path, out: &Path) {
    let fixture = r#"component App:
  state fallback = false
  state photos = 0
  state symbols = 0
  state failures = 0
  state reason = ""
  action photoLoaded:
    photos = photos + 1
  action symbolLoaded:
    symbols = symbols + 1
  action failed(message: string):
    failures = failures + 1
    reason = message
    fallback = true
  view:
    column:
      image (fallback ? "assets/sample.png" : "assets/missing.png") width=80 height=40 load=photoLoaded error=failed
      image "symbol:sf/star.fill" width=40 height=40 load=symbolLoaded
      text `${reason} ${failures}, photo ${photos}, symbol ${symbols}`
"#;
    fs::write(app.join("app.contract"), fixture).unwrap();
    let product = build_app(app, &release_in(out.join("image-results-build"))).unwrap();
    let report = out.join("image-results.json");
    let mut cmd = Command::new(&product.executable);
    cmd.args(["--exact-background", "--exact-probe"])
        .arg(&report)
        .arg("--exact-snapshot-png")
        .arg(out.join("image-results.png"))
        .arg("--exact-exit-after-probe");
    assert!(run_probe_command(&product.executable, &mut cmd).success());
    let probe = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    let texts = probe_texts(&probe);
    assert!(texts.contains(&"error 1, photo 1, symbol 1"), "{texts:?}");
}

#[test]
#[ignore = "builds and launches fresh and reused AppKit hosts"]
fn fresh_and_reused_hosts_render_the_same_plan() {
    use exact_macos::build::build_or_stamp_dev_host;
    let temp = tempfile::tempdir().unwrap();
    let cache = temp.path();
    let apps = workspace_root().join("apps");
    let render = |phase: &str| {
        let app = build_or_stamp_dev_host(&apps.join("apple-vectors"), cache).unwrap();
        let decision: serde_json::Value =
            serde_json::from_slice(&fs::read(cache.join("host-decision.json")).unwrap()).unwrap();
        assert_eq!(decision["action"], phase, "{decision}");
        let probe = run_with_probe(&app.executable, &cache.join(format!("{phase}.json")));
        assert!(probe["view_count"].as_u64().unwrap() >= 10);
        (
            app.plan_digest,
            probe["view_count"].clone(),
            probe["texts"].clone(),
        )
    };
    let fresh = render("rebuilt");
    let hello = build_or_stamp_dev_host(&apps.join("hello"), cache).unwrap();
    let plan = hello.bundle.join("Contents/Resources/plan.bin");
    let original = fs::read(&plan).unwrap();
    let record = cache.join("host-decision.json");
    fs::remove_file(&record).unwrap();
    fs::create_dir(&record).unwrap();
    assert!(build_or_stamp_dev_host(&apps.join("apple-vectors"), cache).is_err());
    assert_eq!(
        fs::read(plan).unwrap(),
        original,
        "failed publication replaced Hello"
    );
    fs::remove_dir(record).unwrap();
    assert_eq!(render("reused"), fresh);
}
