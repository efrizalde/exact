use super::{admit, compile};

#[test]
fn hidden_text_in_a_region_needs_no_controls_or_images() {
    use exact_core_plan::{
        keyed_regions_with, CONTROLS, HIDDEN_TEXT, IMAGES, KEYED_REGIONS, REGIONS,
    };

    let plan = compile(
        r#"component App:
  view:
    scroll height=48:
      for i in range(2) key=i:
        text "Reserved" visibility="hidden"
"#,
    );
    for controls in [0, CONTROLS] {
        let mut links = exact_core_link::DYNAMIC;
        links.property_mask = (links.property_mask & !IMAGES) | controls;
        assert!(links.admit(&plan).unwrap().missing.is_empty());
        for (regions, reason) in [
            (None, "regions.unlinked"),
            (Some(REGIONS), "regions.kept-unlinked"),
            (Some(keyed_regions_with::<0>()), "regions.arm-bindings"),
            (
                Some(keyed_regions_with::<CONTROLS>()),
                "regions.arm-bindings",
            ),
        ] {
            links.regions = regions;
            let missing = links.admit(&plan).unwrap().missing;
            assert_eq!(
                missing.get(reason),
                Some(&1),
                "{controls} {reason}: {missing:?}"
            );
        }
        links.regions = Some(KEYED_REGIONS);
        assert!(links.admit(&plan).unwrap().missing.is_empty());
        links.property_mask &= !HIDDEN_TEXT;
        assert_eq!(
            links.admit(&plan).unwrap().missing.get("style.visibility"),
            Some(&1)
        );
    }
}

#[test]
fn host_controls_cannot_supply_a_missing_visibility_projection() {
    let plan = compile("component App:\n  view:\n    text \"Space\" visibility=\"hidden\"\n");
    let mut links = exact_core_link::DYNAMIC;
    links.property_mask |= exact_core_plan::CONTROLS;
    assert!(links.admit(&plan).unwrap().missing.is_empty());
    links.property_mask &= !exact_core_plan::HIDDEN_TEXT;
    let missing = links.admit(&plan).unwrap().missing;
    assert_eq!(missing.get("style.visibility"), Some(&1));
}

#[test]
fn hidden_text_requires_a_noninteractive_leaf_and_a_literal() {
    let label = |node: &str| compile(&format!("component App:\n  view:\n    {node}\n"));
    let plan = label(r#"text "Hello" visibility="hidden""#);
    assert_eq!(admit(&plan).unwrap().missing, Default::default());
    exact_core_link::admit_ios(&plan, false).unwrap();
    assert!(
        exact_core_link::translate(&plan, exact_core::layout_seam::Constraints::new(640, 640))
            .unwrap_err()
            .contains("scene projection")
    );
    for node in [
        r#"view visibility="hidden""#,
        r#"text "Hello" role="status" visibility="hidden""#,
        r#"text "Parent":
      if true:
        text "Inline" visibility="hidden""#,
        r#"text "Parent" visibility="hidden":
      text "Child""#,
        r#"text "Hello" tabindex=0 visibility="hidden""#,
        r#"text "Hello" visibility="collapse""#,
        r#"text "Hello" visibility="visible""#,
        r#"scroll height=48:
      text "Focusable" tabindex=0 visibility="hidden""#,
        r#"scroll height=48:
      text "Parent":
        text "Inline" visibility="hidden""#,
        r#"list height=48:
      text "Cell" visibility="hidden""#,
    ] {
        let missing = admit(&label(node)).unwrap().missing;
        assert_eq!(missing.get("value.style.visibility"), Some(&1), "{node}");
    }
    for node in [
        r#"scroll height=48:
      text "Reserved" visibility="hidden""#,
        r#"scroll height=48:
      if true:
        for i in range(2) key=i:
          text `Reserved ${i}` visibility="hidden" height=24"#,
        r#"column:
      if true:
        text "Hello" visibility="hidden""#,
        r#"column:
      if true:
        text "First"
      view:
        text "Hello" visibility="hidden"
      if true:
        text "Last""#,
    ] {
        let plan = label(node);
        assert!(admit(&plan).unwrap().missing.is_empty(), "{node}");
        exact_core_link::admit_ios(&plan, false).unwrap();
    }
    let computed = compile(
        r#"component App:
  state hide = true
  view:
    text "Hello" visibility=(hide ? "hidden" : "visible")
"#,
    );
    let missing = admit(&computed).unwrap().missing;
    assert_eq!(missing.get("value.style.visibility"), Some(&1));
}
