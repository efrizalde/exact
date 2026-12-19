use exact_macos::{
    build::{compile_app_plan, emit_links, select_for_plan},
    MacosAppConfig,
};
use std::path::Path;

#[test]
fn only_a_callable_copy_action_links_the_clipboard_writer() {
    let config = MacosAppConfig::defaults_for("Copy");
    for (button, reachable) in [("text \"Hi\"", false), ("button \"Copy\" press=copy", true)] {
        let plan = contract::compile(&format!(
            "component App:\n  action copy:\n    copyText(\"Hi\")\n  view:\n    {button}\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert_eq!(selected.archive_plan.clipboard_writer, reachable);
        let (_, swift) = emit_links(&selected);
        assert_eq!(swift.contains("let takeClipboardWrites = "), reachable);
    }
}

#[test]
fn pointer_drag_input_is_selected_for_appkit_only() {
    let config = MacosAppConfig::defaults_for("Divider");
    for (binding, expected) in [
        ("", false),
        (r#"cursor="col-resize""#, true),
        ("pointerdown=track", true),
        ("pointermove=track", true),
        ("pointerup=track", true),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state x = 0\n  action track(e: PointerEvent):\n    x = e.clientX\n  view:\n    column width=7 height=100 {binding}\n"
        )).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert_eq!(selected.pointer, expected, "{binding}");
        let (_, swift) = emit_links(&selected);
        assert_eq!(swift.contains("SceneTable.pointertarget"), expected);
        if binding.starts_with("pointer") {
            assert!(selected.native_hints && selected.captured.is_some_and(|c| c.shown));
            exact_core_link::emit_appkit(&plan, false, false, true, selected.scene_admission)
                .unwrap_or_else(|error| panic!("{binding}: {error}"));
            assert!(exact_core_link::admit_ios(&plan, false).is_err());
        }
    }
}

#[test]
fn layout_pan_selects_captured_input_without_pointer_handlers() {
    let config = MacosAppConfig::defaults_for("Pan");
    for release in ["", "panrelease=move"] {
        let plan = contract::compile(&format!(
            "component App:\n  state x = 0\n  action move(dx: number, dy: number):\n    x = dx + dy\n  view:\n    column width=70 height=100 pan=move {release}\n"
        )).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.pointer && selected.native_hints);
        assert!(selected.captured.is_some_and(|inputs| inputs.shown));
        exact_core_link::emit_appkit(&plan, false, false, true, selected.scene_admission).unwrap();
    }
}

#[test]
fn stopping_a_key_is_local_to_apple_keyboard_dispatch() {
    let config = MacosAppConfig::defaults_for("Keys");
    for (event, allowed) in [("keydown", true), ("keycapture", true), ("press", false)] {
        let arg = if allowed { "(k: string)" } else { "" };
        let plan = contract::compile(&format!(
            "component App:\n  action stop{arg}:\n    stopPropagation()\n  view:\n    button \"Run\" {event}=stop\n"
        )).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        let result =
            exact_core_link::emit_appkit(&plan, false, false, true, selected.scene_admission);
        assert_eq!(result.is_ok(), allowed, "{event}: {:?}", result.err());
        assert_eq!(
            exact_core_link::admit_ios(&plan, false).is_ok(),
            allowed,
            "{event}"
        );
        assert!(!selected.host_commands);
    }
}

