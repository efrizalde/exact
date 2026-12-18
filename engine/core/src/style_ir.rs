//! A plan supplies each subject's compiled rule set. One immutable program can
//! be shared by all instances of a row template.
const INHERITS_COLOR: u16 = 1;
const INHERITS_INSET_VISIBILITY: u16 = 1 << 12;

mod compute;
pub use compute::BorderGrid;
mod controls;
mod tokens;
mod typography;
mod wire;
use crate::CoreFault::{self, MalformedStyle};
use alloc::{rc::Rc, vec::Vec};
pub use typography::{apply_text_transform, TypographyRows};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct StylePropId(pub u16);
impl StylePropId {
    pub const WIDTH: Self = Self(1);
    pub const HEIGHT: Self = Self(2);
    pub const COLOR: Self = Self(3);
    pub const FONT_SIZE: Self = Self(4);
    pub const DIRECTION: Self = Self(5);
    pub const DISPLAY: Self = Self(6);
    pub const FLEX_DIRECTION: Self = Self(7);
    pub const ALIGN: Self = Self(8);
    pub const PADDING: Self = Self(9);
    pub const GAP: Self = Self(10);
    pub const BORDER: Self = Self(11);
    pub const BOX_SIZING: Self = Self(12);
    pub const SHRINK: Self = Self(13);
    pub const POSITION: Self = Self(14);
    pub const TEXT_ALIGN: Self = Self(15);
    pub const WEIGHT: Self = Self(16);
    pub const APPEARANCE: Self = Self(17);
    pub const SHORTHAND: Self = Self(18);
    pub const TOP: Self = Self(19);
    pub const RIGHT: Self = Self(20);
    pub const BOTTOM: Self = Self(21);
    pub const LEFT: Self = Self(22);
    pub const WRAP: Self = Self(23);
    pub const ROW_GAP: Self = Self(24);
    pub const COLUMN_GAP: Self = Self(25);
    pub const JUSTIFY: Self = Self(26);
    pub const ALIGN_CONTENT: Self = Self(27);
    pub const PAD_TOP: Self = Self(28);
    pub const PAD_RIGHT: Self = Self(29);
    pub const PAD_BOTTOM: Self = Self(30);
    pub const PAD_LEFT: Self = Self(31);
    pub const BORDER_WIDTH_TOP: Self = Self(36);
    pub const BORDER_WIDTH_RIGHT: Self = Self(37);
    pub const BORDER_WIDTH_BOTTOM: Self = Self(38);
    pub const BORDER_WIDTH_LEFT: Self = Self(39);
    pub const BORDER_STYLE_TOP: Self = Self(40);
    pub const BORDER_STYLE_RIGHT: Self = Self(41);
    pub const BORDER_STYLE_BOTTOM: Self = Self(42);
    pub const BORDER_STYLE_LEFT: Self = Self(43);
    pub const MIN_WIDTH: Self = Self(32);
    pub const MIN_HEIGHT: Self = Self(33);
    pub const MAX_WIDTH: Self = Self(34);
    pub const MAX_HEIGHT: Self = Self(35);
    pub const ALIGN_SELF: Self = Self(44);
    pub const OVERFLOW_X: Self = Self(45);
    pub const OVERFLOW_Y: Self = Self(46);
    pub const FLEX_GROW: Self = Self(47);
    pub const FLEX_BASIS: Self = Self(48);
    pub const MARGIN_TOP: Self = Self(49);
    pub const MARGIN_RIGHT: Self = Self(50);
    pub const MARGIN_BOTTOM: Self = Self(51);
    pub const MARGIN_LEFT: Self = Self(52);
    pub const LINE_HEIGHT: Self = Self(53);
    pub const FONT_STYLE: Self = Self(54);
    pub const FONT_VARIANT_NUMERIC: Self = Self(55);
    pub const FONT_FAMILY: Self = Self(56);
    pub const GRID_COLUMNS: Self = Self(57);
    pub const LETTER_SPACING: Self = Self(58);
    pub const LINE_CLAMP: Self = Self(59);
    pub const WHITE_SPACE: Self = Self(60);
    pub const TEXT_OVERFLOW: Self = Self(61);
    pub const TEXT_DECORATION: Self = Self(62);
    pub const TEXT_DECORATION_LINE: Self = Self::TEXT_DECORATION;
    pub const POINTER_EVENTS: Self = Self(63);
    pub const OPACITY: Self = Self(64);
    pub const SCROLL_SNAP_TYPE: Self = Self(65);
    pub const SCROLL_SNAP_ALIGN: Self = Self(66);
    pub const ASPECT_RATIO: Self = Self(67);
    pub const OVERFLOW_WRAP: Self = Self(68);
    pub const HYPHENS: Self = Self(69);
    pub const TEXT_WRAP_STYLE: Self = Self(70);
    pub const TEXT_TRANSFORM: Self = Self(71);
    pub const GRID_COLUMN: Self = Self(72);
    pub const GRID_ROW: Self = Self(73);
    pub const SAFE_AREA: Self = Self(74);
    pub const SCROLLBAR_WIDTH: Self = Self(75);
    pub const SCROLL_PADDING: [Self; 4] = [Self(76), Self(77), Self(78), Self(79)];
    pub const SCROLL_MARGIN: [Self; 4] = [Self(80), Self(81), Self(82), Self(83)];
    pub const JUSTIFY_ITEMS: Self = Self(84);
    pub const TEXT_BOX_TRIM: Self = Self(85);
    pub const TEXT_BOX_EDGE: Self = Self(86);
    pub const FIELD_SIZING: Self = Self(87);
    const LAST: Self = if cfg!(any(not(exact_core_product), exact_button_metrics)) {
        Self::BUTTON_STYLE
    } else {
        Self::FIELD_SIZING
    };
    pub fn font_math(self) -> bool {
        matches!(self, Self::FONT_SIZE | Self::LINE_HEIGHT)
    }
    pub fn scroll_spacing(self) -> bool {
        (Self::SCROLL_PADDING[0]..=Self::SCROLL_MARGIN[3]).contains(&self)
    }
    pub fn scroll_margin(self) -> bool {
        (Self::SCROLL_MARGIN[0]..=Self::SCROLL_MARGIN[3]).contains(&self)
    }
    pub fn margin_side(self) -> Option<usize> {
        self.side(Self::MARGIN_TOP)
    }
    fn side(self, first: Self) -> Option<usize> {
        self.0
            .checked_sub(first.0)
            .filter(|&n| n < 4)
            .map(usize::from)
    }
    pub fn limit(self) -> Option<(usize, usize)> {
        match self {
            Self::MIN_WIDTH => Some((0, 0)),
            Self::MIN_HEIGHT => Some((0, 1)),
            Self::MAX_WIDTH => Some((1, 0)),
            Self::MAX_HEIGHT => Some((1, 1)),
            _ => None,
        }
    }
    pub fn border_width_side(self) -> Option<usize> {
        self.side(Self::BORDER_WIDTH_TOP)
    }
    pub fn border_style_side(self) -> Option<usize> {
        self.side(Self::BORDER_STYLE_TOP)
    }

