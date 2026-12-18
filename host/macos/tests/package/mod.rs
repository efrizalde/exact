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
