use exact_macos::{admit_plan, build::emit_links, select::select_for_plan, MacosAppConfig};

fn frame(attrs: &str) -> exact_plan::Plan {
    contract::compile(&format!(
        "component App:\n  view:\n    iframe {attrs} width=480\n"
    ))
    .unwrap()
}

#[test]
fn preparing_a_reader_requires_a_manifest_request_and_a_document() {
    let enabled = r#"{"host":{"macos":{"prewarmReader":true}}}"#;
    let config = MacosAppConfig::parse_json(enabled, "reader").unwrap();
    let cold = MacosAppConfig::defaults_for("reader");
    let passive = frame(r#""data:text/html,Hello" sandbox="""#);
    let text = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    for release in [false, true] {
        let links = |plan, cfg: &MacosAppConfig| emit_links(&select_for_plan(plan, cfg, release)).1;
        assert!(links(&passive, &config).contains("ExactWebViewPreparation("));
        assert!(links(&passive, &config).contains("class ExactWebViewPreparation"));
        assert!(!links(&passive, &cold).contains("ExactWebViewPreparation"));
        assert!(!links(&text, &config).contains("ExactWebViewPreparation"));
    }
    let invalid = enabled.replace("true", r#""yes""#);
    assert!(MacosAppConfig::parse_json(&invalid, "reader").is_err());
}

#[test]
fn bundled_reader_admission_and_selected_hooks_agree() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("message.html"), "<p>Hello</p>").unwrap();
    let plan = frame(r#""/message.html" sandbox="" testId="message""#);
    admit_plan(&plan, dir.path(), false).unwrap();
    let cfg = MacosAppConfig::defaults_for("reader");
    for release in [true, false] {
        let selected = select_for_plan(&plan, &cfg, release);
        let (header, links) = emit_links(&selected);
        assert!(header.contains("webview_sizes") && header.contains("webview_policy"));
        assert!(links.contains("ExactWebViewReader"));
        assert!(!selected.no_std);
        let hello = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
        let (header, links) = emit_links(&select_for_plan(&hello, &cfg, release));
        assert!(!header.contains("webview_"));
        assert!(!links.contains("ExactWebViewReader"));
    }
    assert!(admit_plan(&plan, dir.path(), true).is_err());
}

#[test]
fn a_reader_beside_a_virtualized_list_uses_only_worker_handles() {
    let plan = contract::compile(
        r#"component App:
  state rows = range(80)
  view:
    column width="100%":
      list virtualized=true width="100%" height=160:
        for i in rows key=`row-${i}`:
          row width="100%" height=32:
            text `Message ${i}`
      iframe "data:text/html,Hello" sandbox="" width="100%"
"#,
    )
    .unwrap();
    let mut config = MacosAppConfig::defaults_for("Reader");
    let selected = select_for_plan(&plan, &config, true);
    assert!(selected.webview && selected.worker_engine);
    let recipe = |cfg: &MacosAppConfig| {
        exact_macos::build::preview_recipe_args(&plan, cfg, true)
            .unwrap()
            .1
    };
    assert!(recipe(&config)
        .iter()
        .any(|arg| arg.contains("exact_mac_reader")));
    let (header, swift) = emit_links(&selected);
    for source in [header, swift] {
        assert!(source.contains("exact_worker_webview_policy"));
        assert!(source.contains("exact_worker_webview_sizes"));
        assert!(!source.contains("exact_session_webview_"));
    }
    config.worker_engine = false;
    assert!(!recipe(&config)
        .iter()
        .any(|arg| arg.contains("exact_mac_reader")));
    let direct = select_for_plan(&plan, &config, true);
    let (header, swift) = emit_links(&direct);
    assert!(header.contains("exact_session_webview_policy"));
    assert!(swift.contains("exact_session_webview_sizes"));
    assert!(!swift.contains("exact_worker_"));
}

#[test]
fn seeded_reader_reports_load_without_granting_guest_messages() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"component App:
  state ready = false
  action reveal:
    ready = true
  action receive(data: string):
    ready = data != ""
  view:
    column:
      if !ready:
        text "Reading"
      iframe "data:text/html,First" sandbox="" width=400 load=reveal
      iframe "data:text/html,Second" sandbox="" width=400
"#;
    let plan = contract::compile(source).unwrap();
    admit_plan(&plan, dir.path(), false).unwrap();
    let cfg = MacosAppConfig::defaults_for("reader");
    let selected = select_for_plan(&plan, &cfg, true);
    assert!(selected.captured.is_some_and(|inputs| inputs.shown));
    assert_eq!(selected.reader_loads.len(), 1);
    let (_, swift) = emit_links(&selected);
    assert!(swift.contains("SceneNativeEvent.load"));
    let passive = frame(r#""data:text/html,First" sandbox="""#);
    let (_, swift) = emit_links(&select_for_plan(&passive, &cfg, true));
    assert!(!swift.contains("SceneNativeEvent.load"));
    for other in ["close=reveal", "message=receive"] {
        let app = source.replace("load=reveal", &format!("load=reveal {other}"));
        let plan = contract::compile(&app).unwrap();
        assert!(admit_plan(&plan, dir.path(), false).is_err());
    }
    for handler in ["navigate", "navigatesuccess"] {
        let app = source.replace("load=reveal", &format!("load=reveal {handler}=reveal"));
        let plan = contract::compile(&app).unwrap();
        let errors = admit_plan(&plan, dir.path(), false).unwrap_err();
        let message = &errors[0].message;
        assert!(message.contains(&format!("`{handler}=`")), "{message}");
        assert!(!message.contains("data:text/html"), "{message}");
    }
}

#[test]
fn scripted_reader_needs_an_explicit_message_channel_and_a_local_source() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"component App:
  state note = "Waiting"
  state body = "data:text/html,First"
  action receive(data: string):
    note = data
  action closed:
    note = "Closed"
  view:
    column:
      text note
      iframe src=body sandbox="allow-scripts" message=receive close=closed
      iframe "data:text/html,Passive" sandbox=""
"#;
    let plan = contract::compile(source).unwrap();
    admit_plan(&plan, dir.path(), false).unwrap();
    let cfg = MacosAppConfig::defaults_for("reader");
    let selected = select_for_plan(&plan, &cfg, true);
    let (_, swift) = emit_links(&selected);
    assert!(selected.native_hints);
    assert!(swift.contains("SceneNativeEvent.message"));
    assert!(swift.contains("SceneNativeEvent.close"));
    assert!(!swift.contains("SceneNativeEvent.load"));
    let (_, passive) = emit_links(&select_for_plan(
        &frame(r#""data:text/html,Passive" sandbox="""#),
        &cfg,
        true,
    ));
    assert!(!passive.contains("SceneNativeEvent.message"));
    for other in [
        source.replace("allow-scripts", ""),
        source.replace("allow-scripts", "allow-scripts allow-same-origin"),
        source.replace("src=body", r#""https://example.invalid""#),
        source.replace(" message=receive", ""),
    ] {
        let plan = contract::compile(&other).unwrap();
        assert!(admit_plan(&plan, dir.path(), false).is_err(), "{other}");
    }
}

#[test]
fn seeded_unsupported_frames_are_refused_before_build() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("message.html"), "<p>Hello</p>").unwrap();
    for attrs in [
        r#""https://example.org" sandbox="""#,
        r#""/message.html" sandbox="allow-scripts""#,
        r#""/message.html""#,
        r#""/absent.html" sandbox="""#,
        r#""/message.html" sandbox="" apple.allowsMagnification=true"#,
        r#""/../message.html" sandbox="""#,
        r#""https://example.org" partition="work""#,
    ] {
        let failures = admit_plan(&frame(attrs), dir.path(), false).expect_err(attrs);
        assert!(failures[0].message.contains("iframe"), "{failures:?}");
    }
}

