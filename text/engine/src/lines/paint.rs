use super::pieces::{Leaf, Pieces};
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::shaping::{Edges, IsolatedShape, LineSource};
use core::ops::Range;
mod alignment;
mod ends;
pub(super) mod fast;
use alignment::{Alignment, Attachment, Extent};
use ends::Ends;

#[derive(Default, Clone)]
struct Slot {
    /// First cell contributed by this text object on the line.
    text_item: usize,
    advance: f64,
    visual_edges: [f64; 2],
    opening_box: Option<usize>,
    glyphs: Vec<Glyph>,
    font: FontId,
    source_end: usize,
    extent: Extent,
    line_height: f64,
    align: VerticalAlign,
    attachment: Attachment,
    measured: bool,
    fits_line: bool,
}
pub(super) fn extents(m: FontMetrics, s: &TextStyle) -> Extent {
    let leading = s.used_line_height().map_or(f64::from(m.line_gap), |h| {
        h.to_f64() - f64::from(m.ascent + m.descent)
    });
    #[cfg(not(exact_core_no_std))]
    let half = (leading * 0.5).floor();
    #[cfg(exact_core_no_std)]
    let half = libm::floor(leading * 0.5);
    let above = f64::from(m.ascent) + half;
    Extent {
        above,
        below: height(m, s) - above,
    }
}
pub(super) const STEPS_PER_CHARGE: usize = 128;

enum Phase {
    Trim,
    Slots,
    Run,
    Shape(IsolatedShape),
    Glyphs(Glyphs, usize),
    Metrics,
    Align,
    Width,
    Visual(bidi::VisualOrder),
    Observe,
    ObserveBox {
        cell: usize,
        index: usize,
    },
    Attach,
    Emit,
    EmitBox {
        cell: usize,
        index: usize,
        baseline: LayoutUnit,
        interval: [f64; 2],
        inline: f64,
        /// The cell's content interval and visual position, and what it is
        /// to the box at `index` if that box is culled; `None` at the cell's
        /// own box, where it is decided.
        content: [f64; 2],
        visual: usize,
        up: Option<Option<Leaf>>,
        piece_level: Option<u8>,
        /// The snapped end of a justified range that this cell closes.
        range_end: Option<f64>,
    },
    EmitPieces,
    Cleanup,
    EmitGlyphs {
        glyphs: alloc::vec::IntoIter<Glyph>,
        source: Range<usize>,
        baseline: LayoutUnit,
        inline: f64,
        font: FontId,
        expansion: f64,
        range_end: Option<f64>,
    },
}

enum Glyphs {
    Cached(Range<usize>),
    Shaped(ShapedRun),
}

impl Glyphs {
    fn parts<'a>(&'a self, cache: &'a CachedRun) -> (FontId, &'a [Glyph]) {
        match self {
            Self::Cached(indices) => (cache.font, &cache.glyphs[indices.clone()]),
            Self::Shaped(run) => (run.font, &run.glyphs),
        }
    }
}

pub(super) struct PaintJob {
    phase: Phase,
    start: usize,
    end: usize,
    first: usize,
    fit_end: usize,
    ink_end: usize,
    /// Where the line's trailing white space, and the out-of-flow places
    /// among it, begin.
    places: usize,
    /// The byte after the soft hyphen the line ends at, when it takes one.
    hyphen_end: Option<usize>,
    selection_extension: Option<(LineSelectionExtension, LayoutUnit)>,
    cursor: usize,
    run: usize,
    run_start: usize,
    cluster_end: usize,
    slots: Vec<Slot>,
    releases: Option<exact_layout::FragmentArena>,
    alignment: Option<Alignment>,
    needs_alignment: bool,
    ascent: f64,
    descent: f64,
    x: f64,
    used: f64,
    available: f64,
    spaces: usize,
    skipped_space: usize,
    share: f64,
    break_spaces_text: bool,
    text_ends: Option<(usize, usize)>,
    prefix_spaces: Range<usize>,
    content_fits: bool,
    leading_end: usize,
    leading_width: f64,
    justification_edges: Option<[f64; 2]>,
    aligned: f64,
    order: Vec<usize>,
    order_levels: Vec<Option<u8>>,
    visual_cursor: usize,
    pieces: Pieces,
    placed_pieces: Vec<PlacedInline>,
    has_empty_inline: bool,
    has_line_content: bool,
    hanging: Option<[f64; 2]>,
    /// Edges on removed collapsible spaces at a soft wrap: in the line's
    /// used width, not in its fit.
    fit_excess: f64,
    glyphs: Vec<PlacedGlyph>,
    text_ranges: Vec<PlacedTextRange>,
    range_count: usize,
    pen_gap: f64,
    atomics: Vec<PlacedAtomic>,
    shape_failure: Option<ShapeFailure>,
    b: BreakPoint,
    block: LayoutUnit,
    origin: f64,
    pub(super) tab_offset: f64,
    pub(super) synchronous: bool,
    #[cfg(test)]
    pub(super) steps: usize,
    #[cfg(test)]
    piece_steps: usize,
    #[cfg(test)]
    alignment_lookups: usize,
    #[cfg(test)]
    justification_corrections: usize,
    /// The walk in progress of the three that find where the line's
    /// content, its trailing white space and its last places end, in a
    /// paragraph that has a place: each reads one cell a step, before the
    /// line's own steps.
    ends: Option<Ends>,
    /// White space trails before the places that end the line.
    space: bool,
    /// Cells each of the three walks has read.
    #[cfg(test)]
    end_reads: [usize; 3],
    /// The seed for the slice bound: a walk run to its end in one step.
    #[cfg(test)]
    whole_walk: Option<usize>,
    /// The seed for the lookup count: a lookup at every cell of every box.
    #[cfg(test)]
    lookup_every_cell: bool,
}

