//! Closed choices retain the same style values as literal declarations.
use exact_core::style_ir::{literal, CalcExpr, StylePropId as P, StyleValue as V};
use exact_kernel_style::{Dimension, RowValue, StyleId, StyleProps};

pub(super) fn supports(p: P) -> bool {
    p.limit().is_some()
        || p.scroll_spacing()
        || p.padding_side().is_some()
        || p.margin_side().is_some()
        || p.border_style_side().is_some()
        || p.border_width_side().is_some()
        || matches!(
            p,
            P::WIDTH
                | P::HEIGHT
                | P::ROW_GAP
                | P::COLUMN_GAP
                | P::TOP
                | P::RIGHT
                | P::BOTTOM
                | P::LEFT
                | P::FLEX_BASIS
                | P::SHRINK
                | P::FLEX_GROW
                | P::BOX_SIZING
                | P::APPEARANCE
                | P::FLEX_DIRECTION
                | P::WRAP
                | P::ALIGN
                | P::ALIGN_SELF
                | P::JUSTIFY_ITEMS
                | P::ALIGN_CONTENT
                | P::JUSTIFY
                | P::DISPLAY
                | P::OVERFLOW_X
                | P::POSITION
                | P::WHITE_SPACE
                | P::TEXT_OVERFLOW
                | P::TEXT_DECORATION_LINE
                | P::TEXT_TRANSFORM
                | P::OPACITY
        )
}

fn units(n: f32, scale: f64) -> Option<i32> {
    let scaled = f64::from(n) * scale;
    let rounded = scaled.round();
    if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&rounded) {
        return None;
    }
    let result = rounded as i32;
    ((f64::from(result) / scale) as f32 == n).then_some(result)
}

pub(super) fn lower(
    p: P,
    k: StyleId,
    patch: &StyleProps,
    original: &exact_plan::Value,
) -> Option<V> {
    if let Some((unit, n)) = patch.relative.get(k) {
        use exact_kernel_style::style::relative::Unit;
        return match unit {
            Unit::Hairline if p.border_width_side().is_some() => Some(V::Hairline),
            Unit::Em if p.accepts_font_relative(n) => Some(V::Em(n.to_bits())),
            Unit::Rem if p.accepts_font_relative(n) => Some(V::Rem(n.to_bits())),
            _ => None,
        };
    }
    Some(match patch.get(k) {
        RowValue::Dimension(d) => match d {
            Dimension::Auto => V::Auto,
            Dimension::Intrinsic(size) => literal::value(p, literal::Literal::Str(size.name()))?,
            Dimension::Points(n) => units(n, 64.)
                .map(V::Length)
                .or_else(|| literal::fractional_points(p, n))?,
            Dimension::Percent(n) => {
                if let Some(s) = original.as_str().and_then(|s| s.trim().strip_suffix('%')) {
                    let bits = literal::basis_points(s.strip_prefix('-').unwrap_or(s))?;
                    V::Percent(if s.starts_with('-') {
                        bits.checked_neg()?
                    } else {
                        bits
                    })
                } else {
                    V::Percent(units(n, 100.)?)
                }
            }
            Dimension::Env(edge, points) => match units(points, 64.) {
                Some(adjustment) => V::Inset(exact_core::style_ir::InsetLength {
                    adjustment,
                    edge: edge as u8,
                }),
                None => V::Math(super::math::intern(d)),
            },
            Dimension::Region(..)
            | Dimension::Segment(..)
            | Dimension::Compare(_)
            | Dimension::Viewport(..) => V::Math(super::math::intern(d)),
            Dimension::Calc(percent, points) => match (units(points, 64.), units(percent, 100.)) {
                (Some(length), Some(basis_points)) => V::Calc(CalcExpr {
                    length,
                    basis_points,
                }),
                _ => V::Math(super::math::intern(d)),
            },
        },
        RowValue::Number(n)
            if p == P::SHRINK
                || p == P::FLEX_GROW
                || p == P::OPACITY
                || (p.border_width_side().is_some()
                    && exact_core::layout_seam::point_units(n as f32).is_ok()) =>
        {
            literal::value(p, literal::Literal::Number(n))?
        }
        RowValue::Number(n) if p == P::ROW_GAP || p == P::COLUMN_GAP => {
            V::Length(units(n as f32, 64.)?)
        }
        RowValue::Enum(word) => literal::value(p, literal::Literal::Str(word))?,
        _ => return None,
    })
}
