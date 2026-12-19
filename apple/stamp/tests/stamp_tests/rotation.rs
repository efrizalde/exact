use super::{
    classify, fs, write_hello_app, ClassifyRequest, DevelopmentHost, HostEnvironment,
    HostPackManifest, SdkTarget, Target, TempDir,
};

#[test]
fn seeded_stamp_uses_uikit_admission_for_diary_styles() {
    let app = TempDir::new().unwrap();
    write_hello_app(
        app.path(),
        serde_json::json!({"app":{"id":"com.example.diary","name":"Diary"}}),
    );
    let source = r#"component App:
  view:
    column rotate="45deg":
      text "Hello" filter="blur(2px)"
      text "Diary entry" user-select="text"
      button "Save" -exact-press-haptic="impact-light"
"#;
    let outlined = source.replace("column rotate", r#"column outline="none" rotate"#);
    let choice = source
        .replace("  view:", "  state turned = false\n  view:")
        .replace(
            r#"rotate="45deg""#,
            r#"rotate=(turned ? "y 45deg" : "none")"#,
        );
    let path = app.path().join("app.contract");
    for sdk in [SdkTarget::Device, SdkTarget::Simulator] {
        let manifest = HostPackManifest::default_for(sdk);
        let req = ClassifyRequest {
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
        for valid in [source, &choice, &outlined] {
            fs::write(&path, valid).unwrap();
            let result = classify(&req).unwrap();
            assert!(result.stampable, "{sdk:?}: {:?}", result.native_reasons);
        }

        for (refused, style) in [
            (
                outlined.replace("column outline", "column tabindex=0 outline"),
                "outline_style",
            ),
            (
                choice.replace("column rotate", r#"column transform-origin="left" rotate"#),
                "transform_origin",
            ),
            (source.replace("blur(2px)", "brightness(2)"), "filter"),
            (
                source.replace(
                    "button \"Save\"",
                    "button \"Save\" -exact-control-size=\"small\"",
                ),
                "-exact-control-size",
            ),
            (
                source.replace("text \"Hello\"", "button \"Hello\""),
                "filter",
            ),
            (
                source.replace("text \"Diary entry\"", "button \"Diary entry\""),
                "user_select",
            ),
        ] {
            fs::write(&path, &refused).unwrap();
            let result = classify(&req).unwrap();
            assert!(!result.stampable, "{sdk:?}: {refused}");
            assert!(
                result
                    .native_reasons
                    .iter()
                    .any(|r| r.detail.contains(style)),
                "{:?}",
                result.native_reasons
            );
        }
    }
}

#[test]
fn seeded_svg_root_refuses_an_axis_from_another_rotation() {
    use exact_apple_stamp::classify::uikit_style_refusals;
    use exact_plan::{builder::PlanBuilder, BindingKind, Plan, Value};
    use exact_schema::StyleId;

    let source = r##"component App:
  state turned = false
  view:
    svg viewBox="0 0 10 10" width="10" height="10" rotate=(turned ? "y 90deg" : "none"):
      path d="M0 0 L10 10" stroke="#000" stroke-width=2
"##;
    let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    let mut builder = PlanBuilder::from_plan(plan);
    let other = builder.constant(&Value::str("x 90deg"));
    let mut plan = builder.finish().unwrap();
    assert!(uikit_style_refusals(&plan).is_empty());
    let axis = plan
        .bindings
        .to_mut()
        .iter_mut()
        .find(|b| b.kind == BindingKind::Style && b.id == StyleId::RotateAxis as u16)
        .unwrap();
    axis.expr = other;
    let decoded = Plan::decode(&plan.encode()).unwrap();
    assert_eq!(
        uikit_style_refusals(&decoded),
        [(0, "rotate"), (0, "rotate_axis")]
    );
}
