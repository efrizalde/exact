//! Direct single- and multi-run LTR / pure-RTL line emission for plain cached
//! lines without inline boxes, tabs, soft hyphens, justification, or custom spacing.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

pub(in crate::lines) enum CachedRunSlices {
    Single(usize, Range<usize>),
    Multi(Vec<(usize, Range<usize>)>),
}

pub(in crate::lines) struct SimpleLtrSlice {
    pub(in crate::lines) ink_end: usize,
    pub(in crate::lines) base: u8,
    pub(in crate::lines) runs: CachedRunSlices,
}

impl SimpleLtrSlice {
    #[inline]
    fn as_slices<'a>(
        &'a self,
        single_buf: &'a mut [(usize, Range<usize>); 1],
    ) -> &'a [(usize, Range<usize>)] {
        match &self.runs {
            CachedRunSlices::Single(r, idx) => {
                single_buf[0] = (*r, idx.clone());
                &single_buf[..]
            }
            CachedRunSlices::Multi(v) => v.as_slice(),
        }
    }
}

/// Shared predicate proving that `(start, b)` lies in the plain cached LTR or
/// pure-RTL subset where glyph advances equal `PaintJob` width without shaping
/// (`P11`, `LLP 1186.004` D2).
pub(in crate::lines) fn check_simple_ltr(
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
        || !p.itemization.boxes.is_empty()
        || !p.tabs().is_empty()
        || !p.edge_prefix().is_empty()
        || !p.spaced_hyphens().is_empty()
        || p.flow.has_place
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
    while ink_end > fit_end {
        let c = p.flow.cells[ink_end - 1];
        if c.is_forced_break()
            || whitespace::phase_two(style.white_space) != whitespace::Trailing::Hang
        {
            ink_end -= 1;
        } else {
            break;
        }
    }
    if ink_end != fit_end || first >= ink_end {
        return None;
    }
    let cells = &p.flow.cells;
    for i in start..first {
        let cell = cells[i];
        if !(cell.is_text() || cell.is_forced_break()) || has_text_range(&p.flow, i, p.settings) {
            return None;
        }
    }
    for cell in &cells[first..ink_end] {
        if !cell.is_text() {
            return None;
        }
    }
    for i in ink_end..end {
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
        let edges = Edges {
            join_start: joining && joined(seg.start),
            join_end: joining && joined(seg.end),
            hyphen: false,
        };
        match cache.line_source(style, seg, p.settings.joining, edges, caps) {
            LineSource::Cached(indices) => Some(indices),
            LineSource::Shape(_) => None,
        }
    };

    if let [cache] = p.runs.as_slice() {
        if first_byte < cache.run.bytes.start || last_byte > cache.run.bytes.end {
            return None;
        }
        let indices = check_run(cache, first_byte..last_byte)?;
        return Some(SimpleLtrSlice {
            ink_end,
            base,
            runs: CachedRunSlices::Single(0, indices),
        });
    }

    let r_start = p.runs.partition_point(|r| r.run.bytes.end <= first_byte);
    let mut r = r_start;
    let mut covered = first_byte;
    let mut first_slice: Option<(usize, Range<usize>)> = None;
    let mut multi: Vec<(usize, Range<usize>)> = Vec::new();
    while let Some(cache) = p.runs.get(r).filter(|c| c.run.bytes.start < last_byte) {
        let seg_start = cache.run.bytes.start.max(first_byte);
        let seg_end = cache.run.bytes.end.min(last_byte);
        if seg_start != covered || seg_start >= seg_end {
            return None;
        }
        let indices = check_run(cache, seg_start..seg_end)?;
        if let Some(prev) = first_slice.take() {
            multi.push(prev);
            multi.push((r, indices));
        } else if !multi.is_empty() {
            multi.push((r, indices));
        } else {
            first_slice = Some((r, indices));
        }
        covered = seg_end;
        r += 1;
    }
    if covered != last_byte {
        return None;
    }
    let runs = if let Some((idx, range)) = first_slice {
        CachedRunSlices::Single(idx, range)
    } else if !multi.is_empty() {
        CachedRunSlices::Multi(multi)
    } else {
        return None;
    };
    Some(SimpleLtrSlice {
        ink_end,
        base,
        runs,
    })
}

