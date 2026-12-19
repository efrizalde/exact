#[test]
fn letter_spacing_literals_parse_signed_lengths() {
    use literal::{value, Literal};
    use StyleValue as V;
    let factor = |n: f32| Some(V::Factor(n.to_bits()));
    let ls = |l| value(StylePropId::LETTER_SPACING, l);
    assert_eq!(ls(Literal::Str("normal")), factor(0.));
    assert_eq!(ls(Literal::Number(-0.5)), factor(-0.5));
    assert_eq!(ls(Literal::Str("2px")), factor(2.));
    assert_eq!(ls(Literal::Str("0.1em")), Some(V::Em(0.1f32.to_bits())));
    assert_eq!(ls(Literal::Str("0.2rem")), Some(V::Rem(0.2f32.to_bits())));
    assert_eq!(ls(Literal::Str(" -.5PX ")), factor(-0.5));
    assert_eq!(
        ls(Literal::Str("-0.2REM")),
        Some(V::Rem((-0.2f32).to_bits()))
    );
    assert_eq!(ls(Literal::Str("-2em")), Some(V::Em((-2f32).to_bits())));
    assert_eq!(ls(Literal::Str("2.px")), None);
    assert_eq!(ls(Literal::Number(f64::MAX)), None);
    assert_eq!(ls(Literal::Str("wide")), None);
}
