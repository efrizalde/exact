//! Build-time Tier-1 vs. Tier-2 per-feature predicate tests (`LLP 1186.003` D1, `P9`, `P18`, `W1`).
use crate::selection::{
    format_tier2_promotion_diagnostic, needs_tier2_text, style_refusals, style_refusals_for_tier,
    tier2_text_promotions, Tier2Promotion,
};

#[test]
fn uikit_reveals_a_named_element_without_a_field_or_virtual_list() {
    let source = r#"component App:
  state count = 0
  action jump:
    count = count + 1
    scrollIntoView("target", block="center")
  view:
    column:
      button press=jump:
        text "Jump"
      scroll height=120:
        column:
          view height=360
          text "Target" id="target"
"#;
    let plain = source.replace("    scrollIntoView(\"target\", block=\"center\")\n", "");
    let spaced = source
        .replace("height=120", "height=120 scroll-padding-top=\"10%\"")
        .replace("id=\"target\"", "id=\"target\" scroll-margin-bottom=4");
    let relative = source
        .replace(
            "scrollIntoView(\"target\", block=\"center\")",
            "scrollBy(\"port\", 0, -20.5)",
        )
        .replace("scroll height=120", "scroll id=\"port\" height=120");
    for (src, selected) in [
        (source, true),
        (&spaced, true),
        (&relative, true),
        (&plain, false),
    ] {
        let plan = contract::compile(src).unwrap();
        exact_core_link::admit_ios(&plan, false).unwrap();
        assert!(
            style_refusals(&plan).is_empty(),
            "{:?}",
            style_refusals(&plan)
        );
        assert!(exact_apple_stamp::classify::uikit_style_refusals(&plan).is_empty());
        let product = exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
        let mask: u32 = product
            .split_once("property_mask: ")
            .unwrap()
            .1
            .split(',')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(mask & exact_core_plan::HOST_COMMANDS != 0, selected);
        assert_eq!(exact_core_link::plan_uses_element_scroll(&plan), selected);
        assert!(!exact_core_link::plan_uses_field_commands(&plan));
    }
}

#[test]
fn tier1_apps_stay_on_tier1_and_balance_promotes_with_node_and_property() {
    for app in ["hello", "notes", "caltrain"] {
        let plan = contract::compile_path(&crate::root().join(format!("apps/{app}/app.contract")))
            .unwrap();
        assert!(
            tier2_text_promotions(&plan).is_empty(),
            "{app} must stay on Tier 1 (0 B exact-text)"
        );
        assert!(!needs_tier2_text(&plan), "{app}");
    }

    // Static `text-wrap="auto"` stays on Tier 1.
    let auto_plan =
        contract::compile("component App\n  view\n    text \"Auto\" text-wrap=\"auto\"\n").unwrap();
    assert!(tier2_text_promotions(&auto_plan).is_empty());

    // `text-wrap="balance"` promotes to Tier 2 and names the exact node and property.
    let balance_plan = contract::compile(
        "component App\n  view\n    column\n      text \"Heading\" text-wrap=\"balance\" font-family=\"ui-serif\"\n",
    )
    .unwrap();
    let promotions = tier2_text_promotions(&balance_plan);
    assert_eq!(
        promotions,
        vec![Tier2Promotion {
            node: 1,
            property: "text_wrap_style",
            reason: "CSS text-wrap: balance",
        }]
    );
    let diag = format_tier2_promotion_diagnostic(&promotions);
    assert!(
        diag.contains("text_wrap_style") && diag.contains("plan node 1"),
        "{diag}"
    );
    assert!(
        style_refusals_for_tier(&balance_plan, true).is_empty(),
        "Tier 2 must admit text_wrap_style and font_family"
    );
    assert!(
        style_refusals(&balance_plan)
            .iter()
            .any(|(_, name)| *name == "text_wrap_style"),
        "Tier 1 must continue refusing text_wrap_style"
    );
    assert!(
        !style_refusals(&balance_plan)
            .iter()
            .any(|(_, name)| *name == "font_family"),
        "Tier 1 must admit font_family directly without requiring a Tier-2 trigger"
    );
}

#[test]
fn ordinary_scale_selects_the_box_presenter_only_when_it_can_change_the_view() {
    for (styles, selects, policies) in [
        ("", false, 0),
        ("scale=1", false, 0),
        ("scale=0", true, 0),
        (r#"scale=1 corner-shape="-exact-continuous""#, true, 1),
        ("scale=zoom", true, 0),
        (
            r#"gesture="detents(translate, 0, 200)" scale=zoom"#,
            false,
            0,
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  state zoom = 2\n  view\n    column {styles}\n      text \"Box\"\n"
        ))
        .unwrap();
        assert!(style_refusals(&plan).is_empty(), "{styles}");
        assert_eq!(
            crate::selection::uses_box_transforms(&plan),
            selects,
            "{styles}"
        );
        assert_eq!(
            exact_core_plan::presentation::resolve(&plan).len(),
            policies,
            "{styles}"
        );
        if styles == "scale=zoom" {
            let links = exact_core_link::emit_native(&plan, true, false, true, false).unwrap();
            assert!(links.contains("native: None"), "{links}");
            assert!(
                crate::selection::style_refusals_for_product(&plan, false, true)
                    .iter()
                    .any(|(_, name)| *name == "scale")
            );
        }
    }
}