/// Sums cluster advances across `slices` in logical order matching `PaintJob::place_width`.
#[inline]
fn logical_used(
    p: PreparedRef<'_>,
    slices: &[(usize, Range<usize>)],
    origin: f64,
    rtl: bool,
) -> f64 {
    let mut pen = origin;
    for (r_idx, indices) in slices {
        let run_glyphs = &p.runs[*r_idx].glyphs[indices.clone()];
        if !rtl {
            let mut gi = 0usize;
            while gi < run_glyphs.len() {
                let cl = run_glyphs[gi].cluster;
                let mut cluster_adv = f64::from(run_glyphs[gi].advance);
                gi += 1;
                while gi < run_glyphs.len() && run_glyphs[gi].cluster == cl {
                    cluster_adv += f64::from(run_glyphs[gi].advance);
                    gi += 1;
                }
                pen += cluster_adv;
            }
        } else {
            // RTL glyphs are stored in visual order (descending cluster); sum
            // clusters in logical order (ascending cluster) to match `place_width`.
            let mut end = run_glyphs.len();
            while end > 0 {
                let cl = run_glyphs[end - 1].cluster;
                let mut start = end - 1;
                while start > 0 && run_glyphs[start - 1].cluster == cl {
                    start -= 1;
                }
                let mut cluster_adv = 0.0f64;
                for g in &run_glyphs[start..end] {
                    cluster_adv += f64::from(g.advance);
                }
                pen += cluster_adv;
                end = start;
            }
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
    let style = &p.styles[0];
    let mut single_buf = [(0usize, 0..0)];
    let slices = slice.as_slices(&mut single_buf);
    let root = extents(p.strut, style);
    let mut ascent = root.above;
    let mut descent = root.below;
    for &(r_idx, _) in slices {
        let run_ext = extents(p.run_metrics(r_idx), style);
        ascent = ascent.max(run_ext.above);
        descent = descent.max(run_ext.below);
    }
    let baseline = unit(ascent, Rounding::Trunc);
    let used = logical_used(p, slices, origin, slice.base == 1);
    let mut typed = unit(used, Rounding::Ceil);
    if fits(used, available) {
        typed = typed.min(unit(available.max(0.), Rounding::Trunc));
    }
    Some((
        LineRange {
            cells: (start, end),
            bytes: (p.flow.byte(start), b.byte()),
            source: (p.flow.source_start(start), p.flow.source_end(end - 1)),
            used: typed,
            height: unit(ascent + descent, Rounding::Ceil),
            baseline,
            forced: b.kind == BreakKind::Forced,
            next: LineCursor { cell: end },
        },
        used,
    ))
}

impl PaintJob {
    pub(super) fn try_paint_simple_ltr(
        &mut self,
        p: PreparedRef<'_>,
        shaper: &mut dyn Shaper,
        budget: &mut Budget,
    ) -> Option<Poll<(Line, f64)>> {
        if !self.synchronous && (self.end - self.start) > STEPS_PER_CHARGE {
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
        if !budget.charge(1) {
            return Some(Poll::Pending);
        }
        self.ends = None;
        #[cfg(test)]
        {
            self.steps += (self.end - self.start).min(STEPS_PER_CHARGE).max(1);
        }
        let style = &p.styles[0];
        let cells = &p.flow.cells;
        let ink_end = slice.ink_end;
        let base = slice.base;
        let mut single_buf = [(0usize, 0..0)];
        let slices = slice.as_slices(&mut single_buf);
        let mut ascent = self.ascent;
        let mut descent = self.descent;
        let mut total_glyphs = 0usize;
        for (r_idx, indices) in slices {
            let run_ext = extents(p.run_metrics(*r_idx), style);
            ascent = ascent.max(run_ext.above);
            descent = descent.max(run_ext.below);
            total_glyphs += indices.len();
        }
        let baseline = unit(ascent, Rounding::Trunc);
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
        if base == 0 {
            let mut ci = self.first;
            for (r_idx, indices) in slices {
                let cache = &p.runs[*r_idx];
                let font = cache.font;
                let run_glyphs = &cache.glyphs[indices.clone()];
                let seg_end_byte = cache.run.bytes.end.min(p.flow.byte(ink_end));
                let mut seg_cell_end = ci;
                while seg_cell_end < ink_end && cells[seg_cell_end].byte() < seg_end_byte {
                    seg_cell_end += 1;
                }
                let mut gi = 0usize;
                while gi < run_glyphs.len() {
                    let cl = run_glyphs[gi].cluster;
                    let cl_byte = cl as usize;
                    while ci < seg_cell_end && cells[ci].byte() < cl_byte {
                        ci += 1;
                    }
                    let mut g_end = gi + 1;
                    while g_end < run_glyphs.len() && run_glyphs[g_end].cluster == cl {
                        g_end += 1;
                    }
                    let source_end = if g_end < run_glyphs.len() {
                        let next_byte = run_glyphs[g_end].cluster as usize;
                        let mut next_ci = ci + 1;
                        while next_ci < seg_cell_end && cells[next_ci].byte() < next_byte {
                            next_ci += 1;
                        }
                        p.flow.source_end(next_ci - 1)
                    } else {
                        p.flow.source_end(seg_cell_end - 1)
                    };
                    let source = p.flow.source_start(ci)..source_end;
                    let mut cluster_adv = 0.;
                    let mut g_inline = pen;
                    for glyph in &run_glyphs[gi..g_end] {
                        let advance = f64::from(glyph.advance);
                        glyphs.push(PlacedGlyph {
                            glyph: glyph.clone(),
                            source: source.clone(),
                            font,
                            inline: unit(g_inline, Rounding::Trunc),
                            baseline,
                        });
                        g_inline += advance;
                        cluster_adv += advance;
                    }
                    pen += cluster_adv;
                    gi = g_end;
                }
                ci = seg_cell_end;
            }
        } else {
            let mut seg_cell_end = ink_end;
            let first_byte = p.flow.byte(self.first);
            for (r_idx, indices) in slices.iter().rev() {
                let cache = &p.runs[*r_idx];
                let font = cache.font;
                let run_glyphs = &cache.glyphs[indices.clone()];
                let seg_start_byte = cache.run.bytes.start.max(first_byte);
                let mut seg_cell_start = seg_cell_end;
                while seg_cell_start > self.first
                    && cells[seg_cell_start - 1].byte() >= seg_start_byte
                {
                    seg_cell_start -= 1;
                }
                let mut cluster_end = seg_cell_end;
                let mut ci = seg_cell_end;
                let mut gi = 0usize;
                while gi < run_glyphs.len() {
                    let cl = run_glyphs[gi].cluster;
                    let cl_byte = cl as usize;
                    while ci > seg_cell_start && cells[ci - 1].byte() >= cl_byte {
                        ci -= 1;
                    }
                    let mut g_end = gi + 1;
                    while g_end < run_glyphs.len() && run_glyphs[g_end].cluster == cl {
                        g_end += 1;
                    }
                    let source = p.flow.source_start(ci)..p.flow.source_end(cluster_end - 1);
                    let mut cluster_adv = 0.;
                    let mut g_inline = pen;
                    for glyph in &run_glyphs[gi..g_end] {
                        let advance = f64::from(glyph.advance);
                        glyphs.push(PlacedGlyph {
                            glyph: glyph.clone(),
                            source: source.clone(),
                            font,
                            inline: unit(g_inline, Rounding::Trunc),
                            baseline,
                        });
                        g_inline += advance;
                        cluster_adv += advance;
                    }
                    pen += cluster_adv;
                    cluster_end = ci;
                    gi = g_end;
                }
                seg_cell_end = seg_cell_start;
            }
        }
        let used = precomputed_used.unwrap_or(pen - self.origin);
        let mut typed = unit(used, Rounding::Ceil);
        if fits(used, self.available) {
            typed = typed.min(unit(self.available.max(0.), Rounding::Trunc));
        }
        let line = Line {
            bytes: p.flow.byte(self.start)..self.b.byte(),
            source: p.flow.source_start(self.start)..p.flow.source_end(self.end - 1),
            block: self.block,
            origin: unit(aligned, Rounding::Trunc),
            height: unit(ascent + descent, Rounding::Ceil),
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
            text_ranges: Vec::new(),
            atomics: Vec::new(),
            pieces: Vec::new(),
            shape_failure: None,
        };
        Some(Poll::Ready((line, used)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint_slow(
        p: &Prepared,
        start: usize,
        b: BreakPoint,
        origin: f64,
        available: f64,
        shaper: &mut dyn Shaper,
    ) -> (Line, f64) {
        let p = p.as_ref();
        let mut job = PaintJob::new(p, start, b, LayoutUnit::ZERO, origin, available);
        job.synchronous = true;
        // Bypass fast path by stepping the state machine directly.
        while job.find_ends(p) {}
        loop {
            if job.step(p, shaper) == Poll::Ready(true) {
                return job.finish(p);
            }
        }
    }

    #[test]
    fn fast_ltr_paint_and_intrinsic_match_full_state_machine() {
        let samples = [
            (
                Direction::Ltr,
                "The quick brown fox jumps over the lazy dog near the river bank.",
            ),
            (Direction::Ltr, "SingleWord"),
            (
                Direction::Ltr,
                "Tabs? No, plain punctuation: (hello), [world], {123.45}!",
            ),
            (
                Direction::Ltr,
                "Mixed LTR with Arabic مرحبا بالعالم and back to English 2026.",
            ),
            (
                Direction::Ltr,
                "日本語の段落も禁則処理と約物の詰めを含めて折り返されます。",
            ),
            (
                Direction::Rtl,
                "يدعم المحرك تشكيل النصوص العربية من اليمين إلى اليسار مع الحركات والروابط بدقة كاملة.",
            ),
            (
                Direction::Rtl,
                "טקסט בעברית מוצג מימין לשמאל עם סידור דו-כיווני מדויק בכל רוחב עמודה.",
            ),
        ];
        for (dir, text) in samples {
            for align in [
                TextAlign::Left,
                TextAlign::Start,
                TextAlign::Center,
                TextAlign::Right,
                TextAlign::End,
                TextAlign::Justify,
            ] {
                for indent in [LayoutUnit::ZERO, LayoutUnit::from_raw(12 * 64)] {
                    let mut shaper = DeterministicShaper { em: 14. };
                    let style = TextStyle {
                        text_align: align,
                        ..Default::default()
                    };
                    let settings = Settings {
                        width: LayoutUnit::from_raw(180 * 64),
                        indent,
                        direction: dir,
                        ..Default::default()
                    };
                    let p = Prepared::new(&Items::plain(text), &[style], settings, &mut shaper)
                        .unwrap();
                    // Verify fast `layout` lines match slow `paint_slow` bit-for-bit.
                    let lines = p.layout(&mut shaper, None);
                    for line in &lines {
                        let start = p.flow.index(line.bytes.start);
                        let b = *p
                            .breaks
                            .iter()
                            .find(|b| b.byte() == line.bytes.end)
                            .unwrap();
                        let line_indent = if start == 0 { indent.to_f64() } else { 0. };
                        let avail = p.settings.width.to_f64() - line_indent;
                        let (mut slow, _) =
                            paint_slow(&p, start, b, line_indent, avail, &mut shaper);
                        slow.block = line.block;
                        assert_eq!(line, &slow, "align={align:?} indent={indent:?} text={text}");
                    }
                    // Verify fast `min_content_width` & `max_content_width` match slow `paint_slow`.
                    for is_min in [false, true] {
                        let fast_w = if is_min {
                            p.min_content_width(&mut shaper)
                        } else {
                            p.max_content_width(&mut shaper)
                        };
                        let mut slow_max: f64 = 0.;
                        let mut start = 0;
                        for &b in &p.breaks {
                            let end = p.flow.index(b.byte());
                            let st = &p.styles[p.flow.style(end - 1)];
                            let ordinary = b.kind != BreakKind::Emergency
                                || st.overflow_wrap == OverflowWrap::Anywhere
                                || st.word_break == WordBreak::BreakWord;
                            if !(matches!(b.kind, BreakKind::Forced | BreakKind::End)
                                || is_min && ordinary)
                            {
                                continue;
                            }
                            let seg_indent = if start == 0 { indent.to_f64() } else { 0. };
                            let (ln, used) = paint_slow(&p, start, b, seg_indent, 0., &mut shaper);
                            let contrib = if is_min && unit(used, Rounding::Ceil) == ln.used {
                                p.minimum_line_width(&ln).to_f64()
                            } else {
                                used
                            };
                            slow_max = slow_max.max(seg_indent + contrib);
                            start = end;
                        }
                        assert_eq!(
                            fast_w,
                            unit(slow_max, Rounding::Ceil),
                            "intrinsic min={is_min} align={align:?} text={text}"
                        );
                    }
                }
            }
        }
    }
}
