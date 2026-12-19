use super::{exercise_window, workspace_root};

#[test]
#[ignore = "builds a macOS app and checks the live AppKit menu bar offscreen"]
fn menu_commands_follow_the_key_window() {
    let ws = workspace_root();
    let _home = exercise_window(
        &ws.join("host/macos/tests/menus"),
        &ws.join("target/macos-menu-window"),
        "Commands",
        include_str!("MenuWindow.swift"),
        false,
    );
}

#[test]
#[ignore = "exercises native menu bar extras and the primary window while it is hidden"]
fn status_items_follow_the_primary_window() {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.contract"),
        include_str!("status.contract"),
    )
    .unwrap();
    std::fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Extras","id":"org.example.extras"}}"#,
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join("target/macos-extras-window"),
        "Extras",
        include_str!("StatusWindow.swift"),
        false,
    );
}

#[test]
#[ignore = "launches an accessory with its first window kept by an off-main status menu"]
fn accessory_status_window_on_worker() {
    accessory_window(true);
}

#[test]
#[ignore = "launches an accessory with no item and later removes the last way back"]
fn accessory_status_window_on_main() {
    accessory_window(false);
}

fn accessory_window(worker: bool) {
    let app = tempfile::tempdir().unwrap();
    let name = if worker { "Agenda" } else { "Notes" };
    let mut source = include_str!("accessory.contract").to_owned();
    if !worker {
        source = source
            .replace("state show = true", "state show = false")
            .replace(
                "column width=",
                "column -exact-menu-remove=\"minimize status-quit\" width=",
            );
    }
    std::fs::write(app.path().join("app.contract"), source).unwrap();
    std::fs::write(
        app.path().join("app.json"),
        serde_json::json!({
            "app":{"name":name,"id":"org.example.accessory"},
            "host":{"macos":{"activationPolicy":"accessory", "workerEngine":worker,
                "window":{"keepRunning":true}}}
        })
        .to_string(),
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join(format!("target/macos-accessory-{worker}")),
        name,
        &include_str!("AccessoryWindow.swift").replace("expectsWorker", &worker.to_string()),
        false,
    );
}

#[test]
#[ignore = "loads a bundled image and a vector into native status items without a dialog"]
fn status_icons_follow_the_source_image() {
    let app = tempfile::tempdir().unwrap();
    std::fs::create_dir(app.path().join("assets")).unwrap();
    std::fs::copy(
        workspace_root().join("apps/apple-images/assets/sample.png"),
        app.path().join("assets/sample.png"),
    )
    .unwrap();
    std::fs::write(app.path().join("app.contract"), r#"component App:
  state visible = true
  action toggle:
    visible = !visible
  view:
    column width="100%" height="100%":
      button -exact-menu="status" press=toggle aria-label="Shape" testId="shape":
        svg width=16 height=16 viewBox="0 0 16 16":
          path d="M2 2H14V14H2Z"
      button -exact-menu="status" press=toggle aria-label="Photo" testId="photo" display=(visible ? "flex" : "none"):
        image "assets/sample.png" width=16 height=16
"#).unwrap();
    std::fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Icons","id":"org.example.icons"}}"#,
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join("target/macos-icons-window"),
        "Icons",
        include_str!("IconWindow.swift"),
        false,
    );
}

#[test]
fn menu_names_and_sections_keep_the_existing_placement_rules() {
    let source = include_str!("app.contract");
    contract::compile(source).expect("named menu with sections and a Dock command");
    for invalid in [
        "message",
        "menu()",
        "menu(  )",
        "menu(File)",
        "menu(Broken",
        "menu(Foo)edit",
        "menu(A) menu(B)",
        "file menu(Message)",
        "status menu(Message)",
        "separator",
        "separator none",
        "separator dock",
        "file separator separator",
        "dock dock menu(Message)",
    ] {
        let bad = source.replace("separator menu(Message)", invalid);
        assert!(contract::compile(&bad).is_err(), "admitted {invalid}");
    }
}