#[test]
fn textarea_fixed_overflow_wrap_is_admitted_on_uikit() {
    let plan = contract::compile(
        "component App:\n  view:\n    textarea value=\"Hello\" aria-label=\"Body\"\n",
    )
    .unwrap();
    let refused = style_refusals(&plan);
    assert!(
        !refused.iter().any(|r| r.1 == "overflow_wrap"),
        "textarea fixed overflow_wrap should be admitted: {refused:?}"
    );
}

#[test]
fn tier2_predicate_covers_justify_and_inline_box_edges() {
    let justify =
        contract::compile("component App\n  view\n    text \"Prose\" text-align=\"justify\"\n")
            .unwrap();
    let p = tier2_text_promotions(&justify);
    assert!(
        p.iter().any(|r| r.property == "text_align"),
        "expected justify promotion, got {p:?}"
    );

    let tier2_app =
        contract::compile_path(&crate::root().join("apps/tier2-text/app.contract")).unwrap();
    assert!(needs_tier2_text(&tier2_app));
}

#[test]
fn apps_shop_auto_promotes_to_tier2_without_stress_lab_while_hello_and_notes_stay_tier1() {
    use crate::build::core_product_tier2_plan_check;

    let shop_plan = contract::compile_path(&crate::root().join("apps/shop/app.contract")).unwrap();
    let promotions = tier2_text_promotions(&shop_plan);
    assert!(
        !promotions.is_empty(),
        "apps/shop must auto-promote to Tier 2 via text-wrap=balance"
    );
    assert!(
        promotions.iter().all(|p| p.property == "text_wrap_style"),
        "apps/shop promotions should be text_wrap_style: {promotions:?}"
    );
    assert!(needs_tier2_text(&shop_plan));
    let refusals = style_refusals_for_tier(&shop_plan, true);
    assert!(
        refusals.is_empty(),
        "Tier 2 must admit all apps/shop styles, got {refusals:?}"
    );

    let (is_tier2, stress_lab, uses_vectors_tier2_headers, links_swift, swift_sources) =
        core_product_tier2_plan_check(&shop_plan);
    assert!(is_tier2, "apps/shop must promote Selected to Own::Tier2");
    assert!(
        !stress_lab,
        "auto-promoted apps/shop must keep stress_lab == false"
    );
    assert!(
        uses_vectors_tier2_headers,
        "apps/shop (vectors + images + Tier-2) must select TIER2_VECTORS_HEADERS"
    );
    assert!(
        links_swift.contains("GlyphTextView.self"),
        "apps/shop Links.swift must include GlyphTextView"
    );
    let glyphs = [
        "apple/swift/GlyphTextView.swift",
        "apple/selection/GlyphLayout.swift",
    ];
    for file in glyphs {
        assert!(
            swift_sources.iter().any(|p| p.ends_with(file)),
            "shop needs {file}"
        );
    }
    assert!(
        !swift_sources
            .iter()
            .any(|p| p.ends_with("Tier2StressLab.swift")),
        "apps/shop sources must omit Tier2StressLab.swift"
    );
    assert!(
        !links_swift.contains("Tier2StressLabView"),
        "apps/shop Links.swift must omit Tier2StressLabView"
    );

    for app in ["hello", "notes"] {
        let plan = contract::compile_path(&crate::root().join(format!("apps/{app}/app.contract")))
            .unwrap();
        assert!(
            !needs_tier2_text(&plan),
            "{app} must stay Tier-1 (0 B exact-text)"
        );
        let (tier2, stress, _, links, sources) = core_product_tier2_plan_check(&plan);
        assert!(!tier2 && !stress, "{app} must stay Tier-1");
        assert!(
            !links.contains("GlyphTextView"),
            "{app} Links.swift must not mention GlyphTextView"
        );
        for file in glyphs.into_iter().chain(["Tier2StressLab.swift"]) {
            assert!(
                !sources.iter().any(|p| p.ends_with(file)),
                "{app} links {file}"
            );
        }
    }
}

#[test]
fn seeded_tier2_predicate_refuses_dropped_balance_promotion() {
    let plan =
        contract::compile("component App\n  view\n    text \"Balanced\" text-wrap=\"balance\"\n")
            .unwrap();
    let real = tier2_text_promotions(&plan);
    assert!(!real.is_empty());
    // Seeded mutant: filtering out `text_wrap_style` must drop promotion so our
    // check refuses the mutant.
    let seeded: Vec<_> = real
        .into_iter()
        .filter(|p| p.property != "text_wrap_style")
        .collect();
    assert!(
        seeded.is_empty(),
        "seeded predicate without text_wrap_style must fail to promote"
    );
}

#[test]
#[ignore = "requires macOS Xcode + iOS Simulator SDK; builds auto-promoted apps/tier2-text .app"]
fn auto_promoted_tier2_builds_without_stress_lab() {
    let sim = crate::build::Options {
        simulator: true,
        development: false,
        reference: false,
    };
    let product = crate::build::build_app_core(sim, "tier2-text")
        .expect("auto-promoted build_app_core(tier2-text) must succeed");
    let bin = std::fs::read(&product.executable).expect("read binary");
    assert!(
        bin.windows(b"GlyphTextView".len())
            .any(|w| w == b"GlyphTextView"),
        "auto-promoted Tier-2 binary must link GlyphTextView"
    );
    assert!(
        !bin.windows(b"Tier2StressLabView".len())
            .any(|w| w == b"Tier2StressLabView"),
        "auto-promoted shipping Tier-2 binary must omit Tier2StressLabView"
    );
    println!(
        "AUTO_PROMOTE_APP={} ID={} ({} bytes)",
        product.bundle.display(),
        product.identifier,
        bin.len()
    );
}

