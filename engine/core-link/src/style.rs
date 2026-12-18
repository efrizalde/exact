//! The current engine's style parser, answering for one declaration. A generated
//! product never links it: the generator bakes its answers into the product's style
//! link, and only the dynamic loader calls it at run time.
//!
//! The kernel's row setter reads what a metric column decides from the process's one
//! switch (`exact_kernel_style::style::metrics::column`): a metric the compiler names
//! (`metrics::of`, `metrics::text`) and a base length (`scale::text`, under the theme
//! reader). No answer here comes from that read. [`parse`] refuses a value a column
//! decides; [`metric`], and the parser of a session's links, first write it as a named
//! column has it ([`in_column`]), and the setter then reads a value no column decides.
use super::{Declaration, Direction, StyleValue};
use exact_kernel_style::style::metrics::Column;
use exact_plan::{BindingsRow, Plan, Value};

#[path = "box_values.rs"]
mod box_values;
#[path = "math.rs"]
pub mod math;
#[path = "paint_values.rs"]
pub(crate) mod paint_values;
#[path = "theme_batch.rs"]
pub(crate) mod theme_batch;

pub const DEFAULT_ALLOW_ROLES: bool = cfg!(not(any(target_os = "ios", exact_no_scene_colours)));

/// Parse represented fields with the same row setter as the current engine.
/// A valid row with additional context or precision stays outside the admission domain,
/// and so does a value a metric column decides: no column is given here.
pub fn parse(plan: &Plan, binding: &BindingsRow, value: &Value) -> Option<Declaration> {
    parse_with_roles(plan, binding, value, DEFAULT_ALLOW_ROLES)
}

/// Like [`parse`], rejecting platform colour roles when `allow_roles` is `false`
/// (literal-colour Apple product emission, `LLP 1252` D2.2).
pub fn parse_literal_colours(plan: &Plan, b: &BindingsRow, value: &Value) -> Option<Declaration> {
    parse_with_roles(plan, b, value, false)
}

// A bound disabled state selects between implicit grouped button inks.
pub(super) fn ios_literal(plan: &Plan, b: &BindingsRow, value: &Value) -> Option<Declaration> {
    match (b.written, value.as_str()) {
        (false, Some("-exact-grouped-action-color" | "-exact-grouped-symbol-tint")) => {
            metric_literal_colours(plan, b, value, Column::Ios)
        }
        _ => parse_literal_colours(plan, b, value),
    }
}

pub(crate) fn parse_with_roles_and_themes(
    plan: &Plan,
    binding: &BindingsRow,
    value: &Value,
    allow_roles: bool,
) -> Option<(Declaration, Vec<Box<str>>)> {
    use exact_kernel_style::style::{metrics, scale, theme};
    // The setter reads a metric's name in the process's column, whoever wrote the row.
    if value.as_str().and_then(metrics::named).is_some() {
        return None;
    }
    // The theme reader notes each base name before it reads the scale for it, in the
    // process's column. The plans admitted define none of their own.
    let (declaration, read) = theme::recorded(|| set(plan, binding, value, allow_roles));
    if read.iter().any(|name| scale::is_base(name)) {
        return None;
    }
    declaration.map(|decl| (decl, read))
}

pub(crate) fn parse_with_roles(
    plan: &Plan,
    binding: &BindingsRow,
    value: &Value,
    allow_roles: bool,
) -> Option<Declaration> {
    parse_with_roles_and_themes(plan, binding, value, allow_roles).map(|(decl, _)| decl)
}

/// `value` as `column` has it, where a column decides it: a metric the compiler names on
/// a row it implied, or the base lengths a row that takes a length names, whole or inside
/// a math function. `None` where no column decides the value or `column` gives it none.
pub(super) fn in_column(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    column: Column,
) -> Option<Value> {
    use exact_kernel_style::style::{metrics, scale, theme, StyleValue as K};
    let id = exact_kernel_style::StyleId::from_bit(u32::from(b.id))?;
    let text = value.as_str()?;
    if let Some(row) = metrics::named(text) {
        if b.written {
            return None;
        }
        let val = match (column, row.name) {
            (Column::Ios, "grouped-row-inset" | "grouped-row-padding-end") => {
                metrics::MetricValue::Number(
                    exact_core_plan::presentation::UIKIT_GROUPED_ROW_INSET as _,
                )
            }
            _ => metrics::value(row, column),
        };
        if column == Column::Mac && id == exact_kernel_style::StyleId::BackgroundColor {
            // The named Mac surface is a tint over the window or sheet. Its
            // opaque fallback is for hosts that cannot resolve the name.
            let surface = match row.name {
                "grouped-card-fill" => Some((
                    "-exact-secondary-grouped-background",
                    "light-dark(#00000008, #ffffff08)",
                )),
                "grouped-ground" | "grouped-page-ground" => {
                    Some(("-exact-grouped-background", "transparent"))
                }
                _ => None,
            };
            if let Some((role, default)) = surface {
                let themed = plan
                    .theme
                    .iter()
                    .any(|r| plan.str(r.role).eq_ignore_ascii_case(role));
                return Some(Value::str(if themed { role } else { default }));
            }
        }
        if matches!(val, metrics::MetricValue::Text("unset")) {
            return Some(Value::Option(None));
        }
        return Some(match metrics::as_written(id, val)? {
            K::Number(n) => Value::Number(n),
            K::Text(s) => Value::str(&s),
            K::Auto => Value::str("auto"),
            K::Percent(n) => Value::str(&format!("{n}%")),
            _ => return None,
        });
    }
    if !theme::admits(theme::Kind::Length, id) {
        return None;
    }
    // A name the design defines is the design's in every column.
    let base = |word: &str| {
        let own = plan.theme.iter().any(|row| plan.str(row.name) == word);
        (!own)
            .then(|| scale::of(word, column))
            .flatten()
            .map(scale::css)
    };
    let text = text.trim();
    base(text)
        .or_else(|| theme::math_with(text, base))
        .map(|text| Value::str(&text))
}