impl Drop for PaintJob {
    fn drop(&mut self) {
        // Completed painting already drains the slots in its cleanup phase.
        // An abandoned line's glyph buffers and each piece's buffers are owned
        // by the release queue as soon as the frame lets them go.
        if let Some(arena) = &self.releases {
            arena.retire_list(core::mem::take(&mut self.slots));
            self.pieces.retire(arena);
        }
    }
}

impl Prepared {
    pub(crate) fn paint(
        &self,
        start: usize,
        b: BreakPoint,
        block: LayoutUnit,
        origin: f64,
        available: f64,
        shaper: &mut dyn Shaper,
    ) -> (Line, f64) {
        let mut job = PaintJob::new(self.as_ref(), start, b, block, origin, available);
        job.synchronous = true;
        loop {
            if let Poll::Ready(line) = job.poll(self.as_ref(), shaper, &mut Budget::new(u32::MAX)) {
                return line;
            }
        }
    }
}

impl PaintJob {
    pub(super) fn new(
        p: PreparedRef<'_>,
        start: usize,
        b: BreakPoint,
        block: LayoutUnit,
        origin: f64,
        available: f64,
    ) -> Self {
        let end = p.flow.index(b.byte());
        let first = p.trim_start_at(start).min(end);
        // An out-of-flow box's place is no content of its line: white space
        // that would trail without it trails before it (CSS Text 3 §4.1.3).
        // The place stays on the line only where that space fits, so the
        // measure counts the space and the painted line does not. The line's
        // content ends before the last run of trailing white space and
        // places, however they alternate.
        // In a paragraph with no place the line's content ends where its
        // trailing white space is trimmed, and no cell is read to find it.
        // With one, three walks back from the line's end find it, a cell a
        // step (`find_ends`).
        let fit_end = p.trim_end_at(end).max(first);
        let space = fit_end < end;
        let root = extents(p.strut, &p.styles[0]);
        Self {
            phase: Phase::Trim,
            start,
            end,
            first,
            fit_end,
            places: fit_end,
            hyphen_end: None,
            selection_extension: None,
            ink_end: end,
            cursor: 0,
            run: p
                .runs
                .partition_point(|r| r.run.bytes.end <= p.flow.byte(first)),
            run_start: 0,
            cluster_end: 0,
            slots: Vec::new(),
            releases: p.runs.releases.clone(),
            alignment: None,
            needs_alignment: !p.itemization.boxes.is_empty(),
            ascent: root.above,
            descent: root.below,
            x: origin,
            used: 0.,
            available,
            spaces: 0,
            skipped_space: 0,
            share: 0.,
            break_spaces_text: p.styles[0].white_space == WhiteSpace::BreakSpaces,
            text_ends: None,
            content_fits: false,
            prefix_spaces: if start == 0 || p.flow.cells[start - 1].is_forced_break() {
                start..start
            } else {
                end..end
            },
            leading_end: first,
            leading_width: 0.,
            justification_edges: None,
            aligned: origin,
            order: Default::default(),
            order_levels: Vec::new(),
            visual_cursor: 0,
            pieces: Pieces::default(),
            placed_pieces: Vec::new(),
            has_empty_inline: false,
            has_line_content: false,
            hanging: None,
            fit_excess: 0.,
            glyphs: Vec::new(),
            text_ranges: Vec::new(),
            range_count: 0,
            pen_gap: 0.,
            atomics: Vec::new(),
            shape_failure: p.shape_failure,
            b,
            block,
            origin,
            tab_offset: 0.,
            synchronous: false,
            #[cfg(test)]
            steps: 0,
            #[cfg(test)]
            piece_steps: 0,
            #[cfg(test)]
            alignment_lookups: 0,
            #[cfg(test)]
            justification_corrections: 0,
            ends: Some(Ends::Content { stepped: false }),
            space,
            #[cfg(test)]
            end_reads: [0; 3],
            #[cfg(test)]
            whole_walk: None,
            #[cfg(test)]
            lookup_every_cell: false,
        }
    }

    pub(super) fn poll(
        &mut self,
        p: PreparedRef<'_>,
        shaper: &mut dyn Shaper,
        budget: &mut Budget,
    ) -> Poll<(Line, f64)> {
        if matches!(self.phase, Phase::Trim) && self.ends.is_some() {
            if let Some(done) = self.try_paint_simple_ltr(p, shaper, budget) {
                return done;
            }
        }
        while budget.charge(1) {
            for _ in 0..STEPS_PER_CHARGE {
                #[cfg(test)]
                {
                    self.steps += 1;
                }
                if self.find_ends(p) {
                    continue;
                }
                match self.step(p, shaper) {
                    Poll::Ready(true) => return Poll::Ready(self.finish(p)),
                    Poll::Ready(false) => (),
                    Poll::Pending => return Poll::Pending,
                }
            }
        }
        Poll::Pending
    }