#[test]
fn select_is_admitted_and_unpresented_form_controls_are_refused_at_build_time() {
    let select_plan = contract::compile(
        "component App:\n  state sort = \"a\"\n  action setSort(v: string):\n    sort = v\n  view:\n    select value=sort change=setSort aria-label=\"Sort\":\n      option \"A\" value=\"a\"\n      option \"B\" value=\"b\"\n",
    )
    .unwrap();
    use crate::selection::{kind_refusals, native};
    assert!(native(&select_plan, "Select"));
    assert!(!native(&select_plan, "Button"));
    assert!(exact_core_link::plan_uses_select(&select_plan));
    assert!(kind_refusals(&select_plan, false).is_empty());

    let checkbox_plan = contract::compile(
        "component App:\n  state on = false\n  action toggle(v: bool):\n    on = v\n  view:\n    input type=\"checkbox\" checked=on change=toggle aria-label=\"Agree\"\n",
    )
    .unwrap();
    assert!(native(&checkbox_plan, "Checkbox"));
    assert!(!native(&checkbox_plan, "Button"));
    let refusals = kind_refusals(&checkbox_plan, false);
    assert!(
        refusals.iter().any(|r| r.description.contains("Checkbox")),
        "unpresented Checkbox must fail closed at build time (P13): {refusals:?}"
    );
}

#[test]
fn only_a_plan_with_a_switch_links_the_native_switch() {
    use crate::selection::{kind_refusals, native, switch_control};
    let plan = contract::compile(
        "component App:\n  state on = false\n  action toggle(v: bool):\n    on = v\n  view:\n    input type=\"checkbox\" switch checked=on change=toggle aria-label=\"Wi-Fi\"\n",
    )
    .unwrap();
    assert!(native(&plan, "Switch") && !native(&plan, "Checkbox"));
    assert!(kind_refusals(&plan, false).is_empty());
    assert!(switch_control(&plan, false, false));
    assert!(!switch_control(&plan, true, false));
    let hello = contract::compile_path(&crate::root().join("apps/hello/app.contract")).unwrap();
    assert!(!switch_control(&hello, false, false));
    assert!(switch_control(&hello, false, true));
}

#[test]
fn written_break_word_uses_the_same_native_wrap_as_a_standard_row() {
    for (body, supported) in [
        (r#"text "Long word" overflow-wrap="break-word""#, true),
        (r#"text "Long word" overflow-wrap="normal""#, false),
        (r#"text "Long word" overflow-wrap="anywhere""#, false),
        (
            r#"text "Long word" overflow-wrap=(wrap ? "break-word" : "anywhere")"#,
            false,
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state wrap = true\n  view:\n    {body}\n"
        ))
        .unwrap();
        assert_eq!(style_refusals(&plan).is_empty(), supported, "{body}");
        assert_eq!(
            exact_apple_stamp::classify::uikit_style_refusals(&plan).is_empty(),
            supported,
            "{body}"
        );
        if supported {
            assert!(!needs_tier2_text(&plan));
        }
    }
}

#[test]
fn grouped_row_uses_native_paragraph_and_cleared_shape() {
    let source = r#"component App:
  view:
    column width="100%" height="100%":
      list listStyle="inset-grouped" flex=1 min-height=0:
        section:
          link href="/landmarks" display="flex" align-items="center" gap=12 min-height=52:
            image "symbol:sf/building.columns"
            text "Landmarks"
            image "symbol:forward-chevron"
"#;
    let plan = contract::compile(source).unwrap();
    assert_eq!(style_refusals(&plan), vec![]);
    assert_eq!(
        exact_apple_stamp::classify::uikit_style_refusals(&plan),
        vec![]
    );
    assert!(crate::selection::typography(&plan));
    assert!(crate::selection::requires_label_breaks(&plan));
    assert!(!needs_tier2_text(&plan));
    let mixed = contract::compile(&format!(
        "{source}      text \"No Results\" overflow-wrap=\"anywhere\"\n"
    ))
    .unwrap();
    assert!(needs_tier2_text(&mixed));
    assert_eq!(style_refusals_for_tier(&mixed, true), vec![]);
    let switching = source
        .replace("  view:", "  state wide = false\n  view:")
        .replace(
            "text \"Landmarks\"",
            r#"text "Landmarks" overflow-wrap=(wide ? "anywhere" : "normal")"#,
        );
    for source in [
        format!("{switching}      text \"Elsewhere\" overflow-wrap=\"anywhere\"\n"),
        source.replace(
            "text \"Landmarks\"",
            "text \"Landmarks\" overflow-wrap=\"anywhere\"",
        ),
        source.replace("column width", "column text-wrap-style=\"balance\" width"),
    ] {
        let conflict = contract::compile(&source).unwrap();
        assert!(needs_tier2_text(&conflict));
        assert_eq!(
            style_refusals_for_tier(&conflict, true),
            vec![(4, "hyphens")]
        );
    }
    let plain = contract::compile("component App:\n  view:\n    text \"Landmarks\"\n").unwrap();
    assert!(!crate::selection::requires_label_breaks(&plain));
    assert!(!crate::selection::typography(&plain));

    for (style, missing) in [
        ("corner-shape=\"bevel\"", "corner_shape"),
        ("overflow-wrap=\"anywhere\"", "overflow_wrap"),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    text \"Long word\" {style}\n"
        ))
        .unwrap();
        assert_eq!(style_refusals(&plan), [(0, missing)], "{style}");
        assert_eq!(
            exact_apple_stamp::classify::uikit_style_refusals(&plan),
            [(0, missing)],
            "{style}"
        );
    }
}

