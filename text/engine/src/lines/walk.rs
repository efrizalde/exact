//! Single-breaker glyphless line walking and exact shrink-wrap width solver
//! (`LLP 1186.004` D2 & D4).
//!
//! Shares `Measure::through`, `classify_candidate`, and `simple_ltr_line_range`
//! directly with `LineJob` and `PaintJob::try_paint_simple_ltr` (`P11`).
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

/// Position of a glyphless line walk inside a `PreparedCore`'s cell flow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineCursor {
    pub cell: usize,
}

/// Metrics and byte/source bounds of one broken line without materializing
/// `Vec<PlacedGlyph>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineRange {
    pub cells: (usize, usize),
    pub bytes: (usize, usize),
    pub source: (usize, usize),
    pub used: LayoutUnit,
    pub height: LayoutUnit,
    pub baseline: LayoutUnit,
    pub forced: bool,
    pub next: LineCursor,
}

impl LineRange {
    pub(super) fn measured(
        flow: &Flow,
        cells: Range<usize>,
        point: BreakPoint,
        used: LayoutUnit,
        height: LayoutUnit,
        baseline: LayoutUnit,
    ) -> Self {
        let Range { start, end } = cells;
        Self {
            cells: (start, end),
            bytes: (flow.byte(start), point.byte()),
            source: (flow.source_start(start), flow.source_end(end - 1)),
            used,
            height,
            baseline,
            forced: point.kind == BreakKind::Forced,
            next: LineCursor { cell: end },
        }
    }
}

/// Aggregate vertical and inline dimensions of a walked paragraph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextBlockMetrics {
    pub line_count: usize,
    pub height: LayoutUnit,
    pub max_line_width: LayoutUnit,
}

/// Statically distinguishes authoritative exact walks from shaper-free
/// non-authoritative estimates (`P13`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkOutcome<T> {
    Exact(T),
    Estimated(T),
}

impl<T> WalkOutcome<T> {
    #[inline(always)]
    pub fn is_exact(&self) -> bool {
        matches!(self, Self::Exact(_))
    }

    #[inline(always)]
    pub fn into_inner(self) -> T {
        match self {
            Self::Exact(v) | Self::Estimated(v) => v,
        }
    }
}

/// Returned by `PreparedCore::tight_width_exact` when no shaper was provided
/// and a probed line cannot be proven exact from cached prefix advances (`P13`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TightWidthNeedsShaper;

struct ScanSummary {
    last_idx: usize,
    end: usize,
    point: BreakPoint,
    last_used: f64,
    choice_count: usize,
    has_earlier: bool,
    wrap_newline: bool,
}

/// Zero-alloc single-pass candidate scan sharing `Measure::through` and
/// `classify_candidate` with `LineJob::candidate` (`P11`).
fn scan_summary_from(
    p: PreparedRef<'_>,
    start: usize,
    break_hint: usize,
    origin: f64,
    width: f64,
) -> ScanSummary {
    let mut scan = Scan {
        measure: Measure::new(p, start, origin),
        origin,
        width,
        next: p.first_break(start, break_hint),
        leading: p.leading(start),
        measuring: false,
        seen: [false; 2],
    };
    let mut first = [None; 2];
    let mut last = [None; 2];
    let mut counts = [0; 2];
    let Poll::Ready(wrap_newline) = scan.collect(
        p,
        &mut Budget::new(u32::MAX),
        #[cfg(test)]
        &mut AtomicBreakWork::default(),
        |emergency, i, b, used| {
            let k = usize::from(emergency);
            first[k].get_or_insert(i);
            last[k] = Some((i, used, b));
            counts[k] += 1;
        },
    ) else {
        unreachable!("unlimited line scan budget")
    };
    let choice = usize::from(last[0].is_none());
    let (last_idx, last_used, mut point) = last[choice].expect("at least one break candidate");
    let choice_count = counts[choice];
    let has_earlier = first[1]
        .zip(first[0])
        .is_some_and(|(emergency, regular)| emergency < regular);
    let mut end = p.flow.index(point.byte());
    if wrap_newline {
        end -= 1;
        point = BreakPoint::new(p.flow.byte(end), BreakKind::Soft);
    }
    ScanSummary {
        last_idx,
        end,
        point,
        last_used,
        choice_count,
        has_earlier,
        wrap_newline,
    }
}

