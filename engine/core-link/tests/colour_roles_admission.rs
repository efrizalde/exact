//! Lockstep tests asserting `plan_uses_colour_roles == false` implies literal-colour admission
//! (`--cfg exact_no_scene_colours` / `LITERAL_COLOURS = true`) succeeds (`P11`, `P13`).

#[test]
fn plan_uses_colour_roles_false_implies_literal_colour_admission_passes() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir.join("../..");
    let mut checked_literal = 0usize;
    let mut checked_roles = 0usize;
    for rel in [
        "apps/hello/app.contract",
        "apps/notes/app.contract",
        "apps/shop/app.contract",
        "apps/caltrain/app.contract",
        "apps/duo-lab/app.contract",
        "apps/plant-life/app.contract",
        "apps/navigation-forms/app.contract",
        "apps/apple-alerts/app.contract",
        "apps/apple-fields/app.contract",
        "apps/apple-gestures/app.contract",
        "apps/apple-images/app.contract",
        "apps/apple-navigation/app.contract",
        "apps/apple-tabs/app.contract",
        "apps/apple-text/app.contract",
        "android/hybrid/tests/fixtures/dynamic-colours-demo/app.contract",
    ] {
        let plan = contract::compile_path(&root.join(rel))
            .unwrap_or_else(|e| panic!("compile {rel}: {e:?}"));
        if !exact_core_link::plan_uses_colour_roles(&plan) {
            checked_literal += 1;
            let with_images = exact_core_link::plan_uses_images(&plan);
            let scene_adm = exact_core_link::plan_uses_color_scheme(&plan)
                || exact_core_link::plan_uses_accent_color(&plan);
            exact_core_link::emit_native_with_colours(
                &plan,
                with_images,
                false,
                true,
                scene_adm,
                true,
            )
            .unwrap_or_else(|err| {
                panic!(
                    "{rel}: plan_uses_colour_roles=false but literal-colour admission refused: {err}"
                )
            });
        } else {
            checked_roles += 1;
        }
    }
    assert!(checked_literal > 0 && checked_roles > 0);
}

#[test]
fn plan_uses_colour_roles_matches_literal_admission_for_computed_borders() {
    for (label, source, expect_roles) in [
        (
            "computed conditional color with omitted border color",
            r##"component App
  state active = false
  view
    column color=(active ? "#112233" : "#445566") border-top-width=1 border-top-style="solid"
      text "Hi"
"##,
            true,
        ),
        (
            "single-literal derive border color",
            r##"component App
  derive bc = "#112233"
  view
    column border-top-width=1 border-top-style="solid" border-top-color=bc
      text "Hi"
"##,
            true,
        ),
        (
            "identical-arm conditional border color",
            r##"component App
  state active = false
  view
    column border-top-width=1 border-top-style="solid" border-top-color=(active ? "#112233" : "#112233")
      text "Hi"
"##,
            true,
        ),
        (
            "distinct-arm conditional literal border color",
            r##"component App
  state active = false
  view
    column border-top-width=1 border-top-style="solid" border-top-color=(active ? "#112233" : "#445566")
      text "Hi"
"##,
            false,
        ),
        // Computed zero border-width is not lowered statically by `BoxStyle::inspect`, leaving
        // default width 3.0 in `eligibility::tree_gaps` (`paint.border-current-colour`).
        (
            "computed-zero-border-width",
            "component App\n  state w = 0\n  view\n    column border-top-style=\"solid\" border-top-width=w\n      text \"Hi\" color=\"#111111\"\n",
            true,
        ),
        // Static `0rem` is not lowered to `StyleValue::Factor(0.0)` by `BoxStyle::inspect`, so
        // `plan_uses_colour_roles` refuses to misclassify it as literal-only (and core-plan
        // rejects non-factor border widths regardless).
        (
            "static-rem-zero-border-width",
            "component App\n  view\n    column border-top-style=\"solid\" border-top-width=\"0rem\"\n      text \"Hi\" color=\"#111111\"\n",
            true,
        ),
        // Static factor `0` border-width IS lowered to zero in `BoxStyle::inspect` -> literal-only.
        (
            "static-factor-zero-border-width",
            "component App\n  view\n    column border-top-style=\"solid\" border-top-width=0\n      text \"Hi\" color=\"#111111\"\n",
            false,
        ),
        // Role-bearing box-shadow must not route into Apple literal fallback under exact_no_scene_colours.
        (
            "role-box-shadow",
            "component App\n  view\n    column box-shadow=\"0 2px 4px CanvasText\"\n      text \"Hi\" color=\"#111111\"\n",
            true,
        ),
        // Literal box-shadow stays literal-only.
        (
            "literal-box-shadow",
            "component App\n  view\n    column box-shadow=\"0 2px 4px rgba(0, 0, 0, 0.2)\"\n      text \"Hi\" color=\"#111111\"\n",
            false,
        ),
        // Role-backed theme colour token inside box-shadow requires dynamic colour admission.
        (
            "role-theme-box-shadow",
            "theme\n  shade=\"CanvasText\"\ncomponent App\n  view\n    column box-shadow=\"0 2px 4px shade\"\n      text \"Hi\" color=\"#111111\"\n",
            true,
        ),
        // Fixed light-dark theme colour token inside box-shadow stays literal-only.
        (
            "fixed-light-dark-theme-box-shadow",
            "theme\n  shade=\"light-dark(#111111,#eeeeee)\"\ncomponent App\n  view\n    column box-shadow=\"0 2px 4px shade\"\n      text \"Hi\" color=\"#111111\"\n",
            false,
        ),
    ] {
        let plan = contract::compile(source).unwrap_or_else(|e| panic!("{label}: {e:?}"));
        let uses_roles = exact_core_link::plan_uses_colour_roles(&plan);
        assert_eq!(uses_roles, expect_roles, "{label}");
        if !uses_roles {
            exact_core_link::emit_native_with_colours(&plan, false, false, true, false, true)
                .unwrap_or_else(|err| {
                    panic!(
                        "{label}: plan_uses_colour_roles=false but literal admission failed: {err}"
                    )
                });
        }
    }
}

