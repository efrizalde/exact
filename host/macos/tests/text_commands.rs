use exact_macos::{
    build::{emit_links, select_for_plan},
    MacosAppConfig,
};

#[test]
fn macos_selection_links_follow_the_owner() {
    for (node, command, field, reader) in [
        (
            r#"input id="item" aria-label="Edit" selectionchange=edited"#,
            r#"setSelectionRange("item", 1, 3, "backward")"#,
            true,
            false,
        ),
        (
            r#"textarea id="item" aria-label="Edit""#,
            r#"setRangeText("item", "é", 1, 3, "select")"#,
            false,
            false,
        ),
        (
            r#"text "Read" user-select="text" selectionchange=read"#,
            "removeAllRanges()",
            false,
            true,
        ),
        (r#"text "Hello""#, "at = 1", false, false),
    ] {
        let source = format!(
            r#"component App:
  state at = 0
  action apply:
    {command}
  view:
    column:
      button press=apply:
        text at
      {node}
"#
        );
        let actions = if node.contains("edited") {
            "  action edited(e: InputEvent):\n    at = rangeFrame(\"item\", e.selectionStart, e.selectionEnd).width\n"
        } else if reader {
            "  action read(e: Selection):\n    at = e.end\n"
        } else {
            ""
        };
        let plan =
            contract::compile(&source.replace("  view:", &format!("{actions}  view:"))).unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("Selection"), true);
        exact_core_link::emit_appkit(
            &plan,
            false,
            selected.archive_plan.tier2,
            selected.native_hints,
            selected.scene_admission,
        )
        .unwrap();
        assert_eq!(selected.range_frame, node.contains("edited"));
        let (_, swift) = emit_links(&selected);
        assert_eq!(swift.contains("struct MacFieldCommand {"), field);
        assert_eq!(swift.contains("MacSelections"), field || reader);
        assert_eq!(swift.contains("class MacParagraph"), reader);
        let replace = command.starts_with("setRangeText");
        assert_eq!(
            swift.matches("struct TextReplacement {").count(),
            usize::from(replace)
        );
        if replace {
            exact_core_link::admit_ios(&plan, false).unwrap();
        }
        if field || reader {
            assert!(exact_core_link::admit_ios(&plan, false).is_err());
        }
    }
}

#[test]
fn macos_paragraph_selection_requires_a_selectable_owner() {
    let dir = tempfile::tempdir().unwrap();
    for (style, enabled) in [("", false), (r#" user-select="text""#, true)] {
        let plan = contract::compile(&format!(
            r#"component App:
  state offset = 0
  action read(e: Selection):
    offset = e.end
  view:
    text "Read" selectionchange=read{style}
"#
        ))
        .unwrap();
        let result = exact_macos::admit_plan(&plan, dir.path(), false);
        if enabled {
            result.unwrap();
        } else {
            assert!(result.unwrap_err().iter().any(|r| {
                r.key.as_deref() == Some("handlers.event.selectionchange")
                    && !r.sites.is_empty()
                    && r.guidance
                        .as_deref()
                        .is_some_and(|s| s.contains("user-select"))
            }));
        }
    }
}

#[test]
fn macos_replacement_input_links_only_for_a_trailing_record() {
    for (params, record) in [
        ("value: string", false),
        ("value: string, e: InputEvent", true),
    ] {
        let source = format!(
            r#"component App:
  state draft = "ab"
  action edit(index: number, {params}):
    draft = value
  action replace:
    setRangeText("draft", "x", 0, 1, "select")
  view:
    column:
      input id="draft" value=draft input=edit(1) aria-label="Draft"
      button "Replace" press=replace
"#
        );
        let plan = contract::compile(&source).unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("Replace"), true);
        let (_, swift) = emit_links(&selected);
        assert!(swift.contains("struct TextReplacement {"));
        assert_eq!(swift.contains(".rangereplacement, record"), record);
        assert!(!selected.range_frame && !selected.document_selection);
    }
}

#[test]
fn macos_workers_link_the_publication_hold_only_for_replacements() {
    check_worker(include_str!("mail/replacement.contract"), true, true);
    let field = r#"input id="draft" aria-label="Draft""#;
    let dialog = "dialog id=\"details\":\n        text \"Details\"";
    for (command, target, selection, replacements) in [
        (r#"showModal("details")"#, dialog, false, false),
        (
            r#"setSelectionRange("draft", 0, 1, "forward")"#,
            field,
            true,
            false,
        ),
        (
            r#"setRangeText("draft", "x", 0, 1, "select")"#,
            field,
            false,
            true,
        ),
    ] {
        let source = format!(
            r#"component App:
  action apply:
    {command}
  view:
    column:
      button "Apply" press=apply
      {target}
      list virtualized=true width="100%" height=240 estimated-item-height=48:
        for i in range(12) key=i:
          text `Row ${{i}}` height=48
"#
        );
        check_worker(&source, selection, replacements);
    }
}

fn check_worker(source: &str, selection: bool, replacements: bool) {
    let config = MacosAppConfig::defaults_for("Worker");
    let plan = contract::compile(source).unwrap();
    let (selected, args) = exact_macos::build::preview_recipe_args(&plan, &config, true).unwrap();
    assert!(selected.worker_engine);
    assert_eq!(selected.dialogs, !selection && !replacements);
    assert_eq!(selected.field, selection || replacements);
    let (header, links) = emit_links(&selected);
    assert!(header.contains("exact_worker_take_window_updates"));
    assert_eq!(
        header.contains("exact_worker_finish_window_updates"),
        replacements
    );
    assert_eq!(links.contains("exact_worker_hold_revisions"), replacements);
    let enabled = |cfg: &str| args.iter().any(|arg| arg.contains(cfg));
    assert_eq!(enabled("exact_mac_selection"), selection);
    assert_eq!(enabled("exact_mac_replacements"), replacements);
}
