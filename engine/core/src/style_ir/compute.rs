use super::{
    named, range, tokens, BodyFont, ComputedStyle, CoreFault, Display, InlineStyle, MalformedStyle,
    SelectorState, StyleOperand, StylePropId, StyleSite, StyleValue, TokenWork, GRID_REM,
    INHERITS_COLOR, INHERITS_INSET_VISIBILITY, INSETS_READ,
};
use alloc::vec::Vec;

/// A session's border widths use the same device grid for layout and paint.
/// Only a host that selects the grid links the width calculation.
#[derive(Clone, Copy, Debug)]
pub struct BorderGrid {
    scale: f32,
    resolve: fn(f32, StyleValue) -> StyleValue,
}

impl BorderGrid {
    pub fn new(scale: f32) -> Option<Self> {
        fn resolve(scale: f32, value: StyleValue) -> StyleValue {
            let width = match value {
                StyleValue::Hairline => 1. / scale,
                StyleValue::Factor(bits) => {
                    let width = f32::from_bits(bits);
                    let pixels = width * scale;
                    // Match the kernel's tolerance near integral widths. Positive
                    // f32 values from 2^23 on already have no fractional bits.
                    if pixels == 0. || pixels >= 8_388_608. {
                        return value;
                    }
                    ((pixels + 0.001) as u32).max(1) as f32 / scale
                }
                _ => return value,
            };
            StyleValue::Factor(width.to_bits())
        }
        (scale.is_finite() && scale >= 1.).then_some(Self { scale, resolve })
    }
}