/// Resolve `ColorValue::Role(id)` under literal-colour Apple links (`!allow_roles`),
/// checking fixed literal `plan.theme` role overrides first (e.g. `AccentColor` in `app.forma`,
/// `LLP 1258.003` D3) before falling back to `roles::role_pair(id, Column::Apple)`.
pub(super) fn resolve_role_pair(plan: &Plan, role_id: u8) -> Option<[u32; 2]> {
    use exact_kernel_style::style::roles;
    let info = roles::role_of(role_id)?;
    let fixed = plan
        .theme
        .iter()
        .find(|r| r.slices.len == 0 && plan.str(r.role).eq_ignore_ascii_case(info.name));
    fixed
        .and_then(|r| literal_role(plan, plan.str(r.name)))
        .or_else(|| apple_pair(role_id))
}

fn literal_role(plan: &Plan, name: &str) -> Option<[u32; 2]> {
    use exact_kernel_style::{ColorValue, StyleId, StyleProps};
    let lit = (super::THEME.colour)(plan, name)?;
    let mut patch = StyleProps::default();
    let b = BindingsRow {
        kind: exact_plan::BindingKind::Style,
        id: StyleId::TextColor as u16,
        expr: exact_plan::Code { offset: 0, len: 0 },
        written: true,
    };
    set_binding_style(&mut patch, &b, &Value::str(lit), plan).ok()?;
    match patch.text_color {
        ColorValue::Fixed(c) => Some([c.0, c.0]),
        ColorValue::LightDark(l, d) => Some([l.0, d.0]),
        _ => None,
    }
}

fn apple_pair(role_id: u8) -> Option<[u32; 2]> {
    use exact_kernel_style::{style::roles, ColorValue};
    match roles::role_pair(role_id, roles::Column::Apple) {
        ColorValue::Fixed(c) => Some([c.0, c.0]),
        ColorValue::LightDark(l, d) => Some([l.0, d.0]),
        _ => None,
    }
}

fn palette_role(plan: &Plan, role: u8) -> Option<[u32; 3]> {
    let name = exact_kernel_style::style::roles::role_of(role)?.name;
    let mut matches = plan
        .theme
        .iter()
        .filter(|r| plan.str(r.role).eq_ignore_ascii_case(name));
    if let Some(row) = matches.next() {
        if row.slices.len != 0 || matches.next().is_some() {
            return None;
        }
        let [light, dark] = literal_role(plan, plan.str(row.name))?;
        return Some([light, dark, 0]);
    }
    let [light, dark] = apple_pair(role)?;
    Some([light, dark, u32::from(role) + 1])
}

/// Pack a CSS `grid-column` / `grid-row` placement (`GridPlacement`) into two `u32` words
/// (`0 = Auto`, `(1<<30) | (line as u16)`, `(2<<30) | span`), refusing named lines (`LLP 1258.003` D3).
fn pack_grid_placement(text: &str) -> Option<[u32; 2]> {
    use exact_kernel_style::style::grid::{GridLine, GridPlacement};
    let parsed = GridPlacement::parse(text)?;
    let pack_line = |line: &GridLine| -> Option<u32> {
        match *line {
            GridLine::Auto => Some(0),
            GridLine::Line(n) if n != 0 => Some((1u32 << 30) | u32::from(n as u16)),
            GridLine::Span(n) if n != 0 => Some((2u32 << 30) | u32::from(n)),
            _ => None,
        }
    };
    Some([pack_line(&parsed.start)?, pack_line(&parsed.end)?])
}

