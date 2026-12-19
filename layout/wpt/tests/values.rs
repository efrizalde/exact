use crate::css::space;
use exact_layout_grid::is_grid_line_name as valid_grid_ident;
use regex::Regex;
use std::sync::LazyLock;

type Declarations = Vec<(String, String)>;
const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
const BORDER_STYLES: &str = "none hidden dotted dashed solid double groove ridge inset outset";

fn one_of(value: &str, choices: &str) -> bool {
    choices
        .split_ascii_whitespace()
        .any(|choice| value == choice)
}

fn number(value: &str) -> Option<f32> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[+-]?(?:[0-9]*\.[0-9]+|[0-9]+)(?:[eE][+-]?[0-9]+)?$").unwrap()
    });
    NUMBER
        .is_match(value)
        .then(|| value.parse::<f32>().ok())
        .flatten()
        .filter(|n| n.is_finite() && n.abs() <= 1_000_000.)
}

pub fn dimension(value: &str) -> Option<(f32, &'static str)> {
    for unit in [
        "rem", "vmin", "vmax", "px", "em", "ex", "ch", "vw", "vh", "%",
    ] {
        if let Some(value) = value.strip_suffix(unit) {
            return Some((number(value)?, unit));
        }
    }
    (number(value)? == 0.).then_some((0., "px"))
}

fn dim(value: &str, negative: bool) -> bool {
    dimension(value).is_some_and(|(n, _)| negative || n >= 0.)
}

fn length(value: &str, auto: bool, negative: bool) -> bool {
    (auto && value == "auto") || dim(value, negative) || calc_terms(value).is_some()
}

fn split(value: &str, delimiter: impl Fn(char) -> bool) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut depth: usize = 0;
    let mut start = 0;
    for (i, c) in value.char_indices() {
        if depth == 0 && delimiter(c) {
            parts.push(value[start..i].trim_matches(space));
            start = i + c.len_utf8();
        }
        match c {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            _ => (),
        }
    }
    parts.push(value[start..].trim_matches(space));
    (depth == 0).then_some(parts)
}

fn words(value: &str) -> Vec<&str> {
    split(value, space)
        .unwrap_or_default()
        .into_iter()
        .filter(|word| !word.is_empty())
        .collect()
}

fn calc_terms(value: &str) -> Option<Vec<(f32, &'static str)>> {
    let body = value.strip_prefix("calc(")?.strip_suffix(')')?;
    let mut words = words(body).into_iter();
    let term = |word: &str| {
        let (number, unit) = dimension(word)?;
        word.ends_with(unit).then_some((number, unit))
    };
    let mut terms = vec![term(words.next()?)?];
    while let Some(op) = words.next() {
        let sign = match op {
            "+" => 1.,
            "-" => -1.,
            _ => return None,
        };
        let (number, unit) = term(words.next()?)?;
        terms.push((sign * number, unit));
    }
    let percentages = terms.iter().filter(|(_, unit)| *unit == "%");
    if percentages.clone().next().is_some()
        && percentages.map(|(n, _)| f64::from(*n)).sum::<f64>() == 0.
    {
        return None;
    }
    Some(terms)
}

fn color_channel(value: &str) -> bool {
    number(value).is_some()
        || value.strip_suffix('%').and_then(number).is_some()
        || value
            .strip_suffix("deg")
            .or_else(|| value.strip_suffix("rad"))
            .or_else(|| value.strip_suffix("grad"))
            .or_else(|| value.strip_suffix("turn"))
            .and_then(number)
            .is_some()
}

fn color_function(value: &str) -> bool {
    let Some((func, rest)) = value.split_once('(') else {
        return false;
    };
    let Some(body) = rest.strip_suffix(')') else {
        return false;
    };
    if !matches!(func, "rgb" | "rgba" | "hsl" | "hsla") {
        return false;
    }
    let body = body.trim_matches(space);
    if body.is_empty() {
        return false;
    }
    if body.contains(',') {
        let Some(parts) = split(body, |c| c == ',') else {
            return false;
        };
        matches!(parts.len(), 3 | 4) && parts.iter().all(|p| color_channel(p))
    } else {
        let (channels, alpha) = match body.split_once('/') {
            Some((c, a)) => (words(c), Some(a.trim_matches(space))),
            None => (words(body), None),
        };
        channels.len() == 3
            && channels.iter().all(|p| color_channel(p))
            && alpha.is_none_or(color_channel)
    }
}

fn color(value: &str) -> bool {
    matches!(value, "transparent" | "currentcolor")
        || cssparser::color::parse_named_color(value).is_ok()
        || value.strip_prefix('#').is_some_and(|hex| {
            matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|n| n.is_ascii_hexdigit())
        })
        || color_function(value)
}

fn border_width(value: &str) -> Option<&str> {
    match value {
        "thin" => Some("1px"),
        "medium" => Some("3px"),
        "thick" => Some("5px"),
        _ => dimension(value)
            .filter(|(n, unit)| *unit == "px" && *n >= 0. && n.fract() == 0.)
            .map(|_| value),
    }
}

fn border(value: &str) -> Option<(&str, &str)> {
    let (mut width, mut style, mut paint) = (None, None, None);
    let words = words(value);
    if words.is_empty() {
        return None;
    }
    for word in words {
        if let Some(w) = border_width(word).filter(|_| width.is_none()) {
            width = Some(w);
        } else if one_of(word, BORDER_STYLES) && style.is_none() {
            style = Some(word);
        } else if color(word) && paint.is_none() {
            paint = Some(word);
        } else {
            return None;
        }
    }
    Some((width.unwrap_or("3px"), style.unwrap_or("none")))
}

