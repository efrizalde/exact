use super::{command_refusal, emit, emit_drain, uses_share, CapturedInputs, Commands};
use exact_core_plan::AdmissionHost;
use exact_plan::Plan;
use std::path::PathBuf;

fn assert_sources(sources: &[PathBuf], expected: &[&str]) {
    assert_eq!(sources.len(), expected.len(), "{sources:?}");
    for name in expected {
        assert!(sources.iter().any(|p| p.ends_with(name)), "{sources:?}");
    }
}

fn check_editor(plan: &Plan, key: &str, files: &[&str]) {
    exact_core_link::admit_ios(plan, false).unwrap();
    assert!(exact_core_link::plan_uses_field_commands(plan));
    assert!(exact_core_link::plan_uses_host_commands(plan));
    assert_eq!(command_refusal(plan, false, false), None);
    for (canvas, origin) in [(true, false), (false, true)] {
        assert_eq!(command_refusal(plan, canvas, origin).unwrap().0, key);
    }
    for host in [
        AdmissionHost::AppKit,
        AdmissionHost::UIKit,
        AdmissionHost::Portable,
        AdmissionHost::AndroidCanvas,
    ] {
        let report = exact_core_link::DYNAMIC
            .admit_on(host, plan, |_, _| {})
            .unwrap();
        assert_eq!(
            report.missing.contains_key(key),
            !matches!(host, AdmissionHost::AppKit | AdmissionHost::UIKit),
            "{:?}",
            report.missing
        );
    }
    for field_drain in [false, true] {
        let mut sources = Vec::new();
        emit(
            None,
            Commands {
                field_drain,
                ..super::editor_commands(plan, false)
            },
            &mut sources,
            &mut String::new(),
            &mut String::new(),
        );
        assert_sources(&sources, if field_drain { files } else { &[] });
    }
}

#[test]
fn selecting_an_editor_requires_the_captured_uikit_session() {
    let plan = contract::compile(
        r#"component App:
  action find:
    selectText("query")
  view:
    column:
      input id="query" value="Soup" aria-label="Search"
      button press=find:
        text "Find"
"#,
    )
    .unwrap();
    check_editor(&plan, "command.selectText", &["SelectEditorText.swift"]);
}

#[test]
fn range_text_selects_the_apple_editor_and_ordered_drain_only_on_apple() {
    for arguments in [
        r#""note", "a""#,
        r#""note", "b", 1, 3"#,
        r#""note", "", 0, 2, "end""#,
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state draft = "text"
  action edit(value: string):
    draft = value
  action replace:
    setRangeText({arguments})
  view:
    column:
      textarea id="note" aria-label="Note" value=draft input=edit
      button "Replace" press=replace
"#
        ))
        .unwrap();
        check_editor(
            &plan,
            "command.setRangeText",
            &["TextReplacement.swift", "ReplaceText.swift"],
        );
    }
}

fn selection(direction: &str) -> Plan {
    contract::compile(&format!(
        r#"component App:
  action move:
    setSelectionRange("query", 1, 3{direction})
  view:
    column:
      textarea id="query" value="Blue" aria-label="Colors"
      button press=move:
        text "Move"
"#
    ))
    .unwrap()
}

#[test]
fn apple_editors_admit_the_undirected_range_only() {
    let simple = selection("");
    let backward = selection(", \"backward\"");
    for host in [AdmissionHost::UIKit, AdmissionHost::AppKit] {
        let report = exact_core_link::DYNAMIC
            .admit_on(host, &backward, |_, _| {})
            .unwrap();
        assert!(report
            .missing
            .contains_key("command.setSelectionRange.direction"));
    }
    check_editor(
        &simple,
        "command.setSelectionRange",
        &["FieldRangeUIKit.swift"],
    );
}

#[test]
fn a_share_without_a_field_selects_one_acknowledged_command_drain() {
    let plan = contract::compile(
        r#"component App:
  action send:
    share(text="Hello")
  task ready mount:
    after(100, send)
  view:
    text "Share"
"#,
    )
    .unwrap();
    assert!(uses_share(&plan));
    let inputs = CapturedInputs::for_plan(&plan, true, false, false, false).unwrap();
    assert!(inputs.shown);
    for field_drain in [true, false] {
        let (mut header, mut registry, mut sources) = (String::new(), String::new(), Vec::new());
        if field_drain {
            emit_drain(Some(inputs), &mut sources, &mut header, &mut registry);
        }
        emit(
            Some(inputs),
            Commands {
                field_drain,
                share: true,
                reveal: true,
                scheme: true,
                open_url: true,
                ..Default::default()
            },
            &mut sources,
            &mut header,
            &mut registry,
        );
        assert_sources(
            &sources,
            &[
                "FieldCommands.swift",
                "ShareRequest.swift",
                "Share.swift",
                "Reveal.swift",
                "OpenURL.swift",
            ],
        );
        for name in ["take_host_commands", "acknowledge_host_commands"] {
            assert_eq!(header.matches(name).count(), 1);
            assert_eq!(registry.matches(name).count(), 1);
        }
        assert_eq!(registry.matches("func applyWindowScheme(").count(), 1);
    }
}

#[test]
fn a_reveal_without_fields_or_sharing_selects_the_session_drain() {
    let (mut header, mut registry, mut sources) = (String::new(), String::new(), Vec::new());
    emit(
        None,
        Commands {
            reveal: true,
            ..Default::default()
        },
        &mut sources,
        &mut header,
        &mut registry,
    );
    assert!(!registry.contains("applyWindowScheme"));
    assert_sources(&sources, &["Reveal.swift", "FieldCommands.swift"]);
    assert!(header.contains("exact_session_take_host_commands"));
    assert!(registry.contains("exact_session_acknowledge_host_commands"));
}
