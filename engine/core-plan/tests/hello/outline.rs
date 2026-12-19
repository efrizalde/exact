use super::{compile, Plan};

fn portable_refusals(plan: &Plan) -> exact_core_plan::Counts {
    exact_core_link::DYNAMIC
        .admit_on(exact_core_plan::AdmissionHost::Portable, plan, |_, _| {})
        .unwrap()
        .missing
}

#[test]
fn plain_text_accepts_only_inert_selection_and_outline_literals() {
    for (name, key) in [
        ("outline-style", "outline_style"),
        ("user-select", "user_select"),
    ] {
        let plan = |node: &str, value: &str| {
            compile(&format!(
                "component App:\n  view:\n    {node} {name}=\"{value}\"\n"
            ))
        };
        let label = plan("text \"Hello\"", "none");
        assert!(portable_refusals(&label).is_empty(), "{name}");
        exact_core_link::admit_ios(&label, false).unwrap();
        for node in [
            "input aria-label=\"Name\"",
            "text \"Hello\" tabindex=0",
            "text \"Hello\" autofocus=true",
        ] {
            let control = plan(node, "none");
            let mac = exact_core_link::DYNAMIC.admit_appkit(&control).unwrap();
            assert_eq!(
                mac.missing.contains_key(&format!("value.style.{key}")),
                name != "outline-style" && node.starts_with("input"),
                "{node} {name}"
            );
            let missing = portable_refusals(&control);
            assert_eq!(missing.get(&format!("value.style.{key}")), Some(&1));
        }
    }
    let computed = compile(
        r#"component App:
  state on = true
  view:
    input aria-label="Field" outline-style=(on ? "none" : "solid")
"#,
    );
    let mac = exact_core_link::DYNAMIC.admit_appkit(&computed).unwrap();
    assert_eq!(mac.missing.get("value.style.outline_style"), Some(&1));
    let dynamic = compile(
        r#"component App:
  state on = true
  view:
    text "Hello" user-select=(on ? "none" : "text")
"#,
    );
    assert_eq!(
        portable_refusals(&dynamic).get("value.style.user_select"),
        Some(&1)
    );
    for value in ["text", "all"] {
        let label = compile(&format!(
            "component App:\n  view:\n    text \"Hello\" user-select=\"{value}\"\n"
        ));
        let missing = portable_refusals(&label);
        assert_eq!(missing.get("value.style.user_select"), Some(&1));
    }
}

#[test]
fn controls_cannot_supply_a_missing_outline_row() {
    let plan = compile("component App:\n  view:\n    text \"Label\" outline=\"none\"\n");
    let mut links = exact_core_link::DYNAMIC;
    links.property_mask |= exact_core_plan::CONTROLS;
    assert!(links.admit(&plan).unwrap().missing.is_empty());
    links.property_mask &= !exact_core_plan::UNREAD_ROWS;
    let missing = links.admit(&plan).unwrap().missing;
    assert_eq!(missing.get("style.outline_style"), Some(&1));
}

#[test]
fn host_controls_cannot_supply_a_missing_regional_outline_row() {
    use exact_core_plan::{keyed_regions_with, regions_with, CONTROLS, IMAGES, UNREAD_ROWS};

    for (arm, missing, linked) in [
        (
            "if true:",
            regions_with::<CONTROLS>(),
            regions_with::<{ CONTROLS | UNREAD_ROWS }>(),
        ),
        (
            "for i in range(2) key=i:",
            keyed_regions_with::<CONTROLS>(),
            keyed_regions_with::<{ CONTROLS | UNREAD_ROWS }>(),
        ),
    ] {
        let plan = compile(&format!(
            "component App:\n  view:\n    column:\n      {arm}\n        view outline=\"none\"\n"
        ));
        let mut links = exact_core_link::DYNAMIC;
        links.property_mask = (links.property_mask & !IMAGES) | CONTROLS;
        links.regions = Some(missing);
        let refusals = links.admit(&plan).unwrap().missing;
        assert_eq!(
            refusals.get("regions.arm-bindings"),
            Some(&1),
            "{arm} {refusals:?}"
        );
        links.regions = Some(linked);
        assert!(links.admit(&plan).unwrap().missing.is_empty(), "{arm}");
    }
}