    pub fn padding_side(self) -> Option<usize> {
        self.side(Self::PAD_TOP)
    }
    pub fn admission_gap(self, value: StyleValue, control: bool) -> Option<&'static str> {
        (control && self == Self::APPEARANCE && value == StyleValue::Keyword(1))
            .then_some("layout.native-control-size")
    }
    pub fn custom(token: u16) -> Result<Self, CoreFault> {
        if token >= 0x8000 {
            return Err(MalformedStyle);
        }
        Ok(Self(token | 0x8000))
    }
    /// Properties whose computed length can depend on the box's resolved font.
    pub fn font_relative_length(self) -> bool {
        self.limit().is_some()
            || self.scroll_spacing()
            || self.padding_side().is_some()
            || self.margin_side().is_some()
            || matches!(
                self,
                Self::WIDTH
                    | Self::HEIGHT
                    | Self::TOP
                    | Self::RIGHT
                    | Self::BOTTOM
                    | Self::LEFT
                    | Self::FLEX_BASIS
                    | Self::ROW_GAP
                    | Self::COLUMN_GAP
                    | Self::LETTER_SPACING
            )
    }
    /// Whether a font-relative or point length on this property admits `n`.
    pub fn accepts_font_relative(self, n: f32) -> bool {
        let signed = self.margin_side().is_some()
            || self.scroll_margin()
            || matches!(
                self,
                Self::TOP | Self::RIGHT | Self::BOTTOM | Self::LEFT | Self::LETTER_SPACING
            );
        self.font_relative_length() && n.is_finite() && (n >= 0. || signed)
    }
    fn accepts(self, v: StyleValue) -> bool {
        use StyleValue::*;
        if let MathPx(id, bits) = v {
            return matches!(
                self,
                Self::WIDTH | Self::HEIGHT | Self::TOP | Self::RIGHT | Self::BOTTOM | Self::LEFT
            ) && id != 0
                && f64::from_le_bytes(bits).is_finite();
        }
        if let LengthRamp(id) = v {
            return self.font_relative_length() && named::valid_length(id);
        }
        if let (Self::FONT_SIZE, Points(bits))
        | (Self::FONT_SIZE | Self::SHRINK | Self::FLEX_GROW, Factor(bits)) = (self, v)
        {
            let number = f32::from_bits(bits);
            return number.is_finite() && number >= 0.;
        }
        if let Em(bits) | Points(bits) = v {
            return self.accepts_font_relative(f32::from_bits(bits));
        }
        if let Inset(inset) = v {
            return inset.edge < 4
                && (self.scroll_spacing()
                    || self.padding_side().is_some()
                    || self.margin_side().is_some()
                    || self.limit().is_some()
                    || matches!(
                        self,
                        Self::WIDTH
                            | Self::HEIGHT
                            | Self::TOP
                            | Self::RIGHT
                            | Self::BOTTOM
                            | Self::LEFT
                            | Self::FLEX_BASIS
                    ));
        }
        match self {
            Self::FONT_STYLE | Self::FONT_VARIANT_NUMERIC => matches!(v, Keyword(0..=1)),
            Self::FONT_FAMILY => matches!(v, Keyword(_)),
            Self::GRID_COLUMNS => matches!(v, GridColumns(1..)),
            Self::GRID_COLUMN | Self::GRID_ROW => match v {
                GridPlacement([start, end]) => {
                    let valid = |code: u32| -> bool {
                        match code >> 30 {
                            0 => (code & 0x3fff_ffff) == 0,
                            1 => {
                                let line = (code & 0xffff) as i16;
                                line != 0
                            }
                            2 => {
                                let span = (code & 0xffff) as u16;
                                span != 0
                            }
                            _ => false,
                        }
                    };
                    valid(start) && valid(end)
                }
                _ => false,
            },
            Self::LETTER_SPACING => {
                matches!(v, Factor(bits) | Rem(bits) if f32::from_bits(bits).is_finite())
            }
            Self::LINE_CLAMP => matches!(v, Integer(_)),
            Self::WHITE_SPACE => matches!(v, Keyword(0..=4)),
            Self::TEXT_OVERFLOW => matches!(v, Keyword(0..=1)),
            Self::TEXT_DECORATION => matches!(v, Keyword(0..=3)),
            Self::POINTER_EVENTS => matches!(v, Keyword(0..=1)),
            p if p.scroll_spacing() => {
                matches!(v, Length(_) | Rem(_) | Auto | Calc(_))
                    || (!p.scroll_margin() && matches!(v, Percent(_)))
            }
            Self::SCROLL_SNAP_TYPE => matches!(v, Keyword(0..=6)),
            Self::SAFE_AREA => matches!(v, Keyword(0..=63)),
            Self::SCROLL_SNAP_ALIGN => matches!(v, Keyword(0..=15)),
            Self::SCROLLBAR_WIDTH | Self::OVERFLOW_WRAP | Self::HYPHENS => {
                matches!(v, Keyword(0..=2))
            }
            #[cfg(any(not(exact_core_product), exact_button_metrics))]
            Self::CONTROL_SIZE => matches!(v, Keyword(1..=3)),
            #[cfg(exact_button_metrics)]
            Self::BUTTON_STYLE => matches!(v, Keyword(1..=12)),
            Self::TEXT_WRAP_STYLE | Self::FIELD_SIZING => matches!(v, Keyword(0..=1)),
            Self::TEXT_TRANSFORM | Self::TEXT_BOX_TRIM => matches!(v, Keyword(0..=3)),
            Self::TEXT_BOX_EDGE => matches!(v, Keyword(0..=6)),
            Self::ASPECT_RATIO => match v {
                Auto => true,
                Ratio([w, h]) | AutoRatio([w, h]) => {
                    let (w, h) = (f32::from_bits(w), f32::from_bits(h));
                    w.is_finite() && h.is_finite() && w >= 0.0 && h >= 0.0
                }
                _ => false,
            },
            Self::OPACITY => matches!(
                v,
                Factor(bits) if f32::from_bits(bits).is_finite()
                    && (0.0..=1.0).contains(&f32::from_bits(bits))
            ),
            Self::LINE_HEIGHT => match v {
                Length(n) => n >= 0,
                Factor(bits) | Rem(bits) => {
                    f32::from_bits(bits).is_finite() && f32::from_bits(bits) >= 0.
                }
                Auto | Math(1..) => true,
                _ => false,
            },
            Self::PAD_LEFT | Self::PAD_RIGHT if matches!(v, ControllerPadding(0.., 0..)) => true,
            Self::MARGIN_TOP | Self::MARGIN_LEFT | Self::MARGIN_RIGHT
                if matches!(v, ControllerMargin(0..)) =>
            {
                true
            }
            Self::TOP
            | Self::RIGHT
            | Self::BOTTOM
            | Self::LEFT
            | Self::MARGIN_TOP
            | Self::MARGIN_RIGHT
            | Self::MARGIN_BOTTOM
            | Self::MARGIN_LEFT => {
                matches!(
                    v,
                    Length(_) | Percent(_) | Auto | Calc(_) | Math(1..) | Rem(_)
                )
            }
            Self::WIDTH | Self::HEIGHT | Self::FLEX_BASIS => {
                matches!(
                    v,
                    Length(_) | Percent(_) | Auto | Calc(_) | Math(1..) | Keyword(0..=2) | Rem(_)
                )
            }
            Self::MIN_WIDTH | Self::MIN_HEIGHT | Self::MAX_WIDTH | Self::MAX_HEIGHT => {
                matches!(
                    v,
                    Length(_) | Percent(_) | Auto | Calc(_) | Math(1..) | Rem(_)
                )
            }
            Self::FONT_SIZE if v.named_font().is_some() => true,
            Self::GAP
            | Self::ROW_GAP
            | Self::COLUMN_GAP
            | Self::PADDING
            | Self::PAD_TOP
            | Self::PAD_RIGHT
            | Self::PAD_BOTTOM
            | Self::PAD_LEFT => {
                matches!(v, Length(_) | Percent(_) | Calc(_) | Math(1..) | Rem(_))
            }
            Self::FONT_SIZE if matches!(v, Math(1..)) => true,
            Self::BORDER | Self::FONT_SIZE => {
                matches!(v, Length(_) | Percent(_) | Calc(_) | Rem(_))
            }
            Self::COLOR => matches!(v, Color(_) | ColorPair(_) | ColorRole(1..)),
            Self::DISPLAY => matches!(v, Display(_)),
            Self::FLEX_DIRECTION => matches!(v, FlexDirection(_)),
            Self::JUSTIFY | Self::ALIGN_CONTENT => matches!(v, Keyword(0..=9)),
            p if p.border_width_side().is_some() => {
                matches!(v, Hairline)
                    || matches!(v, Factor(bits) if f32::from_bits(bits).is_finite() && f32::from_bits(bits)>=0.)
            }
            p if p.border_style_side().is_some() => matches!(v, Keyword(0..=5)),
            Self::ALIGN_SELF => matches!(v, Keyword(0..=8)),
            Self::JUSTIFY_ITEMS => matches!(v, Keyword(1..=8)),
            Self::OVERFLOW_X | Self::OVERFLOW_Y => matches!(v, Keyword(0..=4)),
            Self::WRAP => matches!(v, Keyword(0..=2)),
            Self::ALIGN => matches!(v, Align(_)),
            Self::DIRECTION => matches!(v, Direction(_)),
            Self::WEIGHT => matches!(v, Keyword(1..=1000) | HeadingWeight),
            Self::TEXT_ALIGN => matches!(v, Keyword(1..=6)),
            Self::APPEARANCE => matches!(v, Keyword(1..=2)),
            Self::POSITION => matches!(v, Keyword(0..=3)),
            Self::BOX_SIZING | Self::SHORTHAND => matches!(v, Keyword(0 | 1)),
            Self(id) => id >= 0x8000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalcExpr {
    pub length: i32,
    pub basis_points: i32,
}
impl CalcExpr {
    /// Lengths use 1/64 px and 10,000 basis points equal 100%.
    pub fn evaluate(self, basis: i32) -> Result<i32, CoreFault> {
        i32::try_from(self.wide(basis)).map_err(|_| CoreFault::IntegerOverflow)
    }
    /// The value before it is held to 32 bits: no length and share overflow 64.
    fn wide(self, basis: i32) -> i64 {
        i64::from(self.length) + i64::from(basis) * i64::from(self.basis_points) / 10_000
    }
}
fn font_share(points: f32, basis_points: i32) -> f64 {
    f64::from(points) * f64::from(basis_points) / 10_000.
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Block,
    Flex,
    None,
    Grid,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexDirection {
    Row,
    Column,
    RowReverse,
    ColumnReverse,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
    FlexStart,
    FlexEnd,
    Baseline,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Ltr,
    Rtl,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsetLength {
    pub adjustment: i32,
    pub edge: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleValue {
    Length(i32),
    /// A grouped list’s first-section or card margin with the column’s unmounted fallback.
    ControllerMargin(i32),
    /// Outer margin fallback and inner text inset in layout units.
    ControllerPadding(i32, i32),
    Percent(i32),
    Auto,
    Color(u32),
    /// One plus the generated host colour-role ordinal.
    ColorRole(u8),
    ColorPair([u32; 2]),
    Display(Display),
    FlexDirection(FlexDirection),
    Align(Align),
    Direction(Direction),
    Calc(CalcExpr),
    Keyword(u16),
    Factor(u32),
    NamedFont(u16),
    /// A named size capped in points (positive, finite f32 bits).
    CappedFont(u16, u32),
    HeadingWeight,
    /// One physical pixel in the host display grid (LLP 1115.000 D10.3).
    Hairline,
    /// A template in the session layout driver’s selected table.
    GridColumns(u32),
    Integer(u32),
    Inset(InsetLength),
    Em(u32),
    Points(u32),
    Ratio([u32; 2]),
    AutoRatio([u32; 2]),
    /// A host-interned CSS math or environment expression (`min()`, `max()`, `clamp()`, `env()`).
    Math(u32),
    /// A linked size or position calculation with one finite px input (little-endian f64).
    MathPx(u16, [u8; 8]),
    /// Root-font-relative length (`rem`), stored as `f32` bits.
    Rem(u32),
    /// Index into the schema's lengths at each body size.
    LengthRamp(u8),
    /// Packed numeric CSS grid placement `[start, end]`: top 2 bits tag (`0=Auto, 1=Line(i16), 2=Span(u16)`).
    GridPlacement([u32; 2]),
}
impl StyleValue {
    pub fn length(self, basis: i32) -> Result<Option<i32>, CoreFault> {
        match self {
            Self::Auto => Ok(None),
            Self::Length(x) => Ok(Some(x)),
            Self::Points(bits) => {
                let n = f32::from_bits(bits);
                let units = crate::layout_seam::point_units(n.abs())?;
                Ok(Some(if n.is_sign_negative() { -units } else { units }))
            }
            Self::Percent(p) => CalcExpr {
                length: 0,
                basis_points: p,
            }
            .evaluate(basis)
            .map(Some),
            Self::Calc(c) => c.evaluate(basis).map(Some),
            _ => Err(MalformedStyle),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleOperand {
    Value(StyleValue),
    Implied(StyleValue),
    Var {
        token: u16,
        fallback: Option<StyleValue>,
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selector {
    pub hover: bool,
    pub focus: bool,
    pub last_child: bool,
    pub attribute: Option<(u16, u16)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyleRule {
    pub selector: Selector,
    pub specificity: u16,
    pub order: u32,
    pub property: StylePropId,
    pub operand: StyleOperand,
}
impl StyleOperand {
    pub fn binding(value: StyleValue, written: bool) -> Self {
        if written {
            Self::Value(value)
        } else {
            Self::Implied(value)
        }
    }
}
impl StyleRule {
    pub fn initial_content_box() -> Self {
        Self {
            selector: Default::default(),
            specificity: 0,
            order: 0,
            property: StylePropId::BOX_SIZING,
            operand: StyleOperand::Implied(StyleValue::Keyword(0)),
        }
    }
    fn validate(self) -> Result<(), CoreFault> {
        self.property.validate_operand(self.operand)
    }
}
impl StylePropId {
    fn validate_operand(self, operand: StyleOperand) -> Result<(), CoreFault> {
        if !(Self::WIDTH.0..=Self::LAST.0).contains(&self.0) && self.0 < 0x8000 {
            return Err(MalformedStyle);
        }
        let value = match operand {
            StyleOperand::Value(v) | StyleOperand::Implied(v) => Some(v),
            StyleOperand::Var { token, fallback } => {
                StylePropId::custom(token)?;
                fallback
            }
        };
        if value.is_some_and(|v| !self.accepts(v)) {
            return Err(MalformedStyle);
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Input {
    Hover,
    Focus,
    Last,
    Attribute(u16),
}
impl Selector {
    fn inputs(self) -> impl Iterator<Item = Input> {
        [
            self.hover.then_some(Input::Hover),
            self.focus.then_some(Input::Focus),
            self.last_child.then_some(Input::Last),
            self.attribute.map(|a| Input::Attribute(a.0)),
        ]
        .into_iter()
        .flatten()
    }
}
#[derive(Clone, Copy, Debug)]
pub enum StateChange {
    Hover(bool),
    Focus(bool),
    Attribute(u16, Option<u16>),
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SelectorState {
    hover: bool,
    focus: bool,
    last: bool,
    attrs: Vec<(u16, u16)>,
}
fn copy_slice<T: Copy>(slice: &[T]) -> Result<Vec<T>, CoreFault> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(slice.len())?;
    copy.extend_from_slice(slice);
    Ok(copy)
}
impl SelectorState {
    pub(crate) fn try_copy(&self) -> Result<Self, CoreFault> {
        Ok(Self {
            attrs: copy_slice(&self.attrs)?,
            hover: self.hover,
            focus: self.focus,
            last: self.last,
        })
    }
    fn matches(&self, s: Selector) -> bool {
        (!s.hover || self.hover)
            && (!s.focus || self.focus)
            && (!s.last_child || self.last)
            && s.attribute.is_none_or(|pair| self.attrs.contains(&pair))
    }
    fn set(&mut self, input: Input, value: Option<u16>) -> Result<bool, CoreFault> {
        let flag = match input {
            Input::Hover => &mut self.hover,
            Input::Focus => &mut self.focus,
            Input::Last => &mut self.last,
            Input::Attribute(k) => {
                if let Some(i) = self.attrs.iter().position(|p| p.0 == k) {
                    if value == Some(self.attrs[i].1) {
                        return Ok(false);
                    }
                    if let Some(v) = value {
                        self.attrs[i].1 = v;
                    } else {
                        self.attrs.swap_remove(i);
                    }
                } else if let Some(v) = value {
                    self.attrs.try_reserve(1)?;
                    self.attrs.push((k, v));
                } else {
                    return Ok(false);
                }
                return Ok(true);
            }
        };
        Ok(core::mem::replace(flag, value.is_some()) != value.is_some())
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct StyleIr {
    rules: Vec<StyleRule>,
    // Inverse of rule -> inputs. A non-subscribed event never enters the cascade.
    subscriptions: Vec<(Input, usize)>,
}
impl StyleIr {
    pub fn compile(rules: &[StyleRule]) -> Result<Self, CoreFault> {
        for rule in rules {
            rule.validate()?;
        }
        let mut sorted = Vec::new();
        sorted.try_reserve_exact(rules.len())?;
        sorted.extend_from_slice(rules);
        // Stable declaration order, including ties in a single declaration block.
        sorted.sort_by_key(|r| (r.specificity, r.order));
        let mut subscriptions = Vec::new();
        for (i, rule) in sorted.iter().enumerate() {
            for input in rule.selector.inputs() {
                subscriptions.try_reserve(1)?;
                subscriptions.push((input, i));
            }
        }
        subscriptions.sort_unstable();
        Ok(Self {
            rules: sorted,
            subscriptions,
        })
    }
    fn subscribers(&self, input: Input) -> &[(Input, usize)] {
        let start = self.subscriptions.partition_point(|s| s.0 < input);
        let end = self.subscriptions.partition_point(|s| s.0 <= input);
        &self.subscriptions[start..end]
    }
}

/// Typed inline declarations supplied by live scalar bindings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct InlineStyle(Vec<(u16, StyleOperand)>);
impl InlineStyle {
    pub(crate) fn try_copy(&self) -> Result<Self, CoreFault> {
        Ok(Self(copy_slice(&self.0)?))
    }
    pub(crate) fn get(&self, p: StylePropId) -> Option<StyleOperand> {
        self.0
            .binary_search_by_key(&p.0, |pair| pair.0)
            .ok()
            .map(|i| self.0[i].1)
    }
    pub(crate) fn set(
        &mut self,
        p: StylePropId,
        value: Option<StyleOperand>,
    ) -> Result<bool, CoreFault> {
        if let Some(v) = value {
            p.validate_operand(v)?;
        } else if !(StylePropId::WIDTH.0..=StylePropId::LAST.0).contains(&p.0) && p.0 < 0x8000 {
            return Err(MalformedStyle);
        }
        match (self.0.binary_search_by_key(&p.0, |pair| pair.0), value) {
            (Ok(i), Some(v)) => Ok(core::mem::replace(&mut self.0[i].1, v) != v),
            (Ok(i), None) => {
                self.0.remove(i);
                Ok(true)
            }
            (Err(i), Some(v)) => {
                // Room for the declaration and no more: most boxes have one or two.
                self.0.try_reserve_exact(1)?;
                self.0.insert(i, (p.0, v));
                Ok(true)
            }
            (Err(_), None) => Ok(false),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleSite(Option<Rc<StyleIr>>);
impl StyleSite {
    pub fn new(program: StyleIr) -> Self {
        if program.rules.is_empty() {
            Self::default()
        } else {
            Self(Some(Rc::new(program)))
        }
    }
    fn update(
        &self,
        state: &mut SelectorState,
        input: Input,
        value: Option<u16>,
    ) -> Result<bool, CoreFault> {
        let subscribers = self.0.as_ref().map_or(&[][..], |ir| ir.subscribers(input));
        if subscribers.is_empty() {
            state.set(input, value)?;
            return Ok(false);
        }
        let ir = self.0.as_ref().expect("subscribed program");
        // Only this input changes. A matching conjunction can therefore only
        // enter or leave when its own predicate changes.
        let mut next = state.try_copy()?;
        if !next.set(input, value)? {
            return Ok(false);
        }
        let changed = subscribers.iter().any(|&(_, i)| {
            let selector = ir.rules[i].selector;
            state.matches(selector) != next.matches(selector)
        });
        *state = next;
        Ok(changed)
    }
    pub(crate) fn event(
        &self,
        state: &mut SelectorState,
        change: StateChange,
    ) -> Result<bool, CoreFault> {
        let (input, value) = match change {
            StateChange::Hover(on) => (Input::Hover, on.then_some(1)),
            StateChange::Focus(on) => (Input::Focus, on.then_some(1)),
            StateChange::Attribute(k, v) => (Input::Attribute(k), v),
        };
        self.update(state, input, value)
    }
    pub(crate) fn ptr_key(&self) -> usize {
        self.0.as_ref().map_or(0, |ir| Rc::as_ptr(ir) as usize)
    }
    pub(crate) fn last(&self, state: &mut SelectorState, last: bool) -> Result<bool, CoreFault> {
        self.update(state, Input::Last, last.then_some(1))
    }
}
/// The session's body font in binary32 points (LLP 1069.000 D3): a root's size, the base of its
/// relative sizes and lengths, and what its descendants inherit. The host reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyFont {
    size: range::Ranged,
    #[cfg(any(test, exact_material_type))]
    material: Option<[u32; named::MATERIAL_SP.len()]>,
}
#[derive(Default)]
pub(crate) struct TokenWork(#[cfg(debug_assertions)] pub core::cell::Cell<u64>);

impl TokenWork {
    #[inline]
    fn visit(&self) {
        #[cfg(debug_assertions)]
        self.0.set(self.0.get() + 1);
    }
}

/// A border as a host paints it, a side at a time from the top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BorderPaint {
    /// Each side's painted width as bits, zero where it is not painted.
    pub widths: [u32; 4],
    /// Each painted side's light and dark colour.
    pub colours: [(u32, u32); 4],
    /// The painted sides whose colour is a role, which a scene row cannot carry.
    pub roles: u8,
}
impl BorderPaint {
    pub fn painted(&self) -> bool {
        self.widths != [0; 4]
    }
    /// Each side's width in points and its light and dark colour, as a host paints them;
    /// `None` where no side is painted. A painted side whose colour is a role is refused,
    /// because a paint row cannot carry a role; a product host whose platform carries roles
    /// publishes such a side as a colour role beside the paint instead.
    pub fn sides(&self) -> Result<Option<[(f32, u32, u32); 4]>, &'static str> {
        if !self.painted() {
            return Ok(None);
        }
        if self.roles != 0 {
            return Err("border needs a scene colour role");
        }
        Ok(Some(core::array::from_fn(|i| {
            let (light, dark) = self.colours[i];
            (f32::from_bits(self.widths[i]), light, dark)
        })))
    }
}

/// Inherited presence and values used by the scene’s font and paragraph rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextPresentation {
    pub face: TextFace,
    presence: u8,
    pub start: named::FontStart,
    pub(crate) precise_size: u32,
    /// The alignment a box computes, authored or not.
    pub alignment: u8,
    pub weight: u16,
}
mod face;
pub use face::TextFace;
const _: () = assert!(core::mem::size_of::<TextPresentation>() == 20);
impl TextPresentation {
    pub fn font(self) -> bool {
        self.presence & 1 != 0
    }
    pub fn colour(self) -> bool {
        self.presence & 2 != 0
    }
    pub fn ink(self, light: u32, dark: u32) -> [u32; 2] {
        if self.role_ink() {
            [0; 2]
        } else if self.paired_ink() {
            [light, dark]
        } else {
            [light; 2]
        }
    }
    pub fn role_ink(self) -> bool {
        self.presence & 16 != 0
    }
    pub fn paired_ink(self) -> bool {
        self.presence & 32 != 0
    }
    pub(crate) fn ink_flags(self) -> u8 {
        (self.presence & (16 | 32)) >> 1
    }
    pub fn directed(self) -> bool {
        self.presence & 4 != 0
    }
    pub fn own_weight(self) -> bool {
        self.presence & 8 != 0
    }
    pub fn aligned(self) -> bool {
        self.presence & 64 != 0
    }
    /// A text row is authored by the nearest box that declares it, and only when its
    /// author wrote the declaration: a declaration the compiler implied decides the row
    /// and authors nothing. A native control keeps the platform's rows, so a colour,
    /// size, weight, alignment, leading or face it does not write is stopped at the
    /// control boundary rather than inherited from above.
    fn author(
        &mut self,
        implied: u64,
        written: u64,
        kind: crate::layout_seam::LayoutKind,
        appearance: u8,
        inherits: &mut u16,
    ) {
        use crate::layout_seam::LayoutKind as K;
        use StylePropId as P;
        /// The keyword of `appearance: none`.
        const PLAIN: u8 = 2;
        let control = match kind {
            K::Button => true,
            K::Field | K::TextArea => appearance != PLAIN,
            _ => false,
        };
        let bit = |p: StylePropId| 1u64 << (p.0 - 1);
        let stopped = |p: StylePropId| control && written & bit(p) == 0;
        let unauthored =
            |p: StylePropId, bounded: bool| implied & bit(p) != 0 || (bounded && stopped(p));
        // A label paints the resolved colour, including a grouped header's
        // default. Only a native control needs to supply its own ink.
        if stopped(P::COLOR) {
            self.presence &= !(2 | 16 | 32);
            *inherits &= !INHERITS_COLOR;
        }
        if unauthored(P::FONT_SIZE, true) {
            self.presence &= !1;
        }
        if unauthored(P::WEIGHT, true) {
            self.weight = 0;
        }
        if stopped(P::WEIGHT) {
            self.start.weight = 0;
            self.start.weight_said = false;
            *inherits &= !32;
        }
        if written & bit(P::WEIGHT) == 0 {
            self.presence &= !8;
        }
        if written & bit(P::TEXT_ALIGN) != 0 {
            self.presence |= 64;
        } else if unauthored(P::TEXT_ALIGN, true) {
            self.presence &= !64;
        }
        if stopped(P::TEXT_ALIGN) {
            self.alignment = 0;
            *inherits &= !16;
        }
        if stopped(P::LINE_HEIGHT) {
            self.start.leading = 0;
            self.start.leading_kind = named::LeadingKind::Fallback;
            *inherits &= !64;
        }
        if stopped(P::FONT_STYLE) {
            self.face.slant = 0;
            *inherits &= !(1 << 7);
        }
        if stopped(P::FONT_VARIANT_NUMERIC) {
            self.face.numeric = 0;
            *inherits &= !(1 << 8);
        }
        if stopped(P::FONT_FAMILY) {
            self.face.family = 0;
            *inherits &= !(1 << 9);
        }
        if unauthored(P::DIRECTION, false) {
            self.presence &= !4;
        }
    }
    pub fn size(self, fixed: i32) -> f32 {
        range::points(fixed, self.precise_size)
    }
    pub fn scene_weight(self, heading: bool) -> u16 {
        if heading {
            0
        } else if self.weight != 0 {
            self.weight
        } else if self.start.weight != 0 && self.start.weight != 400 {
            self.start.weight
        } else {
            0
        }
    }
    /// The alignment the scene's row carries: none unless an author wrote an alignment or
    /// a direction, and under a written direction the computed alignment resolved.
    pub fn alignment(self, direction: Direction) -> u32 {
        let rtl = direction == Direction::Rtl;
        if !self.aligned() && !self.directed() {
            return 0;
        }
        match self.alignment {
            0 | 5 if self.directed() => {
                if rtl {
                    3
                } else {
                    1
                }
            }
            6 => {
                if rtl {
                    1
                } else {
                    3
                }
            }
            code => u32::from(code),
        }
    }
    pub(crate) fn flags(self) -> u8 {
        (self.presence & !(16 | 32))
            | u8::from(self.start != Default::default()) << 4
            | u8::from(self.precise_size != 0) << 5
            | u8::from(self.face != TextFace::default() || self.ink_flags() != 0) << 7
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputedStyle {
    pub text: TextPresentation,
    pub appearance: u8,
    pub limits: [[StyleValue; 2]; 2],
    pub width: StyleValue,
    pub height: StyleValue,
    pub padding: [StyleValue; 4],
    pub margin: [StyleValue; 4],
    pub gap: [StyleValue; 2],
    pub justify: u16,
    pub align_content: u16,
    pub align_self: u16,
    pub overflow: [u16; 2],
    pub border: StyleValue,
    pub border_style: [u8; 4],
    pub border_width: [u32; 4],
    /// Literal RGBA or a one-based schema ordinal when the text has role ink.
    pub color: u32,
    pub dark: u32,
    pub font_size: i32,
    pub direction: Direction,
    pub display: Display,
    pub flex_direction: FlexDirection,
    pub align: Align,
    pub wrap: u16,
    pub border_box: bool,
    pub relative: bool,
    pub position: u8,
    /// Quantized opacity (`255` = `1.0`).
    pub(super) opacity_u8: u8,
    pub insets: [StyleValue; 4],
    pub(crate) shrink_bits: u32,
    pub(crate) grow_bits: u32,
    pub flex_basis: StyleValue,
    written: u64,
    pub(crate) inherits: u16,
    /// Named styles and root-relative lengths read the body even under a fixed font.
    pub(crate) named: bool,
    inset_hidden: bool,
    tokens: Vec<(u16, Option<StyleValue>)>,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<ComputedStyle>() <= 384);
impl Default for ComputedStyle {
    fn default() -> Self {
        Self {
            limits: [[StyleValue::Auto; 2]; 2],
            width: StyleValue::Auto,
            height: StyleValue::Auto,
            padding: [StyleValue::Length(0); 4],
            margin: [StyleValue::Length(0); 4],
            gap: [StyleValue::Length(0); 2],
            justify: 0,
            align_content: 0,
            align_self: 0,
            overflow: [0; 2],
            border: StyleValue::Length(0),
            border_style: [0; 4],
            border_width: [3.0f32.to_bits(); 4],
            color: 0x000000ff,
            dark: 0,
            font_size: 16 * 64,
            direction: Direction::Ltr,
            display: Display::Block,
            flex_direction: FlexDirection::Row,
            align: Align::Stretch,
            wrap: 0,
            border_box: true,
            relative: false,
            position: 0,
            opacity_u8: 255,
            insets: [StyleValue::Auto; 4],
            shrink_bits: 1f32.to_bits(),
            grow_bits: 0f32.to_bits(),
            flex_basis: StyleValue::Auto,
            text: Default::default(),
            appearance: 0,
            written: 0,
            inherits: 4095,
            named: false,
            inset_hidden: false,
            tokens: Vec::new(),
        }
    }
}
const INSETS_READ: StylePropId = StylePropId(0x7fff);
const GRID_REM: StylePropId = StylePropId(0x7ffe);

impl ComputedStyle {
    pub(crate) fn inset_readers(&self) -> u8 {
        match self.extension(INSETS_READ) {
            Some(StyleValue::Keyword(mask)) => mask as u8,
            _ => 0,
        }
    }
    /// Only these edges can depend on the nearest controller at layout time.
    pub fn reads_controller_margins(&self) -> bool {
        use StyleValue::{ControllerMargin, ControllerPadding};
        matches!(self.margin[0], ControllerMargin(_))
            || matches!(self.margin[1], ControllerMargin(_))
            || matches!(self.margin[3], ControllerMargin(_))
            || matches!(self.padding[1], ControllerPadding(..))
            || matches!(self.padding[3], ControllerPadding(..))
    }
    /// Padding that uses its own edge's window inset, in layout units.
    pub fn window_inset_padding(&self) -> [Option<i32>; 4] {
        let Some(StyleValue::Keyword(mask)) = self.extension(INSETS_READ) else {
            return [None; 4];
        };
        core::array::from_fn(|edge| match self.padding[edge] {
            StyleValue::Length(units) if mask & (1 << (8 + edge)) != 0 => Some(units),
            _ => None,
        })
    }

    pub fn painted_border(&self) -> [f32; 4] {
        core::array::from_fn(|i| {
            if self.border_style[i] >= 2 {
                f32::from_bits(self.border_width[i])
            } else {
                0.
            }
        })
    }
    /// The border a host paints, resolved as a paint is built from it: each painted side's
    /// width and its light and dark colour. A side in the current colour takes the box's
    /// colour, or its pair, where a concrete colour was resolved (authored or implied, e.g.
    /// `<hr>`'s implied `-exact-separator` resolved to a literal light/dark pair), and is a
    /// role otherwise; an inset side takes its shade, which is the same whatever the box's colour.
    pub fn border_paint(&self) -> BorderPaint {
        let mut paint = BorderPaint::default();
        for (i, w) in self.painted_border().into_iter().enumerate() {
            if w == 0. {
                continue;
            }
            paint.widths[i] = w.to_bits();
            if self.border_style[i] == 3 {
                paint.colours[i] = named::INSET_SHADES[i];
            } else if !self.text.role_ink() && (self.text.colour() || self.text.paired_ink()) {
                let [light, dark] = self.text.ink(self.color, self.dark);
                paint.colours[i] = (light, dark);
            } else {
                paint.roles |= 1 << i;
            }
        }
        paint
    }
    /// Take a size the box computed, whatever computed it: the range answers each
    /// ([`range::font_size`]), and a size outside it refuses the turn where it is made.
    fn set_font(&mut self, points: f64) -> Result<(), CoreFault> {
        let size = range::font_size(points)?;
        self.font_size = size.units;
        self.text.presence |= 1;
        self.text.precise_size = size.precise;
        Ok(())
    }
    /// Take a size computed in binary32: a named style's at the body, or an `em`'s.
    fn set_font_points(&mut self, size: f32) -> Result<(), CoreFault> {
        self.set_font(f64::from(size))
    }
    pub fn shrink(&self) -> f32 {
        f32::from_bits(self.shrink_bits)
    }
    pub fn grow(&self) -> f32 {
        f32::from_bits(self.grow_bits)
    }
    pub fn written(&self, property: StylePropId) -> bool {
        (1..=64).contains(&property.0) && self.written & (1 << (property.0 - 1)) != 0
    }
    pub(crate) fn try_copy(&self) -> Result<Self, CoreFault> {
        Ok(Self {
            tokens: copy_slice(&self.tokens)?,
            ..*self
        })
    }
    pub(crate) fn layout_equal(&self, other: &Self) -> bool {
        // Properties whose authored-vs-implied presence changes default box sizing or
        // scroll overflow even when their computed value equals the initial value.
        const LAYOUT_WRITTEN: u64 = (1 << (StylePropId::WIDTH.0 - 1))
            | (1 << (StylePropId::HEIGHT.0 - 1))
            | (1 << (StylePropId::MIN_WIDTH.0 - 1))
            | (1 << (StylePropId::MAX_WIDTH.0 - 1))
            | (1 << (StylePropId::DISPLAY.0 - 1))
            | (1 << (StylePropId::BOX_SIZING.0 - 1))
            | (1 << (StylePropId::OVERFLOW_Y.0 - 1))
            | (1 << (StylePropId::PADDING.0 - 1))
            | (1 << (StylePropId::PAD_TOP.0 - 1))
            | (1 << (StylePropId::PAD_RIGHT.0 - 1))
            | (1 << (StylePropId::PAD_BOTTOM.0 - 1))
            | (1 << (StylePropId::PAD_LEFT.0 - 1))
            | (1 << (StylePropId::MARGIN_TOP.0 - 1))
            | (1 << (StylePropId::MARGIN_RIGHT.0 - 1))
            | (1 << (StylePropId::MARGIN_BOTTOM.0 - 1))
            | (1 << (StylePropId::MARGIN_LEFT.0 - 1));
        (self.written & LAYOUT_WRITTEN) == (other.written & LAYOUT_WRITTEN)
            && self.limits == other.limits
            && self.width == other.width
            && self.height == other.height
            && self.padding == other.padding
            && self.margin == other.margin
            && self.justify == other.justify
            && self.overflow == other.overflow
            && self.align_self == other.align_self
            && self.align_content == other.align_content
            && self.gap == other.gap
            && self.border_style == other.border_style
            && self.border_width == other.border_width
            && self.border == other.border
            && self.display == other.display
            && self.font_size == other.font_size
            && self.text.precise_size == other.text.precise_size
            && self.text.weight == other.text.weight
            && self.text.face == other.text.face
            && self.text.start == other.text.start
            && self.text.alignment == other.text.alignment
            && self.direction == other.direction
            && self.flex_direction == other.flex_direction
            && self.border_box == other.border_box
            && self.shrink_bits == other.shrink_bits
            && self.grow_bits == other.grow_bits
            && self.flex_basis == other.flex_basis
            && self.extension(StylePropId::SAFE_AREA) == other.extension(StylePropId::SAFE_AREA)
            && (!cfg!(exact_button_metrics)
                || self.button_configuration() == other.button_configuration())
            && self.content_sized_field() == other.content_sized_field()
            && self.grid_columns() == other.grid_columns()
            && self.justify_items() == other.justify_items()
            && self.grid_column() == other.grid_column()
            && self.grid_row() == other.grid_row()
            && self.grid_rem().to_bits() == other.grid_rem().to_bits()
            && self.extension(StylePropId::ASPECT_RATIO)
                == other.extension(StylePropId::ASPECT_RATIO)
            && self.measurement_typography() == other.measurement_typography()
            && self.position == other.position
            && self.insets == other.insets
            && self.wrap == other.wrap
            && self.align == other.align
    }
    #[inline]
    pub(crate) fn has_tokens(&self) -> bool {
        !self.tokens.is_empty()
    }

    fn custom_tokens(&self) -> &[(u16, Option<StyleValue>)] {
        &self.tokens[..self.tokens.partition_point(|(id, _)| *id < 0x8000)]
    }

    /// Packed scroll-snap state: low nibble `ScrollSnapType` (0..=6), high nibble `ScrollSnapAlign` (0..=15).
    pub fn snap(&self) -> u8 {
        let ty = match self.extension(StylePropId::SCROLL_SNAP_TYPE) {
            Some(StyleValue::Keyword(k)) => k as u8 & 0x0f,
            _ => 0,
        };
        let align = match self.extension(StylePropId::SCROLL_SNAP_ALIGN) {
            Some(StyleValue::Keyword(k)) => k as u8 & 0x0f,
            _ => 0,
        };
        ty | (align << 4)
    }

    /// Authored CSS `aspect-ratio` (`(auto, ratio)`). Initial value is `(true, None)`.
    pub fn aspect_ratio(&self) -> (bool, Option<[f32; 2]>) {
        match self.extension(StylePropId::ASPECT_RATIO) {
            Some(StyleValue::Ratio([w, h])) => {
                (false, Some([f32::from_bits(w), f32::from_bits(h)]))
            }
            Some(StyleValue::AutoRatio([w, h])) => {
                (true, Some([f32::from_bits(w), f32::from_bits(h)]))
            }
            _ => (true, None),
        }
    }

    pub fn extension(&self, property: StylePropId) -> Option<StyleValue> {
        self.token(property.0 | 0x8000)
    }

    fn set_extension(&mut self, property: StylePropId, value: StyleValue) -> Result<(), CoreFault> {
        let id = property.0 | 0x8000;
        match self.tokens.binary_search_by_key(&id, |(id, _)| *id) {
            Ok(at) => self.tokens[at].1 = Some(value),
            Err(at) => {
                self.tokens.try_reserve(1)?;
                self.tokens.insert(at, (id, Some(value)));
            }
        }
        Ok(())
    }

    pub fn token(&self, k: u16) -> Option<StyleValue> {
        self.tokens
            .binary_search_by_key(&k, |p| p.0)
            .ok()
            .and_then(|i| self.tokens[i].1)
    }
    pub(crate) fn inherited_changes(&self, other: &Self) -> u16 {
        u16::from(
            self.color != other.color
                || self.dark != other.dark
                || self.text.paired_ink() != other.text.paired_ink()
                || self.text.role_ink() != other.text.role_ink()
                || self.text.colour() != other.text.colour(),
        ) | u16::from(
            self.font_size != other.font_size
                || self.text.precise_size != other.text.precise_size
                || self.text.font() != other.text.font(),
        ) << 1
            | u16::from(
                self.direction != other.direction || self.text.directed() != other.text.directed(),
            ) << 2
            | u16::from(self.custom_tokens() != other.custom_tokens()) << 3
            | u16::from(
                self.text.alignment != other.text.alignment
                    || self.text.aligned() != other.text.aligned(),
            ) << 4
            | u16::from(
                self.text.weight != other.text.weight
                    || self.text.start.weight != other.text.start.weight
                    || self.text.start.weight_said != other.text.start.weight_said,
            ) << 5
            | u16::from(
                self.text.start.leading != other.text.start.leading
                    || self.text.start.leading_kind != other.text.start.leading_kind,
            ) << 6
            | u16::from(self.text.face.slant != other.text.face.slant) << 7
            | u16::from(self.text.face.numeric != other.text.face.numeric) << 8
            | u16::from(self.text.face.family != other.text.face.family) << 9
            | u16::from(self.typography_changes(other)) << 10
            | u16::from((self.interactive() == Some(false)) != (other.interactive() == Some(false)))
                << 11
            | (if self.inset_hidden != other.inset_hidden {
                INHERITS_INSET_VISIBILITY
            } else {
                0
            })
    }
    /// Geometry declarations used by both the admission proof and the retained style.
    pub(crate) fn apply_box(&mut self, p: StylePropId, v: StyleValue) -> bool {
        use StylePropId as P;
        if let Some((group, axis)) = p.limit() {
            self.limits[group][axis] = v;
            return true;
        }
        if let Some(side) = p.padding_side() {
            self.padding[side] = v;
            return true;
        }
        if let Some(side) = p.margin_side() {
            self.margin[side] = v;
            return true;
        }
        if let (Some(side), StyleValue::Keyword(k)) = (p.border_style_side(), v) {
            self.border_style[side] = k as u8;
            return true;
        }
        if let Some(side) = p.border_width_side() {
            self.border_width[side] = match v {
                StyleValue::Factor(bits) => bits,
                // Admission and hosts without a pixel grid use one logical unit.
                StyleValue::Hairline => 1f32.to_bits(),
                _ => return false,
            };
            return true;
        }
        match (p, v) {
            (P::BOX_SIZING, StyleValue::Keyword(k)) => self.border_box = k == 1,
            (P::POSITION, StyleValue::Keyword(k)) => {
                self.position = k as u8;
                self.relative = k != 0;
            }
            (P::SHRINK, StyleValue::Factor(bits)) => self.shrink_bits = bits,
            (P::FLEX_GROW, StyleValue::Factor(bits)) => self.grow_bits = bits,
            (P::FLEX_BASIS, v) => self.flex_basis = v,
            (P::WIDTH, v) => self.width = v,
            (P::HEIGHT, v) => self.height = v,
            (P::PADDING, v) => self.padding = [v; 4],
            (P::GAP, v) => self.gap = [v; 2],
            (P::ROW_GAP, v) => self.gap[0] = v,
            (P::COLUMN_GAP, v) => self.gap[1] = v,
            (P::JUSTIFY, StyleValue::Keyword(k)) => self.justify = k,
            (P::OVERFLOW_X | P::OVERFLOW_Y, StyleValue::Keyword(k)) => {
                self.overflow[usize::from(p == P::OVERFLOW_Y)] = k
            }
            (P::ALIGN_SELF, StyleValue::Keyword(k)) => self.align_self = k,
            (P::ALIGN_CONTENT, StyleValue::Keyword(k)) => self.align_content = k,
            (P::BORDER, v) => self.border = v,
            (P::DISPLAY, StyleValue::Display(d)) => self.display = d,
            (P::FLEX_DIRECTION, StyleValue::FlexDirection(d)) => self.flex_direction = d,
            (P::WRAP, StyleValue::Keyword(k)) => self.wrap = k,
            (P::ALIGN, StyleValue::Align(a)) => self.align = a,
            _ => return false,
        }
        true
    }
    pub(crate) fn apply(
        &mut self,
        p: StylePropId,
        v: StyleValue,
        parent_font: f32,
    ) -> Result<(), CoreFault> {
        use StylePropId as P;
        if self.apply_box(p, v) {
            return Ok(());
        }
        match (p, v) {
            (P::COLOR, _) => {
                self.text.presence |= 2;
                self.inherits &= !INHERITS_COLOR;
            }
            (P::TEXT_ALIGN, _) => self.inherits &= !16,
            (P::WEIGHT, _) => self.inherits &= !32,
            (P::FONT_SIZE, StyleValue::Length(_)) => self.inherits &= !2,
            (P::DIRECTION, _) => self.inherits &= !4,
            _ => {}
        }
        match (p, v) {
            (P::TOP | P::RIGHT | P::BOTTOM | P::LEFT, value) => {
                if matches!(value, StyleValue::Length(i32::MIN)) {
                    return Err(MalformedStyle);
                }
                self.insets[usize::from(p.0 - P::TOP.0)] = value;
            }
            (P::COLOR, StyleValue::Color(c)) => {
                self.color = c;
                self.dark = 0;
                self.text.presence &= !(16 | 32);
            }
            (P::COLOR, StyleValue::ColorRole(role)) => {
                self.color = role.into();
                self.dark = 0;
                self.text.presence = (self.text.presence & !32) | 16;
            }
            (P::COLOR, StyleValue::ColorPair([light, dark])) => {
                self.color = light;
                self.dark = dark;
                self.text.presence = (self.text.presence & !16) | 32;
            }
            (P::TEXT_ALIGN, StyleValue::Keyword(k)) => self.text.alignment = k as u8,
            (P::FONT_STYLE, StyleValue::Keyword(k)) => {
                self.text.face.slant = k as u8;
                self.inherits &= !(1 << 7);
            }
            (P::FONT_VARIANT_NUMERIC, StyleValue::Keyword(k)) => {
                self.text.face.numeric = k as u8;
                self.inherits &= !(1 << 8);
            }
            (P::FONT_FAMILY, StyleValue::Keyword(k)) => {
                self.text.face.family = k;
                self.inherits &= !(1 << 9);
            }
            (P::LINE_HEIGHT, v) => {
                self.text.start.set_leading(v)?;
                self.inherits &= !64;
            }
            (P::WEIGHT, StyleValue::Keyword(k)) => {
                self.text.weight = k;
                self.text.start.weight_said = true;
                self.text.start.weight = k;
                self.text.presence |= 8;
            }
            #[cfg(any(not(exact_core_product), exact_button_metrics))]
            (P::CONTROL_SIZE | P::BUTTON_STYLE, v) => self.set_extension(p, v)?,
            (p, v) if p.scroll_spacing() => self.set_extension(p, v)?,
            (P::APPEARANCE, StyleValue::Keyword(k)) => self.appearance = k as u8,
            (P::LETTER_SPACING, StyleValue::Points(bits)) => {
                self.set_extension(p, StyleValue::Factor(bits))?;
            }
            (
                P::GRID_COLUMNS
                | P::JUSTIFY_ITEMS
                | P::GRID_COLUMN
                | P::GRID_ROW
                | P::LETTER_SPACING
                | P::LINE_CLAMP
                | P::WHITE_SPACE
                | P::TEXT_OVERFLOW
                | P::TEXT_DECORATION
                | P::POINTER_EVENTS
                | P::SCROLLBAR_WIDTH
                | P::SCROLL_SNAP_TYPE
                | P::SAFE_AREA
                | P::SCROLL_SNAP_ALIGN
                | P::ASPECT_RATIO
                | P::OVERFLOW_WRAP
                | P::HYPHENS
                | P::TEXT_WRAP_STYLE
                | P::TEXT_BOX_TRIM
                | P::TEXT_BOX_EDGE
                | P::FIELD_SIZING
                | P::TEXT_TRANSFORM,
                v,
            ) => self.set_extension(p, v)?,
            // Resolve the share against the parent's binary32 size before rounding
            // the result to layout units.
            (P::FONT_SIZE, StyleValue::Length(n)) => self.set_font(f64::from(n) / 64.)?,
            (P::FONT_SIZE, StyleValue::Percent(basis_points)) => {
                self.set_font(font_share(parent_font, basis_points).max(0.))?
            }
            (P::FONT_SIZE, StyleValue::Calc(c)) => {
                let points = f64::from(c.length) / 64. + font_share(parent_font, c.basis_points);
                self.set_font(points.max(0.))?
            }
            (P::DIRECTION, StyleValue::Direction(d)) => {
                self.text.presence |= 4;
                self.direction = d;
            }
            (P::OPACITY, StyleValue::Factor(bits)) => {
                let v = f32::from_bits(bits).clamp(0.0, 1.0);
                self.opacity_u8 = (v * 255.0 + 0.5) as u8;
            }
            _ => return Err(MalformedStyle),
        }
        Ok(())
    }
}

pub mod admitted;
pub mod literal;
pub mod named;
pub mod range;
