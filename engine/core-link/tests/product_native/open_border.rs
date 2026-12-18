use exact_core::layout_seam::Constraints;
use exact_core_plan::{paint::PaintOp, Declaration, StyleColumn, StyleUnit, StyleValue};
use exact_kernel_style::StyleId;
use exact_plan::{BindingKind, Value};

#[test]
fn open_computed_border_color_admits_under_literal_colour_apple_hosts() {
    let state_bound = r##"component App:
  state bc = ""
  state tc = ""
  action setPalette(nextBorder: string, nextText: string):
    bc = nextBorder
    tc = nextText
  view:
    column width=120 height=48 border-width=1 border-style="solid" border-color=bc color=tc:
      text "Token"
"##;
    let prop_bound = r##"component App:
  state bc = "#1C1B19"
  state tc = "#333333"
  action setPalette(nextBorder: string, nextText: string):
    bc = nextBorder
    tc = nextText
  view:
    Badge(borderColor=bc, textColor=tc)

component Badge(borderColor: string, textColor: string):
  view:
    view width=80 height=32 border="1px solid" border-color=borderColor color=textColor:
      text "Tag"
"##;
    let ios_dynamic = exact_core_link::dynamic(StyleColumn::Ios);
    for (label, source) in [("state", state_bound), ("prop", prop_bound)] {
        let plan = contract::compile(source).unwrap();
        let appkit = exact_core_link::emit_appkit(&plan, false, false, true, false)
            .unwrap_or_else(|e| panic!("{label}: emit_appkit must admit open border-color: {e}"));
        assert!(
            appkit.contains("parse_scalar_open") && appkit.contains("dynamic_bound_with"),
            "{label}: emit_appkit must link open scalar paint runtime:\n{appkit}"
        );
        exact_core_link::emit_uikit(&plan, false, false, true, false)
            .unwrap_or_else(|e| panic!("{label}: emit_uikit must admit open border-color: {e}"));
        exact_core_link::emit_native_with_colours(&plan, false, false, true, false, true)
            .unwrap_or_else(|e| {
                panic!(
                    "{label}: emit_native_with_colours(literal) must admit open border-color: {e}"
                )
            });
        exact_core_link::admit_ios(&plan, false)
            .unwrap_or_else(|e| panic!("{label}: admit_ios must admit open border-color: {e}"));
        let missing = ios_dynamic.admit(&plan).unwrap().missing;
        assert!(
            !missing.contains_key("paint.border-current-colour"),
            "{label}: dynamic iOS admission must not report paint.border-current-colour: {missing:?}"
        );
    }

    // W1 seeds: bare shorthand and closed choices with `currentcolor` or `unset` must still refuse.
    for (label, source) in [
        (
            "bare shorthand",
            "component App:\n  view:\n    view width=80 height=40 border=\"1px solid\"\n",
        ),
        (
            "closed currentcolor",
            r##"component App:
  state picked = false
  view:
    view width=80 height=40 border-width=1 border-style="solid" border-color=(picked ? "#1C1B19" : "currentcolor")
"##,
        ),
        (
            "closed unset",
            r##"component App:
  state picked = false
  view:
    view width=80 height=40 border-width=1 border-style="solid" border-color=(picked ? "#1C1B19" : "unset")
"##,
        ),
    ] {
        let plan = contract::compile(source).unwrap();
        let ios_err = exact_core_link::admit_ios(&plan, false).unwrap_err();
        assert!(
            ios_err.contains("paint.border-current-colour"),
            "{label}: admit_ios must still refuse with paint.border-current-colour: {ios_err}"
        );
        let appkit_err =
            exact_core_link::emit_appkit(&plan, false, false, true, false).unwrap_err();
        assert!(
            appkit_err.contains("paint.border-current-colour"),
            "{label}: emit_appkit must still refuse with paint.border-current-colour: {appkit_err}"
        );
        let native_err =
            exact_core_link::emit_native_with_colours(&plan, false, false, true, false, true)
                .unwrap_err();
        assert!(
            native_err.contains("paint.border-current-colour"),
            "{label}: literal native emit must still refuse with paint.border-current-colour: {native_err}"
        );
    }

    // P9: `apps/hello` emits no open scalar or dynamic paint runtime on either Apple host.
    let hello = contract::compile_path(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract"),
    )
    .unwrap();
    for emit in [exact_core_link::emit_appkit, exact_core_link::emit_uikit] {
        let links = emit(&hello, false, false, false, false).unwrap();
        assert!(
            !links.contains("parse_scalar_open")
                && !links.contains("bind_scalar_style")
                && !links.contains("dynamic_bound_with"),
            "apps/hello must not pull open scalar or paint runtime:\n{links}"
        );
    }
}

