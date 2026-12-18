#[test]
fn uikit_text_fields_admit_only_a_literal_outline_reset() {
    for (node, accepted) in [
        (r#"textarea aria-label="Note" outline="none""#, true),
        (r#"input aria-label="Title" outline="none""#, true),
        (r#"textarea aria-label="Note" outline-style="none""#, true),
        (r#"input aria-label="Title" outline-style="none""#, true),
        (r#"textarea aria-label="Note" outline-style="solid""#, false),
        (r#"input aria-label="Title" outline="2px solid red""#, false),
        (r#"textarea aria-label="Note" outline-style=ring"#, false),
        (r#"input aria-label="Title" user-select="none""#, false),
        (r#"button "Save" outline="none""#, false),
    ] {
        let source = format!("component App:\n  state ring = \"none\"\n  view:\n    {node}\n");
        let plan = contract::compile(&source).unwrap();
        let core = exact_core_link::admit_ios(&plan, false);
        let product = exact_core_link::emit_uikit(&plan, false, false, true, false);
        let refused = exact_apple_stamp::classify::uikit_style_refusals(&plan);
        assert_eq!(core.is_ok(), accepted, "{node}: {core:?}");
        assert_eq!(product.is_ok(), accepted, "{node}: {:?}", product.err());
        assert_eq!(refused.is_empty(), accepted, "{node}: {refused:?}");
        if accepted {
            let android = exact_core_link::DYNAMIC
                .admit_on(
                    exact_core_plan::AdmissionHost::AndroidCanvas,
                    &plan,
                    |_, _| {},
                )
                .unwrap();
            assert_eq!(
                android.missing.get("value.style.outline_style"),
                Some(&1),
                "{node}"
            );
        }
    }
}
