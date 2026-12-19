//! The web's disposition of every style row: the CSS property it prints as and
//! the printer its value reads through, or the reason it is not printed. One
//! exhaustive match over the generated `StyleId`, so a row the schema adds does
//! not compile here until it has a disposition (LLP 1177.010 W1). Lowering is
//! build-time: a constant style is static CSS text and costs no script
//! (LLP 1172.011 E10). The browser comparison over this table is
//! `web/tests/styles-browser.test.mjs`; its recorded verdicts are
//! `web/tests/styles-chrome.json`.

use contract_lower::{style_names::STYLE_NAMES, tags::AttrTarget};
use cssparser::{Parser, ParserInput, Token};
use exact_kernel_style::style::env::{Edge, Region, KEYBOARD_BOTTOM, LOCAL_PREFIX};
use exact_kernel_style::{Dimension, RowValue, StyleId, StyleMask, StyleProps};
use std::borrow::Cow;

pub(crate) enum HtmlCss {
    Attribute,
    StyleElement,
}

pub(crate) fn html_css(css: &str, context: HtmlCss) -> Cow<'_, str> {
    match context {
        HtmlCss::Attribute => super::escape(css).into(),
        HtmlCss::StyleElement if css.contains('<') => css.replace('<', "\\3c ").into(),
        HtmlCss::StyleElement => css.into(),
    }
}

#[derive(Default)]
struct LengthReads {
    percent: bool,
    local_inset: u32,
    container: bool,
    invalid: Option<String>,
}

impl LengthReads {
    fn of(css: &str) -> Self {
        let mut reads = Self::default();
        reads.record(&mut Parser::new(&mut ParserInput::new(css)));
        reads
    }

    fn record(&mut self, parser: &mut Parser<'_, '_>) {
        while let Ok(token) = parser.next() {
            let var = match token {
                Token::Dimension { unit, .. } => {
                    self.container |=
                        exact_kernel_style::style::calc::ContainerUnit::parse(unit).is_some();
                    continue;
                }
                Token::Percentage { .. } => {
                    self.percent = true;
                    continue;
                }
                Token::Function(name) => name.eq_ignore_ascii_case("var"),
                Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                    false
                }
                _ => continue,
            };
            let _ = parser.parse_nested_block(|nested| {
                if var {
                    let invalid = match nested.try_parse(|p| p.expect_ident_cloned()) {
                        Ok(name)
                            if name == KEYBOARD_BOTTOM || name
                                .strip_prefix(LOCAL_PREFIX)
                                .and_then(Edge::from_name)
                                .is_some() =>
                        {
                            self.local_inset |= 1;
                            None
                        }
                        Ok(name) => {
                            if exact_kernel_style::style::env::window_inset(&name).is_some()
                                || exact_kernel_style::style::env::BAR_INSETS.contains(&name.as_ref())
                            {
                                // Leave the fallback intact for measurements the browser doesn't supply.
                                None
                            } else if let Some((region, edge)) = name.strip_prefix('-').and_then(Region::from_name) {
                                self.local_inset |= region_bit(region, edge);
                                None
                            } else {
                                Some(format!("unmapped custom property {name}; use a declared token or an Exact local inset"))
                            }
                        }
                        Err(_) => Some("var() needs a custom property name".into()),
                    };
                    if self.invalid.is_none() {
                        self.invalid = invalid;
                    }
                }
                self.record(nested);
                Ok::<_, cssparser::ParseError<'_, ()>>(())
            });
        }
    }
}

// Bit zero selects the ordinary owner rules. Other bits request a region alias.
fn region_bit(region: Region, edge: Edge) -> u32 {
    2 << (region as u8 * 4 + edge as u8)
}

pub(crate) fn reads_local_inset(css: &str) -> u32 {
    LengthReads::of(css).local_inset
}

enum LengthEnd {
    Boundary,
    OpenComment,
    Invalid,
}

// A separator must have the same token boundary after a length as it has alone.
// CSS Syntax treats EOF as an implicit end for comments and nested values.
fn length_end(css: &str) -> LengthEnd {
    let probe = format!("{css};");
    let mut input = ParserInput::new(&probe);
    let mut parser = Parser::new(&mut input);
    while let Ok(token) = parser.next_including_whitespace_and_comments().cloned() {
        let at_end = parser.position().byte_index() == probe.len();
        match token {
            Token::Semicolon if at_end => return LengthEnd::Boundary,
            Token::Comment(_) if at_end => return LengthEnd::OpenComment,
            Token::Semicolon => break,
            token if token.is_parse_error() => break,
            _ => {}
        }
    }
    LengthEnd::Invalid
}

fn comparison_css(
    plan: &crate::plan::Plan,
    id: StyleId,
    mut css: String,
) -> Result<String, String> {
    let property = css_name(id);
    let end = match length_end(&css) {
        LengthEnd::OpenComment => {
            css.push_str("*/");
            length_end(&css)
        }
        end => end,
    };
    if !matches!(end, LengthEnd::Boundary) {
        return Err(format!(
            "{property}: close the CSS function, block or string before the end of the length"
        ));
    }
    let reads = LengthReads::of(&css);
    if let Some(reason) = reads.invalid {
        return Err(format!("{property}: {reason}"));
    }
    if reads.container {
        plan.facts.container_units.set(true);
    }
    if reads.local_inset != 0 {
        let selected = &plan.facts.local_insets;
        selected.set(selected.get() | reads.local_inset);
    }
    Ok(css)
}

