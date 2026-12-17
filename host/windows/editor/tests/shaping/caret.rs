//! Caret geometry for the shared breaker trial on plain, left-aligned
//! paragraphs with base level zero. Each font handle identifies a run.
//! A byte at a soft wrap or direction boundary names two visual positions.
use exact_layout::FontId;
use exact_text::lines::Line;
use exact_text_tables::{bidi_class, BidiClass::*};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stop {
    pub byte: usize,
    pub trailing: bool,
}

struct Cluster {
    source: Range<usize>,
    left: f32,
    right: f32,
    rtl: bool,
}

pub struct Row(Vec<Cluster>);

impl Row {
    pub fn new(text: &str, line: &Line, rtl: impl Fn(FontId) -> bool) -> Option<Self> {
        if line.origin.raw() != 0
            || line.shape_failure.is_some()
            || !line.text_ranges.is_empty()
            || !line.atomics.is_empty()
        {
            return None;
        }
        // UAX #9 L1 resets trailing spaces to the paragraph direction
        // after wrapping. The shaper still reports the original run.
        let body = text
            .get(line.source.clone())?
            .trim_end_matches(|c| matches!(bidi_class(c), WS | LRI | RLI | FSI | PDI));
        let reset = line.source.start + body.len();
        let mut cells = Vec::with_capacity(line.glyphs.len());
        let mut x = 0.;
        // Match the pen used for drawing. Rounding each glyph to a
        // layout unit changes hits near the far edge of a line.
        for group in line.glyphs.chunk_by(|a, b| a.source == b.source) {
            let first = &group[0];
            let left = x;
            for glyph in group {
                x += glyph.glyph.advance;
            }
            if !x.is_finite()
                || x <= left
                || first.source.start < line.source.start
                || first.source.end > line.source.end
                || text.get(first.source.clone())?.is_empty()
            {
                return None;
            }
            cells.push(Cluster {
                source: first.source.clone(),
                left,
                right: x,
                rtl: first.source.start < reset && rtl(first.font),
            });
        }
        (!cells.is_empty()).then_some(Self(cells))
    }

    pub fn hit(&self, x: f32) -> Option<Stop> {
        if !x.is_finite() {
            return None;
        }
        let i = self.0.partition_point(|c| c.right <= x);
        let cell = &self.0[i.min(self.0.len() - 1)];
        let trailing = (x >= (cell.left + cell.right) * 0.5) != cell.rtl;
        Some(Stop {
            byte: if trailing {
                cell.source.end
            } else {
                cell.source.start
            },
            trailing,
        })
    }

    fn x(&self, stop: Stop) -> Option<f32> {
        let cell = self.0.iter().find(|c| {
            (if stop.trailing {
                c.source.end
            } else {
                c.source.start
            }) == stop.byte
        })?;
        Some(if stop.trailing != cell.rtl {
            cell.right
        } else {
            cell.left
        })
    }
}

pub fn locate(
    text: &str,
    lines: &[Line],
    mut stop: Stop,
    rtl: impl Fn(FontId) -> bool,
) -> Option<(usize, f32)> {
    if stop.byte == 0 {
        stop.trailing = false;
    }
    if stop.byte == lines.last()?.source.end {
        stop.trailing = true;
    }
    let at = stop.byte.checked_sub(usize::from(stop.trailing))?;
    let i = lines.partition_point(|l| l.source.end <= at);
    let row = Row::new(text, lines.get(i)?, rtl)?;
    Some((i, row.x(stop)?))
}
