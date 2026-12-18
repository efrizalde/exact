//! Settlement selects a prepared declaration for closed alternatives. Only open
//! bindings parse their evaluated values at runtime.
use crate::code::guarded_values;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use alloc::collections::BTreeMap;
use exact_core::{
    style_ir::{literal, StyleOperand, StylePropId as P, StyleValue},
    CoreFault, SlotId, Turn,
};
use exact_plan::{BindingsId, BindingsRow, Plan, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Declaration {
    Set(StyleValue),
    Clear,
    EmptyShadow,
    Palette(crate::paint::Palette),
    Shadows(crate::paint::ShadowList),
    Gradient(Option<crate::paint::Gradient>),
    EmptyAnim(bool),
    #[cfg(not(exact_core_no_std))]
    Transition(crate::presentation::CssList),
    KeyframeAnims(crate::paint::AnimList),
    Paint(crate::paint::PaintOp),
    PlaceholderColour([u32; 2]),
    Invalid(String),
}

type Binding = Box<dyn BoundStyle>;
pub type Bind = fn(&Plan, &BindingsRow, StyleLink) -> Option<Binding>;
pub type StyleLink = fn(&Plan, &BindingsRow, &Value) -> Option<Declaration>;
pub type BlockGuard = fn(
    &Plan,
    &dyn Fn(BindingsId) -> Option<bool>,
    Option<crate::StyleColumn>,
    &mut dyn FnMut(BindingsId),
);

/// The generated product supplies the parser's answers for its own wire rows. Only
/// a product with a dynamic declaration takes the evaluator for a bound style.
#[derive(Clone, Copy)]
pub struct StyleUnit {
    pub borders: Option<exact_core::layout_seam::BorderReader>,
    /// Check flow and slot scope only for bindings that can select block layout.
    pub block: Option<BlockGuard>,
    /// Each node that binds display must be able to read the guard's inputs.
    pub display_scope:
        Option<fn(&mut crate::DisplayScope<'_>, &exact_plan::NodesRow, &BindingsRow) -> bool>,
    pub grid: Option<GridLink>,
    pub offsets: Option<&'static crate::OffsetLink>,
    pub math: Option<TypographyLink>,
    pub font_math: Option<exact_core::layout_seam::FontResolver>,
    pub typography: Option<TypographyLink>,
    pub insets: Option<fn(&mut exact_core::CoreSession, [i32; 4])>,
    /// The reader of the named text styles' rows: present exactly when a declaration of
    /// the plan can name one, and the only name of the rows a product holds. Admission
    /// refuses a literal that names one without it. A computed alternative is parsed by
    /// the product's own `parse`, which lists a named one only beside this reader, so a
    /// session asked for one without it has another plan's links and refuses the turn.
    pub named: Option<exact_core::style_ir::named::NamedStyles>,
    pub metric: Option<fn(&Plan, &BindingsRow, &Value, crate::StyleColumn) -> Option<Declaration>>,
    pub baked: Option<crate::baked::Prepare>,
    pub paint: Option<&'static crate::paint::PaintUnit>,
    pub parse: StyleLink,
    /// The selected readers for non-enumerated line heights.
    pub line_height: Option<LineHeights>,
    pub bind: Option<Bind>,
}

/// The function pointer keeps template evaluation and dynamic binding out of
/// products without non-enumerated line heights. Only open bindings need the unit scan.
#[derive(Clone, Copy)]
pub struct LineHeights {
    pub(crate) open: Option<StyleLink>,
    prepare: fn(&StyleUnit, &Plan, &BindingsRow) -> Option<Binding>,
}

impl LineHeights {
    pub const FIXED: Self = Self {
        open: None,
        prepare: StyleUnit::prepare_height::<false, false>,
    };
    pub const PLAIN: Self = Self {
        open: Some(|_, _, v| open_line_height(v)),
        prepare: StyleUnit::prepare_height::<true, false>,
    };
    pub const fn with_theme(reader: StyleLink) -> Self {
        Self {
            open: Some(reader),
            prepare: StyleUnit::prepare_height::<true, true>,
        }
    }
    pub fn needs_theme(p: &Plan) -> bool {
        p.theme.iter().any(|row| matches!(row.kind, 1 | 2))
    }
}

pub type TypographyLink = fn(
    Box<dyn exact_core::layout_seam::LayoutDriver>,
) -> Result<Box<dyn exact_core::layout_seam::LayoutDriver>, String>;

/// The explicit columns used by both plan admission and the layout driver.
#[derive(Clone, Copy)]
pub struct GridLink {
    pub guard_in_scope: Option<fn(&Plan, Option<exact_plan::ArmsId>, exact_plan::ArmsId) -> bool>,
    pub configure: fn(
        &Plan,
        Box<dyn exact_core::layout_seam::LayoutDriver>,
    ) -> Result<Box<dyn exact_core::layout_seam::LayoutDriver>, String>,
    pub columns: fn(&Plan, &BindingsRow) -> Option<usize>,
}

/// All declarations use the scalar layout operands. No parser or mount table is needed.
pub const SCALAR_STYLES: StyleUnit = StyleUnit {
    borders: None,
    block: None,
    display_scope: None,
    grid: None,
    offsets: None,
    math: None,
    font_math: None,
    typography: None,
    insets: None,
    named: None,
    metric: None,
    baked: None,
    paint: None,
    bind: None,
    line_height: None,
    parse: |_, _, _| None,
};
impl StyleUnit {
    pub(crate) fn missing_environment(&self, prop: P, value: StyleValue) -> Option<&'static str> {
        match value {
            StyleValue::Rem(_) if self.named.is_none() => Some("style.body-unlinked"),
            StyleValue::Inset(_) if self.insets.is_none() => Some("style.inset-unlinked"),
            StyleValue::Math(_) | StyleValue::MathPx(..)
                if prop.font_math() && (self.font_math.is_none() || self.insets.is_none()) =>
            {
                Some("style.font-calculation-unlinked")
            }
            _ => None,
        }
    }

    pub(crate) fn prepare(&self, p: &Plan, b: &BindingsRow, paint: bool) -> Option<Binding> {
        let bind = (if paint { self.paint?.bind } else { self.bind })?;
        if !paint && b.id == crate::vocab::StyleId::LineHeight as u16 {
            if let Some(readers) = self.line_height {
                return (readers.prepare)(self, p, b);
            }
        }
        bind(p, b, self.parse)
    }

    fn prepare_height<const OPEN: bool, const THEMED: bool>(
        &self,
        p: &Plan,
        b: &BindingsRow,
    ) -> Option<Binding> {
        if guarded_values::<{ crate::GUARD_CALLS }>(p, b, |_| Some(())).is_some() {
            return self.bind?(p, b, self.parse);
        }
        let open_height = if let Some(value) = crate::fixed_template(p, b) {
            match (self.parse)(p, b, &value)? {
                Declaration::Set(v) if self.missing_environment(P::LINE_HEIGHT, v).is_none() => {
                    None
                }
                Declaration::Clear => None,
                _ => return None,
            }
        } else {
            if !OPEN
                || (!THEMED && LineHeights::needs_theme(p))
                || (self.named.is_none() && may_return_unit(p, b, "rem"))
            {
                return None;
            }
            self.line_height?.open
        };
        Some(Box::new(DynamicStyle {
            binding: *b,
            parse: self.parse,
            open_height,
            tracked: None,
        }))
    }
}
pub trait BoundStyle {
    fn publish(
        &self,
        plan: &Plan,
        paint: Option<&crate::paint::PaintRows>,
        turn: &mut Turn<'_>,
        site: SlotId,
        field: exact_core::scene_delta::Field,
        value: &Value,
        journal: &mut Vec<String>,
        view: u32,
    ) -> Result<(), CoreFault>;
}
// A product selecting both ordinary and physical-edge bindings keeps each link root.
#[inline(never)]
pub fn bind_style(p: &Plan, b: &BindingsRow, parse: StyleLink) -> Option<Binding> {
    bind_selected_style::<0>(p, b, parse)
}

/// Bind closed alternatives using the product's selected style proofs.
pub fn bind_selected_style<const SELECT: u32>(
    p: &Plan,
    b: &BindingsRow,
    parse: StyleLink,
) -> Option<Binding> {
    Some(Box::new(alternatives::<SELECT>(p, b, parse)?))
}

/// [`bind_style`] for a product whose plan has a guard that makes a call of the admission
/// table's `guards` block ([`crate::guard_calls`]).
#[inline(never)]
pub fn bind_guarded_style(p: &Plan, b: &BindingsRow, parse: StyleLink) -> Option<Binding> {
    bind_selected_style::<{ crate::GUARD_CALLS }>(p, b, parse)
}

pub(crate) fn needs_guard_calls(p: &Plan, b: &BindingsRow) -> bool {
    b.kind == exact_plan::BindingKind::Style
        && crate::code::closed_values(p, b, |_| Some(())).is_none()
        && guarded_values::<{ crate::GUARD_CALLS }>(p, b, |_| Some(())).is_some()
}

/// [`crate::GUARD_CALLS`] where a style binding of the plan chooses between two closed
/// values by a guard that makes a call of the table's `guards` block, and nothing
/// otherwise: what the product generator selects the block by.
pub fn guard_calls(p: &Plan) -> u32 {
    if p.bindings.iter().any(|b| needs_guard_calls(p, &b)) {
        crate::GUARD_CALLS
    } else {
        0
    }
}

#[derive(Default)]
pub(crate) struct Alternatives {
    none: Option<Declaration>,
    numbers: BTreeMap<u64, Declaration>,
    strings: BTreeMap<String, Declaration>,
}

/// Whether an open (unbounded) runtime style expression can be parsed dynamically by
/// the dynamic style link (`exact_core_link::parse_style`). Display, overflow, grid
/// templates, and shorthand keep closed admission so layout solver selection stays exact.
pub fn open_style_supported(p: P) -> bool {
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
                | P::POSITION
                | P::COLOR
                | P::FONT_SIZE
                | P::LINE_HEIGHT
                | P::FONT_STYLE
                | P::FONT_FAMILY
                | P::FONT_VARIANT_NUMERIC
                | P::WEIGHT
                | P::TEXT_ALIGN
                | P::DIRECTION
                | P::POINTER_EVENTS
                | P::SCROLLBAR_WIDTH
                | P::SCROLL_SNAP_TYPE
                | P::SCROLL_SNAP_ALIGN
                | P::ASPECT_RATIO
                | P::LETTER_SPACING
                | P::LINE_CLAMP
                | P::WHITE_SPACE
                | P::TEXT_OVERFLOW
                | P::TEXT_DECORATION
                | P::OVERFLOW_WRAP
                | P::HYPHENS
                | P::TEXT_WRAP_STYLE
                | P::TEXT_BOX_TRIM
                | P::TEXT_BOX_EDGE
                | P::TEXT_TRANSFORM
                | P::OPACITY
        )
}