pub(crate) fn local_insets(css: &mut String, selector: &str, selected: u32, sheets: bool) {
    use std::fmt::Write;
    write!(css, "{selector}{{").unwrap();
    for edge in Edge::ALL.map(Edge::name) {
        write!(css, "{LOCAL_PREFIX}{edge}:env(safe-area-inset-{edge});").unwrap();
    }
    region_aliases(css, selected);
    write!(css, "{KEYBOARD_BOTTOM}:env(keyboard-inset-height,0px);}}").unwrap();
    if sheets {
        // The compact sheet starts below the unsafe band. The centered card clears all edges.
        css.push_str(":where([data-route-modal][navigationpresentation=modal]){");
        write!(css, "{LOCAL_PREFIX}top:0px;").unwrap();
        for edge in ["right", "bottom", "left"] {
            write!(
                css,
                "{LOCAL_PREFIX}{edge}:var(--sheet-clear,env(safe-area-inset-{edge},0px));"
            )
            .unwrap();
        }
        region_aliases(css, selected);
        css.push('}');
    }
}

// Inherited custom properties have already resolved var() at their declaring element.
fn region_aliases(css: &mut String, selected: u32) {
    use std::fmt::Write;
    for region in Region::ALL {
        for edge in Edge::ALL {
            if selected & region_bit(region, edge) != 0 {
                let name = edge.name();
                write!(css, "-{}{name}:var({LOCAL_PREFIX}{name});", region.prefix()).unwrap();
            }
        }
    }
}

pub(crate) fn part(id: StyleId) -> Option<(&'static str, StyleId)> {
    match id {
        StyleId::PressBackgroundColor => Some((":active", StyleId::BackgroundColor)),
        StyleId::PressColor => Some((":active", StyleId::TextColor)),
        StyleId::PressCursor => Some((":active", StyleId::Cursor)),
        StyleId::PlaceholderColor => Some(("::placeholder", StyleId::TextColor)),
        StyleId::HitSlopTop => Some(("::before", StyleId::PaddingTop)),
        StyleId::HitSlopRight => Some(("::before", StyleId::PaddingRight)),
        StyleId::HitSlopBottom => Some(("::before", StyleId::PaddingBottom)),
        StyleId::HitSlopLeft => Some(("::before", StyleId::PaddingLeft)),
        _ => None,
    }
}

pub(crate) fn state_paint(
    plan: &crate::plan::Plan,
    site: usize,
    property: u16,
    choice: &str,
    selector: &str,
    css: &str,
) -> String {
    // State paint wins over inline base declarations. Plan order puts
    // keyboard focus above hover, then press above both.
    let declaration = css.trim_end_matches(';');
    let world = plan
        .facts
        .worlds
        .admits(plan, &plan.node(exact_plan::NodesId(site as u32)));
    let selector = match selector {
        ":focus-visible" if world => {
            ":is(:focus-visible,:has(>canvas[data-exact-world]:focus-visible))"
        }
        ":active" if world && property == StyleId::Cursor as u16 => {
            ":has(>canvas[data-world-pressed])"
        }
        _ => selector,
    };
    format!(
        r#"[data-exact-control="{site}"]{choice}:not(:disabled,[aria-disabled=true]){selector}{{{declaration}!important}}"#
    )
}

