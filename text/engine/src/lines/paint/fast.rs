//! Direct single- and multi-run LTR / pure-RTL line emission for plain cached
//! lines without inline boxes, tabs, soft hyphens, justification, or custom spacing.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

type RunSlice = (usize, Range<usize>);
enum CachedRunSlices {
    Single(RunSlice),
    Multi(Vec<RunSlice>),
}

struct SimpleLtrSlice {
    ink_end: usize,
    base: u8,
    forced_break: Option<usize>,
    runs: CachedRunSlices,
}

impl PreparedCore {
    /// Plain text shares one style, but a fallback face can extend the strut.
    pub(in crate::lines) fn plain_metrics(
        &self,
        runs: impl Iterator<Item = usize>,
    ) -> (LayoutUnit, LayoutUnit) {
        let style = &self.styles[0];
        let mut line = extents(self.strut, style);
        for run in runs {
            let extent = extents(self.run_metrics(run), style);
            line.above = line.above.max(extent.above);
            line.below = line.below.max(extent.below);
        }
        (
            unit(line.above + line.below, Rounding::Ceil),
            unit(line.above, Rounding::Trunc),
        )
    }
}

impl SimpleLtrSlice {
    fn as_slices(&self) -> &[RunSlice] {
        match &self.runs {
            CachedRunSlices::Single(run) => core::slice::from_ref(run),
            CachedRunSlices::Multi(runs) => runs,
        }
    }
}

/// Shared predicate proving that `(start, b)` lies in the plain cached LTR or
/// pure-RTL subset where glyph advances equal `PaintJob` width without shaping
/// (`P11`, `LLP 1186.004` D2).
fn check_simple_ltr(
    p: PreparedRef<'_>,
    start: usize,
    end: usize,
    first: usize,
    fit_end: usize,
    b: BreakPoint,
    caps: ShaperCapabilities,
) -> Option<SimpleLtrSlice> {
    let [style] = p.styles.as_slice() else {
        return None;
    };
    let base = p.base_at(start);
    if base > 1
        || !p.plain_measure()
        || p.flow.has_paint_positions
        || p.shape_failure.is_some()
        || style.vertical_align != VerticalAlign::Baseline
        || style.white_space == WhiteSpace::BreakSpaces
        || style.letter_spacing != LayoutUnit::ZERO
        || style.word_spacing != LayoutUnit::ZERO
    {
        return None;
    }
    if style.text_align == TextAlign::Justify
        && matches!(b.kind, BreakKind::Soft | BreakKind::Emergency)
    {
        return None;
    }
    if b.byte() < p.flow.text.len() && end > start && p.flow.cells[end - 1].ch() == '\u{ad}' {
        return None;
    }
    let mut ink_end = end;
    while ink_end > fit_end && p.trims_ink(ink_end - 1, end) {
        ink_end -= 1;
    }
    let cells = &p.flow.cells;
    if ink_end != fit_end
        || first >= ink_end
        || !cells[first..ink_end].iter().all(|cell| cell.is_text())
    {
        return None;
    }
    let forced_break = (base == 0
        && ink_end + 1 == end
        && cells[end - 1].is_forced_break()
        && p.bidi.level(end - 1) == Some(0)
        && has_text_range(&p.flow, end - 1, p.settings))
    .then_some(end - 1);
    let tail_end = forced_break.unwrap_or(end);
    for i in (start..first).chain(ink_end..tail_end) {
        let cell = cells[i];
        if !(cell.is_text() || cell.is_forced_break()) || has_text_range(&p.flow, i, p.settings) {
            return None;
        }
    }
    // For pure-RTL (`base == 1`), require every cell in `first..ink_end` to sit
    // at level 1 so UAX #9 L2 visual order is provably pure reverse.
    if base == 1 && (first..ink_end).any(|i| p.bidi.level(i) != Some(1)) {
        return None;
    }
    let first_byte = p.flow.byte(first);
    let last_byte = p.flow.byte(ink_end);
    let check_run = |cache: &CachedRun, seg: Range<usize>| -> Option<Range<usize>> {
        if cache.run.level.0 != base {
            return None;
        }
        let edges = p.shaping_edges(cache, &seg, false);
        match cache.line_source(style, seg, p.settings.joining, edges, caps) {
            LineSource::Cached(indices) => Some(indices),
            LineSource::Shape(_) => None,
        }
    };

    let mut r = p.runs.partition_point(|c| c.run.bytes.end <= first_byte);
    let mut covered = first_byte;
    let mut multi = Vec::new();
    while covered < last_byte {
        let cache = p.runs.get(r)?;
        let end = cache.run.bytes.end.min(last_byte);
        if cache.run.bytes.start.max(first_byte) != covered || end <= covered {
            return None;
        }
        let run = (r, check_run(cache, covered..end)?);
        if end == last_byte && multi.is_empty() {
            return Some(SimpleLtrSlice {
                ink_end,
                base,
                forced_break,
                runs: CachedRunSlices::Single(run),
            });
        }
        multi.push(run);
        covered = end;
        r += 1;
    }
    let runs = CachedRunSlices::Multi(multi);
    Some(SimpleLtrSlice {
        ink_end,
        base,
        forced_break,
        runs,
    })
}