/// Lightweight scalar-only runtime binding for product links with open style expressions
/// (e.g. compiled-once components taking numeric `width`, `height`, or `border-radius` props)
/// without linking the full CSS parser into `exact_core_product`.
#[inline(never)]
pub fn bind_scalar_style(p: &Plan, b: &BindingsRow, parse: StyleLink) -> Option<Binding> {
    if let Some(table) = alternatives::<{ crate::GUARD_CALLS }>(p, b, parse) {
        return Some(Box::new(table));
    }
    dynamic_style(p, b, parse, crate::rule_of(b, None)?.style()?, None)
}

fn dynamic_style(
    p: &Plan,
    b: &BindingsRow,
    parse: StyleLink,
    property: P,
    tracked: Option<(u16, bool)>,
) -> Option<Binding> {
    let is_open = guarded_values::<{ crate::GUARD_CALLS }>(p, b, |_| Some(())).is_none();
    (is_open && property != P::LINE_HEIGHT && open_style_supported(property)).then(|| {
        Box::new(DynamicStyle {
            binding: *b,
            parse,
            open_height: None,
            tracked,
        }) as Binding
    })
}

/// A branch may skip the last instruction. A short literal suffix may
/// complete a unit begun in the variable part of a concatenation.
pub fn may_return_unit(plan: &Plan, binding: &BindingsRow, unit: &str) -> bool {
    use exact_plan::{Opcode::*, SlotsId, StrId, TypeKind};
    let code = plan.code_at(binding.expr);
    let mut reader = exact_plan::bytes::Reader::new(&code);
    let mut possible = true;
    let mut fixed_suffix = false;
    while !reader.is_empty() {
        let Ok((op, args)) = exact_core_eval::instruction(&mut reader) else {
            return true;
        };
        let arg = args[0] as u32;
        possible = match op {
            Return => return possible,
            Jump | JumpIfFalse | JumpIfNone | Map | Filter => return true,
            Number | Add | Sub | Mul | Div | Rem | Neg | LoadIndex => false,
            LoadSlot => plan.type_(plan.slot(SlotsId(arg)).ty).kind != TypeKind::Number,
            LoadDerive => plan.type_(plan.derives[arg as usize].ty).kind != TypeKind::Number,
            Concat => !fixed_suffix,
            DropLocal => possible,
            _ => true,
        };
        fixed_suffix = op == Str && {
            let suffix = plan.str(StrId(arg)).trim_end();
            strip_unit(suffix, unit).is_none()
                && strip_unit(unit, suffix).is_none()
                && !plan.theme.iter().any(|row| {
                    row.kind == 1
                        && plan.str(row.name).ends_with(suffix.trim_start())
                        && strip_unit(plan.str(row.value).trim(), unit).is_some()
                })
        };
    }
    true
}

