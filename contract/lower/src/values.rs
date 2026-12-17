//! Attribute values checked against what they set, at compile time: a
//! literal style value by the kernel's own row parser, a computed one and a
//! prop by type (LLP 1017 P1a).
use crate::style_names::press_refusal;
use crate::{edits, err, media, symbols, tags, vocab, FontUse, LowerError};
use contract_syntax::{Attr, Expr, Span, TemplatePart, UnOp};
use contract_types::{Ref, Scope, Shapes, Ty};
use exact_kernel_style::style::sides as box_sides;
use exact_kernel_style::{PropId, StyleId, StyleProps, StyleValue, StyleValueError};
use std::{cell::Cell, rc::Rc};

mod prop_syntax;
mod style_syntax;
pub(crate) use prop_syntax::{prop_syntax, PropSyntax};
use style_syntax::row_syntax;
pub(crate) use style_syntax::{grid_tokens, style_syntax, StyleSyntax};

/// A literal, as an author wrote it, for a message.
fn literal_text(e: &Expr) -> String {
    match e {
        Expr::Number(n, _) => format!("{n}"),
        Expr::Str(s, _) => format!("\"{s}\""),
        Expr::Bool(b, _) => format!("{b}"),
        _ => "…".into(),
    }
}
/// A string literal's text, or a template's whose every part is literal, as
/// a component's prop can leave one: what the attribute says, whatever the app does.
fn constant_text(e: &Expr) -> Option<String> {
    match e {
        Expr::Str(s, _) => Some(s.clone()),
        Expr::Template(parts, _) => parts
            .iter()
            .map(|part| match part {
                TemplatePart::Text(t) | TemplatePart::Expr(Expr::Str(t, _)) => Some(t.as_str()),
                TemplatePart::Expr(_) => None,
            })
            .collect(),
        _ => None,
    }
}
/// `navigationSplit`'s column width written as a number: its text, as the
/// prop carries it (LLP 1116.004 D1.2).
pub(crate) fn split_width(e: &Expr) -> Option<Expr> {
    match e {
        Expr::Number(n, span) => Some(Expr::Str(n.to_string(), *span)),
        _ => None,
    }
}
/// `glassGroup`'s value to compile (LLP 1053.000.000 D1, 1053.000.000.000
/// D1): each literal spacing, at the top and in every arm of a choice, is 0 to
/// 10,000 points; `"auto"` is rewritten to the reserved `-1`; any other string
/// literal is refused.
pub(crate) fn glass_group(e: &Expr) -> Result<Expr, LowerError> {
    match e {
        Expr::Str(s, span) if s == "auto" => Ok(Expr::Number(-1.0, *span)),
        Expr::Str(s, span) => err(
            "lower-attr-value",
            format!("`glassGroup` takes a spacing in points or `\"auto\"`; given `\"{s}\"`"),
            *span,
        ),
        Expr::Ternary(c, a, b, span) => Ok(Expr::Ternary(
            c.clone(),
            Box::new(glass_group(a)?),
            Box::new(glass_group(b)?),
            *span,
        )),
        Expr::Match {
            subject,
            var,
            some,
            none,
            span,
        } => Ok(Expr::Match {
            subject: subject.clone(),
            var: var.clone(),
            some: Box::new(glass_group(some)?),
            none: Box::new(glass_group(none)?),
            span: *span,
        }),
        // A shared derive's `let`: its value rewritten only when it is a
        // spacing as written (a condition it binds is not), its body always.
        Expr::Let {
            name,
            value,
            body,
            span,
        } => Ok(Expr::Let {
            name: name.clone(),
            value: Box::new(if spacing_tree(value) {
                glass_group(value)?
            } else {
                (**value).clone()
            }),
            body: Box::new(glass_group(body)?),
            span: *span,
        }),
        _ => {
            if let Some(spacing) = numeric_literal(e) {
                if !(0.0..=10_000.0).contains(&spacing) {
                    return err(
                        "lower-attr-value",
                        format!("`glassGroup` takes a spacing from 0 to 10000 points, or `\"auto\"`; given {spacing}"),
                        e.span(),
                    );
                }
            }
            Ok(e.clone())
        }
    }
}
/// Whether a value is a spacing as written: `"auto"`, a number, or a choice
/// of them.
fn spacing_tree(e: &Expr) -> bool {
    match e {
        Expr::Str(s, _) => s == "auto",
        Expr::Ternary(_, a, b, _) => spacing_tree(a) && spacing_tree(b),
        Expr::Match { some, none, .. } => spacing_tree(some) && spacing_tree(none),
        Expr::Let { body, .. } => spacing_tree(body),
        _ => numeric_literal(e).is_some(),
    }
}
pub(crate) fn numeric_literal(e: &Expr) -> Option<f64> {
    match e {
        Expr::Number(n, _) => Some(*n),
        Expr::Unary(UnOp::Neg, inner, _) => numeric_literal(inner).map(|n| -n),
        _ => None,
    }
}
fn whole_i64(n: f64) -> bool {
    n.is_finite() && n.fract() == 0.0 && n >= i64::MIN as f64 && n < -(i64::MIN as f64)
}
/// A CSS-text row's refusal with the kernel's own reason (LLP 1077).
fn named(e: &StyleValueError, v: &exact_kernel_style::StyleValue) -> Option<&'static str> {
    let exact_kernel_style::StyleValue::Text(t) = v else {
        return None;
    };
    match e {
        StyleValueError::BadTextStroke { reason, .. } => (*reason).into(),
        StyleValueError::BadBoxShadow { .. } => {
            exact_kernel_style::style::BoxShadows::check(t).err()
        }
        StyleValueError::BadTextShadow { .. } => {
            exact_kernel_style::style::TextShadow::check(t).err()
        }
        StyleValueError::BadFontFeatures { .. } => {
            exact_kernel_style::style::FontFeatures::check(t).err()
        }
        StyleValueError::BadCornerShape { .. } => {
            exact_kernel_style::corner::CornerShape::check(t).err()
        }
        StyleValueError::BadColor { .. } => exact_color::refusal(t),
        StyleValueError::BadMaskImage { .. } => {
            exact_kernel_style::gradient::BackgroundImage::check_mask(t).err()
        }
        _ => None,
    }
}
/// The kernel's refusal of a style value, in an author's words.
pub(crate) fn describe(e: &StyleValueError) -> String {
    match e {
        StyleValueError::WrongKind { expected, .. } => format!("expected {expected}"),
        StyleValueError::BadEnv { refusal, .. } => refusal.reason().into(),
        StyleValueError::BadComparison { reason, .. } => (*reason).into(),
        StyleValueError::UnknownEnumValue { style: StyleId::FontVariantLigatures } => "expected `normal`, `none`, or a space-separated list taking at most one of each pair: `common-ligatures` or `no-common-ligatures`, `discretionary-ligatures` or `no-discretionary-ligatures`, `historical-ligatures` or `no-historical-ligatures`, `contextual` or `no-contextual`".into(),
        StyleValueError::UnknownEnumValue { style } => format!(
            "expected one of {}",
            vocab::authored_names(*style).iter().map(|name| format!("{name:?}")).collect::<Vec<_>>().join(", ")
        ),
        StyleValueError::AutoNotAdmitted { .. } => "`auto` is not admitted here".into(),
        StyleValueError::OutOfRange { .. } => "out of the row's range".into(),
        StyleValueError::BadColor { .. } => "a color is a CSS colour: hex, `rgb()`, `hsl()`, `hwb()`, a named colour, `transparent`, or one in its own space: `color(display-p3 1 0 0)`, `oklch()`, `oklab()`, `lab()`, `lch()` (LLP 1100) — `light-dark(a, b)` of two, a role (`\"-exact-secondary-label\"`, `\"CanvasText\"`: LLP 1095, LLP 1081), or `-exact-platform-color(ios <name>Color, …, <fallback>)` written whole as a string literal".into(),
        StyleValueError::BadShapeOutside { .. } => "expected none, circle(), ellipse(), inset() with one round radius, or polygon() with at most 64 vertices; lengths are points/px or percentages".into(),
        StyleValueError::BadClipPath { .. } => "expected none, a CSS basic shape (inset, circle, ellipse, polygon), a local url(#id), or path() with valid SVG path data".into(),
        StyleValueError::BadAspectRatio { .. } => "expected auto, a ratio (`16 / 9`, or a number), or both (`auto 4 / 3`); numbers are nonnegative".into(),
        StyleValueError::BadBackgroundImage { .. } => "expected none, or up to four of linear-gradient(…), radial-gradient(…) and conic-gradient(…)".into(),
        StyleValueError::BadMaskImage { .. } => "expected none, or one linear-gradient(…), radial-gradient(…) or conic-gradient(…)".into(),
        StyleValueError::BadTextShadow { .. } => "expected none, or one shadow: <offset-x> <offset-y> [<blur>] and an optional colour".into(),
        StyleValueError::BadFontVariations { .. } => "expected normal, or up to eight axes as `\"wght\" 650, \"wdth\" 90`: a quoted four-character tag and a number".into(),
        StyleValueError::BadFontFeatures { .. } => "expected normal, or up to sixteen OpenType features as `\"cv05\", \"tnum\" 1, \"liga\" off`: a quoted four-character tag and an optional non-negative integer, `on` or `off` (CSS Fonts 4 §6.12)".into(),
        StyleValueError::BadCornerShape { .. } => "expected one to four of round, squircle, square, bevel, scoop, notch, superellipse(<number>) or -exact-continuous".into(),
        StyleValueError::BadDragTimeline { .. } => "expected none, or a `--name` and an optional axis (`x` or `y`)".into(),
        StyleValueError::BadAnimationTimeline { .. } => "expected auto, a `--name`, `scroll([nearest | root | self] [block | inline | x | y])` or `view([axis] [inset])`".into(),
        StyleValueError::BadAnimationRange { .. } => "expected normal, or one or two ends, each normal, a length or percentage, or a range name (cover, contain, entry, exit, entry-crossing, exit-crossing) with an optional length or percentage (`0px 300px`, `entry 20% cover 50%`)".into(),
        StyleValueError::BadPositionTryFallbacks { .. } => "expected none, or comma-separated attempts, each one to three of flip-block, flip-inline and flip-start, applied in order; flip-x, flip-y and named rules are not implemented".into(),
        StyleValueError::BadTimelineScope { .. } => "expected none, all, or `--name`s separated by commas".into(),
        StyleValueError::BadTimelineName { .. } => "expected none or one `--name`".into(),
        StyleValueError::BadViewTimelineInset { .. } => "expected one or two of auto and a length or percentage, the start then the end".into(),
        StyleValueError::BadTransition { .. } => "unsupported transition property or invalid timing components; exact3 supports transform components, opacity, paint and SVG properties, and admitted numeric height transitions; general layout interpolation is not implemented".into(),
        StyleValueError::BadPaint { .. } => "SVG paint is `none`, `currentcolor`, or a colour (hex, `rgb()`, `hsl()`, `hwb()`, a named colour, `light-dark()`); paint servers (`url(#…)`) are refused (LLP 1055 D12)".into(),
        StyleValueError::BadDashArray { .. } => "`stroke-dasharray` is `none` or non-negative numbers separated by spaces or commas".into(),
        StyleValueError::BadTransform { .. } => "`transform` is `none` or transform functions: matrix, translate, translateX/Y, scale, scaleX/Y, rotate (with SVG's optional centre), skew, skewX/Y; lengths in user units or px, angles in deg, rad, grad or turn".into(),
        StyleValueError::BadMarker { .. } => "a marker or a mask is `none` or `url(#id)`, naming a `marker` or a `mask`".into(),
        StyleValueError::BadFilter { .. } => "`filter` is `none`, or `url(#id)` naming a `filter` and the filter functions (blur, brightness, contrast, drop-shadow, grayscale, hue-rotate, invert, opacity, saturate, sepia), in order".into(),
        StyleValueError::BadPaintOrder { .. } => "`paint-order` is `normal`, or `fill`, `stroke` and `markers` in the order they paint".into(),
        StyleValueError::BadTransformOrigin { .. } => "`transform-origin` is one or two of left, center, right, top, bottom, a length or a percentage".into(),
        StyleValueError::BadAnimation { .. } => "not a CSS `animation` shorthand: `<name> <duration> [<easing>] [<delay>] [<count>|infinite] [<direction>] [<fill-mode>] [<play-state>]`".into(),
        StyleValueError::Unsupported { .. } => "this row has no dynamic form".into(),
        StyleValueError::BadGridTracks { .. } => "expected at most 10,000 CSS grid tracks the kernel can lay out: px, rem, %, fr, auto, min-content, max-content, calc()/min()/max()/clamp() over px, rem and %, fit-content(px or %), minmax(), repeat() (including auto-fill/auto-fit), and named lines; a length token (`var(--name)`, or its name) with one value in every app mode is its value; env() is not a track".into(),
        StyleValueError::BadGridPlacement { .. } => "expected `auto`, a nonzero or named line through 10,000, or `span N` through 10,000, optionally followed by `/` and a second line".into(),
        StyleValueError::BadTextStroke { reason, .. } => (*reason).into(),
        StyleValueError::BadSymbolPalette { .. } => "expected none, or one to three colours".into(),
        StyleValueError::BadRotateAxis { .. } => "expected an angle, and optionally an axis: `x`, `y`, `z` or three numbers".into(),
        StyleValueError::BadBoxShadow { .. } => "expected none, or shadows separated by commas: `inset? <x> <y> [<blur> [<spread>]] <colour>`".into(),
        StyleValueError::BadBackdropFilter { reason, .. } => (*reason).into(),
    }
}
/// Whether these rows are one of CSS's `<value>{1,4}` box shorthands or
/// its `<value>{1,2}` pairs, which are split into their rows the same way.
pub(crate) fn four_sided(rows: &[StyleId]) -> bool {
    box_sides::FAMILIES.iter().any(|f| rows == f)
        || super::shorthands::PAIRS.iter().any(|p| rows == p)
}
/// A literal style value is checked now by the kernel's own parser
/// (`StyleProps::set_dynamic`), so `width=true` and `align-items="middle"`
/// are refused at compile time, not at the first frame; a computed value
/// is checked by type — a number or a string (LLP 1017 P1a).
/// Whether a row can refuse a value chosen by the system's scheme.
pub(crate) fn scheme_colours(rows: &[StyleId]) -> bool {
    use exact_kernel_style::StyleCodec;
    rows.iter().any(|row| {
        matches!(
            row.codec(),
            StyleCodec::ColorValue | StyleCodec::KeywordColor | StyleCodec::Paint
        )
    })
}

