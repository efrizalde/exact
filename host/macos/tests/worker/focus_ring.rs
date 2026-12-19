use super::{emit_links, select_for_plan, MacosAppConfig};

#[test]
fn only_authored_mac_focus_rings_select_the_override() {
    let config = MacosAppConfig::defaults_for("Focus");
    for (node, expected) in [
        (r#"text "Hello""#, false),
        (r#"text "Hello" outline="none""#, false),
        (r#"view outline="none""#, true),
        (r#"view tabindex=0 outline="none""#, true),
        (r#"input aria-label="Query""#, false),
        (r#"input aria-label="Query" outline="none""#, true),
        (
            r#"button outline-style="none":
      text "Search""#,
            true,
        ),
    ] {
        let plan = contract::compile(&format!("component App:\n  view:\n    {node}\n")).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert_eq!(selected.focus_ring_override, expected, "{node}");
        let (_, swift) = emit_links(&selected);
        assert_eq!(
            swift.contains("SceneFlag.suppressFocusRing"),
            expected,
            "{node}"
        );
        exact_core_link::emit_appkit(&plan, false, false, selected.native_hints, false)
            .unwrap_or_else(|error| panic!("{node}: {error}"));
    }
}

#[test]
fn a_themed_outline_cannot_select_the_mac_focus_ring_override() {
    let config = MacosAppConfig::defaults_for("Focus");
    let plan = contract::compile("component App:\n  view:\n    view outline=\"none\"\n").unwrap();
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
    builder.theme_entry("none", "", "#123456");
    let plan = builder.finish().unwrap();
    let selected = select_for_plan(&plan, &config, true);
    assert!(!selected.focus_ring_override);
    let error = exact_core_link::emit_appkit(&plan, false, false, selected.native_hints, false)
        .unwrap_err();
    assert!(error.contains("value.style.outline_style"), "{error}");
}

#[test]
fn the_mac_focus_ring_override_stays_on_the_declaring_site() {
    let plan = contract::compile(
        r#"component App:
  view:
    column outline="none":
      view tabindex=0
      input aria-label="Title"
      input aria-label="Search" outline-style="none"
      text "Caption" outline="none"
"#,
    )
    .unwrap();
    let overrides = plan
        .nodes
        .iter()
        .map(|node| exact_core_plan::suppress_focus_ring::<{ u32::MAX }>(&plan, &node))
        .collect::<Vec<_>>();
    assert_eq!(overrides, [true, false, false, true, false]);
}