pub(crate) use exact_num::css_f64 as parse_css_number_open;

fn strip_unit<'a>(token: &'a str, expected: &str) -> Option<&'a str> {
    let (number, unit) = token.split_at_checked(token.len().checked_sub(expected.len())?)?;
    unit.eq_ignore_ascii_case(expected).then_some(number)
}

/// A direct binding can name a scalar that row mounting resolves through the theme.
pub fn themed_line_height(p: &Plan, _: &BindingsRow, value: &Value) -> Option<Declaration> {
    let resolved = crate::theme::line_height(p, value);
    open_line_height(resolved.as_ref().unwrap_or(value))
}

/// Read live px and rem lengths, numeric factors, normal and inherited clears.
/// The caller tries exact linked declarations before using this reader.
pub fn open_line_height(value: &Value) -> Option<Declaration> {
    if let Value::Number(n) = value {
        let factor = *n as f32;
        return (*n >= 0. && factor.is_finite())
            .then_some(Declaration::Set(StyleValue::Factor(factor.to_bits())));
    }
    line_height_word(value.as_str()?)
}

fn line_height_word(word: &str) -> Option<Declaration> {
    use Declaration::{Clear, Set};
    // The kernel trims Unicode whitespace for keywords and pixels, CSS whitespace for rem.
    let s = word.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("unset") || s.eq_ignore_ascii_case("inherit") {
        return Some(Clear);
    }
    if s.eq_ignore_ascii_case("normal") {
        return Some(Set(StyleValue::Auto));
    }
    let css = word.trim_matches(['\t', '\n', '\u{c}', '\r', ' ']);
    if let Some(number) = strip_unit(css, "rem") {
        return literal::rem_line_height(number).map(Set);
    }
    let px = parse_css_number_open(strip_unit(s, "px")?)? as f32;
    literal::pixel_line_height(px).map(Set)
}

pub(crate) fn parse_pixel_length_open(token: &str) -> Option<f32> {
    let px = strip_unit(token, "px");
    let number = px.unwrap_or(token);
    let bytes = number.as_bytes();
    if px.is_some() && !bytes.is_empty() && bytes.len() <= 7 {
        let (neg, digits) = if bytes[0] == b'-' {
            (true, &bytes[1..])
        } else {
            (false, bytes)
        };
        if !digits.is_empty() && digits.iter().all(|b| b.is_ascii_digit()) {
            let mut acc: u32 = 0;
            for &b in digits {
                acc = acc * 10 + u32::from(b - b'0');
            }
            let v = acc as f32;
            return Some(if neg { -v } else { v });
        }
    }
    let value = parse_css_number_open(number)?;
    let mantissa = number.split(['e', 'E']).next()?;
    if value.abs() > f32::MAX as f64
        || (px.is_none() && mantissa.bytes().any(|b| b.is_ascii_digit() && b != b'0'))
    {
        return None;
    }
    Some(value as f32)
}

