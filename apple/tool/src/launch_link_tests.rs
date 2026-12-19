use super::*;
use serde_json::json;

#[test]
fn manifest_launch_link_defaults_and_refuses_wrong_values() {
    for (manifest, expected) in [
        (json!({}), true),
        (json!({"apple": {}}), true),
        (json!({"apple": {"launchLink": true}}), true),
        (json!({"apple": {"launchLink": false}}), false),
    ] {
        assert_eq!(launch_link(&manifest).unwrap(), expected);
    }
    for value in [json!(null), json!("false"), json!(0), json!([]), json!({})] {
        let error = launch_link(&json!({"apple": {"launchLink": value}}))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("apple.launchLink must be true or false; use false to opt out"),
            "{error}"
        );
    }
    for value in [json!(null), json!(false), json!("off"), json!([])] {
        assert!(launch_link(&json!({"apple": value}))
            .unwrap_err()
            .to_string()
            .contains("apple must be an object"));
    }
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../app.schema.json")).unwrap();
    assert_eq!(
        schema["properties"]["apple"]["properties"]["launchLink"]["type"],
        "boolean"
    );
    assert_eq!(
        schema["properties"]["apple"]["properties"]["launchLink"]["default"],
        true
    );
}

#[test]
fn wrong_manifest_value_refuses_before_compilation() {
    let directory = root().join(format!("target/launch-link/invalid-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("app.json"), json!({"app": {"id": "org.exact.invalid", "name": "Invalid"}, "apple": {"launchLink": "false"}}).to_string()).unwrap();
    let error = build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "hello",
        &directory.join("missing.contract"),
    )
    .unwrap_err();
    fs::remove_dir_all(directory).unwrap();
    let message = error.to_string();
    assert!(
        message.contains("/apple/launchLink")
            && message.contains("Write a value of type \"boolean\"."),
        "{error}"
    );
}

fn prepare_simulator(source: &Path) -> Failure {
    build_preparing(Options::release(true), source, |_| {
        Err("reached prebuild".into())
    })
    .unwrap_err()
}

fn assert_missing_extension(source: &Path, key: &str, extension: &str) {
    let refusal = prepare_simulator(source);
    assert_eq!(refusal.class(), exact_diag::Class::Finding, "{refusal}");
    let message = refusal.to_string();
    assert!(message.contains(extension), "{message}");
    assert!(
        message.contains(&format!("Remove `{key}` from app.json")),
        "{message}"
    );
    let core = build_app_core_from(Options::release(true), "sample", source).unwrap_err();
    assert_eq!(core.class(), exact_diag::Class::Finding, "{core}");
    assert_eq!(core.to_string(), message);
}

#[test]
fn seeded_widgets_stop_standalone_ios_builds_before_prebuild() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("app.contract");
    fs::write(
        &source,
        r#"component App:
  view:
    text "Ready"

type SummaryProps = { note: string }
component Summary:
  props:
    note: string
  view:
    text note
"#,
    )
    .unwrap();
    let write_widgets = |widgets: serde_json::Value| {
        let app =
            json!({"app": {"id": "org.example.sample", "name": "Sample"}, "widgets": widgets});
        fs::write(dir.path().join("app.json"), app.to_string()).unwrap();
    };
    write_widgets(json!([]));
    assert_eq!(prepare_simulator(&source).to_string(), "reached prebuild");

    let mut widget = json!({
        "kind": "sample", "families": ["systemSmall"], "component": "Summary",
        "props": "SummaryProps", "refresh": "refreshSummary", "preview": {"note": "Sample"}
    });
    write_widgets(json!([widget]));
    assert_missing_extension(&source, "widgets", "WidgetKit extension");

    widget.as_object_mut().unwrap().remove("refresh");
    write_widgets(json!([widget]));
    let invalid = build_app_core_from(Options::release(true), "sample", &source).unwrap_err();
    assert_eq!(invalid.class(), exact_diag::Class::Finding, "{invalid}");
    assert!(
        invalid.to_string().contains("/widgets/0/refresh"),
        "{invalid}"
    );
}