#[test]
fn authored_hyphens_use_native_label_breaks() {
    use exact_apple_stamp::classify::uikit_style_refusals;
    let compile =
        |body: &str| contract::compile(&format!("component App:\n  view:\n    {body}\n")).unwrap();
    for label in [
        r#"text "Welcome" hyphens="auto""#,
        "text \"in\u{ad}side\" hyphens=\"none\" overflow-wrap=\"break-word\"",
    ] {
        let plan = compile(label);
        assert_eq!(style_refusals(&plan), [], "{label}");
        assert_eq!(uikit_style_refusals(&plan), [], "{label}");
        assert!(crate::selection::requires_label_breaks(&plan));
        assert!(crate::selection::typography(&plan));
        assert!(!needs_tier2_text(&plan));

        let mixed = compile(&format!(
            "column:\n      {label}\n      text \"Elsewhere\" overflow-wrap=\"anywhere\""
        ));
        assert!(needs_tier2_text(&mixed));
        assert!(style_refusals_for_tier(&mixed, true).is_empty());

        let conflict = compile(&format!("{label} text-wrap-style=\"balance\""));
        assert!(needs_tier2_text(&conflict));
        assert_eq!(style_refusals_for_tier(&conflict, true), [(0, "hyphens")]);
    }

    for body in [
        "text hyphens=\"auto\":\n      text \"Pumpernickel\"",
        r#"text "Pumpernickel" hyphens="auto" user-select="text""#,
    ] {
        let plan = compile(body);
        assert_eq!(style_refusals(&plan), [], "{body}");
        assert_eq!(uikit_style_refusals(&plan), [], "{body}");
    }
}

#[test]
fn automatic_hyphenation_requires_a_literal_on_the_paragraph_owner() {
    for (body, site) in [
        (r#"column hyphens="auto""#, 0),
        (r#"text "Word" hyphens=(wrap ? "auto" : "none")"#, 0),
        ("text:\n      text \"Word\" hyphens=\"auto\"", 1),
        ("button:\n      text \"Word\" hyphens=\"auto\"", 1),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state wrap = true\n  view:\n    {body}\n"
        ))
        .unwrap();
        assert_eq!(style_refusals(&plan), [(site, "hyphens")], "{body}");
        assert_eq!(
            exact_apple_stamp::classify::uikit_style_refusals(&plan),
            [(site, "hyphens")],
            "{body}"
        );
    }
}

#[test]
fn a_sheet_binds_its_ancestor_and_preserves_each_transition() {
    let source = r#"component App:
  state h = 200
  action release(height: number, velocity: number):
    h = height
  view:
    column id="sheet" height=h transition="height 250ms ease-out" corner-shape="-exact-continuous":
      column:
        column heightDragFor="sheet" heightrelease=release touch-action="pan-x"
"#;
    let plan = contract::compile(source).unwrap();
    assert!(style_refusals(&plan).is_empty());
    assert!(exact_apple_stamp::gesture::needs_gesture_bridge(&plan));
    let rows = exact_core_plan::presentation::resolve(&plan);
    let [(0, target), (2, handle)] = rows.as_ref() else {
        panic!("unexpected sheet policies: {rows:?}");
    };
    assert!(target.target && target.continuous);
    assert_eq!((target.transitions, target.timing[3].duration), (8, 0.25));
    assert_eq!((handle.depth, handle.touch), (2, 2));
    let delayed = contract::compile(&source.replace("ease-out", "ease-out 200ms")).unwrap();
    assert!(style_refusals(&delayed).is_empty());
    let delayed = exact_core_plan::presentation::resolve(&delayed);
    assert_eq!(delayed[0].1.timing[3].delay, 0.2);
    let mixed = contract::compile(&source.replace(
        "height 250ms ease-out",
        "height -exact-spring(300, 30, 1), opacity 100ms linear 200ms, translate 350ms ease-in -50ms, scale 1s ease-out, background-color 1s, background-color 350ms ease",
    )).unwrap();
    assert!(style_refusals(&mixed).is_empty());
    let row = exact_core_plan::presentation::resolve(&mixed)[0].1;
    assert_eq!(row.transitions, 15 | 64);
    assert_eq!((row.background.duration, row.background.curve), (0.35, 1));
    let [scale, opacity, translate, height] = row.timing;
    assert_eq!((scale.duration, scale.curve), (1., 3));
    assert_eq!(
        (opacity.duration, opacity.delay, opacity.curve),
        (0.1, 0.2, 0)
    );
    assert_eq!(
        (translate.duration, translate.delay, translate.curve),
        (0.35, -0.05, 2)
    );
    assert_eq!(
        (height.curve, height.stiffness, height.damping, height.mass),
        (5, 300., 30., 1.)
    );
    assert!(height.duration > 0. && height.duration <= 10.);
    let rotation =
        contract::compile(&source.replace("height 250ms ease-out", "rotate 300ms")).unwrap();
    assert!(style_refusals(&rotation).is_empty());
    let unsupported =
        contract::compile(&source.replace("height 250ms ease-out", "color 300ms")).unwrap();
    assert_eq!(style_refusals(&unsupported), vec![(0, "transition")]);
}

