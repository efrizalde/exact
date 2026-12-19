use crate::selection;

#[test]
fn outline_theme_checks_are_scoped_to_each_plan() {
    let source = r#"component App:
  view:
    column outline="none":
      view outline-style="none"
      text "Caption" outline="none"
"#;
    for name in ["accent", "none", "background"] {
        let mut builder =
            exact_plan::builder::PlanBuilder::from_plan(contract::compile(source).unwrap());
        builder.theme_entry(name, "", "#123456");
        let plan = exact_plan::Plan::decode(&builder.finish().unwrap().encode()).unwrap();
        let per_app = selection::style_refusals(&plan);
        let stamped = exact_apple_stamp::classify::uikit_style_refusals(&plan);
        assert_eq!(stamped, per_app);
        if name == "none" {
            assert_eq!(
                per_app,
                [
                    (0, "outline_style"),
                    (1, "outline_style"),
                    (2, "outline_style")
                ]
            );
        } else {
            assert!(per_app.is_empty(), "{name}: {per_app:?}");
        }
    }
}

#[test]
fn a_passive_outline_needs_no_appearance_presenter() {
    for element in [r#"text "Caption""#, "view"] {
        let plan = |style: &str| {
            contract::compile(&format!(
                "component App:\n  view:\n    {element} outline=\"none\" {style}\n"
            ))
            .unwrap()
        };
        let suppressed = plan("");
        assert!(!selection::native_hints(&suppressed));
        assert!(!selection::appearance(&suppressed));
        assert!(selection::appearance(&plan(
            r##"background-color="#123456""##
        )));
    }
}