impl StyleSite {
    pub(crate) fn compute(
        &self,
        state: &SelectorState,
        inline: &InlineStyle,
        parent: Option<&ComputedStyle>,
        column: named::FontColumn,
        kind: crate::layout_seam::LayoutKind,
        body: BodyFont,
        work: &TokenWork,
        environment: Option<&crate::layout_seam::insets::Insets>,
        borders: Option<BorderGrid>,
    ) -> Result<ComputedStyle, CoreFault> {
        let safe_area = environment.map(|e| e.values);
        let mut style = ComputedStyle::default();
        style.font_size = body.size.units;
        style.text.precise_size = body.size.precise;
        if let Some(p) = parent {
            style.text = p.text;
            style.text.presence &= !8;
            style.direction = p.direction;
            style.font_size = p.font_size;
        }
        let rules = self.0.as_ref().map_or(&[][..], |ir| ir.rules.as_slice());
        let metadata = kind == crate::layout_seam::LayoutKind::Metadata;
        let mut implied = 0u64;
        if rules.is_empty() && inline.is_empty() {
            if let Some(p) = parent.filter(|p| !p.tokens.is_empty()) {
                style.tokens = tokens::resolve_tokens(Vec::new(), Some(p), work)?;
            }
            if safe_area.is_some() {
                if !metadata {
                    style.inherits |= INHERITS_INSET_VISIBILITY;
                }
                style.inset_hidden = metadata || parent.is_some_and(|p| p.inset_hidden);
            }
        } else {
            const _: () = assert!((StylePropId::LAST.0 as usize) <= 128);
            let mut winners = [None; StylePropId::LAST.0 as usize];
            let mut written_mask = 0u128;
            let mut custom = Vec::new();
            let cascade = rules
                .iter()
                .filter(|r| state.matches(r.selector))
                .map(|r| (r.property.0, r.operand))
                .chain(inline.as_slice().iter().copied());
            for (property, operand) in cascade {
                if property < 0x8000 {
                    let idx = usize::from(property) - 1;
                    winners[idx] = Some(operand);
                    written_mask |= 1u128 << idx;
                } else {
                    custom.try_reserve(1)?;
                    custom.push(tokens::declaration(
                        property & 0x7fff,
                        custom.len(),
                        operand,
                    ));
                }
            }
            if !custom.is_empty() || parent.is_some_and(|p| !p.tokens.is_empty()) {
                style.tokens = tokens::resolve_tokens(custom, parent, work)?;
            }
            let resolve = |style: &ComputedStyle, op| match op {
                StyleOperand::Value(v) | StyleOperand::Implied(v) => Some(v),
                StyleOperand::Var { token, fallback } => style.token(token).or(fallback),
            };
            if safe_area.is_some() {
                let display = winners[usize::from(StylePropId::DISPLAY.0 - 1)]
                    .and_then(|op| resolve(&style, op));
                let hidden_here = metadata || display == Some(StyleValue::Display(Display::None));
                if !hidden_here {
                    style.inherits |= INHERITS_INSET_VISIBILITY;
                }
                style.inset_hidden = hidden_here || parent.is_some_and(|p| p.inset_hidden);
            }
            let mut named = None;
            let mut shorthand = false;
            let mut relative = Vec::new();
            let mut insets_read = 0u16;
            let parent_font = parent.map_or(body.points(), |s| s.text.size(s.font_size));
            let mut mask = written_mask;
            while mask != 0 {
                let i = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let Some(op) = winners[i] else { continue };
                let prop = StylePropId(i as u16 + 1);
                let value = resolve(&style, op);
                if let Some(v) = value.filter(|&v| prop.accepts(v)) {
                    if i < 64 {
                        if matches!(op, StyleOperand::Implied(_)) {
                            implied |= 1 << i;
                        } else {
                            style.written |= 1 << i;
                        }
                    }
                    if let StyleValue::Em(bits) = v {
                        relative.try_reserve(1)?;
                        relative.push((prop, bits));
                        continue;
                    }
                    let v = if let StyleValue::LengthRamp(id) = v {
                        style.named = true;
                        StyleValue::Points(column.length(id, body)?.to_bits())
                    } else if let StyleValue::Rem(bits) = v {
                        style.named = column.tracks_body();
                        let resolved = range::em_length(body.points(), f32::from_bits(bits))?;
                        StyleValue::Points(resolved.to_bits())
                    } else if let StyleValue::Inset(inset) = v {
                        if style.inset_hidden {
                            continue;
                        }
                        let sample = safe_area.ok_or(MalformedStyle)?;
                        insets_read |= 1 << inset.edge;
                        // Preserve the winning padding's source after resolving its length.
                        // The low byte remains the subscription mask.
                        if prop.padding_side() == Some(usize::from(inset.edge)) {
                            insets_read |= 1 << (8 + inset.edge);
                        }
                        let units = sample[usize::from(inset.edge)]
                            .checked_add(inset.adjustment)
                            .ok_or(CoreFault::IntegerOverflow)?;
                        let signed = prop.margin_side().is_some()
                            || prop.scroll_margin()
                            || matches!(
                                prop,
                                StylePropId::TOP
                                    | StylePropId::RIGHT
                                    | StylePropId::BOTTOM
                                    | StylePropId::LEFT
                            );
                        StyleValue::Length(if signed { units } else { units.max(0) })
                    } else {
                        v
                    };
                    match (prop, v) {
                        (StylePropId::FONT_SIZE, _) if let Some(font) = v.named_font() => {
                            named = Some(font)
                        }
                        _ if prop.font_math()
                            && let Some(input) = v.math_input() =>
                        {
                            use crate::layout_seam::insets::{FONT_ROOT, FONT_VIEWPORT};
                            let font = environment
                                .and_then(|e| e.font(input, body.points(), parent_font))
                                .ok_or(MalformedStyle)?;
                            if prop == StylePropId::LINE_HEIGHT {
                                style.apply(
                                    prop,
                                    StyleValue::Points(font.points.to_bits()),
                                    parent_font,
                                )?;
                            } else {
                                style.set_font_points(font.points)?;
                                if !font.reads_parent {
                                    style.inherits &= !2;
                                }
                            }
                            if font.reads_root {
                                insets_read |= u16::from(FONT_ROOT);
                            }
                            if font.reads_viewport {
                                insets_read |= u16::from(FONT_VIEWPORT);
                            }
                        }
                        (StylePropId::FONT_SIZE, StyleValue::Factor(bits)) => {
                            style.set_font_points(parent_font * f32::from_bits(bits))?;
                        }
                        (StylePropId::FONT_SIZE, StyleValue::Points(bits)) => {
                            style.set_font_points(f32::from_bits(bits))?;
                            style.inherits &= !2;
                        }
                        (StylePropId::SHORTHAND, StyleValue::Keyword(on)) => shorthand = on == 1,
                        (p, value)
                            if let Some(grid) = borders
                                && p.border_width_side().is_some() =>
                        {
                            style.apply(p, (grid.resolve)(grid.scale, value), parent_font)?;
                        }
                        (StylePropId::WEIGHT, StyleValue::HeadingWeight) => {
                            if column.heading() != 0 {
                                style.apply(prop, StyleValue::Keyword(column.heading()), 0.)?;
                            }
                        }
                        _ => style.apply(prop, v, parent_font)?,
                    }
                }
            }
            if let Some(font) = named {
                let own_leading =
                    (style.written | implied) & (1 << (StylePropId::LINE_HEIGHT.0 - 1)) != 0;
                column.start(&mut style, font, shorthand, own_leading, body)?;
                style.named = true;
            }
            for (p, multiple) in relative {
                let size = style.text.size(style.font_size);
                let resolved = range::em_length(size, f32::from_bits(multiple))?;
                style.apply(p, StyleValue::Points(resolved.to_bits()), 0.)?;
            }
            if insets_read != 0 {
                style.set_extension(INSETS_READ, StyleValue::Keyword(insets_read))?;
            }
            if !style.tokens.is_empty() && style.grid_columns().is_some() {
                style.named |= column.tracks_body();
                style.set_extension(GRID_REM, StyleValue::Points(body.points().to_bits()))?;
            }
        }
        if metadata {
            style.display = Display::None;
        }
        style.finish_typography(parent)?;
        if parent.is_some_and(|p| !p.tokens.is_empty())
            && style.interactive().is_none()
            && parent.and_then(ComputedStyle::interactive) == Some(false)
        {
            style.set_extension(StylePropId::POINTER_EVENTS, StyleValue::Keyword(0))?;
        }
        style.text.author(
            implied,
            style.written,
            kind,
            style.appearance,
            &mut style.inherits,
        );
        if let Some(p) = parent.filter(|_| style.inherits & INHERITS_COLOR != 0) {
            style.color = p.color;
            style.dark = p.dark;
        }
        Ok(style)
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::{layout_seam::Constraints, CoreSession};

    fn rule(p: StylePropId, v: StyleValue) -> StyleRule {
        StyleRule {
            selector: Selector::default(),
            specificity: 0,
            order: 0,
            property: p,
            operand: StyleOperand::Value(v),
        }
    }

    include!("border_tests.rs");
    include!("literal_tests.rs");

    #[test]
    fn bitmask_cascade_and_mount_memo_match_fresh_styles_and_invalidate() {
        let card = StyleSite::new(
            StyleIr::compile(&[
                rule(StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
                rule(
                    StylePropId::FLEX_DIRECTION,
                    StyleValue::FlexDirection(FlexDirection::Column),
                ),
                rule(StylePropId::PAD_TOP, StyleValue::Length(8 * 64)),
                rule(StylePropId::COLOR, StyleValue::Color(0x1122_33ff)),
                StyleRule {
                    selector: Selector {
                        last_child: true,
                        ..Selector::default()
                    },
                    specificity: 1,
                    order: 1,
                    property: StylePropId::PAD_BOTTOM,
                    operand: StyleOperand::Value(StyleValue::Length(16 * 64)),
                },
            ])
            .unwrap(),
        );
        let empty = StyleSite::default();
        let space = Constraints::new(400 * 64, 800 * 64);
        let mut s = CoreSession::new(1);
        s.set_layout_driver(Some(alloc::boxed::Box::new(
            crate::layout_seam::tests::MockDriver::default(),
        )));
        let (root, c0, c1, leaf0, leaf1) = s
            .turn(|t| {
                let root = t.layout_node(
                    "",
                    None,
                    crate::layout_seam::LayoutKind::Container,
                    space,
                    empty.clone(),
                )?;
                let c0 = t.layout_node(
                    "",
                    Some(root),
                    crate::layout_seam::LayoutKind::Container,
                    Constraints::default(),
                    card.clone(),
                )?;
                let l0 = t.layout_node(
                    "a",
                    Some(c0),
                    crate::layout_seam::LayoutKind::Text,
                    Constraints::default(),
                    empty.clone(),
                )?;
                let c1 = t.layout_node(
                    "",
                    Some(root),
                    crate::layout_seam::LayoutKind::Container,
                    Constraints::default(),
                    card.clone(),
                )?;
                let l1 = t.layout_node(
                    "b",
                    Some(c1),
                    crate::layout_seam::LayoutKind::Text,
                    Constraints::default(),
                    empty.clone(),
                )?;
                Ok((root, c0, c1, l0, l1))
            })
            .unwrap();
        // c0 lost :last-child when c1 mounted; c1 kept :last-child; leaf0 & leaf1 inherit color.
        assert_eq!(
            s.computed_style(c0).unwrap().padding[2],
            StyleValue::Length(0)
        );
        assert_eq!(
            s.computed_style(c1).unwrap().padding[2],
            StyleValue::Length(16 * 64)
        );
        assert_eq!(s.computed_style(leaf0).unwrap().color, 0x1122_33ff);
        assert_eq!(
            *s.computed_style(leaf0).unwrap(),
            *s.computed_style(leaf1).unwrap()
        );
        // Changing body font invalidates the mount memo and propagates cleanly.
        let body20 = BodyFont::at(20.).unwrap().unwrap();
        s.turn(|t| t.set_body_font(&[root], body20)).unwrap();
        let c2 = s
            .turn(|t| {
                t.layout_node(
                    "",
                    Some(root),
                    crate::layout_seam::LayoutKind::Container,
                    Constraints::default(),
                    card.clone(),
                )
            })
            .unwrap();
        assert_eq!(s.computed_style(c2).unwrap().font_size, 20 * 64);
    }

    #[test]
    fn length_ramp_wire_checks_the_row_and_property() {
        let value = StyleValue::LengthRamp(0);
        let ir = StyleIr::compile(&[rule(StylePropId::WIDTH, value)]).unwrap();
        let encoded = ir.encode().unwrap();
        assert_eq!(ir.rules, StyleIr::decode(&encoded).unwrap().rules);
        assert!(StyleIr::compile(&[rule(StylePropId::FONT_SIZE, value)]).is_err());
        assert!(
            StyleIr::compile(&[rule(StylePropId::WIDTH, StyleValue::LengthRamp(u8::MAX))]).is_err()
        );
    }

    #[test]
    fn rem_line_height_preserves_the_multiple_and_rejects_invalid_operands() {
        let prop = StylePropId::LINE_HEIGHT;
        let value = literal::value(prop, literal::Literal::Str("1.5rem")).unwrap();
        assert_eq!(value, StyleValue::Rem(1.5f32.to_bits()));
        for operand in [value, StyleValue::Math(1)] {
            let ir = StyleIr::compile(&[rule(prop, operand)]).unwrap();
            assert_eq!(
                StyleIr::decode(&ir.encode().unwrap()).unwrap().rules,
                ir.rules
            );
        }
        assert!(StyleIr::compile(&[rule(prop, StyleValue::Math(0))]).is_err());
        for n in [-1., f32::NAN, f32::INFINITY] {
            assert!(StyleIr::compile(&[rule(prop, StyleValue::Rem(n.to_bits()))]).is_err());
        }
    }

    #[test]
    fn rem_length_resolves_against_root_body_font_and_roundtrips_wire() {
        let parsed = literal::value(StylePropId::MAX_WIDTH, literal::Literal::Str("42rem"))
            .expect("42rem should parse");
        assert_eq!(parsed, StyleValue::Rem(42.0f32.to_bits()));
        let ir = StyleIr::compile(&[rule(StylePropId::MAX_WIDTH, parsed)]).unwrap();
        let encoded = ir.encode().unwrap();
        let decoded = StyleIr::decode(&encoded).unwrap();
        assert_eq!(ir.rules, decoded.rules);
        let site = StyleSite::new(decoded);
        let mut s = CoreSession::new(1);
        s.set_layout_driver(Some(alloc::boxed::Box::new(
            crate::layout_seam::tests::MockDriver::default(),
        )));
        let _node = s
            .turn(|t| {
                t.layout_node(
                    "",
                    None,
                    crate::layout_seam::LayoutKind::Container,
                    Constraints::new(1000 * 64, 1000 * 64),
                    site,
                )
            })
            .unwrap();
        let parsed_w = literal::value(StylePropId::WIDTH, literal::Literal::Str("10rem"))
            .expect("10rem should parse");
        let ir_w = StyleIr::compile(&[rule(StylePropId::WIDTH, parsed_w)]).unwrap();
        let node_w = s
            .turn(|t| {
                t.layout_node(
                    "",
                    None,
                    crate::layout_seam::LayoutKind::Container,
                    Constraints::new(1000 * 64, 1000 * 64),
                    StyleSite::new(ir_w),
                )
            })
            .unwrap();
        assert_eq!(
            s.computed_style(node_w).unwrap().width,
            StyleValue::Points((10.0f32 * BodyFont::default().points()).to_bits())
        );
        // `font-size` in `rem` resolves against root body font rather than hitting the `em` suffix arm.
        let parsed_fs = literal::value(StylePropId::FONT_SIZE, literal::Literal::Str("0.66rem"))
            .expect("0.66rem font-size should parse");
        assert_eq!(parsed_fs, StyleValue::Rem(0.66f32.to_bits()));
        let ir_fs = StyleIr::compile(&[rule(StylePropId::FONT_SIZE, parsed_fs)]).unwrap();
        let node_fs = s
            .turn(|t| {
                t.layout_node(
                    "",
                    None,
                    crate::layout_seam::LayoutKind::Text,
                    Constraints::new(1000 * 64, 1000 * 64),
                    StyleSite::new(ir_fs),
                )
            })
            .unwrap();
        let expected_pts = 0.66f32 * BodyFont::default().points();
        let expected_units = (f64::from(expected_pts) * 64.0).round() as i32;
        assert_eq!(s.computed_style(node_fs).unwrap().font_size, expected_units);
    }
}

impl ComputedStyle {
    /// A single scrolling axis takes precedence over the layout of the children.
    pub fn horizontal_scroll(&self) -> bool {
        // Layout computes visible (0) opposite hidden (1) as auto (3).
        // Clip (4) leaves it visible. Scroll (2) is always explicit.
        match self.overflow {
            [2 | 3, 0 | 1 | 4] | [0, 1] => true,
            [1 | 4, 2 | 3] | [1, 0] => false,
            _ => self.display == Display::Flex && self.flex_direction == super::FlexDirection::Row,
        }
    }

    pub fn justify_items(&self) -> Option<u16> {
        match self.extension(StylePropId::JUSTIFY_ITEMS) {
            Some(StyleValue::Keyword(code)) => Some(code),
            _ => None,
        }
    }

    pub fn grid_columns(&self) -> Option<u32> {
        match self.extension(StylePropId::GRID_COLUMNS) {
            Some(StyleValue::GridColumns(id)) => Some(id),
            _ => None,
        }
    }

    pub fn grid_column(&self) -> Option<[u32; 2]> {
        match self.extension(StylePropId::GRID_COLUMN) {
            Some(StyleValue::GridPlacement(pair)) => Some(pair),
            _ => None,
        }
    }

    pub fn grid_row(&self) -> Option<[u32; 2]> {
        match self.extension(StylePropId::GRID_ROW) {
            Some(StyleValue::GridPlacement(pair)) => Some(pair),
            _ => None,
        }
    }

    pub fn grid_rem(&self) -> f32 {
        match self.extension(GRID_REM) {
            Some(StyleValue::Points(bits)) => f32::from_bits(bits),
            _ => 16.,
        }
    }
}
