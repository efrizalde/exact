//! The host's bitmap font: its glyph table, and the one line breaker that both layout's
//! measurement and the painter use, so that a measured line is the painted line.
//!
//! The strike is drawn at [`SIZE`] CSS pixels. Another font size is shown at the nearest
//! whole multiple of the strike, never between pixels.

use exact_engine_api::Metrics;
use exact_scene::text::{AxisOffer, Measurement, StyledPlatform, WhiteSpace};

mod table {
    include!(concat!(env!("OUT_DIR"), "/glyphs.rs"));
}

pub use table::{FIRST, GLYPHS};

/// The font size the strike is drawn at, in CSS pixels.
pub const SIZE: f32 = 16.0;
/// A line's height at scale one, in pixels.
pub const LINE: u32 = table::LINE;
/// The baseline's distance below a line's top at scale one, in pixels.
pub const ASCENT: u32 = table::ASCENT;

// Scene values reserve zero for an unspecified alignment.
pub(crate) fn xalign(alignment: u32, rtl: bool) -> f32 {
    match alignment {
        1 => 0.,
        2 => 0.5,
        3 => 1.,
        _ => f32::from(rtl),
    }
}

/// The whole multiple of the strike that shows text of `size` CSS pixels.
pub fn scale(size: f32) -> u32 {
    if size.is_finite() {
        ((size / SIZE).round() as u32).max(1)
    } else {
        1
    }
}

/// Index into the shared strike, including the missing character fallback.
pub fn glyph_index(character: char) -> usize {
    let index = (character as u32)
        .checked_sub(table::FIRST)
        .map(|i| i as usize);
    let fallback = ('?' as u32 - table::FIRST) as usize;
    index.filter(|&i| i < GLYPHS.len()).unwrap_or(fallback)
}

/// A character's advance and rows. One the font lacks is drawn as `?`.
pub fn glyph(character: char) -> (u32, &'static [u16]) {
    let (advance, rows) = &GLYPHS[glyph_index(character)];
    (u32::from(*advance), rows)
}

/// The width of `text` on one line at scale one. Each advance ends in a column of spacing,
/// which the last glyph of a line does not need.
pub fn width(text: &str) -> u32 {
    let advances: u32 = text.chars().map(|c| glyph(c).0).sum();
    advances.saturating_sub(1)
}

/// The lines of `text` within `limit` pixels at scale one; no limit breaks only where the
/// text forces a break. A word wider than the limit keeps its own line and overflows it.
pub fn wrap(text: &str, limit: Option<u32>, white_space: WhiteSpace) -> Vec<String> {
    let mut lines = Vec::new();
    each_line(text, limit, white_space, |line, _| {
        lines.push(line.to_owned())
    });
    lines
}

/// Send the painter and measurer the same line and its trimmed width.
/// A following word makes any trailing spaces part of the interior.
pub(crate) fn each_line(
    text: &str,
    limit: Option<u32>,
    white_space: WhiteSpace,
    mut emit: impl FnMut(&str, u32),
) {
    let preserves = matches!(white_space, WhiteSpace::Pre | WhiteSpace::PreWrap);
    let breaks = preserves || white_space == WhiteSpace::PreLine;
    let limit = limit.filter(|_| !matches!(white_space, WhiteSpace::Nowrap | WhiteSpace::Pre));
    let mut line = String::with_capacity(text.len().min(128));
    let mut paragraph = |part: &str| {
        let mut advance = 0u32;
        let mut end = 0u32;
        let add = |word: &str| {
            let gap = !preserves && !line.is_empty();
            let start = advance + if gap { glyph(' ').0 } else { 0 };
            let mut next = start;
            let mut ink = end;
            for c in word.chars() {
                next += glyph(c).0;
                if !c.is_whitespace() {
                    ink = next;
                }
            }
            if !line.is_empty() && limit.is_some_and(|w| ink.saturating_sub(1) > w) {
                emit(&line, end.saturating_sub(1));
                line.clear();
                next -= start;
                ink = ink.saturating_sub(start);
            } else if gap {
                line.push(' ');
            }
            line.push_str(word);
            advance = next;
            end = ink;
        };
        if preserves {
            part.split_inclusive(' ').for_each(add);
        } else {
            part.split_ascii_whitespace().for_each(add);
        }
        emit(&line, end.saturating_sub(1));
        line.clear();
    };
    if breaks {
        text.split('\n').for_each(paragraph);
    } else {
        paragraph(text);
    }
}