pub(crate) fn parse_translate_parts_open(text: &str) -> Option<([f32; 2], [f32; 2], f32)> {
    let mut parts = legacy::words(text);
    let axis = |token: &str| match token.strip_suffix('%') {
        Some(n) => {
            let v = parse_css_number_open(n)?;
            (v.abs() <= f32::MAX as f64).then_some((0.0, v as f32))
        }
        None => parse_pixel_length_open(token).map(|l| (l, 0.0)),
    };
    let (x, px) = axis(parts.next()?)?;
    let (y, py) = parts.next().map_or(Some((0.0, 0.0)), axis)?;
    let z = match parts.next() {
        None => 0.0,
        Some(token) => parse_pixel_length_open(token)?,
    };
    if parts.next().is_some() {
        return None;
    }
    Some(([x, y], [px, py], z))
}

/// Read one px term between the exact delimiters linked for this declaration.
pub fn math_px(value: &Value, prefix: &str, suffix: &str, subtract: bool) -> Option<[u8; 8]> {
    let word = value.as_str()?.strip_prefix(prefix)?.strip_suffix(suffix)?;
    let px = parse_css_number_open(word)?;
    let offset = if subtract { -px } else { px };
    // Both spellings of zero must compare equal in the retained style.
    Some((offset + 0.).to_le_bytes())
}

// Keep the kernel and the wide-colour machinery out of generated products.
#[path = "../../../color/src/legacy.rs"]
mod legacy;
use crate::vocab::f64_round as round;

fn srgb(s: &str) -> Option<u32> {
    let s = s.trim();
    let c = if s.contains('(') {
        let lower = s.to_ascii_lowercase();
        let (name, body) = lower.strip_suffix(')')?.split_once('(')?;
        legacy::function(name, body)?.0
    } else {
        legacy::simple(s)?
    };
    let alpha = legacy::channel(c.a * 255.);
    Some(u32::from_be_bytes([c.r, c.g, c.b, alpha]))
}

fn open_colour(s: &str) -> Option<StyleValue> {
    let Some(pair) = s.strip_prefix("light-dark(") else {
        return srgb(s).map(StyleValue::Color);
    };
    // Each half is a single sRGB colour. Skip the first function's internal commas.
    let pair = pair.strip_suffix(')')?;
    let mut function = false;
    let (light, dark) = pair.split_once(|c| {
        function = c == '(' || (function && c != ')');
        c == ',' && !function
    })?;
    Some(StyleValue::ColorPair([srgb(light)?, srgb(dark)?]))
}

/// Read an open style or paint binding with all supported scalar forms.
pub fn parse_scalar_open(p: &Plan, b: &BindingsRow, value: &Value) -> Option<Declaration> {
    parse_scalar_open_with::<true>(p, b, value)
}

/// Generated products link the sRGB reader only for an open colour binding.
pub fn parse_scalar_open_with<const SRGB: bool>(
    p: &Plan,
    b: &BindingsRow,
    value: &Value,
) -> Option<Declaration> {
    parse_scalar(p, b, value, SRGB.then_some(open_colour))
}