fn sides<'a>(values: &[&'a str]) -> Option<[&'a str; 4]> {
    Some(match *values {
        [a] => [a; 4],
        [a, b] => [a, b, a, b],
        [a, b, c] => [a, b, c, b],
        [a, b, c, d] => [a, b, c, d],
        _ => return None,
    })
}

fn side_name(property: &str, side: &str) -> String {
    match property {
        "inset" => side.into(),
        "border-style" | "border-width" | "border-color" => {
            format!("border-{side}-{}", &property[7..])
        }
        _ => format!("{property}-{side}"),
    }
}

pub fn physical(name: &str, writing: exact_layout::Writing) -> Option<String> {
    use exact_layout::{Direction, WritingMode};
    let rtl = writing.direction == Direction::Rtl;
    let (inline_start, inline_end, block_start, block_end) = match writing.mode {
        WritingMode::HorizontalTb => (
            if rtl { "right" } else { "left" },
            if rtl { "left" } else { "right" },
            "top",
            "bottom",
        ),
        WritingMode::VerticalRl | WritingMode::SidewaysRl => (
            if rtl { "bottom" } else { "top" },
            if rtl { "top" } else { "bottom" },
            "right",
            "left",
        ),
        WritingMode::VerticalLr => (
            if rtl { "bottom" } else { "top" },
            if rtl { "top" } else { "bottom" },
            "left",
            "right",
        ),
        WritingMode::SidewaysLr => (
            if rtl { "top" } else { "bottom" },
            if rtl { "bottom" } else { "top" },
            "left",
            "right",
        ),
    };
    for (logical, physical) in [
        ("block-start", block_start),
        ("block-end", block_end),
        ("inline-start", inline_start),
        ("inline-end", inline_end),
    ] {
        for property in ["margin", "padding", "inset"] {
            if name == format!("{property}-{logical}") {
                return Some(side_name(property, physical));
            }
        }
        for kind in ["width", "style", "color"] {
            if name == format!("border-{logical}-{kind}") {
                return Some(format!("border-{physical}-{kind}"));
            }
        }
    }
    let vertical = writing.mode.is_vertical();
    let (inline_dim, block_dim) = if vertical {
        ("height", "width")
    } else {
        ("width", "height")
    };
    let (prefix, physical) = match name {
        "inline-size" => ("", inline_dim),
        "min-inline-size" => ("min-", inline_dim),
        "max-inline-size" => ("max-", inline_dim),
        "block-size" => ("", block_dim),
        "min-block-size" => ("min-", block_dim),
        "max-block-size" => ("max-", block_dim),
        _ => return None,
    };
    Some(format!("{prefix}{physical}"))
}

fn grid_placement(name: &str) -> bool {
    matches!(
        name,
        "grid-area"
            | "grid-column"
            | "grid-row"
            | "grid-column-start"
            | "grid-column-end"
            | "grid-row-start"
            | "grid-row-end"
    )
}

fn grid_line(value: &str) -> bool {
    let max = exact_layout_grid::MAX_GRID_TRACKS as u32;
    let parts = words(value);
    match parts.as_slice() {
        ["auto"] => true,
        [w] => {
            valid_grid_ident(w)
                || w.parse::<i32>()
                    .is_ok_and(|n| (1..=max).contains(&n.unsigned_abs()))
        }
        ["span", a] | [a, "span"] => {
            valid_grid_ident(a) || a.parse::<u32>().is_ok_and(|n| (1..=max).contains(&n))
        }
        ["span", a, b] | [a, b, "span"] => {
            (a.parse::<u32>().is_ok_and(|n| (1..=max).contains(&n)) && valid_grid_ident(b))
                || (valid_grid_ident(a) && b.parse::<u32>().is_ok_and(|n| (1..=max).contains(&n)))
        }
        [a, b] => {
            (a.parse::<i32>()
                .is_ok_and(|n| (1..=max).contains(&n.unsigned_abs()))
                && valid_grid_ident(b))
                || (valid_grid_ident(a)
                    && b.parse::<i32>()
                        .is_ok_and(|n| (1..=max).contains(&n.unsigned_abs())))
        }
        _ => false,
    }
}

pub fn parse_grid_template_areas(value: &str) -> Option<Vec<String>> {
    if value == "none" {
        return Some(Vec::new());
    }
    let mut rows = Vec::new();
    let mut rest = value.trim_matches(space);
    while !rest.is_empty() {
        let quote = rest.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let tail = &rest[1..];
        let end = tail.find(quote)?;
        rows.push(tail[..end].to_owned());
        rest = tail[end + 1..].trim_matches(space);
    }
    if rows.is_empty() {
        return None;
    }
    let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
    exact_layout_grid::GridLineNames::from_areas(&refs).ok()?;
    Some(rows)
}

fn font_family(value: &str) -> bool {
    value.split(',').all(|item| {
        matches!(
            item.trim_matches(space),
            "ahem" | "'ahem'" | "\"ahem\"" | "serif" | "sans-serif" | "monospace"
        )
    })
}

pub fn ahem_family(value: &str) -> bool {
    value
        .split(',')
        .next()
        .unwrap()
        .trim_matches(space)
        .trim_matches(['\'', '"'])
        .eq_ignore_ascii_case("ahem")
}

