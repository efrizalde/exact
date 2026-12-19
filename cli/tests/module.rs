use exact_op::Verdict;
use std::fs;
#[test]
fn local_module_starter_preserves_the_manifest_and_refuses_overwrites() {
    for packages in [
        r#"["@exact/clipboard"]"#,
        r#"{"@exact/clipboard":{}}"#,
        "null",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path();
        let manifest = app.join("app.json");
        fs::write(
            &manifest,
            format!(r#"{{"name":"Shop","packages":{packages}}}"#),
        )
        .unwrap();
        let run = |slug: &str| exact_cli::run(&["module".into(), "new".into(), slug.into()], app);
        assert_ne!(run("../outside").verdict, Verdict::Pass);
        let result = run("barcode");
        assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
        let saved = fs::read_to_string(&manifest).unwrap();
        assert!(saved.contains("local/barcode") && saved.contains("Shop"));
        assert!(packages == "null" || saved.contains("@exact/clipboard"));
        for expected in [
            "module.contract",
            "web/index.mjs",
            "ios/Barcode.swift",
            "macos/Barcode.swift",
            "android/Barcode.kt",
        ] {
            assert!(app.join("modules/barcode").join(expected).is_file());
        }
        let file = app.join("modules/barcode/module.contract");
        fs::write(&file, "authored").unwrap();
        assert_ne!(run("barcode").verdict, Verdict::Pass);
        assert_eq!(fs::read_to_string(&file).unwrap(), "authored");
        assert_eq!(fs::read_to_string(&manifest).unwrap(), saved);
    }
}

#[test]
fn push_checks_signed_package_siblings_and_refuses_changed_provider_code() {
    use exact_module_schema::{local, Target};
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"app.shop","name":"Shop"}}"#,
    )
    .unwrap();
    let run = |args: &[&str]| {
        exact_cli::run(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>(), app)
    };
    assert_eq!(run(&["module", "new", "barcode"]).verdict, Verdict::Pass);
    fs::write(
        app.join("modules/barcode/module.contract"),
        "module:\n  async read() -> string\n  async sibling() -> string\n",
    )
    .unwrap();
    let save = |op: &str, name: &str| {
        fs::write(app.join("app.contract"),format!("use {op} from \"local/barcode\"\ncomponent App:\n  mutation answer as shape string\n  action start:\n    send answer = {op}()\n  view:\n    button \"Start\" press=start\n")).unwrap();
        let plan = contract::compile_path(&app.join("app.contract")).unwrap();
        let receipt = local::release(app, &plan, Target::Ios).unwrap().unwrap();
        fs::write(app.join(name), receipt).unwrap();
    };
    let command = [
        "push",
        "--check",
        "--recovery",
        "linked.json",
        "--candidate",
        "candidate.json",
    ];
    save("read", "linked.json");
    let inspect = ["module", "inspect", "ios", "--receipt", "candidate.json"];
    // An ambiguous web provider must not poison the selected native target.
    fs::write(
        app.join("modules/barcode/web/index.ts"),
        "export function read() {}",
    )
    .unwrap();
    assert_ne!(run(&["module", "inspect", "web"]).verdict, Verdict::Pass);
    let linked = run(&inspect);
    assert_eq!(linked.verdict, Verdict::Pass, "{:?}", linked.findings);
    assert_eq!(
        fs::read(app.join("candidate.json")).unwrap(),
        fs::read(app.join("linked.json")).unwrap()
    );
    assert_ne!(run(&inspect).verdict, Verdict::Pass);
    assert_ne!(
        run(&["module", "inspect", "windows"]).verdict,
        Verdict::Pass
    );
    save("sibling", "candidate.json");
    assert_eq!(run(&command).verdict, Verdict::Pass);
    fs::write(app.join("modules/barcode/ios/Barcode.swift"), "// changed").unwrap();
    save("sibling", "candidate.json");
    assert_ne!(run(&command).verdict, Verdict::Pass);
    fs::write(
        app.join("app.contract"),
        "component App:\n  view:\n    text \"Dropped\"\n",
    )
    .unwrap();
    fs::remove_file(app.join("candidate.json")).unwrap();
    assert_eq!(run(&inspect).verdict, Verdict::Pass);
    assert_eq!(run(&command).verdict, Verdict::Pass);
    assert_ne!(
        run(&["push", "--candidate", "candidate.json"]).verdict,
        Verdict::Pass
    );
}