fn parse_scalar(
    p: &Plan,
    b: &BindingsRow,
    value: &Value,
    parse_colour: Option<fn(&str) -> Option<StyleValue>>,
) -> Option<Declaration> {
    if let Some(id) = crate::vocab::StyleId::from_bit(u32::from(b.id)) {
        if let Some(field) = crate::paint::field(id.name()) {
            use crate::paint::{PaintField, PaintOp};
            let number = || {
                let n = match value {
                    Value::Number(n) => *n as f32,
                    v => v.as_str()?.trim().parse::<f32>().ok()?,
                };
                n.is_finite().then_some(n)
            };
            let opacity = || Some(number()?.clamp(0., 1.).to_bits());
            let paint = |op| Some(Declaration::Paint(op));
            match field {
                #[cfg(any(not(exact_core_product), exact_vectors))]
                PaintField::VectorMetric(i) => {
                    let n = match value {
                        Value::Number(n) => *n as f32,
                        v => {
                            let s = v.as_str()?.trim();
                            s.strip_suffix("px").unwrap_or(s).parse::<f32>().ok()?
                        }
                    };
                    if !n.is_finite() {
                        return None;
                    }
                    let n = if i == 2 { n.clamp(0., 1.) } else { n.max(0.) };
                    return paint(PaintOp::vector_metric(i, n.to_bits()));
                }
                PaintField::ZIndex => {
                    let index = match value {
                        Value::Number(n) if f64::from(*n as i32) == *n => Some(*n as i32),
                        Value::Number(_) => return None,
                        v => match v.as_str()?.trim() {
                            s if s.eq_ignore_ascii_case("auto") => None,
                            s => Some(s.parse().ok()?),
                        },
                    };
                    return paint(PaintOp::z_index(index));
                }
                PaintField::Corner(i) => {
                    if let Some(text) = value.as_str() {
                        let text = legacy::trim(text);
                        if let Some(number) = strip_unit(text, "rem") {
                            return PaintOp::rem(i, parse_css_number_open(number)? as f32)
                                .map(Declaration::Paint);
                        }
                    }
                    let n = match value {
                        Value::Number(n) => *n as f32,
                        v => v.as_str()?.trim().strip_suffix("px")?.parse::<f32>().ok()?,
                    };
                    return (n.is_finite() && n >= 0.)
                        .then(|| Declaration::Paint(PaintOp::points(i, n.to_bits())));
                }
                PaintField::Opacity => return paint(PaintOp::opacity(opacity()?)),
                PaintField::PressOpacity => return paint(PaintOp::press_opacity(opacity()?)),
                PaintField::PressOpacityTo => return paint(PaintOp::press_opacity_to(opacity()?)),
                PaintField::Scale => return paint(PaintOp::scale(number()?.to_bits())),
                PaintField::PressScale => return paint(PaintOp::press_scale(number()?.to_bits())),
                PaintField::Translate | PaintField::TranslatePercent | PaintField::TranslateZ => {
                    let text = value.as_str()?;
                    if legacy::trim(text).eq_ignore_ascii_case("none") {
                        return Some(Declaration::Clear);
                    }
                    let (px, pct, z) = parse_translate_parts_open(text)?;
                    let op = match field {
                        PaintField::Translate => PaintOp::translate(px.map(f32::to_bits)),
                        PaintField::TranslatePercent => {
                            PaintOp::translate_percent(pct.map(f32::to_bits))
                        }
                        PaintField::TranslateZ => PaintOp::translate_z(z.to_bits()),
                        _ => unreachable!(),
                    };
                    return paint(op);
                }
                PaintField::Shadows => {
                    use crate::paint::{ShadowColour, ShadowLayer, ShadowList};
                    let raw = value.as_str()?.trim();
                    if raw.eq_ignore_ascii_case("none") {
                        return Some(Declaration::EmptyShadow);
                    }
                    // The open form accepts up to eight outer shadows with fixed colors.
                    let mut layers = alloc::vec::Vec::new();
                    for layer in raw.split(',') {
                        if layers.len() == 8 {
                            return None;
                        }
                        let mut parts = layer.split_ascii_whitespace();
                        let x = parse_pixel_length_open(parts.next()?)?;
                        let y = parse_pixel_length_open(parts.next()?)?;
                        let blur = parse_pixel_length_open(parts.next()?)?;
                        let color = parts.next()?;
                        if blur < 0. || parts.next().is_some() {
                            return None;
                        }
                        let StyleValue::Color(c) =
                            literal::value_in(P::COLOR, literal::Literal::Str(color), None)?
                        else {
                            return None;
                        };
                        layers.push(ShadowLayer {
                            geometry: [x, y, blur, 0.].map(f32::to_bits),
                            colour: ShadowColour::Fixed(c),
                            inset: false,
                        });
                    }
                    return Some(Declaration::Shadows(ShadowList::new(
                        layers.into_boxed_slice(),
                    )));
                }
                PaintField::Background
                | PaintField::AccentColor
                | PaintField::GlassTint
                | PaintField::Tint
                | PaintField::PressBackgroundColor
                | PaintField::Border(_) => {
                    let raw = value.as_str()?.trim();
                    if raw.is_empty() {
                        return Some(match field {
                            PaintField::Border(i)
                                if cfg!(any(target_os = "ios", exact_no_scene_colours)) =>
                            {
                                Declaration::Paint(PaintOp::border(i, [0, 0]))
                            }
                            _ => Declaration::Clear,
                        });
                    }
                    use crate::paint::{ScopeColor, Tint};
                    let scoped = matches!(
                        field,
                        PaintField::AccentColor | PaintField::GlassTint | PaintField::Tint
                    );
                    if scoped && raw.eq_ignore_ascii_case("unset") {
                        return Some(Declaration::Clear);
                    }
                    if field == PaintField::AccentColor && raw.eq_ignore_ascii_case("auto") {
                        return paint(PaintOp::accent_color(ScopeColor::Auto));
                    }
                    if field == PaintField::Tint && raw.eq_ignore_ascii_case("currentcolor") {
                        return paint(PaintOp::tint(Tint::Current));
                    }
                    let resolved = crate::theme::colour(p, raw).unwrap_or(raw);
                    let colour = if scoped {
                        literal::value_in(P::COLOR, literal::Literal::Str(resolved), None)?
                    } else {
                        parse_colour?(resolved)?
                    };
                    let pair = match colour {
                        StyleValue::Color(c) => [c, c],
                        StyleValue::ColorPair(p) => p,
                        _ => return None,
                    };
                    return paint(match field {
                        PaintField::Background => PaintOp::background(pair),
                        PaintField::AccentColor => PaintOp::accent_color(ScopeColor::Pair(pair)),
                        PaintField::GlassTint => PaintOp::glass_tint(pair),
                        PaintField::Tint => PaintOp::tint(Tint::Pair(pair)),
                        PaintField::PressBackgroundColor => PaintOp::press_background_color(pair),
                        PaintField::Border(i) => PaintOp::border(i, pair),
                        _ => unreachable!(),
                    });
                }
                PaintField::ScrollEdgeEffect | PaintField::ScrollEdgeHidden => {
                    let trimmed = value.as_str()?.trim();
                    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("unset") {
                        return Some(Declaration::Clear);
                    }
                    let op = if field == PaintField::ScrollEdgeHidden {
                        PaintOp::scroll_edge_hidden(
                            exact_schema::SafeAreaEdges::bits(trimmed)?.into(),
                        )
                    } else {
                        PaintOp::scroll_edge_effect(
                            crate::vocab::ScrollEdgeEffect::parse_style(trimmed)?.into(),
                        )
                    };
                    return paint(op);
                }
                _ => {}
            }
        }
    }
    let property = crate::rule_of(b, None)?.style()?;
    if !open_style_supported(property) {
        return None;
    }
    let percentage = value
        .as_str()
        .and_then(|s| legacy::trim(s).strip_suffix('%'))
        .filter(|_| crate::binding_closed_values(p, b, |_| Some(())).is_none());
    if let Some(number) = percentage {
        let id = crate::vocab::StyleId::from_bit(u32::from(b.id))?;
        if id.codec() != exact_schema::StyleCodec::Dimension || id.refuses_percent() {
            return None;
        }
        let percent = parse_css_number_open(number)?;
        let signed = property.margin_side().is_some()
            || matches!(property, P::TOP | P::RIGHT | P::BOTTOM | P::LEFT);
        if percent < 0. && !signed {
            return None;
        }
        let points = crate::vocab::f64_round(percent * 100.);
        return (f64::from(i32::MIN)..=f64::from(i32::MAX))
            .contains(&points)
            .then_some(Declaration::Set(StyleValue::Percent(points as i32)));
    }
    if property == P::COLOR {
        let raw = value.as_str()?.trim();
        if ["", "currentcolor", "inherit", "unset"]
            .iter()
            .any(|kw| raw.eq_ignore_ascii_case(kw))
        {
            return Some(Declaration::Clear);
        }
        return parse_colour?(crate::theme::colour(p, raw).unwrap_or(raw)).map(Declaration::Set);
    }
    if property == P::FONT_FAMILY {
        let idx = match value {
            Value::Number(n)
                if n.is_finite()
                    && crate::vocab::f64_fract_is_zero(*n)
                    && *n >= 0.0
                    && (*n as usize) < p.stacks.len() =>
            {
                Some(*n as u16)
            }
            v => v.as_str().and_then(|s| {
                crate::theme::font_family_stack(p, crate::theme::family(p, s).unwrap_or(s))
            }),
        };
        if let Some(idx) = idx {
            return Some(Declaration::Set(StyleValue::Keyword(idx)));
        }
    }
    let lit = match value {
        Value::Bool(b) => literal::Literal::Bool(*b),
        Value::Number(n) => literal::Literal::Number(*n),
        v => literal::Literal::Str(v.as_str()?),
    };
    literal::value_in(property, lit, None).map(Declaration::Set)
}