/// The row setter's answer for one declaration, read in whatever column the process
/// shows: only [`parse`] calls it, for a value no column decides.
fn set(
    plan: &Plan,
    binding: &BindingsRow,
    value: &Value,
    allow_roles: bool,
) -> Option<Declaration> {
    use exact_kernel_style::{
        style::relative::Unit, ColorValue, RowValue, StyleId as K, StyleProps,
    };
    let id = K::from_bit(u32::from(binding.id))?;
    if id == K::RotateAxis {
        return None;
    }
    if id == K::Rotate {
        let (axis, degrees) = super::paint::rotation(value)?;
        if unsets(binding.id, value) {
            return Some(Declaration::Paint(super::paint::PaintOp::clear_rotation()));
        }
        return Some(Declaration::Paint(super::paint::PaintOp::rotation(
            axis.map(f32::to_bits),
            degrees.to_bits(),
        )));
    }
    if matches!(id, K::Transition | K::LayoutTransition) {
        let text = exact_core_plan::presentation::transition_text(value)?;
        if text != "none" {
            // A layout choice carries its duration; the plan fixed the rest of its timing.
            let seconds = (id == K::LayoutTransition)
                .then(|| exact_core_plan::presentation::layout_duration(text))
                .flatten();
            return Some(seconds.map_or(Declaration::Clear, |s| {
                Declaration::Paint(super::paint::PaintOp::layout_duration(s.to_bits()))
            }));
        }
        return Some(Declaration::Paint(super::paint::PaintOp::skip_transition(
            id == K::LayoutTransition,
        )));
    }
    if id == K::ControlSize {
        use exact_core::style_ir::{
            literal::{value_in, Literal},
            StylePropId,
        };
        return value_in(
            StylePropId::CONTROL_SIZE,
            Literal::Str(value.as_str()?),
            None,
        )
        .map(Declaration::Set);
    }
    if id == K::SafeArea {
        let policy = exact_kernel_style::safe_area::Ignore::from_plan(value.as_str()?)?;
        return Some(Declaration::Set(StyleValue::Keyword(policy.bits())));
    }
    if matches!(id, K::GridColumn | K::GridRow) {
        if matches!(value, Value::Option(None)) || unsets(binding.id, value) {
            return Some(Declaration::Clear);
        }
        let pair = match value {
            Value::Number(n) => pack_grid_placement(&exact_num::Shortest(*n).to_string()),
            _ => pack_grid_placement(value.as_str()?),
        }?;
        return Some(Declaration::Set(StyleValue::GridPlacement(pair)));
    }
    if matches!(id, K::Width | K::Height) {
        if let Some(word) = value.as_str().map(str::trim) {
            if word.eq_ignore_ascii_case("min-content") {
                return Some(Declaration::Set(StyleValue::Keyword(0)));
            }
            if word.eq_ignore_ascii_case("max-content") {
                return Some(Declaration::Set(StyleValue::Keyword(1)));
            }
            if word.eq_ignore_ascii_case("fit-content") {
                return Some(Declaration::Set(StyleValue::Keyword(2)));
            }
        }
    }
    if id == K::GridTemplateColumns {
        let word = value.as_str()?;
        let offset = super::grid_template_id::<true>(plan, binding, word)?;
        super::grid::tracks(word)?;
        return Some(Declaration::Set(StyleValue::GridColumns(offset)));
    }
    if id == K::SymbolPalette {
        let mut patch = StyleProps::default();
        set_binding_style(&mut patch, binding, value, plan).ok()?;
        let RowValue::SymbolPalette(palette) = patch.get(id) else {
            return None;
        };
        let mut colors = Vec::new();
        for color in &palette.0 {
            colors.push(match *color {
                ColorValue::Fixed(c) => [c.0, c.0, 0],
                ColorValue::LightDark(l, d) => [l.0, d.0, 0],
                ColorValue::Role(role) => palette_role(plan, role)?,
                _ => return None,
            });
        }
        return Some(Declaration::Palette(colors.into()));
    }
    if id == K::BackgroundImage {
        let mut patch = StyleProps::default();
        set_binding_style(&mut patch, binding, value, plan).ok()?;
        let RowValue::BackgroundImage(image) = patch.get(id) else {
            return None;
        };
        return paint_values::gradient(image).map(Declaration::Gradient);
    }
    if id == K::BoxShadow {
        use super::paint::{ShadowColour, ShadowLayer, ShadowList};
        let mut patch = StyleProps::default();
        set_binding_style(&mut patch, binding, value, plan).ok()?;
        if !patch.mask.has(id) {
            return None;
        }
        let layers = patch.box_shadow.shadows();
        if layers.is_empty() {
            return Some(Declaration::EmptyShadow);
        }
        let layers = layers
            .iter()
            .map(|s| {
                Some(ShadowLayer {
                    colour: match s.color {
                        ColorValue::Fixed(c) => ShadowColour::Fixed(c.0),
                        ColorValue::LightDark(l, d) => ShadowColour::Pair([l.0, d.0]),
                        ColorValue::Role(role_id) if !allow_roles => {
                            ShadowColour::Pair(resolve_role_pair(plan, role_id)?)
                        }
                        ColorValue::Platform(pid) if !allow_roles => {
                            let fb = exact_kernel_style::style::roles::platform(pid)?.fallback;
                            match fb {
                                ColorValue::Fixed(c) => ShadowColour::Fixed(c.0),
                                ColorValue::LightDark(l, d) => ShadowColour::Pair([l.0, d.0]),
                                _ => return None,
                            }
                        }
                        _ => return None,
                    },
                    geometry: [s.offset.x, s.offset.y, s.blur, s.spread].map(f32::to_bits),
                    inset: s.inset,
                })
            })
            .collect::<Option<Box<[_]>>>()?;
        return Some(Declaration::Shadows(ShadowList::new(layers)));
    }
    if matches!(id, K::Animation | K::ExitAnimation) {
        return paint_values::parse_keyframe_anim(plan, id, value);
    }
    if let Some(field) = super::paint::field(id.name()) {
        if matches!(value, Value::Option(None)) || unsets(binding.id, value) {
            return Some(Declaration::Clear);
        }
        return paint_values::parse(plan, binding, id, field, value, allow_roles)
            .map(Declaration::Paint);
    }
    let box_property = super::style_operand(id).filter(|&p| box_values::supports(p));
    // Read a computed percentage from its original text before the row setter
    // narrows it to f32. Authored dimensions still go through box_values.
    if box_property.is_some()
        && id.codec() == exact_kernel_style::StyleCodec::Dimension
        && value.as_str().is_some_and(|s| s.trim_end().ends_with('%'))
        && super::binding_closed_values(plan, binding, |_| Some(())).is_none()
    {
        return super::parse_scalar_open(plan, binding, value);
    }
    if box_property.is_none()
        && !matches!(
            id,
            K::TextColor
                | K::FontSize
                | K::LineHeight
                | K::FontStyle
                | K::FontFamily
                | K::FontVariantNumeric
                | K::FontWeight
                | K::TextAlign
                | K::Direction
                | K::PlaceholderColor
                | K::PointerEvents
                | K::ScrollbarWidth
                | K::ScrollSnapType
                | K::ScrollSnapAlign
                | K::AspectRatio
                | K::LetterSpacing
                | K::LineClamp
                | K::WhiteSpace
                | K::TextOverflow
                | K::TextDecorationLine
                | K::OverflowWrap
                | K::Hyphens
                | K::TextWrapStyle
                | K::FieldSizing
                | K::TextBoxTrim
                | K::TextBoxEdge
        )
    {
        return None;
    }
    // A bound grid loses a text's first-line baseline. An unset or invalid
    // keyword could change which solver the product needs.
    if id == K::Display && !matches!(value.as_str(), Some("block" | "flex" | "none")) {
        return None;
    }
    if id == K::OverflowX && !matches!(value.as_str(), Some("auto" | "scroll")) {
        return None;
    }
    let resolved;
    let value = if id == K::TextColor {
        if let Some(ink) = value
            .as_str()
            .and_then(|name| (super::THEME.colour)(plan, name))
        {
            resolved = Value::str(ink);
            &resolved
        } else {
            value
        }
    } else {
        value
    };
    if let Some(text) = value.as_str() {
        // Contextual lookups require a selected theme or a host colour receipt, except fixed
        // `family` theme tokens (`kind == 6`) resolved directly onto `plan.stacks`.
        let lower = text.to_ascii_lowercase();
        let fixed_family_token = id == K::FontFamily
            && plan.theme.iter().any(|r| {
                r.kind == 6
                    && r.slices.len == 0
                    && plan.str(r.role).is_empty()
                    && plan.str(r.name) == text.trim()
            });
        if lower.contains("color(--")
            || text.contains("-exact-platform-color(")
            || (box_property.is_some()
                && lower.contains("-exact-")
                && !lower.contains("env(-exact-")
                && !lower.contains("var(--exact-safe-area-inset-")
                && !exact_kernel_style::style::env::reads_local_region(&lower)
                && !exact_kernel_style::style::env::reads_window_insets(&lower)
                && !lower.contains(exact_kernel_style::style::env::KEYBOARD_BOTTOM))
            || (!fixed_family_token
                && exact_kernel_style::style::theme::names(text.trim())
                && exact_kernel_style::style::roles::role(text).is_none())
        {
            return None;
        }
    }
    // A branch that leaves no value removes the declaration, as an authored clear does.
    if matches!(value, Value::Option(None)) || unsets(binding.id, value) {
        return Some(Declaration::Clear);
    }
    math::link_segments();
    let mut patch = StyleProps::default();
    if set_binding_style(&mut patch, binding, value, plan).is_err() {
        if id == K::PlaceholderColor {
            return None;
        }
        let mut shown = String::new();
        exact_plan::value::untyped_json(value, &mut shown);
        return Some(Declaration::Invalid(format!(
            "invalid {} value {shown}; unset",
            id.name().replace('_', "-")
        )));
    }
    if !patch.mask.has(id) {
        return None;
    }
    if id == K::PlaceholderColor {
        return match patch.get(id) {
            RowValue::ColorValue(ColorValue::Fixed(c)) => {
                Some(Declaration::PlaceholderColour([c.0, c.0]))
            }
            RowValue::ColorValue(ColorValue::LightDark(l, d)) => {
                Some(Declaration::PlaceholderColour([l.0, d.0]))
            }
            _ => None,
        };
    }
    if let Some(p) = box_property {
        return box_values::lower(p, id, &patch, value)
            .filter(|v| !p.scroll_spacing() || !matches!(v, StyleValue::Math(_)))
            .map(Declaration::Set);
    }
    let typed = match id {
        K::TextColor => match patch.text_color {
            ColorValue::Fixed(c) => StyleValue::Color(c.0),
            ColorValue::LightDark(l, d) => StyleValue::ColorPair([l.0, d.0]),
            ColorValue::Role(id) if allow_roles => StyleValue::ColorRole(id + 1),
            ColorValue::Role(id) => StyleValue::ColorPair(resolve_role_pair(plan, id)?),
            ColorValue::Platform(pid) if !allow_roles => {
                match exact_kernel_style::style::roles::platform(pid)?.fallback {
                    ColorValue::Fixed(c) => StyleValue::Color(c.0),
                    ColorValue::LightDark(l, d) => StyleValue::ColorPair([l.0, d.0]),
                    _ => return None,
                }
            }
            ColorValue::Wide(_) => match patch.text_color.fallback() {
                ColorValue::Fixed(c) => StyleValue::Color(c.0),
                ColorValue::LightDark(l, d) => StyleValue::ColorPair([l.0, d.0]),
                _ => return None,
            },
            _ => return None,
        },
        K::PointerEvents => match patch.get(id) {
            RowValue::Enum(word @ ("auto" | "none")) => {
                StyleValue::Keyword(u16::from(word == "auto"))
            }
            _ => return None,
        },
        K::ScrollbarWidth => match patch.get(id) {
            RowValue::Enum(word) => {
                StyleValue::Keyword(exact_core::style_ir::literal::scrollbar_width(word)?)
            }
            _ => return None,
        },
        K::ScrollSnapType => match patch.get(id) {
            RowValue::Enum(word) => {
                StyleValue::Keyword(exact_core::style_ir::literal::scroll_snap_type(word)?)
            }
            _ => return None,
        },
        K::ScrollSnapAlign => match patch.get(id) {
            RowValue::Enum(word) => {
                StyleValue::Keyword(exact_core::style_ir::literal::scroll_snap_align(word)?)
            }
            _ => return None,
        },
        K::AspectRatio => {
            use exact_core::style_ir::{
                literal::{value_in, Literal},
                StylePropId,
            };
            let raw = match value {
                Value::Number(n) => Some(Literal::Number(*n)),
                _ => value.as_str().map(Literal::Str),
            };
            if let Some(ratio) = raw.and_then(|v| value_in(StylePropId::ASPECT_RATIO, v, None)) {
                return Some(Declaration::Set(ratio));
            }
            match patch.get(id) {
                RowValue::AspectRatio(r) => match (r.auto, r.ratio) {
                    (true, None) => StyleValue::Auto,
                    (false, Some([w, h])) => StyleValue::Ratio([w.to_bits(), h.to_bits()]),
                    (true, Some([w, h])) => StyleValue::AutoRatio([w.to_bits(), h.to_bits()]),
                    (false, None) => return None,
                },
                _ => return None,
            }
        }
        K::LetterSpacing => match patch.relative.get(id) {
            Some((Unit::Rem, n)) if n.is_finite() => StyleValue::Rem(n.to_bits()),
            Some((Unit::Em, n)) => StyleValue::Em(n.to_bits()),
            Some(_) => return None,
            None => StyleValue::Factor(patch.letter_spacing.to_bits()),
        },
        K::LineClamp => StyleValue::Integer(patch.line_clamp),
        K::WhiteSpace => StyleValue::Keyword(patch.white_space as u16),
        K::TextOverflow => StyleValue::Keyword(patch.text_overflow as u16),
        K::TextDecorationLine => StyleValue::Keyword(patch.text_decoration_line as u16),
        K::OverflowWrap => StyleValue::Keyword(patch.overflow_wrap as u16),
        K::Hyphens => StyleValue::Keyword(patch.hyphens as u16),
        K::TextWrapStyle => StyleValue::Keyword(patch.text_wrap_style as u16),
        K::FieldSizing => StyleValue::Keyword(patch.field_sizing as u16),
        K::TextBoxTrim => StyleValue::Keyword(patch.text_box_trim as u16),
        K::TextBoxEdge => StyleValue::Keyword(patch.text_box_edge as u16),
        K::FontStyle => StyleValue::Keyword(patch.font_style as u16),
        K::FontFamily => StyleValue::Keyword(patch.font_family),
        K::FontVariantNumeric => StyleValue::Keyword(patch.font_variant_numeric.into()),
        // A relative row holds a provisional length until the host supplies its body size.
        K::LineHeight | K::FontSize => match patch.relative.get(id) {
            Some((Unit::FontMath(expr), _)) => {
                StyleValue::Math(math::intern(exact_kernel_style::Dimension::Compare(expr)))
            }
            Some((Unit::Viewport(axis), amount)) => StyleValue::Math(math::intern(
                exact_kernel_style::Dimension::Viewport(axis, amount),
            )),
            Some((Unit::Rem, n)) if n >= 0. && n.is_finite() => StyleValue::Rem(n.to_bits()),
            _ if id == K::LineHeight => match patch.line_height {
                exact_kernel_style::LineHeight::Normal => StyleValue::Auto,
                exact_kernel_style::LineHeight::Number(n) if n.is_finite() && n >= 0. => {
                    StyleValue::Factor(n.to_bits())
                }
                exact_kernel_style::LineHeight::Length(n) => {
                    let units = f64::from(n) * 64.;
                    if units != f64::from(units as i32) || units < 0. {
                        return None;
                    }
                    StyleValue::Length(units as i32)
                }
                _ => return None,
            },
            Some((Unit::Em, n)) if n >= 0. && n.is_finite() => StyleValue::Factor(n.to_bits()),
            Some((Unit::TextStyle(i), 1.)) => StyleValue::NamedFont(u16::from(i)),
            Some((Unit::TextStyleAtMost(i), cap)) => {
                StyleValue::CappedFont(u16::from(i), cap.to_bits())
            }
            Some(_) => return None,
            None => exact_core::style_ir::literal::value_in(
                exact_core::style_ir::StylePropId::FONT_SIZE,
                exact_core::style_ir::literal::Literal::Number(f64::from(patch.font_size)),
                None,
            )?,
        },
        K::FontWeight if (1..=1000).contains(&patch.font_weight) => {
            StyleValue::Keyword(patch.font_weight)
        }
        K::TextAlign => StyleValue::Keyword(patch.text_align as u16 + 1),
        K::Direction => StyleValue::Direction(match patch.direction {
            exact_kernel_style::Direction::Ltr => Direction::Ltr,
            exact_kernel_style::Direction::Rtl => Direction::Rtl,
        }),
        _ => return None,
    };
    Some(Declaration::Set(typed))
}

