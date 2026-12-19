//! Small CSS name and keyword helpers factored out of `model.rs`.
use crate::values;
use exact_layout::*;

pub fn display_from(value: &str) -> Display {
    match value {
        "none" => Display::None,
        "block" => Display::Block,
        "flow-root" => Display::FlowRoot,
        "inline" => Display::Inline,
        "inline-block" => Display::InlineBlock,
        "flex" => Display::Flex,
        "inline-flex" => Display::InlineFlex,
        "grid" => Display::Grid,
        "inline-grid" => Display::InlineGrid,
        "table" => Display::Table,
        "contents" => Display::Contents,
        _ => unreachable!(),
    }
}

pub fn display_name(name: &str, display: Display) -> &'static str {
    match display {
        Display::None => "none",
        Display::Block if name == "caption" => "table-caption",
        Display::Block => "block",
        Display::FlowRoot => "flow-root",
        Display::Inline => "inline",
        Display::InlineBlock => "inline-block",
        Display::Flex => "flex",
        Display::InlineFlex => "inline-flex",
        Display::Grid => "grid",
        Display::InlineGrid => "inline-grid",
        Display::Table => "table",
        Display::TableRow if name == "tbody" => "table-row-group",
        Display::TableRow => "table-row",
        Display::TableCell => "table-cell",
        Display::Contents => "contents",
        _ => unreachable!(),
    }
}

pub fn blockify(display: Display) -> Display {
    match display {
        Display::Inline | Display::InlineBlock => Display::Block,
        Display::InlineFlex => Display::Flex,
        Display::InlineGrid => Display::Grid,
        other => other,
    }
}

pub fn flex(display: Display) -> bool {
    matches!(display, Display::Flex | Display::InlineFlex)
}
pub fn grid(display: Display) -> bool {
    matches!(display, Display::Grid | Display::InlineGrid)
}
pub fn atomic(display: Display) -> bool {
    flex(display) || grid(display)
}
pub fn inline(display: Display) -> bool {
    matches!(
        display,
        Display::Inline | Display::InlineBlock | Display::InlineFlex | Display::InlineGrid
    )
}

/// Fill only sides left unset after mapping author declarations to physical edges.
pub fn element_defaults(
    name: &str,
    writing: Writing,
    rules: &mut std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let defaults: &[_] = match name {
        "hr" => &[
            ("margin-block", "0.5em"),
            ("margin-inline", "auto"),
            ("border", "1px inset"),
            ("overflow", "hidden"),
        ],
        "legend" => &[("padding-inline", "2px")],
        "fieldset" => &[
            ("margin-inline", "2px"),
            ("border", "2px groove"),
            ("padding-block", "0.35em 0.625em"),
            ("padding-inline", "0.75em"),
            ("min-inline-size", "min-content"),
        ],
        _ => return Ok(()),
    };
    for &(property, value) in defaults {
        for (key, value) in values::expand(property, value)? {
            let key = values::physical(&key, writing).unwrap_or(key);
            rules.entry(key).or_insert(value);
        }
    }
    Ok(())
}

// HTML rendering §15.3.6, in the order font size and block margin.
pub fn heading(name: &str) -> Option<(f32, f32)> {
    Some(match name {
        "h1" => (2., 0.67),
        "h2" => (1.5, 0.83),
        "h3" => (1.17, 1.),
        "h4" => (1., 1.33),
        "h5" => (0.83, 1.67),
        "h6" => (0.67, 2.33),
        _ => return None,
    })
}

/// The style adapter's declarations, written as the browser parses them.
/// Every element states every property the converter models, so no user-agent
/// default or author sheet supplies a value the converter did not use.
pub fn browser_css(css: &str, inherits_size: bool, display: &str) -> String {
    let mut out = String::new();
    for declaration in css.split(';').filter(|d| !d.is_empty()) {
        let (name, value) = declaration.split_once(':').expect("adapter declaration");
        let name = match name
            .strip_prefix("border-")
            .and_then(|rest| rest.split_once('-'))
        {
            Some((kind @ ("width" | "style"), side)) => format!("border-{side}-{kind}"),
            _ => name.to_owned(),
        };
        if name == "align-content" && value == "last baseline" {
            continue;
        }
        let value = match (name.as_str(), value) {
            ("display", _) => display.to_owned(),
            ("font-size", _) if inherits_size => "inherit".into(),
            ("font-size", size) => format!("{size}px"),
            ("max-width" | "max-height", "auto") => "none".into(),
            _ => value.to_owned(),
        };
        out.push_str(&format!("{name}:{value};"));
    }
    out
}

pub fn overflow_name(value: Overflow) -> &'static str {
    match value {
        Overflow::Hidden => "hidden",
        Overflow::Clip => "clip",
        Overflow::Auto => "auto",
        Overflow::Scroll => "scroll",
        _ => "visible",
    }
}