#[test]
fn controls_cannot_supply_an_outline_presenter() {
    let plan = compile("component App:\n  view:\n    view tabindex=0 outline=\"none\"\n");
    let mut links = exact_core_link::DYNAMIC;
    links.property_mask |= exact_core_plan::CONTROLS;
    let missing = links
        .admit_on(exact_core_plan::AdmissionHost::UIKit, &plan, |_, _| {})
        .unwrap()
        .missing;
    assert_eq!(missing.get("value.style.outline_style"), Some(&1));
    assert!(links.admit_appkit(&plan).unwrap().missing.is_empty());
}

#[test]
fn only_the_hostless_style_snapshot_can_inspect_a_computed_outline() {
    use exact_core_plan::AdmissionHost::{AndroidCanvas, AppKit, Portable, UIKit};
    let plan = compile(
        r#"component App:
  state on = true
  view:
    input aria-label="Title" outline-style=(on ? "none" : "solid")
"#,
    );
    let mut links = exact_core_link::DYNAMIC;
    links.property_mask |= exact_core_plan::CONTROLS;
    let missing = |links: exact_core_plan::Links, host| {
        links.admit_on(host, &plan, |_, _| {}).unwrap().missing
    };
    let key = "value.style.outline_style";
    assert_eq!(missing(links, Portable).get(key), Some(&1));
    let unstyled = |links| {
        exact_core_plan::Links {
            styles: None,
            ..links
        }
        .selection()
    };
    let selection = unstyled(links);
    assert_eq!(
        missing(links.with_orientationlock(true), Portable).get(key),
        Some(&1)
    );
    links.native = Some(&exact_core_plan::native_tables::NativeTables::STYLE_SNAPSHOT);
    assert_eq!(unstyled(links), selection);
    assert!(missing(links, Portable).is_empty());
    for host in [
        UIKit,
        AppKit,
        AndroidCanvas,
        exact_core_plan::AdmissionHost::Gtk,
    ] {
        assert_eq!(missing(links, host).get(key), Some(&1));
    }
    let mut product = links;
    product.product = Some(&exact_core_plan::Product {
        flex: true,
        grid: true,
        buttons: true,
        bound_edges: &[],
    });
    assert_eq!(missing(product, Portable).get(key), Some(&1));
    links.property_mask &= !exact_core_plan::UNREAD_ROWS;
    assert_eq!(
        missing(links, Portable).get("style.outline_style"),
        Some(&1)
    );
}

#[test]
fn a_passive_view_needs_no_outline_presenter() {
    use exact_core_plan::AdmissionHost::{AndroidCanvas, AppKit, Portable, UIKit};
    for element in [
        r#"view outline-style="none""#,
        r#"view role="button" aria-label="Status" outline="none""#,
        r#"column outline="none":
      text "Caption""#,
        r#"column:
      if true:
        for i in range(2) key=i:
          row outline="none":
            text "Caption""#,
    ] {
        let plan = compile(&format!("component App:\n  view:\n    {element}\n"));
        for host in [Portable, UIKit, AndroidCanvas, AppKit] {
            let report = exact_core_link::DYNAMIC
                .admit_on(host, &plan, |_, _| {})
                .unwrap();
            assert!(report.missing.is_empty(), "{element}: {:?}", report.missing);
        }
        exact_core_link::emit_uikit(&plan, false, false, false, false).unwrap();
    }
}

#[test]
fn outline_suppression_requires_a_passive_box_and_a_literal() {
    for node in [
        r#"view tabindex=-1 outline="none""#,
        r#"view autofocus=true outline="none""#,
        r#"view href="/open" outline="none""#,
        r#"view press=mark role="button" aria-label="Mark" outline="none""#,
        r#"view focus=mark outline="none""#,
        r#"button "Mark" outline="none""#,
        r#"scroll height=40 outline="none""#,
        r#"view outline-style="solid""#,
        r#"view outline-style=(on ? "none" : "solid")"#,
    ] {
        let plan = compile(&format!(
            "component App:\n  state on = true\n  action mark:\n    on = false\n  view:\n    {node}\n"
        ));
        let err = exact_core_link::admit_ios(&plan, false).err().unwrap();
        assert!(err.contains("value.style.outline_style"), "{node}: {err}");
    }
}

