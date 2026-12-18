//! Core Text's typesetter as the breaker (LLP 1186 §5.7): it ends each line,
//! and the adapter returns the engine's line record. What Core Text cannot be
//! told is done around it or refused by name (the table of §5.7).
use crate::{
    ffi::*,
    shaper::{attributed, monotone, pens},
    Fonts,
};
use exact_layout::{
    Direction, FontId, Glyph, LayoutPoint, LayoutUnit, LineBreak, LineTextRange, Rounding,
    TextAlign, TextStyle, TextWrap, UnicodeBidi, WhiteSpace, WordBreak, Writing,
};
use exact_text::{
    items::{Flow, Items},
    lines::{following, Exclusions, Line, PlacedGlyph, PlacedTextRange, Settings},
    shaping::hidden,
    whitespace::{self, Trailing},
};
use exact_text_typeset::{ParagraphLines, Refusal, Typesetter};
use std::{
    cell::{RefCell, RefMut},
    rc::Rc,
};

/// The platform's breaker over a session's font catalogue, which the
/// paragraphs it makes share.
#[derive(Default)]
pub struct CoreTextTypesetter {
    fonts: Rc<RefCell<Fonts>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Wrap {
    /// `CTTypesetterSuggestLineBreak`: the platform's word wrapping, which
    /// breaks a word wider than the line at a cluster.
    Word,
    /// `CTTypesetterSuggestClusterBreak`.
    Cluster,
    /// A line ends only at a forced break.
    Never,
}

/// A paragraph as Core Text reads it.
struct Text {
    wrap: Wrap,
    flow: Flow,
    utf16: Utf16,
    string: CfAttributedString,
    /// By style: the face's ascent and descent, each rounded to a whole
    /// pixel, and its leading, which is how the platform's text stack
    /// measures a line of that face.
    metrics: Vec<[f64; 3]>,
    /// The paragraph's styles, which decide where a soft hyphen shows.
    styles: Vec<TextStyle>,
}

struct Paragraph {
    fonts: Rc<RefCell<Fonts>>,
    text: Text,
    typesetter: CtTypesetter,
    trailing: Trailing,
    /// Whether a space that begins a line is removed (CSS Text 3 §4.1.2).
    collapses: bool,
    align: TextAlign,
    direction: Direction,
    width: f64,
    indent: f64,
    line_height: Option<f64>,
    start: CFIndex,
    block: LayoutUnit,
}

/// The platform's own fit allowance: TextKit 2 lays a line that passes its
/// container by up to this much, in pixels, and no further (LLP 1186 §5.7).
const ALLOWANCE: f64 = 0.001;

fn unit(px: f64, rounding: Rounding) -> LayoutUnit {
    LayoutUnit::saturating_from_f64(px, rounding).unwrap_or(LayoutUnit::MAX)
}

/// How the paragraph wraps, or the property the typesetter cannot honour.
fn wrap(styles: &[TextStyle], direction: Direction) -> Result<Wrap, Refusal> {
    let mut wrap = None;
    let writing = Writing {
        direction,
        ..Default::default()
    };
    for style in styles {
        if let Some(name) = style
            .properties
            .as_ref()
            .and_then(|p| p.unsupported_measurement(style, writing))
        {
            return Err(Refusal(name));
        }
        let this = match (style.line_break, style.word_break) {
            (LineBreak::Loose | LineBreak::Normal | LineBreak::Strict, _) => {
                return Err(Refusal("line-break"))
            }
            (_, WordBreak::KeepAll) => return Err(Refusal("word-break: keep-all")),
            _ if style.text_wrap == TextWrap::Balance => return Err(Refusal("text-wrap: balance")),
            _ if style.white_space == WhiteSpace::BreakSpaces => {
                return Err(Refusal("white-space: break-spaces"))
            }
            _ if !whitespace::wraps(style.white_space) || style.text_wrap == TextWrap::Nowrap => {
                Wrap::Never
            }
            (LineBreak::Anywhere, _) | (_, WordBreak::BreakAll) => Wrap::Cluster,
            _ => Wrap::Word,
        };
        if style.letter_spacing != LayoutUnit::ZERO || style.word_spacing != LayoutUnit::ZERO {
            return Err(Refusal("letter-spacing"));
        }
        if wrap.is_some_and(|wrap| wrap != this)
            || style.white_space != styles[0].white_space
            || style.line_height != styles[0].line_height
        {
            return Err(Refusal("mixed wrapping in one paragraph"));
        }
        wrap = Some(this);
    }
    match styles[0].unicode_bidi {
        UnicodeBidi::Normal | UnicodeBidi::Embed | UnicodeBidi::Isolate => (),
        _ => return Err(Refusal("unicode-bidi")),
    }
    if styles[0].text_align == TextAlign::Justify {
        return Err(Refusal("text-align: justify"));
    }
    Ok(wrap.unwrap_or(Wrap::Word))
}

fn whole(length: usize) -> CFRange {
    CFRange {
        location: 0,
        length: length as CFIndex,
    }
}

impl CoreTextTypesetter {
    /// The session's catalogue: its faces by name, its languages by tag.
    pub fn fonts(&self) -> RefMut<'_, Fonts> {
        self.fonts.borrow_mut()
    }