#[test]
fn seeded_share_target_stops_standalone_ios_builds_before_prebuild() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("app.contract");
    fs::write(
        &source,
        r#"routes nav:
  home "/" Home
  share "/share" Share
component App:
  view:
    main:
      outlet
component Home:
  view:
    text "Ready"
component Share:
  view:
    text "Shared"
"#,
    )
    .unwrap();
    let path = dir.path().join("app.json");
    let mut app =
        json!({"app": {"id": "com.example.sample", "name": "Sample"}, "host": {"ios": {}}});
    fs::write(&path, app.to_string()).unwrap();
    assert_eq!(prepare_simulator(&source).to_string(), "reached prebuild");

    app["share_target"] = json!({
        "action": "/share", "method": "POST", "enctype": "multipart/form-data",
        "params": {"text": "text"}
    });
    fs::write(&path, app.to_string()).unwrap();
    assert_missing_extension(&source, "share_target", "share extension");

    app["share_target"]
        .as_object_mut()
        .unwrap()
        .remove("params");
    fs::write(path, app.to_string()).unwrap();
    let invalid = build_app_core_from(Options::release(true), "sample", &source).unwrap_err();
    assert_eq!(invalid.class(), exact_diag::Class::Finding, "{invalid}");
    assert!(
        invalid.to_string().contains("/share_target/params"),
        "{invalid}"
    );
}

#[test]
fn worlds_manifest_plist_and_swift_hooks_add_zero_cost_to_hello() {
    // Missing or empty worlds map succeeds with empty map.
    assert!(worlds(&json!({})).unwrap().is_empty());
    assert!(worlds(&json!({"worlds": {}})).unwrap().is_empty());

    // Valid worlds map parses surface -> crate cleanly.
    let parsed = worlds(&json!({"worlds": {"world": "exact-game-plant-life"}})).unwrap();
    assert_eq!(
        parsed.get("world").map(String::as_str),
        Some("exact-game-plant-life")
    );

    // Invalid worlds declarations refuse with actionable errors.
    for bad in [
        json!({"worlds": []}),
        json!({"worlds": {"world": ""}}),
        json!({"worlds": {"world": 42}}),
        json!({"worlds": {"": "exact-game-plant-life"}}),
    ] {
        assert!(worlds(&bad).is_err(), "expected refusal for {bad}");
    }

    // Schema documents the optional worlds object.
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../app.schema.json")).unwrap();
    assert_eq!(schema["properties"]["worlds"]["type"], "object");

    // Info.plist emits CADisableMinimumFrameDurationOnPhone ONLY when high_refresh is true.
    let hello_plist = plist_for_world("org.exact.hello", false, false);
    assert!(!hello_plist.contains("CADisableMinimumFrameDurationOnPhone"));
    let world_plist = plist_for_world("org.exact.plant-life", false, true);
    assert!(world_plist.contains("<key>CADisableMinimumFrameDurationOnPhone</key><true/>"));

    // Info.plist registers a unique per-app URL scheme before the fallback `exact3` scheme
    // so external launchers do not route to a different installed exact3 app.
    assert!(hello_plist.contains("<string>exact3-hello</string><string>exact3</string>"));
    assert!(world_plist.contains("<string>exact3-plant-life</string><string>exact3</string>"));
    assert_eq!(
        publication::app_url_scheme("org.exact.skeleton.tier2-text-tier2.release"),
        "exact3-tier2-text-tier2-release"
    );

    // SwiftHooks emits inline nil for hello (zero codegen), SceneCanvas for 2D canvas,
    // and WorldView for world apps.
    let emit = |hooks: swift_hooks::SwiftHooks| {
        let mut out = String::new();
        hooks.emit(&mut out);
        out
    };
    let hello_hooks = emit(swift_hooks::SwiftHooks::default());
    assert!(hello_hooks.contains("func canvasViewType() -> UIView.Type? { nil }"));
    let canvas_hooks = emit(swift_hooks::SwiftHooks {
        canvas: true,
        ..swift_hooks::SwiftHooks::default()
    });
    assert!(canvas_hooks.contains("func canvasViewType() -> UIView.Type? { SceneCanvas.self }"));
    let world_hooks = emit(swift_hooks::SwiftHooks {
        canvas: true,
        worlds: true,
        ..swift_hooks::SwiftHooks::default()
    });
    assert!(world_hooks.contains("func canvasViewType() -> UIView.Type? { WorldView.self }"));

    // LLP 1212.003 D2 / P9: UIApplicationSupportsMultipleScenes flips true ONLY on multi-window plans.
    assert!(hello_plist.contains("<key>UIApplicationSupportsMultipleScenes</key><false/>"));
    let multi_plist =
        publication::plist_with_network("org.exact.notes", "Hello", false, false, true);
    assert!(multi_plist.contains("<key>UIApplicationSupportsMultipleScenes</key><true/>"));

    let hello_plan = contract::compile("component App\n  view\n    text \"Hello\"\n").unwrap();
    assert!(!publication::supports_multiple_scenes(&hello_plan));
    let multi_plan = contract::compile(
        "routes nav\n  home \"/\" Home\n    note \"/notes/:id: uint\" Note window=reuse\n  notfound NotFound\ncomponent App\n  view\n    main\n      outlet\ncomponent Home\n  view\n    text \"Home\"\ncomponent Note\n  props\n    id: number\n  view\n    text `${id}`\ncomponent NotFound\n  props\n    url: string\n  view\n    text url\n",
    )
    .unwrap();
    assert!(publication::supports_multiple_scenes(&multi_plan));
    let mut split_hooks = swift_hooks::SwiftHooks::default();
    split_hooks.configure_window_hosts(&multi_plan, true, true, false, false, false);
    let emitted = emit(split_hooks);
    assert!(emitted.contains("exact_session_create_in_app"));
    assert!(emitted.contains("WeakSessionBox"));
    assert!(emitted.contains("exactDropSessionBox"));
    assert!(!hello_hooks.contains("exact_app_create"));
    assert!(!hello_hooks.contains("ensureSplitHost"));
    assert!(!hello_hooks.contains("ensureWindowHost"));
}

