use super::*;

const PICKUP: &str = include_str!("../../../macos/tests/select/app.contract");

#[test]
fn seeded_select_requires_a_current_desktop_presenter() {
    let root = tempfile::tempdir().unwrap();
    let plan = contract::compile(PICKUP).unwrap();
    for dev in [false, true] {
        let app = describe(root.path(), &plan, dev).unwrap();
        assert_eq!(app.provider(&plan), Provider::Commands);
        let (app, copy) =
            exact_linux_api::decode_desktop::<false, false>(&encode(&app, &plan).unwrap()).unwrap();
        assert_eq!(app.provider(&copy), Provider::Commands);
        let mut incompatible = app;
        incompatible.payload = Some(exact_linux_api::Payload::Device(Vec::new()));
        assert!(decode(&encode(&incompatible, &plan).unwrap()).is_err());
    }
    let plain = contract::compile("component App:\n  view:\n    button \"Hello\"\n").unwrap();
    assert_eq!(
        describe(root.path(), &plain, false)
            .unwrap()
            .provider(&plain),
        Provider::Plain
    );
}

const WINDOWS: &str = include_str!("windows.contract");

#[test]
fn seeded_guarded_windows_require_a_host_that_fences_siblings() {
    let root = tempfile::tempdir().unwrap();
    let source = include_str!("guarded.contract");
    let plan = contract::compile(source).unwrap();
    assert!(!plan.route_guards.is_empty());
    let app = describe(root.path(), &plan, false).unwrap();
    assert_eq!(app.provider(&plan), Provider::Commands);
    let bytes = encode(&app, &plan).unwrap();
    let (_, loaded) = exact_linux_api::decode_desktop::<false, false>(&bytes).unwrap();
    assert!(!loaded.route_guards.is_empty());
    let mut obsolete = bytes;
    use sha2::{Digest, Sha256};
    let current = b"commands-v8";
    let at = obsolete
        .windows(current.len())
        .position(|w| w == current)
        .unwrap();
    obsolete[at + current.len() - 1] = b'7';
    let digest = Sha256::digest(&obsolete[32..]);
    obsolete[..32].copy_from_slice(&digest);
    assert!(exact_linux_api::decode_desktop::<false, false>(&obsolete).is_err());
}

#[test]
fn seeded_window_requests_select_a_host_that_can_deliver_them() {
    let root = tempfile::tempdir().unwrap();
    let plan = contract::compile(WINDOWS).unwrap();
    let app = describe(root.path(), &plan, false).unwrap();
    assert_eq!(app.provider(&plan), Provider::Commands);
    let bytes = encode(&app, &plan).unwrap();
    assert!(exact_linux_api::decode_desktop::<false, false>(&bytes).is_ok());
    let simple = contract::compile(
        r#"routes nav:
  home "/"
component App:
  action fresh:
    openWindow(path("home"))
  view:
    button press=fresh:
      text "Another"
"#,
    )
    .unwrap();
    let bare = describe(root.path(), &simple, false).unwrap();
    assert_eq!(bare.provider(&simple), Provider::Commands);
    let (_, hello) = super::app("hello");
    assert_eq!(
        describe(root.path(), &hello, false)
            .unwrap()
            .provider(&hello),
        Provider::Plain
    );
}