    /// The attributed string a paragraph's lines are broken from, for a
    /// reader that lays the same string out another way.
    pub fn attributed_string(
        &mut self,
        items: &Items,
        styles: &[TextStyle],
        settings: &Settings,
    ) -> Result<CfAttributedString, Refusal> {
        Ok(self.text(items, styles, settings)?.string)
    }

    fn text(
        &mut self,
        items: &Items,
        styles: &[TextStyle],
        settings: &Settings,
    ) -> Result<Text, Refusal> {
        let wrap = wrap(styles, settings.direction)?;
        // White-space collapsing is CSS's, done once by the engine's rule.
        let flow = whitespace::phase_one(items, styles);
        if !flow.edges.is_empty() {
            return Err(Refusal("inline box"));
        }
        let mut utf16 = Utf16::new(&flow.text);
        for cell in &flow.cells {
            if cell.is_atomic() || cell.is_empty_inline() {
                return Err(Refusal("inline box"));
            }
            // Core Text ends a line and a bidi paragraph at a line feed.
            if cell.is_forced_break() {
                let unit = utf16.unit(cell.byte()) as usize;
                utf16.units[unit] = 0x0a;
            }
        }
        let face = |style: &TextStyle| style.font.font.at_size(style.font.size);
        let mut string = CfMutableAttributedString::new(&utf16.units);
        let units = |range: std::ops::Range<usize>| {
            let location = utf16.unit(range.start);
            CFRange {
                location,
                length: utf16.unit(range.end) - location,
            }
        };
        let mut start = 0;
        while start < flow.cells.len() {
            let style = flow.style(start);
            let same = (start..flow.cells.len()).take_while(|&i| flow.style(i) == style);
            let end = start + same.count();
            let range = units(flow.byte(start)..flow.byte(end));
            let mut fonts = self.fonts();
            let (font, tag) = fonts.font_and_lang(face(&styles[style]), styles[style].lang);
            string.set_font(range, font);
            if let Some(tag) = tag {
                string.set_language(range, tag);
            }
            start = end;
        }
        // CSS tab stops are multiples of `tab-size` spaces of the container's
        // face, with no authored stops (CSS Text 3 §4.2).
        let interval = settings.tab_size * self.space_advance(face(&styles[0]));
        let rtl = settings.direction == Direction::Rtl;
        let paragraph = CtParagraphStyle::new(rtl, interval);
        string.set_paragraph_style(units(0..flow.text.len()), &paragraph);
        let string = string.freeze();
        let metrics = styles
            .iter()
            .map(|style| {
                let face = self.fonts().metrics(face(style));
                let whole = |v: f32| (f64::from(v) + 0.5).floor();
                [
                    whole(face.ascent),
                    whole(face.descent),
                    face.line_gap.into(),
                ]
            })
            .collect();
        Ok(Text {
            wrap,
            flow,
            utf16,
            string,
            metrics,
            styles: styles.to_vec(),
        })
    }

