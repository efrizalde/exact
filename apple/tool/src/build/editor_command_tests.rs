use super::{command_refusal, emit, Commands};
use exact_core_plan::AdmissionHost;
use exact_plan::Plan;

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
                replace_text: super::uses_replace_text(plan),
                select_text: super::uses_select_text(plan),
                ..Default::default()
            },
            &mut sources,
            &mut String::new(),
            &mut String::new(),
        );
        let expected = if field_drain { files } else { &[] };
        assert_eq!(sources.len(), expected.len(), "{sources:?}");
        for file in expected {
            assert!(sources.iter().any(|p| p.ends_with(file)), "{sources:?}");
        }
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