/// A changed border (or gesture-target height) can leave the frame unchanged. Its
/// selected scalar also belongs to the immutable host row used to decide whether to
/// publish side rows.
pub fn bind_painted_style(p: &Plan, b: &BindingsRow, parse: StyleLink) -> Option<Binding> {
    let property = crate::rule_of(b, None)?.style()?;
    let is_border =
        property.border_width_side().is_some() || property.border_style_side().is_some();
    let is_gesture_height = property == P::HEIGHT
        && p.bindings.iter().any(|x| {
            x.kind == exact_plan::BindingKind::Prop && x.id == crate::vocab::PropId::Dataset as u16
        });
    let tracked = (is_border || is_gesture_height).then_some((b.id, is_gesture_height));
    if let Some(table) = alternatives::<
        { crate::GUARD_CALLS | crate::DISPLAY_TOGGLE | crate::OPTIONAL_DISPLAY },
    >(p, b, parse)
    {
        return Some(match tracked {
            Some((id, height)) => Box::new(BorderBinding(id, height, table)),
            None => Box::new(table),
        });
    }
    dynamic_style(p, b, parse, property, tracked)
}

fn choice_scalar(d: &Declaration, height: bool) -> Result<u32, CoreFault> {
    if height {
        return Ok(match d {
            Declaration::Set(StyleValue::Length(raw)) => *raw as u32,
            Declaration::Set(StyleValue::Points(bits)) => *bits,
            _ => u32::MAX,
        });
    }
    match d {
        Declaration::Set(v) => v.edge_scalar().ok_or(CoreFault::InvalidPlan),
        Declaration::Clear | Declaration::Invalid(_) => Ok(u32::MAX),
        _ => Err(CoreFault::InvalidPlan),
    }
}

struct DynamicStyle {
    binding: BindingsRow,
    parse: StyleLink,
    open_height: Option<StyleLink>,
    tracked: Option<(u16, bool)>,
}

impl BoundStyle for DynamicStyle {
    fn publish(
        &self,
        plan: &Plan,
        _: Option<&crate::paint::PaintRows>,
        turn: &mut Turn<'_>,
        site: SlotId,
        field: crate::support::Field,
        value: &Value,
        journal: &mut Vec<String>,
        view: u32,
    ) -> Result<(), CoreFault> {
        let d = if matches!(value, Value::Option(None)) {
            Declaration::Clear
        } else {
            (self.parse)(plan, &self.binding, value)
                .or_else(|| {
                    let read = self.open_height?;
                    read(plan, &self.binding, value).or_else(|| {
                        let word = literal::Literal::Str(value.as_str()?);
                        turn.baked_style(None, P::LINE_HEIGHT, self.binding.written, word)
                            .map(Declaration::Set)
                    })
                })
                .ok_or(CoreFault::InvalidPlan)?
        };
        if let Some((id, height)) = self.tracked {
            let scalar = choice_scalar(&d, height)?;
            d.publish(turn, site, field, journal, view)?;
            return turn.set_style_choice(site, id, scalar);
        }
        d.publish(turn, site, field, journal, view)
    }
}

/// The product selected a bound physical edge by its schema ordinal.
#[inline(never)]
pub fn bind_border(p: &Plan, b: &BindingsRow, parse: StyleLink) -> Option<Binding> {
    Some(Box::new(BorderBinding(
        b.id,
        false,
        alternatives::<0>(p, b, parse)?,
    )))
}

#[inline(never)]
pub fn bind_guarded_border(p: &Plan, b: &BindingsRow, parse: StyleLink) -> Option<Binding> {
    Some(Box::new(BorderBinding(
        b.id,
        false,
        alternatives::<{ crate::GUARD_CALLS }>(p, b, parse)?,
    )))
}

