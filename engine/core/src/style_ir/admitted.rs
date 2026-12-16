//! What a box's style may carry that reaches layout, read from admission itself: a
//! check that generates every restyle the layout driver can be handed draws from this
//! table, and fails when a property it lists was never generated.
use super::*;

/// One value of each form a declaration takes, and each enumerated value of a form.
fn candidates() -> Vec<StyleValue> {
    use StyleValue as V;
    let mut out = alloc::vec![
        V::Length(0),
        V::Length(12 * 64),
        V::Percent(50_00),
        V::Auto,
        V::Calc(CalcExpr {
            length: 6 * 64,
            basis_points: 25_00,
        }),
        V::Color(0xff00_00ff),
        V::Factor(0.5f32.to_bits()),
        V::Factor(2f32.to_bits()),
        V::HeadingWeight,
        V::Hairline,
        V::CappedFont(0, 12f32.to_bits()),
        V::Em(0.875f32.to_bits()),
        V::Points(12.123f32.to_bits()),
        // A declared column template, which the driver resolves by its ID, and a count.
        V::GridColumns(1),
        V::Integer(2),
    ];
    out.extend([Display::Block, Display::Flex, Display::None, Display::Grid].map(V::Display));
    out.extend(FlexDirection::BY_TAG.map(V::FlexDirection));
    out.extend([Direction::Ltr, Direction::Rtl].map(V::Direction));
    out.extend(
        [
            Align::Start,
            Align::Center,
            Align::End,
            Align::Stretch,
            Align::FlexStart,
            Align::FlexEnd,
            Align::Baseline,
        ]
        .map(V::Align),
    );
    out.extend((0..=10).chain([700]).map(V::Keyword));
    out.extend((0..2).filter(|&id| named::valid(id)).map(V::NamedFont));
    out
}

/// Each property admission accepts, with each candidate value it accepts that, as a
/// box's one declaration, changes what the layout driver is handed. A property with
/// no such value is not listed: no restyle of it reaches layout.
pub fn layout_values() -> Vec<(StylePropId, StyleValue)> {
    let column = named::FontColumn::default().with_named(Some(named::NAMED_STYLES));
    let plain = StyleSite::default();
    let state = SelectorState::default();
    let inline = InlineStyle::default();
    let kind = crate::layout_seam::LayoutKind::Container;
    let body = BodyFont::default();
    let work = TokenWork::default();
    let Ok(base) = plain.compute(&state, &inline, None, column, kind, body, &work, None, None)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for id in 1..=StylePropId::LAST.0 {
        let property = StylePropId(id);
        for value in candidates() {
            if !property.accepts(value) || property.admission_gap(value, false).is_some() {
                continue;
            }
            let rule = StyleRule {
                selector: Selector::default(),
                specificity: 1,
                order: 0,
                property,
                operand: StyleOperand::Value(value),
            };
            let Ok(program) = StyleIr::compile(&[rule]) else {
                continue;
            };
            let site = StyleSite::new(program);
            let styled = site.compute(&state, &inline, None, column, kind, body, &work, None, None);
            if styled.is_ok_and(|styled| !styled.layout_equal(&base)) {
                out.push((property, value));
            }
        }
    }
    out
}
