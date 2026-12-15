use super::command_refusal;
use exact_core_plan::AdmissionHost;

fn plan(direction: &str) -> exact_plan::Plan {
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
    let simple = plan("");
    let backward = plan(", \"backward\"");
    for host in [AdmissionHost::UIKit, AdmissionHost::AppKit] {
        let report = exact_core_link::DYNAMIC
            .admit_on(host, &simple, |_, _| {})
            .unwrap();
        assert!(!report.missing.contains_key("command.setSelectionRange"));
        let report = exact_core_link::DYNAMIC
            .admit_on(host, &backward, |_, _| {})
            .unwrap();
        assert!(report
            .missing
            .contains_key("command.setSelectionRange.direction"));
    }
    exact_core_link::admit_ios(&simple, false).unwrap();
    assert!(exact_core_link::plan_uses_field_commands(&simple));
    assert!(exact_core_link::plan_uses_host_commands(&simple));
    for host in [AdmissionHost::Portable, AdmissionHost::AndroidCanvas] {
        let report = exact_core_link::DYNAMIC
            .admit_on(host, &simple, |_, _| {})
            .unwrap();
        assert!(report.missing.contains_key("command.setSelectionRange"));
    }
    assert_eq!(command_refusal(&simple, false, false), None);
    for (canvas, origin) in [(true, false), (false, true)] {
        assert_eq!(
            command_refusal(&simple, canvas, origin).unwrap().0,
            "command.setSelectionRange"
        );
    }
}

#[test]
fn only_the_captured_range_editor_links_the_uikit_range_sources() {
    let simple = plan("");
    for (field_drain, selection_range, expected) in [
        (true, super::uses_selection_range(&simple), true),
        (true, false, false),
        (false, true, false),
    ] {
        let mut sources = Vec::new();
        super::emit(
            None,
            super::Commands {
                field_drain,
                selection_range,
                ..Default::default()
            },
            &mut sources,
            &mut String::new(),
            &mut String::new(),
        );
        for file in ["FieldRange.swift", "FieldRangeUIKit.swift"] {
            assert_eq!(sources.iter().any(|path| path.ends_with(file)), expected);
        }
    }
}