/// What a column decides, for a session in `column`: a metric the compiler names or a
/// base length an author names, as that column has it. A product embeds only the
/// representable answers for its own literals, one for each column that has one.
pub fn metric(plan: &Plan, b: &BindingsRow, value: &Value, column: Column) -> Option<Declaration> {
    metric_with_roles(plan, b, value, column, DEFAULT_ALLOW_ROLES)
}

pub(super) fn appkit_metric(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    column: Column,
) -> Option<Declaration> {
    // A grouped card uses the Mac surface and the gap between rows.
    // Its list still shares the other Apple layout metrics.
    let column = match (column, b.written, value.as_str()) {
        (
            Column::Web,
            false,
            Some(
                "-exact-grouped-card-fill"
                | "-exact-grouped-symbol-tint"
                | "-exact-grouped-checkmark-tint"
                | "-exact-grouped-card-radius"
                | "-exact-grouped-separator-gap"
                | "-exact-grouped-card-inset"
                | "-exact-grouped-row-inset"
                | "-exact-grouped-row-padding-end"
                | "-exact-grouped-row-padding-block"
                | "-exact-grouped-row-min-height"
                | "-exact-grouped-page-ground"
                | "-exact-grouped-ground",
            ),
        ) => Column::Mac,
        _ => column,
    };
    metric_literal_colours(plan, b, value, column)
}