    /// The advance of a space in `font`, the unit of a tab stop.
    fn space_advance(&mut self, font: FontId) -> f64 {
        let string = attributed(&[0x20], self.fonts().font(font), None);
        let line = CtTypesetter::new(&string, None).line(whole(1), 0.);
        line.expect("a line").width()
    }
}

impl Typesetter for CoreTextTypesetter {
    fn paragraph(
        &mut self,
        items: &Items,
        styles: &[TextStyle],
        settings: &Settings,
    ) -> Result<Box<dyn ParagraphLines>, Refusal> {
        let text = self.text(items, styles, settings)?;
        Ok(Box::new(Paragraph {
            typesetter: CtTypesetter::new(&text.string, None),
            fonts: self.fonts.clone(),
            text,
            trailing: whitespace::phase_two(styles[0].white_space),
            collapses: whitespace::collapses(styles[0].white_space),
            align: styles[0].text_align,
            direction: settings.direction,
            width: settings.width.to_f64(),
            indent: settings.indent.to_f64(),
            line_height: styles[0].line_height.map(LayoutUnit::to_f64),
            start: 0,
            block: LayoutUnit::ZERO,
        }))
    }
}

impl Paragraph {
    /// The soft hyphen whose glyph a line of `cells` that ends a soft wrap
    /// shows: its last cell, or one that only spaces follow on the line
    /// where the engine's rule shows it, given the line's advance through
    /// those spaces and its offer. The paragraph has no inline boxes and no
    /// places, so no cell stands outside line breaking.
    fn discretionary(
        &self,
        cells: std::ops::Range<usize>,
        through: f64,
        available: f64,
    ) -> Option<usize> {
        let Text {
            flow,
            utf16,
            styles,
            ..
        } = &self.text;
        let soft = |cell: usize| flow.cells[cell].is_soft_hyphen();
        if cells.end > cells.start && soft(cells.end - 1) {
            return Some(cells.end - 1);
        }
        let spaces = flow.cells[cells.clone()].iter().rev();
        let last = cells.end - spaces.take_while(|c| c.ch() == ' ').count();
        let cell = last
            .checked_sub(1)
            .filter(|c| *c >= cells.start && soft(*c))?;
        // The direction Core Text resolves for the spaces and the word after
        // them, which the rule reads as their levels.
        let more = flow.cells[cells.end..].iter().take_while(|c| c.ch() == ' ');
        let after = (cells.end + more.count() + 1).min(flow.cells.len());
        let mut levels = vec![None; flow.cells.len()];
        let start = utf16.unit(flow.byte(cell));
        let range = CFRange {
            location: start,
            length: utf16.unit(flow.byte(after)) - start,
        };
        for run in self
            .typesetter
            .line(range, 0.)
            .iter()
            .flat_map(|l| l.runs())
        {
            for index in &run.indices {
                levels[flow.index(utf16.byte(*index))] = Some(u8::from(run.rtl));
            }
        }
        let (end, why) = following(flow, styles, &levels, cell)?;
        (end >= cells.end && why.shows(through, available)).then_some(cell)
    }