#[test]
fn dock_callback_follows_the_placement_token() {
    use exact_macos::{
        build::{emit_links, select_for_plan},
        MacosAppConfig,
    };
    for (placement, dock) in [
        ("dock", true),
        ("file dock", true),
        ("dock menu(Move To…)", true),
        ("menu(Move To…) dock", true),
        ("menu(Move dock here)", false),
        ("menu(dock)", false),
        ("status", false),
        ("menu(status)", false),
        ("menu(Show status)", false),
        ("file", false),
        ("none", false),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state marked = false
  action mark:
    marked = !marked
  view:
    button -exact-menu="{placement}" aria-keyshortcuts="Meta+K" press=mark:
      text "Mark"
"#
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("Menu"), true);
        let (_, links) = emit_links(&selected);
        assert_eq!(links.contains("applicationDockMenu"), dock, "{placement}");
        assert_eq!(
            links.contains("NSStatusBar.system"),
            placement == "status",
            "{placement}"
        );
    }
}

#[test]
fn standard_menu_settings_work_without_an_authored_command() {
    use exact_macos::{build::select_for_plan, MacosAppConfig};
    for attr in [
        r#"-exact-menu-remove="minimize""#,
        r#"-exact-menu-keys="close-window=none""#,
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    column {attr}:\n      text \"Panel\"\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("Panel"), true);
        assert!(selected.native_hints && selected.menus, "{attr}");
        assert!(!selected.shortcuts);
    }
}