pub fn float_name(value: FloatSide) -> &'static str {
    match value {
        FloatSide::Left => "left",
        FloatSide::Right => "right",
        FloatSide::InlineStart => "inline-start",
        FloatSide::InlineEnd => "inline-end",
        _ => "none",
    }
}

pub fn clear_name(value: ClearSide) -> &'static str {
    match value {
        ClearSide::Left => "left",
        ClearSide::Right => "right",
        ClearSide::Both => "both",
        ClearSide::InlineStart => "inline-start",
        ClearSide::InlineEnd => "inline-end",
        _ => "none",
    }
}

pub fn align_name(value: TextAlign) -> &'static str {
    match value {
        TextAlign::End => "end",
        TextAlign::Left => "left",
        TextAlign::Right => "right",
        TextAlign::Center => "center",
        TextAlign::Justify => "justify",
        _ => "start",
    }
}

pub fn bidi_name(value: UnicodeBidi) -> &'static str {
    match value {
        UnicodeBidi::Embed => "embed",
        UnicodeBidi::Isolate => "isolate",
        UnicodeBidi::BidiOverride => "bidi-override",
        UnicodeBidi::IsolateOverride => "isolate-override",
        UnicodeBidi::Plaintext => "plaintext",
        _ => "normal",
    }
}

pub fn size_keyword(value: &str) -> Option<SizeKeyword> {
    match value {
        "min-content" => Some(SizeKeyword::MinContent),
        "max-content" => Some(SizeKeyword::MaxContent),
        "fit-content" => Some(SizeKeyword::FitContent),
        "stretch" => Some(SizeKeyword::Stretch),
        _ => None,
    }
}

pub fn intrinsic_keyword(value: &str) -> Option<IntrinsicSizeKeyword> {
    match value {
        "min-content" => Some(IntrinsicSizeKeyword::MinContent),
        "max-content" => Some(IntrinsicSizeKeyword::MaxContent),
        "fit-content" => Some(IntrinsicSizeKeyword::FitContent),
        _ => None,
    }
}

pub fn keyword_css(kw: IntrinsicSizeKeyword) -> &'static str {
    match kw {
        IntrinsicSizeKeyword::MinContent => "min-content",
        IntrinsicSizeKeyword::MaxContent => "max-content",
        IntrinsicSizeKeyword::FitContent => "fit-content",
    }
}

/// Resolve a matched `::before` pseudo-element cascade into `(Computed, reading_css)` when it
/// generates an empty fixed-size block box (`content: ''`, `display: block`).
pub fn resolve_before_box(
    before_cascade: crate::css::Cascade,
    parent_writing: Writing,
    units: crate::values::Units,
    parent_computed: &crate::parity::Computed,
    calc: &mut CalcTable,
) -> Result<Option<(crate::parity::Computed, String)>, String> {
    let rules = before_cascade.physical(parent_writing);
    let Some(content) = rules.get("content").map(String::as_str) else {
        return Ok(None);
    };
    if matches!(content, "none" | "normal") {
        return Ok(None);
    }
    if !matches!(content, "''" | "\"\"") {
        return Err("before content".into());
    }
    let b_display = rules.get("display").map(String::as_str).unwrap_or("inline");
    if b_display != "block" {
        return Err("before display".into());
    }
    let mut b_css = String::from("display:block;");
    let mut b_read = String::from("display:block;");
    let allowed = [
        "width",
        "height",
        "min-width",
        "min-height",
        "max-width",
        "max-height",
        "aspect-ratio",
        "box-sizing",
        "margin-top",
        "margin-right",
        "margin-bottom",
        "margin-left",
        "padding-top",
        "padding-right",
        "padding-bottom",
        "padding-left",
    ];
    for (prop, val) in &rules {
        if matches!(
            prop.as_str(),
            "content" | "display" | "background" | "background-color" | "color"
        ) {
            continue;
        }
        if !allowed.contains(&prop.as_str()) {
            return Err(format!("before property {prop}"));
        }
        let canonical = match prop.as_str() {
            "aspect-ratio" | "box-sizing" => val.clone(),
            "max-width" | "max-height" if val == "none" => "auto".into(),
            _ if prop.starts_with("margin-") => units.translate_length(val, true)?,
            _ => units.translate(val)?,
        };
        b_css.push_str(&format!("{prop}:{canonical};"));
        let rval = if matches!(prop.as_str(), "max-width" | "max-height") && canonical == "auto" {
            "none"
        } else {
            canonical.as_str()
        };
        b_read.push_str(&format!("{prop}:{rval};"));
    }
    let comp = crate::parity::compute(&b_css, Some(parent_computed), calc)
        .map_err(|reason| format!("style adapter {reason}"))?;
    Ok(Some((comp, b_read)))
}