#[test]
fn seeded_workspace_needs_real_panes_and_matching_range_inputs() {
    let root = tempfile::tempdir().unwrap();
    let plan = contract::compile(include_str!("workspace.contract")).unwrap();
    let app = |changes: serde_json::Value| {
        let mut spec = serde_json::json!({
            "panes": ["folders", "list", "editor"],
            "dividers": ["first", "second"],
            "rows": "notes",
            "documentTitle": "title",
            "documentField": "body"
        });
        for (key, value) in changes.as_object().unwrap() {
            spec[key] = value.clone();
        }
        let manifest = serde_json::json!({
            "app": {"id":"org.exact.workspace", "name":"Workspace"},
            "host": {"linux": {
                "workspace": spec,
                "window": {"width":1160, "height":760, "minWidth":820, "minHeight":540}
            }}
        });
        std::fs::write(root.path().join("app.json"), manifest.to_string()).unwrap();
        describe(root.path(), &plan, false)
    };
    let ok = app(serde_json::json!({})).unwrap();
    let bytes = encode(&ok, &plan).unwrap();
    assert_eq!(encode(&decode(&bytes).unwrap().0, &plan).unwrap(), bytes);
    let data = include_str!("workspace.contract")
        .replace("component App:", "source load() -> number:\n  url \"https://example.org/count\"\ncomponent App:\n  resource count = load() as shape number")
        .replace("    openWindow(path(\"home\"), reuse=false)", "    refresh count")
        .replace(" aria-keyshortcuts=\"Meta+N\" -exact-menu=\"file\"", "");
    let data = contract::compile(&data).unwrap();
    let (workspace, _) = decode(&encode(&ok, &data).unwrap()).unwrap();
    assert_eq!(workspace.provider(&data), Provider::ReadsCommands);
    let mut swapped = ok.clone();
    swapped
        .workspace
        .as_mut()
        .unwrap()
        .layout
        .dividers
        .swap(0, 1);
    assert!(decode(&encode(&swapped, &plan).unwrap()).is_err());
    let (notes, local) = super::app("notes");
    let mut data = describe(&notes, &local, false).unwrap();
    data.workspace = ok.workspace.clone();
    assert!(decode(&encode(&data, &local).unwrap()).is_err());
    let workspace = ok.workspace.as_ref().unwrap();
    let mut changed = contract::compile(include_str!("workspace.contract")).unwrap();
    let inputs: Vec<_> = changed
        .handlers
        .iter()
        .enumerate()
        .filter(|(_, h)| h.event == exact_plan::EventKind::Input)
        .map(|(i, _)| i)
        .collect();
    changed.handlers.swap(inputs[0], inputs[1]);
    assert!(
        workspace.validate(&changed).is_err(),
        "accepted swapped input handlers"
    );
    for (from, to) in [("width=left,", "width=216,"), ("bind=middle", "bind=left")] {
        let changed =
            contract::compile(&include_str!("workspace.contract").replace(from, to)).unwrap();
        assert!(workspace.validate(&changed).is_err(), "accepted {to}");
    }
    for change in [
        serde_json::json!({"dividers":["second","first"]}),
        serde_json::json!({"dividers":["first"]}),
        serde_json::json!({"dividers":["first","missing"]}),
        serde_json::json!({"panes":["list","list","editor"]}),
        serde_json::json!({"rows":"first"}),
        serde_json::json!({"documentTitle":" "}),
        serde_json::json!({"documentField":"notes","rows":"body"}),
        serde_json::json!({"unknown":true}),
    ] {
        assert!(app(change.clone()).is_err(), "accepted {change}");
    }
}

#[test]
fn seeded_fieldbook_workspace_resolves_both_bound_widths() {
    use exact_linux_api::workspace::Workspace;
    let (root, plan) = super::app("fieldbook");
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("app.json")).unwrap()).unwrap();
    let reference = &manifest["host"]["linux"];
    let mut workspace: Workspace = serde_json::from_value(serde_json::json!({
        "layout": reference["workspace"], "window": reference["window"]
    }))
    .unwrap();
    workspace.validate(&plan).unwrap();
    workspace.layout.panes.swap(0, 1);
    assert!(workspace.validate(&plan).is_err());
    workspace.layout.panes.swap(0, 1);
    workspace.window.min_width = workspace.window.width + 1;
    assert!(workspace.validate(&plan).is_err());
}