/// The measurement layout asks for, answered from the same breaker the painter uses.
pub struct Measurer;

impl StyledPlatform for Measurer {
    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        let joined: String;
        let text = if let [run] = request.runs {
            run.text.as_ref()
        } else {
            joined = request.runs.iter().map(|run| run.text.as_ref()).collect();
            &joined
        };
        let scale = request
            .runs
            .first()
            .map_or(1, |run| scale(run.style.font_size));
        let limit = match request.width {
            AxisOffer::Definite(width) => Some(pixels(width) / scale),
            AxisOffer::MinContent => Some(0),
            AxisOffer::MaxContent => None,
        };
        let mut count = 0;
        let mut widest = 0;
        each_line(text, limit, request.paragraph.white_space, |_, ink| {
            widest = widest.max(ink);
            count += 1;
        });
        // A clamped paragraph measures at most its clamp of lines;
        // the painter ellipsizes the last one to the same limit.
        let clamp = request.paragraph.line_clamp;
        if clamp > 0 && count > clamp {
            count = clamp;
            if let Some(limit) = limit {
                widest = widest.min(limit);
            }
        }
        Metrics::new(
            (widest * scale) as f32,
            (count * LINE * scale) as f32,
            (ASCENT * scale) as f32,
        )
    }
}

/// A layout length as whole pixels: layout carries sixty-fourths, and a length a hair
/// under a whole pixel is that pixel.
pub fn pixels(length: f32) -> u32 {
    if length.is_finite() && length > 0.0 {
        length.round() as u32
    } else {
        0
    }
}

#[cfg(test)]
mod line_checks {
    use super::*;

    // An independent, deliberately slow oracle builds each candidate in full.
    fn reference(text: &str, limit: Option<u32>, space: WhiteSpace) -> Vec<(String, u32)> {
        let keep = matches!(space, WhiteSpace::Pre | WhiteSpace::PreWrap);
        let paragraphs = if keep || space == WhiteSpace::PreLine {
            text.split('\n').collect()
        } else {
            vec![text]
        };
        let mut out = Vec::new();
        for paragraph in paragraphs {
            let pieces: Vec<_> = if keep {
                paragraph.split_inclusive(' ').collect()
            } else {
                paragraph.split_ascii_whitespace().collect()
            };
            let mut line = String::new();
            for piece in pieces {
                let gap = if keep || line.is_empty() { "" } else { " " };
                let trial = format!("{line}{gap}{piece}");
                if !line.is_empty()
                    && !matches!(space, WhiteSpace::Pre | WhiteSpace::Nowrap)
                    && limit.is_some_and(|w| width(trial.trim_end()) > w)
                {
                    let ink = width(line.trim_end());
                    out.push((line, ink));
                    line = piece.to_owned();
                } else {
                    line = trial;
                }
            }
            let ink = width(line.trim_end());
            out.push((line, ink));
        }
        out
    }

    #[test]
    fn seeded_line_advance_keeps_spaces_and_exact_breaks() {
        use WhiteSpace::*;
        for space in [Normal, Nowrap, Pre, PreWrap, PreLine] {
            for text in [
                "",
                "\n",
                "\n\n a\n",
                "  ",
                " a  b c  ",
                "w i W i",
                "\t   a\tb\r\nc\u{a0}  d",
                "a \u{2003} b",
                "ab \t  窓 X",
                "oversize   word \n   \n",
                "🚀 a \u{a0} ",
                "i\t \n \n \n tail ",
            ] {
                for limit in (0..=width(text) + 1).map(Some).chain([None]) {
                    let mut actual = Vec::new();
                    each_line(text, limit, space, |line, ink| {
                        actual.push((line.to_owned(), ink))
                    });
                    assert_eq!(
                        actual,
                        reference(text, limit, space),
                        "{space:?} {text:?} {limit:?}"
                    );
                }
            }
        }
    }
}