#[cfg(unix)]
#[test]
fn seeded_symlink_cannot_bundle_html_from_outside_the_app() {
    let root = tempfile::tempdir().unwrap();
    let app = root.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(root.path().join("outside.html"), "<p>Outside</p>").unwrap();
    std::os::unix::fs::symlink("../outside.html", app.join("message.html")).unwrap();
    let plan = frame(r#""/message.html" sandbox="""#);
    let errors = admit_plan(&plan, &app, false).unwrap_err();
    assert!(errors[0].message.contains("inside the app"));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "compiles and runs the WebKit navigation delegate without a window server"]
fn seeded_local_policy_is_single_use_and_drops_stale_decisions() {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("policy");
    // An app-owned provider makes ExactModules importable without the package embed stubs.
    assert!(Command::new("xcrun")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "swiftc",
            "-swift-version",
            "6",
            "-emit-module",
            "-module-name",
            "ExactModules",
            "../../modules/apple-runtime/ExactModules.swift",
            "-emit-module-path",
        ])
        .arg(dir.path().join("ExactModules.swiftmodule"))
        .status()
        .unwrap()
        .success());
    assert!(Command::new("xcrun")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["swiftc", "-swift-version", "6", "-I",])
        .arg(dir.path())
        .args([
            "../../modules/packages/webview/swift/ExactWebView.swift",
            "tests/ReaderPolicy.swift",
            "-o"
        ])
        .arg(&bin)
        .status()
        .unwrap()
        .success());
    assert!(Command::new(bin).status().unwrap().success());
}

#[test]
fn seeded_reader_cannot_load_a_document_from_another_plan_generation() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("message.html"), "<p>Initial</p>").unwrap();
    std::fs::write(dir.path().join("delivery.json"), "{}").unwrap();
    let errors =
        admit_plan(&frame(r#""/message.html" sandbox="""#), dir.path(), false).unwrap_err();
    assert!(errors[0].message.contains("delivery.json"));
}

#[test]
fn seeded_reactive_reader_admits_data_but_never_grants_navigation() {
    let dir = tempfile::tempdir().unwrap();
    let app = r#"component App:
  state message = "data:text/html,%3Cp%3EHello%3C%2Fp%3E"
  view:
    iframe src=message sandbox="" width=480 testId="message"
"#;
    let plan = contract::compile(app).unwrap();
    admit_plan(&plan, dir.path(), false).unwrap();
    let inline = frame(r#""data:text/html;charset=UTF-8;base64,SGVsbG8=" sandbox="""#);
    admit_plan(&inline, dir.path(), false).unwrap();
    for bad in [
        r#"sandbox="""#,
        r#""data:text/plain,Hello" sandbox="""#,
        r#""data:text/html,Hello" sandbox="allow-scripts""#,
    ] {
        assert!(admit_plan(&frame(bad), dir.path(), false).is_err(), "{bad}");
    }
    let unsafe_plan =
        contract::compile(&app.replace("sandbox=\"\"", "sandbox=\"allow-scripts\"")).unwrap();
    assert!(admit_plan(&unsafe_plan, dir.path(), false).is_err());
}