/// Sums cluster advances across `slices` in logical order matching `PaintJob::place_width`.
#[inline]
fn logical_used(p: PreparedRef<'_>, slices: &[RunSlice], origin: f64, rtl: bool) -> f64 {
    let mut pen = origin;
    for (r_idx, indices) in slices {
        let run_glyphs = &p.runs[*r_idx].glyphs[indices.clone()];
        let clusters = run_glyphs.chunk_by(|a, b| a.cluster == b.cluster);
        // Sum in logical order while keeping the shaper's glyph order
        // within each cluster, exactly as the painter does.
        let add = |cluster: &[Glyph]| {
            pen += cluster.iter().map(|g| f64::from(g.advance)).sum::<f64>();
        };
        if rtl {
            clusters.rev().for_each(add);
        } else {
            clusters.for_each(add);
        }
    }
    pen - origin
}

/// Zero-alloc exact glyphless line metrics for the proven plain cached LTR and
/// pure-RTL subset (`LLP 1186.004` D2). Shares `check_simple_ltr` with
/// `PaintJob::try_paint_simple_ltr` so width, height, and baseline match
/// `LineJob::next` bit for bit by construction (`P11`).
pub(in crate::lines) fn simple_ltr_line_range(
    p: PreparedRef<'_>,
    start: usize,
    b: BreakPoint,
    origin: f64,
    available: f64,
    caps: ShaperCapabilities,
) -> Option<(LineRange, f64)> {
    let end = p.flow.index(b.byte());
    let first = p.trim_start_at(start).min(end);
    let fit_end = p.trim_end_at(end).max(first);
    let slice = check_simple_ltr(p, start, end, first, fit_end, b, caps)?;
    let slices = slice.as_slices();
    let (height, baseline) = p.plain_metrics(slices.iter().map(|s| s.0));
    let used = logical_used(p, slices, origin, slice.base == 1);
    let range = LineRange::measured(
        &p.flow,
        start..end,
        b,
        line_width(used, available),
        height,
        baseline,
    );
    Some((range, used))
}

