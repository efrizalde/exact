use super::*;

#[test]
fn open_paint_and_text_bindings_parse_runtime_values() {
    use crate::computed::{parse_scalar_open, Declaration};
    use crate::paint::{ShadowColour, VectorColor};
    let source = r##"component App
  state v = "#ff0000"
  view
    view box-shadow=(v) -exact-glass-tint=(v) -exact-tint-color=(v) accent-color=(v) color-scheme=(v)
      input aria-label="Name" caret-color=(v) font-family=(v) color=(v)
        ::placeholder
          color=(v)
      svg viewBox="0 0 1 1"
        path d="M0 0" fill=(v) stroke=(v)
"##;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let parse = |name: &str, raw: &str| {
        let row = plan
            .bindings
            .iter()
            .find(|b| crate::binding_name(b) == format!("style.{name}"))
            .unwrap_or_else(|| panic!("{name} is not bound"));
        parse_scalar_open(&plan, &row, &Value::from(raw))
    };
    let red = 0xff00_00ff;
    assert!(matches!(
        parse("placeholder_color", "#ff0000"),
        Some(Declaration::PlaceholderColour([c, d])) if c == red && d == red
    ));
    let Some(Declaration::Shadows(list)) = parse(
        "box_shadow",
        "inset 1px 2px 3px 4px light-dark(#ff0000, #0000ff), 0 1px #000000",
    ) else {
        panic!("open shadows");
    };
    let layers = list.layers();
    assert!(layers[0].inset && matches!(layers[0].colour, ShadowColour::Pair(_)));
    assert_eq!(layers[0].geometry, [1f32, 2., 3., 4.].map(f32::to_bits));
    assert!(!layers[1].inset && matches!(layers[1].colour, ShadowColour::Fixed(0xff)));
    for raw in ["", "none", "unset", "inherit"] {
        assert!(matches!(
            parse("box_shadow", raw),
            Some(Declaration::EmptyShadow)
        ));
    }
    let nine = ["0 0 #ff0000"; 9].join(",");
    for raw in [
        "1px",
        "0 2px",
        "0 inset 2px #ff0000",
        "0 #ff0000 2px",
        "1px 2px -3px #ff0000",
        "1px 2px #ff0000 #0000ff",
        &nine,
    ] {
        assert!(parse("box_shadow", raw).is_none(), "{raw:?}");
    }
    for name in [
        "caret_color",
        "glass_tint",
        "tint_color",
        "fill",
        "stroke",
        "placeholder_color",
        "text_color",
    ] {
        let set = parse(name, "#ff0000");
        assert!(
            matches!(
                set,
                Some(
                    Declaration::Paint(_) | Declaration::Set(_) | Declaration::PlaceholderColour(_)
                )
            ),
            "{name}"
        );
        for raw in ["", "unset", "inherit"] {
            assert!(
                matches!(parse(name, raw), Some(Declaration::Clear)),
                "{name} {raw:?}"
            );
        }
        assert!(parse(name, "nope").is_none(), "{name}");
    }
    let vector = |name, raw| match parse(name, raw) {
        Some(Declaration::Paint(op)) => op,
        _ => panic!("{name} {raw}"),
    };
    assert!(vector("fill", "none") == crate::paint::PaintOp::fill(VectorColor::None));
    assert!(
        vector("stroke", "currentcolor") == crate::paint::PaintOp::stroke(VectorColor::Current)
    );
    assert!(matches!(
        parse("caret_color", "auto"),
        Some(Declaration::Paint(_))
    ));
    assert!(matches!(
        parse("color_scheme", "dark"),
        Some(Declaration::Paint(_))
    ));
    assert!(parse("color_scheme", "sepia").is_none());
    for raw in ["", "initial", "inherit", "unset", "revert", "revert-layer"] {
        assert!(
            matches!(parse("font_family", raw), Some(Declaration::Clear)),
            "{raw:?}"
        );
    }
}

#[test]
fn open_line_height_rejects_unitless_text_without_publishing() {
    let plan = contract::compile(
        r#"component App
  state unit = "40px"
  action change(next: string)
    unit = next
  view
    text "A" line-height=(unit)
"#,
    )
    .unwrap();
    let links = Links {
        styles: Some(&StyleUnit {
            parse: parse_scalar_open_with::<false>,
            bind: Some(bind_scalar_style),
            line_height: Some(LineHeights::PLAIN),
            named: Some(exact_core::style_ir::named::BODY_READERS),
            ..SCALAR_STYLES
        }),
        ..DYNAMIC
    };
    let space = exact_core::layout_seam::Constraints::new(320 * 64, 640 * 64);
    let mut session = boot_selected(&plan, 1, space, "/", 0., links).unwrap();
    let epoch = session.reader().epoch();
    for word in ["1.5", "40.px", "1.1px", "3e37rem", "-1em"] {
        assert!(
            session
                .action(exact_plan::ActionsId(0), &[Value::str(word)])
                .is_err(),
            "{word}"
        );
        assert_eq!(session.reader().epoch(), epoch);
    }
    for word in ["1.5em", "1.25rem", "normal", "inherit", "40px"] {
        session
            .action(exact_plan::ActionsId(0), &[Value::str(word)])
            .unwrap();
    }
}