pub(super) fn metric_literal_colours(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    column: Column,
) -> Option<Declaration> {
    metric_with_roles(plan, b, value, column, false)
}

pub(super) fn parse_in_column(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    column: Column,
) -> Option<Declaration> {
    match in_column(plan, b, value, column) {
        Some(written) => parse_metric(plan, b, value, &written, column, DEFAULT_ALLOW_ROLES),
        None => parse(plan, b, value),
    }
}

fn parse_metric(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    written: &Value,
    column: Column,
    allow_roles: bool,
) -> Option<Declaration> {
    // A template symbol can inherit its view's live tint even when text uses
    // literal colours. Keep explicit theme colours on the usual path.
    let symbol_tint = !b.written
        && matches!(
            value.as_str(),
            Some("-exact-grouped-symbol-tint" | "-exact-grouped-checkmark-tint")
        )
        && b.id == exact_kernel_style::StyleId::TextColor as u16
        && written.as_str() == Some("AccentColor")
        && !plan
            .theme
            .iter()
            .any(|r| plan.str(r.role).eq_ignore_ascii_case("AccentColor"));
    let parsed = parse_with_roles(plan, b, written, allow_roles || symbol_tint)?;
    use exact_core::style_ir::StylePropId as P;
    use exact_kernel_style::style::metrics;
    let Declaration::Set(length @ (StyleValue::Length(_) | StyleValue::Points(_))) = &parsed else {
        return Some(parsed);
    };
    let id = exact_kernel_style::StyleId::from_bit(u32::from(b.id))?;
    let resolved = match (value.as_str()?, super::style_operand(id)) {
        ("-exact-grouped-card-inset", Some(P::MARGIN_LEFT | P::MARGIN_RIGHT))
        | ("-exact-grouped-section-top-first", Some(P::MARGIN_TOP)) => {
            StyleValue::ControllerMargin(length.length(0).ok()??)
        }
        ("-exact-grouped-label-inset", Some(P::PAD_LEFT | P::PAD_RIGHT))
            if column == Column::Ios =>
        {
            let metrics::MetricValue::Number(card) =
                metrics::named("-exact-grouped-card-inset")?.ios
            else {
                return None;
            };
            StyleValue::ControllerPadding(
                exact_core::layout_seam::point_units(card as f32).ok()?,
                exact_core_plan::presentation::UIKIT_GROUPED_ROW_INSET * 64,
            )
        }
        _ => return Some(parsed),
    };
    Some(Declaration::Set(resolved))
}