#[test]
#[ignore = "stamps three menu configurations into the same cached macOS development host"]
fn cached_window_menus_follow_the_current_plan() {
    let ws = workspace_root();
    let cache = ws.join("target/macos-menu-dev");
    let app = tempfile::tempdir().unwrap();
    for (attr, keys, removed) in [
        (
            r#"-exact-menu-keys="close-window=Control+Meta+&""#,
            true,
            false,
        ),
        (r#"-exact-menu-remove="minimize""#, false, true),
        ("", false, false),
    ] {
        std::fs::write(
            app.path().join("app.contract"),
            format!("component App:\n  view:\n    column {attr}:\n      text \"Window\"\n"),
        )
        .unwrap();
        let window = if keys {
            serde_json::json!({"keepRunning": true})
        } else if removed {
            serde_json::json!({"keepRunning": false})
        } else {
            serde_json::json!({})
        };
        std::fs::write(
            app.path().join("app.json"),
            serde_json::json!({
                "app":{"name":"Window","id":"org.example.window"},
                "host":{"macos":{"window":window,
                    "activationPolicy": if removed { "accessory" } else { "regular" }}}
            })
            .to_string(),
        )
        .unwrap();
        let host = exact_macos::build::build_or_stamp_dev_host(app.path(), &cache).unwrap();
        let plist = std::fs::read_to_string(host.bundle.join("Contents/Info.plist")).unwrap();
        assert_eq!(plist.contains("<key>LSUIElement</key>"), removed);
        assert_eq!(plist.contains("<key>keepRunning</key>"), keys);
        assert_eq!(plist.contains("<key>ExactMenuKeys</key>"), keys);
        assert_eq!(plist.contains("close-window=Control+Meta+&amp;"), keys);
        assert_eq!(plist.contains("<key>ExactMenuRemove</key>"), removed);
        assert_eq!(plist.contains("<string>minimize</string>"), removed);
        let probe = super::run_with_probe(&host.executable, &cache.join("menu.json"));
        assert!(super::probe_texts(&probe).contains(&"Window"));
        assert_eq!(probe["window_count"], 1);
        assert_eq!(probe["window_width"], 900);
        assert_eq!(probe["window_height"], 640);
    }
}

#[test]
fn a_title_selects_tooltips_independently_of_menus() {
    use exact_macos::{
        build::{emit_links, select_for_plan},
        MacosAppConfig,
    };

    for (attr, help) in [(r#" title="Save this note""#, true), ("", false)] {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    text \"Save\"{attr}\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("title"), true);
        assert!(!selected.menus);
        let (_, links) = emit_links(&selected);
        assert_eq!(links.contains("SceneTable.advisorytitle"), help);
        assert!(!links.contains("ExactSceneMenuCommand"));
        assert!(!links.contains("applicationDockMenu"));
    }
}

#[test]
fn links_select_window_support_only_when_the_target_can_open_a_window() {
    use exact_macos::{build::select_for_plan, MacosAppConfig};
    let app = include_str!("links/app.contract");
    let config = MacosAppConfig::defaults_for("Links");
    let plain = app
        .replace(r#" target="_blank""#, "")
        .replace(r#" target="compose""#, "")
        .replace(r#" target="settings""#, "");
    let local = "/preferences";
    for (href, target, windows) in [
        (local, "", true),
        (local, r#" target="settings""#, true),
        (local, r#" target="compose""#, true),
        (local, r#" target="_top""#, false),
        ("https://example.org/", "", false),
        (local, r#" target="_self""#, false),
        (local, r#" target="_blank""#, true),
        (
            local,
            r#" target=(top(nav).name == "home" ? "_blank" : "_self")"#,
            true,
        ),
        (local, r#" window="new""#, true),
        (local, r#" window="reuse""#, true),
        (local, r#" window="auto""#, true),
        ("https://example.org/", r#" target="_blank""#, false),
    ] {
        let source = plain
            .replacen(r#"href="/preferences""#, &format!(r#"href="{href}""#), 1)
            .replacen(
                " aria-keyshortcuts",
                &format!("{target} aria-keyshortcuts"),
                1,
            );
        let plan = contract::compile(&source).unwrap();
        assert!(plan.route_windows.is_empty());
        let selected = select_for_plan(&plan, &config, true);
        assert_eq!(selected.multi_window, windows, "{href} {target:?}");
        let (header, _) = exact_macos::links::emit_links(&selected);
        assert_eq!(header.contains("exact_app_for_window("), windows);
    }
    let no_names = app
        .replace("name: string", "platform: string")
        .replace("page.name", "page.platform");
    let plan = contract::compile(&no_names).unwrap();
    let selected = select_for_plan(&plan, &config, true);
    assert!(selected.multi_window);
    let (header, _) = exact_macos::links::emit_links(&selected);
    assert!(!header.contains("exact_app_for_window("));
    for (shortcut, windows) in [
        ("Meta+P", false),
        ("Meta+Shift+,", false),
        ("Meta+P Command+Comma", true),
    ] {
        let plan = contract::compile(&plain.replace("Meta+,", shortcut)).unwrap();
        assert_eq!(
            select_for_plan(&plan, &config, true).multi_window,
            windows,
            "{shortcut}"
        );
    }
}

#[test]
#[ignore = "exercises link activation and target reuse in offscreen AppKit windows"]
fn settings_link_opens_and_reuses_its_own_window() {
    let ws = workspace_root();
    let _home = exercise_window(
        &ws.join("host/macos/tests/menus/links"),
        &ws.join("target/macos-link-window"),
        "Links",
        include_str!("links/LinkWindow.swift"),
        false,
    );
}

#[test]
#[ignore = "presents an AppKit status popover on a logged-in Mac"]
fn status_popover_follows_its_button() {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.contract"),
        include_str!("popover.contract"),
    )
    .unwrap();
    std::fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Panel","id":"org.example.panel"},"host":{"macos":{"activationPolicy":"accessory"}}}"#,
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join("target/macos-status-popover"),
        "Panel",
        include_str!("PopoverWindow.swift"),
        true,
    );
}

#[test]
#[ignore = "runs a release AppKit window with a direct session"]
fn popover_commands_on_main() {
    popover_window(false);
}

#[test]
#[ignore = "runs a release AppKit window with a worker session"]
fn popover_commands_on_worker() {
    popover_window(true);
}

fn popover_window(worker: bool) {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.contract"),
        include_str!("popover_commands.contract"),
    )
    .unwrap();
    std::fs::write(
        app.path().join("app.json"),
        serde_json::json!({
            "app":{"name":"Popover","id":"org.example.popover"},
            "host":{"macos":{"workerEngine":worker}}
        })
        .to_string(),
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join(format!("target/macos-popover-{worker}")),
        "Popover",
        &include_str!("PopoverCommandsWindow.swift").replace("expectsWorker", &worker.to_string()),
        false,
    );
}