    /// Each step visits one cell, glyph, or visual-order entry, or starts a shaping request.
    fn step(&mut self, p: PreparedRef<'_>, shaper: &mut dyn Shaper) -> Poll<bool> {
        #[cfg(test)]
        if matches!(
            self.phase,
            Phase::Observe
                | Phase::ObserveBox { .. }
                | Phase::Attach
                | Phase::EmitBox { .. }
                | Phase::EmitPieces
        ) {
            self.piece_steps += 1;
        }
        match &mut self.phase {
            Phase::Trim => {
                if self.ink_end > self.fit_end {
                    let c = p.flow.cells[self.ink_end - 1];
                    // A place is passed whatever its own `white-space`.
                    if c.is_forced_break()
                        || (c.is_place() && p.settings.applies(PlaceRule::TrailingTrim))
                        || whitespace::phase_two(
                            p.styles[p.flow.style(self.ink_end - 1)].white_space,
                        ) != whitespace::Trailing::Hang
                    {
                        self.ink_end -= 1;
                        return Poll::Ready(false);
                    }
                }
                self.slots.reserve_exact(self.end - self.start);
                self.glyphs.reserve(self.end - self.start);
                self.phase = Phase::Slots;
            }
            Phase::Slots if self.slots.len() < self.end - self.start => {
                let i = self.start + self.slots.len();
                let cell = &p.flow.cells[i];
                self.range_count += usize::from(has_text_range(&p.flow, i, &p.settings));
                if cell.is_empty_inline() {
                    self.has_empty_inline = true;
                    self.has_line_content |= !cell.is_undecorated_empty();
                }
                let separate = |c: &Cell| c.is_atomic() || c.is_empty_inline();
                let text_item = self
                    .slots
                    .last()
                    .filter(|_| {
                        let before = &p.flow.cells[i - 1];
                        p.itemization.context(i).is_some()
                            && p.itemization.context(i) == p.itemization.context(i - 1)
                            && p.flow.style(i - 1) == p.flow.style(i)
                            && !separate(before)
                            && !separate(cell)
                    })
                    .map_or(i, |previous| previous.text_item);
                self.slots.push(Slot {
                    text_item,
                    ..Default::default()
                });
            }
            Phase::Slots => {
                self.text_ranges.reserve_exact(self.range_count);
                self.phase = Phase::Run;
            }
            Phase::Run => self.start_run(p, shaper),
            Phase::Shape(shape) => match shape.step(shaper, &p.flow.text, self.synchronous) {
                (Poll::Ready(Ok(run)), _) => self.phase = Phase::Glyphs(Glyphs::Shaped(run), 0),
                (Poll::Ready(Err(error)), _) => {
                    self.shape_failure = Some(error);
                    self.phase = Phase::Metrics;
                }
                (Poll::Pending, true) => return Poll::Pending,
                (Poll::Pending, false) => (),
            },
            Phase::Glyphs(source, offset) => {
                let (font, glyphs) = source.parts(&p.runs[self.run]);
                if let Some(glyph) = glyphs.get(*offset) {
                    let i = p.flow.index(glyph.cluster as usize);
                    let slot = &mut self.slots[i - self.start];
                    slot.advance += f64::from(glyph.advance);
                    slot.font = font;
                    slot.glyphs.push(glyph.clone());
                    *offset += 1;
                } else {
                    self.phase = Phase::Metrics;
                }
            }
            Phase::Metrics if self.cursor > self.run_start => {
                self.cursor -= 1;
                self.place_metrics(p);
            }
            Phase::Metrics => {
                self.run += 1;
                self.phase = Phase::Run;
            }
            Phase::Align => {
                let alignment = self.alignment.as_mut().unwrap();
                if alignment.step(p, self.start, &mut self.slots) {
                    let extent = alignment.extent();
                    self.ascent = extent.above;
                    self.descent = extent.below;
                    self.phase = Phase::Width;
                }
            }
            Phase::Width if self.cursor < self.slots.len() => self.place_width(p),
            Phase::Width => self.start_visual(p),
            Phase::Visual(order) => {
                if order.step(&p.bidi) {
                    self.order = core::mem::take(&mut order.result.order);
                    self.phase = if p.itemization.boxes.is_empty() {
                        Phase::Emit
                    } else {
                        self.order_levels = core::mem::take(&mut order.result.levels);
                        Phase::Observe
                    };
                }
            }
            Phase::Observe => {
                if let Some(&cell) = self.order.get(self.visual_cursor) {
                    self.visual_cursor += 1;
                    if let Some(index) = p.itemization.context(cell) {
                        self.phase = Phase::ObserveBox { cell, index };
                    }
                } else {
                    self.visual_cursor = 0;
                    self.phase = Phase::Attach;
                }
            }
            Phase::ObserveBox { cell, index } => {
                let bx = &p.itemization.boxes[*index];
                let c = p.flow.cells[*cell];
                let has_content = if c.is_forced_break() {
                    *cell + 1 == bx.cells.end && bx.edges[1].advance() != 0.
                } else {
                    (self.first..self.ink_end).contains(cell) && !c.is_bidi_control()
                };
                if !bx.culled && bx.cells.start.max(self.start) == *cell {
                    self.slots[*cell - self.start].opening_box = Some(*index);
                }
                self.pieces
                    .observe(p, *index, *cell, self.start..self.end, has_content);
                if let Some(parent) = bx.parent {
                    *index = parent;
                } else {
                    self.phase = Phase::Observe;
                }
            }
            Phase::Attach => {
                if let Some(edges) = self.pieces.attachment(self.visual_cursor) {
                    for (side, (cell, advance)) in edges.into_iter().enumerate() {
                        self.slots[cell - self.start].visual_edges[side] += advance;
                    }
                    self.visual_cursor += 1;
                } else {
                    self.visual_cursor = 0;
                    self.phase = Phase::Emit;
                }
            }
            Phase::Emit => {
                if let Some(&i) = self.order.get(self.visual_cursor) {
                    self.visual_cursor += 1;
                    self.start_emit(p, i);
                } else {
                    self.visual_cursor = 0;
                    self.phase = Phase::EmitPieces;
                }
            }
            Phase::EmitBox {
                cell,
                index,
                baseline,
                ref mut interval,
                inline,
                content,
                visual,
                up,
                piece_level,
                range_end,
            } => {
                let bx = &p.itemization.boxes[*index];
                let c = p.flow.cells[*cell];
                let empty = up.is_none() && c.is_empty_inline();
                let trimmed = !(self.first..self.ink_end).contains(cell);
                let leaf = *up.get_or_insert(if c.is_forced_break() {
                    // A preserved newline is a zero-width rectangle of its own.
                    Some(Leaf::Tab(*index))
                } else if trimmed {
                    None
                } else if c.is_atomic() {
                    Some(Leaf::Atomic(p.flow.atomic(*cell).unwrap().node))
                } else if c.is_tab() {
                    Some(Leaf::Tab(*index))
                } else if c.is_bidi_control() || c.is_empty_inline() {
                    None
                } else {
                    Some(Leaf::Text(*index))
                });
                let sets = self.pieces.sets_baseline(*index, *cell);
                #[cfg(test)]
                let sets = sets || self.lookup_every_cell;
                let piece_baseline = sets.then(|| {
                    #[cfg(test)]
                    {
                        self.alignment_lookups += 1;
                    }
                    self.alignment.as_ref().map_or(*baseline, |a| {
                        unit(self.ascent + a.box_offset(*index), Rounding::Trunc)
                    })
                });
                self.pieces.place(*index, *cell, piece_baseline, interval);
                if !bx.culled && !trimmed && !(c.is_bidi_control() || c.is_forced_break()) {
                    let i = *cell - self.start;
                    // The opener travels beside the next cell. Its level
                    // puts it on that cell's visual left or right.
                    let opening = self.slots[i]
                        .opening_box
                        .is_some_and(|box_index| box_index < *index);
                    let rtl = self.order_levels[i].is_some_and(|level| level % 2 != 0);
                    let boundary = [opening && !rtl, opening && rtl];
                    self.pieces
                        .fragment(*index, *cell, *visual, boundary, *interval);
                }
                if bx.culled && !empty {
                    let style = p.flow.style(*cell);
                    let level = *piece_level;
                    let item = self.slots[*cell - self.start].text_item;
                    let discretionary = c.is_soft_hyphen()
                        && matches!(leaf, Some(Leaf::Text(_)))
                        && p.settings.applies(PlaceRule::DiscretionaryPiece);
                    if discretionary && self.hyphen_end == Some(p.flow.byte(*cell + 1)) {
                        let level = self.order_levels[*cell - self.start];
                        let rtl = level.is_some_and(|level| level % 2 != 0);
                        let position = content[usize::from(rtl)];
                        let mut parts = [(leaf, [position; 2]), (Some(Leaf::Hyphen), *content)];
                        if rtl {
                            parts.reverse();
                        }
                        for (leaf, interval) in parts {
                            self.pieces.leaf(
                                *index, leaf, item, level, interval, *visual, *baseline, style,
                            );
                        }
                    } else {
                        // An untaken soft hyphen has a zero-width position in
                        // its text fragment, including at a change of level.
                        let spaced = discretionary
                            && self.b.kind == BreakKind::Soft
                            && hyphen::hidden_piece(p, *cell, self.start, self.end);
                        let leaf = if spaced { None } else { leaf };
                        let level = if discretionary {
                            self.order_levels[*cell - self.start]
                        } else {
                            level
                        };
                        self.pieces.leaf(
                            *index, leaf, item, level, *content, *visual, *baseline, style,
                        );
                    }
                }
                // Each owned fragment is also a rectangle of each culled
                // box around it. An empty box has one rectangle of its own.
                if empty || !bx.culled {
                    *up = Some(Some(self.pieces.descendant(*index)));
                }
                if let Some(parent) = bx.parent {
                    *index = parent;
                } else {
                    let (cell, baseline, inline, range_end) =
                        (*cell, *baseline, *inline, *range_end);
                    self.emit_glyphs(p, cell, baseline, inline, range_end);
                }
            }
            Phase::EmitPieces => {
                if let Some(piece) = self.pieces.next(&p.itemization.boxes, &self.atomics) {
                    self.placed_pieces.push(piece);
                } else {
                    self.phase = Phase::Cleanup;
                }
            }
            Phase::Cleanup => return Poll::Ready(self.slots.pop().is_none()),
            Phase::EmitGlyphs {
                glyphs,
                source,
                baseline,
                inline,
                font,
                expansion,
                range_end,
            } => {
                if let Some(mut glyph) = glyphs.next() {
                    let advance = f64::from(glyph.advance);
                    let origin = unit(*inline, Rounding::Trunc);
                    let end = *inline + advance + *expansion;
                    if glyphs.len() == 0 && (*expansion != 0. || range_end.is_some()) {
                        let end = range_end.unwrap_or(end);
                        glyph.advance = (unit(end, Rounding::Trunc) - origin).to_f64() as f32;
                    }
                    self.glyphs.push(PlacedGlyph {
                        glyph,
                        source: source.clone(),
                        font: *font,
                        inline: origin,
                        baseline: *baseline,
                    });
                    *inline += advance;
                } else {
                    let last = self.glyphs.last().expect("emitted glyph");
                    self.pen_gap = self.x - last.inline.to_f64() - f64::from(last.glyph.advance);
                    self.phase = Phase::Emit;
                }
            }
        }
        Poll::Ready(false)
    }

