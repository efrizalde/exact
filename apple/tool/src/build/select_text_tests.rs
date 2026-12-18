use super::{command_refusal, emit, uses_select_text, Commands};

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
    exact_core_link::admit_ios(&plan, false).unwrap();
    assert!(uses_select_text(&plan));
    assert!(exact_core_link::plan_uses_field_commands(&plan));
    assert_eq!(command_refusal(&plan, false, false), None);
    for field_drain in [false, true] {
        for select_text in [false, true] {
            let mut sources = Vec::new();
            emit(
                None,
                Commands {
                    field_drain,
                    select_text,
                    ..Default::default()
                },
                &mut sources,
                &mut String::new(),
                &mut String::new(),
            );
            assert_eq!(
                sources
                    .iter()
                    .any(|p| p.ends_with("SelectEditorText.swift")),
                field_drain && select_text
            );
        }
    }
    for (canvas, origin) in [(true, false), (false, true)] {
        assert_eq!(
            command_refusal(&plan, canvas, origin).unwrap().0,
            "command.selectText"
        );
    }
    for host in [
        exact_core_plan::AdmissionHost::AndroidCanvas,
        exact_core_plan::AdmissionHost::Portable,
    ] {
        let report = exact_core_link::DYNAMIC
            .admit_on(host, &plan, |_, _| {})
            .unwrap();
        assert!(report.missing.contains_key("command.selectText"));
    }
}