pub(super) fn metric_with_roles(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    column: Column,
    allow_roles: bool,
) -> Option<Declaration> {
    let id = exact_kernel_style::StyleId::from_bit(u32::from(b.id))?;
    let is_paint = super::paint::field(id.name()).is_some();
    if !is_paint {
        super::style_operand(id)?;
    }
    let written = in_column(plan, b, value, column)?;
    // Keep authored scale tokens separate from compiler-selected row metrics.
    let row_length = !b.written
        && value
            .as_str()
            .and_then(exact_kernel_style::style::metrics::named)
            .is_some()
        && super::style_operand(id).is_some_and(|p| p.font_relative_length());
    if row_length {
        use exact_kernel_style::style::relative::{named_length, Unit};
        if let Some(Unit::Ramp(index)) = written.as_str().and_then(named_length) {
            return Some(Declaration::Set(StyleValue::LengthRamp(index)));
        }
    }
    match parse_metric(plan, b, value, &written, column, allow_roles)? {
        d @ Declaration::Clear => Some(d),
        d @ Declaration::Paint(_) if is_paint => Some(d),
        d @ Declaration::Set(StyleValue::Em(_)) if row_length => Some(d),
        d @ Declaration::Set(StyleValue::Rem(_)) if id == exact_kernel_style::StyleId::FontSize => {
            Some(d)
        }
        Declaration::Set(
            v @ (StyleValue::Length(_)
            | StyleValue::ControllerMargin(_)
            | StyleValue::ControllerPadding(..)
            | StyleValue::Points(_)
            | StyleValue::Calc(_)
            | StyleValue::Percent(_)
            | StyleValue::Auto
            | StyleValue::Keyword(_)
            | StyleValue::Factor(_)
            | StyleValue::Hairline
            | StyleValue::NamedFont(_)
            | StyleValue::CappedFont(..)
            | StyleValue::Color(_)
            | StyleValue::ColorPair(_)
            | StyleValue::ColorRole(_)),
        ) => Some(Declaration::Set(v)),
        _ => None,
    }
}

/// Whether `value` is a CSS-wide keyword that leaves row `id` unset.
pub(super) fn unsets(id: u16, value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        exact_kernel_style::StyleId::from_bit(u32::from(id)).is_some_and(|style| {
            exact_kernel_style::StyleValue::text_unsets(text, style)
                || (style == exact_kernel_style::StyleId::FontFamily
                    && ["revert", "revert-layer"]
                        .iter()
                        .any(|kw| text.trim().eq_ignore_ascii_case(kw)))
        })
    })
}

/// Parse one style binding of `plan` into `patch` without depending on `exact-runner`.
pub(super) fn set_binding_style(
    patch: &mut exact_kernel_style::StyleProps,
    binding: &BindingsRow,
    value: &Value,
    plan: &Plan,
) -> Result<exact_kernel_style::StyleId, ()> {
    use exact_kernel_style::{style, StyleCodec, StyleId, StyleProps, StyleValue};
    if binding.written
        && value
            .as_str()
            .is_some_and(|t| style::metrics::named(t).is_some())
    {
        return Err(());
    }
    if let Some(text) = value.as_str() {
        if text.contains("-exact-platform-color(") && !plan.strings.iter().any(|s| s == text) {
            return Err(());
        }
    }
    let has_profile_fn = value.as_str().is_some_and(|t| {
        t.as_bytes()
            .windows(8)
            .any(|w| w.eq_ignore_ascii_case(b"color(--"))
    });
    let _profiles =
        (has_profile_fn || (!plan.theme.is_empty() && !plan.profiles.is_empty())).then(|| {
            style::profiled::declarations(
                plan.profiles
                    .iter()
                    .map(|r| (plan.str(r.name), plan.str(r.src), plan.str(r.intent))),
            )
        });
    let _theme = (!plan.theme.is_empty() && value.is_str()).then(|| theme_batch::bind(plan));
    let style = StyleId::from_bit(u32::from(binding.id)).ok_or(())?;
    if style == StyleId::FontFamily {
        if value
            .as_str()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("initial"))
        {
            let initial = f64::from(StyleProps::default().font_family);
            patch
                .set_dynamic(style, &StyleValue::Number(initial))
                .map_err(|_| ())?;
        } else if let Some(text) = value
            .as_str()
            .map(str::trim)
            .filter(|t| style::theme::names(t))
        {
            patch
                .set_dynamic(style, &StyleValue::Text(text.into()))
                .map_err(|_| ())?;
        } else if let Some(text) = value.as_str() {
            let trimmed = text.trim();
            let idx = exact_kernel_style::style::theme::typeface::family_key_of(trimmed);
            let stack_id = plan
                .stacks
                .iter()
                .enumerate()
                .find_map(|(i, s)| {
                    let names = s.members.iter().map(|m| {
                        let member = plan.stack_member(m);
                        match member.family {
                            Some(f) => (true, plan.str(plan.familie(f).name)),
                            None => (false, member.kind.name()),
                        }
                    });
                    (exact_kernel_style::style::theme::typeface::family_key(names) == idx)
                        .then_some(i as u16)
                })
                .or_else(|| match trimmed.to_ascii_lowercase().as_str() {
                    "system-ui" | "-apple-system" => Some(0),
                    "ui-sans-serif" => Some(1),
                    "sans-serif" => Some(2),
                    "ui-serif" => Some(3),
                    "serif" => Some(4),
                    "ui-monospace" => Some(5),
                    "monospace" => Some(6),
                    "ui-rounded" => Some(7),
                    _ => None,
                })
                .ok_or(())?;
            patch
                .set_dynamic(style, &StyleValue::Number(f64::from(stack_id)))
                .map_err(|_| ())?;
        } else {
            let Value::Number(n) = value else {
                return Err(());
            };
            if !n.is_finite() || n.fract() != 0.0 || *n < 0.0 || (*n as usize) >= plan.stacks.len()
            {
                return Err(());
            }
            patch
                .set_dynamic(style, &StyleValue::Number(*n))
                .map_err(|_| ())?;
        }
    } else {
        let style_value = match value {
            Value::Number(n) => StyleValue::Number(*n),
            v @ exact_plan::str_value!() => match v.text() {
                t if style.codec() == StyleCodec::Dimension
                    && t.trim_matches(['\t', '\n', '\u{c}', '\r', ' '])
                        .eq_ignore_ascii_case("auto") =>
                {
                    StyleValue::Auto
                }
                t => match t
                    .strip_suffix('%')
                    .and_then(|p| exact_num::parse_f64(p).ok())
                {
                    Some(p) => StyleValue::Percent(p),
                    None => StyleValue::Text(t.into()),
                },
            },
            _ => return Err(()),
        };
        patch.set_dynamic(style, &style_value).map_err(|_| ())?;
    }
    if binding.written {
        patch.written.set(style);
    } else {
        patch.written.clear(style);
    }
    Ok(style)
}