struct BorderBinding(u16, bool, Alternatives);

impl Alternatives {
    fn get(&self, value: &Value) -> Result<&Declaration, CoreFault> {
        match value {
            Value::Option(None) => self.none.as_ref(),
            Value::Number(n) => self.numbers.get(&n.to_bits()),
            v => v.as_str().and_then(|s| self.strings.get(s)),
        }
        .ok_or(CoreFault::InvalidPlan)
    }
}

impl BoundStyle for BorderBinding {
    fn publish(
        &self,
        _: &Plan,
        _: Option<&crate::paint::PaintRows>,
        turn: &mut Turn<'_>,
        site: SlotId,
        field: crate::support::Field,
        value: &Value,
        journal: &mut Vec<String>,
        view: u32,
    ) -> Result<(), CoreFault> {
        let d = self.2.get(value)?;
        let scalar = choice_scalar(d, self.1)?;
        d.publish(turn, site, field, journal, view)?;
        turn.set_style_choice(site, self.0, scalar)
    }
}

impl BoundStyle for Alternatives {
    fn publish(
        &self,
        _: &Plan,
        _: Option<&crate::paint::PaintRows>,
        turn: &mut Turn<'_>,
        site: SlotId,
        field: crate::support::Field,
        value: &Value,
        journal: &mut Vec<String>,
        view: u32,
    ) -> Result<(), CoreFault> {
        self.get(value)?.publish(turn, site, field, journal, view)
    }
}

impl Declaration {
    fn publish(
        &self,
        turn: &mut Turn<'_>,
        site: SlotId,
        field: crate::support::Field,
        journal: &mut Vec<String>,
        view: u32,
    ) -> Result<(), CoreFault> {
        let crate::support::Field::Style(property, written) = field else {
            return Err(CoreFault::InvalidPlan);
        };
        let operand = match self {
            Declaration::Set(v) => Some(StyleOperand::binding(*v, written)),
            Declaration::Clear => None,
            Declaration::Paint(_)
            | Declaration::PlaceholderColour(_)
            | Declaration::Palette(_)
            | Declaration::Gradient(_)
            | Declaration::Shadows(_)
            | Declaration::EmptyShadow
            | Declaration::KeyframeAnims(_)
            | Declaration::EmptyAnim(_) => return Err(CoreFault::InvalidPlan),
            #[cfg(not(exact_core_no_std))]
            Declaration::Transition(_) => return Err(CoreFault::InvalidPlan),
            Declaration::Invalid(detail) => {
                journal.push(format!("view {view}: {detail}"));
                None
            }
        };
        turn.set_style_value(site, property, operand)
    }
}

pub(crate) fn alternatives<const SELECT: u32>(
    p: &Plan,
    b: &BindingsRow,
    parse: StyleLink,
) -> Option<Alternatives> {
    let mut out = Alternatives::default();
    guarded_values::<SELECT>(p, b, |v: Value| {
        let d = parse(p, b, &v)?;
        // A repeated tree may allocate intervening view identities.
        if matches!(d, Declaration::Invalid(_)) && !p.regions.is_empty() {
            return None;
        }
        match v {
            Value::Option(None) => out.none.replace(d),
            Value::Number(n) => out.numbers.insert(n.to_bits(), d),
            s => out.strings.insert(s.as_str()?.to_owned(), d),
        };
        Some(())
    })?;
    Some(out)
}

/// Whether a closed alternative of a computed style binding is a named text style: what
/// the generated links ask of each binding, and no product does.
pub(crate) fn names_style(p: &Plan, b: &BindingsRow, parse: StyleLink) -> bool {
    alternatives::<{ crate::GUARD_CALLS }>(p, b, parse).is_some_and(|a| {
        let mut all = a.numbers.values().chain(a.strings.values());
        all.any(|d| matches!(d, Declaration::Set(v) if v.named_font().is_some()))
    })
}

/// Each closed alternative of a computed style binding and its parsed declaration, in
/// the order the generated link lists them; `None` when the domain is open.
pub fn forms(p: &Plan, b: &BindingsRow, parse: StyleLink) -> Option<Vec<(Value, Declaration)>> {
    guarded_forms::<0>(p, b, parse)
}

/// [`forms`] with the selected guard calls and display option matches.
pub fn guarded_forms<const SELECT: u32>(
    p: &Plan,
    b: &BindingsRow,
    parse: StyleLink,
) -> Option<Vec<(Value, Declaration)>> {
    let a = alternatives::<SELECT>(p, b, parse)?;
    let numbers = a
        .numbers
        .into_iter()
        .map(|(n, d)| (Value::Number(f64::from_bits(n)), d));
    Some(
        numbers
            .chain(a.strings.into_iter().map(|(s, d)| (Value::str(&s), d)))
            .chain(a.none.map(|d| (Value::Option(None), d)))
            .collect(),
    )
}

/// The display keywords the plan's display bindings name: a literal's, and each closed
/// alternative of a computed one. `None` where a binding's domain is open, so that any
/// keyword may arrive and a product links every solver. A measured leaf's display names
/// no solver: a text, field or native button is laid out as a leaf whatever it says.
pub fn display_forms(p: &Plan) -> Option<alloc::collections::BTreeSet<String>> {
    let mut forms = alloc::collections::BTreeSet::new();
    each_display::<{ crate::GUARD_CALLS | crate::DISPLAY_TOGGLE | crate::OPTIONAL_DISPLAY }>(
        p,
        |word| {
            forms.insert(word.to_owned());
        },
    )?;
    Some(forms)
}

