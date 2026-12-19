use super::*;

#[test]
fn seeded_unpresented_kinds_block_both_uikit_templates() {
    let app = TempDir::new().unwrap();
    write_hello_app(
        app.path(),
        serde_json::json!({"app":{"id":"org.example.reader","name":"Reader"}}),
    );
    for sdk in [SdkTarget::Device, SdkTarget::Simulator] {
        let manifest = HostPackManifest::default_for(sdk);
        let request = ClassifyRequest {
            app_dir: app.path(),
            overrides: Default::default(),
            sdk,
            host_target: Target::LinuxX64,
            host_env: HostEnvironment::default(),
            development_host: Some(DevelopmentHost {
                manifest: &manifest,
                part_pin: None,
            }),
        };
        for (view, name) in [
            (r#"iframe "data:text/html,Hello" sandbox="""#, "iframe"),
            (r#"input type="checkbox" aria-label="Agree""#, "checkbox"),
        ] {
            fs::write(
                app.path().join("app.contract"),
                format!("component App:\n  view:\n    {view}\n"),
            )
            .unwrap();
            let result = classify(&request).unwrap();
            assert!(!result.stampable && !result.module_link, "{sdk:?} {view}");
            assert!(
                result
                    .native_reasons
                    .iter()
                    .any(|r| r.kind == "uikit_kind_unsupported" && r.detail.contains(name)),
                "{:?}",
                result.native_reasons
            );
        }
    }
}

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