fn font_parts(value: &str) -> Option<Declarations> {
    static FONT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:(normal|bold|400|700)[ \t\r\n\x0c]+)?([^/ \t\r\n\x0c]+)(?:[ \t\r\n\x0c]*/[ \t\r\n\x0c]*([^ \t\r\n\x0c]+))?[ \t\r\n\x0c]+(.+)$").unwrap()
    });
    let font = FONT.captures(value)?;
    let part = |i, default| font.get(i).map_or(default, |m| m.as_str());
    Some(vec![
        ("font-size".into(), font[2].into()),
        ("line-height".into(), part(3, "normal").into()),
        ("font-family".into(), font[4].into()),
        ("font-weight".into(), part(1, "normal").into()),
    ])
}

// Grid line and area names are custom identifiers, including inside repeat().
fn canonical_value(name: &str, value: &str) -> String {
    match name {
        "grid-template-areas" if !value.eq_ignore_ascii_case("none") => value.to_owned(),
        "grid" | "grid-template" | "grid-template-rows" | "grid-template-columns" => {
            let mut names = false;
            value
                .chars()
                .map(|c| {
                    match c {
                        '[' => names = true,
                        ']' => names = false,
                        _ => (),
                    }
                    if names {
                        c
                    } else {
                        c.to_ascii_lowercase()
                    }
                })
                .collect()
        }
        _ if grid_placement(name) => value
            .split('/')
            .map(|edge| {
                edge.split_ascii_whitespace()
                    .map(|word| {
                        if word.eq_ignore_ascii_case("span") {
                            "span"
                        } else if word.eq_ignore_ascii_case("auto") {
                            "auto"
                        } else {
                            word
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join(" / "),
        _ => value.to_ascii_lowercase(),
    }
}

pub fn expand_static(name: &str, value: &str) -> Result<Declarations, String> {
    if grid_placement(name) {
        // A bare span invalidates the entire declaration before the cascade.
        // An unresolved substitution on another edge still needs validation.
        let mut edges = value.split('/').map(|edge| edge.trim_matches(space));
        let bare = |edge: &str| edge.eq_ignore_ascii_case("span");
        if edges.clone().any(bare)
            && edges.all(|edge| bare(edge) || grid_line(&edge.to_ascii_lowercase()))
        {
            return Ok(Vec::new());
        }
    }
    let dimension = name
        .strip_prefix("min-")
        .or_else(|| name.strip_prefix("max-"))
        .unwrap_or(name);
    if matches!(dimension, "width" | "height" | "inline-size" | "block-size") {
        // Chromium drops the unsupported fallback before the cascade, even
        // when it is important. Scripted assignments have separate validation.
        if value.eq_ignore_ascii_case("-moz-available") {
            return Ok(Vec::new());
        }
        if value.eq_ignore_ascii_case("-webkit-fill-available") {
            return expand(name, "stretch");
        }
    }
    expand(name, value)
}

pub fn expand(name: &str, value: &str) -> Result<Declarations, String> {
    let name = match name.strip_prefix("-webkit-") {
        Some(
            alias @ ("align-content" | "align-items" | "align-self" | "justify-content" | "flex"
            | "flex-basis" | "flex-direction" | "flex-flow" | "flex-grow" | "flex-shrink"
            | "flex-wrap" | "order" | "box-sizing"),
        ) => alias,
        _ => name,
    };
    let bad = || format!("value {name}");
    if value.is_empty() || value.contains("/*") || value.contains('\\') {
        return Err(bad());
    }
    let value = canonical_value(name, value);
    let value = match (name, value.as_str()) {
        ("display", "-webkit-flex") => "flex",
        ("display", "-webkit-inline-flex") => "inline-flex",
        _ => value.as_str(),
    };
    let mut out = Vec::new();
    let mut put = |key: &str, value: &str| out.push((key.to_owned(), value.to_owned()));
    let seq = words(value);
    match name {
        "margin" | "padding" | "inset" | "border-width" | "border-style" | "border-color" => {
            for (side, value) in SIDES.into_iter().zip(sides(&seq).ok_or_else(bad)?) {
                put(&side_name(name, side), value);
            }
        }
        "margin-block" | "margin-inline" | "padding-block" | "padding-inline" | "inset-block"
        | "inset-inline" => {
            let (a, b) = pair(&seq).ok_or_else(bad)?;
            put(&format!("{name}-start"), a);
            put(&format!("{name}-end"), b);
        }
        "border-block-start" | "border-block-end" | "border-inline-start" | "border-inline-end" => {
            let (width, style) = border(value).ok_or_else(bad)?;
            put(&format!("{name}-width"), width);
            put(&format!("{name}-style"), style);
        }
        "border-block" | "border-inline" => {
            let (width, style) = border(value).ok_or_else(bad)?;
            for edge in ["start", "end"] {
                put(&format!("{name}-{edge}-width"), width);
                put(&format!("{name}-{edge}-style"), style);
            }
        }
        "border-block-width"
        | "border-inline-width"
        | "border-block-style"
        | "border-inline-style"
        | "border-block-color"
        | "border-inline-color" => {
            let (prefix, kind) = name.rsplit_once('-').unwrap();
            let (a, b) = pair(&seq).ok_or_else(bad)?;
            put(&format!("{prefix}-start-{kind}"), a);
            put(&format!("{prefix}-end-{kind}"), b);
        }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let (width, style) = border(value).ok_or_else(bad)?;
            let specific = [name.strip_prefix("border-").unwrap_or_default()];
            let all = if specific[0].is_empty() {
                &SIDES[..]
            } else {
                &specific[..]
            };
            for side in all {
                put(&format!("border-{side}-width"), width);
                put(&format!("border-{side}-style"), style);
            }
        }
        "font" => out = font_parts(value).ok_or_else(bad)?,
        "flex-flow" => {
            let mut direction = None;
            let mut wrap = None;
            for word in seq {
                if one_of(word, "row row-reverse column column-reverse") && direction.is_none() {
                    direction = Some(word);
                } else if one_of(word, "wrap nowrap wrap-reverse") && wrap.is_none() {
                    wrap = Some(word);
                } else {
                    return Err(bad());
                }
            }
            if direction.is_none() && wrap.is_none() {
                return Err(bad());
            }
            put("flex-direction", direction.unwrap_or("row"));
            put("flex-wrap", wrap.unwrap_or("nowrap"));
        }
        "flex" => {
            let (grow, shrink, basis) = match seq.as_slice() {
                ["none"] => ("0", "0", "auto"),
                ["auto"] => ("1", "1", "auto"),
                ["initial"] => ("0", "1", "auto"),
                [g] if number(g).is_some() => (*g, "1", "0%"),
                [b] => ("1", "1", *b),
                [g, s] if number(s).is_some() => (*g, *s, "0%"),
                [g, b] => (*g, "1", *b),
                [g, s, b] => (*g, *s, *b),
                _ => return Err(bad()),
            };
            put("flex-grow", grow);
            put("flex-shrink", shrink);
            put("flex-basis", basis);
        }
        "gap" | "grid-gap" | "overflow" => {
            let (a, b) = pair(&seq).ok_or_else(bad)?;
            let (first, second) = if name == "overflow" {
                ("overflow-x", "overflow-y")
            } else {
                ("row-gap", "column-gap")
            };
            put(first, a);
            put(second, b);
        }
        "grid-column" | "grid-row" | "grid-area" => {
            let parts = split(value, |c| c == '/').ok_or_else(bad)?;
            let locations: &[&str] = match name {
                "grid-column" => &["grid-column-start", "grid-column-end"],
                "grid-row" => &["grid-row-start", "grid-row-end"],
                _ => &[
                    "grid-row-start",
                    "grid-column-start",
                    "grid-row-end",
                    "grid-column-end",
                ],
            };
            if parts.len() > locations.len() || parts.iter().any(|part| !grid_line(part)) {
                return Err(bad());
            }
            if name == "grid-area" {
                let row_start = parts[0];
                let col_start = parts.get(1).copied().unwrap_or_else(|| {
                    if valid_grid_ident(row_start) {
                        row_start
                    } else {
                        "auto"
                    }
                });
                let row_end = parts.get(2).copied().unwrap_or_else(|| {
                    if valid_grid_ident(row_start) {
                        row_start
                    } else {
                        "auto"
                    }
                });
                let col_end = parts.get(3).copied().unwrap_or_else(|| {
                    if valid_grid_ident(col_start) {
                        col_start
                    } else {
                        "auto"
                    }
                });
                put("grid-row-start", row_start);
                put("grid-column-start", col_start);
                put("grid-row-end", row_end);
                put("grid-column-end", col_end);
            } else {
                let start = parts[0];
                let end = parts.get(1).copied().unwrap_or_else(|| {
                    if valid_grid_ident(start) {
                        start
                    } else {
                        "auto"
                    }
                });
                put(locations[0], start);
                put(locations[1], end);
            }
        }
        "grid-template" | "grid" => {
            let parts = split(value, |c| c == '/').ok_or_else(bad)?;
            let (rows, columns) = match parts.as_slice() {
                ["none"] => ("none", "none"),
                [rows, columns] => (*rows, *columns),
                _ => return Err(bad()),
            };
            put("grid-template-rows", rows);
            put("grid-template-columns", columns);
            put("grid-template-areas", "none");
            if name == "grid" {
                put("grid-auto-flow", "row");
                put("grid-auto-columns", "auto");
                put("grid-auto-rows", "auto");
            }
        }
        "place-items" | "place-self" | "place-content" => {
            let suffix = &name[6..];
            let (align, justify) = if validate(&format!("align-{suffix}"), value).is_ok() {
                (
                    value,
                    if value == "baseline" && suffix == "content" {
                        "start"
                    } else {
                        value
                    },
                )
            } else {
                pair(&seq).ok_or_else(bad)?
            };
            put(&format!("align-{suffix}"), align);
            put(&format!("justify-{suffix}"), justify);
        }
        "grid-row-gap" => put("row-gap", value),
        "grid-column-gap" => put("column-gap", value),
        _ => put(name, value),
    }
    for (name, value) in &mut out {
        let physical_name =
            physical(name, exact_layout::Writing::default()).unwrap_or_else(|| name.clone());
        validate(&physical_name, value).map_err(|e| {
            if name == &physical_name {
                e
            } else {
                format!("value {name}")
            }
        })?;
        if physical_name.starts_with("border-") && physical_name.ends_with("-width") {
            *value = border_width(value).unwrap().into();
        }
    }
    Ok(out)
}

fn pair<'a>(words: &[&'a str]) -> Option<(&'a str, &'a str)> {
    match *words {
        [a] => Some((a, a)),
        [a, b] => Some((a, b)),
        _ => None,
    }
}

const ALIGN: &str = "start end center flex-start flex-end";
fn alignment(value: &str, position: &str, keywords: &str) -> bool {
    let normalized = value.strip_prefix("first ").filter(|v| *v == "baseline");
    let value = normalized.unwrap_or(value);
    if value == "last baseline" {
        return one_of("baseline", keywords);
    }
    let prefixed = value
        .strip_prefix("safe ")
        .or_else(|| value.strip_prefix("unsafe "));
    let positional = |value| one_of(value, ALIGN) || one_of(value, position);
    match prefixed {
        Some(value) => positional(value),
        None => positional(value) || one_of(value, "normal stretch") || one_of(value, keywords),
    }
}
const DISTRIBUTE: &str = "space-around space-evenly space-between";
pub fn margin_trim(value: &str) -> Result<Option<exact_layout_block::BlockMarginTrim>, String> {
    use exact_layout_block::BlockMarginTrim::*;
    match words(value).as_slice() {
        ["none"] => Ok(None),
        ["block-start"] => Ok(Some(Start)),
        ["block-end"] => Ok(Some(End)),
        ["block"] | ["block-start", "block-end"] | ["block-end", "block-start"] => Ok(Some(Both)),
        _ => Err("value margin-trim".into()),
    }
}

pub fn writing_mode(value: &str) -> Option<exact_layout::WritingMode> {
    use exact_layout::WritingMode;
    Some(match value {
        "horizontal-tb" => WritingMode::HorizontalTb,
        "vertical-lr" => WritingMode::VerticalLr,
        "vertical-rl" => WritingMode::VerticalRl,
        _ => return None,
    })
}

fn validate(name: &str, value: &str) -> Result<(), String> {
    let words = words(value);
    let valid = match name {
        "display" => one_of(
            value,
            "none block flow-root inline inline-block flex inline-flex grid inline-grid table contents",
        ),
        "position" => one_of(value, "static relative absolute fixed sticky"),
        "writing-mode" => {
            if writing_mode(value).is_none() {
                return Err("writing mode".into());
            }
            true
        }
        "margin-trim" => margin_trim(value).is_ok(),
        "box-sizing" => one_of(value, "border-box content-box"),
        "border-spacing" => {
            (1..=2).contains(&words.len())
                && words.iter().all(|s| dimension(s).is_some_and(|(v, unit)| v >= 0. && unit != "%"))
        }
        "direction" => one_of(value, "ltr rtl"),
        "float" => one_of(value, "none left right inline-start inline-end"),
        "clear" => one_of(value, "none left right both inline-start inline-end"),
        "width" | "height" | "min-width" | "min-height" => {
            length(value, true, false)
                || one_of(value, "min-content max-content fit-content stretch")
        }
        "flex-basis" => {
            length(value, true, false) || one_of(value, "min-content max-content fit-content")
        }
        "max-width" | "max-height" => {
            value == "none"
                || length(value, false, false)
                || one_of(value, "min-content max-content fit-content stretch")
        }
        "top" | "right" | "bottom" | "left" => length(value, true, true),
        "aspect-ratio" => {
            // `auto` alone, or a ratio with an optional `auto` before it.
            let ratio = value.strip_prefix("auto ").unwrap_or(value);
            value == "auto"
                || ratio.split_once('/').map_or_else(
                    || number(ratio).is_some_and(|n| n > 0.),
                    |(a, b)| {
                        [a, b]
                            .into_iter()
                            .all(|v| number(v.trim_matches(space)).is_some_and(|n| n > 0.))
                    },
                )
        }
        "flex-direction" => one_of(value, "row row-reverse column column-reverse"),
        "flex-wrap" => one_of(value, "nowrap wrap wrap-reverse"),
        "flex-grow" | "flex-shrink" => number(value).is_some_and(|n| n >= 0.),
        "order" => value.parse::<i32>().is_ok(),
        "justify-content" => alignment(value, "left right", DISTRIBUTE),
        "align-content" => alignment(
            value,
            "",
            "space-around space-evenly space-between baseline",
        ),
        "align-items" => alignment(value, "self-start self-end", "baseline"),
        "align-self" => alignment(value, "self-start self-end", "auto baseline"),
        "justify-items" => alignment(value, "self-start self-end left right", "baseline"),
        "justify-self" => alignment(value, "self-start self-end left right", "auto baseline"),
        "grid-template-rows" | "grid-template-columns" => tracks(value, true),
        "grid-template-areas" => parse_grid_template_areas(value).is_some(),
        "grid-row-start" | "grid-row-end" | "grid-column-start" | "grid-column-end" => {
            grid_line(value)
        }
        "grid-auto-flow" => matches!(
            words.as_slice(),
            ["row"]
                | ["column"]
                | ["dense"]
                | ["row", "dense"]
                | ["column", "dense"]
                | ["dense", "row"]
                | ["dense", "column"]
        ),
        "grid-auto-rows" | "grid-auto-columns" => words.iter().all(|track| single_track(track)),
        "row-gap" | "column-gap" => value == "normal" || length(value, false, false),
        "overflow-x" | "overflow-y" => one_of(value, "visible hidden clip auto scroll"),
        "scrollbar-gutter" => matches!(
            words.as_slice(),
            ["auto" | "stable"] | ["stable", "both-edges"] | ["both-edges", "stable"]
        ),
        "scrollbar-width" => one_of(value, "auto thin none"),
        "z-index" => value == "auto" || value.parse::<i32>().is_ok(),
        "font-family" => font_family(value),
        "font-weight" => one_of(value, "normal bold 400 700"),
        "font-size" => dim(value, false),
        "line-height" => {
            value == "normal" || number(value).is_some_and(|n| n >= 0.) || dim(value, false)
        }
        "white-space" => one_of(value, "normal nowrap pre pre-wrap pre-line break-spaces"),
        "unicode-bidi" => one_of(
            value,
            "normal embed isolate bidi-override isolate-override plaintext",
        ),
        "overflow-wrap" => one_of(value, "normal anywhere break-word"),
        "text-align" => one_of(value, "start end left right center justify"),
        "text-orientation" => one_of(value, "mixed sideways"),
        "caption-side" => one_of(value, "top bottom"),
        "vertical-align" => one_of(value, "baseline top bottom"),
        "background" | "background-color" | "color" => color(value),
        "content" => matches!(value, "''" | "\"\"" | "none" | "normal"),
        "outline" => border(value).is_some(),
        "outline-offset" => dim(value, true),
        _ if SIDES.iter().any(|side| name == format!("margin-{side}")) => length(value, true, true),
        _ if SIDES.iter().any(|side| name == format!("padding-{side}")) => {
            length(value, false, false)
        }
        _ if SIDES
            .iter()
            .any(|side| name == format!("border-{side}-width")) =>
        {
            border_width(value).is_some()
        }
        _ if SIDES
            .iter()
            .any(|side| name == format!("border-{side}-style")) =>
        {
            one_of(value, BORDER_STYLES)
        }
        _ if SIDES
            .iter()
            .any(|side| name == format!("border-{side}-color")) =>
        {
            color(value)
        }
        _ => return Err(format!("property {name}")),
    };
    if valid && !words.is_empty() {
        Ok(())
    } else {
        Err(format!("value {name}"))
    }
}

fn track_function<'a>(value: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    let body = value
        .strip_prefix(name)?
        .strip_prefix('(')?
        .strip_suffix(')')?;
    match split(body, |c| c == ',')?.as_slice() {
        [a, b] => Some((a, b)),
        _ => None,
    }
}

fn track_breadth(value: &str, flex: bool) -> bool {
    one_of(value, "auto min-content max-content")
        || length(value, false, false)
        || (flex
            && value
                .strip_suffix("fr")
                .and_then(number)
                .is_some_and(|n| n >= 0.))
}

fn single_track(value: &str) -> bool {
    if let Some((min, max)) = track_function(value, "minmax") {
        track_breadth(min, false) && track_breadth(max, true)
    } else if let Some(inner) = value
        .strip_prefix("fit-content(")
        .and_then(|s| s.strip_suffix(')'))
    {
        length(inner.trim_matches(space), false, false)
    } else {
        track_breadth(value, true)
    }
}

fn fixed_track(value: &str) -> bool {
    if let Some((min, max)) = track_function(value, "minmax") {
        length(min, false, false) || length(max, false, false)
    } else {
        length(value, false, false)
    }
}

fn tracks(value: &str, explicit: bool) -> bool {
    if value == "none" {
        return explicit;
    }
    let stripped;
    let value = if explicit && value.contains(['[', ']']) {
        let Ok((sizes, _)) = exact_layout_grid::GridLineNames::split_repeated_template(value, 1)
        else {
            return false;
        };
        stripped = sizes;
        &stripped
    } else {
        value
    };
    let tracks = words(value);
    let mut auto_repeats = 0;
    let valid = !tracks.is_empty()
        && tracks.iter().all(|track| {
            if let Some((count, list)) = track_function(track, "repeat") {
                if !explicit {
                    return false;
                }
                let count = count.trim_matches(space);
                let list = words(list);
                if list.is_empty() || !list.iter().all(|track| single_track(track)) {
                    return false;
                }
                if matches!(count, "auto-fill" | "auto-fit") {
                    auto_repeats += 1;
                    return list.iter().all(|track| fixed_track(track));
                }
                count
                    .parse::<usize>()
                    .is_ok_and(|n| n > 0 && n <= exact_layout_grid::MAX_GRID_TRACKS)
            } else {
                single_track(track)
            }
        });
    valid
        && match auto_repeats {
            0 => true,
            1 => tracks.iter().all(|track| {
                track_function(track, "repeat").map_or_else(
                    || fixed_track(track),
                    |(_, list)| words(list).iter().all(|track| fixed_track(track)),
                )
            }),
            _ => false,
        }
}

#[derive(Clone, Copy)]
pub struct Units {
    pub em: f32,
    pub rem: f32,
    pub ahem: bool,
}

pub fn viewport_unit_px(unit: &str) -> Option<f32> {
    let [width, height] = crate::VIEWPORT;
    Some(match unit {
        "px" => 1.,
        "vw" => width / 100.,
        "vh" => height / 100.,
        "vmin" => width.min(height) / 100.,
        "vmax" => width.max(height) / 100.,
        _ => return None,
    })
}

impl Units {
    pub fn border_spacing(self, value: &str) -> Result<[f32; 2], String> {
        let words = words(value);
        let resolve = |s| -> Result<f32, String> {
            let (n, unit) = dimension(s).ok_or("border-spacing")?;
            let px = self.px(n, unit)?;
            if px.fract() != 0. {
                return Err("border-spacing".into());
            }
            Ok(px)
        };
        let across = resolve(words[0])?;
        let down = words
            .get(1)
            .map(|s| resolve(s))
            .transpose()?
            .unwrap_or(across);
        Ok([across, down])
    }

    fn scale(self, unit: &str) -> Result<f32, String> {
        Ok(match unit {
            "em" => self.em,
            "rem" => self.rem,
            "ch" if self.ahem => self.em,
            "ex" if self.ahem => self.em * 0.8,
            "ch" | "ex" => return Err("font".into()),
            _ => viewport_unit_px(unit).ok_or_else(|| format!("unit {unit}"))?,
        })
    }

    pub fn px(self, n: f32, unit: &str) -> Result<f32, String> {
        bounded(n * self.scale(unit)?)
    }

    pub fn translate(self, value: &str) -> Result<String, String> {
        self.translate_length(value, false)
    }

    pub fn translate_length(self, value: &str, signed: bool) -> Result<String, String> {
        if let Some(terms) = calc_terms(value) {
            // Terms cancel in f64 and narrow once, as the browser's
            // calculation does not lose a fraction to a large cancelled term.
            let (mut px, mut percentage) = (0f64, 0f64);
            for (n, unit) in terms {
                if unit == "%" {
                    percentage += f64::from(n);
                } else {
                    self.px(n, unit)?;
                    px += f64::from(n) * f64::from(self.scale(unit)?);
                }
            }
            let (px, percentage) = (bounded(px as f32)?, bounded(percentage as f32)?);
            if !signed && (px < 0. || percentage < 0.) {
                return Err("calc range".into());
            }
            return Ok(if percentage == 0. {
                format!("{px}px")
            } else {
                format!("calc({px}px + {percentage}%)")
            });
        }
        if let Some((n, unit)) = dimension(value) {
            return if unit == "%" {
                Ok(format!("{n}%"))
            } else {
                Ok(format!("{}px", self.px(n, unit)?))
            };
        }
        Ok(value.into())
    }

    pub fn tracks(self, value: &str) -> Result<String, String> {
        if value.contains('[') {
            let mut out = Vec::new();
            let mut rest = value.trim_matches(space);
            while let Some(first) = rest.chars().next() {
                if first == '[' {
                    let end = rest.find(']').ok_or_else(|| "grid-line".to_owned())?;
                    out.push(rest[..=end].to_owned());
                    rest = rest[end + 1..].trim_start_matches(space);
                    continue;
                }
                let mut parens = 0usize;
                let mut end = rest.len();
                for (at, ch) in rest.char_indices() {
                    match ch {
                        '(' => parens += 1,
                        ')' => {
                            parens = parens
                                .checked_sub(1)
                                .ok_or_else(|| "grid-line".to_owned())?
                        }
                        '[' if parens == 0 => {
                            end = at;
                            break;
                        }
                        c if parens == 0 && space(c) => {
                            end = at;
                            break;
                        }
                        _ => (),
                    }
                }
                let token = &rest[..end];
                out.push(self.track_token(token)?);
                rest = rest[end..].trim_start_matches(space);
            }
            return Ok(out.join(" "));
        }
        let mut out = Vec::new();
        for track in words(value) {
            out.push(self.track_token(track)?);
        }
        Ok(out.join(" "))
    }

    fn track_token(self, track: &str) -> Result<String, String> {
        if let Some((min, max)) = track_function(track, "minmax") {
            Ok(format!(
                "minmax({}, {})",
                self.translate(min)?,
                self.translate(max)?
            ))
        } else if let Some(inner) = track
            .strip_prefix("fit-content(")
            .and_then(|s| s.strip_suffix(')'))
        {
            Ok(format!(
                "fit-content({})",
                self.translate(inner.trim_matches(space))?
            ))
        } else if let Some((count, list)) = track_function(track, "repeat") {
            Ok(format!("repeat({count}, {})", self.tracks(list)?))
        } else {
            self.translate(track)
        }
    }
}

fn bounded(pixels: f32) -> Result<f32, String> {
    if pixels.is_finite() && pixels.abs() <= 1_000_000. {
        Ok(pixels)
    } else {
        Err("length out of range".into())
    }
}

pub fn font_size(value: &str, units: Units) -> Result<f32, String> {
    let (n, unit) = dimension(value).unwrap();
    if unit == "%" {
        bounded(units.em * (n / 100.))
    } else {
        units.px(n, unit)
    }
}

#[derive(Clone, Copy, Default)]
pub enum LineHeight {
    #[default]
    Normal,
    Factor(f32),
    Px(f32),
}
impl LineHeight {
    pub fn compute(value: &str, units: Units) -> Result<Self, String> {
        if value == "normal" {
            return Ok(Self::Normal);
        }
        if let Some(n) = number(value) {
            return Ok(Self::Factor(n));
        }
        font_size(value, units).map(Self::Px)
    }
    pub fn css(self, size: f32) -> Result<String, String> {
        match self {
            Self::Normal => Ok("normal".into()),
            Self::Factor(n) => {
                bounded(n * size)?;
                Ok(n.to_string())
            }
            Self::Px(n) => Ok(format!("{}px", bounded(n)?)),
        }
    }
}

pub fn parse_grid_alignment(value: &str) -> Result<exact_layout::GridAlignment, String> {
    use exact_layout::{AlignSelf, GridAlignment};
    let safe = value.starts_with("safe ");
    let value = value
        .strip_prefix("safe ")
        .or_else(|| value.strip_prefix("unsafe "))
        .unwrap_or(value);
    let align = match value {
        "self-start" => return Ok(GridAlignment::SelfStart { safe }),
        "self-end" => return Ok(GridAlignment::SelfEnd { safe }),
        "left" => return Ok(GridAlignment::Left { safe }),
        "right" => return Ok(GridAlignment::Right { safe }),
        "auto" => AlignSelf::Auto,
        "normal" => AlignSelf::Normal,
        "stretch" => AlignSelf::Stretch,
        "start" => AlignSelf::Start,
        "end" => AlignSelf::End,
        "flex-start" => AlignSelf::FlexStart,
        "flex-end" => AlignSelf::FlexEnd,
        "center" => AlignSelf::Center,
        "baseline" | "first baseline" => AlignSelf::Baseline,
        "last baseline" => AlignSelf::LastBaseline,
        _ => return Err("style adapter alignment-keyword".into()),
    };
    Ok(if safe {
        GridAlignment::Safe(align)
    } else {
        GridAlignment::Standard(align)
    })
}

pub fn parse_track_list(
    value: &str,
    calc: &mut exact_layout::CalcTable,
    mut auto_repeat: Option<&mut Option<exact_layout::GridAutoRepeat>>,
) -> Result<Vec<exact_layout::GridTrackSize>, String> {
    use exact_layout::{GridAutoRepeat, GridTrackSize, LengthValue};
    let value = value.trim();
    if value == "none" {
        return Ok(Vec::new());
    }
    let parse_len = |s: &str, calc: &mut exact_layout::CalcTable| -> Result<LengthValue, String> {
        let s = s.trim();
        if s == "auto" {
            Ok(LengthValue::Auto)
        } else if let Some(p) = s.strip_suffix('%') {
            Ok(LengthValue::AuthoredPercent(
                p.parse().map_err(|_| "style adapter length".to_owned())?,
            ))
        } else if let Ok(px) = s.trim_end_matches("px").parse::<f32>() {
            Ok(LengthValue::Px(px))
        } else {
            let dummy = crate::parity::compute(&format!("width:{s};"), None, calc)
                .map_err(|e| format!("style adapter {e}"))?;
            Ok(dummy.style.size[0])
        }
    };
    fn parse_track(
        w: &str,
        calc: &mut exact_layout::CalcTable,
        parse_len: &impl Fn(&str, &mut exact_layout::CalcTable) -> Result<LengthValue, String>,
    ) -> Result<GridTrackSize, String> {
        Ok(match w {
            "auto" => GridTrackSize::Auto,
            "min-content" => GridTrackSize::MinContent,
            "max-content" => GridTrackSize::MaxContent,
            _ if w.starts_with("fit-content(") && w.ends_with(')') => {
                GridTrackSize::FitContent(parse_len(&w[12..w.len() - 1], calc)?)
            }
            _ if w.starts_with("minmax(") && w.ends_with(')') => {
                let inner = &w[7..w.len() - 1];
                let mut depth = 0usize;
                let mut split = None;
                for (i, ch) in inner.char_indices() {
                    match ch {
                        '(' => depth += 1,
                        ')' => depth = depth.saturating_sub(1),
                        ',' if depth == 0 => {
                            split = Some(i);
                            break;
                        }
                        _ => (),
                    }
                }
                let i = split.ok_or_else(|| "style adapter grid-track".to_owned())?;
                GridTrackSize::MinMax(Box::new((
                    parse_track(inner[..i].trim(), calc, parse_len)?,
                    parse_track(inner[i + 1..].trim(), calc, parse_len)?,
                )))
            }
            _ if w.ends_with("fr") => GridTrackSize::Fr(
                w.trim_end_matches("fr")
                    .parse::<f32>()
                    .map_err(|_| "style adapter grid-track".to_owned())?,
            ),
            _ => GridTrackSize::Length(parse_len(w, calc)?),
        })
    }
    let mut out = Vec::new();
    for word in words(value) {
        if let Some(body) = word
            .strip_prefix("repeat(")
            .and_then(|s| s.strip_suffix(')'))
        {
            let (count, list) = body
                .split_once(',')
                .ok_or_else(|| "style adapter grid-auto-repeat".to_owned())?;
            let repeated = parse_track_list(list.trim(), calc, None)?;
            let count = count.trim();
            if matches!(count, "auto-fill" | "auto-fit") {
                let slot = auto_repeat
                    .as_deref_mut()
                    .ok_or_else(|| "style adapter grid-auto-repeat".to_owned())?;
                if slot.is_some() || repeated.is_empty() {
                    return Err("style adapter grid-auto-repeat".into());
                }
                *slot = Some(GridAutoRepeat {
                    at: out.len(),
                    tracks: repeated,
                    fit: count == "auto-fit",
                });
                continue;
            }
            let count = count
                .parse::<usize>()
                .map_err(|_| "style adapter grid-auto-repeat".to_owned())?;
            if repeated.len().saturating_mul(count) > exact_layout_grid::MAX_GRID_TRACKS - out.len()
            {
                return Err("style adapter grid-track-limit".into());
            }
            for _ in 0..count {
                out.extend_from_slice(&repeated);
            }
        } else {
            if out.len() == exact_layout_grid::MAX_GRID_TRACKS {
                return Err("style adapter grid-track-limit".into());
            }
            out.push(parse_track(word, calc, &parse_len)?);
        }
    }
    Ok(out)
}