    fn start_run(&mut self, p: PreparedRef<'_>, shaper: &mut dyn Shaper) {
        let first = p.flow.byte(self.first);
        let last = p.flow.byte(self.ink_end);
        let Some(cache) = p.runs.get(self.run).filter(|r| r.run.bytes.start < last) else {
            self.cursor = 0;
            if self.needs_alignment {
                self.alignment = Some(Alignment::new(p, self.start..self.end));
                self.phase = Phase::Align;
            } else {
                self.phase = Phase::Width;
            }
            return;
        };
        let range = cache.run.bytes.start.max(first)..cache.run.bytes.end.min(last);
        if range.is_empty() {
            self.run += 1;
            return;
        }
        self.run_start = p.flow.index(range.start);
        self.cursor = p.flow.index(range.end);
        self.cluster_end = self.cursor;
        let alone = self.cursor == self.run_start + 1;
        let start_cell = p.flow.cells[self.run_start];
        if start_cell.is_atomic()
            || start_cell.is_forced_break()
            || start_cell.is_tab()
            || (alone && start_cell.is_empty_inline())
        {
            self.phase = Phase::Metrics;
            return;
        }
        let joining = shaping::joining_run(&cache.run);
        let joined = |at: usize| {
            cache.run.bytes.contains(&at)
                && at > cache.run.bytes.start
                && !p.flow.text[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_whitespace() || c == '\u{ad}')
                && !p.flow.text[at..].starts_with(char::is_whitespace)
        };
        // The text run can contain trailing paint positions after the break.
        let range = range.start
            ..self
                .hyphen_end
                .filter(|&end| range.start < end && end < range.end)
                .unwrap_or(range.end);
        let edges = Edges {
            join_start: joining && joined(range.start),
            join_end: joining && joined(range.end),
            hyphen: Some(range.end) == self.hyphen_end,
        };
        self.phase = match cache.line_source(
            &p.styles[cache.run.style],
            range,
            p.settings.joining,
            edges,
            shaper.capabilities(),
        ) {
            LineSource::Cached(indices) => Phase::Glyphs(Glyphs::Cached(indices), 0),
            LineSource::Shape(shape) => Phase::Shape(shape),
        };
    }