fn line_to_range(flow: &Flow, line: &Line) -> LineRange {
    let start = flow.index(line.bytes.start);
    let end = flow.index(line.bytes.end);
    LineRange {
        cells: (start, end),
        bytes: (line.bytes.start, line.bytes.end),
        source: (line.source.start, line.source.end),
        used: line.used,
        height: line.height,
        baseline: line.baseline,
        forced: line.forced,
        next: LineCursor { cell: end },
    }
}

impl PreparedCore {
    fn query_settings(&self, offer: LineOffer) -> Settings {
        Settings {
            width: offer.width,
            indent: offer.indent,
            tab_size: self.tab_size,
            direction: self.direction,
            joining: self.joining,
            vertical_calc: self.vertical_calc(),
            #[cfg(debug_assertions)]
            omitted: None,
        }
    }

    /// Walks one exact line starting at `cursor` using the single authoritative
    /// break-selection core (`P11`).
    ///
    /// Fires the zero-allocation, zero-shaper fast path strictly on the proven
    /// Wave 9 simple-LTR cached subset (`paint/fast.rs`); all other lines run
    /// `LineJob`'s exact `PaintJob` / `Attempt::Probe` refit without double
    /// shaping.
    pub fn next_line_exact(
        &self,
        cursor: &mut LineCursor,
        offer: LineOffer,
        shaper: &mut dyn Shaper,
    ) -> Option<LineRange> {
        self.next_line(cursor, offer, Some(shaper))
            .map(WalkOutcome::into_inner)
    }

    /// Walks one line without a `Shaper`. Returns `WalkOutcome::Exact` strictly
    /// when the line is proven exact under the Wave 9 simple-LTR cached subset
    /// (`self.shaper_caps`); otherwise returns `WalkOutcome::Estimated` (`P13`).
    pub fn next_line_fast(
        &self,
        cursor: &mut LineCursor,
        offer: LineOffer,
    ) -> Option<WalkOutcome<LineRange>> {
        self.next_line(cursor, offer, None)
    }