#[test]
fn seeded_document_typing_preferences_reach_each_field() {
    let root = tempfile::tempdir().unwrap();
    let plan = contract::compile(include_str!("editor.contract")).unwrap();
    let app = describe(root.path(), &plan, false).unwrap();
    assert_eq!(app.provider(&plan), Provider::Commands);
    let (_, plan) = decode(&encode(&app, &plan).unwrap()).unwrap();
    let mut h: exact_linux::Host = exact_linux::Host::boot(plan, "/", (), (), (780, 520)).unwrap();
    h.frame().unwrap();
    let body = h.find("body").unwrap();
    assert!(h.companion().nodes[&body].markup_markdown);
    let prefs = |id| h.companion().nodes[&id].preferences.clone().unwrap();
    let title = prefs(h.find("title").unwrap());
    assert!(title.autofocus);
    assert_eq!(title.autocorrect.as_deref(), Some("off"));
    assert_eq!(title.spellcheck, Some(false));
    assert!(!prefs(body).autofocus);
    assert_eq!(prefs(body).text_replacement, Some(false));
    assert_eq!(prefs(body).spellcheck, Some(false));
    let button = h.find("toggle").unwrap();
    let glass = &h.companion().nodes[&button];
    assert_eq!(glass.background_material.as_deref(), Some("glass"));
    assert_eq!(glass.glass_tint, Some([0xFCE8E680, 0x5A1F2280]));
    h.press(button).unwrap();
    h.frame().unwrap();
    assert_eq!(
        h.companion().nodes[&button].background_material.as_deref(),
        Some("glass-clear")
    );
    assert_eq!(
        h.companion().nodes[&body]
            .preferences
            .as_ref()
            .unwrap()
            .spellcheck,
        Some(true)
    );
    assert!(!h.companion().nodes[&body].markup_markdown);
    let unsupported = include_str!("editor.contract").replace("glass-clear", "thin");
    let plan = contract::compile(&unsupported).unwrap();
    assert!(describe(root.path(), &plan, false).is_err());
    for attr in ["smart-quotes", "smart-dashes", "text-replacement"] {
        let changed = include_str!("editor.contract").replace(
            &format!("-exact-{attr}=false"),
            &format!("-exact-{attr}=true"),
        );
        let plan = contract::compile(&changed).unwrap();
        assert!(describe(root.path(), &plan, false).is_err(), "{attr}");
    }
}