#[test]
fn mac_capture_links_for_a_panel_without_field_keydown() {
    let config = MacosAppConfig::defaults_for("Palette");
    for (tag, editor) in [
        (r#"input aria-label="Search""#, true),
        (r#"textarea aria-label="Notes""#, true),
        (r#"text "Palette""#, false),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state log = \"\"\n  action capture(k: string):\n    log = k\n  view:\n    column keycapture=capture:\n      {tag}\n"
        )).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert!(
            selected.key_capture
                && selected.field_keys
                && selected.captured.is_some_and(|c| c.shown)
        );
        assert_eq!(selected.editor_keys, editor, "{tag}");
        let (_, swift) = emit_links(&selected);
        assert_eq!(swift.contains("SceneFlag.keyCapture"), editor);
    }
}

#[test]
fn focus_observers_receive_captured_input_without_keyboard_handlers() {
    let config = MacosAppConfig::defaults_for("Form");
    for listener in ["focusin", "focusout"] {
        let plan = contract::compile(&format!(
            r#"component App
  state log = ""
  action visit(e: FocusEvent)
    log = e.target
  view
    column {listener}=visit
      input id="recipient" aria-label="Recipient"
"#
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.field_keys && selected.captured.is_some_and(|c| c.shown));
        assert!(!selected.editor_keys && !selected.key_capture);
        exact_core_link::emit_appkit(&plan, false, false, true, selected.scene_admission).unwrap();
    }
}

#[test]
fn editor_keys_link_only_for_fields_with_key_handlers() {
    let config = MacosAppConfig::defaults_for("Keys");
    for tag in ["input", "textarea"] {
        for (handler, expected) in [("", false), ("keydown=onKey", true)] {
            let plan = contract::compile(&format!(
                "component App:\n  state log = \"\"\n  action onKey(k: string):\n    log = k\n  view:\n    column keydown=onKey:\n      {tag} aria-label=\"Title\" {handler}\n"
            )).unwrap();
            let selected = select_for_plan(&plan, &config, true);
            let (_, swift) = emit_links(&selected);
            assert!(selected.field_keys);
            assert!(!selected.key_capture && !swift.contains("SceneFlag.keyCapture"));
            assert_eq!(selected.editor_keys, expected, "{tag} {handler}");
            assert_eq!(
                swift.contains("host.editorKeys.delivered = event"),
                expected
            );
        }
    }
}

#[test]
fn caret_paint_links_only_for_mac_fields_with_a_scope() {
    let config = MacosAppConfig::defaults_for("Caret");
    for (node, expected) in [
        (r#"input aria-label="Query""#, false),
        (r#"input aria-label="Query" color-scheme="dark""#, false),
        (
            r#"input aria-label="Query" caret-color="AccentColor""#,
            true,
        ),
        (
            r#"input type="password" aria-label="PIN" caret-color="transparent""#,
            true,
        ),
        (
            r##"column caret-color="#187c35":
      textarea aria-label="Draft""##,
            true,
        ),
    ] {
        let plan = contract::compile(&format!("component App:\n  view:\n    {node}\n")).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        let (_, swift) = emit_links(&selected);
        assert_eq!(
            swift.contains("editor.insertionPointColor"),
            expected,
            "{node}"
        );
        let emitted = exact_core_link::emit_appkit(
            &plan,
            false,
            false,
            selected.native_hints,
            selected.scene_admission,
        )
        .unwrap_or_else(|error| panic!("{node}: {error}"));
        assert_eq!(
            emitted.contains("PaintOp::caret_color("),
            expected,
            "{node}"
        );
        if expected {
            assert!(selected.scene_admission);
            assert!(exact_core_link::admit_ios(&plan, false).is_err());
        }
    }
}

#[test]
fn idle_editor_preparation_requires_keyboard_focus_and_a_shared_editor() {
    let config = MacosAppConfig::defaults_for("Keys");
    let focus = r#"focus("query")"#;
    let select = r#"selectText("query")"#;
    let range = r#"setSelectionRange("query", 0, 1)"#;
    let replace = r#"setRangeText("query", "lake")"#;
    for (tag, extra, command, shortcut, expect) in [
        ("input", "", focus, true, true),
        ("textarea", "", range, false, false),
        ("input", "", select, true, true),
        ("textarea", "", select, false, false),
        ("input", "", focus, false, false),
        ("textarea", "", focus, true, false),
        ("input", r#"type="password""#, focus, true, false),
        ("input", "", "blur()", true, false),
        ("textarea", "", replace, true, false),
    ] {
        let attr = if shortcut {
            r#"aria-keyshortcuts="Meta+K""#
        } else {
            ""
        };
        let source = format!(
            r#"component App:
  state query = ""
  action show:
    {command}
  view:
    column:
      button press=show {attr}:
        text "Find"
      {tag} id="query" bind=query aria-label="Find" {extra}
"#
        );
        let plan = contract::compile(&source).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        let (_, swift) = emit_links(&selected);
        assert!(selected.host_commands && !selected.window_commands);
        for (symbol, linked) in [
            ("class MacEditorWait", expect),
            ("fieldEditor(true, for: nil)", expect),
            ("editor.selectAll(nil)", command == select),
            ("func applyEditorRange", command == range),
            ("struct TextReplacement {", command == replace),
        ] {
            assert_eq!(swift.contains(symbol), linked, "{symbol} in {source}");
        }
    }
}

#[test]
fn worker_windows_only_buffer_opening_keys_when_the_plan_can_use_them() {
    for (binding, child, needed, ordered) in [
        ("", "text \"No keys\"", false, false),
        ("keydown=record", "text \"List\"", true, false),
        ("keydown=record", r#"input bind=query aria-label="Find""#, true, false),
        (
            "",
            "button press=clear aria-keyshortcuts=\"Meta+K\":\n        text \"Clear\"\n      input bind=query aria-label=\"Find\"",
            true,
            true,
        ),
        ("", "row keydown=record:\n        text \"List\"", true, false),
        (
            "",
            "for n in rows key=n:\n        column:\n          row keydown=record:\n            text \"Row\"",
            true,
            true,
        ),
        (
            "",
            r#"input autofocus=true bind=query aria-label="Find""#,
            true,
            false,
        ),
        (
            "",
            r#"input bind=query keydown=record aria-label="Find""#,
            true,
            true,
        ),
        (
            "keycapture=record",
            r#"input bind=query aria-label="Find""#,
            true,
            true,
        ),
        (
            "keydown=record",
            "row keydown=record:\n        text \"Second\"",
            true,
            true,
        ),
        (
            "keydown=record",
            "button press=clear aria-keyshortcuts=\"Meta+K\":\n        text \"Choose\"",
            true,
            true,
        ),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state rows = range(80)
  state query = ""
  action record(key: string):
    query = key
  action clear:
    query = ""
  view:
    column {binding}:
      {child}
      list virtualized=true width=320 height=180:
        for i in rows key=`r${{i}}`:
          row height=40:
            text `Row ${{i}}`
"#
        ))
        .unwrap();
        for worker in [true, false] {
            let mut config = MacosAppConfig::defaults_for("Keys");
            config.worker_engine = worker;
            let selected = select_for_plan(&plan, &config, true);
            let (_, swift) = emit_links(&selected);
            assert_eq!(selected.worker_engine, worker);
            assert_eq!(swift.contains("openingKeys.hold("), worker && needed);
            assert_eq!(
                swift.contains("override func performKeyEquivalent("),
                worker && needed && selected.field
            );
            assert_eq!(
                swift.contains("exact_worker_key_needs_wake"),
                worker && ordered,
                "{binding} {child}"
            );
            assert!(!selected.prepare_editor);
        }
    }
}

#[test]
fn tab_ranks_link_only_for_plans_with_a_tab_index() {
    let config = MacosAppConfig::defaults_for("Order");
    for (attr, ranked) in [
        ("", false),
        (r#"outline="none""#, false),
        ("tabindex=0", true),
        ("tabindex=-1", true),
        ("tabindex=3", true),
        ("tabindex=(first ? 1 : 0)", true),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state first = true\n  view:\n    button {attr}:\n      text \"Go\"\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &config, true);
        let (_, swift) = emit_links(&selected);
        assert_eq!(swift.contains("ExactSceneKeyboardHints"), ranked, "{attr}");
        assert!(!ranked || selected.native_hints);
        exact_core_link::emit_appkit(&plan, false, false, selected.native_hints, false)
            .unwrap_or_else(|error| panic!("{attr}: {error}"));
    }
}

#[test]
fn return_presses_links_only_for_plans_with_a_policy() {
    let config = MacosAppConfig::defaults_for("Keys");
    for (attr, policy) in [
        ("", false),
        ("tabindex=1", false),
        (r#"-exact-return-presses="none""#, true),
        (r#"-exact-return-presses="descendants""#, true),
        (
            r#"-exact-return-presses=(first ? "none" : "descendants")"#,
            true,
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state first = true\n  view:\n    column {attr}:\n      button:\n        text \"Go\"\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &config, true);
        let (_, swift) = emit_links(&selected);
        assert_eq!(swift.contains("row.flags >> 2"), policy, "{attr}");
        assert!(!policy || selected.native_hints);
        exact_core_link::emit_appkit(&plan, false, false, selected.native_hints, false)
            .unwrap_or_else(|error| panic!("{attr}: {error}"));
    }
}

#[test]
fn retain_focus_links_only_for_plans_with_a_policy() {
    let config = MacosAppConfig::defaults_for("Keep");
    for (attr, needed) in [
        ("", false),
        ("tabindex=0", false),
        ("retainFocus=true", true),
        ("retainFocus=hold", true),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state hold = true\n  view:\n    column {attr}:\n      button:\n        text \"Go\"\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &config, true);
        let (_, swift) = emit_links(&selected);
        assert_eq!(swift.contains("row.flags & 2"), needed, "{attr}");
        assert!(!needed || selected.native_hints);
    }
}

#[test]
fn only_authored_mac_focus_rings_select_the_override() {
    let config = MacosAppConfig::defaults_for("Focus");
    for (node, expected) in [
        (r#"text "Hello""#, false),
        (r#"text "Hello" outline="none""#, false),
        (r#"input aria-label="Query""#, false),
        (r#"input aria-label="Query" outline="none""#, true),
        (
            r#"button outline-style="none":
      text "Search""#,
            true,
        ),
    ] {
        let plan = contract::compile(&format!("component App:\n  view:\n    {node}\n")).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert_eq!(selected.focus_ring_override, expected, "{node}");
        let (_, swift) = emit_links(&selected);
        assert_eq!(
            swift.contains("SceneFlag.suppressFocusRing"),
            expected,
            "{node}"
        );
        exact_core_link::emit_appkit(&plan, false, false, selected.native_hints, false)
            .unwrap_or_else(|error| panic!("{node}: {error}"));
    }
}

#[test]
fn only_marked_grouped_rows_link_appkit_lines() {
    let config = MacosAppConfig::defaults_for("Lines");
    for (src, expected) in [
        (
            "component App:\n  view:\n    column:\n      text \"Body\"\n",
            &[][..],
        ),
        (
            include_str!("mail/headers.contract"),
            &[1, 1, 7, 1, 1, 1, 1, 1][..],
        ),
    ] {
        let plan = contract::compile(src).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        let (_, swift) = emit_links(&selected);
        assert_eq!(swift.contains("site.grouped_edges"), !expected.is_empty());
        let policies = exact_core_plan::presentation::resolve(&plan);
        let edges: Vec<_> = policies
            .iter()
            .map(|(_, row)| row.grouped_edges)
            .filter(|bits| *bits != 0)
            .collect();
        assert_eq!(edges, expected);
        exact_core_link::emit_appkit(&plan, false, false, true, selected.scene_admission).unwrap();
    }
}

#[test]
fn only_grouped_header_candidates_link_appkit_pinning() {
    for (position, selected) in [
        ("", false),
        (r#"position="relative""#, false),
        (r#"position="sticky""#, true),
        (r#"position=(pin ? "sticky" : "static")"#, true),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state pin = true
  view:
    list listStyle="inset-grouped":
      section:
        header {position} top=0:
          text "Title"
        row:
          text "Row"
"#
        ))
        .unwrap();
        let app = select_for_plan(&plan, &MacosAppConfig::defaults_for("Sections"), true);
        let (_, swift) = emit_links(&app);
        assert_eq!(
            swift.contains("SceneFlag.stickyTopHeader"),
            selected,
            "{position}"
        );
    }
}

#[test]
fn element_reveal_only_links_with_a_scroll_command() {
    for (action, enabled) in [
        ("n = n + 1", false),
        (r#"scrollIntoView("end")"#, true),
        (r#"scrollBy("port", 0, -20.5)"#, true),
    ] {
        let plan = contract::compile(&format!(
            r#"component App
  state n = 0
  action run
    {action}
  view
    scroll id="port" height=80 scroll-padding-top=12
      column
        button "Run" press=run
        text "End" id="end" scroll-margin-bottom=4
"#
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("Reveal"), true);
        assert!(selected.scroll);
        assert_eq!(selected.host_commands, enabled);
        assert_eq!(selected.reveal, enabled);
        let (_, swift) = emit_links(&selected);
        assert_eq!(swift.contains("macRevealOrigin("), enabled);
        let product =
            exact_core_link::emit_appkit(&plan, false, false, true, selected.scene_admission)
                .unwrap();
        let mask: u32 = product
            .split_once("property_mask: ")
            .unwrap()
            .1
            .split(',')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(mask & exact_core_plan::HOST_COMMANDS != 0, enabled);
        exact_core_link::admit_ios(&plan, false).unwrap();
    }
}

#[test]
fn open_url_links_independently_of_anchors_and_window_controls() {
    let config = MacosAppConfig::defaults_for("Links");
    for (action, enabled) in [
        (r#"openURL("https://example.test/")"#, true),
        ("blur()", false),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  action run:\n    {action}\n  view:\n    button press=run:\n      text \"Run\"\n"
        )).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.host_commands && !selected.no_std);
        assert!(!selected.hrefs && !selected.window_commands);
        let (_, swift) = emit_links(&selected);
        assert_eq!(swift.contains("NSWorkspace.shared.open("), enabled);
        assert_eq!(swift.contains("text.unicodeScalars.append("), enabled);
        assert!(swift.contains("mutating func consume(_ host: SessionView"));
        assert!(!swift.contains("func appHrefValue("));
        exact_core_link::emit_appkit(&plan, false, false, true, false).unwrap();
    }
}

#[test]
fn window_commands_link_without_a_field_or_a_sibling() {
    for (action, window) in [
        ("focus()", true),
        ("hideWindow()", true),
        ("exitFullscreen()", true),
        ("setWindowOpacity(0.25)", true),
        (r#"focus("editor")"#, false),
        ("blur()", false),
        (r#"setScheme("dark")"#, false),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  action run:\n    {action}\n  view:\n    button press=run:\n      text \"Run\"\n"
        )).unwrap();
        let config = MacosAppConfig::defaults_for("Commands");
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.host_commands && !selected.no_std, "{action}");
        assert_eq!(selected.window_commands, window, "{action}");
        let (_, swift) = emit_links(&selected);
        assert_eq!(
            swift.contains("window.toggleFullScreen("),
            window,
            "{action}"
        );
        assert!(!swift.contains("applicationShouldHandleReopen"), "{action}");
        if window && action != "focus()" {
            assert!(
                exact_core_link::admit_ios(&plan, false).is_err(),
                "{action} leaked into UIKit"
            );
        }
        exact_core_link::emit_appkit(&plan, false, false, true, false)
            .unwrap_or_else(|error| panic!("{action}: {error}"));
    }
}

#[test]
fn worker_mail_links_have_one_owner_and_no_direct_session_borrows() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mail");
    let (plan, _) = compile_app_plan(&app).unwrap();
    let opt = MacosAppConfig::load(&app).unwrap();
    let direct = MacosAppConfig::parse_json(
        r#"{"host":{"macos":{"store":true,"workerEngine":false}}}"#,
        "Mail",
    )
    .unwrap();
    let selected = select_for_plan(&plan, &opt, true);
    assert!(selected.hrefs && selected.worker_engine);
    assert!(!selected.router && !selected.multi_window);
    assert!(selected.form_controls);
    assert!(selected.context_menus && selected.dialogs);
    let (_, swift) = emit_links(&selected);
    assert!(swift.contains("let macOpensStore = true"));
    assert!(swift.contains("private var storeDeadline:"));
    let mut with_modules = selected.clone();
    with_modules.archive_plan.app_modules = true;
    let (header, links) = emit_links(&with_modules);
    assert!(links.contains("private var storeDeadline:"));
    assert!(header.contains("exact_worker_settled(void *, bool)"));
    assert!(links.contains("macEditsSettled(host, includingModules: false)"));
    assert!(links.contains("includingModules: Bool = true"));
    assert!(links.contains("exact_worker_settled(session, includingModules)"));
    with_modules.archive_plan.ibex_carrier = true;
    let (_, links) = emit_links(&with_modules);
    assert!(!links.contains("private var storeDeadline:"));
    assert!(!links.contains("includingModules: false"));
    for kind in [
        "SceneSelectView",
        "SceneCheckboxView",
        "SceneSwitchView",
        "SceneRangeView",
    ] {
        assert!(swift.contains(kind));
    }
    for hook in [
        "exact_worker_create_styled_ctx_inputs",
        "exact_worker_mac_calls_pump",
        "exact_worker_identifiers",
        "exact_worker_native",
        "exact_worker_submit",
        "exact_worker_scrolled",
        "exact_worker_acknowledge",
        "exact_worker_image_sizes",
        "exact_worker_take_window_updates",
        "exact_worker_set_presented_dialogs",
        "resolveMenu(update.request)",
        "WorkerSessionHost.attach",
    ] {
        assert!(swift.contains(hook), "missing {hook}");
    }
    assert!(
        !swift.contains("exact_clock_shown_"),
        "mixed worker and direct session pointers"
    );
    assert!(!swift.contains("exact_session_native_decision"));
    assert!(!swift.contains("install_hover_receiver(session)"));
    for other in [
        select_for_plan(&plan, &opt, false),
        select_for_plan(&plan, &direct, true),
    ] {
        let (_, swift) = emit_links(&other);
        assert!(!swift.contains("exact_worker_"));
        assert!(!swift.contains("private var storeDeadline:"));
        assert!(swift.contains("let macOpensStore = true"));
        assert!(swift.contains("image_sizes"));
        assert!(swift.contains("acknowledge_host_commands"));
        assert!(swift.contains("install_hover_receiver(session)"));
    }
    let mut script = opt.clone();
    script.store = false;
    let scripted = select_for_plan(&plan, &script, true);
    assert!(scripted.archive_plan.ibex_carrier && scripted.worker_engine);
    let (header, links) = emit_links(&scripted);
    assert!(links.contains("macDeliveryIbc"));
    assert!(links.contains("let macOpensStore = false"));
    assert!(!links.contains("private var storeDeadline:"));
    assert!(links.contains("exact_worker_image_sizes"));
    assert!(!header.contains("exact_clock_shown_image_sizes"));
    assert!(links.contains("exact_worker_mac_calls_pump"));
    assert!(links.contains("exact_worker_settled(session, includingModules)"));
    assert!(links.contains("exact_mac_calls_idle(worker.raw)"));
    assert!(!header.contains("exact_mac_calls_pump("));
    let (_, args) = exact_macos::build::preview_recipe_args(&plan, &script, true).unwrap();
    assert!(args.iter().any(|arg| arg.contains("ibex-carrier")));
    assert!(args.iter().any(|arg| arg.contains("exact_mac_calls")));
    assert!(!args.iter().any(|arg| arg.contains("exact_mac_reader")));
    script.worker_engine = false;
    let fallback = select_for_plan(&plan, &script, true);
    assert!(fallback.archive_plan.ibex_carrier && !fallback.worker_engine);
    let (header, links) = emit_links(&fallback);
    assert!(header.contains("exact_mac_calls_pump(") && !links.contains("exact_worker_"));
    assert!(links.contains("exact_mac_calls_idle(worker.raw)"));
    assert!(
        MacosAppConfig::parse_json(r#"{"host":{"macos":{"workerEngine":"yes"}}}"#, "Mail").is_err()
    );
    let hello = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    assert!(!emit_links(&select_for_plan(&hello, &opt, true))
        .1
        .contains("exact_worker_"));
}

#[test]
fn only_virtualized_local_lists_select_the_worker_without_a_store() {
    let source = r#"component App
  state rows = range(80)
  view
    column width="100%" height="100%"
      list virtualized=true width="100%" height=200
        for i in rows key=`r${i}`
          row width="100%" height=40
            text `Row ${i}`
"#;
    let opt = MacosAppConfig::defaults_for("LocalList");
    let plan = contract::compile(source).unwrap();
    let selected = select_for_plan(&plan, &opt, true);
    assert!(selected.worker_engine);
    let (_, links) = emit_links(&selected);
    assert!(links.contains("exact_worker_scrolled"));
    assert!(!links.contains("exact_worker_mac_calls_pump"));
    assert!(links.contains("exact_worker_settled(session, includingModules)"));
    assert!(!links.contains("exact_mac_calls_idle"));
    assert!(!links.contains("exact_worker_take_window_updates"));
    assert!(!links.contains("exact_worker_font_ref"));
    let shaped =
        contract::compile(&source.replace("`Row ${i}`", "`Row ${i}` text-wrap=\"balance\""))
            .unwrap();
    for worker in [true, false] {
        let mut config = MacosAppConfig::defaults_for("ShapedList");
        config.worker_engine = worker;
        let shaped = select_for_plan(&shaped, &config, true);
        assert!(shaped.tier2);
        assert_eq!(shaped.worker_engine, worker);
        let (header, swift) = emit_links(&shaped);
        for source in [header, swift] {
            assert!(source.contains("list_placement_v2"));
            assert_eq!(source.contains("exact_worker_list_placement"), worker);
            assert_eq!(source.contains("exact_worker_font_ref"), worker);
            assert_eq!(source.contains("exact_session_font_ref"), !worker);
        }
    }
    for action in ["reachstart", "reachend", "scroll"] {
        let params = if action == "scroll" {
            "(x: number, y: number)"
        } else {
            ""
        };
        let list = source
            .replace(
                "  view",
                &format!(
                    "  state visits = 0\n  action moved{params}\n    visits = visits + 1\n  view"
                ),
            )
            .replace(
                "list virtualized",
                &format!("list {action}=moved virtualized"),
            );
        let plan = contract::compile(&list).unwrap();
        assert!(select_for_plan(&plan, &opt, true).worker_engine, "{action}");
    }
    let focus = source
        .replace(
            "  view",
            r#"  action edit
    focus("search")
  view"#,
        )
        .replace(
            "      list virtualized",
            r#"      input id="search" aria-label="Search"
      button press=edit
        text "Edit"
      list virtualized"#,
        );
    let plan = contract::compile(&focus).unwrap();
    let edit = select_for_plan(&plan, &opt, true);
    assert!(edit.worker_engine && edit.host_commands && !edit.dialogs);
    let (_, links) = emit_links(&edit);
    assert!(links.contains("exact_worker_take_window_updates(session, shown, buffer)"));
    assert!(links.contains("host.windowUpdates.drain(host, session, &ack)"));
    assert!(!links.contains("exact_worker_set_presented_dialogs"));
    assert!(!links.contains("exact_clock_shown_"));
    assert!(!links.contains("exact_worker_image_sizes"));
    let (_, args) = exact_macos::build::preview_recipe_args(&plan, &opt, true).unwrap();
    assert!(!args
        .iter()
        .any(|a| a.contains("exact_mac_calls") || a.contains("ibex-carrier")));
    let illustrated = source.replace(
        "          row width=\"100%\" height=40",
        r#"          row width="100%" height=40
            image "symbol:sf/person.fill" width=24 height=24
            svg width=16 height=16 viewBox="0 0 24 24" fill="none" stroke="blue"
              path d="M12 5v14M5 12h14""#,
    );
    let plan = contract::compile(&illustrated).unwrap();
    let icons = select_for_plan(&plan, &opt, true);
    assert!(icons.worker_engine && icons.vectors && icons.archive_plan.images);
    let (header, swift) = emit_links(&icons);
    assert!(header.contains("exact_worker_image_sizes_try("));
    assert!(!swift.contains("exact_clock_shown_image_sizes"));
    assert!(swift.contains("SceneVectorView"));
    for control in [
        r#"input type="checkbox" aria-label="Pick""#,
        r#"input type="checkbox" switch aria-label="Notify""#,
        r#"input type="range" aria-label="Limit""#,
        "select aria-label=\"Target\"\n              option \"Next\" value=\"next\"",
    ] {
        let source = source.replace("text `Row ${i}`", control);
        let plan = contract::compile(&source).unwrap();
        let selected = select_for_plan(&plan, &opt, true);
        assert!(
            selected.form_controls && selected.worker_engine,
            "{control}"
        );
        let (_, links) = emit_links(&selected);
        assert!(links.contains("exact_worker_native"));
        assert!(!links.contains("exact_session_native_decision"));
    }
    let handler = source
        .replace(
            "  view",
            "  state picked = -1\n  action pick(i: number)\n    picked = i\n  view",
        )
        .replace("row width=", "row contextmenu=pick(i) width=");
    let plan = contract::compile(&handler).unwrap();
    let selected = select_for_plan(&plan, &opt, true);
    assert!(selected.worker_engine && selected.context_menus && !selected.dialogs);
    let (_, links) = emit_links(&selected);
    assert!(links.contains("exact_worker_native"));
    assert!(!links.contains("exact_worker_take_window_updates"));
    assert!(!links.contains("exact_session_native_decision"));
    assert!(!links.contains("NSWorkspace.shared.open("));
    assert!(!links.contains("MacCustomFontRegistry"));
    assert!(!links.contains("MacFontSeed"));
    for (weight, needs_faces) in [
        ("400", false),
        ("700", false),
        ("(i == 0 ? 700 : 400)", false),
        ("(i == 0 ? 700 : (i == 1 ? 500 : 400))", false),
        ("425", true),
        ("(400 + i)", true),
        ("(i == 0 ? 425 : 501)", true),
    ] {
        let weighted = source.replace(
            "text `Row ${i}`",
            &format!("text `Row ${{i}}` font-weight={weight}"),
        );
        let plan = contract::compile(&weighted).unwrap();
        let selected = select_for_plan(&plan, &opt, true);
        let (_, links) = emit_links(&selected);
        assert!(selected.worker_engine && !selected.font_families);
        assert_eq!(links.contains("MacFontSeed"), needs_faces, "{weight}");
        assert!(!links.contains("MacCustomFontRegistry"));
    }
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    std::fs::create_dir(app.join("assets")).unwrap();
    std::fs::write(
        app.join("assets/square.ttf"),
        include_bytes!("../../../layout/corpus/data/flow-square.ttf"),
    )
    .unwrap();
    for (declaration, family) in [
        ("", "ui-rounded"),
        ("", "Menlo"),
        ("", "Missing Face, Georgia, serif"),
        ("font \"Square\" = \"assets/square.ttf\"\n", "Square"),
    ] {
        let window = source.replace(
            "text `Row ${i}`",
            &format!("text `Row ${{i}}` font-family=\"{family}\""),
        );
        std::fs::write(app.join("app.contract"), format!("{declaration}{window}")).unwrap();
        let (plan, _) = compile_app_plan(app).unwrap();
        let selected = select_for_plan(&plan, &opt, true);
        assert!(selected.font_families && selected.worker_engine, "{family}");
        assert_eq!(selected.custom_fonts, family != "ui-rounded");
        let (_, links) = emit_links(&selected);
        assert!(links.contains("resolveWorkerCustomFontHook("));
        assert_eq!(
            links.contains("MacCustomFontRegistry"),
            selected.custom_fonts
        );
        if family == "ui-rounded" {
            for (weight, expected) in [
                ("425", vec![400, 425, 700]),
                ("(i == 0 ? 425 : 500)", vec![400, 425, 500, 700]),
                ("(400 + i)", vec![]),
            ] {
                let styled = window.replace(
                    "font-family=",
                    &format!("font-weight={weight} font-family="),
                );
                let plan = contract::compile(&styled).unwrap();
                assert_eq!(
                    select_for_plan(&plan, &opt, true).worker_font_weights,
                    expected
                );
            }
        }
        let dev = select_for_plan(&plan, &opt, false);
        assert!(!dev.worker_engine && !emit_links(&dev).1.contains("WorkerCoreTextMeasurer"));
    }
    for href in [
        r#"href="https://example.test/help" target="_blank""#,
        r#"href="mailto:help@example.test""#,
        r#"href=`https://example.test/item/${i}`"#,
    ] {
        let link = source.replace("text `Row ${i}`", &format!("text `Row ${{i}}` {href}"));
        let plan = contract::compile(&link).unwrap();
        let selected = select_for_plan(&plan, &opt, true);
        assert!(
            selected.hrefs && !selected.multi_window && selected.worker_engine,
            "{href}"
        );
        let (_, links) = emit_links(&selected);
        assert!(links.contains("NSWorkspace.shared.open("));
        assert!(!links.contains("exact_clock_shown_"));
    }
    let ordinary = contract::compile(&source.replace("virtualized=true ", "")).unwrap();
    let ordinary = select_for_plan(&ordinary, &opt, true);
    assert!(!ordinary.worker_engine);
    assert!(!emit_links(&ordinary).0.contains("list_placement"));
}

#[test]
fn routed_lists_post_navigation_and_read_only_the_shown_viewport() {
    let plan = contract::compile(include_str!("mail/navigation.contract")).unwrap();
    let sheets = contract::compile(include_str!("mail/sheet-chain.contract")).unwrap();
    let mut config = MacosAppConfig::defaults_for("Inbox");
    for worker in [true, false] {
        config.worker_engine = worker;
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.router && selected.nav_chrome && selected.hrefs && selected.viewport);
        assert_eq!(selected.worker_engine, worker);
        let (header, swift) = emit_links(&selected);
        for entry in [
            "back",
            "native",
            "resize_with_insets",
            "update_owner",
            "navigation_clearance",
            "viewport_cover",
        ] {
            let symbol = format!("exact_worker_{entry}");
            assert_eq!(header.contains(&format!("{symbol}(")), worker, "{entry}");
            assert_eq!(
                swift.contains(&format!("let exact_session_{entry} = {symbol}")),
                worker,
                "{entry}"
            );
        }
        let (sheet_header, _) = emit_links(&select_for_plan(&sheets, &config, true));
        assert_eq!(sheet_header.contains("exact_worker_update_sheet("), worker);
        assert!(sheet_header.contains("ExactSheetGeometry"));
        assert!(!header.contains("ExactSheetGeometry"));
        assert!(swift.contains("final class AppRoutePane"));
        assert!(swift.contains("final class MacRouteSheet: NSWindow"));
        let pushes = contract::compile(
            &include_str!("mail/navigation.contract")
                .replace(" modal:", ":")
                .replace(" modal\n", "\n"),
        )
        .unwrap();
        let (header, swift) = emit_links(&select_for_plan(&pushes, &config, true));
        assert!(!header.contains("exact_worker_update_owner"));
        assert!(!swift.contains("exact_worker_update_owner"));
        assert!(!swift.contains("reportSheet"));
        assert!(!swift.contains("AppRoutePane"));
        assert!(!swift.contains("MacRouteSheet"));
    }
}

#[test]
fn network_list_uses_the_same_owner_for_requests_replies_and_kept_answers() {
    let plan = contract::compile(include_str!("mail/network.contract")).unwrap();
    let mut config = MacosAppConfig::defaults_for("Inbox");
    for worker in [true, false] {
        config.worker_engine = worker;
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.transport);
        assert_eq!(selected.worker_engine, worker);
        let (header, swift) = emit_links(&selected);
        for entry in [
            "poll",
            "release",
            "ticket",
            "url",
            "method",
            "request_body",
            "header_count",
            "header_name",
            "header_value",
            "request_debug",
            "deliver",
            "open_kept",
            "take_kept",
        ] {
            let symbol = format!("exact_worker_carrier_{entry}");
            assert_eq!(header.contains(&format!("{symbol}(")), worker, "{entry}");
            assert_eq!(
                swift.contains(&format!("let exact_carrier_{entry} = {symbol}")),
                worker,
                "{entry}"
            );
        }
        assert!(swift.contains("MacTransportHost()"));
        assert!(swift.contains("persistKept: host.isPrimaryWindow"));
        assert_eq!(swift.contains("WorkerSessionHost.attach"), worker);
        assert_eq!(swift.contains("WorkerSessionHost.detach"), worker);
    }
    config.worker_engine = true;
    assert!(!select_for_plan(&plan, &config, false).worker_engine);
}

#[test]
fn multi_window_lists_share_the_app_but_each_window_owns_its_engine() {
    let plan = contract::compile(include_str!("mail/windows.contract")).unwrap();
    let mut config = MacosAppConfig::defaults_for("Inbox");
    for worker in [true, false] {
        config.worker_engine = worker;
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.multi_window);
        assert_eq!(selected.worker_engine, worker);
        let (header, swift) = emit_links(&selected);
        for entry in [
            "exact_worker_create_mac_window",
            "exact_worker_take_window_intent",
        ] {
            assert_eq!(
                header.contains(entry) && swift.contains(entry),
                worker,
                "{entry}"
            );
        }
        assert_eq!(
            swift.contains("exact_session_create_styled_in_app("),
            !worker
        );
        assert_eq!(swift.contains("exact_session_take_window_intent("), !worker);
    }
}

#[test]
fn video_list_keeps_the_selected_owner_and_uses_snapshot_media() {
    let plan = contract::compile(include_str!("mail/video.contract")).unwrap();
    let mut config = MacosAppConfig::defaults_for("Clips");
    for worker in [true, false] {
        config.worker_engine = worker;
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.video && selected.scroll);
        assert_eq!(selected.worker_engine, worker);
        let (_, swift) = emit_links(&selected);
        assert!(swift.contains("snapshot.row(id, .videomedia)"));
        assert!(swift.contains("exact_snapshot_side_text(snapshot.raw, SceneTable.videomedia"));
        assert_eq!(
            swift.contains("exact_worker_create_styled_ctx_inputs("),
            worker
        );
    }
}

#[test]
fn shop_shapes_balanced_titles_on_the_list_worker_in_release() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/shop");
    let (plan, _) = compile_app_plan(&app).unwrap();
    let config = MacosAppConfig::load(&app).unwrap();
    for release in [false, true] {
        let selected = select_for_plan(&plan, &config, release);
        assert!(selected.tier2 && selected.transport && selected.archive_plan.images);
        assert_eq!(selected.worker_engine, release);
        assert!(selected.archive_plan.app_modules && selected.native_views);
        let (header, swift) = emit_links(&selected);
        for entry in ["take", "live", "publish", "reply"] {
            let native = format!("exact_app_modules_{entry}");
            let worker = format!("exact_worker_app_modules_{entry}");
            assert_eq!(header.contains(&format!("{native}(")), !release);
            assert_eq!(header.contains(&format!("{worker}(")), release);
            assert_eq!(swift.contains(&format!("let {native} = {worker}")), release);
        }
    }
}

#[test]
fn fieldbook_workspace_waits_for_engine_and_store_before_discard() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let (plan, _) = compile_app_plan(&app).unwrap();
    let mut config = MacosAppConfig::load(&app).unwrap();
    assert!(config.worker_engine);
    for (release, worker) in [(true, true), (true, false), (false, true)] {
        config.worker_engine = worker;
        let selected = select_for_plan(&plan, &config, release);
        assert!(selected.workspace && selected.scroll && selected.multi_window);
        assert!(!selected.tier2 && !selected.no_std);
        assert_eq!(selected.worker_engine, release && worker);
        let (header, swift) = emit_links(&selected);
        assert_eq!(
            header.contains("exact_worker_field_settled"),
            release && worker
        );
        assert!(header.contains("exact_mac_calls_idle"));
        assert!(swift.contains("exact_mac_calls_idle(worker.raw)"));
        assert_eq!(
            swift.contains("exact_worker_mac_calls_pump"),
            release && worker
        );
        assert_eq!(swift.contains("exact_worker_settled"), release && worker);
        let mut single = selected;
        single.router = false;
        single.multi_window = false;
        single.material = false;
        single.nav_chrome = false;
        let (_, swift) = emit_links(&single);
        assert!(swift.contains("reg.register(win, sessionId:"));
        assert!(swift.contains("MacWorkspace.review(windows:"));
    }
}

#[test]
fn adjusted_scroll_reads_link_only_for_scroll_readers() {
    let source = r#"
type Insets = { top: number, right: number, bottom: number, left: number }
type Adjustment = { adjustedContentInset: Insets }
type Box = { available: bool, scroll: Adjustment? }
component App
  resource box = exactGeometry("port") as shape Box
  view
    list id="port" virtualized=true width=200 height=100 estimated-item-height=40
      for i in [1,2,3] key=`row${i}`
        row height=40
          text (box.available ? "ready" : "waiting")
"#;
    for reads in [false, true] {
        let schema = if reads { ", scroll: Adjustment?" } else { "" };
        let plan = contract::compile(&source.replace(", scroll: Adjustment?", schema)).unwrap();
        for worker in [false, true] {
            let mut config = MacosAppConfig::defaults_for("Clip");
            config.worker_engine = worker;
            let selected = select_for_plan(&plan, &config, true);
            assert_eq!(selected.worker_engine, worker);
            assert_eq!(selected.scroll_geometry, reads);
            assert!(!selected.scroll_policy);
            assert!(!selected.viewport);
            let (header, swift) = emit_links(&selected);
            assert_eq!(swift.contains("final class MacScrollGeometry"), reads);
            assert_eq!(
                header.contains("exact_worker_next_scroll_geometry"),
                reads && worker
            );
        }
    }
}

#[test]
fn inset_reads_select_appkit_samples_without_changing_window_style() {
    let source = include_str!("mail/spring.contract")
        .replace(r#"viewport-fit="cover""#, "")
        .replace(r#"h1 "Places""#, r#"h1 "env(safe-area-inset-top)""#)
        .replace(
            r#" padding-left="var(--exact-safe-area-inset-left, 0px)""#,
            "",
        )
        .replace(
            r#"padding-top="var(--exact-safe-area-inset-top, 0px)""#,
            "STYLE",
        );
    assert_eq!(source.matches("STYLE").count(), 3);
    for (style, reads) in [
        (
            r#"padding-right="var(--exact-safe-area-inset-right)""#,
            true,
        ),
        (
            r#"height="var(--exact-layout-margins-inset-top, 1px)""#,
            true,
        ),
        (
            r#"padding-left="var(--exact-safe-area-corners-inset-left)""#,
            true,
        ),
        (
            r#"padding-right="env(-exact-readable-content-inset-right)""#,
            true,
        ),
        (
            r#"height=(opened == 0 ? "10px" : "env( -exact-layout-margins-corners-inset-top )")"#,
            true,
        ),
        (
            r#"padding-bottom="max(12px, var(--exact-readable-content-corners-inset-bottom))""#,
            true,
        ),
        (
            r#"height="var(--exact-window-content-safe-area-inset-top, 1px)""#,
            true,
        ),
        (
            r#"height="var(--exact-screen-safe-area-inset-top, 1px)""#,
            true,
        ),
        (r#"height="env(safe-area-inset-top)""#, true),
        (
            r#"height=(opened == 0 ? "10px" : "env( safe-area-inset-bottom )")"#,
            true,
        ),
        (
            r#"padding-bottom="var(--exact-keyboard-inset-bottom, 0px)""#,
            false,
        ),
        ("padding-top=12", false),
    ] {
        let plan = contract::compile(&source.replace("STYLE", style)).unwrap();
        for worker_engine in [false, true] {
            let mut config = MacosAppConfig::defaults_for("Collections");
            config.worker_engine = worker_engine;
            let selected = select_for_plan(&plan, &config, true);
            assert_eq!(selected.worker_engine, worker_engine);
            assert_eq!(selected.viewport, reads, "{style}");
            assert_eq!(
                selected.window_content_insets,
                style.contains("--exact-window-content-")
            );
            assert_eq!(selected.screen_insets, style.contains("--exact-screen-"));
            assert!(!selected.opening_cover);
            let (header, swift) = emit_links(&selected);
            assert_eq!(swift.contains("class AppViewport"), reads, "{style}");
            let extra = selected.screen_insets || selected.window_content_insets;
            assert_eq!(header.contains("resize_with_window_insets"), extra);
            assert_eq!(
                swift.contains(r#"window.observe(\.contentLayoutRect)"#),
                extra
            );
            assert_eq!(
                header.contains("exact_worker_resize_with_insets"),
                worker_engine && reads
            );
        }
    }
}

#[test]
fn worker_opens_only_a_literal_cover_root_before_the_first_frame() {
    let source = include_str!("mail/spring.contract");
    let root = r#"viewport-fit="cover""#;
    let mut config = MacosAppConfig::defaults_for("Collections");
    let entry = "func openingViewportCover(_ session: UnsafeMutableRawPointer) -> Bool";
    for (value, cover) in [
        (root, true),
        (r#"viewport-fit="auto""#, false),
        (r#"viewport-fit="contain""#, false),
        (r#"viewport-fit=(opened == 0 ? "auto" : "cover")"#, false),
        // The two local inset reads still need samples in the default window.
        ("", false),
    ] {
        let plan = contract::compile(&source.replace(root, value)).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.worker_engine);
        let (_, swift) = emit_links(&selected);
        assert!(swift.contains(&format!("{entry} {{ {cover} }}")), "{value}");
        assert!(swift.contains("exact_session_viewport_cover(session)"));
    }
    let plain = source.replace(root, "");
    for other in [
        plain.replace(
            "navigationKey=`${e.id}`",
            "navigationKey=`${e.id}` viewport-fit=\"cover\"",
        ),
        plain.replace(
            "      for e in ",
            "      column viewport-fit=\"cover\"\n      for e in ",
        ),
    ] {
        let plan = contract::compile(&other).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.worker_engine && selected.viewport);
        assert!(!selected.opening_cover, "{other}");
        assert!(emit_links(&selected)
            .1
            .contains(&format!("{entry} {{ false }}")));
    }

    config.worker_engine = false;
    let plan = contract::compile(source).unwrap();
    let selected = select_for_plan(&plan, &config, true);
    assert!(!selected.worker_engine);
    let (_, swift) = emit_links(&selected);
    assert!(swift.contains(&format!(
        "{entry} {{ exact_session_viewport_cover(session) }}"
    )));
}

#[test]
fn only_controlled_content_editors_link_mac_growth() {
    let config = MacosAppConfig::defaults_for("Compose");
    for (style, growing) in [
        ("", false),
        (r#"field-sizing="fixed""#, false),
        (r#"resize="none""#, false),
        (r#"field-sizing="content""#, true),
        (r#"field-sizing="content" resize="none""#, true),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state draft = ""
  action edit(v: string):
    draft = v
  view:
    textarea aria-label="Reply" value=draft input=edit {style}
"#
        ))
        .unwrap();
        let selection = select_for_plan(&plan, &config, true);
        let (_, swift) = emit_links(&selection);
        exact_core_link::emit_appkit(
            &plan,
            false,
            false,
            selection.native_hints,
            selection.scene_admission,
        )
        .unwrap_or_else(|error| panic!("{style}: {error}"));
        assert_eq!(swift.contains("applyGrowingEditor("), growing);
        if growing {
            assert!(selection.native_hints);
        }
    }
}

#[test]
fn mac_editor_refuses_uncontrolled_sizing_and_drag_handles() {
    for (field, reason) in [
        (
            r#"textarea field-sizing="content" input=edit"#,
            "field_sizing",
        ),
        (
            r#"textarea field-sizing="content" value=draft change=edit"#,
            "field_sizing",
        ),
        (
            r#"input field-sizing="content" value=draft input=edit"#,
            "field_sizing",
        ),
        (
            r#"textarea field-sizing=mode value=draft input=edit"#,
            "field_sizing",
        ),
        (r#"textarea resize="vertical""#, "resize"),
        (r#"input resize="none""#, "resize"),
        (r#"textarea resize="both""#, "resize"),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state draft = ""
  state mode = "content"
  action edit(v: string):
    draft = v
  view:
    {field} aria-label="Reply"
"#
        ))
        .unwrap();
        let missing = exact_core_link::DYNAMIC
            .admit_appkit(&plan)
            .unwrap()
            .missing;
        assert!(
            missing.contains_key(&format!("value.style.{reason}")),
            "{field}: {missing:?}"
        );
    }
}

#[test]
fn only_routed_header_search_links_the_toolbar_editor() {
    let source = include_str!("mail/search.contract");
    for worker in [true, false] {
        let mut config = MacosAppConfig::defaults_for("Mail");
        config.worker_engine = worker;
        for (source, expected) in [
            (source.to_owned(), true),
            (
                source
                    .replace(
                        "            header inert=blocked:",
                        "            column inert=blocked:",
                    )
                    .replace("            header:", "            column:")
                    .replace(" searchResultsPlacement=\"detail\"", ""),
                false,
            ),
        ] {
            let plan = contract::compile(&source).unwrap();
            let selected = select_for_plan(&plan, &config, true);
            assert_eq!(selected.worker_engine, worker);
            assert_eq!(
                emit_links(&selected).1.contains("NSSearchToolbarItem"),
                expected
            );
        }
    }
}

#[test]
fn appkit_date_picker_links_with_its_bounds_reader() {
    let config = MacosAppConfig::defaults_for("Calendar");
    let dir = tempfile::tempdir().unwrap();
    for (kind, expected) in [
        ("date", true),
        ("time", true),
        ("range", false),
        ("text", false),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    input type=\"{kind}\" aria-label=\"Entry\"\n"
        ))
        .unwrap();
        exact_macos::admit_plan(&plan, dir.path(), false).unwrap();
        for release in [true, false] {
            let selected = select_for_plan(&plan, &config, release);
            assert_eq!(selected.archive_plan.date_picker, expected, "{kind}");
            let (_, swift) = emit_links(&selected);
            assert_eq!(swift.contains("NSDatePicker"), expected, "{kind}");
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_date_picker_round_trips_native_actions_after_reuse() {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.swift");
    let bin = dir.path().join("picker");
    std::fs::write(&main, include_str!("DatePickerHarness.swift")).unwrap();
    assert!(Command::new("xcrun")
        .args([
            "swiftc",
            "../../apple/scene/PickerValue.swift",
            "swift/MacDatePicker.swift"
        ])
        .arg(main)
        .arg("-o")
        .arg(&bin)
        .status()
        .unwrap()
        .success());
    for zone in ["America/Los_Angeles", "Pacific/Kiritimati"] {
        assert!(Command::new(&bin)
            .env("TZ", zone)
            .status()
            .unwrap()
            .success());
    }
}

#[test]
fn only_a_press_with_a_trailing_mouse_record_selects_mouse_delivery() {
    let config = MacosAppConfig::defaults_for("Choice");
    let source = r#"component App:
  state chosen = "no"
  action pick(id: string, e: MouseEvent):
    chosen = id + (e.metaKey ? "M" : "") + (e.shiftKey ? "S" : "") + (e.ctrlKey ? "C" : "") + (e.altKey ? "A" : "") + e.clientX.toString() + "/" + e.clientY.toString()
  action plain(id: string):
    chosen = id
  view:
    column:
      Choice(id="one", choose=pick)
      Choice(id="two", choose=plain)
      text chosen
component Choice(id: string, choose: action):
  view:
    button "Pick" press=choose(id) testId=id
"#;
    for tier in [
        contract::ComponentTier::Inline,
        contract::ComponentTier::Frames,
    ] {
        for wants in [false, true] {
            let src = source.replace(
                "choose=pick",
                if wants { "choose=pick" } else { "choose=plain" },
            );
            let plan = contract::compile_at_tier(&src, tier).unwrap();
            let selected = select_for_plan(&plan, &config, true);
            let (_, swift) = emit_links(&selected);
            let activation = "SceneNativeEvent.activate.rawValue";
            assert_eq!(swift.contains("macMouseActivation: UInt32? = nil"), !wants);
            assert_eq!(swift.contains(activation), wants);
            assert!(!include_str!("../swift/Input.swift").contains(activation));
            if wants {
                assert!(selected.native_hints && selected.captured.is_some_and(|c| c.shown));
            }
        }
    }
}

#[path = "worker/viewport.rs"]
mod viewport;