#[cfg(test)]
thread_local! {
    pub(super) static THEME_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn plan_theme_table(plan: &Plan) -> exact_kernel_style::style::theme::Table {
    #[cfg(test)]
    THEME_BUILDS.set(THEME_BUILDS.get() + 1);
    use exact_kernel_style::style::{
        roles,
        theme::{self, typeface, Kind},
    };
    let stacks: Vec<(String, u16)> = plan
        .stacks
        .iter()
        .enumerate()
        .map(|(id, stack)| {
            let names = stack.members.iter().map(|m| {
                let member = plan.stack_member(m);
                match member.family {
                    Some(f) => (true, plan.str(plan.familie(f).name)),
                    None => (false, member.kind.name()),
                }
            });
            (typeface::family_key(names), id as u16)
        })
        .collect();
    let stack = |family: &str| {
        let key = typeface::family_key_of(family);
        stacks.iter().find(|(k, _)| *k == key).map(|(_, id)| *id)
    };
    let entries: Vec<_> = plan
        .theme
        .iter()
        .flat_map(|row| {
            let kind = Kind::of(row.kind);
            let (name, role) = (plan.str(row.name), plan.str(row.role));
            let raw = match row.slices.len {
                0 => plan.str(row.value),
                _ => plan.str(plan.theme_slices[row.slices.start as usize].value),
            };
            let tint = roles::role(role).is_some_and(roles::tint);
            let varies = row.slices.len > 0;
            let value: std::borrow::Cow<'_, str> = match kind {
                Some(k @ (Kind::Type | Kind::Family)) => typeface::entry(k, raw, stack)
                    .map_or(std::borrow::Cow::Borrowed(raw), std::borrow::Cow::Owned),
                _ => std::borrow::Cow::Borrowed(raw),
            };
            kind.filter(|_| !tint)
                .map(|kind| (name, value.clone(), false, kind, varies))
                .into_iter()
                .chain(
                    (!role.is_empty() && !tint && kind == Some(Kind::Color)).then_some((
                        role,
                        value,
                        true,
                        Kind::Color,
                        varies,
                    )),
                )
        })
        .collect();
    theme::kinded(
        entries
            .iter()
            .map(|(n, v, r, k, va)| (*n, v.as_ref(), *r, *k, *va)),
    )
}

// A token can resolve to another binding's literal. Sort aliases after all
// authored values so the literal keeps its own declaration.
pub(super) fn guards(
    p: &Plan,
    id: exact_kernel_style::StyleId,
    v: &Value,
) -> Option<impl Iterator<Item = (bool, String)>> {
    let mut alias = None;
    let guard = match v {
        Value::Option(None) => "matches!(v, exact_plan::Value::Option(None))".into(),
        Value::Number(n) => format!(
            "matches!(v, exact_plan::Value::Number(n) if n.to_bits() == {})",
            n.to_bits()
        ),
        s => {
            let raw = s.as_str()?;
            // Display consumes the keyword itself. A token's colour is never a display value.
            alias = super::theme_fixed_literal(p, raw)
                .filter(|&resolved| id != exact_kernel_style::StyleId::Display && resolved != raw)
                .map(|resolved| (true, format!("v.as_str() == Some({resolved:?})")));
            format!("v.as_str() == Some({raw:?})")
        }
    };
    Some(std::iter::once((false, guard)).chain(alias))
}

// Only rule out a percentage when the final value is known. A branch
// could skip the last instruction and return a different unit.
pub(super) fn may_return_percent(plan: &Plan, binding: &BindingsRow) -> bool {
    use exact_plan::{Opcode::*, SlotsId, StrId, TypeKind};
    let mut reader = exact_plan::bytes::Reader::new(plan.code(binding.expr));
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
            !suffix.is_empty() && !suffix.ends_with('%')
        };
    }
    true
}

/// A product needs the host reading even if a conditional overlay is absent
/// at boot. Keep the numeric expression in Contract and link its surrounding
/// CSS once. Match both delimiters again when the actual value arrives.
pub(super) struct LengthTemplate<'a> {
    pub prefix: &'a str,
    pub suffix: &'a str,
    pub subtract: bool,
    pub combine: math::Combine,
    pub id: u32,
}

