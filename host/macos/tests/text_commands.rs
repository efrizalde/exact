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
