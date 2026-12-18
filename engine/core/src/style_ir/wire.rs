use super::*;

impl FlexDirection {
    pub(super) const BY_TAG: [Self; 4] = [
        Self::Row,
        Self::Column,
        Self::RowReverse,
        Self::ColumnReverse,
    ];
}

impl StyleValue {
    /// The scene identity of a closed border width or style, preserved at equal geometry.
    pub fn edge_scalar(self) -> Option<u32> {
        match self {
            Self::Factor(bits) => Some(bits),
            Self::Keyword(k) => Some(k.into()),
            // Negative widths are invalid and u32::MAX denotes a cleared declaration.
            Self::Hairline => Some((-1f32).to_bits()),
            _ => None,
        }
    }
}

// SIR1, rule count, body length; each declaration has a u16 byte length.
// All operands are packed little-endian values and are read without casts.
fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8], CoreFault> {
    let (value, rest) = input.split_at_checked(len).ok_or(MalformedStyle)?;
    *input = rest;
    Ok(value)
}
fn bytes<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], CoreFault> {
    take(input, N)?.try_into().map_err(|_| MalformedStyle)
}
fn byte(input: &mut &[u8]) -> Result<u8, CoreFault> {
    Ok(bytes::<1>(input)?[0])
}
fn short(input: &mut &[u8]) -> Result<u16, CoreFault> {
    Ok(u16::from_le_bytes(bytes(input)?))
}
fn read_value(tag: u8, input: &mut &[u8]) -> Result<StyleValue, CoreFault> {
    use StyleValue as V;
    Ok(match tag {
        1 => V::Length(i32::from_le_bytes(bytes(input)?)),
        30 => V::ControllerMargin(i32::from_le_bytes(bytes(input)?)),
        33 => V::ControllerPadding(
            i32::from_le_bytes(bytes(input)?),
            i32::from_le_bytes(bytes(input)?),
        ),
        2 => V::Percent(i32::from_le_bytes(bytes(input)?)),
        3 => V::Auto,
        4 => V::Color(u32::from_le_bytes(bytes(input)?)),
        5 => V::Display(
            *[Display::Block, Display::Flex, Display::None, Display::Grid]
                .get(byte(input)? as usize)
                .ok_or(MalformedStyle)?,
        ),
        6 => V::FlexDirection(
            *FlexDirection::BY_TAG
                .get(byte(input)? as usize)
                .ok_or(MalformedStyle)?,
        ),
        7 => V::Align(
            *[
                Align::Start,
                Align::Center,
                Align::End,
                Align::Stretch,
                Align::FlexStart,
                Align::FlexEnd,
                Align::Baseline,
            ]
            .get(byte(input)? as usize)
            .ok_or(MalformedStyle)?,
        ),
        8 => V::Direction(
            *[Direction::Ltr, Direction::Rtl]
                .get(byte(input)? as usize)
                .ok_or(MalformedStyle)?,
        ),
        12 => V::Keyword(short(input)?),
        14 => V::NamedFont(short(input)?),
        29 => V::LengthRamp(byte(input)?),
        28 => V::CappedFont(short(input)?, u32::from_le_bytes(bytes(input)?)),
        15 => V::HeadingWeight,
        32 => V::Hairline,
        18 => V::ColorRole(byte(input)?),
        19 => V::ColorPair([
            u32::from_le_bytes(bytes(input)?),
            u32::from_le_bytes(bytes(input)?),
        ]),
        16 => V::Em(u32::from_le_bytes(bytes(input)?)),
        17 => V::Points(u32::from_le_bytes(bytes(input)?)),
        20 => V::GridColumns(u32::from_le_bytes(bytes(input)?)),
        21 => V::Integer(u32::from_le_bytes(bytes(input)?)),
        22 => V::Inset(InsetLength {
            edge: byte(input)?,
            adjustment: i32::from_le_bytes(bytes(input)?),
        }),
        23 => V::Ratio([
            u32::from_le_bytes(bytes(input)?),
            u32::from_le_bytes(bytes(input)?),
        ]),
        24 => V::AutoRatio([
            u32::from_le_bytes(bytes(input)?),
            u32::from_le_bytes(bytes(input)?),
        ]),
        25 => V::Math(u32::from_le_bytes(bytes(input)?)),
        31 => V::MathPx(short(input)?, bytes(input)?),
        26 => V::Rem(u32::from_le_bytes(bytes(input)?)),
        27 => V::GridPlacement([
            u32::from_le_bytes(bytes(input)?),
            u32::from_le_bytes(bytes(input)?),
        ]),
        13 => V::Factor(u32::from_le_bytes(bytes(input)?)),
        9 if byte(input)? == 1 => V::Calc(CalcExpr {
            length: i32::from_le_bytes(bytes(input)?),
            basis_points: i32::from_le_bytes(bytes(input)?),
        }),
        _ => return Err(MalformedStyle),
    })
}
fn read_rule(input: &mut &[u8]) -> Result<StyleRule, CoreFault> {
    let n = short(input)?;
    let mut r = take(input, usize::from(n))?;
    let specificity = short(&mut r)?;
    let order = u32::from_le_bytes(bytes(&mut r)?);
    let property = StylePropId(short(&mut r)?);
    let flags = byte(&mut r)?;
    if flags & !15 != 0 {
        return Err(MalformedStyle);
    }
    let selector = Selector {
        hover: flags & 1 != 0,
        focus: flags & 2 != 0,
        last_child: flags & 4 != 0,
        attribute: if flags & 8 != 0 {
            Some((short(&mut r)?, short(&mut r)?))
        } else {
            None
        },
    };
    let tag = byte(&mut r)?;
    let operand = if tag == 10 {
        let token = short(&mut r)?;
        let tag = byte(&mut r)?;
        StyleOperand::Var {
            token,
            fallback: if tag != 0 {
                Some(read_value(tag, &mut r)?)
            } else {
                None
            },
        }
    } else {
        if tag == 11 {
            StyleOperand::Implied(read_value(byte(&mut r)?, &mut r)?)
        } else {
            StyleOperand::Value(read_value(tag, &mut r)?)
        }
    };
    if !r.is_empty() {
        return Err(MalformedStyle);
    }
    let rule = StyleRule {
        selector,
        specificity,
        order,
        property,
        operand,
    };
    rule.validate()?;
    Ok(rule)
}
fn write_value(out: &mut Vec<u8>, value: StyleValue) {
    use StyleValue as V;
    let mut word = |tag, bits: u32| {
        out.push(tag);
        out.extend_from_slice(&bits.to_le_bytes());
    };
    match value {
        V::Length(x) => word(1, x as u32),
        V::ControllerMargin(x) => word(30, x as u32),
        V::ControllerPadding(outer, inner) => {
            word(33, outer as u32);
            out.extend_from_slice(&inner.to_le_bytes());
        }
        V::Percent(x) => word(2, x as u32),
        V::Auto => out.push(3),
        V::Color(x) => word(4, x),
        V::Display(d) => out.extend_from_slice(&[5, d as u8]),
        V::FlexDirection(d) => out.extend_from_slice(&[6, d as u8]),
        V::Align(a) => out.extend_from_slice(&[7, a as u8]),
        V::Direction(d) => out.extend_from_slice(&[8, d as u8]),
        V::Keyword(k) => {
            out.push(12);
            out.extend_from_slice(&k.to_le_bytes());
        }
        V::LengthRamp(id) => out.extend_from_slice(&[29, id]),
        V::NamedFont(id) => {
            out.push(14);
            out.extend_from_slice(&id.to_le_bytes());
        }
        V::CappedFont(id, bits) => {
            out.push(28);
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&bits.to_le_bytes());
        }
        V::HeadingWeight => out.push(15),
        V::Hairline => out.push(32),
        V::ColorRole(id) => out.extend_from_slice(&[18, id]),
        V::ColorPair([light, dark]) => {
            out.push(19);
            out.extend_from_slice(&light.to_le_bytes());
            out.extend_from_slice(&dark.to_le_bytes());
        }
        V::Em(bits) => word(16, bits),
        V::Points(bits) => word(17, bits),
        V::Inset(inset) => {
            out.extend_from_slice(&[22, inset.edge]);
            out.extend_from_slice(&inset.adjustment.to_le_bytes());
        }
        V::GridColumns(id) => word(20, id),
        V::Integer(id) => word(21, id),
        V::Factor(bits) => word(13, bits),
        V::Calc(c) => {
            out.extend_from_slice(&[9, 1]);
            out.extend_from_slice(&c.length.to_le_bytes());
            out.extend_from_slice(&c.basis_points.to_le_bytes());
        }
        V::Ratio([w, h]) | V::AutoRatio([w, h]) => {
            out.push(if matches!(value, V::Ratio(_)) { 23 } else { 24 });
            out.extend_from_slice(&w.to_le_bytes());
            out.extend_from_slice(&h.to_le_bytes());
        }
        V::Math(id) => word(25, id),
        V::MathPx(id, bits) => {
            out.push(31);
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&bits);
        }
        V::Rem(bits) => word(26, bits),
        V::GridPlacement([a, b]) => {
            out.push(27);
            out.extend_from_slice(&a.to_le_bytes());
            out.extend_from_slice(&b.to_le_bytes());
        }
    }
}
// The sorted inverse index follows the declarations. Each entry contains an
// input code and a zero-based rule ordinal. Both are little-endian u32s.
fn input_code(input: Input) -> u32 {
    match input {
        Input::Hover => 0,
        Input::Focus => 1,
        Input::Last => 2,
        Input::Attribute(k) => 0x10000 + u32::from(k),
    }
}
fn subscription(entry: &[u8]) -> Result<(Input, usize), CoreFault> {
    let mut cursor = entry;
    let code = u32::from_le_bytes(bytes(&mut cursor)?);
    let input = match code {
        0 => Input::Hover,
        1 => Input::Focus,
        2 => Input::Last,
        0x10000..=0x1ffff => Input::Attribute(code as u16),
        _ => return Err(MalformedStyle),
    };
    Ok((input, u32::from_le_bytes(bytes(&mut cursor)?) as usize))
}
fn indexed(index: &[u8], target: (Input, usize)) -> Result<bool, CoreFault> {
    let (mut low, mut high) = (0, index.len() / 8);
    while low < high {
        let mid = low + (high - low) / 2;
        match subscription(&index[mid * 8..])?.cmp(&target) {
            core::cmp::Ordering::Less => low = mid + 1,
            core::cmp::Ordering::Greater => high = mid,
            core::cmp::Ordering::Equal => return Ok(true),
        }
    }
    Ok(false)
}
impl StyleIr {
    pub fn encode(&self) -> Result<Vec<u8>, CoreFault> {
        let mut out = Vec::new();
        out.try_reserve(12)?;
        out.extend_from_slice(b"SIR1");
        out.extend_from_slice(
            &u32::try_from(self.rules.len())
                .map_err(|_| MalformedStyle)?
                .to_le_bytes(),
        );
        out.extend_from_slice(&[0; 4]);
        for rule in &self.rules {
            out.try_reserve(32)?;
            let start = out.len();
            out.extend_from_slice(&[0; 2]);
            out.extend_from_slice(&rule.specificity.to_le_bytes());
            out.extend_from_slice(&rule.order.to_le_bytes());
            out.extend_from_slice(&rule.property.0.to_le_bytes());
            let s = rule.selector;
            out.push(
                u8::from(s.hover)
                    | u8::from(s.focus) << 1
                    | u8::from(s.last_child) << 2
                    | u8::from(s.attribute.is_some()) << 3,
            );
            if let Some((k, v)) = s.attribute {
                out.extend_from_slice(&k.to_le_bytes());
                out.extend_from_slice(&v.to_le_bytes());
            }
            match rule.operand {
                StyleOperand::Value(v) => write_value(&mut out, v),
                StyleOperand::Implied(v) => {
                    out.push(11);
                    write_value(&mut out, v);
                }
                StyleOperand::Var { token, fallback } => {
                    out.push(10);
                    out.extend_from_slice(&token.to_le_bytes());
                    if let Some(v) = fallback {
                        write_value(&mut out, v);
                    } else {
                        out.push(0);
                    }
                }
            }
            let len = (out.len() - start - 2) as u16;
            out[start..start + 2].copy_from_slice(&len.to_le_bytes());
        }
        out.try_reserve(
            self.subscriptions
                .len()
                .checked_mul(8)
                .ok_or(MalformedStyle)?,
        )?;
        for &(input, rule) in &self.subscriptions {
            out.extend_from_slice(&input_code(input).to_le_bytes());
            out.extend_from_slice(&(rule as u32).to_le_bytes());
        }
        let len = u32::try_from(out.len() - 12).map_err(|_| MalformedStyle)?;
        out[8..12].copy_from_slice(&len.to_le_bytes());
        Ok(out)
    }
    pub(crate) fn validate(mut input: &[u8]) -> Result<(usize, &[u8]), CoreFault> {
        if take(&mut input, 4)? != b"SIR1" {
            return Err(MalformedStyle);
        }
        let count = u32::from_le_bytes(bytes(&mut input)?) as usize;
        let len = u32::from_le_bytes(bytes(&mut input)?) as usize;
        if len != input.len() {
            return Err(MalformedStyle);
        }
        let mut index = input;
        let mut expected = 0usize;
        let mut previous = None;
        for _ in 0..count {
            let rule = read_rule(&mut index)?;
            let rank = (rule.specificity, rule.order);
            if previous.is_some_and(|p| p > rank) {
                return Err(MalformedStyle);
            }
            previous = Some(rank);
            expected = expected
                .checked_add(rule.selector.inputs().count())
                .ok_or(MalformedStyle)?;
        }
        if expected.checked_mul(8) != Some(index.len()) {
            return Err(MalformedStyle);
        }
        let mut previous = None;
        for entry in index.chunks_exact(8) {
            let sub = subscription(entry)?;
            if previous.is_some_and(|p| p >= sub) || sub.1 >= count {
                return Err(MalformedStyle);
            }
            previous = Some(sub);
        }
        if expected != 0 {
            let mut rules = input;
            for i in 0..count {
                for key in read_rule(&mut rules)?.selector.inputs() {
                    if !indexed(index, (key, i))? {
                        return Err(MalformedStyle);
                    }
                }
            }
        }
        Ok((count, input))
    }
    pub fn decode(input: &[u8]) -> Result<Self, CoreFault> {
        let (count, mut cursor) = Self::validate(input)?;
        let mut rules = Vec::new();
        rules.try_reserve_exact(count)?;
        for _ in 0..count {
            rules.push(read_rule(&mut cursor)?);
        }
        let mut subscriptions = Vec::new();
        subscriptions.try_reserve_exact(cursor.len() / 8)?;
        for entry in cursor.chunks_exact(8) {
            subscriptions.push(subscription(entry)?);
        }
        Ok(Self {
            rules,
            subscriptions,
        })
    }

