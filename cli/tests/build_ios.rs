//! End-to-end CLI tests for `exact build ios [--plan] [--unsigned]` including
//! stdout envelope purity, stderr NDJSON step events, and zero-download `--plan`
//! (`LLP 1242` D3, D4, D6).

use exact_apple_stamp::host_manifest::{sha256_hex, HostPackManifest, HOST_MANIFEST_REL_PATH};
use exact_apple_stamp::SdkTarget;
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

const COMMIT: &str = "cccccccccccccccccccccccccccccccccccccccc";

fn exact_bin() -> &'static str {
    env!("CARGO_BIN_EXE_exact")
}

fn make_app(dir: &Path) {
    fs::write(
        dir.join("app.contract"),
        "component Hello\n  view\n    text \"Hello world\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("app.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "name": "Hello",
            "short_name": "Hello",
            "app": { "id": "com.exact.hello", "name": "Hello", "version": "1.2.0" },
            "host": { "ios": { "minimumOS": "17.0", "deviceFamily": ["iphone", "ipad"], "associatedDomains": ["applinks:example.org"] } },
            "deploy": { "store": { "ios": "0" } }
        }))
        .unwrap(),
    )
    .unwrap();
}

fn make_host_pack(dir: &Path, sdk: SdkTarget) {
    let mut manifest = HostPackManifest::default_for(sdk);
    manifest.commit = COMMIT.into();
    let template = &mut manifest.hosts[0];
    let bundle_dir = dir.join(&template.bundle_dir);
    fs::create_dir_all(&bundle_dir).unwrap();
    let exec_bytes = b"\xcf\xfa\xed\xfecli-test-unsigned-host-binary";
    let exec_path = bundle_dir.join(&template.executable_name);
    fs::write(&exec_path, exec_bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exec_path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    template.executable_sha256 = sha256_hex(exec_bytes);
    template.host_bytes = exec_bytes.len() as u64;
    let path = dir.join(HOST_MANIFEST_REL_PATH);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
}

#[test]
fn build_ios_plan_classifies_in_process_without_download_or_checkout() {
    let app = TempDir::new().unwrap();
    make_app(app.path());
    let output = Command::new(exact_bin())
        .current_dir(app.path())
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .env_remove("EXACT_TOOLCHAIN_ORIGIN")
        .args(["build", "ios", "--plan", "--json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let env: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(env["verdict"], "pass");
    assert_eq!(env["result"]["flavor"], "development");
    assert_eq!(env["result"]["stampable"], true);
    if cfg!(windows) {
        assert!(env["result"]["build_mode"].is_null());
    } else {
        assert_eq!(env["result"]["build_mode"], "local-stamp");
    }
    assert_eq!(env["result"]["host"]["host_id"], "dev-device");
    assert_eq!(env["result"]["host"]["engine"], "core");
    assert!(env["result"]["entitlements"]
        .as_str()
        .unwrap()
        .contains("<key>get-task-allow</key>"));
}

#[test]
fn build_ios_plan_identifies_an_invalid_toolchain_root() {
    let app = TempDir::new().unwrap();
    make_app(app.path());
    let output = Command::new(exact_bin())
        .current_dir(app.path())
        .env("EXACT_TOOLCHAIN_ROOT", app.path())
        .args(["build", "ios", "--plan", "--json"])
        .output()
        .unwrap();
    let env: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(3), "{env}");
    let finding = &env["findings"][0];
    assert_eq!(finding["id"], "build.host-unavailable");
    let message = finding["message"].as_str().unwrap();
    assert!(message.contains("manifest.json") && message.contains("unset EXACT_TOOLCHAIN_ROOT"));
}

#[test]
fn build_ios_unsigned_emits_pure_stdout_envelope_and_stderr_ndjson_events() {
    let app = TempDir::new().unwrap();
    let pack = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    make_app(app.path());
    make_host_pack(pack.path(), SdkTarget::Device);

    let output = Command::new(exact_bin())
        .current_dir(app.path())
        .env("PATH", "")
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .env_remove("EXACT_TOOLCHAIN_ORIGIN")
        .args([
            "build",
            "ios",
            "--unsigned",
            "--host-pack",
            pack.path().to_str().unwrap(),
            "--out",
            out.path().to_str().unwrap(),
            "--bundle-id",
            "com.example.stamped",
            "--version",
            "3.0.1",
            "--build-number",
            "99",
            "--json",
        ])
        .output()
        .unwrap();
    if cfg!(windows) {
        let env: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(env["findings"][0]["id"], "build.stamp-refused");
        assert_eq!(
            env["findings"][0]["message"],
            "stamp.publication: iOS stamping requires a Linux or Apple host"
        );
        assert!(std::fs::read_dir(out.path()).unwrap().next().is_none());
        return;
    }
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    // stdout MUST be strictly one valid JSON envelope.
    let env: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(env["verdict"], "pass");
    assert_eq!(env["result"]["signed"], false);
    assert_eq!(env["result"]["distributable"], false);
    assert_eq!(env["result"]["flavor"], "development");
    assert!(Path::new(env["result"]["bundle"].as_str().unwrap()).is_dir());
    assert!(Path::new(env["result"]["entitlements_path"].as_str().unwrap()).is_file());
    assert!(Path::new(env["result"]["cohort_path"].as_str().unwrap()).is_file());
    assert!(Path::new(env["result"]["build_record_path"].as_str().unwrap()).is_file());

    // stderr MUST carry structured NDJSON build.step start/done events.
    let stderr = String::from_utf8(output.stderr).unwrap();
    let events: Vec<serde_json::Value> = stderr
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid NDJSON event on stderr"))
        .collect();
    assert!(
        events.len() >= 8,
        "expected >= 8 start/done build.step events, got {events:?}"
    );
    assert!(events.iter().all(|e| e["event"] == "build.step"));
    assert!(events.iter().any(|e| e["step"] == "bundle-assembly"
        && e["phase"] == "done"
        && e["elapsed_ms"].is_u64()));
}

#[test]
fn build_ios_release_unsigned_is_always_refused() {
    let app = TempDir::new().unwrap();
    make_app(app.path());
    let output = Command::new(exact_bin())
        .current_dir(app.path())
        .args(["build", "ios", "--release", "--unsigned", "--json"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let env: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(env["verdict"], "findings");
    assert_eq!(
        env["findings"][0]["id"],
        "build.release-requires-catalogue-link"
    );
}

#[test]
fn release_plan_derives_metadata_without_opening_a_development_pack() {
    let app = TempDir::new().unwrap();
    make_app(app.path());
    let manifest = app.path().join("app.json");
    let mut settings: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    settings["grants"] = serde_json::json!(["clipboard.write"]);
    fs::write(manifest, serde_json::to_vec(&settings).unwrap()).unwrap();
    fs::write(
        app.path().join("app.contract"),
        r#"component App:
  action copy:
    copyText("Diary")
  view:
    button "Copy" press=copy
"#,
    )
    .unwrap();
    let plan = |extra: &[&str]| {
        let output = Command::new(exact_bin())
            .current_dir(app.path())
            .env_remove("EXACT_TOOLCHAIN_ROOT")
            .args([
                "build",
                "ios",
                "--release",
                "--plan",
                "--json",
                "--host-pack",
                "missing",
            ])
            .args(extra)
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let env = plan(&[]);
    assert_eq!(env["verdict"], "pass", "{env}");
    let result = &env["result"];
    assert_eq!(result["stampable"], false);
    assert_eq!(result["distributable"], false);
    assert_eq!(
        result["native_reasons"][0]["kind"],
        "release_requires_catalogue_link"
    );
    assert_eq!(result["native_reasons"].as_array().unwrap().len(), 1);
    assert_eq!(result["grants"], serde_json::json!(["clipboard.write"]));
    assert_eq!(result.get("host"), Some(&serde_json::Value::Null));
    assert_eq!(result.get("symbol_archive"), Some(&serde_json::Value::Null));
    let entitlements = result["entitlements"].as_str().unwrap();
    assert!(entitlements.contains("<string>applinks:example.org</string>"));
    assert!(!entitlements.contains("get-task-allow"));
    let invalid = plan(&["--version", "broken"]);
    assert_eq!(invalid["verdict"], "findings");
    assert!(invalid["findings"][0]["message"]
        .as_str()
        .unwrap()
        .contains("CFBundleShortVersionString"));
}

fn mobile(app: &Path, args: &str, sdk: bool) -> serde_json::Value {
    let mut command = Command::new(exact_bin());
    command
        .current_dir(app)
        .env("HOME", app)
        .env("PATH", "")
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .env("EXACT_TOOLCHAIN_ORIGIN", "http://127.0.0.1:1")
        .env_remove("EXACT_REMOTE_IOS_HOST")
        .env_remove("ANDROID_SDK_ROOT")
        .env_remove("ANDROID_HOME")
        .args(args.split_whitespace());
    if sdk {
        command.env("ANDROID_HOME", app);
    }
    let plain = command.output().unwrap();
    let out = command.arg("--json").output().unwrap();
    assert_eq!(plain.status.code(), out.status.code());
    let env: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        out.status.code().unwrap(),
        env["exit_code"],
        "{args}: {env}"
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&plain.stdout),
        String::from_utf8_lossy(&plain.stderr)
    );
    assert!(!text.contains("exact-symbols-"), "{text}");
    if env["result"]["state"] == "blocked" {
        assert!(text.contains("blocked"), "{text}");
    }
    assert_eq!(env["artifacts"], serde_json::json!([]), "{args}: {env}");
    assert!(!app.join(".exact").exists());
    assert!(!app.join("output").exists());
    env
}

#[test]
fn app_drop_release_points_native_previews_to_the_payload_guide() {
    let app = TempDir::new().unwrap();
    make_app(app.path());
    fs::write(app.path().join("delivery.json"), "{}").unwrap();
    let preview = mobile(app.path(), "build ios --profile app-drop --plan", false);
    assert_eq!(preview["result"]["stampable"], false);
    let release = mobile(app.path(), "build ios --profile app-drop --release", false);
    let finding = &release["findings"][0];
    assert_eq!(finding["id"], "build.release-requires-catalogue-link");
    let message = finding["message"].as_str().unwrap();
    assert!(message.contains("toolchain/guides/store.md"), "{message}");
    assert!(message.contains("ios-payload"), "{message}");
}

#[test]
fn mobile_plans_admit_the_source_without_running_a_builder() {
    let dir = TempDir::new().unwrap();
    let app = dir.path();
    make_app(app);
    for (host, profile, format) in [
        ("ios", "app-store", "ipa"),
        ("android", "play", "aab"),
        ("android", "direct", "apk"),
    ] {
        let cmd = format!("build {host} --release --profile {profile} --plan --out output");
        let env = mobile(app, &cmd, false);
        assert_eq!(env["verdict"], "pass", "{cmd}: {env}");
        let r = &env["result"];
        assert_eq!(r["state"], "blocked");
        assert_eq!(r["format"], format);
        assert_eq!(r["distributable"], false);
        assert!(r["blockers"].as_array().unwrap().len() >= 1);
        assert!(r["symbol_archive"].is_null());
        if profile == "app-store" || profile == "play" {
            let refusal = mobile(
                app,
                &format!("build {host} --release --profile {profile} --out output"),
                false,
            );
            let finding = &refusal["findings"][0];
            assert_eq!(finding["id"], "build.producer-unavailable", "{refusal}");
            assert_eq!(finding["message"], r["blockers"][0]);
            let repair = format!("exact build {host} --plan --json --release --profile {profile}");
            let argv: Vec<_> = repair.split_whitespace().collect();
            assert_eq!(
                finding["fixes"][0]["action"]["argv"],
                serde_json::json!(argv)
            );
            if host == "ios" {
                assert!(finding["message"]
                    .as_str()
                    .unwrap()
                    .contains("prepared device archive"));
            }
        }
    }
    let device = mobile(app, "build ios --profile app-drop --plan", false);
    assert_eq!(device["verdict"], "pass", "{device}");
    assert_eq!(device["result"]["profile"], "app-drop");
    assert_eq!(device["result"]["distributable"], false);
    let apk = mobile(app, "build android --profile app-drop --plan", true);
    assert_eq!(apk["verdict"], "pass", "{apk}");
    assert_eq!(apk["result"]["profile"], "app-drop");
    assert_eq!(apk["result"]["format"], "apk");
    assert_eq!(apk["result"]["distributable"], false);
    for args in [
        "ios --profile app-drop --sdk simulator",
        "ios --release --profile play",
        "android --release --profile app-store",
        "ios --profile app-store",
        "android --profile play",
        "ios --release --sdk simulator",
        "android --release --sdk device",
        "android --release --profile typo",
    ] {
        let env = mobile(app, &format!("build {args} --plan"), true);
        assert_ne!(env["verdict"], "pass", "{args}");
        assert_ne!(env["exit_code"], 4);
    }
    fs::write(
        app.join("app.contract"),
        "component Bad:\n  view:\n    text missingName\n",
    )
    .unwrap();
    for host in ["ios", "android"] {
        let check = mobile(app, &format!("check {host} app.contract"), false);
        assert_ne!(check["verdict"], "pass");
        for mode in ["--release --plan", "--release"] {
            let env = mobile(app, &format!("build {host} {mode}"), false);
            assert_eq!(env["findings"], check["findings"]);
        }
    }
}

#[test]
fn mobile_refuses_missing_producers_and_empty_pushes() {
    let dir = TempDir::new().unwrap();
    make_app(dir.path());
    for args in [
        "build android",
        "build android --release",
        "push",
        "push --profile app-store",
        "push --stage",
        "push --candidate app.json",
        "push --check --candidate app.json",
        "push --check --recovery app.json",
    ] {
        let env = mobile(dir.path(), args, true);
        assert_ne!(env["verdict"], "pass", "{args}: {env}");
        assert_ne!(env["exit_code"], 4);
        assert!(env["result"].is_null());
    }
}

#[test]
fn store_input_needs_an_independent_approval_and_matching_profile() {
    let dir = TempDir::new().unwrap();
    make_app(dir.path());
    for args in [
        "android --release --profile play --store-input prepared",
        "android --release --profile play --expect abc",
        "ios --release --profile app-store --store-input prepared --expect abc --unsigned",
        "web --store-input prepared --expect abc",
        "android --release --profile direct --store-input prepared --expect abc",
    ] {
        let env = mobile(dir.path(), &format!("build {args} --plan"), false);
        assert_ne!(env["verdict"], "pass", "{args}: {env}");
        assert_ne!(env["exit_code"], 4);
        assert!(
            env["findings"][0]["message"]
                .as_str()
                .unwrap()
                .contains("--store-input"),
            "{env}"
        );
    }
}

#[test]
fn release_is_read_only_until_approval_and_a_fresh_destination() {
    let dir = TempDir::new().unwrap();
    make_app(dir.path());
    for platform in ["android", "ios"] {
        let command = format!("release {platform}");
        let report = mobile(dir.path(), &command, false);
        assert_eq!(report["verdict"], "pass", "{report}");
        assert_eq!(report["result"]["target"], platform);
        assert_eq!(report["result"]["state"], "inspection");
        assert_eq!(report["result"]["signed"], false);
        assert!(report["result"]["store"]["blockers"].is_array());
        for flags in ["--out result", "--store-input source", "--expect abc"] {
            let refused = mobile(dir.path(), &format!("{command} {flags}"), false);
            assert_ne!(refused["verdict"], "pass", "{refused}");
            assert_ne!(refused["exit_code"], 4, "{refused}");
        }
        assert!(!dir.path().join("result").exists());
    }
}

#[test]
fn release_stages_an_approved_export_without_signing_or_uploading() {
    let dir = TempDir::new().unwrap();
    let app = dir.path().join("app");
    let export = dir.path().join("export");
    fs::create_dir(&app).unwrap();
    fs::create_dir(&export).unwrap();
    make_app(&app);
    let blob = b"approved package";
    let mut files = serde_json::Map::new();
    for name in ["app.ipa", "symbols.zip"] {
        fs::write(export.join(name), blob).unwrap();
        files.insert(
            name.into(),
            serde_json::json!({"bytes":blob.len(),"sha256":sha256_hex(blob)}),
        );
    }
    let receipt = serde_json::to_vec(&serde_json::json!({
        "platform":"ios", "product":"ios-archive", "schema":1, "rehearsal":false,
        "id":"com.exact.hello", "version":"1.0", "build":"2", "team":"ABCDEFGHIJ",
        "certificate":"a".repeat(64), "files":files,
    }))
    .unwrap();
    fs::write(export.join("receipt.json"), &receipt).unwrap();
    let destination = serde_json::json!({
        "appId":"com.exact.hello","ascAppId":"123456","appleTeamId":"ABCDEFGHIJ",
        "projectId":"11111111-1111-4111-8111-111111111111","slug":"hello",
        "profileUUID":"22222222-2222-4222-8222-222222222222","certificateSHA256":"a".repeat(64),
    });
    fs::write(dir.path().join("destination.json"), destination.to_string()).unwrap();
    let run = |flags: &str| -> serde_json::Value {
        let output = Command::new(exact_bin())
            .current_dir(&app)
            .args([
                "release",
                "ios",
                "--json",
                "--expect",
                &sha256_hex(&receipt),
            ])
            .args(flags.split_whitespace())
            .output()
            .unwrap();
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let flags = "--eas ../destination.json --from-export ../export";
    for bad in [
        "--from-export ../export",
        "--eas ../destination.json",
        &format!("{flags} --store-input ../export"),
        &format!("{flags} --build-number 3"),
    ] {
        let refused = run(&format!("{bad} --out ../submit"));
        assert_ne!(refused["verdict"], "pass", "{refused}");
    }
    let check = run(flags);
    assert_eq!(check["result"]["state"], "inspection", "{check}");
    assert_eq!(check["result"]["store"]["ready"], true);
    assert!(!dir.path().join("submit").exists());
    let stage = format!("{flags} --out ../submit");
    let result = run(&stage);
    assert_eq!(result["result"]["state"], "handoff", "{result}");
    assert_eq!(result["result"]["signed"], false);
    assert_eq!(result["artifacts"].as_array().unwrap().len(), 4);
    assert_eq!(
        result["result"]["store"]["argv"][6],
        "--no-auto-testflight-setup"
    );
    assert_eq!(fs::read(dir.path().join("submit/app.ipa")).unwrap(), blob);
    assert_ne!(run(&stage)["verdict"], "pass");
}