#[test]
fn declared_ios_url_schemes_open_the_app_after_its_own() {
    let manifest = |json| contract::Manifest {
        json,
        ..contract::Manifest::default()
    };
    let render = |json: serde_json::Value| {
        let manifest = manifest(json);
        let opts = publication::plist_options(
            "org.exact.hello",
            "Hello",
            false,
            false,
            false,
            Vec::new(),
            &manifest,
        )
        .unwrap();
        exact_apple_stamp::plist::render_info_plist(&opts)
    };
    // An app that declares no scheme of its own keeps exactly the Info.plist it had.
    let plain = plist("org.exact.hello", false);
    assert_eq!(render(json!({})), plain);
    // open_url.schemes names other apps' schemes to open, never schemes this app answers.
    // The opener reads them back from LSApplicationQueriesSchemes, as in a stamped host.
    let opens = render(json!({"open_url": {"schemes": ["vscode"]}}));
    let queried = "<key>LSApplicationQueriesSchemes</key><array><string>vscode</string></array>\n";
    assert_eq!(opens.replace(queried, ""), plain);
    assert!(opens.contains(queried), "{opens}");
    let declared = render(json!({"host": {"ios": {"urlSchemes": [
        "pocketlab-exact", "EXACT3", "exact3-hello", "Pocketlab-Exact", "lab.v2"
    ]}}}));
    assert!(
        declared.contains(
            "<key>CFBundleURLSchemes</key><array><string>exact3-hello</string><string>exact3</string><string>pocketlab-exact</string><string>lab.v2</string></array>"
        ),
        "{declared}"
    );
    assert_eq!(declared.matches("CFBundleURLTypes").count(), 1);
}