    /// Bounded binary `StyleIr` decode (`LLP 1210.000` D1.3, `1190/shipped-ir`):
    /// checks byte and rule ceilings before allocating or validating rules.
    pub fn decode_bounded(
        input: &[u8],
        max_bytes: usize,
        max_rules: usize,
    ) -> Result<Self, CoreFault> {
        if input.len() > max_bytes {
            return Err(CoreFault::BudgetExceeded);
        }
        if input.len() < 12 || &input[..4] != b"SIR1" {
            return Err(CoreFault::MalformedStyle);
        }
        let count = u32::from_le_bytes([input[4], input[5], input[6], input[7]]) as usize;
        if count > max_rules {
            return Err(CoreFault::BudgetExceeded);
        }
        Self::decode(input)
    }

    /// Strict bounded decode for untrusted `Sandboxed` (`X3WD`) widgets (16 KiB, 64 rules).
    pub fn decode_sandboxed(input: &[u8]) -> Result<Self, CoreFault> {
        Self::decode_bounded(input, 16_384, 64)
    }
}

#[test]
fn linked_lengths_round_trip_only_on_sizes_and_positions_with_a_finite_term() {
    let size = |id, px: f64| StyleValue::MathPx(id, px.to_le_bytes());
    let value = size(7, -17.375);
    let mut encoded = Vec::new();
    write_value(&mut encoded, value);
    assert_eq!(read_value(encoded[0], &mut &encoded[1..]), Ok(value));
    assert!(read_value(encoded[0], &mut &encoded[1..10]).is_err());
    for property in [
        StylePropId::HEIGHT,
        StylePropId::WIDTH,
        StylePropId::TOP,
        StylePropId::RIGHT,
        StylePropId::BOTTOM,
        StylePropId::LEFT,
        StylePropId::FONT_SIZE,
    ] {
        assert!(property.accepts(value));
    }
    assert!(!StylePropId::PAD_TOP.accepts(value));
    assert!(!StylePropId::WIDTH.accepts(size(0, 1.)));
    assert!(!StylePropId::WIDTH.accepts(size(1, f64::INFINITY)));
    assert!(core::mem::size_of::<StyleValue>() <= 12);
}

#[test]
fn controller_padding_requires_two_distances_and_a_side() {
    let value = StyleValue::ControllerPadding(1024, 1280);
    let mut encoded = Vec::new();
    write_value(&mut encoded, value);
    assert_eq!(read_value(encoded[0], &mut &encoded[1..]), Ok(value));
    assert!(read_value(encoded[0], &mut &encoded[1..8]).is_err());
    for side in [StylePropId::PAD_LEFT, StylePropId::PAD_RIGHT] {
        assert!(side.accepts(value));
        assert!(!side.accepts(StyleValue::ControllerPadding(-1, 0)));
        assert!(!side.accepts(StyleValue::ControllerPadding(0, -1)));
    }
    assert!(!StylePropId::PAD_TOP.accepts(value));
    assert!(!StylePropId::MARGIN_LEFT.accepts(value));
}