#[test]
fn a_decoded_outline_cannot_hide_focus_or_theme_bindings() {
    use exact_plan::BindingKind;
    let view = compile("component App:\n  view:\n    view outline=\"none\"\n");
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(view);
    builder.theme_entry("none", "", "#123456");
    let themed = Plan::decode(&builder.finish().unwrap().encode()).unwrap();
    let mut focus = compile("component App:\n  view:\n    view disabled=true outline=\"none\"\n");
    focus
        .bindings
        .to_mut()
        .iter_mut()
        .find(|b| b.kind == BindingKind::Prop)
        .unwrap()
        .id = exact_schema::PropId::Focusable as u16;
    let focus = Plan::decode(&focus.encode()).unwrap();
    for plan in [&focus, &themed] {
        let err = exact_core_link::admit_ios(plan, false).err().unwrap();
        assert!(err.contains("value.style.outline_style"), "{err}");
    }
    let mac = exact_core_link::DYNAMIC.admit_appkit(&themed).unwrap();
    assert_eq!(mac.missing.get("value.style.outline_style"), Some(&1));
}

#[test]
fn repeated_outlines_check_each_value_and_the_whole_site() {
    use exact_plan::{BindingKind, BindingsRange};
    let plan = compile("component App:\n  view:\n    view outline=\"none\" tabindex=0\n");
    let row = |kind| plan.bindings.iter().find(|b| b.kind == kind).unwrap();
    let outline = row(BindingKind::Style);
    let focus = row(BindingKind::Prop);
    let invalid = exact_plan::BindingsRow {
        expr: focus.expr,
        ..outline
    };
    for n in [8, 64] {
        for (last, expected) in [(None, 0), (Some(invalid), 1), (Some(focus), n)] {
            let mut repeated = plan.clone();
            let rows = repeated.bindings.to_mut();
            rows.clear();
            rows.resize(n, outline);
            rows.extend(last);
            repeated.nodes.to_mut()[0].bindings = BindingsRange {
                start: 0,
                len: rows.len() as u32,
            };
            let wire = Plan::decode(&repeated.encode()).unwrap();
            let missing = portable_refusals(&wire);
            let mut wanted = exact_core_plan::Counts::new();
            if expected != 0 {
                wanted.insert("value.style.outline_style".into(), expected);
            }
            assert_eq!(missing, wanted, "{n} outlines followed by {last:?}");
        }
    }
}

#[cfg(not(exact_native))]
#[test]
fn an_unlinked_opt_out_does_not_blame_the_text_filter() {
    use exact_core_plan::{native_tables::NativeTables, StyleColumn, UNREAD_ROWS};
    let mut links = exact_core_link::DYNAMIC.in_column(StyleColumn::Ios);
    links.native = Some(&NativeTables::UIKIT_TEST);
    for (style, value, key, themed) in [
        ("outline-style", "none", "style.outline_style", false),
        ("outline-style", "solid", "style.outline_style", false),
        ("user-select", "none", "style.user_select", false),
        ("user-select", "text", "style.user_select", false),
        ("outline-style", "none", "style.outline_style", true),
    ] {
        let plan = compile(&format!(
            "component App:\n  view:\n    text \"Meal\" {style}=\"{value}\" filter=\"blur(2px)\"\n"
        ));
        let plan = if themed {
            let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
            builder.theme_entry("none", "", "#123456");
            Plan::decode(&builder.finish().unwrap().encode()).unwrap()
        } else {
            plan
        };
        let full = links.admit(&plan).unwrap().missing;
        if themed {
            assert_eq!(full.get("value.style.outline_style"), Some(&1), "{full:?}");
        } else if value == "none" {
            assert!(full.is_empty(), "{style}: {full:?}");
        } else {
            assert_eq!(
                full.get("value.style.filter"),
                Some(&1),
                "{style}: {full:?}"
            );
        }
        let selected = links
            .admit_linked::<true, { !UNREAD_ROWS }>(&plan)
            .unwrap()
            .missing;
        let mut dynamic = links;
        dynamic.property_mask &= !UNREAD_ROWS;
        assert_eq!(dynamic.admit(&plan).unwrap().missing, selected, "{style}");
        assert_eq!(selected.get(key), Some(&1), "{style}: {selected:?}");
        assert_eq!(selected.len(), 1, "{style}: {selected:?}");
    }
}