/// Flex and grid roots used by a generated layout driver and required at admission.
pub fn solvers<const SELECT: u32>(p: &Plan) -> (bool, bool) {
    let (flex, grid) = declared_solvers::<SELECT>(p);
    (flex || crate::lists::uses_window(p), grid)
}

pub(super) fn declared_solvers<const SELECT: u32>(p: &Plan) -> (bool, bool) {
    let (mut flex, mut grid) = (false, false);
    let known = each_display::<SELECT>(p, |word| match word {
        "grid" => grid = true,
        _ => flex |= flexes(word),
    });
    grid |= p
        .nodes
        .iter()
        .any(|n| crate::sites::table_part(p, &n).is_some());
    if known.is_some() {
        (flex, grid)
    } else {
        (true, true)
    }
}

/// Whether a flex container of the plan may be a column, which the flex solver lays out
/// again from the layout it kept: a box whose own display may be flex declares a direction
/// that is not a row in every value it may take, or a list's window makes columns of its
/// rows. No direction is a row.
pub fn flex_columns(p: &Plan) -> bool {
    let row = |v: &Value| matches!(v.as_str(), Some("row" | "row-reverse"));
    let direction = crate::vocab::StyleId::FlexDirection as u16;
    let kind = exact_plan::BindingKind::Style;
    crate::lists::uses_window(p)
        || p.nodes.iter().any(|node| {
            let mut bindings = node.bindings.iter().map(|id| p.binding(id));
            let mut flex = false;
            bindings.any(|b| {
                b.kind == kind && b.id == direction && !crate::lists::every_value(p, &b, row)
            }) && (guarded_display(p, &node, &mut |word| flex |= flexes(word)).is_none() || flex)
        })
}

/// Whether a display keyword is laid out by the flex solver.
fn flexes(word: &str) -> bool {
    !matches!(word, "grid" | "block" | "none")
}

/// [`node_display`] as the product generator reads it, with every guard's calls.
fn guarded_display(
    p: &Plan,
    node: &exact_plan::NodesRow,
    word: &mut impl FnMut(&str),
) -> Option<()> {
    node_display::<{ crate::GUARD_CALLS | crate::DISPLAY_TOGGLE | crate::OPTIONAL_DISPLAY }>(
        p, node, word,
    )
}

fn each_display<const SELECT: u32>(p: &Plan, mut word: impl FnMut(&str)) -> Option<()> {
    (p.nodes.iter()).try_for_each(|node| node_display::<SELECT>(p, &node, &mut word))
}

/// The display keywords one node may take, or `None` where its domain is open. A measured
/// leaf has none.
fn node_display<const SELECT: u32>(
    p: &Plan,
    node: &exact_plan::NodesRow,
    word: &mut impl FnMut(&str),
) -> Option<()> {
    let display = crate::vocab::StyleId::Display as u16;
    for b in node.bindings.iter().map(|id| p.binding(id)) {
        if b.kind != exact_plan::BindingKind::Style || b.id != display {
            continue;
        }
        if crate::sites::selected_layout_kind::<false, 0>(p, node).is_some_and(|kind| {
            kind.is_text()
                || kind.is_form_control()
                || matches!(
                    kind,
                    exact_core::layout_seam::LayoutKind::Button
                        | exact_core::layout_seam::LayoutKind::Progress
                        | exact_core::layout_seam::LayoutKind::ProgressBar
                        | exact_core::layout_seam::LayoutKind::Image
                        | exact_core::layout_seam::LayoutKind::Svg
                        | exact_core::layout_seam::LayoutKind::Video
                        | exact_core::layout_seam::LayoutKind::NativeView
                )
        }) {
            continue;
        }
        match crate::direct(&p.code_at(b.expr), exact_plan::Opcode::Str) {
            Some(id) => {
                word(p.str(exact_plan::StrId(id)));
            }
            None => guarded_values::<SELECT>(p, &b, |v| {
                word(v.as_str()?);
                Some(())
            })?,
        }
    }
    Some(())
}

/// The typed literal a generated style link answers for, including numeric paint rows.
pub fn literal_value(p: &Plan, b: &BindingsRow) -> Option<Value> {
    Some(match crate::code::Scan::scalar(&p.code_at(b.expr))? {
        crate::code::Value::Number(n) => Value::Number(n),
        crate::code::Value::Bool(v) => Value::Bool(v),
        crate::code::Value::Str(s) => Value::str(p.str(s)),
    })
}

#[inline(never)]
pub(crate) fn control_ancestors(p: &Plan) -> Vec<bool> {
    use crate::vocab::{NodeType, PropId};
    let mut ancestors = Vec::new();
    let parent = p.layout_parents();
    for (i, node) in p.nodes.iter().enumerate() {
        let control = node.node_type == NodeType::Control as u8
            || node.node_type == NodeType::TextInput as u8
            || (node.node_type == NodeType::Pressable as u8
                && !node.bindings.iter().any(|id| {
                    let b = p.binding(id);
                    b.kind == exact_plan::BindingKind::Prop && b.id == PropId::Href as u16
                }));
        if control {
            if ancestors.is_empty() {
                ancestors.resize(p.nodes.len(), false);
            }
            let mut at = Some(exact_plan::NodesId(i as u32));
            while let Some(id) = at {
                if core::mem::replace(&mut ancestors[id.0 as usize], true) {
                    break;
                }
                at = parent(&p.node(id));
            }
        }
    }
    ancestors
}