    fn place_metrics(&mut self, p: PreparedRef<'_>) {
        let i = self.cursor;
        let c = p.flow.cells[i];
        if !(c.is_empty_inline() || c.is_bidi_control()) {
            self.has_line_content = true;
        }
        let slot = &mut self.slots[i - self.start];
        if !slot.glyphs.is_empty() {
            slot.source_end = p.flow.source_end(self.cluster_end - 1);
        }
        let has_source = !p.flow.source(i).is_empty();
        if !slot.glyphs.is_empty() || c.is_glyphless_interval() && has_source {
            self.cluster_end = i;
        } else if has_source
            && c.is_bidi_control()
            && matches!(c.ch(), '\u{200e}' | '\u{200f}' | '\u{61c}')
        {
            // An authored mark is a glyphless interval of its own, though a
            // shaper may set no glyph for it: it ends the cluster before it.
            self.cluster_end = i;
        }
        let style = &p.styles[p.flow.style(i)];
        let run_metrics = p.run_metrics(self.run);
        let (extent, align) = if c.is_atomic() {
            let a = p.flow.atomic(i).unwrap();
            slot.advance = a.width.to_f64();
            (
                Extent {
                    above: a.baseline.to_f64(),
                    below: a.height.to_f64() - a.baseline.to_f64(),
                },
                a.vertical_align,
            )
        } else {
            (extents(run_metrics, style), style.vertical_align)
        };
        slot.extent = extent;
        slot.line_height = height(run_metrics, style);
        slot.align = align;
        slot.measured = true;
        self.needs_alignment |= align != VerticalAlign::Baseline;
        self.ascent = self.ascent.max(extent.above);
        self.descent = self.descent.max(extent.below);
        if c.is_text() {
            slot.advance += style.letter_spacing.to_f64();
            if c.ch() == ' ' {
                slot.advance += style.word_spacing.to_f64();
            }
        }
    }

    fn place_width(&mut self, p: PreparedRef<'_>) {
        let slot = &mut self.slots[self.cursor];
        let i = self.start + self.cursor;
        let cell = p.flow.cells[i];
        let cell_style = p.flow.style(i);
        if cell.is_soft_hyphen()
            && self.hyphen_end == Some(p.flow.byte(i + 1))
            && hyphen::decoration_displaces(
                p,
                i,
                self.end,
                self.x - self.origin + slot.advance,
                self.available,
            )
        {
            self.hyphen_end = None;
            slot.glyphs.clear();
            slot.advance = 0.;
        }
        if cell.is_soft_hyphen() && self.b.kind == BreakKind::Soft {
            if let Some(h) = p
                .spaced_hyphen(self.start, self.end)
                .filter(|h| h.cell == i)
            {
                if h.end == self.end {
                    self.selection_extension = h.selection_extension(
                        p,
                        slot.text_item,
                        self.x - self.origin,
                        self.available,
                    );
                }
                let through_spaces = self.x - self.origin + (p.prefix[h.end] - p.prefix[i]);
                if h.shows(through_spaces, self.available) {
                    slot.glyphs.extend_from_slice(&h.glyphs.glyphs);
                    slot.font = h.glyphs.font;
                    slot.advance += h.width;
                    slot.source_end = p.flow.source_end(i);
                    self.hyphen_end = Some(p.flow.byte(i + 1));
                }
            }
        }
        if !cell.is_outside_line_breaking() {
            self.text_ends.get_or_insert((i, i)).1 = i;
        }
        if i == self.prefix_spaces.end && p.settings.applies(PlaceRule::LeadingSpaceRun) {
            if self.prefix_spaces.is_empty() && cell.is_outside_line_breaking() {
                self.prefix_spaces = i + 1..i + 1;
            } else if cell.ch() == ' '
                && matches!(
                    p.styles[cell_style].white_space,
                    WhiteSpace::PreWrap | WhiteSpace::BreakSpaces
                )
                && (self.prefix_spaces.is_empty() || p.flow.style(i - 1) == cell_style)
            {
                self.prefix_spaces.end += 1;
            }
        }
        // The two ranges are shaping items: the line's text may cross an
        // undecorated inline box's edge, which does not split shaping, but no
        // other shaping boundary than the one after the leading spaces.
        self.break_spaces_text = self.break_spaces_text
            && cell.is_text()
            && (i <= self.first
                || i >= self.fit_end
                || i == self.leading_end
                || run_of(p, i) == run_of(p, i - 1));
        let ew = p.edge_width_at(i);
        if cell.is_tab() && (self.first..self.ink_end).contains(&i) {
            let tabs = p.tabs();
            let t = tabs.binary_search_by_key(&i, |p| p.0).unwrap();
            slot.advance = tabs[t].1.advance(self.x + self.tab_offset + ew.0);
        }
        slot.advance += ew.0 + ew.1;
        let advance = slot.advance;
        self.x += advance;
        if i >= self.fit_end && !p.itemization.boxes.is_empty() {
            slot.fits_line = fits(self.x - self.origin, self.available);
        }
        if i < self.fit_end {
            self.used = self.x - self.origin;
            self.spaces += usize::from(self.justifiable_space(p, i));
            if i == self.leading_end && cell.ch() == ' ' && self.break_spaces_text {
                self.leading_end += 1;
                self.leading_width += advance;
            }
        } else {
            let edges = ew.0 + ew.1;
            self.used += edges;
            if matches!(self.b.kind, BreakKind::Soft | BreakKind::Emergency)
                && cell.ch() == ' '
                && whitespace::phase_two(p.styles[cell_style].white_space)
                    == whitespace::Trailing::Remove
            {
                self.fit_excess += edges;
            }
        }
        self.cursor += 1;
    }