#[test]
fn ios_hr_resolves_the_separator_and_preserves_authored_colours() {
    use exact_core_plan::{boot_selected, AdmissionHost, StyleColumn};

    let plan = contract::compile(
        r#"component App:
  view:
    column:
      hr
      hr color="-exact-system-red"
      hr color="-exact-system-red" border-color="light-dark(#112233, #445566)"
"#,
    )
    .unwrap();
    exact_core_link::admit_ios(&plan, false).unwrap();
    let links = exact_core_link::dynamic_images(StyleColumn::Ios);
    let report = links
        .admit_on(AdmissionHost::UIKit, &plan, |_, _| {})
        .unwrap();
    assert!(report.missing.is_empty(), "{:?}", report.missing);

    let session = boot_selected(&plan, 1, Default::default(), "/", 0., links).unwrap();
    for (index, pair) in [(1, (0x3c3c431f, 0x54545880)), (2, (0xff383cff, 0xff4245ff))] {
        let row = session.reader().node_at(index).unwrap();
        let border = session
            .core()
            .computed_style(row.id)
            .unwrap()
            .border_paint();
        assert_eq!(border.roles, 0);
        assert_eq!(border.colours[0], pair);
    }
    let row = session.reader().node_at(3).unwrap();
    let paint = session.style_reader().paint(3, &row, [100., 1.]).unwrap();
    assert_eq!(paint.borders[0], Some([0x112233ff, 0x445566ff]));
}

