//! A grouped list's section is laid out by the platform: UIKit's list draws
//! its rows one under another across the card. Lowering refuses a section's
//! own layout other than the space above and below it and whether it shows,
//! written on it or given by its class.

/// `body` under a 402-point column, with `style` before the component.
fn app(style: &str, body: &str) -> String {
    let body = body
        .lines()
        .map(|l| format!("      {l}\n"))
        .collect::<String>();
    format!(
        "{style}component App\n  state on = true\n  view\n    column width=402 height=874\n{body}"
    )
}

#[test]
fn a_sections_layout_is_the_platforms() {
    for (style, section, named) in [
        (
            "",
            "section display=\"flex\" flex-direction=\"row\"",
            "display",
        ),
        ("", "section display=(on ? \"block\" : \"flex\")", "display"),
        ("", "section height=300", "height"),
        ("", "section padding=12", "padding"),
        ("", "section margin=8", "margin"),
        (
            "style Wide\n  width=\"50%\"\n",
            "section class=Wide",
            "width",
        ),
    ] {
        let src = app(style, &format!("list listStyle=\"inset-grouped\" flex=1\n  {section}\n    row min-height=\"50%\"\n      text \"Mon\""));
        let e = contract::compile(&src).unwrap_err();
        assert_eq!(e.id, "lower-grouped-list", "{section}: {}", e.message);
        assert!(
            e.message.contains(&format!("`{named}`")),
            "{section}: {}",
            e.message
        );
    }
    for section in [
        "section margin-top=20 margin-bottom=0",
        "section display=\"none\"",
        "section display=(on ? \"block\" : \"none\")",
        "section font-size=13 color=\"gray\"",
        "section class=(on ? Hidden : Quiet)",
    ] {
        let src = app(
            "style Hidden\n  display=\"none\"\nstyle Quiet\n  color=\"gray\"\n",
            &format!(
                "list listStyle=\"inset-grouped\" flex=1\n  {section}\n    row\n      text \"Mon\""
            ),
        );
        assert!(contract::compile(&src).is_ok(), "{section}");
    }
}

#[test]
fn automatic_card_inset_keeps_the_encoded_sheet() {
    let source = r#"component App:
  view:
    list listStyle="inset-grouped" margin-left=16 margin-right=16:
      section:
        header:
          text "Amount"
        text "One serving"
        footer:
          text "Per person"
"#;
    let mut plan = contract::compile(source).unwrap();
    // A change to any platform's schema updates this field in every plan.
    plan.kernel_schema_digest = 0;
    assert_eq!(
        contract::plan_digest(&plan.encode()),
        "497036e6edf2d68e507ca6955f3f18dba0de5ab5bf226a6b97579ca6b9ed0987"
    );
}

#[test]
fn card_inset_requires_a_nonnegative_literal_on_a_grouped_list() {
    for attrs in [
        "column cardInset=8",
        "list cardInset=8",
        r#"list listStyle="plain" cardInset=8"#,
        r#"list listStyle="none" cardInset=8"#,
        r#"list listStyle="inset-grouped" cardInset=-1"#,
        r#"list listStyle="inset-grouped" cardInset="8px""#,
        r#"list listStyle="inset-grouped" cardInset=(on ? 8 : 0)"#,
    ] {
        let error = contract::compile(&app("", attrs)).unwrap_err();
        assert_eq!(error.id, "lower-grouped-list", "{attrs}: {error}");
        assert!(error.message.contains("cardInset"), "{attrs}: {error}");
    }
}