pub(super) fn open_lengths<'a>(
    plan: &'a Plan,
    binding: &BindingsRow,
    parse: fn(&Plan, &BindingsRow, &Value) -> Option<Declaration>,
) -> Option<Vec<LengthTemplate<'a>>> {
    use exact_kernel_style::StyleId::{Bottom, Height, Left, Right, Top, Width};
    use exact_plan::{Opcode, StrId};
    let mut out = Vec::new();
    if ![Width, Height, Top, Right, Bottom, Left]
        .iter()
        .any(|id| *id as u16 == binding.id)
    {
        return Some(out);
    }
    let code = plan.code(binding.expr);
    let mut reader = exact_plan::bytes::Reader::new(code);
    let mut prefix = None;
    while !reader.is_empty() {
        let (op, args) = exact_core_eval::instruction(&mut reader).ok()?;
        if op == Opcode::Str {
            let text = plan.str(StrId(args[0] as u32));
            if text.starts_with("calc(") || matches!(text, "min(" | "max(") {
                prefix = Some(text);
            }
        }
        if op != Opcode::Concat {
            continue;
        }
        let Some(head) = prefix.take() else { continue };
        let mut tail = exact_plan::bytes::Reader::new(&code[reader.position()..]);
        let (Opcode::Str, args) = exact_core_eval::instruction(&mut tail).ok()? else {
            continue;
        };
        if exact_core_eval::instruction(&mut tail).ok()?.0 != Opcode::Concat
            || !returns(code, reader.position() + tail.position())
        {
            continue;
        }
        let suffix = plan.str(StrId(args[0] as u32));
        if let Some(term) = length_template(head, suffix, |s| parse(plan, binding, &Value::str(s)))
        {
            out.push(term);
        }
    }
    Some(out)
}

// A helper drops its locals and a branch may jump over its alternative.
// Never select a host reader from a predicate or a partial concatenation.
fn returns(code: &[u8], mut at: usize) -> bool {
    use exact_plan::Opcode;
    while let Some(rest) = code.get(at..) {
        let mut reader = exact_plan::bytes::Reader::new(rest);
        let Ok((op, args)) = exact_core_eval::instruction(&mut reader) else {
            return false;
        };
        match op {
            Opcode::Return => return true,
            Opcode::DropLocal => at += reader.position(),
            Opcode::Jump if args[0] > at as u64 => at = args[0] as usize,
            _ => return false,
        }
    }
    false
}

fn length_template<'a>(
    prefix: &'a str,
    suffix: &'a str,
    parse: impl FnOnce(&str) -> Option<Declaration>,
) -> Option<LengthTemplate<'a>> {
    use exact_kernel_style::style::{env::Edge, Dimension};
    use math::Combine;
    let subtract = prefix.ends_with(" - ");
    let (combine, fixed) = if prefix.starts_with("calc(") && suffix == "px)" {
        let base = prefix.strip_suffix(if subtract { " - " } else { " + " })?;
        (Combine::Sum, format!("{base})"))
    } else {
        let combine = match prefix {
            "min(" => Combine::Min,
            "max(" => Combine::Max,
            _ => return None,
        };
        let other = suffix.strip_prefix("px,")?.strip_suffix(')')?.trim();
        (combine, other.to_owned())
    };
    let id = match parse(&fixed)? {
        Declaration::Set(StyleValue::Math(id)) => id,
        Declaration::Set(StyleValue::Inset(inset)) => math::intern(Dimension::Env(
            *Edge::ALL.get(usize::from(inset.edge))?,
            inset.adjustment as f32 / 64.,
        )),
        _ => return None,
    };
    Some(LengthTemplate {
        prefix,
        suffix,
        subtract,
        combine,
        id,
    })
}

/// A class choice can return a literal inset on one arm and compute a
/// number on the other. The scalar fallback cannot parse the literal.
/// Emit only strings returned directly, never operands of a predicate.
pub(super) fn open_padding(
    plan: &Plan,
    binding: &BindingsRow,
    parse: fn(&Plan, &BindingsRow, &Value) -> Option<Declaration>,
    arm: &mut impl FnMut(&Value, Declaration) -> Option<()>,
) -> Option<()> {
    use exact_kernel_style::StyleId::{PaddingBottom, PaddingLeft, PaddingRight, PaddingTop};
    use exact_plan::{Opcode, StrId};
    if ![PaddingTop, PaddingRight, PaddingBottom, PaddingLeft]
        .iter()
        .any(|id| *id as u16 == binding.id)
    {
        return Some(());
    }
    let code = plan.code(binding.expr);
    let mut reader = exact_plan::bytes::Reader::new(code);
    let mut word = None;
    while !reader.is_empty() {
        let (op, args) = exact_core_eval::instruction(&mut reader).ok()?;
        if let Some(id) = word.take() {
            if op == Opcode::Return || (op == Opcode::Jump && args[0] == code.len() as u64 - 1) {
                let value = Value::str(plan.str(id));
                if let Some(d @ Declaration::Set(StyleValue::Math(_) | StyleValue::Inset(_))) =
                    parse(plan, binding, &value)
                {
                    arm(&value, d)?;
                }
            }
        }
        if op == Opcode::Str {
            word = Some(StrId(args[0] as u32));
        }
    }
    Some(())
}

/// A helper can construct a fixed CSS expression after lowering its arguments
/// to locals. Evaluate only straight-line templates with the plan's own text
/// conversions. The emitted guard still compares the entire runtime string.
pub(super) fn fixed_template(p: &Plan, b: &BindingsRow) -> Option<Value> {
    use exact_core_eval::{Scope, Step, Trap};
    use exact_plan::{Opcode, Stdlib};
    struct Closed;
    impl Scope for Closed {
        fn slot(&mut self, _: exact_plan::SlotsId, pc: usize) -> Result<Value, Trap> {
            Err(Trap::Malformed { pc })
        }
        fn executable(&self, _: u32) -> Option<std::rc::Rc<[Step]>> {
            None
        }
        fn cut(&self, _: Option<u32>) -> Option<u16> {
            None
        }
    }
    let code = p.code(b.expr);
    let mut reader = exact_plan::bytes::Reader::new(code);
    let mut joined = false;
    while !reader.is_empty() {
        let (op, args) = exact_core_eval::instruction(&mut reader).ok()?;
        match op {
            Opcode::Number
            | Opcode::Str
            | Opcode::BindLocal
            | Opcode::LoadLocal
            | Opcode::DropLocal
            | Opcode::Neg
            | Opcode::Return => {}
            Opcode::Call if args[0] == Stdlib::ToString as u64 => {}
            Opcode::Concat => joined = true,
            _ => return None,
        }
    }
    if !joined {
        return None;
    }
    exact_core_eval::run(&exact_core_eval::lower(code).ok()?, p, &mut Closed).ok()
}

#[cfg(test)]
#[path = "style_tests.rs"]
mod tests;