pub(crate) fn control_paint(
    plan: &crate::plan::Plan,
    census: &mut crate::census::Census,
) -> Result<(), (usize, String)> {
    let paint = |census: &mut crate::census::Census,
                 site: usize,
                 selector: &str,
                 b: exact_plan::BindingsRow| {
        let value = crate::expr::constant(plan, b.expr, &Default::default())
            .ok_or_else(|| (site, format!("a literal {selector} style")))?;
        let tuples = crate::mode::control_tuples(plan, exact_plan::NodesId(site as u32));
        let (css, _) =
            crate::mode::leaf(plan, &b, &value, &tuples, census).map_err(|why| (site, why))?;
        census.paired_paint |= css.paired;
        if selector == "::before" {
            let (_, length) = css
                .text
                .split_once(':')
                .ok_or_else(|| (site, "an explicit button gutter".to_owned()))?;
            return Ok(Some(length.trim_end_matches(';').to_owned()));
        }
        let rule = census.control_paint.entry(site).or_default();
        if selector == "::placeholder" {
            rule.push_str(&format!(
                r#"[data-exact-control="{site}"]{selector}{{{}opacity:1}}"#,
                css.text
            ));
        } else {
            // Only the wrapper paints the authored focus ring.
            if selector == ":focus-visible"
                && b.id == StyleId::OutlineStyle as u16
                && !matches!(value.as_str(), Some("none" | "hidden"))
                && plan
                    .facts
                    .worlds
                    .admits(plan, &plan.node(exact_plan::NodesId(site as u32)))
            {
                rule.push_str(&format!(r#"[data-exact-control="{site}"]>canvas[data-exact-world]:focus-visible{{outline:none}}"#));
            }
            rule.push_str(&state_paint(plan, site, b.id, "", selector, &css.text));
        }
        Ok(None)
    };
    for look in plan.looks.iter() {
        let selector = match look.state {
            1 => ":hover",
            2 => ":focus-visible",
            _ => return Err((look.node.0 as usize, "a supported control state".into())),
        };
        for id in look.bindings.iter() {
            paint(census, look.node.0 as usize, selector, plan.binding(id))?;
        }
    }
    for (site, node) in plan.view_nodes() {
        let mut slop = std::collections::BTreeMap::new();
        for id in node.bindings.iter() {
            let mut b = plan.binding(id);
            if b.kind == exact_plan::BindingKind::Style {
                if b.id == StyleId::Appearance as u16
                    && super::props::literal(plan, site, exact_kernel_style::PropId::Type)
                        .as_deref()
                        == Some("number")
                    && crate::expr::constant(plan, b.expr, &Default::default())
                        .is_some_and(|v| matches!(v.as_str(), Some("textfield" | "none")))
                {
                    let rule = census.control_paint.entry(site).or_default();
                    for part in ["inner", "outer"] {
                        rule.push_str(&format!("input[data-exact-control=\"{site}\"][type=number]::-webkit-{part}-spin-button{{-webkit-appearance:none;margin:0}}"));
                    }
                }
                if let Some((selector, property)) = StyleId::from_bit(b.id.into()).and_then(part) {
                    if crate::bindings::styles::live_choice(plan, &b) {
                        // The live template selects a rule for each mounted instance.
                        continue;
                    }
                    b.id = property as u16;
                    if let Some(length) = paint(census, site, selector, b)? {
                        slop.insert(property, length);
                    }
                }
            } else if super::props::dataset(&b) {
                for (property, value) in
                    crate::expr::dataset::surface_colors(plan, b.expr).map_err(|why| (site, why))?
                {
                    super::props::surface_paint(plan, census, site, b, property, value)
                        .map_err(|why| (site, why))?;
                }
            }
        }
        if !slop.is_empty() {
            use StyleId::{PaddingBottom, PaddingLeft, PaddingRight, PaddingTop};
            let [top, right, bottom, left] = [PaddingTop, PaddingRight, PaddingBottom, PaddingLeft]
                .map(|side| slop.get(&side).map_or("0px", String::as_str));
            let (tag, _) = super::nodes::plan_element(plan, &node).map_err(|why| (site, why))?;
            if tag != "button" || top != bottom || left != right {
                return Err((site, "a button with symmetric hit slop".into()));
            }
            let owner = format!(r#"[data-exact-control="{site}"]"#);
            // Absolute 100% spans the padding box. Inherit the border widths
            // and add the gutter without changing layout or covering children.
            census.control_paint.entry(site).or_default().push_str(&format!(
                r#":where({owner}){{position:relative;isolation:isolate}}{owner}::before{{content:"";position:absolute;z-index:-1;top:50%;left:50%;translate:-50% -50%;width:100%;height:100%;box-sizing:content-box;border:inherit;border-color:transparent;padding:{top} {left}}}"#
            ));
        }
    }
    Ok(())
}

/// SVG pattern tiles take geometry from XML length attributes.
pub(crate) fn pattern_length(id: StyleId) -> bool {
    matches!(
        id,
        StyleId::X | StyleId::Y | StyleId::Width | StyleId::Height
    )
}

pub(crate) fn node_styles(
    node: &exact_core_engine::SsrNode<'_>,
    native_display: bool,
    site: u32,
    plan: &crate::plan::Plan,
    census: &mut crate::census::Census,
    mode_runner: Option<&exact_core_engine::DevStyleSnapshot>,
    split_dyn: Option<&std::collections::BTreeSet<StyleId>>,
) -> (String, String) {
    let mut css = String::new();
    let mut dyn_css = String::new();
    let mut gaps = [String::new(), String::new()];
    for id in node.style.mask.union(node.style.written).iter() {
        if id == StyleId::Mode || native_display && id == StyleId::Display {
            continue;
        }
        if !super::nodes::keep_style(
            node.props
                .str(exact_kernel_style::PropId::SemanticTag)
                .unwrap_or(""),
            id as u16,
            node.style.written.has(id),
        ) {
            continue;
        }
        let key = format!("style {site}:{}", id.name());
        census.want(key.clone());
        if part(id).is_some()
            || census.pointer.supplies_default(site, id)
            || (node.node_type == exact_kernel_style::NodeType::SvgPattern && pattern_length(id))
        {
            census.record(key, "markup");
            continue;
        }
        let token = mode_runner.and_then(|runner| runner.view_row_token(node.id, id));
        let binding = || crate::mode::style(plan, &plan.node(exact_plan::NodesId(site)), id);
        let declaration = if let Some(((_, value), binding)) =
            token.and_then(|token| Some((token, binding()?)))
        {
            let tuples = (0..exact_plan_kernel_helpers::bridge::tuples(plan)).collect();
            crate::mode::leaf(
                plan,
                &binding,
                &exact_plan::Value::str(&value),
                &tuples,
                census,
            )
            .map(|(css, _)| css.text)
        } else {
            declaration(node.style, id, plan)
        };
        let declaration = match declaration {
            Ok(css) => css,
            Err(reason) => {
                let owner =
                    crate::mode::style_binding(plan, &plan.node(exact_plan::NodesId(site)), id)
                        .map_or_else(
                            || format!("node:{site}"),
                            |binding| format!("binding:{}", binding.0),
                        );
                census.refuse(owner, reason);
                continue;
            }
        };
        if split_dyn.is_some_and(|s| s.contains(&id)) {
            dyn_css.push_str(&declaration);
        } else {
            match id {
                StyleId::RowGap if census.literal_window.is_some() => gaps[0] = declaration,
                StyleId::ColumnGap if census.literal_window.is_some() => gaps[1] = declaration,
                _ => css.push_str(&declaration),
            }
        }
        census.record(key, "markup");
    }
    let [row, column] = gaps;
    match (
        row.strip_prefix("row-gap:"),
        column.strip_prefix("column-gap:"),
    ) {
        (Some(row), Some(column)) if row == column => css.push_str(&format!("gap:{row}")),
        _ => css.push_str(&(row + &column)),
    }
    (css, dyn_css)
}

/// Collected from cold elements and live templates for one publication.
#[derive(Default)]
pub(crate) struct LayoutDefaults {
    heading: bool,
    button: bool,
    rule: bool,
}

impl LayoutDefaults {
    pub fn mark(
        &mut self,
        tag: &str,
        heading: bool,
        button: bool,
        declared: StyleMask,
    ) -> Option<&'static str> {
        use StyleId::*;
        // The embedding page can choose either axis as the block axis.
        if heading
            && ![MarginTop, MarginBottom, MarginLeft, MarginRight]
                .into_iter()
                .all(|id| declared.has(id))
        {
            self.heading = true;
            Some("h")
        } else if button && !declared.has(BoxSizing) {
            self.button = true;
            Some("b")
        } else if tag == "hr" && !declared.has(Width) {
            self.rule = true;
            Some("r")
        } else {
            None
        }
    }

    pub fn css(&self) -> String {
        let heading = if self.heading {
            ":where([data-exact-layout=h]){margin-block:0}"
        } else {
            ""
        };
        let button = if self.button {
            ":where([data-exact-layout=b]){box-sizing:content-box}"
        } else {
            ""
        };
        let rule = if self.rule {
            ":where([data-exact-layout=r]){width:100%}"
        } else {
            ""
        };
        if self.heading || self.button || self.rule {
            format!("@layer{{{heading}{button}{rule}}}")
        } else {
            String::new()
        }
    }
}

/// Root percentages read the document's dynamic viewport, with CSS 2's fallback.
/// Overflow stays on the document unless an authored element establishes a scroller.
pub(crate) const ROOT_CHAIN: &str = "html{height:100%;height:100dvh}body{height:100%}";
pub(crate) const ROOT_HEIGHT_ROWS: [StyleId; 3] =
    [StyleId::Height, StyleId::MinHeight, StyleId::MaxHeight];

pub(crate) fn root_value(style: &StyleProps) -> bool {
    ROOT_HEIGHT_ROWS.iter().any(|id| match style.get(*id) {
        RowValue::Dimension(d) if d.has_percent() => true,
        RowValue::Dimension(Dimension::Compare(c)) => {
            let mut css = String::new();
            c.css(&mut css);
            LengthReads::of(&css).percent
        }
        _ => false,
    })
}

pub(crate) fn paired_shadow(style: &StyleProps) -> bool {
    paired_value(style.get(StyleId::BoxShadow))
}

pub(crate) fn paired_value(value: RowValue<'_>) -> bool {
    use exact_kernel_style::{
        svg::{Paint, PaintFallback},
        ColorValue::{LightDark, Wide},
    };
    let paired = |color| match color {
        LightDark(..) => true,
        Wide(id) => exact_kernel_style::style::wide::wide(id).is_some_and(|v| v.dark.is_some()),
        _ => false,
    };
    match value {
        RowValue::ColorValue(color) => paired(color),
        RowValue::Paint(Paint::Color(color) | Paint::Url(_, PaintFallback::Color(color))) => {
            paired(*color)
        }
        RowValue::BoxShadow(shadows) => shadows.shadows().iter().any(|shadow| paired(shadow.color)),
        RowValue::BackgroundImage(image) | RowValue::MaskImage(image) => image
            .layers()
            .iter()
            .any(|layer| layer.stops.iter().any(|stop| paired(stop.color))),
        _ => false,
    }
}

/// How a printed row's value becomes CSS text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Printer {
    /// A row keyword, translated where CSS spells it differently.
    Keyword,
    /// A colour, or the keyword the row holds in place of one.
    Color,
    /// A unitless number.
    Number,
    /// A length the row holds in pixels.
    Px,
    /// A dimension, including browser-resolved calculations and insets.
    Length,
    /// CSS `line-height`, keeping its kind.
    LineHeight,
    /// Keyword bits: the zero keyword, or each set bit's keyword.
    Bits,
    /// The row's canonical CSS text.
    Text,
    /// A font stack handle, resolved against the plan's stacks.
    FontStack,
    /// A positive clamp count plus the legacy layout companions.
    Clamp,
    /// A percentage kept as a number by the kernel.
    Percent,
}

/// What the web does with one style row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    /// Printed through this printer, under the row's CSS property.
    Print(Printer),
    /// Printing it would not reproduce what it does; the reason says what does.
    Behaviour(&'static str),
    /// Part of the declaration printed by another row.
    MergedInto(StyleId),
    /// Not printed yet; the reason says what printing it waits on.
    NotYet(&'static str),
}

const UNUSED: &str = "a structured value needing a dedicated CSS printer and browser cases";
const MOTION: &str = "motion the engine runs; a static page carries none";
const PRESS: &str = "a pressed look the host applies while a press is held";
const NATIVE: &str = "a native host's behaviour, with no CSS property";

/// The disposition of row `id`.
#[rustfmt::skip]
pub(crate) const fn disposition(id: StyleId) -> Disposition {
    use Disposition::*;
    use Printer::*;
    use StyleId as S;
    match id {
        S::Display | S::BoxSizing | S::Appearance | S::PositionType | S::FlexDirection | S::FlexWrap | S::JustifyContent
        | S::AlignItems | S::AlignSelf | S::OverflowX | S::OverflowY | S::ObjectFit | S::ColorScheme | S::TouchAction
        | S::TextAlign | S::FontStyle | S::WhiteSpace | S::OverflowWrap | S::Hyphens | S::BorderStyleTop
        | S::BorderStyleRight | S::BorderStyleBottom | S::BorderStyleLeft => Print(Keyword),
        S::TextColor | S::BackgroundColor | S::AccentColor | S::BorderColorTop | S::BorderColorRight
        | S::BorderColorBottom | S::BorderColorLeft => Print(Color),
        S::FlexGrow | S::FlexShrink | S::FontWeight => Print(Number),
        S::FontSize | S::LetterSpacing | S::RowGap | S::ColumnGap | S::BorderWidthTop | S::BorderWidthRight
        | S::BorderWidthBottom | S::BorderWidthLeft => Print(Px),
        S::Width | S::Height | S::MinWidth | S::MinHeight | S::MaxWidth | S::MaxHeight | S::FlexBasis | S::Top
        | S::Right | S::Bottom | S::Left | S::InsetBlockStart | S::InsetBlockEnd | S::InsetInlineStart | S::InsetInlineEnd
        | S::PaddingTop | S::PaddingRight | S::PaddingBottom | S::PaddingLeft
        | S::MarginTop | S::MarginRight | S::MarginBottom | S::MarginLeft | S::BorderRadiusTopLeft
        | S::BorderRadiusTopRight | S::BorderRadiusBottomRight | S::BorderRadiusBottomLeft => Print(Length),
        S::LineHeight => Print(LineHeight),
        S::FontVariantNumeric => Print(Bits),
        S::ClipPath | S::CornerShape | S::BoxShadow | S::BackdropFilter | S::Filter | S::BackgroundImage | S::MaskImage => Print(Text),
        S::FontFamily => Print(FontStack),

        S::LocalInsetTop | S::LocalInsetRight | S::LocalInsetBottom | S::LocalInsetLeft => Print(Length),
        S::TintColor => Print(Color),
        S::PositionArea => Print(Keyword),
        S::PositionTryFallbacks => Print(Text),
        S::Transition | S::Animation => Print(Text),
        S::ExitAnimation | S::LayoutTransition | S::DragTimeline | S::TranslateVelocity => Behaviour(MOTION),
        S::PressScale | S::PressOpacity | S::PressOpacityTo | S::PressBackgroundColor | S::PressColor | S::PressCursor => Behaviour(PRESS),
        S::PressHaptic => Print(Keyword),
        S::HoverEffect | S::ScrollEdgeEffect | S::ScrollEdgeEffectHidden | S::SmartInvert | S::ContentTransition | S::GlassTint | S::TintAdjustment
        | S::ControlSize | S::ControlCornerStyle | S::SymbolRendering | S::SymbolPalette | S::SymbolValue
        | S::SymbolEffect | S::Mode | S::SafeArea => Behaviour(NATIVE),
        S::HitSlopTop | S::HitSlopRight | S::HitSlopBottom | S::HitSlopLeft => Behaviour("a button's symmetric hit target extends through its ::before box"),
        S::Fill | S::Stroke | S::StopColor | S::FloodColor | S::LightingColor
        | S::StrokeDasharray | S::PaintOrder | S::MarkerStart | S::MarkerMid | S::MarkerEnd | S::SvgMask
        | S::AspectRatio | S::GridTemplateColumns | S::GridTemplateRows | S::GridColumn | S::GridRow
        | S::Transform | S::TransformOrigin | S::PerspectiveOrigin => Print(Text),
        S::Cx | S::Cy | S::R | S::X | S::Y | S::Rx | S::Ry | S::ColumnWidth
        | S::ContainIntrinsicHeight
        | S::ScrollPaddingTop | S::ScrollPaddingRight | S::ScrollPaddingBottom | S::ScrollPaddingLeft
        | S::ScrollMarginTop | S::ScrollMarginRight | S::ScrollMarginBottom | S::ScrollMarginLeft
        => Print(Length),
        S::StrokeWidth | S::StrokeDashoffset | S::ShapeMargin | S::TextStrokeWidth
        | S::Perspective | S::TextIndent | S::ColumnRuleWidth | S::BorderSpacing => Print(Px),
        S::StrokeMiterlimit | S::FillOpacity | S::StrokeOpacity | S::StopOpacity | S::FloodOpacity
        | S::Opacity | S::Scale | S::Order | S::ColumnCount | S::Widows | S::Orphans
        | S::ZIndex => Print(Number),
        S::CaretColor | S::TextStrokeColor | S::ColumnRuleColor => Print(Color),
        S::FontStretch => Print(Percent),
        S::LineClamp => Print(Clamp),
        S::FontVariantLigatures => Print(Bits),
        S::StrokeLinecap | S::StrokeLinejoin | S::FillRule | S::TransformBox | S::VectorEffect
        | S::ClipRule | S::TextAnchor | S::DominantBaseline | S::MaskType | S::ColorInterpolationFilters
        | S::AlignContent | S::GridAutoFlow | S::JustifyItems | S::Direction | S::TextDecorationLine
        | S::TextOverflow | S::OverscrollBehaviorX | S::OverscrollBehaviorY | S::FieldSizing
        | S::ScrollSnapType | S::ScrollSnapAlign | S::ScrollbarWidth | S::ContentVisibility | S::InterpolateSize
        | S::ScrollBehavior | S::Visibility | S::PointerEvents | S::MixBlendMode | S::Isolation
        | S::TextTransform | S::BackgroundClip | S::BackfaceVisibility | S::BackgroundAttachment
        | S::Cursor | S::Resize | S::UserSelect | S::ColumnFill | S::ColumnRuleStyle | S::BreakBefore
        | S::BreakAfter | S::BreakInside | S::DynamicRangeLimit | S::TextBoxTrim | S::TextBoxEdge
        | S::OutlineStyle | S::TextWrapStyle | S::FontOpticalSizing
        | S::ScrollTimelineAxis | S::ViewTimelineAxis | S::ScrollSnapStop | S::ImageRendering => Print(Keyword),
        S::WrapFlow => Behaviour("absolute exclusions need layout integration; Chrome does not implement wrap-flow"),
        S::Fit => Behaviour("text shrinking needs measured font scaling; CSS has no equivalent property"),
        S::Zoom => NotYet("zoom needs a web preview size and zoom projection"),
        S::OutlineWidth | S::OutlineOffset => Print(Px),
        S::OutlineColor => Print(Color),
        S::VerticalAlign | S::BaselineShift => NotYet("inline image and atom paint rows need the paragraph atom projection"),
        S::PlaceholderColor => Behaviour("the field paints its hint through ::placeholder"),
        S::FontSmoothing => Print(Keyword),
        S::Rotate => Print(Text),
        S::RotateAxis => MergedInto(S::Rotate),
        S::TranslatePercent => MergedInto(S::Translate),
        S::Translate | S::TranslateZ => NotYet("only planar translations have a static printer"),
        S::AnimationTimeline | S::AnimationRange | S::TimelineScope | S::AnimationTrigger
        | S::ScrollTimelineName | S::ViewTimelineName | S::ViewTimelineInset => NotYet("timeline values need an animated target and scroll-driven browser cases"),
        S::ShapeOutside
        | S::TextShadow
        | S::FontVariationSettings | S::FontFeatureSettings => NotYet(UNUSED),
    }
}

const fn printed() -> usize {
    let (mut at, mut count) = (0, 0);
    while at < StyleId::COUNT {
        if let Disposition::Print(..) = disposition(StyleId::ALL[at]) {
            count += 1;
        }
        at += 1;
    }
    count
}

/// The CSS name declared by Contract, except legacy clamp and rows authored
/// through a shorthand. Their output names belong to this projection.
pub(crate) const fn css_name(id: StyleId) -> &'static str {
    match id {
        StyleId::PressHaptic => return "--exact-press-haptic",
        StyleId::FontSmoothing => return "-webkit-font-smoothing",
        StyleId::TintColor => return "color",
        StyleId::Rotate => return "rotate",
        StyleId::Translate => return "translate",
        StyleId::LineClamp => return "-webkit-line-clamp",
        StyleId::TextBoxEdge => return "text-box-edge",
        StyleId::VerticalAlign | StyleId::BaselineShift => return "vertical-align",
        StyleId::ColumnCount => return "column-count",
        StyleId::TextStrokeWidth => return "-webkit-text-stroke-width",
        StyleId::TextStrokeColor => return "-webkit-text-stroke-color",
        StyleId::ColumnRuleWidth => return "column-rule-width",
        StyleId::OutlineWidth => return "outline-width",
        StyleId::OutlineOffset => return "outline-offset",
        StyleId::OutlineColor => return "outline-color",
        _ => {}
    }
    // Resolve each row once at compile time. The first
    // matching spelling wins when the table lists aliases.
    const NAMES: [Option<&str>; StyleId::COUNT] = {
        let mut names = [None; StyleId::COUNT];
        let mut at = 0;
        while at < STYLE_NAMES.len() {
            let (name, from, target) = &STYLE_NAMES[at];
            let css = matches!(from.as_bytes(), [b'c', b's', b's', b' ', ..]);
            if let AttrTarget::Styles([row]) = target {
                let slot = *row as usize;
                if names[slot].is_none() && (css || matches!(name.as_bytes(), [b'-', b'-', ..])) {
                    names[slot] = Some(*name);
                }
            }
            at += 1;
        }
        names
    };
    NAMES[id as usize].expect("a printed style row needs a CSS name in STYLE_NAMES")
}

/// Every printed row with its CSS property, in row order.
pub(crate) const STYLES: [(StyleId, &str, Printer); printed()] = {
    let mut rows = [(StyleId::Width, "", Printer::Length); printed()];
    let (mut at, mut row) = (0, 0);
    while at < StyleId::COUNT {
        if let Disposition::Print(printer) = disposition(StyleId::ALL[at]) {
            rows[row] = (StyleId::ALL[at], css_name(StyleId::ALL[at]), printer);
            row += 1;
        }
        at += 1;
    }
    rows
};

pub(crate) fn unsupported(id: StyleId) -> String {
    format!("The web publisher cannot emit the {} style", id.name())
}

/// Row `id` of `style` as one declaration, `name:value;`. `plan` resolves a
/// font stack. A row the table does not print is refused by name.
pub(crate) fn declaration(
    style: &StyleProps,
    id: StyleId,
    plan: &crate::plan::Plan,
) -> Result<String, String> {
    if matches!(disposition(id), Disposition::MergedInto(_)) {
        return Ok(String::new());
    }
    let Disposition::Print(printer) = disposition(id) else {
        if id == StyleId::Translate {
            let axis = |px, pct| {
                if pct == 0.0 {
                    format!("{px}px")
                } else {
                    format!("{pct}%")
                }
            };
            let x = axis(style.translate.x, style.translate_percent.x);
            let y = axis(style.translate.y, style.translate_percent.y);
            return Ok(format!("translate:{x} {y};"));
        }
        if id == StyleId::TranslateZ && (style.translate_z == 0.0 || plan.facts.motion.enabled()) {
            return Ok(String::new());
        }
        return Err(unsupported(id));
    };
    let text = value(style, id, printer, plan)?;
    // Symbol ink already reads the computed colour; currentcolor must not reset it.
    if id == StyleId::TintColor && (text.eq_ignore_ascii_case("currentcolor") || text == "unset") {
        return Ok(String::new());
    }
    if id == StyleId::ContentVisibility && (text == "visible" || text == "unset") {
        return Ok(String::new());
    }
    if id == StyleId::ContainIntrinsicHeight {
        if text == "auto" || text == "unset" {
            return Ok(String::new());
        }
        return Ok(format!("{}:auto {text};", css_name(id)));
    }
    // CSS Overflow 4 §5.1.1's legacy-compatible clamp requires both box properties.
    // Chrome exposes -webkit-line-clamp; the standard property is not enabled.
    if printer == Printer::Clamp && style.mask.has(id) && text != "none" {
        return Ok(format!("display:-webkit-box;-webkit-box-orient:vertical;overflow:hidden;-webkit-line-clamp:{text};"));
    }
    let mut css = format!("{}:{text};", css_name(id));
    if id == StyleId::FontSmoothing {
        // On macOS Firefox calls WebKit's antialiased setting grayscale.
        let moz = if text == "antialiased" {
            "grayscale"
        } else {
            &text
        };
        css.push_str(&format!("-moz-osx-font-smoothing:{moz};"));
    }
    if id == StyleId::Transition {
        if let (Some(drags), RowValue::Transitions(value)) =
            (crate::height_drag::selected(plan), style.get(id))
        {
            drags.choice_declaration(value, &mut css)?;
        }
    }
    Ok(css)
}

pub(crate) fn value(
    style: &StyleProps,
    id: StyleId,
    printer: Printer,
    plan: &crate::plan::Plan,
) -> Result<String, String> {
    if !style.mask.has(id) {
        return Ok(if id == StyleId::PressHaptic {
            "none"
        } else {
            "unset"
        }
        .into());
    }
    if let Some((relative, value)) = style.relative.get(id) {
        let mut out = String::new();
        let hairline = Some("var(--exact-hairline, 1px)");
        return if exact_kernel_style::style::css::relative_into(&mut out, relative, value, hairline)
        {
            Ok(out)
        } else {
            Err(format!("relative style {} projection", id.name()))
        };
    }
    let refused = || format!("style {} value projection", id.name());
    Ok(match (printer, style.get(id)) {
        (Printer::Keyword, RowValue::Enum(keyword)) if id == StyleId::TextBoxEdge => {
            exact_kernel_style::style::css::text_box_edge(keyword).into()
        }
        (Printer::Keyword | Printer::Color | Printer::Number, RowValue::Enum(keyword)) => {
            keyword.into()
        }
        (Printer::Color, RowValue::ColorValue(color)) => {
            let mut css = String::new();
            exact_kernel_style::gradient::color_css(&mut css, color);
            css
        }
        (Printer::Number, RowValue::Number(n)) if id == StyleId::StrokeMiterlimit => {
            crate::css_sheet::fmt_css_num(n.max(1.))
        }
        (Printer::Number, RowValue::Number(0.)) if id == StyleId::ColumnCount => "auto".into(),
        (Printer::Number, RowValue::Number(n)) => crate::css_sheet::fmt_css_num(n),
        (Printer::Px, RowValue::Number(0.)) if id == StyleId::Perspective => "none".into(),
        (Printer::Px, RowValue::Number(n)) => format!("{}px", crate::css_sheet::fmt_css_num(n)),
        (Printer::Percent, RowValue::Number(n)) => format!("{}%", crate::css_sheet::fmt_css_num(n)),
        (Printer::Clamp, RowValue::Number(0.)) => "none".into(),
        (Printer::Clamp, RowValue::Number(n)) => crate::css_sheet::fmt_css_num(n),
        (Printer::Length, RowValue::Dimension(dimension)) => {
            if let (StyleId::MaxWidth | StyleId::MaxHeight, Dimension::Auto) = (id, &dimension) {
                return Ok("none".into());
            }
            let mut css = String::new();
            exact_kernel_style::style::css::dimension_into(&mut css, &dimension);
            if matches!(dimension, Dimension::Compare(_)) {
                comparison_css(plan, id, css)?
            } else {
                css
            }
        }
        (Printer::LineHeight, RowValue::LineHeight(line)) => line.css(),
        (Printer::Bits, RowValue::Number(bits)) => bits_text(id, bits).ok_or_else(refused)?,
        (Printer::Text, RowValue::Number(degrees)) if id == StyleId::Rotate => {
            let angle = format!("{}deg", crate::css_sheet::fmt_css_num(degrees));
            match style.get(StyleId::RotateAxis) {
                RowValue::RotateAxis(axis) if axis.is_3d() => format!("{} {angle}", axis.css()),
                _ => angle,
            }
        }
        (Printer::Text, RowValue::PositionTryFallbacks(v)) => v.css(),
        (Printer::Text, RowValue::BackdropFilter(v)) => v.css(),
        (Printer::Text, RowValue::ClipPath(clip)) => {
            if clip.url().is_some() {
                return Err("clip-path requires a resolved SVG definition for url(#id)".into());
            }
            clip.css()
        }
        (Printer::Text, RowValue::Filter(v)) => v.css(),
        (Printer::Text, RowValue::BoxShadow(v)) => {
            for shadow in v.shadows() {
                if ![shadow.offset.x, shadow.offset.y, shadow.blur, shadow.spread]
                    .iter()
                    .all(|n| n.is_finite())
                {
                    return Err("box-shadow: lengths must be finite numbers in px".into());
                }
                if !matches!(
                    shadow.color,
                    exact_kernel_style::ColorValue::Fixed(_)
                        | exact_kernel_style::ColorValue::LightDark(..)
                        | exact_kernel_style::ColorValue::Wide(_)
                ) {
                    return Err("box-shadow: use a plain or light-dark colour".into());
                }
            }
            v.css()
        }
        (Printer::Text, RowValue::Animations(v)) => v.css(),
        (Printer::Text, RowValue::Transitions(v)) => crate::height_drag::transition_css(v, plan)?,
        (Printer::Text, RowValue::BackgroundImage(image) | RowValue::MaskImage(image)) => {
            image.css()
        }
        (Printer::Text, RowValue::Paint(v)) => v.css(),
        (Printer::Text, RowValue::DashArray(v)) => v.css(),
        (Printer::Text, RowValue::PaintOrder(v)) => v.css(),
        (Printer::Text, RowValue::Marker(v)) => v.css(),
        (Printer::Text, RowValue::AspectRatio(v)) => v.css(),
        (Printer::Text, RowValue::Tracks(v)) => v.css().into(),
        (Printer::Text, RowValue::Placement(v)) => v.css(),
        (Printer::Text, RowValue::Transform(v)) => v.css(),
        (Printer::Text, RowValue::TransformOrigin(v)) => v.css(),
        (Printer::Text, RowValue::CornerShape(shape)) => {
            let css = shape.css();
            if css.contains("-exact-") {
                return Err(format!("style {} value {css} has no CSS", id.name()));
            }
            css
        }
        (Printer::FontStack, RowValue::Number(handle)) => stack(plan, handle as usize)
            .ok_or_else(|| format!("style {} stack {handle} projection", id.name()))?,
        _ => return Err(refused()),
    })
}

/// Keyword bits as the row's keywords name them: the first is the zero value,
/// each later one a bit, lowest first.
fn bits_text(id: StyleId, bits: f64) -> Option<String> {
    let (names, bits) = (id.enum_names(), bits as u32);
    // `none` is the combined no-* bits, not a bit of its own.
    let names = if id == StyleId::FontVariantLigatures {
        names
            .iter()
            .copied()
            .filter(|n| *n != "none")
            .collect::<Vec<_>>()
    } else {
        names.to_vec()
    };
    if bits == 0 {
        return names.first().map(|n| n.to_string());
    }
    let set = (0..32).filter(|bit| bits & (1 << bit) != 0);
    set.map(|bit| names.get(bit + 1).copied())
        .collect::<Option<Vec<_>>>()
        .map(|n| n.join(" "))
}

fn quoted_css(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('<', "\\3c ")
    )
}