    fn start_visual(&mut self, p: PreparedRef<'_>) {
        let base = p.base_at(self.start);
        let keep_spaces = self.text_ends.is_some_and(|(first, i)| {
            let cell = p.flow.cells[i];
            if !matches!(self.b.kind, BreakKind::Soft | BreakKind::Emergency)
                || !cell.is_text()
                || cell.ch() != ' '
                || p.styles[p.flow.style(i)].white_space != WhiteSpace::BreakSpaces
                || !p.settings.applies(PlaceRule::BreakSpacesLevel)
            {
                return false;
            }
            // Keep the shaped run when breaking inside the first text item,
            // or at a fitting prefix of a later item. Rewinding across an
            // item boundary leaves trailing space at the paragraph level.
            let bsi = p.break_space_items();
            let at = bsi.partition_point(|item| item.end <= i);
            let item = &bsi[at];
            let through = self.used + (p.prefix[item.end] - p.prefix[i + 1]);
            if item.end <= i + 1 || fits(through, self.available) {
                return false;
            }
            if item.start <= first || fits(self.used, self.available) {
                return true;
            }
            // Only a fitting preceding word can rewind the overflowing
            // prefix to the paragraph level. Offer its discretionary glyph
            // with the word even when the kept space itself paints none.
            let before = self.used - (p.prefix[i + 1] - p.prefix[item.start]);
            let hyphens = p.spaced_hyphens();
            let hyphen = hyphens
                .binary_search_by_key(&(item.start - 1), |h| h.cell)
                .map_or(0., |at| hyphens[at].width);
            !fits(before + hyphen, self.available)
        });
        // A fitting soft continuation consisting entirely of hanging spaces
        // exposes the first space separately if its text item continues.
        if self.b.kind == BreakKind::Soft
            && self.start > 0
            && !p.flow.cells[self.start - 1].is_forced_break()
            && p.settings.applies(PlaceRule::SpaceAfterPlace)
            && fits(self.x - self.origin, self.available)
        {
            if let Some((first, last)) = self.text_ends {
                if self.fit_end <= first
                    && last < self.ink_end
                    && p.flow.cells[first].ch() == ' '
                    && p.flow
                        .cells
                        .get(self.end)
                        .is_some_and(|next| next.is_text())
                    && p.flow.same_text_item(last, self.end)
                {
                    self.prefix_spaces = first..first + 1;
                }
            }
        }
        self.content_fits = fits(self.used, self.available);
        let hanging = (self.x - self.origin - self.used).max(0.);
        let retained = if matches!(self.b.kind, BreakKind::Forced | BreakKind::End) {
            hanging.min((self.available - self.used).max(0.))
        } else {
            0.
        };
        let spare = self.available - self.used - retained;
        let spare = if spare < -FIT_ALLOWANCE { 0. } else { spare };
        let align = p.styles[0].text_align;
        if align == TextAlign::Justify
            && matches!(self.b.kind, BreakKind::Soft | BreakKind::Emergency)
            && spare > 0.
            && self.spaces > 0
        {
            self.share = spare / self.spaces as f64;
            self.used = self.available;
        }
        self.aligned = self.origin
            + match align {
                TextAlign::Center => spare / 2.,
                TextAlign::Right => spare,
                TextAlign::End if base == 0 => spare,
                TextAlign::Start if base == 1 => spare,
                TextAlign::Justify if base == 1 && self.share == 0. => spare,
                _ => 0.,
            };
        self.x = if base == 1 {
            self.aligned - (hanging - retained)
        } else {
            self.aligned
        };
        self.pen_gap = self.x - self.aligned;
        if self.share > 0. && self.break_spaces_text {
            // Separate the leading spaces into their own shaping item. Snap
            // the sum of each item's advances, before moving to the next.
            // The leading spaces that expand, by the predicate that expands
            // them: a skipped space takes no share.
            let leading_count = (self.first..self.leading_end)
                .filter(|&i| self.justifiable_space(p, i))
                .count();
            let leading = if self.leading_end < self.fit_end {
                self.leading_width + self.share * leading_count as f64
            } else {
                0.
            };
            let other = self.available - leading;
            let widths = if base == 1 {
                [other, leading]
            } else {
                [leading, other]
            };
            let [first, last] = widths.map(|v| unit(v, Rounding::Ceil).to_f64());
            self.justification_edges = Some([self.x + first, self.x + first + last]);
        }
        self.phase = Phase::Visual(
            bidi::VisualOrder::new(
                self.start..self.end,
                base,
                self.hyphen_end.map(|end| {
                    let run = p.runs.partition_point(|r| r.run.bytes.end < end);
                    (p.flow.index(end) - 1, p.runs[run].run.level.0)
                }),
            )
            .with_paint_positions(p.settings.applies(PlaceRule::RemovedBesideNext))
            .with_kept_spaces(keep_spaces)
            // White space the line keeps before or among the places
            // that end it is the line's trailing white space (UAX #9
            // L1). Where the line removed it, a place stays beside the
            // run it follows.
            .with_trailing_places(
                if p.settings.applies(PlaceRule::Reset)
                    && (self.places < self.fit_end || self.ink_end > self.fit_end)
                {
                    self.places
                } else {
                    self.end
                },
            ),
        );
    }

