use super::add_event_sources;

#[test]
fn focus_observers_select_field_events_for_bound_editors() {
    for (listener, observes) in [
        ("", false),
        ("focusin=visit", true),
        ("focusout=visit", true),
    ] {
        let plan = contract::compile(&format!(
            r#"component App
  state value = ""
  action edit(text: string)
    value = text
  action visit(e: FocusEvent)
    value = e.target
  view
    column {listener}
      input id="recipient" value=value input=edit aria-label="Recipient"
"#
        ))
        .unwrap();
        let mut sources = Vec::new();
        add_event_sources(&mut sources, &plan, true, false, false);
        assert_eq!(crate::selection::field_policy(&plan), observes);
        for name in ["FieldEvents.swift", "NativeInput.swift"] {
            assert_eq!(sources.iter().any(|path| path.ends_with(name)), observes);
        }
        exact_core_link::admit_ios(&plan, false).unwrap();
    }
}
