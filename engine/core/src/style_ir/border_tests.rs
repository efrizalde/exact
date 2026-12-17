#[test]
fn physical_hairline_survives_style_encoding() {
    use literal::{value, Literal};
    let prop = StylePropId::BORDER_WIDTH_TOP;
    let hairline = value(prop, Literal::Str("-exact-hairline")).unwrap();
    assert_ne!(value(prop, Literal::Number(1.)), Some(hairline));
    assert_ne!(value(prop, Literal::Number(0.)), Some(hairline));
    let ir = StyleIr::compile(&[rule(prop, hairline)]).unwrap();
    assert_eq!(
        ir.rules,
        StyleIr::decode(&ir.encode().unwrap()).unwrap().rules
    );
    assert!(StyleIr::compile(&[rule(StylePropId::FONT_SIZE, hairline)]).is_err());
    for width in [0f32, 1., 0.5] {
        assert_ne!(
            hairline.edge_scalar(),
            StyleValue::Factor(width.to_bits()).edge_scalar()
        );
    }
}

#[test]
fn physical_hairline_uses_the_session_grid_across_mounts_and_restyles() {
    use crate::layout_seam::{LayoutKind, SessionInputs};
    use StylePropId as P;
    let width = |n: f32| StyleValue::Factor(n.to_bits());
    let solid = StyleValue::Keyword(2);
    let site = StyleSite::new(
        StyleIr::compile(&[
            rule(P::BORDER_STYLE_TOP, solid),
            rule(P::BORDER_WIDTH_TOP, StyleValue::Hairline),
            rule(P::BORDER_STYLE_RIGHT, solid),
            rule(P::BORDER_WIDTH_RIGHT, width(1.)),
            rule(P::BORDER_STYLE_BOTTOM, solid),
            rule(P::BORDER_WIDTH_BOTTOM, width(0.333)),
            rule(P::BORDER_STYLE_LEFT, StyleValue::Keyword(1)),
            rule(P::BORDER_WIDTH_LEFT, StyleValue::Hairline),
        ])
        .unwrap(),
    );
    for scale in [3., 2., 1., 0., f32::NAN, f32::INFINITY] {
        let grid = BorderGrid::new(scale);
        let pixel = grid.map_or(1., |_| 1. / scale);
        let expected = [pixel, 1., grid.map_or(0.333, |_| pixel), 0.];
        let mut inputs = SessionInputs::from(1);
        inputs.border_grid = grid;
        let mut s = inputs.session();
        s.set_layout_driver(Some(alloc::boxed::Box::new(
            crate::layout_seam::tests::MockDriver::default(),
        )));
        let mount = |s: &mut CoreSession| {
            s.turn(|t| {
                t.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Constraints::new(512, 512),
                    site.clone(),
                )
            })
            .unwrap()
        };
        let id = mount(&mut s);
        for node in [id, mount(&mut s)] {
            let style = s.computed_style(node).unwrap();
            assert_eq!(style.painted_border(), expected);
            assert_eq!(style.border_paint().widths, expected.map(f32::to_bits));
        }
        for (value, expected) in [(Some(width(0.)), 0.), (Some(width(1.)), 1.), (None, pixel)] {
            s.turn(|t| t.set_style_value(id, P::BORDER_WIDTH_TOP, value.map(StyleOperand::Value)))
                .unwrap();
            assert_eq!(s.computed_style(id).unwrap().painted_border()[0], expected);
        }
    }
}

#[test]
fn physical_hairline_numeric_grid_matches_the_kernel() {
    use exact_kernel_style::{BorderStyle, StyleProps};
    for scale in [1., 2., 3.] {
        let grid = BorderGrid::new(scale).unwrap();
        let mut env = exact_kernel_style::style::Env::default();
        env.border_scale = Some(scale);
        let mut style = StyleProps::default();
        style.border_style_top = BorderStyle::Solid;
        for n in [0f32, 0.01, 0.333, 0.5, 0.6666, 0.99, 0.9999, 1., 1.4, 2.125] {
            style.border_width_top = n;
            let rounded = (grid.resolve)(scale, StyleValue::Factor(n.to_bits()));
            assert_eq!(
                rounded,
                StyleValue::Factor(style.border_widths_in(&env)[0].to_bits())
            );
        }
    }
}

#[test]
fn current_color_uses_local_ink_at_native_controls() {
    use crate::layout_seam::LayoutKind as K;
    use StylePropId as P;
    use StyleValue as V;

    let compute = |kind, parent: Option<&ComputedStyle>, rules: &[StyleRule]| {
        StyleSite::new(StyleIr::compile(rules).unwrap())
            .compute(
                &SelectorState::default(),
                &InlineStyle::default(),
                parent,
                named::FontColumn::default(),
                kind,
                BodyFont::default(),
                &TokenWork::default(),
                None,
                None,
            )
            .unwrap()
    };
    let ink = |style: &ComputedStyle| {
        (
            style.text.colour(),
            style.text.role_ink(),
            style.text.paired_ink(),
            style.color,
            style.dark,
        )
    };
    let initial = ComputedStyle::default();
    let solid = rule(P::BORDER_STYLE_TOP, V::Keyword(2));
    let plain = rule(P::APPEARANCE, V::Keyword(2));
    let pair = V::ColorPair([0x123456ff, 0xabcdefff]);
    let label = exact_kernel_style::style::roles::role("-exact-label").unwrap();
    let clear = literal::value(P::COLOR, literal::Literal::Str("transparent")).unwrap();
    assert_eq!(clear, V::Color(0));
    for value in [pair, V::ColorRole(label + 1), V::Color(0x123456ff), clear] {
        let color = rule(P::COLOR, value);
        let parent = compute(K::Container, None, &[solid, color]);
        for kind in [K::Button, K::Field, K::TextArea] {
            let native = compute(kind, Some(&parent), &[solid]);
            assert_eq!(ink(&native), ink(&initial), "{kind:?} under {value:?}");
            assert_eq!(native.border_paint().roles, 1);

            // Writing the parent's exact colour still counts as a declaration.
            let own = compute(kind, Some(&parent), &[solid, color]);
            assert!(own.text.colour());
            assert_eq!(own.border_paint(), parent.border_paint());
            assert_eq!(ink(&own), ink(&parent));
        }
        for kind in [K::ButtonBox, K::Field, K::TextArea] {
            let custom = compute(kind, Some(&parent), &[solid, plain]);
            assert_eq!(ink(&custom), ink(&parent));
            assert_eq!(custom.border_paint(), parent.border_paint());
        }
    }

    let mut separator = rule(P::COLOR, pair);
    separator.operand = StyleOperand::Implied(pair);
    let implied = compute(K::Container, None, &[solid, separator]);
    assert!(implied.text.colour());
    assert_eq!(implied.border_paint().colours[0], (0x123456ff, 0xabcdefff));
}
