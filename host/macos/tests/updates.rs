use exact_macos::{build::emit_links, select::select_for_plan, MacosAppConfig};

#[test]
fn seeded_no_delivery_host_on_hello() {
    let hello = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    let selected = select_for_plan(&hello, &MacosAppConfig::defaults_for("hello"), true);
    let (header, swift) = emit_links(&selected);
    assert!(swift.contains("func loadMacLaunchPlan"));
    assert!(!header.contains("exact_delivery_open"));
    assert!(!swift.contains("DeliveryHost"));
}

#[test]
fn seeded_worker_and_window_lifetimes_are_bounded() {
    let app = include_str!("../swift/App.swift");
    let chrome = include_str!("../swift/Chrome.swift");
    let session = include_str!("../swift/SessionView.swift");
    let menus = include_str!("../swift/Menus.swift");
    let windows = include_str!("../src/links_desktop.rs");
    let hooks = include_str!("../src/updates.rs");
    let (setup, window) = app.split_once("let win = ExactWindow(").unwrap();
    assert!(setup.contains("startMacCalls(earlyView, planData)"));
    // The kept plan stays clean, evictable file pages instead of a heap copy.
    assert!(setup.contains("Data(contentsOf: planURL, options: .mappedIfSafe)"));
    let vectors = include_str!("../swift/Vectors.swift");
    assert!(vectors.contains("Data(contentsOf: url, options: .mappedIfSafe)"));
    assert!(window.contains("let view = earlyView ?? makeView()"));
    assert!(app.contains("sessionView = nil"));
    assert!(chrome.contains("sv.retireWindow()"));
    assert!(session.contains("guard !retired, let session"));
    assert!(menus.contains("activeHost?.removeProjectedMenusFromMainMenu()"));
    assert!(menus.contains("case NSWindow.didResignKeyNotification:"));
    assert!(windows.contains("host.window?.performClose(nil)"));
    assert!(hooks.contains("markAbnormalExit"));
    let (_, launch) = setup
        .split_once("guard launchParts.start() else {")
        .unwrap();
    let (refusal, after_launch) = launch.split_once('}').unwrap();
    assert!(refusal.contains("macDeliveryRefused()") && !refusal.contains("closeMacUpdates"));
    let (menus, read) = after_launch
        .split_once("guard let bundledPlan else {")
        .unwrap();
    assert!(menus.contains("installStandardMenuBar()"));
    let (missing, load) = read.split_once('}').unwrap();
    assert!(missing.contains("launchParts.stop()") && missing.contains("exit(EXIT_FAILURE)"));
    assert!(load.contains("loadMacLaunchPlan("));
    assert!(setup.contains("backgroundColor = .windowBackgroundColor"));
    assert!(!include_str!("../src/calls.rs").contains("Bundle.main.url(forResource: \"app\""));
}

#[test]
fn seeded_split_ownership_requires_a_store_and_distinct_source_names() {
    for bad in [
        r#"{"storeSources":["writeNote"]}"#,
        r#"{"store":true,"storeSources":[""]}"#,
        r#"{"store":true,"storeSources":["writeNote","writeNote"]}"#,
        r#"{"store":true,"storeSources":false}"#,
    ] {
        let manifest = format!(r#"{{"host":{{"macos":{bad}}}}}"#);
        assert!(
            MacosAppConfig::parse_json(&manifest, "notes").is_err(),
            "{bad}"
        );
    }
}

#[test]
fn seeded_mixed_app_links_both_carriers_and_only_opted_in_discard() {
    let plan = contract::compile(
        r#"component App:
  resource notes = listNotes() as shape number else empty()
  resource discard = discardDraft() as shape bool else empty()
  resource count = writingStats(1) as shape number else empty()
  view:
    text "Hi"
"#,
    )
    .unwrap();
    let mut config = MacosAppConfig::parse_json(
        r#"{"host":{"macos":{"store":true,"storeSources":["listNotes"]}}}"#,
        "notes",
    )
    .unwrap();
    for release in [false, true] {
        let selected = select_for_plan(&plan, &config, release);
        let (header, swift) = emit_links(&selected);
        assert!(selected.archive_plan.ibex_carrier && selected.archive_plan.mac_store.is_some());
        assert!(swift.contains("applicationSupportDirectory") && swift.contains("macDeliveryIbc"));
        assert!(!header.contains("exact_mac_calls_discard"));
    }
    let mut store_only = config.clone();
    store_only.store_sources.clear();
    let native = select_for_plan(&plan, &store_only, true);
    assert!(!native.archive_plan.ibex_carrier);
    assert!(emit_links(&native).0.contains("exact_mac_calls_discard"));
    config.store_sources.push("discardDraft".into());
    let (header, _) = emit_links(&select_for_plan(&plan, &config, true));
    assert!(header.contains("exact_mac_calls_discard"));
}

#[test]
fn seeded_static_release_test_ids_select_the_session_abi_swift_calls() {
    let config = MacosAppConfig::defaults_for("label");
    for (label, container) in [
        (" testId=\"caption\"", ""),
        ("", " testId=\"panel\""),
        ("", ""),
    ] {
        let source = format!(
            "component Label:\n  view:\n    box{container}:\n      text \"Hello\"{label}\n"
        );
        let plan = contract::compile(&source).unwrap();
        let (selected, args) =
            exact_macos::build::preview_recipe_args(&plan, &config, true).unwrap();
        let expected = !label.is_empty() || !container.is_empty();
        let (_, swift) = emit_links(&selected);
        assert_eq!(selected.archive_plan.piece, "session");
        assert_eq!(selected.archive_plan.catalogue, "rust");
        for symbol in [
            "exact_session_identifiers(",
            "exact_identifier_cursor_free(",
            "exact_session_create_styled(",
        ] {
            assert_eq!(swift.contains(symbol), expected, "{symbol}: {source}");
        }
        let no_std = args.iter().any(|a| a.contains("exact_core_no_std"));
        assert_eq!(no_std, !expected, "{source}: {args:?}");
        assert_eq!(selected.no_std, no_std);
    }
}