#[test]
fn android_build_does_not_claim_a_release_without_an_apk() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"org.example.demo","name":"Demo"}}"#,
    )
    .unwrap();
    let run = |flags: &[&str]| {
        let mut args = vec!["build".into(), "android".into(), "--release".into()];
        args.extend(flags.iter().map(|s| s.to_string()));
        exact_cli::run(&args, app)
    };
    let plan = run(&["--plan"]);
    assert!(plan.artifacts.is_empty());
    assert!(!app.join(".exact/build/android").exists());
    // A plan can describe this host. No source exists for a real build.
    assert_ne!(run(&[]).verdict, Verdict::Pass);
    fs::write(
        app.join("app.contract"),
        "component App:\n  view:\n    text \"Hello\"\n",
    )
    .unwrap();
    assert_ne!(run(&["--unsigned"]).verdict, Verdict::Pass);
    assert_ne!(run(&["--profile", "play"]).verdict, Verdict::Pass);
}

#[test]
fn installed_starter_points_to_the_packaged_guide() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    let guide = app.join("core/examples/modules/AUTHORING.md");
    fs::create_dir_all(guide.parent().unwrap()).unwrap();
    fs::write(&guide, "Guide").unwrap();
    fs::write(app.join("app.json"), r#"{"name":"Demo"}"#).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_exact"))
        .current_dir(app)
        .env("EXACT_TOOLCHAIN_ROOT", app.join("core"))
        .args(["module", "new", "badge"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains(guide.to_str().unwrap()));
}

#[test]
fn hostless_walk_reports_unanswered_local_calls_as_incomplete() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Meter","app":{"id":"example.meter","name":"Meter"}}"#,
    )
    .unwrap();
    let created = exact_cli::run(&["module".into(), "new".into(), "meter".into()], app);
    assert_eq!(created.verdict, Verdict::Pass);
    fs::write(
        app.join("app.contract"),
        r#"use read from "local/meter"
component App:
  mutation answer as shape string
  action readValue:
    send answer = read()
  view:
    button "Read" press=readValue
"#,
    )
    .unwrap();
    let request = exact_session::api::VerifyRequest {
        depth: Some(2),
        states: Some(30),
        ..Default::default()
    };
    let verdict = exact_session_verify::served(app, request);
    assert_eq!(
        verdict.findings[0].id, "verify.incomplete",
        "{:?}",
        verdict.findings
    );
    assert!(verdict.findings[0].message.contains("`read`"));
    assert!(verdict.result.is_null());
}

#[test]
fn installed_build_checks_the_pin_before_planning_or_exporting() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::write(
        app.join("app.contract"),
        "component App:\n  view:\n    text \"Hello\"\n",
    )
    .unwrap();
    let core = app.join("a".repeat(64));
    fs::create_dir(&core).unwrap();
    let entry =
        exact_toolchain::component_entry(exact_toolchain::Component::Core, exact_toolchain::TARGET);
    let manifest = serde_json::json!({
        "version": 2, "commit": "b".repeat(40), "target": exact_toolchain::TARGET,
        "component": "core", "parts": {},
        "files": { (entry): {"sha256":"d".repeat(64), "bytes":1, "executable":true} }
    });
    fs::write(core.join("manifest.json"), manifest.to_string()).unwrap();
    for (platform, extra) in [
        ("android", vec![]),
        ("macos", vec![]),
        ("macos", vec!["--export-host-pack"]),
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_exact"))
            .current_dir(app)
            .env("EXACT_TOOLCHAIN_ROOT", &core)
            .args(["build", platform, "--release", "--plan", "--json"])
            .args(extra)
            .output()
            .unwrap();
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["result"]["state"], "blocked", "{result}");
        assert!(!result["result"]["blockers"].as_array().unwrap().is_empty());
        assert!(!app.join(".exact/build").exists());
    }
}
