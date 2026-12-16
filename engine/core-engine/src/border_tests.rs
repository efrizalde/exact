use super::*;

/// The row marks an accent pair only where that pair is the colour painted: not on a
/// side without a width, not on an inset side the scene shades, and never for the same
/// pair selected as a literal.
#[test]
fn an_accent_pair_marks_only_the_colours_it_paints() {
    let pair = [0x0088ffff, 0x0091ffff];
    let mut border = BorderPaint::default();
    border.widths[0] = 2f32.to_bits();
    border.widths[2] = 2f32.to_bits();
    let mut style = ComputedStyle::default();
    style.border_style[2] = 3;
    let mut selected = PaintInputs {
        background: pair,
        borders: [Some(pair); 4],
        accent: 0b11111,
        ..PaintInputs::default()
    };
    let mut sides = exact_scene::Sides::default();
    let mut row = |selected: &PaintInputs| {
        paint::<true>(&mut sides, 7, border, &style, Some(selected), false, false)
            .unwrap()
            .unwrap()
    };
    let accent = row(&selected);
    assert_eq!(accent.accent, 0b00011);
    assert_eq!([accent.top_light, accent.top_dark], pair);
    selected.accent = 0;
    let literal = row(&selected);
    assert_eq!(literal.accent, 0);
    assert_eq!([literal.background_light, literal.background_dark], pair);
    assert_eq!([literal.top_light, literal.top_dark], pair);
}