    /// The glyph, face and advance of the hyphen a line ending at a soft
    /// hyphen shows after `before`, in the face of the last of its `runs`: set
    /// beside the character it follows, as the platform's text stack sets it.
    /// Where that face has no hyphen, it is `authored`'s, set alone.
    fn hyphen(&mut self, runs: &[Run<'_>], before: char, authored: FontId) -> (u32, FontId, f64) {
        let Some(last) = runs.iter().rev().find(|run| !run.glyphs.is_empty()) else {
            return (0, FontId(0), 0.);
        };
        let font = self.fonts.borrow_mut().intern(&last.font);
        let mut before = Utf16::new(before.encode_utf8(&mut [0; 4])).units;
        let alone = before.len();
        // The width of `units` set in the face, and the glyph of their last
        // unit when every one is the face's own: a face without a character
        // answers in another. A right-to-left letter sets the hyphen before
        // it, so the glyph is found by its unit. Both are read while the
        // line that holds them lives.
        let set = |font: &CtFont, units: &[u16]| {
            let string = attributed(units, font, None);
            let line = CtTypesetter::new(&string, None).line(whole(units.len()), 0.)?;
            let runs = line.runs();
            let own = runs.iter().all(|run| run.font.same(font));
            let unit = units.len() as CFIndex - 1;
            let glyph = runs.iter().find_map(|run| {
                let at = run.indices.iter().position(|index| *index == unit)?;
                run.glyphs.get(at).copied()
            });
            Some((glyph.filter(|_| own), line.width()))
        };
        if let Some((_, width)) = set(&last.font, &before) {
            for hyphen in [0x2010, 0x2d] {
                before.truncate(alone);
                before.push(hyphen);
                if let Some((Some(glyph), both)) = set(&last.font, &before) {
                    return (glyph.into(), font, both - width);
                }
            }
        }
        let fonts = &mut *self.fonts.borrow_mut();
        let face = fonts.font(authored);
        for hyphen in [0x2010, 0x2d] {
            if let Some((Some(glyph), width)) = set(face, &[hyphen]) {
                return (glyph.into(), authored, width);
            }
        }
        (0, font, 0.)
    }

    /// The line from `self.start` in a segment `available` wide starting at
    /// `left`, and whether it fits the segment. The typesetter is offered
    /// the segment, or `ask` after `tries` lines that did not fit it, and
    /// the line ends at `limit` at the latest.
    fn line(
        &mut self,
        left: f64,
        available: f64,
        ask: Option<f64>,
        tries: u8,
        limit: Option<CFIndex>,
    ) -> (Line, bool) {
        let Text {
            flow, utf16, wrap, ..
        } = &self.text;
        let rtl = self.direction == Direction::Rtl;
        let indent = if self.start == 0 { self.indent } else { 0. };
        let width = (available - indent).max(0.);
        // Tab stops are measured from the container's start edge.
        let offset = if rtl { indent } else { left + indent };
        let length = utf16.units.len() as CFIndex;
        let (typesetter, from) = (&self.typesetter, self.start);
        // The collapsible spaces that begin a line are removed: the
        // typesetter breaks what follows them, and they have no glyph. A
        // line of nothing else is its white space, which ends it.
        let spaces = utf16.units[from as usize..].iter();
        let spaces = spaces.take_while(|unit| self.collapses && **unit == 0x20);
        let start = Some(from + spaces.count() as CFIndex)
            .filter(|start| *start < length)
            .unwrap_or(from);
        let ask = ask.unwrap_or(width + ALLOWANCE);
        let count = match wrap {
            Wrap::Word => typesetter.suggest_line_break(start, ask, offset),
            Wrap::Cluster => typesetter.suggest_cluster_break(start, ask, offset),
            Wrap::Never => utf16.units[start as usize..]
                .iter()
                .position(|&unit| unit == 0x0a)
                .map_or(length - start, |i| i as CFIndex + 1),
        };
        let mut end = start + count.clamp(1, length - start);
        // A break the typesetter makes inside a word leaves the spaces after
        // it to start the next line. They end this one, as after any word.
        // The spaces after a forced break are the next line's own.
        let hard = |end: CFIndex| flow.cells[flow.index(utf16.byte(end - 1))].is_forced_break();
        while *wrap != Wrap::Never
            && self.trailing != Trailing::Keep
            && utf16.units.get(end as usize) == Some(&0x20)
            && !hard(end)
        {
            end += 1;
        }
        let end = end.min(limit.unwrap_or(end));
        let range = CFRange {
            location: start,
            length: end - start,
        };
        let line = typesetter.line(range, offset).expect("a line");
        let advance = line.width();
        let runs = line.runs();
        let bytes = utf16.byte(from)..utf16.byte(end);
        let cells = flow.index(bytes.start)..flow.index(bytes.end);
        let forced = flow.cells[cells.end - 1].is_forced_break();
        // A tab that ends a line and whose stop lies past the offer begins
        // the next line, as the platform's text stack lays it; the
        // typesetter would let it hang.
        let blank = flow.cells[cells.clone()]
            .iter()
            .rev()
            .take_while(|c| c.ch() == ' ' || c.is_tab())
            .count();
        let tabbed = flow.cells[cells.end - blank..cells.end]
            .iter()
            .any(|c| c.is_tab());
        if limit.is_none() && *wrap != Wrap::Never && tabbed {
            let first = utf16.unit(flow.byte(cells.end - blank));
            let past = runs
                .iter()
                .flat_map(|run| {
                    run.indices
                        .iter()
                        .zip(run.positions.iter().zip(&run.advances))
                })
                .filter(|(index, (position, advance))| {
                    **index >= first
                        && utf16.units[**index as usize] == 0x09
                        && position.x + advance.width > width + ALLOWANCE
                })
                .map(|(index, _)| *index)
                .min();
            if let Some(tab) = past.filter(|tab| *tab > start) {
                return self.line(left, available, Some(ask), tries, Some(tab));
            }
        }
        // White space that ends a line takes no part in its fit. It is
        // removed or hangs. On the last line of the paragraph and on a line
        // a forced break ends, preserved spaces hang only as far as they do
        // not fit (CSS Text 3 §4.1.3): the part that fits is `retained`, and
        // takes part in the line's alignment and not in its used width.
        let last = forced || end == length;
        let space = line.trailing_whitespace_width();
        let ink = advance - space;
        let (mut used, trailing, retained, held) = match self.trailing {
            Trailing::Keep => (advance, 0., 0., 0.),
            Trailing::Hang if last => (ink, space, space.min((width - ink).max(0.)), space),
            _ => (ink, space, 0., 0.),
        };
        // The first byte of the removed white space, which has no glyph.
        let spaces = flow.cells[cells.clone()]
            .iter()
            .rev()
            .take_while(|c| c.ch() == ' ' || c.is_forced_break())
            .count();
        let visible = if self.trailing == Trailing::Remove {
            flow.byte(cells.end - spaces)
        } else {
            bytes.end
        };
        // Core Text ends a line at a soft hyphen and draws nothing for it;
        // the line shows its face's hyphen where the engine's rule takes a
        // discretionary break at the end Core Text chose: at the soft hyphen,
        // or after the spaces that follow it where the word goes on in the
        // same text item, or where a separate hanging item would overflow.
        let hangs = self.trailing == Trailing::Hang && trailing > 0.;
        let soft = (!forced && bytes.end < flow.text.len())
            .then(|| {
                let through = unit(ink, Rounding::Ceil).to_f64()
                    + if hangs {
                        unit(trailing, Rounding::Trunc).to_f64()
                    } else {
                        0.
                    };
                self.discretionary(cells.clone(), through, width)
            })
            .flatten();
        let before = soft.map(|cell| flow.cells[cell.max(cells.start + 1) - 1].ch());
        let authored = soft.map(|cell| {
            let style = &self.text.styles[flow.style(cell)];
            style.font.font.at_size(style.font.size)
        });
        let hyphen = before
            .zip(authored)
            .map(|(before, authored)| self.hyphen(&runs, before, authored));
        let hyphen_advance = hyphen.map_or(0., |hyphen| hyphen.2);
        used += hyphen_advance;
        // The typesetter suggests a break from the paragraph's advances, and
        // the line it then makes can be wider: punctuation at a line's edge
        // is set differently, and a hyphen is added. The platform's text
        // stack lays the longest line that fits, so the typesetter is asked
        // for the break before this one: at this line's advances less half
        // its last cluster's.
        let over = ink + hyphen_advance - (width + ALLOWANCE);
        let Text { flow, utf16, .. } = &self.text;
        if over > 0. && tries < 8 && self.text.wrap != Wrap::Never && end - start > 1 {
            let trim = flow.byte(cells.end - spaces);
            let (mut sum, mut last) = (0., (0, 0.));
            for run in &runs {
                for (index, advance) in run.indices.iter().zip(&run.advances) {
                    if utf16.byte(*index) < trim {
                        sum += advance.width;
                        if *index > last.0 {
                            last = (*index, 0.);
                        }
                        if *index == last.0 {
                            last.1 += advance.width;
                        }
                    }
                }
            }
            let shorter = (sum - last.1 / 2.).min(ask - over);
            if shorter > 0. {
                return self.line(left, available, Some(shorter), tries + 1, limit);
            }
        }
        let fits = over <= 0.;
        let Text {
            flow,
            utf16,
            metrics,
            ..
        } = &self.text;
        // The line's box is the tallest of its authored faces, as the
        // platform's text stack measures them; a face Core Text substitutes
        // does not grow it.
        let mut face = metrics[0];
        if metrics.len() > 1 {
            for idx in cells.clone() {
                for (line, style) in face.iter_mut().zip(metrics[flow.style(idx)]) {
                    *line = line.max(style);
                }
            }
        }
        let [ascent, descent, leading] = face;
        // An authored line height splits its leading above and below (CSS 2
        // §10.8.1); the platform's own puts a face's leading below the line.
        let (height, baseline) = match self.line_height {
            Some(height) => (height, (height - ascent - descent) / 2. + ascent),
            None => (ascent + descent + leading, ascent),
        };
        let free = (width - used - retained).max(0.);
        let factor = match (self.align, rtl) {
            (TextAlign::Left, _) | (TextAlign::Start, false) | (TextAlign::End, true) => 0.,
            (TextAlign::Center, _) => 0.5,
            _ => 1.,
        };
        let origin = left + if rtl { 0. } else { indent } + free * factor;
        // Core Text places the white space that ends a right-to-left line at
        // either end of it; `lead` is where its text begins there.
        let trim = flow.byte(cells.end - spaces);
        let lead = runs
            .iter()
            .flat_map(|run| run.indices.iter().zip(&run.positions))
            .filter(|(index, _)| rtl && utf16.byte(**index) < trim)
            .map(|(_, position)| position.x)
            .reduce(f64::min)
            .unwrap_or(0.);
        // On a right-to-left line the text stands after the white space that
        // does not hang.
        let before = if hyphen.is_some() { 0. } else { retained };
        let shift = origin - lead + if rtl { before } else { 0. };
        let baseline = unit(baseline, Rounding::Trunc);
        let shown = soft.map(|cell| flow.byte(cell));
        let mut glyphs = vec![];
        // Each glyph's place on the line before the hyphen is set, its
        // advance, and whether its run is right to left.
        let mut placed = vec![];
        // Where each glyphless cell stands, by its flow byte: its pen and
        // its advance.
        let mut glyphless = vec![];
        for (run, pens) in runs.iter().zip(pens(&runs)) {
            let font = self.fonts.borrow_mut().intern(&run.font);
            // The record's clusters run one way, as the shaper's do.
            let mut clusters: Vec<_> = run.indices.iter().map(|i| utf16.byte(*i) as u32).collect();
            monotone(&mut clusters, run.rtl, |cluster| cluster);
            for (i, &(pen, advance)) in pens.iter().enumerate() {
                let own = utf16.byte(run.indices[i]);
                let cell = flow.cells[flow.index(own)];
                let drawn = cell.is_text() && !hidden(cell.ch());
                if cell.is_glyphless_interval() {
                    glyphless.push((own, shift + pen, advance));
                }
                if own < visible && drawn {
                    placed.push((shift + pen, advance, run.rtl));
                    glyphs.push(PlacedGlyph {
                        // As in the engine's record, the pen is in `inline`
                        // and the glyph's displacement from it in the
                        // offsets: a reader paints at their sum.
                        glyph: Glyph {
                            id: run.glyphs[i].into(),
                            advance: advance as f32,
                            x_offset: (run.positions[i].x - pen) as f32,
                            y_offset: run.positions[i].y as f32,
                            cluster: clusters[i],
                        },
                        source: 0..0,
                        font,
                        inline: LayoutUnit::ZERO,
                        baseline,
                    });
                }
            }
        }
        // A glyph's source is its cluster's: from its own start to the next
        // cluster's on the line, through the flow's map back to the source.
        // A tab, a forced break and a directional mark are items of their
        // own, and the soft hyphen this line shows is its hyphen's: each
        // ends the cluster before it. So does the white space the line
        // removes, which is no glyph's, whatever follows it.
        let bounds = flow.cells[cells.clone()]
            .iter()
            .filter(|cell| cell.is_glyphless_interval())
            .map(|c| c.byte());
        let bounds = bounds.chain(shown);
        let starts = glyphs
            .iter()
            .map(|g| g.glyph.cluster as usize)
            .chain(bounds);
        let mut starts: Vec<_> = starts.collect();
        starts.sort_unstable();
        starts.dedup();
        for glyph in &mut glyphs {
            let cluster = glyph.glyph.cluster as usize;
            let next = starts.partition_point(|&start| start <= cluster);
            let end = starts
                .get(next)
                .map_or(visible, |start| visible.min(*start));
            let first = flow.index(cluster);
            let last = flow.index(end).max(first + 1) - 1;
            glyph.source = flow.source(first).start..flow.source(last).end;
        }
        // Core Text does not set the hyphen. It stands at the end of the
        // letter it follows, in that letter's run: after it left to right,
        // before it right to left. What stands past it moves on by its
        // advance.
        let letter = shown.and_then(|at| {
            let clusters = glyphs.iter().map(|g| g.glyph.cluster as usize);
            clusters.filter(|cluster| *cluster < at).max()
        });
        let of_letter: Vec<_> = glyphs
            .iter()
            .map(|g| Some(g.glyph.cluster as usize) == letter)
            .collect();
        let ends = placed.iter().zip(&of_letter).filter(|(_, of)| **of);
        let ends: Vec<_> = ends.map(|(placed, _)| *placed).collect();
        let backward = ends.first().map(|placed| placed.2);
        let at = match backward {
            Some(false) => ends.iter().map(|(x, a, _)| x + a).fold(f64::MIN, f64::max),
            Some(true) => ends.iter().map(|(x, ..)| *x).fold(f64::MAX, f64::min),
            None if rtl => origin,
            None => origin + used - hyphen_advance,
        };
        let past = |x: f64, of_letter: bool| {
            let moves = hyphen.is_some() && x >= at - 1e-6;
            x + if moves && (!of_letter || backward == Some(true)) {
                hyphen_advance
            } else {
                0.
            }
        };
        for (k, glyph) in glyphs.iter_mut().enumerate() {
            glyph.inline = unit(past(placed[k].0, of_letter[k]), Rounding::Trunc);
        }
        for glyphless in &mut glyphless {
            glyphless.1 = past(glyphless.1, false);
        }
        if let Some(((id, font, advance), idx)) = hyphen.zip(soft) {
            let cell = flow.cells[idx];
            let hyphen = PlacedGlyph {
                glyph: Glyph {
                    id,
                    advance: advance as f32,
                    x_offset: 0.,
                    y_offset: 0.,
                    cluster: cell.byte() as u32,
                },
                source: flow.source(idx),
                font,
                inline: unit(at, Rounding::Trunc),
                baseline,
            };
            // The glyphs are in visual order.
            glyphs.insert(
                glyphs.partition_point(|g| g.inline <= hyphen.inline),
                hyphen,
            );
        }
        // One glyphless interval for each preserved tab, hard break and
        // authored directional mark: a tab spans its advance to its stop,
        // the others have no width where Core Text sets them. A cell Core
        // Text sets no glyph for stands where the glyph before it ends.
        let mut text_ranges: Vec<(usize, LineTextRange)> = vec![];
        let mut end = if rtl { origin + used } else { origin };
        for idx in cells.clone() {
            let cell = flow.cells[idx];
            let cell_byte = cell.byte();
            let cell_source = flow.source(idx);
            if let Some(&(_, pen, advance)) = glyphless.iter().find(|g| g.0 == cell_byte) {
                end = pen + advance;
                if cell_source.is_empty() {
                    continue;
                }
                let left = unit(pen, Rounding::Trunc);
                let width = if cell.is_tab() {
                    unit(pen + advance, Rounding::Trunc) - left
                } else {
                    LayoutUnit::ZERO
                };
                let position = LayoutPoint {
                    x: left,
                    y: baseline,
                };
                text_ranges.push((cell_byte, interval(cell.ch(), cell_source, position, width)));
            } else if cell.is_glyphless_interval() && !cell_source.is_empty() {
                let position = LayoutPoint {
                    x: unit(end, Rounding::Trunc),
                    y: baseline,
                };
                text_ranges.push((
                    cell_byte,
                    interval(cell.ch(), cell_source, position, LayoutUnit::ZERO),
                ));
            } else if let Some(g) = glyphs
                .iter()
                .find(|g| g.glyph.cluster as usize == cell_byte)
            {
                end = g.inline.to_f64() + f64::from(g.glyph.advance);
            }
        }
        let (hang_start, hang_end) = if rtl {
            (origin + retained - trailing, origin + retained)
        } else {
            (origin + used, origin + used + trailing)
        };
        // Each interval is anchored to the visual pen before it: the end of
        // the glyph or the interval that precedes it on the line.
        text_ranges.sort_by_key(|(byte, range)| (range.position.x, *byte));
        let mut intervals = vec![];
        let mut pen = unit(origin, Rounding::Trunc);
        let mut previous = 0;
        for (byte, range) in text_ranges {
            let count = glyphs.partition_point(|g| g.inline < range.position.x);
            if count > previous {
                let g = &glyphs[count - 1];
                pen = g.inline + unit(f64::from(g.glyph.advance), Rounding::NearestAway);
            }
            previous = count;
            intervals.push(PlacedTextRange {
                byte,
                glyphs_before: count,
                gap: range.position.x - pen,
                advance: range.width,
                range: range.clone(),
            });
            pen = range.position.x + range.width;
        }
        let record = Line {
            source: flow.source(cells.start).start..flow.source(cells.end - 1).end,
            bytes,
            block: self.block,
            origin: unit(origin, Rounding::Trunc),
            height: unit(height, Rounding::Ceil),
            baseline,
            used: unit(used, Rounding::Ceil),
            available: unit(width, Rounding::NearestAway),
            scrollable_width: unit(used, Rounding::Ceil),
            discretionary: hyphen.and(shown),
            forced,
            empty_inline_line: false,
            hanging: hangs.then(|| {
                [
                    unit(hang_start, Rounding::Trunc),
                    unit(hang_end, Rounding::Trunc),
                ]
            }),
            max_content_used: unit(used + held, Rounding::Ceil),
            shifted_baselines: false,
            selection_extension: None,
            text_ranges: intervals,
            glyphs,
            atomics: vec![],
            pieces: vec![],
            shape_failure: None,
        };
        (record, fits)
    }
}

fn interval(
    character: char,
    source: std::ops::Range<usize>,
    position: LayoutPoint,
    width: LayoutUnit,
) -> LineTextRange {
    LineTextRange {
        character,
        source,
        position,
        width,
    }
}

impl ParagraphLines for Paragraph {
    fn next_line(&mut self, exclusions: Option<&Exclusions<'_>>) -> Result<Option<Line>, Refusal> {
        if self.start >= self.text.utf16.units.len() as CFIndex {
            return Ok(None);
        }
        let [ascent, descent, leading] = self.text.metrics[0];
        let strut = self.line_height.unwrap_or(ascent + descent + leading);
        let mut probe = unit(strut, Rounding::Ceil).max(LayoutUnit::from_raw(1));
        // A band offers its free segments. The line takes the first it fits,
        // or one as wide as the paragraph; otherwise it moves below the band.
        let mut moves = 0;
        let line = loop {
            let Some(bands) = exclusions else {
                break self.line(0., self.width, None, 0, None).0;
            };
            let found = bands(self.block, self.block.add(probe))
                .into_iter()
                .find_map(|(left, right)| {
                    let available = right.to_f64() - left.to_f64();
                    let (line, fits) = self.line(left.to_f64(), available, None, 0, None);
                    (fits || available >= self.width).then_some(line)
                });
            match found {
                Some(line) if line.height > probe => probe = line.height,
                Some(line) => break line,
                None if moves == 4096 => return Err(Refusal("exclusions that never end")),
                None => {
                    self.block = self.block.add(probe);
                    moves += 1;
                }
            }
        };
        self.start = self.text.utf16.unit(line.bytes.end);
        self.block = self.block.add(line.height);
        Ok(Some(line))
    }
    fn rewind(&mut self, settings: &Settings) {
        self.width = settings.width.to_f64();
        self.indent = settings.indent.to_f64();
        (self.start, self.block) = (0, LayoutUnit::ZERO);
    }
}