impl PaintJob {
    pub(super) fn try_paint_simple_ltr(
        &mut self,
        p: PreparedRef<'_>,
        shaper: &mut dyn Shaper,
        budget: &mut Budget,
    ) -> Option<Poll<(Line, f64)>> {
        let needed = (self.end - self.start).max(1).div_ceil(STEPS_PER_CHARGE) as u32;
        if !self.synchronous && (needed > 4 || budget.remaining < needed) {
            return None;
        }
        #[cfg(test)]
        if self.lookup_every_cell || self.whole_walk.is_some() {
            return None;
        }
        let slice = check_simple_ltr(
            p,
            self.start,
            self.end,
            self.first,
            self.fit_end,
            self.b,
            shaper.capabilities(),
        )?;
        if !budget.charge(needed) {
            return Some(Poll::Pending);
        }
        self.ends = None;
        #[cfg(test)]
        {
            self.steps += (self.end - self.start).max(1);
        }
        let style = &p.styles[0];
        let ink_end = slice.ink_end;
        let base = slice.base;
        let slices = slice.as_slices();
        let mut total_glyphs = 0;
        let (height, baseline) = p.plain_metrics(slices.iter().map(|(index, range)| {
            total_glyphs += range.len();
            *index
        }));
        let needs_align_offset = match style.text_align {
            TextAlign::Center | TextAlign::Right => true,
            TextAlign::End => base == 0,
            TextAlign::Start | TextAlign::Justify => base == 1,
            TextAlign::Left => false,
        };
        let (aligned, precomputed_used) = if needs_align_offset || base == 1 {
            let used = logical_used(p, slices, self.origin, base == 1);
            let spare = self.available - used;
            let spare = if spare < -FIT_ALLOWANCE { 0. } else { spare };
            let aligned = self.origin
                + match style.text_align {
                    TextAlign::Center => spare / 2.,
                    TextAlign::Right => spare,
                    TextAlign::End if base == 0 => spare,
                    TextAlign::Start if base == 1 => spare,
                    TextAlign::Justify if base == 1 => spare,
                    _ => 0.,
                };
            (aligned, Some(used))
        } else {
            (self.origin, None)
        };
        let mut glyphs = Vec::with_capacity(total_glyphs);
        let mut pen = aligned;
        let draw = |(run, indices): &RunSlice| {
            let cache = &p.runs[*run];
            let mut end = p.flow.index(cache.run.bytes.end).min(ink_end);
            let mut clusters = cache.glyphs[indices.clone()]
                .chunk_by(|a, b| a.cluster == b.cluster)
                .peekable();
            while let Some(cluster) = clusters.next() {
                let start = p.flow.index(cluster[0].cluster as usize);
                // The next source boundary is the next visual cluster in
                // LTR and the previous one in RTL. Glyph order never changes.
                let after = if base == 0 {
                    clusters
                        .peek()
                        .map_or(end, |next| p.flow.index(next[0].cluster as usize))
                } else {
                    core::mem::replace(&mut end, start)
                };
                let source = p.flow.source_start(start)..p.flow.source_end(after - 1);
                let mut advance = 0.;
                let mut inline = pen;
                for glyph in cluster {
                    glyphs.push(PlacedGlyph {
                        glyph: glyph.clone(),
                        source: source.clone(),
                        font: cache.font,
                        inline: unit(inline, Rounding::Trunc),
                        baseline,
                    });
                    inline += f64::from(glyph.advance);
                    advance += f64::from(glyph.advance);
                }
                pen += advance;
            }
        };
        if base == 0 {
            slices.iter().for_each(draw);
        } else {
            slices.iter().rev().for_each(draw);
        }
        let used = precomputed_used.unwrap_or(pen - self.origin);
        let typed = line_width(used, self.available);
        let text_ranges = slice.forced_break.map_or_else(Vec::new, |i| {
            let cell = p.flow.cells[i];
            let gap = glyphs.last().map_or(LayoutUnit::ZERO, |last| {
                unit(
                    pen - last.inline.to_f64() - f64::from(last.glyph.advance),
                    Rounding::NearestAway,
                )
            });
            alloc::vec![PlacedTextRange {
                byte: cell.byte(),
                glyphs_before: glyphs.len(),
                gap,
                advance: LayoutUnit::ZERO,
                range: LineTextRange {
                    character: cell.ch(),
                    source: p.flow.source(i),
                    position: LayoutPoint {
                        x: unit(pen, Rounding::Trunc),
                        y: baseline,
                    },
                    width: LayoutUnit::ZERO,
                },
            }]
        });
        let line = Line {
            bytes: p.flow.byte(self.start)..self.b.byte(),
            source: p.flow.source_start(self.start)..p.flow.source_end(self.end - 1),
            block: self.block,
            origin: unit(aligned, Rounding::Trunc),
            height,
            baseline,
            used: typed,
            available: unit(self.available, Rounding::NearestAway),
            scrollable_width: typed,
            selection_extension: None,
            discretionary: None,
            forced: self.b.kind == BreakKind::Forced,
            empty_inline_line: false,
            hanging: None,
            max_content_used: typed,
            shifted_baselines: false,
            glyphs,
            text_ranges,
            atomics: Vec::new(),
            pieces: Vec::new(),
            shape_failure: None,
        };
        Some(Poll::Ready((line, used)))
    }
}

#[cfg(test)]
#[path = "fast_tests.rs"]
mod tests;