#[test]
fn uikit_release_links_open_brand_colours_and_refuses_fields_without_a_reader() {
    let plain = r##"component App:
  state ink = "#146428"
  action change(next: string):
    ink = next
  view:
    main accent-color=ink:
      input type="text" aria-label="Filter" value=ink input=change
      text "Status"
"##;
    let open = contract::compile(plain).unwrap();
    exact_core_link::admit_ios(&open, false).unwrap();
    let emit = |plan: &_| exact_core_link::emit_uikit(plan, false, false, true, true);
    let unsupported =
        contract::compile(&plain.replace("accent-color=ink", "caret-color=ink")).unwrap();
    let report = emit(&unsupported).unwrap_err();
    assert!(report.contains(r#""style.caret_color": 1"#), "{report}");
    use exact_core_plan::{
        paint::{PaintOp, ScopeColor, Tint},
        Declaration,
    };
    use exact_kernel_style::StyleId;
    use exact_plan::Value;
    let pair = [0x146428ff, 0xac308580];
    for (property, id, expected, reset, cleared) in [
        (
            "accent-color",
            StyleId::AccentColor,
            PaintOp::accent_color(ScopeColor::Pair(pair)),
            "auto",
            Declaration::Paint(PaintOp::accent_color(ScopeColor::Auto)),
        ),
        (
            "-exact-glass-tint",
            StyleId::GlassTint,
            PaintOp::glass_tint(pair),
            "",
            Declaration::Clear,
        ),
        (
            "-exact-tint-color",
            StyleId::TintColor,
            PaintOp::tint(Tint::Pair(pair)),
            "currentcolor",
            Declaration::Paint(PaintOp::tint(Tint::Current)),
        ),
    ] {
        let plan = contract::compile(&plain.replace("accent-color", property)).unwrap();
        let generated = emit(&plan).unwrap();
        assert!(generated.contains("dynamic_bound_with"));
        assert!(generated.contains("parse_scalar_open_with::<false>"));
        let binding = plan
            .bindings
            .iter()
            .find(|b| b.kind == exact_plan::BindingKind::Style && b.id == id as u16)
            .unwrap();
        let parse = |s: &str| exact_core_plan::parse_scalar_open(&plan, &binding, &Value::str(s));
        assert_eq!(
            parse("light-dark(#146428, #ac308580)"),
            Some(Declaration::Paint(expected))
        );
        assert_eq!(parse(reset), Some(cleared));
        assert_eq!(parse("not-a-color"), None);
    }
    for value in [r##""#146428""##, r##"(ink == "" ? "#146428" : "#ac3085")"##] {
        let source = plain.replace("accent-color=ink", &format!("accent-color={value}"));
        assert!(emit(&contract::compile(&source).unwrap())
            .unwrap()
            .contains("PaintOp::accent_color"));
    }
}

#[test]
fn pressed_background_accepts_transparent_and_opaque_colors() {
    use exact_core_plan::{paint::PaintOp, Declaration};
    use exact_kernel_style::StyleId;
    use exact_plan::{BindingKind, Value};

    let plan = contract::compile(
        r##"component App:
  state glass = true
  state pressed = "#146428"
  action toggle:
    glass = !glass
  view:
    button appearance="none" press=toggle:
      :active:
        background-color=(glass ? "transparent" : pressed)
      text "Toggle"
"##,
    )
    .unwrap();
    exact_core_link::admit_ios(&plan, false).unwrap();
    assert!(
        exact_core_link::emit_uikit(&plan, false, false, true, false)
            .unwrap()
            .contains("parse_scalar_open_with::<true>")
    );
    let binding = plan
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Style && b.id == StyleId::PressBackgroundColor as u16)
        .unwrap();
    let parse = |s: &str| exact_core_plan::parse_scalar_open(&plan, &binding, &Value::str(s));
    for (input, color) in [
        ("transparent", 0),
        ("Transparent", 0),
        ("#146428", 0x146428ff),
    ] {
        assert_eq!(
            parse(input),
            Some(Declaration::Paint(PaintOp::press_background_color(
                [color; 2]
            )))
        );
    }
    assert_eq!(parse("not-a-color"), None);
}

#[test]
fn only_open_colours_link_the_srgb_parser() {
    for (declaration, srgb) in [
        ("background-color=\"red\"", false),
        ("background-color=(w > 20 ? \"red\" : \"blue\")", false),
        ("background-color=ink", true),
        ("border-top-color=ink", true),
        ("color=ink", true),
    ] {
        let plan = contract::compile(&format!(
            r##"component App:
  state w = 30
  state ink = "#146428"
  action change(width: number, next: string):
    w = width
    ink = next
  view:
    view width=w {declaration}
"##
        ))
        .unwrap();
        let links = exact_core_link::emit(&plan).unwrap();
        assert!(
            links.contains(&format!("parse_scalar_open_with::<{srgb}>")),
            "{declaration}"
        );
    }
}

const LIVE_COLOUR: &str = r##"theme:
  brand = "light-dark(#123456, #abcdef)"

component App:
  state ink = "#123456"
  action change(next: string):
    ink = next
  view:
    column border-width=1 border-style="solid" border-color=ink background-color=ink color="#112233":
      text ink color=ink
"##;

#[test]
fn live_colours_commit_with_the_label_in_both_native_columns() {
    use exact_core_plan::{Links, StyleColumn, StyleUnit};
    use exact_plan::{ActionsId, SlotsId, Value};

    // The development loader has the full CSS parser. Exercise the generated
    // product's open parser for every binding that reads the slot.
    const LINKS: Links = Links {
        styles: Some(&StyleUnit {
            parse: |p, b, v| {
                if exact_core_plan::literal_value(p, b).is_some() {
                    exact_core_link::parse_style(p, b, v)
                } else {
                    exact_core_plan::parse_scalar_open(p, b, v)
                }
            },
            bind: Some(exact_core_plan::bind_scalar_style),
            ..*exact_core_link::DYNAMIC.styles.unwrap()
        }),
        ..exact_core_link::DYNAMIC
    };
    let plan = contract::compile(LIVE_COLOUR).unwrap();
    for generated in [
        exact_core_link::emit_uikit(&plan, false, false, true, true).unwrap(),
        exact_core_link::emit_native(&plan, false, false, true, true).unwrap(),
    ] {
        assert!(
            generated.contains("parse_scalar_open_with::<true>")
                && generated.contains("dynamic_bound_with")
        );
    }
    for column in [StyleColumn::Ios, StyleColumn::Material] {
        let mut session = exact_core_plan::boot_selected(
            &plan,
            1,
            exact_core::layout_seam::Constraints::new(320 * 64, 640 * 64),
            "/",
            0.,
            LINKS.in_column(column),
        )
        .unwrap();
        for (word, pair) in [
            ("#0000FF", [0x0000ffff; 2]),
            ("transparent", [0; 2]),
            ("rgba(0,0,0,0)", [0; 2]),
            ("#00000000", [0; 2]),
            ("rgb(12, 34, 56)", [0x0c2238ff; 2]),
            (" \tTrAnSpArEnT ", [0; 2]),
            ("RGBA(100%, 0%, 0%, 0.5)", [0xff000080; 2]),
            ("light-dark(rgb(1,2,3), transparent)", [0x010203ff, 0]),
            ("brand", [0x123456ff, 0xabcdefff]),
        ] {
            session.action(ActionsId(0), &[Value::str(word)]).unwrap();
            assert_eq!(session.slot(SlotsId(0)), Some(&Value::str(word)));
            let reader = session.reader();
            let label = reader.node_at(1).unwrap();
            assert_eq!(label.text, word);
            let layout = label.layout.unwrap();
            assert!(layout.text.colour());
            assert_eq!(layout.text.ink(layout.color, layout.dark), pair, "{word}");
            let row = reader.node_at(0).unwrap();
            let paint = session.style_reader().paint(0, &row, [320., 60.]).unwrap();
            assert_eq!(paint.borders, [Some(pair); 4], "{word}");
            assert_eq!(paint.background, pair, "{word}");
        }
        let before = session.reader();
        let ink = session.slot(SlotsId(0)).cloned();
        assert!(session
            .action(ActionsId(0), &[Value::str("rgb(1,2)")])
            .is_err());
        assert_eq!(session.slot(SlotsId(0)), ink.as_ref());
        assert_eq!(session.reader().epoch(), before.epoch());
        session.action(ActionsId(0), &[Value::str("#abc")]).unwrap();
        assert_eq!(session.reader().node_at(1).unwrap().text, "#abc");
    }
}

#[test]
fn open_srgb_matches_literal_css_and_refuses_malformed_values() {
    use exact_core_plan::{parse_scalar_open, Declaration, StyleValue};
    use exact_kernel_style::StyleId;
    use exact_plan::{BindingKind, Value};

    let plan = contract::compile(LIVE_COLOUR).unwrap();
    let mut binding = plan
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Style && b.id == StyleId::BackgroundColor as u16)
        .unwrap();
    for id in [
        StyleId::BorderColorTop,
        StyleId::BackgroundColor,
        StyleId::PressBackgroundColor,
        StyleId::TextColor,
    ] {
        binding.id = id as u16;
        assert_eq!(
            exact_core_plan::parse_scalar_open_with::<false>(&plan, &binding, &Value::str("red")),
            None,
            "{id:?}"
        );
        for word in [
            "Transparent",
            " transparent ",
            "rgba(0,0,0,0)",
            "#aBc",
            "#1a2B",
            "#fF00aA",
            "#11223344",
            "ReBeccAPurple",
            "rgba(12, 34, 56, .125)",
            " rGb(255 50% 0 / 25%) ",
            "rgb(-1, 260, 2.5)",
            "hsl(120, 100%, 50%)",
            "hsla(-120deg, 100%, 50%, .5)",
            "hwb(60 0% 0% / 80%)",
            "light-dark(#abc, rgba(1,2,3,0))",
            "light-dark(rgb(1,2,3), hsla(0,50%,50%,.5))",
        ] {
            let value = Value::str(word);
            let expected = exact_core_link::parse_style(&plan, &binding, &value);
            assert!(
                matches!(
                    expected,
                    Some(
                        Declaration::Paint(_)
                            | Declaration::Set(StyleValue::Color(_) | StyleValue::ColorPair(_))
                    )
                ),
                "{id:?} {word}"
            );
            assert_eq!(
                parse_scalar_open(&plan, &binding, &value),
                expected,
                "{id:?} {word}"
            );
        }
        for word in [
            "bogus",
            "light-dark(transparent, light-dark(red, blue))",
            "transparent!",
            "#12",
            "#12é",
            "#+abc",
            "#abcdefghi",
            "rgb (1,2,3)",
            "rgb(10%,2,3)",
            "rgb(1,2,3 / .5)",
            "rgba(0,0,0,NaN)",
            "rgb(1 2 3 / 1e500)",
            "hsl(0,0,0)",
            "light-dark(red)",
            "light-dark(#fff,)",
            "light-dark(red, blue, green)",
            "light-dark(rgb(1,2,3, #fff)",
            "🥝",
        ] {
            assert_eq!(
                parse_scalar_open(&plan, &binding, &Value::str(word)),
                None,
                "{id:?} {word}"
            );
        }
        assert_eq!(parse_scalar_open(&plan, &binding, &Value::Number(0.)), None);
    }
}