    fn start_emit(&mut self, p: PreparedRef<'_>, i: usize) {
        let expansion = self.expansion(p, i);
        let range_end = self.justification_end(i);
        #[cfg(test)]
        {
            self.justification_corrections += usize::from(range_end.is_some());
        }
        let slot = &mut self.slots[i - self.start];
        let offset = self.ascent
            + self
                .alignment
                .as_ref()
                .map_or(0., |a| a.offset(slot.attachment));
        let baseline = unit(offset, Rounding::Trunc);
        let inline = self.x + slot.visual_edges[0];
        let cell = p.flow.cells[i];
        if cell.is_atomic() {
            let a = p.flow.atomic(i).unwrap();
            self.atomics.push(PlacedAtomic {
                node: a.node,
                source: p.flow.source(i),
                inline: unit(inline, Rounding::Trunc),
                top: baseline.sub(a.baseline),
                size: LayoutSize {
                    width: a.width,
                    height: a.height,
                },
            });
        }
        let advance = slot.advance + expansion;
        let ew = p.edge_width_at(i);
        let content = advance - ew.0 - ew.1;
        let end = range_end.unwrap_or(inline + content);
        if (self.fit_end..self.ink_end).contains(&i)
            && (cell.ch() == ' ' || cell.is_tab() && p.settings.applies(PlaceRule::TabRange))
        {
            let [a, b] = self.hanging.get_or_insert([inline, end]);
            *a = a.min(inline);
            *b = b.max(end);
        }
        if has_text_range(&p.flow, i, &p.settings) {
            let left = unit(inline, Rounding::Trunc);
            self.text_ranges.push(PlacedTextRange {
                byte: cell.byte(),
                glyphs_before: self.glyphs.len(),
                gap: unit(self.pen_gap + slot.visual_edges[0], Rounding::NearestAway),
                advance: unit(content, Rounding::NearestAway),
                range: LineTextRange {
                    character: cell.ch(),
                    source: p.flow.source(i),
                    position: LayoutPoint {
                        x: left,
                        y: baseline,
                    },
                    width: unit(end, Rounding::Trunc) - left,
                },
            });
            self.pen_gap = slot.visual_edges[1];
        } else if slot.glyphs.is_empty() {
            self.pen_gap += slot.visual_edges[0] + content + slot.visual_edges[1];
        }
        self.x = end + slot.visual_edges[1];
        if let Some(index) = p.itemization.context(i) {
            let extra = self
                .selection_extension
                .as_ref()
                .filter(|(extent, _)| p.flow.source_end(i) == extent.source.end && cell.is_text())
                .map_or(0., |(extent, _)| extent.advance.to_f64());
            let bounds = [inline + extra.min(0.), end + extra.max(0.)];
            self.phase = Phase::EmitBox {
                cell: i,
                index,
                baseline,
                interval: bounds,
                inline,
                content: bounds,
                visual: self.visual_cursor,
                up: None,
                piece_level: self.piece_level(p, i, p.itemization.boxes[index].cells.end),
                range_end,
            };
        } else {
            self.emit_glyphs(p, i, baseline, inline, range_end);
        }
    }

    /// Each culled ancestor exposes the text fragment of the innermost
    /// inline that owns the character, including its hanging-space split.
    fn piece_level(&self, p: PreparedRef<'_>, cell: usize, owner_end: usize) -> Option<u8> {
        let c = p.flow.cells[cell];
        let style = p.flow.style(cell);
        // A space hanging at a soft wrap is a rectangle of its
        // own, like a run at another bidi level.
        let continues =
            c.ch() == ' ' && owner_end > self.end && p.flow.same_text_item(cell, self.end);
        let hanging = matches!(self.b.kind, BreakKind::Soft | BreakKind::Emergency)
            && (self.fit_end..self.ink_end).contains(&cell)
            && (!p.settings.applies(PlaceRule::SpaceAfterPlace)
                || continues
                || self.content_fits
                    && !self.slots[owner_end.min(self.end) - 1 - self.start].fits_line);
        // Leading preserved spaces form a separate shaping item.
        let leading = self.prefix_spaces.contains(&cell)
            || self.justification_edges.is_some() && (self.first..self.leading_end).contains(&cell);
        if leading {
            Some(u8::MAX - 1)
        } else if hanging && self.selection_extension.is_some() {
            self.order_levels[cell - self.start]
        } else if hanging {
            Some(u8::MAX)
        } else if c.ch() == ' '
            && match p.styles[style].white_space {
                WhiteSpace::BreakSpaces => p.settings.applies(PlaceRule::BreakSpacesLevel),
                WhiteSpace::PreWrap => !continues && p.settings.applies(PlaceRule::SpaceAfterPlace),
                _ => false,
            }
        {
            self.order_levels[cell - self.start]
        } else {
            p.bidi.level(cell)
        }
    }