/// A colour chosen by branching on the system's scheme (LLP 1069.000 D1,
/// amending LLP 1034 D3): refused, naming the `light-dark()` pair that
/// does the same as a host repaint instead of a recommit on every
/// appearance change — and that follows the app's own `setScheme`, which
/// `prefersColorScheme` does not.
pub(crate) fn scheme_colour(a: &Attr, rows: &[StyleId]) -> Result<(), LowerError> {
    fn reads_scheme(e: &Expr) -> bool {
        match e {
            Expr::Member(_, field, _) if field == "prefersColorScheme" => true,
            Expr::Member(inner, _, _) | Expr::Unary(_, inner, _) | Expr::Some(inner, _) => {
                reads_scheme(inner)
            }
            Expr::Binary(_, l, r, _) => reads_scheme(l) || reads_scheme(r),
            Expr::Ternary(c, y, n, _) => reads_scheme(c) || reads_scheme(y) || reads_scheme(n),
            Expr::Call(_, args, _) => args.iter().any(reads_scheme),
            _ => false,
        }
    }
    let Expr::Ternary(cond, yes, no, span) = &a.value else {
        return Ok(());
    };
    if !scheme_colours(rows) || !reads_scheme(cond) {
        return Ok(());
    }
    let pair = match (yes.as_ref(), no.as_ref()) {
        (Expr::Str(y, _), Expr::Str(n, _)) => {
            let (dark, light) = match cond.as_ref() {
                Expr::Binary(contract_syntax::BinOp::Eq, _, r, _) if matches!(r.as_ref(), Expr::Str(v, _) if v == "light") => {
                    (n, y)
                }
                Expr::Binary(contract_syntax::BinOp::Ne, _, r, _) if matches!(r.as_ref(), Expr::Str(v, _) if v == "dark") => {
                    (n, y)
                }
                _ => (y, n),
            };
            format!("`{}=\"light-dark({light}, {dark})\"`", a.name)
        }
        _ => format!("`{}=\"light-dark(<light>, <dark>)\"`", a.name),
    };
    err(
        "lower-scheme-color",
        format!(
            "`{}` is chosen by `prefersColorScheme`, which costs a recommit on every appearance change and ignores the app's `setScheme`; write {pair}, which the host resolves (LLP 1034 D3)",
            a.name
        ),
        *span,
    )
}
/// Whether `e` puts a `-exact-platform-color(` literal into a value it computes.
fn builds_platform_color(e: &Expr) -> bool {
    let named = |t: &str| t.contains("-exact-platform-color(");
    let written = match e {
        Expr::Str(t, _) => named(t),
        Expr::Template(parts, _) => parts
            .iter()
            .any(|p| matches!(p, contract_syntax::TemplatePart::Text(t) if named(t))),
        _ => false,
    };
    written || e.operands().any(builds_platform_color)
}
/// `position-area` places a popover against the invoker that opens it (its
/// implicit anchor, LLP 1021 §5): there is no `anchor-name`, so on any other
/// node it would name nothing to place against.
pub(crate) fn check_position_area(attrs: &[Attr]) -> Result<(), LowerError> {
    let Some(a) = attrs
        .iter()
        .find(|a| matches!(a.name.as_str(), "position-area" | "position-try-fallbacks"))
    else {
        return Ok(());
    };
    if attrs.iter().any(|a| a.name == "popover") {
        return Ok(());
    }
    err(
        "lower-css-position-area",
        "`position-area` and `position-try-fallbacks` are admitted on a `popover` only: its anchor is the button whose `popovertarget` opens it. `anchor-name` and `position-anchor` are not implemented",
        a.span,
    )
}
/// A keyword CSS defines that no presenter builds: the row's reason, then
/// the keywords an author may write instead.
fn refused_keyword(row: StyleId, name: &str, v: &str, span: Span) -> Result<(), LowerError> {
    let (id, why) = match row {
        // @ref LLP 1115.000 D11.6 — `text` and `all` are honoured where a
        // host has text selection (the web, macOS, iOS).
        StyleId::UserSelect => ("lower-css-user-select", "it keeps a selection from leaving its element, and the native presenters' text selection ownership has no such bound"),
        StyleId::WrapFlow => ("lower-attr-value", "CSS Exclusions defines it, and exact3 v1 builds `both` (an exclusion) and `auto` (none)"),
        StyleId::ContentVisibility => ("lower-attr-value", "it removes content from find-in-page and the accessibility tree"),
        _ => ("lower-attr-value", "no presenter builds it"),
    };
    err(
        id,
        format!(
            "`{name}=\"{v}\"` is not implemented: {why}. Write one of {}",
            vocab::authored_names(row).join(", ")
        ),
        span,
    )
}
/// Refuse `paragraphDirs` except on a `textarea` with a literal
/// `markup="markdown"`, whose editor draws each line of the source as a
/// paragraph (LLP 1045 D11).
pub(crate) fn check_paragraph_dirs(tag: &str, attrs: &[Attr]) -> Result<(), LowerError> {
    let Some(a) = attrs.iter().find(|a| a.name == "paragraphDirs") else {
        return Ok(());
    };
    let markdown = attrs.iter().any(|a| {
        a.name == "markup" && matches!(&a.value, Expr::Str(word, _) if word == "markdown")
    });
    if tag == "textarea" && markdown {
        return Ok(());
    }
    err(
        "lower-paragraph-dirs-field",
        "`paragraphDirs` belongs on a `textarea` with `markup=\"markdown\"`: its words are the base directions of the Markdown editor's lines (LLP 1045 D11). A whole text or field takes one with `direction`",
        a.span,
    )
}
impl crate::Lowerer<'_> {
    /// `check_style_value` with this lowering's shapes.
    pub(crate) fn check_style(
        &self,
        a: &Attr,
        rows: &[StyleId],
        ty: &Ty,
        fonts: &[FontUse],
        scope: &Scope,
    ) -> Result<(), LowerError> {
        let check = |attr: &Attr| {
            check_style_value(&self.cx, attr, rows, ty, fonts, scope, &self.types.shapes)
        };
        check(a)?;
        if matches!(rows.first(), Some(StyleId::RowGap | StyleId::ColumnGap)) && ty.is_string() {
            self.check_gap_results(a, check)?;
        }
        Ok(())
    }
}