    fn next_line(
        &self,
        cursor: &mut LineCursor,
        offer: LineOffer,
        mut shaper: Option<&mut (dyn Shaper + '_)>,
    ) -> Option<WalkOutcome<LineRange>> {
        let start = cursor.cell;
        if start >= self.flow.cells.len() {
            return None;
        }
        let settings = self.query_settings(offer);
        let p = PreparedRef {
            core: self,
            settings: &settings,
            filter: offer.filter,
        };
        let indent = if start == 0 {
            offer.indent.to_f64()
        } else {
            0.
        };
        let width = offer.width.to_f64() - indent;
        let summary = scan_summary_from(p, start, usize::MAX, indent, width);
        Some(self.resolve_line_after_scan(p, cursor, indent, width, &summary, &mut shaper))
    }

    /// Walks all lines of the paragraph at `offer`, invoking `on_line` for each
    /// line and returning aggregate block metrics.
    ///
    /// With `shaper = Some(_)`, always returns `WalkOutcome::Exact`.
    /// With `shaper = None`, returns `WalkOutcome::Exact` iff every line was
    /// proven exact without shaping, and `WalkOutcome::Estimated` otherwise.
    pub fn walk_line_ranges(
        &self,
        offer: LineOffer,
        mut shaper: Option<&mut (dyn Shaper + '_)>,
        mut on_line: impl FnMut(LineRange),
    ) -> WalkOutcome<TextBlockMetrics> {
        let mut cursor = LineCursor::default();
        let mut metrics = TextBlockMetrics::default();
        let mut all_exact = true;
        if self.flow.cells.is_empty() {
            return WalkOutcome::Exact(metrics);
        }
        let settings = self.query_settings(offer);
        let p = PreparedRef {
            core: self,
            settings: &settings,
            filter: offer.filter,
        };
        let uniform_height_baseline = if self.metrics.is_empty() {
            Some(self.plain_metrics(0..0))
        } else if self.runs.len() == 1 {
            Some(self.plain_metrics(0..1))
        } else {
            None
        };
        let can_use_prefix_exact = self.plain_prefix_header
            && offer.filter == BreakFilter::Layout
            && shaper
                .as_ref()
                .is_none_or(|sh| sh.capabilities() == self.shaper_caps);
        let mut break_cursor = 0usize;
        let mut run_cursor = 0usize;
        let mut prev_was_emergency = false;
        while cursor.cell < self.flow.cells.len() {
            let start = cursor.cell;
            let indent = if start == 0 {
                offer.indent.to_f64()
            } else {
                0.
            };
            let width = offer.width.to_f64() - indent;
            let summary = scan_summary_from(p, start, break_cursor, indent, width);
            let b = summary.point;
            let end = summary.end;
            if !summary.wrap_newline {
                break_cursor = summary.last_idx + 1;
            }

            let line_edge_safe = |first_byte: usize, last_byte: usize, rc: &mut usize| -> bool {
                if self.soft_breaks_prefix_exact
                    && !prev_was_emergency
                    && b.kind != BreakKind::Emergency
                {
                    return true;
                }
                while *rc < self.runs.len() && self.runs[*rc].run.bytes.end <= first_byte {
                    *rc += 1;
                }
                if !self
                    .runs
                    .get(*rc)
                    .is_some_and(|c| safe_line_edge(c, first_byte))
                {
                    return false;
                }
                let mut er = *rc;
                while er < self.runs.len() && self.runs[er].run.bytes.end < last_byte {
                    er += 1;
                }
                self.runs
                    .get(er)
                    .is_some_and(|c| safe_line_edge(c, last_byte))
            };

            let mut used_prefix_fast = false;
            let outcome = if can_use_prefix_exact && !summary.wrap_newline {
                let first = self.trim_start_at(start).min(end);
                let fit_end = self.trim_end_at(end).max(first);
                let used = summary.last_used;
                let scaled = used * 64.0;
                #[cfg(not(exact_core_no_std))]
                let rounded = scaled.round();
                #[cfg(exact_core_no_std)]
                let rounded = libm::round(scaled);
                let first_byte = self.flow.byte(first);
                let last_byte = self.flow.byte(fit_end);
                let ulp_safe = first < fit_end
                    && (scaled - rounded).abs() > 1e-7
                    && (used - width).abs() > 1e-7
                    && (fits(used, width) || (summary.choice_count == 1 && !summary.has_earlier))
                    && line_edge_safe(first_byte, last_byte, &mut run_cursor);
                if ulp_safe {
                    let (height, baseline) = if let Some(hb) = uniform_height_baseline {
                        hb
                    } else {
                        while run_cursor < self.runs.len()
                            && self.runs[run_cursor].run.bytes.end <= first_byte
                        {
                            run_cursor += 1;
                        }
                        let runs = (run_cursor..self.runs.len())
                            .take_while(|&r| self.runs[r].run.bytes.start < last_byte);
                        self.plain_metrics(runs)
                    };
                    let range = LineRange::measured(
                        &self.flow,
                        start..end,
                        b,
                        line_width(used, width),
                        height,
                        baseline,
                    );
                    cursor = range.next;
                    used_prefix_fast = true;
                    WalkOutcome::Exact(range)
                } else {
                    self.resolve_line_after_scan(
                        p,
                        &mut cursor,
                        indent,
                        width,
                        &summary,
                        &mut shaper,
                    )
                }
            } else {
                self.resolve_line_after_scan(p, &mut cursor, indent, width, &summary, &mut shaper)
            };
            prev_was_emergency = !used_prefix_fast || b.kind == BreakKind::Emergency;
            let range = match outcome {
                WalkOutcome::Exact(r) => r,
                WalkOutcome::Estimated(r) => {
                    all_exact = false;
                    r
                }
            };
            metrics.line_count += 1;
            metrics.height = metrics.height.add(range.height);
            metrics.max_line_width = metrics.max_line_width.max(range.used);
            on_line(range);
        }
        if all_exact {
            WalkOutcome::Exact(metrics)
        } else {
            WalkOutcome::Estimated(metrics)
        }
    }

    fn resolve_line_after_scan(
        &self,
        p: PreparedRef<'_>,
        cursor: &mut LineCursor,
        indent: f64,
        width: f64,
        summary: &ScanSummary,
        shaper: &mut Option<&mut (dyn Shaper + '_)>,
    ) -> WalkOutcome<LineRange> {
        let start = cursor.cell;
        let end = summary.end;
        let b = summary.point;
        let caps = shaper
            .as_ref()
            .map_or(self.shaper_caps, |sh| sh.capabilities());
        if let Some((range, used)) =
            paint::fast::simple_ltr_line_range(p, start, b, indent, width, caps)
        {
            if fits(used, width) || (summary.choice_count == 1 && !summary.has_earlier) {
                *cursor = range.next;
                return WalkOutcome::Exact(range);
            }
        }
        if let Some(sh) = shaper.as_deref_mut() {
            let mut job = LineJob {
                start,
                continuation: start > 0,
                synchronous: true,
                ..LineJob::default()
            };
            let line = loop {
                match job.next_ref(p, sh, None, &mut Budget::new(u32::MAX)) {
                    Poll::Ready(Some(line)) => break line,
                    Poll::Ready(None) => unreachable!("non-empty line"),
                    Poll::Pending => continue,
                }
            };
            let range = line_to_range(&self.flow, &line);
            *cursor = range.next;
            return WalkOutcome::Exact(range);
        }
        let (height, baseline) = self.plain_metrics(0..0);
        let range = LineRange::measured(
            &self.flow,
            start..end,
            b,
            line_width(summary.last_used, width),
            height,
            baseline,
        );
        *cursor = range.next;
        WalkOutcome::Estimated(range)
    }

    /// Measures total line count, block height, and widest line width at `offer`.
    #[inline]
    pub fn measure_block(
        &self,
        offer: LineOffer,
        shaper: Option<&mut (dyn Shaper + '_)>,
    ) -> WalkOutcome<TextBlockMetrics> {
        self.walk_line_ranges(offer, shaper, |_| {})
    }

    fn probe_exact(
        &self,
        w: LayoutUnit,
        shaper: Option<&mut (dyn Shaper + '_)>,
    ) -> Result<TextBlockMetrics, TightWidthNeedsShaper> {
        match self.measure_block(LineOffer::width(w), shaper) {
            WalkOutcome::Exact(m) => Ok(m),
            WalkOutcome::Estimated(_) => Err(TightWidthNeedsShaper),
        }
    }

    /// Exact shrink-wrap width solver (`LLP 1186.004` D4): finds the minimum
    /// width `w <= max_width` (to within `precision`) that preserves the line
    /// count at `max_width` without introducing overflow.
    ///
    /// Returns `Err(TightWidthNeedsShaper)` when `shaper` is `None` and any
    /// probed width cannot be proven exact from cached prefix advances (`P13`).
    pub fn tight_width_exact(
        &self,
        max_width: LayoutUnit,
        precision: LayoutUnit,
        mut shaper: Option<&mut (dyn Shaper + '_)>,
    ) -> Result<LayoutUnit, TightWidthNeedsShaper> {
        if self.flow.cells.is_empty() {
            return Ok(LayoutUnit::ZERO);
        }
        let precision = precision.max(LayoutUnit::from_raw(1));
        let max_width = max_width.max(LayoutUnit::ZERO);
        let mut measure = |w| self.probe_exact(w, shaper.as_deref_mut());
        let base = measure(max_width)?;
        let single = base.line_count <= 1;
        let overflow = base.max_line_width > max_width;
        if single && overflow {
            return Ok(max_width);
        }
        let mut accepts = |w| -> Result<_, TightWidthNeedsShaper> {
            let m = measure(w)?;
            let limit = if overflow { base.max_line_width } else { w };
            Ok(m.line_count <= base.line_count && m.max_line_width <= limit)
        };
        let mut hi = max_width;
        if base.max_line_width < hi && accepts(base.max_line_width)? {
            hi = base.max_line_width;
        }
        // FIT_ALLOWANCE can keep a single line intact just below its width.
        // Try a whole pixel less before widening the search to zero.
        let mut lo = if single {
            LayoutUnit::from_raw(hi.raw().saturating_sub(LayoutUnit::SCALE))
        } else {
            LayoutUnit::ZERO
        };
        if accepts(lo)? {
            if lo == LayoutUnit::ZERO || accepts(LayoutUnit::ZERO)? {
                return Ok(LayoutUnit::ZERO);
            }
            lo = LayoutUnit::ZERO;
        }
        while hi.raw() - lo.raw() > precision.raw() {
            let mid = LayoutUnit::from_raw(lo.raw() + (hi.raw() - lo.raw()) / 2);
            if accepts(mid)? {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        Ok(hi)
    }
}