#[test]
fn transition_gates_are_baked_per_binding_on_apple_hosts() {
    let plan = contract::compile(r#"component App:
  state dragging = false
  view:
    column:
      view transition="none"
      view transition="opacity 100ms linear"
      view opacity=(dragging ? 0.7 : 1) transition=(dragging ? "none" : "opacity 100ms linear") -exact-layout-transition=(dragging ? "none" : "120ms ease")
"#).unwrap();
    assert!(style_refusals(&plan).is_empty());
    assert!(exact_apple_stamp::classify::uikit_style_refusals(&plan).is_empty());
    crate::admit::ios_links(&plan, false, false, true, true).unwrap();
    for emitted in [
        exact_core_link::emit_uikit(&plan, false, false, true, true).unwrap(),
        exact_core_link::emit_appkit(&plan, false, false, true, true).unwrap(),
    ] {
        for gate in ["skip_transition(false)", "skip_transition(true)"] {
            assert!(emitted.contains(gate), "missing {gate}");
        }
    }
    assert!(exact_core_link::emit_native(&plan, false, false, true, true).is_err());
}

#[test]
fn layout_transition_keeps_its_own_curve_and_uses_the_final_matching_declaration() {
    let source = r#"component App:
  view:
    column transition="opacity 120ms linear" -exact-layout-transition="1s ease, 400ms cubic-bezier(0.22, 1, 0.36, 1) 45ms":
      view -exact-layout-transition="none"
      view -exact-layout-transition="opacity 2s ease"
"#;
    let plan = contract::compile(source).unwrap();
    assert_eq!(style_refusals(&plan), vec![]);
    exact_core_link::admit_ios(&plan, false).unwrap();
    crate::admit::ios_links(&plan, false, false, true, true).unwrap();
    assert!(exact_core_link::emit_native(&plan, false, false, true, true).is_err());
    assert!(exact_core_link::emit(&plan).is_err());
    let mac = exact_core_link::emit_appkit(&plan, false, false, true, true).unwrap();
    assert!(mac.contains("skip_transition(true)"));
    let rows = exact_core_plan::presentation::resolve(&plan);
    let [(0, row)] = rows.as_ref() else {
        panic!("only the mounted box should carry a layout transition: {rows:?}");
    };
    assert_eq!(row.transitions, 2 | 16);
    assert_eq!(row.timing[1].duration, 0.12);
    let t = row.layout;
    assert_eq!((t.duration, t.curve, t.delay), (0.4, 6, 0.045));
    assert_eq!([t.x1, t.y1, t.x2, t.y2], [0.22, 1.0, 0.36, 1.0]);
}

#[test]
fn layout_transition_rejects_competing_lists_and_stepped_values() {
    for value in [
        r#""400ms steps(2, end)""#,
        r#"(slow ? "1s ease" : "200ms linear")"#,
    ] {
        let source = format!(
            "component App:\n  state slow = true\n  view:\n    view -exact-layout-transition={value}\n"
        );
        let plan = contract::compile(&source).unwrap();
        assert_eq!(style_refusals(&plan), vec![(0, "layout_transition")]);
        assert!(exact_core_link::emit_appkit(&plan, false, false, true, true).is_err());
    }
}

#[test]
fn uikit_carries_literal_rotation_and_rejects_unresolved_angles() {
    use exact_core_plan::{presentation, AdmissionHost};
    let plan = contract::compile(
        r#"component App:
  view:
    column:
      text "a" rotate="-45deg"
      text "b" rotate="1 2 3 0.25turn"
      text "c" rotate="none"
      text "d" rotate="0.25turn 1 2 3"
"#,
    )
    .unwrap();
    assert!(crate::selection::uses_box_transforms(&plan));
    assert!(presentation::resolve(&plan).is_empty());
    assert_eq!(
        exact_core_plan::native_tables::selection_for_native(&plan, true),
        0
    );
    assert!(style_refusals(&plan).is_empty());
    let links = exact_core_link::DYNAMIC;
    assert!(exact_core_link::admit_ios(&plan, false).is_ok());
    assert!(exact_core_link::emit_uikit(&plan, false, false, true, false).is_ok());
    let portable = links
        .admit_on(AdmissionHost::Portable, &plan, |_, _| {})
        .unwrap();
    assert!(portable.missing.contains_key("style.rotate"));
    let mac = links
        .admit_on(AdmissionHost::AppKit, &plan, |_, _| {})
        .unwrap();
    assert!(!mac.missing.contains_key("style.rotate"));
    assert!(mac.missing.contains_key("value.style.rotate_axis"));
    let gesture = |rotate| {
        contract::compile(&format!(
            "component App:\n  view:\n    view gesture=\"pan\" rotate=\"{rotate}\"\n"
        ))
        .unwrap()
    };
    let planar = gesture("0 0 -1 30deg");
    assert!(style_refusals(&planar).is_empty());
    assert!(exact_core_link::admit_ios(&planar, false).is_ok());
    assert!(exact_core_link::emit_appkit(&planar, false, false, true, true).is_ok());
    assert_eq!(
        planar
            .bindings
            .iter()
            .find_map(|b| presentation::planar_rotation(&planar, &b)),
        Some(-30.)
    );
    assert_eq!(
        style_refusals(&gesture("y 30deg")),
        vec![(0, "rotate"), (0, "rotate_axis")]
    );
    let bound = contract::compile(
        "component App:\n  state angle = \"45deg\"\n  view:\n    text \"a\" rotate=angle\n",
    )
    .unwrap();
    assert!(!style_refusals(&bound).is_empty());
    assert!(exact_core_link::admit_ios(&bound, false).is_err());
}

#[test]
fn uikit_rotation_checks_every_axis_against_the_selected_presenter() {
    for (gesture, angle, transform, accepted) in [
        ("", "x 40deg", true, true),
        (r#"gesture="pan""#, "x 40deg", false, false),
        (r#"gesture="pan""#, "none", false, true),
        ("gesture=spec", "x 40deg", true, false),
        ("gesture=spec", "none", true, true),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state tilted = false
  state spec: string? = none
  view:
    view {gesture} rotate=(tilted ? "{angle}" : "0 0 -1 30deg")
"#
        ))
        .unwrap();
        assert_eq!(crate::selection::uses_box_transforms(&plan), transform);
        let expected = if accepted {
            vec![]
        } else {
            vec![(0, "rotate"), (0, "rotate_axis")]
        };
        assert_eq!(style_refusals(&plan), expected);
        assert_eq!(
            exact_apple_stamp::classify::uikit_style_refusals(&plan),
            expected
        );
        assert_eq!(
            crate::admit::ios_links(&plan, false, false, true, false).is_ok(),
            accepted
        );
    }
}

#[test]
fn uikit_reserves_geometry_when_a_dataset_can_publish_a_gesture() {
    use exact_plan::{BindingKind, Plan, Value};
    let plan = contract::compile(
        r#"component App:
  state raw = "{}"
  state x = 0
  action shift(dx: number, dy: number):
    x = x + dx
  view:
    view gesture="pan" pan=shift -exact-layout-transition="120ms ease"
"#,
    )
    .unwrap();
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
    let empty = builder.constant(&Value::str("{}"));
    let mut asm = exact_plan::asm::Asm::new();
    asm.load_slot(exact_plan::SlotsId(0));
    let open = builder.code(asm);
    let mut plan = builder.finish().unwrap();
    let dataset = plan
        .bindings
        .iter()
        .position(|b| b.kind == BindingKind::Prop && b.id == exact_schema::PropId::Dataset as u16)
        .unwrap();
    for (name, expr, possible) in [
        ("empty", empty, false),
        ("fixed", plan.bindings.get(dataset).unwrap().expr, true),
        ("open", open, true),
    ] {
        plan.bindings.to_mut()[dataset].expr = expr;
        let wire = Plan::decode(&plan.encode()).unwrap();
        assert_eq!(
            exact_apple_stamp::gesture::needs_gesture_bridge(&wire),
            possible
        );
        let stamp = exact_apple_stamp::classify::uikit_style_refusals(&wire);
        let tool = style_refusals(&wire);
        let expected = if possible {
            (
                vec![(0, "layout_transition")],
                vec![(0, "layout_transition"), (0, "pan")],
            )
        } else {
            (vec![], vec![])
        };
        assert_eq!((stamp, tool), expected, "{name}");
    }
}

#[test]
fn uikit_requires_an_unambiguous_owner_for_a_scale_origin() {
    use exact_plan::{BindingKind, Plan};
    let source = r#"component App:
  state raw = "{}"
  view:
    view gesture="pan" transform-origin="left" scale=2
"#;
    let mut plan = contract::compile(source).unwrap();
    let is_data = |b: &exact_plan::BindingsRow| {
        b.kind == BindingKind::Prop && b.id == exact_schema::PropId::Dataset as u16
    };
    let data = plan.bindings.iter().find(is_data).unwrap();
    plan.bindings.to_mut().push(data);
    plan.nodes.to_mut()[0].bindings.len += 1;
    let duplicate = Plan::decode(&plan.encode()).unwrap();
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
    let mut asm = exact_plan::asm::Asm::new();
    asm.load_slot(exact_plan::SlotsId(0));
    let expr = builder.code(asm);
    let mut plan = builder.finish().unwrap();
    plan.nodes.to_mut()[0].bindings.len -= 1;
    plan.bindings
        .to_mut()
        .iter_mut()
        .find(|b| is_data(b))
        .unwrap()
        .expr = expr;
    let open = Plan::decode(&plan.encode()).unwrap();
    for plan in [duplicate, open] {
        assert!(exact_apple_stamp::gesture::needs_gesture_bridge(&plan));
        let expected = vec![(0, "transform_origin")];
        assert_eq!(style_refusals(&plan), expected);
        assert_eq!(
            exact_apple_stamp::classify::uikit_style_refusals(&plan),
            expected
        );
        assert!(exact_core_link::admit_ios(&plan, false).is_err());
    }
}

#[test]
fn uikit_scale_and_rotation_keep_the_box_only_for_an_optional_gesture() {
    for (spec, needs_box) in [
        ("fixed", false),
        ("alias", false),
        (r#"(idle ? "pan" : "tap")"#, false),
        (r#"(idle ? fixed : "tap")"#, false),
        ("optional", true),
        (r#"(idle ? some("pan") : none)"#, true),
        (r#"(idle ? optional : some("pan"))"#, true),
    ] {
        for style in ["scale=2", r#"rotate="30deg""#] {
            let plan = contract::compile(&format!(
                r#"component App:
  state idle = false
  state fixed = "pan"
  state optional: string? = none
  derive alias = fixed
  view:
    view data-a=(idle ? "left" : "right") gesture={spec} {style}
"#
            ))
            .unwrap();
            assert!(style_refusals(&plan).is_empty(), "{spec} {style}");
            assert!(exact_apple_stamp::gesture::needs_gesture_bridge(&plan));
            assert_eq!(
                crate::selection::uses_box_transforms(&plan),
                needs_box,
                "{spec} {style}"
            );
        }
    }
}

#[test]
fn uikit_rotation_and_scale_select_box_fallback_for_optional_rows_only() {
    for (subject, fallback) in [
        (r#"["pan", "tap"]"#, false),
        ("fixed", false),
        ("filtered", false),
        ("optional", true),
    ] {
        for style in ["scale=2", r#"rotate=(turned ? "30deg" : "none")"#] {
            let plan = contract::compile(&format!(
                r#"component App:
  state turned = true
  state fixed = ["pan", "tap"]
  state optional = [some("pan"), none]
  derive filtered = fixed.filter(name => name != "")
  view:
    column:
      for spec, i in {subject} key=i:
        view gesture=spec {style}
"#
            ))
            .unwrap();
            assert!(style_refusals(&plan).is_empty(), "{subject} {style}");
            assert!(exact_apple_stamp::gesture::needs_gesture_bridge(&plan));
            assert_eq!(
                crate::selection::uses_box_transforms(&plan),
                fallback,
                "{subject} {style}"
            );
            exact_core_link::emit_uikit(&plan, false, false, true, true).unwrap();
        }
    }
    let plan = contract::compile(
        r#"component App:
  state selected = some("pan")
  view:
    column:
      match selected:
        some(spec):
          view gesture=spec rotate="30deg"
        none:
          text "Choose"
"#,
    )
    .unwrap();
    assert!(exact_apple_stamp::gesture::needs_gesture_bridge(&plan));
    assert!(!crate::selection::uses_box_transforms(&plan));
}

#[test]
fn uikit_rotation_selects_the_last_literal_override() {
    let mut plan = contract::compile(
        "component App:\n  view:\n    column:\n      view rotate=\"30deg\"\n      view rotate=\"none\"\n",
    ).unwrap();
    let source = plan.node(exact_plan::NodesId(1)).bindings;
    let target = plan.node(exact_plan::NodesId(2)).bindings;
    assert_eq!(source.start + source.len, target.start);
    assert!(crate::selection::uses_box_transforms(&plan));
    plan.nodes.to_mut()[1].bindings.len = 0;
    plan.nodes.to_mut()[2].bindings = exact_plan::BindingsRange {
        start: source.start,
        len: source.len + target.len,
    };
    let wire = exact_plan::Plan::decode(&plan.encode()).unwrap();
    exact_core_link::admit_ios(&wire, false).unwrap();
    assert!(!crate::selection::uses_box_transforms(&wire));
}

#[test]
fn uikit_rotation_selects_only_the_presenters_that_can_publish_a_row() {
    for (attrs, transform, gesture) in [
        (r#"rotate="none""#, false, false),
        (r#"rotate="x 0deg""#, false, false),
        (r#"rotate=(idle ? "none" : "0deg")"#, false, false),
        (r#"rotate="x 45deg""#, true, false),
        (r#"gesture="pan" rotate="45deg""#, false, true),
        (r#"gesture=spec rotate="45deg""#, true, true),
        (r#"gesture="pan" rotate="none" scale=2"#, false, true),
        (r#"gesture=spec rotate="none" scale=2"#, true, true),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state spec: string? = none\n  state idle = false\n  view:\n    view {attrs}\n"
        ))
        .unwrap();
        assert!(style_refusals(&plan).is_empty(), "{attrs}");
        assert_eq!(
            crate::selection::uses_box_transforms(&plan),
            transform,
            "{attrs}"
        );
        assert_eq!(
            exact_apple_stamp::gesture::needs_gesture_bridge(&plan),
            gesture,
            "{attrs}"
        );
        assert!(crate::selection::native_hints(&plan), "{attrs}");
        exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
    }
}

#[test]
fn uikit_scale_origin_selects_the_transform_presenter() {
    let source = r#"component App:
  state wide = false
  view:
    view width=180 height=52 scale=0.8 transform-origin="left center" transition="scale 200ms ease-in"
"#;
    let plan = contract::compile(source).unwrap();
    assert!(style_refusals(&plan).is_empty());
    assert!(exact_apple_stamp::classify::uikit_style_refusals(&plan).is_empty());
    exact_core_link::admit_ios(&plan, false).unwrap();
    let emitted = exact_core_link::emit_uikit(&plan, false, false, true, true).unwrap();
    assert!(exact_core_link::emit_native(&plan, false, false, true, true).is_err());
    assert!(exact_core_link::emit(&plan).is_err());
    let mac = exact_core_link::emit_appkit(&plan, false, false, true, true).unwrap();
    let arguments = [0, 50_f32.to_bits()];
    assert!(emitted.contains(&format!("PaintOp::transform_origin({arguments:?}, 3)")));

    assert!(mac.contains(&format!("PaintOp::transform_origin({arguments:?}, 3)")));

    for replacement in [
        r#"(wide ? "left" : "right")"#,
        r#""left" -exact-layout-transition="200ms ease-in""#,
        r#""left" rotate="45deg""#,
        r#""left" translate="8px 0px""#,
        r#""right" gesture="swipe(both, knee=28, commit=56, resistance=0.2)""#,
    ] {
        let bad = contract::compile(&source.replace(r#""left center""#, replacement)).unwrap();
        assert!(
            exact_core_link::emit_appkit(&bad, false, false, true, true).is_err(),
            "{replacement}"
        );
        let refused = vec![(0, "transform_origin")];
        assert!(
            exact_core_link::admit_ios(&bad, false).is_err(),
            "{replacement}"
        );
        assert_eq!(style_refusals(&bad), refused);
        assert_eq!(
            exact_apple_stamp::classify::uikit_style_refusals(&bad),
            refused
        );
    }
}

#[test]
fn linear_background_selects_the_apple_paint_path() {
    let plan = contract::compile(r#"component App:
  view:
    view width=160 height=100 background-image="linear-gradient(to top, rgba(0, 0, 0, 0.8) 0%, rgba(0, 0, 0, 0) 50%)"
"#).unwrap();
    assert!(style_refusals(&plan).is_empty());
    assert!(crate::selection::native_hints(&plan));
    assert!(crate::selection::emits_paint(&plan));
    assert!(!crate::selection::style_refusals_for_product(&plan, false, true).is_empty());
}

#[test]
fn selectable_paragraph_selects_native_text_alone_and_in_mixed_apps() {
    for extra in ["", "      text \"Other\" overflow-wrap=\"anywhere\"\n"] {
        let plan=contract::compile(&format!("component App:\n  view:\n    column:\n      text \"Words\" user-select=\"text\"\n{extra}")).unwrap();
        assert!(crate::selection::native_hints(&plan));
        assert!(
            crate::selection::style_refusals_for_product(&plan, !extra.is_empty(), false)
                .is_empty()
        );
        assert!(!crate::selection::style_refusals_for_product(&plan, false, true).is_empty());
    }
}

#[test]
fn uikit_text_box_trim_selects_typography_only_for_native_paragraphs() {
    let plan = contract::compile(
        r#"component App:
  view:
    column text-box-edge="cap alphabetic":
      text "First" text-box-trim="trim-start"
      text "Last" text-box="trim-end ex text"
      text "Both" text-box="trim-both cap alphabetic" line-clamp=2
"#,
    )
    .unwrap();
    assert_eq!(style_refusals(&plan), vec![]);
    assert!(exact_apple_stamp::classify::uikit_style_refusals(&plan).is_empty());
    assert!(crate::selection::text_styles(&plan));
    assert!(crate::selection::typography(&plan));
    assert!(!needs_tier2_text(&plan));
    assert!(crate::selection::requires_label_breaks(&plan));
    for body in [
        r#"text "Selectable" user-select="text" text-box-trim="trim-both""#,
        r#"column user-select="text":
      text "Selectable" text-box-trim="trim-both""#,
        r#"text text-box-trim="trim-both":
      text "Inline""#,
    ] {
        let other = contract::compile(&format!("component App:\n  view:\n    {body}\n")).unwrap();
        assert!(
            style_refusals(&other)
                .iter()
                .any(|(_, key)| *key == "text_box_trim"),
            "{body}"
        );
        assert!(exact_apple_stamp::classify::uikit_style_refusals(&other)
            .iter()
            .any(|(_, key)| *key == "text_box_trim"));
    }
    let mixed = contract::compile(
        r#"component App:
  view:
    text "Book" text-box="trim-both cap alphabetic" text-wrap-style="balance"
"#,
    )
    .unwrap();
    assert!(needs_tier2_text(&mixed));
    assert!(style_refusals_for_tier(&mixed, true)
        .iter()
        .any(|(_, name)| *name == "text_box_trim"));
}

#[test]
fn markdown_labels_select_paragraph_styles_without_font_declarations() {
    let uses_styles = |markup: &str| {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    text \"one\\ntwo\" {markup}\n"
        ))
        .unwrap();
        crate::selection::typography(&plan)
    };
    assert!(uses_styles(r#"markup="markdown""#));
    assert!(!uses_styles(r#"markup="none""#));
    assert!(!uses_styles(""));
}

#[test]
fn transition_choices_preserve_properties_and_delays() {
    let source = |other: &str| {
        format!(
            r#"component App:
  state on = false
  view:
    view transition=(on ? "opacity 1s linear 50ms, scale 300ms" : "{other}")
"#
        )
    };
    for (other, allowed) in [
        (
            "scale 200ms, opacity 100ms, opacity 500ms ease-out 50ms",
            true,
        ),
        ("opacity 1s linear 50ms, scale 300ms", true),
        ("none", true),
        ("opacity 1s linear 50ms", false),
        ("scale 1s, opacity 1s", false),
        ("scale 1s steps(2, end), opacity 1s 50ms", false),
    ] {
        let plan = contract::compile(&source(other)).unwrap();
        assert_eq!(style_refusals(&plan).is_empty(), allowed, "{other}");
        assert_eq!(
            exact_core_link::emit_uikit(&plan, false, false, true, true).is_ok(),
            allowed,
            "{other}"
        );
    }
    let open = contract::compile(
        r#"component App:
  state timing = "opacity 200ms"
  action change:
    timing = timing + " "
  view:
    button "Change" press=change transition=timing
"#,
    )
    .unwrap();
    assert_eq!(style_refusals(&open), vec![(0, "transition")]);
    let (_, hint) = crate::admit::format_refusal_guidance("value.style.transition");
    let hint = hint.unwrap();
    for limit in ["literal", "properties", "delay", "none"] {
        assert!(hint.contains(limit));
    }
}