/// Rewrite only the literal results. Plan `none` waives every container edge,
/// so the authored `none` that respects all edges becomes `auto`.
pub(super) fn safe_area_ignore(value: &Expr) -> Result<(Expr, bool), LowerError> {
    match value {
        Expr::Ternary(condition, yes, no, span) => {
            let (yes, align_yes) = safe_area_ignore(yes)?;
            let (no, align_no) = safe_area_ignore(no)?;
            Ok((
                Expr::Ternary(condition.clone(), Box::new(yes), Box::new(no), *span),
                align_yes || align_no,
            ))
        }
        Expr::Str(words, span) if words == "none" => Ok((Expr::Str("auto".into(), *span), false)),
        Expr::Str(words, span) if let Some(policy) = exact_kernel_style::safe_area::Ignore::parse(words) => {
            let wire = if words.split_ascii_whitespace().any(|s| matches!(s, "container" | "keyboard")) {
                words.clone()
            } else {
                format!("container keyboard {words}")
            };
            Ok((Expr::Str(wire, *span), policy.align_bottom))
        }
        _ => err("lower-attr-value", "`-exact-safe-area-ignore` takes none or distinct literal regions (container, keyboard) and edges (top, right, bottom, left), with `align bottom` only after a bottom-only request", value.span()),
    }
}