#[test]
fn open_scalar_empty_colour_strings_parse_and_boot_cleanly() {
    let source = r##"component App:
  state bc = ""
  state bg = ""
  state tc = ""
  action apply(nextBorder: string, nextBg: string, nextText: string):
    bc = nextBorder
    bg = nextBg
    tc = nextText
  view:
    column width=120 height=48 border-width=1 border-style="solid" border-color=bc background-color=bg color=tc:
      text "Dynamic"
"##;
    let plan = contract::compile(source).unwrap();
    let find_binding = |id: StyleId| {
        plan.bindings
            .iter()
            .find(|b| b.kind == BindingKind::Style && b.id == id as u16)
            .unwrap()
    };

    for (side, id) in [
        (0, StyleId::BorderColorTop),
        (1, StyleId::BorderColorRight),
        (2, StyleId::BorderColorBottom),
        (3, StyleId::BorderColorLeft),
    ] {
        let binding = find_binding(id);
        for empty in ["", "   "] {
            let parsed = exact_core_plan::parse_scalar_open(&plan, &binding, &Value::str(empty));
            let expected = if cfg!(any(target_os = "ios", exact_no_scene_colours)) {
                Some(Declaration::Paint(PaintOp::border(side, [0, 0])))
            } else {
                Some(Declaration::Clear)
            };
            assert_eq!(parsed, expected, "side {side} input {empty:?}");
        }
        assert_eq!(
            exact_core_plan::parse_scalar_open(&plan, &binding, &Value::str("#1C1B19")),
            Some(Declaration::Paint(PaintOp::border(side, [0x1C1B_19FF; 2])))
        );
    }

    let bg_binding = find_binding(StyleId::BackgroundColor);
    for empty in ["", "   "] {
        assert_eq!(
            exact_core_plan::parse_scalar_open(&plan, &bg_binding, &Value::str(empty)),
            Some(Declaration::Clear)
        );
    }

    let mut press_bg_binding = bg_binding;
    press_bg_binding.id = StyleId::PressBackgroundColor as u16;
    assert_eq!(
        exact_core_plan::parse_scalar_open(&plan, &press_bg_binding, &Value::str("")),
        Some(Declaration::Clear)
    );

    let color_binding = find_binding(StyleId::TextColor);
    for clear in [
        "",
        "   ",
        "currentcolor",
        "CurrentColor",
        "inherit",
        "unset",
    ] {
        assert_eq!(
            exact_core_plan::parse_scalar_open(&plan, &color_binding, &Value::str(clear)),
            Some(Declaration::Clear),
            "color input {clear:?}"
        );
    }
    assert_eq!(
        exact_core_plan::parse_scalar_open(&plan, &color_binding, &Value::str(" #1C1B19 ")),
        Some(Declaration::Set(StyleValue::Color(0x1C1B_19FF)))
    );
    assert_eq!(
        exact_core_plan::parse_scalar_open(
            &plan,
            &color_binding,
            &Value::str("light-dark(#111111, #eeeeee)")
        ),
        Some(Declaration::Set(StyleValue::ColorPair([
            0x1111_11FF,
            0xEEEE_EEFF
        ])))
    );
    assert_eq!(
        exact_core_plan::parse_scalar_open(&plan, &color_binding, &Value::str("not-a-color")),
        None
    );

    // Boot directly with the product open-scalar style link (the runtime path used by
    // generated Apple archives) starting from `""` and updating to `"#1C1B19"`.
    static OPEN_PRODUCT_STYLES: StyleUnit = StyleUnit {
        borders: Some(exact_core_plan::read_border),
        paint: Some(const { &exact_core_plan::paint::dynamic_bound_with::<0>() }),
        parse: exact_core_plan::parse_scalar_open,
        bind: Some(exact_core_plan::bind_scalar_style),
        ..exact_core_plan::SCALAR_STYLES
    };
    let product_links = exact_core_plan::Links {
        property_mask: exact_core_link::DYNAMIC.property_mask | exact_core_plan::LITERAL_COLOURS,
        style_column: Some(StyleColumn::Ios),
        styles: Some(&OPEN_PRODUCT_STYLES),
        ..exact_core_link::DYNAMIC
    };
    let space = Constraints::new(320 * 64, 640 * 64);
    let mut session =
        exact_core_plan::boot_selected(plan.clone(), 1u64, space, "/", 0.0, product_links).expect(
            "product session with open empty border-color/background-color/color must boot",
        );
    let root = session.reader().node_at(0).unwrap();
    let initial_paint = session.style_reader().paint(0, &root, [120., 48.]).unwrap();
    let expected_initial = if cfg!(any(target_os = "ios", exact_no_scene_colours)) {
        [Some([0, 0]); 4]
    } else {
        [None; 4]
    };
    assert_eq!(initial_paint.borders, expected_initial);

    session
        .action(
            exact_plan::ActionsId(0),
            &[
                Value::str("#1C1B19"),
                Value::str("#EDE9E3"),
                Value::str("#112233"),
            ],
        )
        .expect("updating open colours from empty to hex literals must succeed");
    let root = session.reader().node_at(0).unwrap();
    let updated_paint = session.style_reader().paint(0, &root, [120., 48.]).unwrap();
    assert_eq!(updated_paint.borders, [Some([0x1C1B_19FF; 2]); 4]);
    assert_eq!(updated_paint.background, [0xEDE9_E3FF; 2]);
    assert_eq!(
        session.core().computed_style(root.id).unwrap().color,
        0x1122_33FF
    );

    session
        .action(
            exact_plan::ActionsId(0),
            &[Value::str(""), Value::str(""), Value::str("")],
        )
        .expect("clearing open colours back to empty strings must succeed");
}
