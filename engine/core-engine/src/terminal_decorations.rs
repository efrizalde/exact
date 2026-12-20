//! A field's decoration spans resolved for the companion
//! (LLP 1114.007): the carried `decorations` record (named
//! JSON, written by the columns link) against the compiler's
//! `decorationStyles` table. Fork slice (koko-windows-host):
//! the shared painter paints these in the field.

use alloc::{format, string::String, vec::Vec};

/// One `TextDecorationSpan` with its named style resolved to
/// paint: UTF-16 offsets into the field's value, colours as
/// `0xRRGGBBAA` light/dark pairs, so the painter picks the side
/// of `light-dark()` the field's own scheme resolves to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecorationSpan {
    pub start: u32,
    pub end: u32,
    pub color: Option<[u32; 2]>,
    pub background: Option<[u32; 2]>,
    pub underline: bool,
    pub strike: bool,
}

/// A JSON string at `at` (its opening quote), unescaped, and
/// where it ends. The two decoration columns are the only JSON
/// read here, and both are written by this engine or the
/// compiler in a fixed shape.
fn json_string(text: &str, at: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    if bytes.get(at) != Some(&b'"') {
        return None;
    }
    let mut out = String::new();
    let mut i = at + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Some((out, i + 1)),
            b'\\' => {
                let next = *bytes.get(i + 1)?;
                match next {
                    b'n' => out.push('\n'),
                    b't' => out.push('\t'),
                    b'r' => out.push('\r'),
                    b'u' => {
                        let hex = text.get(i + 2..i + 6)?;
                        let code = u32::from_str_radix(hex, 16).ok()?;
                        out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        i += 4;
                    }
                    other => out.push(other as char),
                }
                i += 2;
            }
            _ => {
                let ch = text[i..].chars().next()?;
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    None
}

/// A decoration colour literal as a `0xRRGGBBAA` light/dark
/// pair: hex, `rgb()` / `rgba()` (the same colour both sides),
/// and `light-dark()` with each side kept. Anything else paints
/// as the field's own ink.
fn decoration_colour(literal: &str) -> Option<[u32; 2]> {
    let text = literal.trim();
    if let Some(inner) = text
        .strip_prefix("light-dark(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        // The two arguments, split at the top-level comma.
        let mut depth = 0i32;
        for (i, ch) in inner.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                ',' if depth == 0 => {
                    return Some([
                        decoration_colour(&inner[..i])?[0],
                        decoration_colour(&inner[i + 1..])?[1],
                    ]);
                }
                _ => {}
            }
        }
        return decoration_colour(inner);
    }
    decoration_solid(text).map(|colour| [colour; 2])
}

/// One side of a decoration colour: hex or `rgb()` / `rgba()`.
fn decoration_solid(text: &str) -> Option<u32> {
    if let Some(hex) = text.strip_prefix('#') {
        let digits: Vec<u8> = hex
            .chars()
            .map(|c| c.to_digit(16).map(|d| d as u8))
            .collect::<Option<_>>()?;
        let pair = |a: u8, b: u8| u32::from(a) * 16 + u32::from(b);
        return match digits.as_slice() {
            [r, g, b] => {
                Some((pair(*r, *r) << 24) | (pair(*g, *g) << 16) | (pair(*b, *b) << 8) | 0xff)
            }
            [r, g, b, a] => Some(
                (pair(*r, *r) << 24) | (pair(*g, *g) << 16) | (pair(*b, *b) << 8) | pair(*a, *a),
            ),
            [r1, r2, g1, g2, b1, b2] => {
                Some((pair(*r1, *r2) << 24) | (pair(*g1, *g2) << 16) | (pair(*b1, *b2) << 8) | 0xff)
            }
            [r1, r2, g1, g2, b1, b2, a1, a2] => Some(
                (pair(*r1, *r2) << 24)
                    | (pair(*g1, *g2) << 16)
                    | (pair(*b1, *b2) << 8)
                    | pair(*a1, *a2),
            ),
            _ => None,
        };
    }
    let inner = text
        .strip_prefix("rgba(")
        .or_else(|| text.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts: Vec<&str> = inner.split([',', '/']).map(str::trim).collect();
    if parts.len() < 3 {
        return None;
    }
    let channel = |part: &str| -> Option<u32> {
        let value: f32 = part.strip_suffix('%').map_or_else(
            || part.parse().ok(),
            |percent| percent.parse::<f32>().ok().map(|p| p * 255. / 100.),
        )?;
        Some(value.round().clamp(0., 255.) as u32)
    };
    let alpha = match parts.get(3) {
        None => 0xff,
        Some(part) => {
            let value: f32 = part.strip_suffix('%').map_or_else(
                || part.parse().ok(),
                |percent| percent.parse::<f32>().ok().map(|p| p / 100.),
            )?;
            (value.clamp(0., 1.) * 255.).round() as u32
        }
    };
    Some(
        (channel(parts[0])? << 24) | (channel(parts[1])? << 16) | (channel(parts[2])? << 8) | alpha,
    )
}

/// The field's decoration spans with their named styles
/// resolved, from the carried `decorations` record (named JSON,
/// written by the columns link) and the compiler's
/// `decorationStyles` table (`name -> [[style id, literal]]`).
pub(crate) fn decorations(record: Option<String>, styles: Option<String>) -> Vec<DecorationSpan> {
    let Some(record) = record else {
        return Vec::new();
    };
    let styles = styles.unwrap_or_default();
    let Some(mut at) = record.find("\"spans\":[") else {
        return Vec::new();
    };
    at += "\"spans\":[".len();
    let mut spans = Vec::new();
    while let Some(found) = record[at..].find("\"name\":") {
        let name_at = at + found + "\"name\":".len();
        let Some((name, after_name)) = json_string(&record, name_at) else {
            break;
        };
        let number = |key: &str, from: usize| -> Option<(u32, usize)> {
            let at = record[from..].find(key)? + from + key.len();
            let digits: String = record[at..]
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                .collect();
            let value: f64 = digits.parse().ok()?;
            Some((
                value.round().clamp(0., f64::from(u32::MAX)) as u32,
                at + digits.len(),
            ))
        };
        let Some((start, after_start)) = number("\"start\":", after_name) else {
            break;
        };
        let Some((end, after_end)) = number("\"end\":", after_start) else {
            break;
        };
        at = after_end;
        if end <= start {
            continue;
        }
        let mut span = DecorationSpan {
            start,
            end,
            ..Default::default()
        };
        // This name's rows in the style table.
        let key = format!("\"{name}\":[");
        if let Some(mut row_at) = styles.find(&key).map(|at| at + key.len()) {
            while styles[row_at..].starts_with('[') {
                row_at += 1;
                let digits: String = styles[row_at..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                let Ok(style) = digits.parse::<u16>() else {
                    break;
                };
                row_at += digits.len();
                if !styles[row_at..].starts_with(",\"") {
                    break;
                }
                let Some((literal, after)) = json_string(&styles, row_at + 1) else {
                    break;
                };
                row_at = after;
                use exact_schema::StyleId;
                if style == StyleId::TextColor as u16 {
                    span.color = decoration_colour(&literal);
                } else if style == StyleId::BackgroundColor as u16 {
                    span.background = decoration_colour(&literal);
                } else if style == StyleId::TextDecorationLine as u16 {
                    span.underline |= literal.contains("underline");
                    span.strike |= literal.contains("line-through");
                }
                if styles[row_at..].starts_with(']') {
                    row_at += 1;
                }
                if styles[row_at..].starts_with(',') {
                    row_at += 1;
                }
            }
        }
        spans.push(span);
    }
    spans
}