pub(crate) fn font_faces(plan: &crate::plan::Plan) -> Result<String, String> {
    use std::fmt::Write as _;
    let mut css = String::new();
    for family in &plan.families {
        let name = quoted_css(plan.str(family.name));
        for face in family.faces.iter().map(|id| plan.face(id)) {
            let authored = plan.str(face.source);
            let path = authored.strip_prefix('/').unwrap_or(authored);
            if !plan.facts.asset_urls.contains_key(path) {
                return Err(format!("Place the local font {authored} under assets/"));
            }
            let source = quoted_css(&crate::assets::url_for(plan, authored));
            let weight = if face.weight == face.weight_max {
                face.weight.to_string()
            } else {
                format!("{} {}", face.weight, face.weight_max)
            };
            let stretch = if face.stretch_min == face.stretch_max {
                format!("{}%", f64::from(face.stretch_min) / 10.0)
            } else {
                format!(
                    "{}% {}%",
                    f64::from(face.stretch_min) / 10.0,
                    f64::from(face.stretch_max) / 10.0
                )
            };
            let style = if face.italic { "italic" } else { "normal" };
            write!(css, "@font-face{{font-family:{name};src:url({source});font-weight:{weight};font-stretch:{stretch};font-style:{style};font-display:swap}}").unwrap();
        }
    }
    Ok(css)
}

/// The CSS family list of the plan's stack `handle`.
fn stack(plan: &crate::plan::Plan, handle: usize) -> Option<String> {
    use exact_plan::StackMemberKind as K;
    let row = plan.stacks.get(handle)?;
    let members = row.members.iter().map(|id| {
        let member = plan.stack_member(id);
        match (member.kind, member.family) {
            (K::Family, Some(family)) => {
                let family = &plan.families[family.0 as usize];
                Some(quoted_css(plan.str(family.name)))
            }
            (K::Family, None) => None,
            (kind, _) => Some(kind.name().to_string()),
        }
    });
    members.collect::<Option<Vec<_>>>().map(|m| m.join(","))
}