pub(crate) fn check_style_value(
    cx: &crate::cx::LowerCx,
    a: &Attr,
    rows: &[StyleId],
    ty: &Ty,
    fonts: &[FontUse],
    scope: &Scope,
    shapes: &Shapes,
) -> Result<(), LowerError> {
    if a.name == "-exact-safe-area-ignore" {
        return safe_area_ignore(&a.value).map(|_| ());
    }
    // A pin names the design's axes, which the runner resolves (LLP 1121 D5).
    let syntax = row_syntax(rows);
    if syntax == StyleSyntax::ModePins {
        return crate::theme::mode_pins(cx, a);
    }
    // A length or number token in a row of another kind (LLP 1121 D3).
    let check = |alt: &Attr| {
        let ty = match alt.value {
            Expr::Number(..) => Ty::Number,
            _ => Ty::String,
        };
        style_value(cx, alt, rows, &ty, fonts, scope, shapes, syntax)
    };
    crate::theme::measure_row(cx, a, rows, ty.is_string(), &check)?;
    // A name the design lacks, or a colour token in another row (LLP 1121 D3).
    style_value(cx, a, rows, ty, fonts, scope, shapes, syntax).map_err(|e| {
        crate::theme::token_error(cx, a, rows, e, |value| {
            check(&Attr { value, ..a.clone() }).is_ok()
        })
    })
}
fn style_value(
    cx: &crate::cx::LowerCx,
    a: &Attr,
    rows: &[StyleId],
    ty: &Ty,
    fonts: &[FontUse],
    scope: &Scope,
    shapes: &Shapes,
    syntax: StyleSyntax,
) -> Result<(), LowerError> {
    match syntax {
        StyleSyntax::ContentVisibility => {
            crate::containment::check_content_visibility(&a.value, &a.name, a.span)?
        }
        StyleSyntax::PortableKeywords => super::shorthands::portable_literal(&a.value, &a.name)?,
        _ => {}
    }
    if syntax == StyleSyntax::Sides {
        if let Some(sides) = super::shorthands::sides(&a.name, &a.value)? {
            for (row, value) in rows.iter().zip(sides) {
                let side = Attr { value, ..a.clone() };
                check_style_value(
                    cx,
                    &side,
                    std::slice::from_ref(row),
                    ty,
                    fonts,
                    scope,
                    shapes,
                )?;
            }
            return Ok(());
        }
    }
    scheme_colour(a, rows)?;
    // Validate every authored literal result, including inactive branches.
    // Only the whole expression is type-checked here: match arms bind their
    // own local names, which the type pass resolves in the proper scope.
    let mut pending: Vec<(&Expr, Span)> = Vec::new();
    let mut current = (&a.value, a.span);
    loop {
        let (value, span) = current;
        match value {
            Expr::Ternary(_, yes, no, _) => {
                pending.push((no, no.span()));
                pending.push((yes, yes.span()));
            }
            Expr::Match { some, none, .. } => {
                pending.push((none, none.span()));
                pending.push((some, some.span()));
            }
            Expr::Let { body, .. } => pending.push((body, body.span())),
            // @ref LLP 1095 D3 — a plan's platform colours are its literals:
            // never built from a template, a concatenation or a call. A
            // metric's name is the compiler's alone (LLP 1115.002 D6).
            Expr::Str(..) => crate::metrics::refuse_authored(a, value, span)?,
            other if builds_platform_color(other) => {
                return err(
                    "lower-platform-color-literal",
                    format!("`{}`: write `-exact-platform-color(…)` whole, as a string literal (a branch of `?:` or `match` may be one); it is never built from a template, a concatenation or data, so the platform colours a plan names are fixed when it compiles (LLP 1095 D3)", a.name),
                    span,
                );
            }
            _ => {}
        }
        // A computed gradient is parsed where it is painted: a native host drops one its
        // parse refuses while a browser paints it. The functions a template's own text
        // already names are refused here, on every target, as a literal's are.
        if let Expr::Template(parts, _) = value {
            if rows.contains(&StyleId::BackgroundImage) || rows.contains(&StyleId::MaskImage) {
                let text: String = parts
                    .iter()
                    .map(|p| match p {
                        contract_syntax::TemplatePart::Text(t) => t.as_str(),
                        contract_syntax::TemplatePart::Expr(_) => " ",
                    })
                    .collect();
                if let Some(why) = exact_kernel_style::gradient::refused_function(&text) {
                    return err(
                        "lower-attr-value",
                        format!("`{}=…`: {why} — no host but the browser paints it, so the native ones would drop it", a.name),
                        span,
                    );
                }
            }
        }
        // @ref LLP 1043.000 §3 D1 — keep the full wire vocabulary, narrow authoring.
        if let Expr::Str(v, _) = value {
            // @ref LLP 1081 D2 — an old spelling is refused with its new one.
            if let Some((old, new)) = crate::style_names::renamed_token(v, rows) {
                return err(
                    "lower-attr-value",
                    format!(
                        "`{old}` is spelled `{new}` (LLP 1081): `{}=\"{v}\"`",
                        a.name
                    ),
                    span,
                );
            }
            // @ref LLP 1081 D5 — `--exact-*` names are the web host's own,
            // but for the safe area an author reads (LLP 1123 D9).
            if v.to_ascii_lowercase()
                .match_indices("--exact-")
                .any(|(i, _)| {
                    let suffix = &v[i + 2..];
                    let end = suffix.find(|c: char| !c.is_alphanumeric() && c != '-' && c != '_');
                    !crate::var_tokens::host_property(&suffix[..end.unwrap_or(suffix.len())])
                })
            {
                return err(
                    "lower-attr-value",
                    format!("`--exact-*` names are the host's own; write the author's `-exact-` name: `{}=\"{v}\"`", a.name),
                    span,
                );
            }
        }
        if syntax == StyleSyntax::IntrinsicHeight
            && !matches!(
                value,
                Expr::Ternary(..) | Expr::Match { .. } | Expr::Let { .. }
            )
        {
            crate::containment::check_contain_intrinsic_height_leaf(value, &a.name, span)?;
            let Some(next) = pending.pop() else {
                return Ok(());
            };
            current = next;
            continue;
        }
        if let Expr::Str(v, _) = value {
            // @ref LLP 1043.000 §3 D1 — the schema's `refused` keywords, which
            // the wire keeps and `contract vocab` leaves out.
            if let Some(row) = rows
                .iter()
                .find(|row| row.refused_enum_names().contains(&v.trim()))
            {
                return refused_keyword(*row, &a.name, v.trim(), span);
            }
            if rows.contains(&StyleId::PositionArea)
                && !StyleId::PositionArea.enum_names().contains(&v.trim())
            {
                return err("lower-css-position-area", format!("`position-area=\"{v}\"`: exact3 places an invoker's popover in a subset of CSS `position-area`: {}. Logical areas and other spellings are not implemented by the native top layers", StyleId::PositionArea.enum_names().join(", ")), span);
            }
            if rows.contains(&StyleId::FlexBasis)
                && matches!(
                    v.trim(),
                    "content" | "min-content" | "max-content" | "fit-content"
                )
            {
                return err("lower-flex-basis", format!("CSS flex-basis `{v}` requires intrinsic basis sizing; exact3 dimension rows represent auto, lengths and percentages, and do not implement that intrinsic sizing mode. Use auto for a basis taken from the main-size property"), span);
            }
            if rows.contains(&StyleId::Transition) {
                if let Err(reason) = exact_motion::Transitions::parse(v) {
                    let supported = "translate, scale, rotate, opacity; color, background-color, border-color (and each side), -exact-tint-color, box-shadow; SVG fill, stroke, stroke-dashoffset, r, cx, cy, x, y, rx, ry, d; numeric height on admitted height owners";
                    let why = match reason {
                        exact_motion::ParseError::UnknownProperty(property) => {
                            crate::motion::layout_property_refusal(&property, supported).unwrap_or_else(|| format!("`{property}` is not a supported transition property: transitions animate {supported}"))
                        }
                        other => format!("invalid transition components: {other}; supported properties: {supported}"),
                    };
                    return err(
                        "lower-attr-value",
                        format!("`transition=\"{v}\"`: {why}"),
                        span,
                    );
                }
            }
            // @ref LLP 1053 §0 G4 — the rest of CSS's list, refused by name.
            if rows.contains(&StyleId::FontVariantNumeric) {
                if let Some(word) = v.split_ascii_whitespace().find(|w| {
                    matches!(
                        *w,
                        "lining-nums"
                            | "oldstyle-nums"
                            | "proportional-nums"
                            | "diagonal-fractions"
                            | "stacked-fractions"
                            | "ordinal"
                            | "slashed-zero"
                    )
                }) {
                    return err("lower-attr-value", format!("`font-variant-numeric: {word}` is CSS, but exact3 implements only `normal` and `tabular-nums`"), span);
                }
            }
            // @ref LLP 1066, LLP 1077 — the kernel's parse says why, by name.
            // A shadow token's name: its values were checked as this row's
            // (`theme::measure_row`), not the name's own text.
            // A metric's name in a sheet the compiler wrote is its platform's value (LLP 1115.002 D6).
            let why = if crate::theme::measure_named(cx, v).is_some()
                || (!a.written && exact_kernel_style::style::metrics::named(v).is_some())
            {
                None
            } else if rows.contains(&StyleId::BackgroundImage) {
                exact_kernel_style::gradient::BackgroundImage::check(v).err()
            } else if rows.contains(&StyleId::MaskImage) {
                exact_kernel_style::gradient::BackgroundImage::check_mask(v).err()
            } else if rows.contains(&StyleId::TextShadow) {
                exact_kernel_style::style::TextShadow::check(v).err()
            } else if rows.contains(&StyleId::CornerShape) {
                exact_kernel_style::corner::CornerShape::check(v).err()
            } else {
                None
            };
            if let Some(why) = why {
                return err(
                    "lower-attr-value",
                    format!(
                        "`{}=\"{v}\"`: {why}{}",
                        a.name,
                        edits::role_hint(v, false)
                            .map(|e| format!("; {}", e.clause()))
                            .unwrap_or_default()
                    ),
                    span,
                );
            }
            if rows.contains(&StyleId::TextIndent)
                && crate::theme::measure_named(cx, v).is_none()
                && (v.trim().ends_with('%')
                    || v.split_ascii_whitespace().any(|word| {
                        word.eq_ignore_ascii_case("hanging")
                            || word.eq_ignore_ascii_case("each-line")
                    }))
            {
                return err("lower-attr-value", format!("`text-indent=\"{v}\"`: exact3 implements a length (a number of pixels, or `rem` or `em`; negative hangs the first line); a percentage of the containing block and the `hanging` and `each-line` keywords are not implemented. For a hanging indent write a negative length with the same `padding-left`"), span);
            }
            // @ref LLP 1093 §1 — each refused by what it would need.
            if let Some(why) = multicol_value(rows, v.trim()) {
                return err(
                    "lower-attr-value",
                    format!("`{}=\"{v}\"`: {why}", a.name),
                    span,
                );
            }
            // @ref LLP 1001 §6: CSS's `text-wrap-style` keywords the hosts lack.
            if rows.contains(&StyleId::TextWrapStyle) && matches!(v.trim(), "pretty" | "stable") {
                return err("lower-attr-value", format!("`{}=\"{v}\"`: exact3 implements `auto` and `balance`; Chrome's `pretty` and `stable` line breakers are not implemented on the native hosts. Use `auto` for ordinary wrapping", a.name), span);
            }
            // @ref LLP 1019 D12: WebKit's keywords no native host draws.
            if rows.contains(&StyleId::FontSmoothing)
                && matches!(v.trim(), "none" | "subpixel-antialiased")
            {
                return err("lower-attr-value", format!("`{}=\"{v}\"`: exact3 implements `auto` and `antialiased`; `none` (aliased glyphs) and `subpixel-antialiased` are not implemented. `auto` is the platform's own smoothing", a.name), span);
            }
            // @ref LLP 1034 §8: `light` or `dark`. CSS's `normal` means the
            // page's schemes, not the parent's, and `light dark` and `only`
            // ask a browser to choose: none is implemented; leaving the
            // attribute off follows the surrounding scheme.
            if rows.contains(&StyleId::ColorScheme) && !matches!(v.trim(), "light" | "dark") {
                return err("lower-attr-value", format!("`color-scheme=\"{v}\"`: exact3 implements `light` and `dark` on a subtree (LLP 1034 §8); leave it off to follow the surrounding scheme. CSS's `normal`, `light dark` and `only` are not implemented. A Theme setting (Auto, Light, Dark) is `setScheme(\"system\" | \"light\" | \"dark\")` in the action; `color-scheme` fixes a subtree's scheme"), span);
            }
            if rows.contains(&StyleId::ShapeMargin) && v.trim().ends_with('%') {
                return err("lower-attr-value", "percentage `shape-margin` is not implemented in exact3 v1; use a nonnegative length in points/px", span);
            }
        }
        // @ref LLP 1093 D4 — a positive integer, as CSS says.
        if (rows.contains(&StyleId::Widows) || rows.contains(&StyleId::Orphans))
            && numeric_literal(value).is_some_and(|n| n < 1.0)
        {
            return err(
                "lower-attr-value",
                format!("`{}` is a positive integer", a.name),
                span,
            );
        }
        if let Some(why) = numeric_literal(value).and_then(|n| press_refusal(rows, n, &a.name)) {
            return err("lower-attr-value", why, span);
        }
        // @ref LLP 1064 D1 — a shadow is text; a number is no shadow.
        if rows.contains(&StyleId::BoxShadow)
            && (numeric_literal(value).is_some()
                || (std::ptr::eq(value, &a.value) && matches!(ty, Ty::Number)))
        {
            return err(
                "lower-attr-type",
                format!("`{}` takes a string, as CSS writes a shadow", a.name),
                span,
            );
        }
        // The compiler checks every row's grammar (LLP 1053.000 §2).
        exact_kernel_style::style::link_backdrop_filter();
        exact_kernel_style::style::link_segments();
        exact_kernel_style::style::link_wide_colors();
        exact_kernel_style::timeline::link();
        let literal = match value {
            expr if numeric_literal(expr).is_some() => {
                Some(StyleValue::Number(numeric_literal(expr).unwrap()))
            }
            Expr::Str(s, _) => Some(
                // A keyword row's `auto` stays text (as in the runner): an
                // enum's, or one of a row of keyword bits (`-exact-safe-area`).
                // Other codecs retain their existing dimension/keyword handling.
                // A keyword is ASCII case-insensitive, as the runner reads it.
                if s.trim_matches(['\t', '\n', '\u{c}', '\r', ' '])
                    .eq_ignore_ascii_case("auto")
                    && !rows.iter().all(|row| !row.enum_names().is_empty())
                {
                    StyleValue::Auto
                } else if let Some(pct) = s.strip_suffix('%').and_then(exact_num::css_f64) {
                    StyleValue::Percent(pct)
                } else {
                    StyleValue::Text(s.as_str().into())
                },
            ),
            Expr::Bool(b, _) => {
                return err(
                    "lower-attr-value",
                    format!(
                        "`{}={b}` — a style value is a number or a string, not a bool",
                        a.name
                    ),
                    span,
                )
            }
            _ => None,
        };
        match literal {
            Some(v) => {
                let mut probe = StyleProps::default();
                for row in rows {
                    // `unset`, or `inherit` on an inherited row: the row is
                    // cleared where it binds.
                    if v.unsets(*row) {
                        continue;
                    }
                    if matches!(&v, StyleValue::Text(t) if t.trim().eq_ignore_ascii_case("inherit"))
                    {
                        return err(
                            "lower-attr-value",
                            format!(
                                "`{}=\"inherit\"`: `{}` does not inherit, and exact3 inherits only the rows CSS inherits; write the value",
                                a.name, a.name
                            ),
                            span,
                        );
                    }
                    if matches!(*row, StyleId::Width | StyleId::Height)
                        && matches!(&v, StyleValue::Text(t) if matches!(
                            t.trim().to_ascii_lowercase().as_str(),
                            "min-content" | "max-content" | "fit-content"
                        ))
                    {
                        continue;
                    }
                    if let Err(e) = probe.set_dynamic(*row, &v) {
                        // @ref LLP 1116.014 D1 — the edit leads when the fix is one.
                        if let Some(edit) = edits::value_edit(&a.name, value, rows, &e) {
                            return err("lower-attr-value", edit, span);
                        }
                        // A viewport-pinned box. A pixel row
                        // takes `14px` as CSS does (LLP 1102 §3.10), and a maximum takes
                        // `none` (§3.11), so neither needs a hint here.
                        let hint = (a.name == "position"
                            && matches!(value, Expr::Str(t, _) if t.trim() == "fixed"))
                        .then(|| {
                            "; `fixed` is not a row (LLP 1001): pin a box to the viewport \
                             with `absolute`, directly inside a viewport-sized root that \
                             does not scroll (its content scrolls in a `scroll` beside it)"
                                .to_string()
                        })
                        .or_else(|| match value {
                            // A notification haptic reports a task's outcome, which a
                            // press has not had at touch-down.
                            Expr::Str(t, _) if rows == [StyleId::PressHaptic] && matches!(t.as_str(), "success" | "warning" | "error") => {
                                Some(format!("; \"{t}\" is an outcome, which a press has not had at touch-down: play it from the action that has it, `haptic(\"{t}\")`"))
                            }
                            Expr::Str(t, _) => {
                                edits::role_hint(t, false).map(|e| format!("; {}", e.clause()))
                            }
                            _ => None,
                        });
                        return err(
                            "lower-attr-value",
                            format!(
                                "`{}={}` is not a valid `{}`: {}{}",
                                a.name,
                                literal_text(value),
                                a.name,
                                crate::svg::animation_reason(&e, value)
                                    .or_else(|| named(&e, &v).map(String::from))
                                    .unwrap_or_else(|| describe(&e)),
                                hint.unwrap_or_default()
                            ),
                            span,
                        );
                    }
                }
            }
            None if std::ptr::eq(value, &a.value)
                && !matches!(ty, Ty::Number | Ty::String | Ty::Enum(_) | Ty::Unknown) =>
            {
                return err(
                    "lower-attr-type",
                    format!(
                        "`{}` takes a number or a string; this expression is `{ty}`",
                        a.name
                    ),
                    span,
                );
            }
            _ => {}
        }
        for font in fonts {
            if rows.contains(&StyleId::FontStyle) {
                let requested = match value {
                    Expr::Str(s, _) if s == "normal" => Some(false),
                    Expr::Str(s, _) if s == "italic" => Some(true),
                    _ => None,
                };
                if let Some(italic) = requested {
                    if !font
                        .font
                        .faces
                        .iter()
                        .any(|(_, face_italic)| *face_italic == italic)
                    {
                        return err(
                            "lower-font-face",
                            format!(
                                "this family declares no real {} face; v1 never synthesizes one",
                                if italic { "italic" } else { "normal" }
                            ),
                            span,
                        );
                    }
                }
            }
            if rows.contains(&StyleId::FontWeight) {
                if let (Expr::Number(weight, _), Some(italic)) = (value, font.italic) {
                    if *weight >= 600.0
                        && !font.font.faces.iter().any(|(face_weight, face_italic)| {
                            *face_italic == italic && *face_weight >= 600
                        })
                    {
                        return err(
                            "lower-font-face",
                            format!(
                                "this family has no real {} face for font-weight={weight}; v1 never synthesizes one",
                                if italic { "italic bold" } else { "bold" }
                            ),
                            span,
                        );
                    }
                }
            }
        }
        let Some(next) = pending.pop() else { break };
        current = next;
    }
    // A metric in a sheet the compiler wrote is a string that every host
    // reads as its platform's number (LLP 1115.002 D6).
    let metric = !a.written && crate::metrics::names(&a.value);
    // So is a number token's name, which the runner reads as its number
    // (LLP 1121 D3).
    // A computed string may name one too, when the design has one (D7).
    let token = crate::theme::names_measures(cx, &a.value)
        || crate::theme::number_tokens(cx)
            && rows.iter().all(|r| {
                exact_kernel_style::style::theme::admits(
                    exact_kernel_style::style::theme::Kind::Number,
                    *r,
                )
            });
    if !metric
        && !token
        && !rows
            .iter()
            .any(|row| exact_kernel_style::style::takes_text(*row))
    {
        let offending = computed_string_arm(&a.value, scope, shapes, rows, &[]).or_else(|| {
            (ty.is_string() && !css_wide_branches(&a.value, rows)).then_some(a.value.span())
        });
        if let Some(span) = offending {
            return err(
                "lower-attr-type",
                format!(
                    "`{}` takes a number in every branch; this arm is `string`, which a native host does not read on this row",
                    a.name
                ),
                span,
            );
        }
    }
    Ok(())
}
fn css_wide_branches(e: &Expr, rows: &[StyleId]) -> bool {
    match e {
        Expr::Str(s, _) => rows
            .iter()
            .all(|row| StyleValue::Text(s.as_str().into()).unsets(*row)),
        Expr::Ternary(_, yes, no, _) => css_wide_branches(yes, rows) && css_wide_branches(no, rows),
        Expr::Match { some, none, .. } => {
            css_wide_branches(some, rows) && css_wide_branches(none, rows)
        }
        Expr::Let { body, .. } | Expr::Typed(body, _, _) => css_wide_branches(body, rows),
        _ => false,
    }
}
#[derive(Clone)]
struct Bound<'a> {
    name: &'a str,
    value: Option<&'a Expr>,
    scope: Scope,
    checked: Rc<Cell<Option<Option<Span>>>>,
}
fn computed_string_arm<'a>(
    e: &'a Expr,
    scope: &Scope,
    shapes: &Shapes,
    rows: &[StyleId],
    bound: &[Bound<'a>],
) -> Option<Span> {
    #[cfg(test)]
    tests::record_string_arm_visit();
    match e {
        Expr::Ternary(_, yes, no, _) => computed_string_arm(yes, scope, shapes, rows, bound)
            .or_else(|| computed_string_arm(no, scope, shapes, rows, bound)),
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => {
            let ty = match contract_types::infer(subject, scope, shapes) {
                Ok(Ty::Option(inner)) => *inner,
                Err(e) if e.id == "type-branches" => return Some(e.span),
                _ => Ty::Unknown,
            };
            let mut inner = scope.clone();
            inner.push(vec![(var.clone(), Ref::Local(0), ty)]);
            let mut bound_some = bound.to_vec();
            bound_some.push(Bound {
                name: var,
                value: None,
                scope: scope.clone(),
                checked: Rc::new(Cell::new(None)),
            });
            computed_string_arm(some, &inner, shapes, rows, &bound_some)
                .or_else(|| computed_string_arm(none, scope, shapes, rows, bound))
        }
        Expr::Let {
            name, value, body, ..
        } => {
            let ty = contract_types::infer(value, scope, shapes).unwrap_or(Ty::Unknown);
            let mut inner = scope.clone();
            inner.push(vec![(name.clone(), Ref::Local(0), ty)]);
            let mut bound_body = bound.to_vec();
            bound_body.push(Bound {
                name,
                value: Some(value),
                scope: scope.clone(),
                checked: Rc::new(Cell::new(None)),
            });
            computed_string_arm(body, &inner, shapes, rows, &bound_body)
        }
        Expr::Ident(name, _) => {
            if let Some(index) = bound.iter().rposition(|binding| binding.name == name) {
                let binding = &bound[index];
                if let Some(value) = binding.value {
                    if let Some(result) = binding.checked.get() {
                        return result;
                    }
                    let result =
                        computed_string_arm(value, &binding.scope, shapes, rows, &bound[..index]);
                    binding.checked.set(Some(result));
                    return result;
                }
            }
            matches!(
                contract_types::infer(e, scope, shapes),
                Ok(Ty::String | Ty::Enum(_))
            )
            .then_some(e.span())
        }
        Expr::Typed(inner, _, _) => computed_string_arm(inner, scope, shapes, rows, bound),
        Expr::Str(s, _)
            if rows
                .iter()
                .all(|row| StyleValue::Text(s.as_str().into()).unsets(*row)) =>
        {
            None
        }
        _ => match contract_types::infer(e, scope, shapes) {
            Ok(Ty::String | Ty::Enum(_)) => Some(e.span()),
            Err(error) if error.id == "type-branches" => Some(error.span),
            _ => None,
        },
    }
}
/// HTML's enumerated attributes whose IDL attributes are bools, as the words
/// a bool is written: `spellcheck`'s `true`/`false`, `autocorrect`'s
/// `on`/`off`.
/// An ARIA state whose value is a word: the words it takes. When the first
/// two are `true` and `false` it also takes a bool, written as one of them.
pub(crate) fn aria_words(prop: PropId) -> Option<(&'static str, &'static [&'static str])> {
    Some(match prop {
        PropId::AccessibilityPressed => ("aria-pressed", &["true", "false", "mixed"]),
        PropId::AccessibilityInvalid => ("aria-invalid", &["true", "false", "grammar", "spelling"]),
        PropId::AccessibilityHasPopup => (
            "aria-haspopup",
            &["true", "false", "menu", "listbox", "tree", "grid", "dialog"],
        ),
        PropId::AccessibilityCurrent => (
            "aria-current",
            &["true", "false", "page", "step", "location", "date", "time"],
        ),
        PropId::AccessibilitySort => ("aria-sort", &["ascending", "descending", "none", "other"]),
        _ => return None,
    })
}
pub(crate) fn aria_takes_bool(words: &[&str]) -> bool {
    words.starts_with(&["true", "false"])
}
/// An ARIA state that is a bool, written as the WAI-ARIA token: `aria-hidden="true"` is
/// `aria-hidden=true` (WAI-ARIA 1.2 §8.2, "true/false"). Not an HTML boolean attribute, whose
/// `disabled="false"` would mean present.
pub(crate) fn aria_bool_literal(value: &Expr) -> Option<Expr> {
    match value {
        Expr::Str(s, span) if s == "true" || s == "false" => Some(Expr::Bool(s == "true", *span)),
        _ => None,
    }
}
pub(crate) fn bool_words(prop: PropId) -> Option<(&'static str, &'static str)> {
    match prop {
        PropId::Spellcheck => Some(("true", "false")),
        PropId::Autocorrect => Some(("on", "off")),
        _ => None,
    }
}
/// Whether a literal `target` is HTML's (empty, or `_blank`, `_self`,
/// `_parent`, `_top`, matched ASCII case-insensitively) or a name an author
/// may give a window: not starting with `_`, and not `window-<n>`.
fn target_literal(s: &str) -> bool {
    if let Some(rest) = s.strip_prefix('_') {
        return ["blank", "self", "parent", "top"]
            .iter()
            .any(|k| rest.eq_ignore_ascii_case(k));
    }
    !s.strip_prefix("window-")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}
/// A prop attribute's value by the prop's type: text for most, a bool for
/// `disabled`, a whole number for `aria-level`, either for [`bool_words`].
pub(crate) fn check_prop_value(
    cx: &crate::cx::LowerCx,
    name: &str,
    value: &Expr,
    span: Span,
    prop: PropId,
    ty: &Ty,
) -> Result<(), LowerError> {
    let syntax = prop_syntax(name, prop);
    if let PropSyntax::Media(kind) = syntax {
        media::check(kind, name, value, span)?;
    }
    if prop == PropId::SafeAreaExtend
        && !matches!(value, Expr::Str(s, _) if exact_kernel_style::Direction::Ltr.image_edges(s).is_some())
    {
        return err("lower-attr-value", "`-exact-safe-area-extend` takes a literal list of distinct edges (top, end, bottom, start) or none", span);
    }
    if let PropSyntax::ImageHint(allowed) = syntax {
        crate::images::check_value(prop, allowed, value, span)?;
    }
    if syntax == PropSyntax::Role {
        crate::roles::check(value)?;
    }
    let want = tags::prop_ty(prop);
    if prop == PropId::Popover
        && matches!(ty, Ty::Option(inner) if matches!(**inner, Ty::String | Ty::Enum(_) | Ty::Unknown))
    {
        return Ok(());
    }
    // @ref LLP 1030.004 D1 — HTML's keywords, in any case, or a window's
    // name. `window-<n>` is the agent's label for an unnamed window.
    if let (PropSyntax::Target, Expr::Str(s, _)) = (syntax, value) {
        if !target_literal(s) {
            return err(
                "lower-attr-value",
                format!(
                    "`target` accepts {}; given \"{s}\"",
                    vocab::accepts(prop).unwrap()
                ),
                span,
            );
        }
    }
    if syntax == PropSyntax::StatusBarStyle
        && matches!(value, Expr::Str(s, _) if !matches!(s.as_str(), "light-content" | "dark-content" | "auto"))
    {
        return err(
            "lower-attr-value",
            "`status-bar-style` takes \"light-content\" (light text, for a dark surface), \"dark-content\" or \"auto\"",
            span,
        );
    }
    // @ref LLP 1075.003 §9.11 — a sheet's resting heights: UIKit's two named
    // detents, CSS's `fit-content`, a positive point height, or a percentage
    // of the sheet's maximum (§9.13).
    if syntax == PropSyntax::Detent {
        if let Expr::Str(s, _) = value {
            use exact_kernel_style::detents::{validate, Error};
            match validate(s) {
                Ok(()) => {}
                Err(Error::Word(word)) => return err(
                    "lower-attr-value",
                    format!(
                        "`navigationDetent` accepts {}; given \"{word}\"",
                        vocab::accepts(prop).unwrap()
                    ),
                    span,
                ),
                Err(Error::Fit) => return err(
                    "lower-attr-value",
                    format!("`navigationDetent` accepts {}: a content height can pass any other detent, and UIKit's go from shortest to tallest; given \"{s}\"", vocab::accepts(prop).unwrap()),
                    span,
                ),
                Err(Error::Order(word)) => return err(
                    "lower-attr-value",
                    format!("`navigationDetent`'s heights go from shortest to tallest on every screen, as UIKit takes them; a point height and a share of the screen (`medium`, half, or a percentage) cross on some screen, so use one kind, each taller than the one before, with `large` last; given \"{word}\" in \"{s}\""),
                    span,
                ),
            }
        }
    }
    // @ref LLP 1045 D11 — HTML's `dir` words, one per source line; a literal,
    // which never sends new words, says one for every line. The literal's
    // place is the error's: through a component's prop, the caller's.
    if syntax == PropSyntax::ParagraphDirs {
        if let Some(s) = constant_text(value) {
            let span = value.span();
            if let Some(word) = s
                .split_ascii_whitespace()
                .find(|w| !matches!(*w, "ltr" | "rtl" | "auto"))
            {
                return err(
                    "lower-attr-value",
                    format!(
                        "`paragraphDirs` accepts {}; given \"{word}\"",
                        vocab::accepts(prop).unwrap()
                    ),
                    span,
                );
            }
            if s.split_ascii_whitespace().nth(1).is_some() {
                return err(
                    "lower-paragraph-dirs-literal",
                    format!("a literal `paragraphDirs` says one word, which every line takes: it never sends new words, so a list written here drifts from its lines with the first edit; bind a list the app derives from the value, `paragraphDirs=dirs`, one word per source line (LLP 1045 D11); given \"{s}\""),
                    span,
                );
            }
        }
    }
    // @ref LLP 1116.004 D1.2, LLP 1116.006 D2 — a stack's split on a wide window: off, or the list column's
    // width; or, on a box in the root route, the detail pane's placeholder.
    if syntax == PropSyntax::SplitWidth && matches!(value, Expr::Str(s, _) if s == "split") {
        return err(
            "lower-attr-value",
            r#"`navigationSplit="split"` needs the keyed pane of a root route in a `stack` loop under a navigation `main` with `navigationBack`. Declare `split` on the parent route to use a different view structure."#,
            span,
        );
    }
    if syntax == PropSyntax::SplitWidth
        && matches!(value, Expr::Str(s, _) if s != "none" && s != "placeholder" && !s.parse::<f64>().is_ok_and(|w| w.is_finite() && w > 0.0))
    {
        return err(
            "lower-attr-value",
            "`navigationSplit` takes \"none\" (the stack pushes on a wide window too) or the list column's width, a positive number, on the root route; or \"placeholder\" on a box in it, which the detail pane shows while nothing is selected",
            span,
        );
    }
    // A prop that takes one of a few words, and what its refusal says.
    if let (PropSyntax::Words(allowed, why), Expr::Str(s, _)) = (syntax, value) {
        if !allowed.contains(&s.as_str()) {
            return err("lower-attr-value", why, span);
        }
    }
    // @ref LLP 1053.000 D4 — a material is a name in the schema's table, or
    // `none`, no material; each string a computed value can take is one.
    if syntax == PropSyntax::Material {
        let mut leaves = Vec::new();
        string_leaves(value, &mut leaves);
        for (name, at) in leaves {
            if name != "none" && exact_kernel_style::generated::material(name).is_none() {
                return err(
                    "lower-attr-value",
                    format!(
                        "`backgroundMaterial=\"{name}\"` is not a material; materials: {}, or `none` for no material",
                        exact_kernel_style::generated::MATERIALS.join(", ")
                    ),
                    if matches!(value, Expr::Str(..)) { span } else { at },
                );
            }
        }
    }
    if prop == PropId::ImageSource {
        symbols::check(cx, value, span)?;
    }
    if syntax == PropSyntax::Integer {
        if let Some(number) = numeric_literal(value) {
            if !whole_i64(number) {
                return err(
                    "lower-attr-value",
                    format!(
                        "`{name}` takes a whole number in the signed 64-bit range; given {number}"
                    ),
                    span,
                );
            }
        }
    }
    // ARIA's word-valued states (`aria-pressed`'s `mixed`), or a bool.
    if let PropSyntax::AriaWords(attr, words) = syntax {
        let takes_bool = aria_takes_bool(words);
        if matches!(value, Expr::Str(s, _) if !words.contains(&s.as_str())) {
            let (last, rest) = words.split_last().unwrap();
            let rest: Vec<String> = rest.iter().map(|w| format!("\"{w}\"")).collect();
            let bool = if takes_bool { "a bool or " } else { "" };
            return err(
                "lower-attr-value",
                format!("`{attr}` takes {bool}{} or \"{last}\"", rest.join(", ")),
                span,
            );
        }
        if takes_bool && matches!(ty, Ty::Bool) {
            return Ok(());
        }
    }
    if bool_words(prop).is_some() && matches!(ty, Ty::Bool) {
        return Ok(());
    }
    let ok = matches!(
        (want, ty),
        (_, Ty::Unknown)
            | (tags::PropTy::Str, Ty::String | Ty::Enum(_))
            | (tags::PropTy::Bool, Ty::Bool)
            | (tags::PropTy::Int | tags::PropTy::Float, Ty::Number)
    ) || (matches!(prop, PropId::Text | PropId::NavigationKey)
        && matches!(ty, Ty::Number));
    if !ok && prop == PropId::Datetime {
        return err(
            "lower-time-instant",
            crate::live_time::INSTANT_REFUSAL,
            span,
        );
    }
    if !ok {
        return err(
            "lower-attr-type",
            format!(
                "`{}` takes {}; this expression is `{}`{}",
                name,
                match want {
                    tags::PropTy::Str => "a string",
                    tags::PropTy::Bool => "a bool",
                    tags::PropTy::Int => "a whole number",
                    tags::PropTy::Float => "a number",
                },
                ty,
                // A number or bool shown as text is interpolated.
                if want == tags::PropTy::Str && matches!(ty, Ty::Number | Ty::Bool) {
                    ": interpolate it in a template, `${…}`, or write `x.toString()`"
                } else {
                    ""
                }
            ),
            span,
        );
    }
    Ok(())
}
/// The string literals `e` can be: itself, or the arms of a `?:`, `match` or `let`.
fn string_leaves<'e>(e: &'e Expr, out: &mut Vec<(&'e str, Span)>) {
    match e {
        Expr::Str(s, span) => out.push((s, *span)),
        Expr::Ternary(_, a, b, _)
        | Expr::Match {
            some: a, none: b, ..
        } => {
            string_leaves(a, out);
            string_leaves(b, out);
        }
        Expr::Let { body: inner, .. } | Expr::Typed(inner, _, _) => string_leaves(inner, out),
        _ => {}
    }
}
/// CSS flex shorthand, projected into the three longhands before bytecode.
pub(crate) fn flex_component(value: &Expr, index: usize) -> Result<Expr, LowerError> {
    let mut out = value.clone();
    match &mut out {
        Expr::None(_) => {}
        Expr::Ternary(_, yes, no, _) => {
            **yes = flex_component(yes, index)?;
            **no = flex_component(no, index)?;
        }
        Expr::Match { some, none, .. } => {
            **some = flex_component(some, index)?;
            **none = flex_component(none, index)?;
        }
        Expr::Let { body, .. } => **body = flex_component(body, index)?,
        Expr::Str(text, span) => {
            let number = |s: &str| exact_num::css_f64(s).filter(|n| *n >= 0.0);
            let (grow, shrink, basis) = match text.trim() {
                word if word.eq_ignore_ascii_case("none") => (0.0, 0.0, "auto"),
                word if word.eq_ignore_ascii_case("auto") => (1.0, 1.0, "auto"),
                word if word.eq_ignore_ascii_case("initial")
                    || word.eq_ignore_ascii_case("unset") =>
                {
                    (0.0, 1.0, "auto")
                }
                text => {
                    let mut depth = 0;
                    let words: Vec<_> = text
                        .split(|c: char| {
                            if c == '(' {
                                depth += 1;
                            }
                            if c == ')' {
                                depth -= 1;
                            }
                            c.is_ascii_whitespace() && depth == 0
                        })
                        .filter(|s| !s.is_empty())
                        .collect();
                    let mut factors = Vec::new();
                    let mut factor_positions = Vec::new();
                    let mut basis = None;
                    for (position, word) in words.into_iter().enumerate() {
                        if let Some(n) = number(word) {
                            factors.push(n);
                            factor_positions.push(position);
                        } else if basis.replace(word).is_some() {
                            return err(
                                "lower-attr-value",
                                "`flex` expects none, auto, or <grow> [<shrink>] [<basis>]",
                                *span,
                            );
                        }
                    }
                    // A third unitless zero is a zero length, not a factor.
                    if factors.len() == 3 && factors[2] == 0.0 && basis.is_none() {
                        factors.pop();
                        factor_positions.pop();
                        basis = Some("0px");
                    }
                    if factors.len() > 2
                        || (factors.is_empty() && basis.is_none())
                        || depth != 0
                        || (factor_positions.len() == 2
                            && factor_positions[1] != factor_positions[0] + 1)
                    {
                        return err(
                            "lower-attr-value",
                            "`flex` expects none, auto, or <grow> [<shrink>] [<basis>]",
                            *span,
                        );
                    }
                    (
                        factors.first().copied().unwrap_or(1.0),
                        factors.get(1).copied().unwrap_or(1.0),
                        basis.unwrap_or("0%"),
                    )
                }
            };
            out = match index {
                0 => Expr::Number(grow, *span),
                1 => Expr::Number(shrink, *span),
                _ => Expr::Str(basis.into(), *span),
            };
        }
        _ if index == 1 => out = Expr::Number(1.0, value.span()),
        _ if index == 2 => out = Expr::Str("0%".into(), value.span()),
        _ => {}
    }
    Ok(out)
}
/// A literal `flex` (a number or the CSS shorthand's text) as its three
/// longhands; `None` for a computed one, which the bake's measured-layout
/// lint judges.
pub(crate) fn flex_longhands(value: &Expr) -> Option<(f64, f64, String)> {
    if !matches!(value, Expr::Str(..)) && numeric_literal(value).is_none() {
        return None;
    }
    let part = |i| flex_component(value, i).ok();
    let grow = part(0).as_ref().and_then(numeric_literal)?;
    let shrink = part(1).as_ref().and_then(numeric_literal)?;
    let Some(Expr::Str(basis, _)) = part(2) else {
        return None;
    };
    Some((grow, shrink, basis))
}
/// Whether a `flex` bounds its box on the main axis by itself: a positive
/// grow (it takes the container's free space), or a definite length basis,
/// zero included (`flex="0 0 0px"` is an empty scrollport, as `height=0`
/// is). `none`, `initial`, `unset`, `"0"` (grow 0 over a `0%` basis) and
/// zero grow over `auto`, content or a zero percentage are not. A computed
/// value is left to the bake's lint.
pub(crate) fn flex_bounds(value: &Expr) -> bool {
    let Some((grow, _, basis)) = flex_longhands(value) else {
        return true;
    };
    grow > 0.0 || flex_basis_bounds(&basis)
}
/// Whether a literal flex basis is a definite length: not `auto`, a content
/// keyword or a zero percentage.
pub(crate) fn flex_basis_bounds(basis: &str) -> bool {
    let basis = basis.trim();
    let intrinsic = matches!(
        basis,
        "auto" | "content" | "min-content" | "max-content" | "fit-content"
    );
    let zero_percent = basis
        .strip_suffix('%')
        .is_some_and(|n| exact_num::css_f64(n.trim()) == Some(0.0));
    !(intrinsic || zero_percent)
}
/// Why a multi-column or break value is refused (LLP 1093 §1), if it is.
fn multicol_value(rows: &[StyleId], v: &str) -> Option<&'static str> {
    let has = |row| rows.contains(&row);
    if has(StyleId::ColumnRuleStyle)
        && matches!(
            v,
            "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset"
        )
    {
        return Some("the native hosts paint only `none`, `hidden` and `solid` column rules; Chrome would paint this one and they would not");
    }
    if (has(StyleId::BreakBefore) || has(StyleId::BreakAfter))
        && matches!(
            v,
            "page"
                | "left"
                | "right"
                | "recto"
                | "verso"
                | "always"
                | "all"
                | "region"
                | "avoid-page"
                | "avoid-region"
        )
    {
        return Some("is a page or region break, and exact3 fragments only into columns (pages and regions stay out, LLP 1093 §5); use `column`, `avoid-column`, `avoid` or `auto`");
    }
    if has(StyleId::BreakInside) && matches!(v, "avoid-page" | "avoid-region") {
        return Some("is a page or region value, and exact3 fragments only into columns; use `avoid-column`, `avoid` or `auto`");
    }
    if has(StyleId::ColumnFill) && v == "balance-all" {
        return Some("balances every fragment of paged media, which exact3 does not have; use `balance` or `auto`");
    }
    if has(StyleId::ColumnWidth) && v.ends_with('%') {
        return Some("CSS `column-width` is a length or `auto`, never a percentage; use `column-count` to divide the width");
    }
    None
}
#[cfg(test)]
mod tests;