#[test]
fn seeded_data_commands_preserve_the_transport_and_its_checks() {
    let root = tempfile::tempdir().unwrap();
    let check = |dir: &Path, plan: &exact_plan::Plan, bare: Provider, name: &str| {
        let app = describe(dir, plan, false).unwrap();
        let presenter = app.provider(plan);
        assert_eq!(presenter.runner(), format!("exact-linux-{name}-commands"));
        assert!(presenter
            .protocol()
            .ends_with(&format!("/{name}-commands-v5")));
        assert_ne!(presenter.protocol(), bare.protocol());
        let bytes = encode(&app, plan).unwrap();
        let refused = exact_linux_api::decode_desktop::<false, false>(&bytes);
        assert_eq!(
            refused.err().as_deref(),
            Some("Linux application requires a data provider")
        );
        let (copy, restored) = decode(&bytes).unwrap();
        assert_eq!(copy.provider(&restored), presenter);
        copy
    };

    let source = r#"type Prefs = { enabled: bool }
source load() -> Prefs:
  url "https://prefs.example/settings"
component App:
  resource prefs = load() as shape Prefs
  action reload(checked: bool):
    refresh prefs
  view:
    input type="checkbox" checked=prefs.enabled change=reload aria-label="Alerts"
"#;
    let plan = contract::compile(source).unwrap();
    check(root.path(), &plan, Provider::Reads, "reads");
    let page = source.replace(
        "component App:",
        "type Page = { hasFocus: bool }\ncomponent App:\n  resource page = exactPage() as shape Page",
    );
    let page = page.replace(
        "input type=\"checkbox\" checked=prefs.enabled change=reload aria-label=\"Alerts\"",
        "text (page.hasFocus ? \"Active\" : \"Inactive\")",
    );
    let page = contract::compile(&page).unwrap();
    check(root.path(), &page, Provider::Reads, "reads");
    let invalid = contract::compile(&source.replace("https:", "http:")).unwrap();
    assert!(describe(root.path(), &invalid, false).is_err());

    let (notes, _) = app("notes");
    let original = std::fs::read_to_string(notes.join("app.contract")).unwrap();
    let edited = original.replace("press=save", r#"press=save aria-keyshortcuts="Control+s""#);
    let file = root.path().join("app.contract");
    std::fs::write(&file, &edited).unwrap();
    std::fs::copy(notes.join("app.forma"), root.path().join("app.forma")).unwrap();
    let plan = contract::compile_path(&file).unwrap();
    let mut local = check(&notes, &plan, Provider::Local, "local");
    local.binding.as_mut().unwrap().rows.clear();
    assert!(decode(&encode(&local, &plan).unwrap()).is_err());
    assert!(describe(root.path(), &plan, false)
        .unwrap_err()
        .contains("app.id"));

    std::fs::write(
        root.path().join("app.json"),
        r#"{"app":{"id":"org.exact.remote","name":"Notes"}}"#,
    )
    .unwrap();
    let plan = contract::compile_path(&file).unwrap();
    let mut sends = check(root.path(), &plan, Provider::Sends, "sends");
    sends.id = "org.exact.other".into();
    assert!(decode(&encode(&sends, &plan).unwrap()).is_err());

    let windows = original.replace(
        "component Notes:",
        "type Page = { hasFocus: bool }\ntype Size = { width: number }\ncomponent Notes:\n  resource page = exactPage() as shape Page\n  resource size = exactViewport() as shape Size",
    ).replace(
        "action home:",
        "action home:\n    openWindow(path(\"notes\"))",
    );
    std::fs::write(&file, windows).unwrap();
    let plan = contract::compile_path(&file).unwrap();
    check(&notes, &plan, Provider::Local, "local");
    check(root.path(), &plan, Provider::Sends, "sends");
}

#[test]
fn seeded_data_windows_keep_host_facts_out_of_the_transport() {
    let root = tempfile::tempdir().unwrap();
    let text = WINDOWS
        .replace("component App:", "source load() -> number:\n  url \"https://example.org/count\"\ntype Size = { width: number }\ncomponent App:\n  resource count = load() as shape number\n  resource size = exactViewport() as shape Size");
    let mut plan = contract::compile(&text).unwrap();
    let app = describe(root.path(), &plan, false).unwrap();
    assert_eq!(app.provider(&plan), Provider::ReadsCommands);
    let mut bytes = encode(&app, &plan).unwrap();
    decode(&bytes).unwrap();
    use sha2::{Digest, Sha256};
    let version = b"reads-commands-v5";
    let at = bytes
        .windows(version.len())
        .position(|w| w == version)
        .unwrap();
    bytes[at + version.len() - 1] = b'4';
    let digest = Sha256::digest(&bytes[32..]);
    bytes[..32].copy_from_slice(&digest);
    assert_eq!(
        decode(&bytes).err().unwrap(),
        "incompatible Linux application"
    );
    let page = plan
        .sources
        .iter()
        .find(|s| plan.str(s.name) == "exactPage")
        .unwrap()
        .name;
    let slot = plan.fetches[0].source.0 as usize;
    plan.sources[slot].name = page;
    assert!(describe(root.path(), &plan, false).is_err());
    assert!(decode(&encode(&app, &plan).unwrap()).is_err());
}

#[test]
fn seeded_picker_selects_a_command_presenter_and_keeps_other_types_out() {
    let root = tempfile::tempdir().unwrap();
    for kind in ["date", "time", "datetime-local"] {
        let source = format!(
            "component Trip:\n  view:\n    input type=\"{kind}\" aria-label=\"Departure\"\n"
        );
        let plan = contract::compile(&source).unwrap();
        for dev in [false, true] {
            let app = describe(root.path(), &plan, dev);
            if kind == "datetime-local" {
                assert!(app.is_err());
                continue;
            }
            let app = app.unwrap();
            assert_eq!(app.provider(&plan), Provider::Commands);
            let bytes = encode(&app, &plan).unwrap();
            let (_, copy) = exact_linux_api::decode_desktop::<false, false>(&bytes).unwrap();
            assert_eq!(app.provider(&copy), Provider::Commands);
        }
    }
}

#[test]
fn seeded_file_input_uses_commands_without_granting_a_network_origin() {
    let source = r#"component Attach:
  state files: Picked[] = []
  action selected(items: Picked[]):
    files = items
  view:
    column:
      input type="file" accept="image/*" multiple change=selected aria-label="Attachments"
      for item in files key=item.path:
        image item.path width=40 height=40
"#;
    let root = tempfile::tempdir().unwrap();
    for dev in [false, true] {
        let plan = contract::compile(source).unwrap();
        let app = describe(root.path(), &plan, dev).unwrap();
        assert_eq!(app.provider(&plan), Provider::Commands);
        assert!(!app.images.remote());
        let (loaded, p) =
            exact_linux_api::decode_desktop::<false, false>(&encode(&app, &plan).unwrap()).unwrap();
        assert_eq!(loaded.provider(&p), Provider::Commands);
        assert!(!loaded.images.remote());
        for forged in [
            source.replace("image item.path", "image item.name"),
            source.replace("image item.path", r#"image "app:/tmp/picked/key/0""#),
            source.replace(
                "image item.path",
                r#"image ("https://example.org/" + item.path)"#,
            ),
        ] {
            let plan = contract::compile(&forged).unwrap();
            assert!(describe(root.path(), &plan, dev).is_err());
        }
    }
}