    fn emit_glyphs(
        &mut self,
        p: PreparedRef<'_>,
        i: usize,
        baseline: LayoutUnit,
        inline: f64,
        range_end: Option<f64>,
    ) {
        let expansion = self.expansion(p, i);
        let slot = &mut self.slots[i - self.start];
        self.phase = if slot.glyphs.is_empty() {
            Phase::Emit
        } else {
            // The chosen hyphen owns its source even when it was invisible
            // during shaping and the preceding cluster originally covered it.
            if let Some(end) = self.hyphen_end {
                let h_idx = p.flow.index(end) - 1;
                let hyphen = p.flow.cells[h_idx];
                if p.flow.cells[i].byte() < hyphen.byte() {
                    slot.source_end = slot.source_end.min(p.flow.source_start(h_idx));
                }
            }
            Phase::EmitGlyphs {
                glyphs: core::mem::take(&mut slot.glyphs).into_iter(),
                source: p.flow.source_start(i)..slot.source_end,
                baseline,
                inline,
                font: slot.font,
                expansion,
                range_end,
            }
        };
    }

    fn expansion(&self, p: PreparedRef<'_>, i: usize) -> f64 {
        if self.justifiable_space(p, i) {
            self.share
        } else {
            0.
        }
    }

    fn justifiable_space(&self, p: PreparedRef<'_>, i: usize) -> bool {
        (self.first..self.fit_end).contains(&i)
            && i != self.skipped_space
            && p.flow.cells[i].ch() == ' '
    }

    fn justification_end(&self, cell: usize) -> Option<f64> {
        let edges = self.justification_edges?;
        match self.order.get(self.visual_cursor) {
            None => Some(edges[1]),
            Some(&next) if (cell < self.leading_end) != (next < self.leading_end) => Some(edges[0]),
            _ => None,
        }
    }

    fn finish(&mut self, p: PreparedRef<'_>) -> (Line, f64) {
        // A forced break ends a line box with its strut, whatever it holds
        // (CSS Text 3 §4.1.2: a preserved segment break is a forced break).
        let empty_inline_line =
            self.has_empty_inline && !self.has_line_content && self.b.kind != BreakKind::Forced;
        let mut typed = unit(self.used, Rounding::Ceil);
        if fits(self.used, self.available) {
            typed = typed.min(unit(self.available.max(0.), Rounding::Trunc));
        }
        let scrollable_width = self
            .justification_edges
            .map_or(typed, |[_, end]| unit(end - self.aligned, Rounding::Trunc));
        let max_content_used = match self.hanging {
            Some([a, b]) if matches!(self.b.kind, BreakKind::Forced | BreakKind::End) => {
                unit(self.used + (b - a), Rounding::Ceil)
            }
            _ => typed,
        };
        (
            Line {
                bytes: p.flow.byte(self.start)..self.b.byte(),
                source: p.flow.source_start(self.start)..p.flow.source_end(self.end - 1),
                block: self.block,
                origin: unit(self.aligned, Rounding::Trunc),
                height: if empty_inline_line {
                    LayoutUnit::ZERO
                } else {
                    unit(self.ascent + self.descent, Rounding::Ceil)
                },
                baseline: if empty_inline_line {
                    LayoutUnit::ZERO
                } else {
                    unit(self.ascent, Rounding::Trunc)
                },
                used: typed,
                available: unit(self.available, Rounding::NearestAway),
                scrollable_width,
                selection_extension: self.selection_extension.take(),
                discretionary: self.hyphen_end.map(|end| end - '\u{ad}'.len_utf8()),
                forced: self.b.kind == BreakKind::Forced,
                empty_inline_line,
                hanging: self
                    .hanging
                    .map(|[a, b]| [unit(a, Rounding::Trunc), unit(b, Rounding::Trunc)]),
                max_content_used,
                shifted_baselines: self.alignment.as_ref().is_some_and(|a| a.shifted),
                glyphs: core::mem::take(&mut self.glyphs),
                text_ranges: core::mem::take(&mut self.text_ranges),
                atomics: core::mem::take(&mut self.atomics),
                pieces: core::mem::take(&mut self.placed_pieces),
                shape_failure: self.shape_failure,
            },
            self.used - self.fit_excess,
        )
    }
}

#[cfg(test)]
mod tests;

fn has_text_range(flow: &Flow, i: usize, settings: &Settings) -> bool {
    let cell = flow.cells[i];
    !flow.source(i).is_empty()
        && if cell.is_forced_break() {
            settings.applies(PlaceRule::NewlineRange)
        } else if cell.is_tab() {
            settings.applies(PlaceRule::TabRange)
        } else if cell.is_bidi_control() && matches!(cell.ch(), '\u{200e}' | '\u{200f}' | '\u{61c}')
        {
            settings.applies(PlaceRule::DirectionalMark)
        } else {
            false
        }
}

/// The shaping run that holds cell `i`.
fn run_of(p: PreparedRef<'_>, i: usize) -> usize {
    let byte = p.flow.byte(i);
    p.runs.partition_point(|r| r.run.bytes.end <= byte)
}