#[test]
fn appkit_links_open_placeholder_colour_without_other_paint() {
    let plan = contract::compile(
        r##"component App
  state ink = "#146428"
  action change(next: string)
    ink = next
  view
    input aria-label="Name"
      ::placeholder
        color=(ink)
"##,
    )
    .unwrap();
    let links = exact_core_link::emit_appkit(&plan, false, false, true, true).unwrap();
    assert!(links.contains("dynamic_bound_with"));
    assert!(links.contains("parse_scalar_open_with::<false>"));

    use exact_core_plan::{parse_scalar_open_with, Declaration};
    use exact_plan::{BindingKind, Value};
    let binding = plan
        .bindings
        .iter()
        .find(|b| {
            b.kind == BindingKind::Style
                && b.id == exact_kernel_style::StyleId::PlaceholderColor as u16
        })
        .unwrap();
    let parse = |s| parse_scalar_open_with::<false>(&plan, &binding, &Value::str(s));
    assert_eq!(
        parse("light-dark(#146428, #ac3085)"),
        Some(Declaration::PlaceholderColour([0x146428ff, 0xac3085ff]))
    );
    assert_eq!(parse("unset"), Some(Declaration::Clear));
    assert_eq!(parse("not-a-colour"), None);
}

#[test]
fn appkit_open_paints_match_the_linked_values() {
    use exact_kernel_style::StyleId;
    use exact_plan::{BindingKind, Value};
    for (id, node, alternatives) in [
        (
            StyleId::CaretColor,
            r#"input aria-label="Name" caret-color=v"#,
            ["auto", "#123456"],
        ),
        (
            StyleId::ColorScheme,
            "view color-scheme=v",
            ["dark", "normal"],
        ),
        (
            StyleId::Fill,
            "svg viewBox=\"0 0 1 1\":\n      path d=\"M0 0\" fill=v",
            ["none", "#123456"],
        ),
        (
            StyleId::Stroke,
            "svg viewBox=\"0 0 1 1\":\n      path d=\"M0 0\" stroke=v",
            ["currentcolor", "#123456"],
        ),
        (
            StyleId::BoxShadow,
            "view box-shadow=v",
            [
                "none",
                "inset 1px 2px 3px 4px light-dark(#ff0000, #0000ff), 0 1px #000000",
            ],
        ),
    ] {
        let source = format!(
            r#"component App:
  state v = "{}"
  action set(next: string):
    v = next
  view:
    {node}
"#,
            alternatives[0]
        );
        let plan = contract::compile(&source).unwrap();
        let links = exact_core_link::emit_appkit(&plan, false, false, true, true).unwrap();
        assert!(links.contains("dynamic_bound_with"), "{id:?}");
        let binding = plan
            .bindings
            .iter()
            .find(|b| b.kind == BindingKind::Style && b.id == id as u16)
            .unwrap();
        for s in alternatives {
            let value = Value::str(s);
            let parsed =
                exact_core_plan::parse_scalar_open_with::<false>(&plan, &binding, &value).unwrap();
            assert_eq!(
                Some(parsed),
                exact_core_link::parse_style(&plan, &binding, &value),
                "{id:?}: {s}"
            );
        }
    }
}
