#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{
    bidi,
    itemize::{self, Itemization},
    items::*,
    linebreak::{for_flow, BreakKind, BreakState},
    shaping::{self, CachedRun, Joining},
    whitespace,
};
use core::{ops::Range, task::Poll};
use exact_layout::*;
use exact_text_tables::line_break_class;
mod balance;
mod prepared;
pub(crate) use prepared::PreparedRef;
pub use prepared::{BreakFilter, BreakPoint, EditState, LineOffer, Prepared, PreparedCore};
mod prepare;
pub use prepare::Preparation;
mod hyphen;
use hyphen::SpacedHyphen;
mod paint;
mod pieces;
mod walk;
pub use balance::{BalancePolicy, BalanceSearch, BalanceSelector, BalancedLines};
pub use exact_layout::{fits, FIT_ALLOWANCE};
pub use hyphen::{following, Following};
pub use walk::{LineCursor, LineRange, TextBlockMetrics, TightWidthNeedsShaper, WalkOutcome};
pub type Exclusions<'a> = dyn Fn(LayoutUnit, LayoutUnit) -> Vec<(LayoutUnit, LayoutUnit)> + 'a;
pub(crate) fn unit(px: f64, r: Rounding) -> LayoutUnit {
    LayoutUnit::saturating_from_f64(px, r).expect("defined layout length")
}
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub width: LayoutUnit,
    pub indent: LayoutUnit,
    pub tab_size: f64,
    pub direction: Direction,
    pub joining: Joining,
    /// The `calc()` expressions of the paragraph's vertical alignments, by
    /// the `CalcId` its styles carry.
    pub vertical_calc: alloc::rc::Rc<[CalcExpression]>,
    /// A part of the place rule this development paragraph leaves out.
    #[cfg(debug_assertions)]
    pub omitted: Option<PlaceRule>,
}
impl Settings {
    /// Whether the paragraph applies a part of the place rule: always, but
    /// in a development paragraph that leaves it out.
    #[inline(always)]
    pub(crate) fn applies(&self, rule: PlaceRule) -> bool {
        #[cfg(debug_assertions)]
        {
            self.omitted != Some(rule)
        }
        #[cfg(not(debug_assertions))]
        {
            let _ = rule;
            true
        }
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            width: LayoutUnit::MAX,
            indent: LayoutUnit::ZERO,
            tab_size: 8.,
            direction: Direction::Ltr,
            joining: Joining::WholeRun,
            vertical_calc: alloc::rc::Rc::new([]),
            #[cfg(debug_assertions)]
            omitted: None,
        }
    }
}
impl Settings {
    fn admit(
        &mut self,
        styles: &[TextStyle],
        basis: Option<LayoutUnit>,
        calc: Option<&CalcTable>,
    ) -> Result<(), LayoutRefusal> {
        for (i, style) in styles.iter().enumerate() {
            self.admit_style(style, i == 0)?;
        }
        self.resolve_indent(styles, basis, calc)
    }
    fn admit_style(&self, style: &TextStyle, root: bool) -> Result<(), LayoutRefusal> {
        let writing = Writing {
            direction: self.direction,
            ..Default::default()
        };
        if let Some(name) = style
            .properties
            .as_ref()
            .and_then(|p| p.unsupported(style, root.then_some(writing)))
        {
            return Err(LayoutRefusal::UnlinkedSolver(name));
        }
        Ok(())
    }
    fn resolve_indent(
        &mut self,
        styles: &[TextStyle],
        basis: Option<LayoutUnit>,
        calc: Option<&CalcTable>,
    ) -> Result<(), LayoutRefusal> {
        if let Some(properties) = styles.first().and_then(|s| s.properties.as_ref()) {
            if properties.indent != TextIndent::default() {
                self.indent = properties.resolve_indent(basis, calc)?;
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedGlyph {
    pub glyph: Glyph,
    pub source: Range<usize>,
    pub font: FontId,
    pub inline: LayoutUnit,
    pub baseline: LayoutUnit,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedAtomic {
    pub node: NodeKey,
    pub source: Range<usize>,
    pub inline: LayoutUnit,
    pub top: LayoutUnit,
    pub size: LayoutSize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedInline {
    pub node: NodeKey,
    pub style: usize,
    pub inline: LayoutUnit,
    pub width: LayoutUnit,
    pub baseline: LayoutUnit,
    /// The piece carries the box's physical left and right decorations.
    pub edges: [bool; 2],
    /// A culled box's rectangle that is a descendant box's border area:
    /// that box, whose padding and border give the block-axis extent.
    pub extent_of: Option<NodeKey>,
    /// A culled box's rectangle that is an atomic inline's border box: its
    /// top from the line box's top and its height.
    pub atomic: Option<[LayoutUnit; 2]>,
}
/// A selection interval anchored to the visual pen that precedes it.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedTextRange {
    pub byte: usize,
    pub range: LineTextRange,
    /// Number of glyphs already painted at this point in visual order.
    pub glyphs_before: usize,
    /// Advance from the previous glyph or interval end, or from the line origin.
    pub gap: LayoutUnit,
    /// Advance assigned by the logical tab stop before visual reordering.
    pub advance: LayoutUnit,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub bytes: Range<usize>,
    pub source: Range<usize>,
    pub block: LayoutUnit,
    pub origin: LayoutUnit,
    pub height: LayoutUnit,
    pub baseline: LayoutUnit,
    pub used: LayoutUnit,
    /// Available inline advance after exclusions and indent.
    pub available: LayoutUnit,
    /// Inline extent including the shaped ranges' outward snapping.
    pub scrollable_width: LayoutUnit,
    /// Full-fragment selection and the signed scroll advance of its text run.
    pub selection_extension: Option<(LineSelectionExtension, LayoutUnit)>,
    /// Flow byte of the soft hyphen for which paint chose a glyph.
    pub discretionary: Option<usize>,
    pub forced: bool,
    pub empty_inline_line: bool,
    /// The inline interval of the line's hanging white space (CSS Text 3
    /// §4.1.3), which takes no part in scrollable overflow.
    pub hanging: Option<[LayoutUnit; 2]>,
    /// `used` and the spaces that hang conditionally at a forced or final
    /// break, which count toward max-content (CSS Text 3 §4.1.3).
    pub max_content_used: LayoutUnit,
    pub shifted_baselines: bool,
    pub glyphs: Vec<PlacedGlyph>,
    /// Glyphless selection intervals and their flow bytes for relative positioning.
    pub text_ranges: Vec<PlacedTextRange>,
    pub atomics: Vec<PlacedAtomic>,
    pub pieces: Vec<PlacedInline>,
    pub shape_failure: Option<ShapeFailure>,
}
/// The partially prepared runs have the same release owner as a completed paragraph.
#[derive(Clone)]
pub struct CachedRuns {
    values: Vec<CachedRun>,
    releases: Option<exact_layout::FragmentArena>,
}
impl<'a> IntoIterator for &'a CachedRuns {
    type Item = &'a CachedRun;
    type IntoIter = core::slice::Iter<'a, CachedRun>;
    fn into_iter(self) -> Self::IntoIter {
        self.values.iter()
    }
}
impl core::fmt::Debug for CachedRuns {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.values.fmt(f)
    }
}
impl core::ops::Deref for CachedRuns {
    type Target = Vec<CachedRun>;
    fn deref(&self) -> &Self::Target {
        &self.values
    }
}
impl core::ops::DerefMut for CachedRuns {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.values
    }
}
impl Drop for CachedRuns {
    fn drop(&mut self) {
        if let Some(arena) = &self.releases {
            arena.retire_values(core::mem::take(&mut self.values));
        }
    }
}

pub(crate) fn height(m: FontMetrics, s: &TextStyle) -> f64 {
    s.used_line_height().map_or(
        f64::from(m.ascent) + f64::from(m.descent) + f64::from(m.line_gap),
        LayoutUnit::to_f64,
    )
}
impl Prepared {
    /// The resolved base direction of the paragraph `line` begins in. Under
    /// `unicode-bidi: plaintext` it is the direction of the paragraph's first
    /// strong character; otherwise it is the container's.
    pub fn line_direction(&self, line: &Line) -> Direction {
        if self.flow.cells.is_empty() {
            return self.settings.direction;
        }
        let idx = self.flow.index(line.bytes.start);
        if idx < self.flow.cells.len() {
            if self.base_at(idx) == 1 {
                Direction::Rtl
            } else {
                Direction::Ltr
            }
        } else {
            self.settings.direction
        }
    }
    pub fn new(
        items: &Items,
        styles: &[TextStyle],
        mut settings: Settings,
        shaper: &mut dyn Shaper,
    ) -> Result<Self, LayoutRefusal> {
        settings.admit(styles, Some(settings.width), None)?;
        Self::prepare(items, styles, settings, shaper, None)
    }
    /// Prepares a paragraph retaining incremental-edit restart checkpoints and
    /// break states in `EditState` (used by `ParagraphState` in `edit.rs`).
    pub fn new_editable(
        items: &Items,
        styles: &[TextStyle],
        mut settings: Settings,
        shaper: &mut dyn Shaper,
    ) -> Result<Self, LayoutRefusal> {
        settings.admit(styles, Some(settings.width), None)?;
        Self::prepare_editable(items, styles, settings, shaper, None)
    }
    /// Prepare computed paragraph inputs with the owning tree's percentage basis and calculations.
    pub fn try_new(
        items: &Items,
        styles: &[TextStyle],
        mut settings: Settings,
        shaper: &mut dyn Shaper,
        basis: Option<LayoutUnit>,
        calc: &CalcTable,
    ) -> Result<Self, LayoutRefusal> {
        settings.admit(styles, basis, Some(calc))?;
        Self::prepare(items, styles, settings, shaper, None)
    }
    pub fn max_content_width(&self, shaper: &mut dyn Shaper) -> LayoutUnit {
        self.intrinsic(false, shaper)
    }
    pub fn min_content_width(&self, shaper: &mut dyn Shaper) -> LayoutUnit {
        self.intrinsic(true, shaper)
    }
    /// A word cut from one shaped text run uses the distance between
    /// its two rounded advances in that run for its minimum contribution.
    #[inline(always)]
    pub fn minimum_line_width(&self, line: &Line) -> LayoutUnit {
        self.minimum_segment_width(
            self.flow.index(line.bytes.start),
            self.flow.index(line.bytes.end),
            line.used,
        )
    }
    #[inline(always)]
    fn minimum_segment_width(&self, start: usize, end: usize, used_unit: LayoutUnit) -> LayoutUnit {
        let [run] = self.runs.as_slice() else {
            return used_unit;
        };
        let first = self.trim_start_at(start);
        let end = self.trim_end_at(end);
        if first >= end
            || self.flow.byte(first) < run.run.bytes.start
            || self.flow.byte(end) > run.run.bytes.end
            || !self.tabs().is_empty()
            || !self.edge_prefix().is_empty()
            || run.run.level.0 & 1 != 0
        {
            return used_unit;
        }
        let scale = f64::from(LayoutUnit::SCALE);
        let run_start = self.prefix[self.flow.index(run.run.bytes.start)];
        let start = (self.prefix[first] - run_start) * scale;
        let end = (self.prefix[end] - run_start) * scale;
        // Rounding the two ends can save one unit. A reshaped segment
        // or a line with another contribution keeps its measured width.
        let measured = f64::from(used_unit.raw());
        #[cfg(not(exact_core_no_std))]
        let ceil = |v: f64| v.ceil();
        #[cfg(exact_core_no_std)]
        let ceil = libm::ceil;
        if ceil(end - start) == measured && ceil(end) - ceil(start) < measured {
            used_unit - LayoutUnit::from_raw(1)
        } else {
            used_unit
        }
    }
    fn try_intrinsic_segment(
        &self,
        start: usize,
        end: usize,
        b: BreakPoint,
        indent: f64,
        min: bool,
        caps: exact_layout::ShaperCapabilities,
    ) -> Option<f64> {
        if b.byte() < self.flow.text.len()
            && end > start
            && self.flow.cells[end - 1].ch() == '\u{ad}'
        {
            return None;
        }
        let first = self.trim_start_at(start).min(end);
        let trimmed = self.trim_end_at(end).max(first);
        let mut ink_end = end;
        while ink_end > trimmed {
            let c = self.flow.cells[ink_end - 1];
            if c.is_forced_break()
                || whitespace::phase_two(self.styles[self.flow.style(ink_end - 1)].white_space)
                    != whitespace::Trailing::Hang
            {
                ink_end -= 1;
            } else {
                break;
            }
        }
        // Spaces before a forced or final break hang conditionally: they
        // count toward max-content only (CSS Text 3 §4.1.3).
        let fit_end = if min { trimmed } else { ink_end };
        if first >= fit_end {
            return Some(0.);
        }
        let first_byte = self.flow.byte(first);
        let last_byte = self.flow.byte(ink_end);
        let fit_end_byte = self.flow.byte(fit_end);
        let mut r = self.runs.partition_point(|r| r.run.bytes.end <= first_byte);
        let mut x = indent;
        while let Some(cache) = self.runs.get(r).filter(|c| c.run.bytes.start < last_byte) {
            r += 1;
            let range = cache.run.bytes.start.max(first_byte)..cache.run.bytes.end.min(last_byte);
            if range.is_empty() {
                continue;
            }
            let run_start = self.flow.index(range.start);
            let run_end = self.flow.index(range.end);
            let alone = run_end == run_start + 1;
            let start_cell = self.flow.cells[run_start];
            if alone && start_cell.is_atomic() {
                if run_start < fit_end {
                    x += self.flow.atomic(run_start).unwrap().width.to_f64();
                }
                continue;
            } else if start_cell.is_forced_break() || (alone && start_cell.is_empty_inline()) {
                continue;
            } else if start_cell.is_tab() {
                return None;
            }
            let joining = shaping::joining_run(&cache.run);
            let joined = |at: usize| {
                cache.run.bytes.contains(&at)
                    && at > cache.run.bytes.start
                    && !self.flow.text[..at]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_whitespace() || c == '\u{ad}')
                    && !self.flow.text[at..].starts_with(char::is_whitespace)
            };
            let edges = shaping::Edges {
                join_start: joining && joined(range.start),
                join_end: joining && joined(range.end),
                hyphen: false,
            };
            let shaping::LineSource::Cached(indices) = cache.line_source(
                &self.styles[cache.run.style],
                range,
                self.settings.joining,
                edges,
                caps,
            ) else {
                return None;
            };
            let seg_end = run_end.min(fit_end);
            if run_start >= seg_end {
                continue;
            }
            let glyphs = &cache.glyphs[indices];
            let style = &self.styles[cache.run.style];
            let has_spacing =
                style.letter_spacing != LayoutUnit::ZERO || style.word_spacing != LayoutUnit::ZERO;
            let ltr = cache.run.level.0 & 1 == 0;
            if ltr {
                let mut g_idx = 0usize;
                for i in run_start..seg_end {
                    let cell = self.flow.cells[i];
                    let mut adv = 0.;
                    while let Some(g) = glyphs.get(g_idx) {
                        if g.cluster as usize == cell.byte() {
                            adv += f64::from(g.advance);
                            g_idx += 1;
                        } else {
                            break;
                        }
                    }
                    if has_spacing && cell.is_text() {
                        adv += style.letter_spacing.to_f64();
                        if cell.ch() == ' ' {
                            adv += style.word_spacing.to_f64();
                        }
                    }
                    x += adv;
                }
                if glyphs
                    .get(g_idx)
                    .is_some_and(|g| (g.cluster as usize) < fit_end_byte)
                {
                    return None;
                }
            } else {
                let mut g_idx = glyphs.len();
                for i in run_start..seg_end {
                    let cell = self.flow.cells[i];
                    let mut adv = 0.;
                    while g_idx > 0 {
                        let g = &glyphs[g_idx - 1];
                        if g.cluster as usize == cell.byte() {
                            adv += f64::from(g.advance);
                            g_idx -= 1;
                        } else {
                            break;
                        }
                    }
                    if has_spacing && cell.is_text() {
                        adv += style.letter_spacing.to_f64();
                        if cell.ch() == ' ' {
                            adv += style.word_spacing.to_f64();
                        }
                    }
                    x += adv;
                }
                if g_idx > 0 && (glyphs[g_idx - 1].cluster as usize) < fit_end_byte {
                    return None;
                }
            }
        }
        Some(x - indent)
    }
    fn intrinsic(&self, min: bool, shaper: &mut dyn Shaper) -> LayoutUnit {
        let fast_ok = self.tabs().is_empty()
            && self.edge_prefix().is_empty()
            && self.spaced_hyphens().is_empty()
            && !self.flow.has_place
            && !self.flow.has_paint_positions
            && self.itemization.boxes.is_empty();
        let caps = shaper.capabilities();
        let mut width: f64 = 0.;
        let mut start = 0;
        for &raw_b in &self.breaks {
            let Some(b) = self.filter_break(raw_b, self.filter) else {
                continue;
            };
            let end = self.flow.index(b.byte());
            let style = &self.styles[self.flow.style(end - 1)];
            let ordinary = b.kind != BreakKind::Emergency
                || style.overflow_wrap == OverflowWrap::Anywhere
                || style.word_break == WordBreak::BreakWord;
            if !(matches!(b.kind, BreakKind::Forced | BreakKind::End)
                || min && ordinary && self.allowed(&b))
            {
                continue;
            }
            let indent = if start == 0 {
                self.settings.indent.to_f64()
            } else {
                0.
            };
            let fast = fast_ok
                .then(|| self.try_intrinsic_segment(start, end, b, indent, min, caps))
                .flatten();
            let contribution = if let Some(used) = fast {
                let mut typed = unit(used, Rounding::Ceil);
                if fits(used, 0.) {
                    typed = typed.min(LayoutUnit::ZERO);
                }
                if min && unit(used, Rounding::Ceil) == typed {
                    self.minimum_segment_width(start, end, typed).to_f64()
                } else {
                    used
                }
            } else {
                let (line, used) = self.paint(start, b, LayoutUnit::ZERO, indent, 0., shaper);
                if min && unit(used, Rounding::Ceil) == line.used {
                    self.minimum_line_width(&line).to_f64()
                } else if !min && line.max_content_used != line.used {
                    used.max(line.max_content_used.to_f64())
                } else {
                    used
                }
            };
            width = width.max(indent + contribution);
            start = end;
        }
        unit(width, Rounding::Ceil)
    }
    fn allowed(&self, b: &BreakPoint) -> bool {
        self.allowed_with(b, self.settings.joining)
    }
    pub fn job(&self) -> LineJob {
        LineJob::default()
    }
    pub(crate) fn synchronous_job(&self) -> LineJob {
        LineJob {
            synchronous: true,
            ..self.job()
        }
    }
    pub fn layout(
        &self,
        shaper: &mut dyn Shaper,
        exclusions: Option<&Exclusions<'_>>,
    ) -> Vec<Line> {
        let mut job = self.synchronous_job();
        let mut out = vec![];
        loop {
            match job.next(self, shaper, exclusions, &mut Budget::new(u32::MAX)) {
                Poll::Ready(Some(line)) => out.push(line),
                Poll::Ready(None) => break,
                Poll::Pending => continue,
            }
        }
        out
    }
}
#[derive(Clone, Copy, Debug)]
struct TabStop {
    interval: f64,
    minimum: f64,
}
impl TabStop {
    fn advance(self, x: f64) -> f64 {
        let at = unit(x, Rounding::NearestAway).to_f64();
        let mut distance = if self.interval > 0. {
            #[cfg(not(exact_core_no_std))]
            let rem = at.rem_euclid(self.interval);
            #[cfg(exact_core_no_std)]
            let rem = {
                let r = libm::fmod(at, self.interval);
                if r < 0.0 {
                    r + self.interval
                } else {
                    r
                }
            };
            self.interval - rem
        } else {
            0.
        };
        if distance < self.minimum {
            distance += self.interval;
        }
        unit(at + distance, Rounding::NearestAway).to_f64() - x
    }
}
/// Candidate ends increase monotonically. Each preserved tab is visited once per line.
pub(super) struct Measure {
    start: usize,
    settled: usize,
    next_tab: usize,
    x: f64,
    pub(super) origin: f64,
}

/// A kept separator at a level change can be the only advance that
/// overflows. Its soft opportunity survives a separate forced ending;
/// when the ending belongs to its item they break together.
pub(super) fn wrap_before_newline(
    p: PreparedRef<'_>,
    start: usize,
    end: usize,
    used: f64,
    width: f64,
) -> bool {
    if end < start + 3 || !p.settings.applies(PlaceRule::WrapBeforeNewline) {
        return false;
    }
    let newline = p.flow.cells[end - 1];
    let space = p.flow.cells[end - 2];
    newline.is_forced_break()
        && p.styles[p.flow.style(end - 1)].white_space == WhiteSpace::BreakSpaces
        && p.flow.opens_inline_at(newline.byte())
        && space.ch() == ' '
        && p.break_space_items()
            .binary_search_by_key(&(end - 1), |item| item.end)
            .is_ok()
        && p.styles[p.flow.style(end - 2)].white_space == WhiteSpace::BreakSpaces
        && p.bidi.level(end - 2) != p.bidi.level(end - 3)
        && fits(used - (p.prefix[end - 1] - p.prefix[end - 2]), width)
}

/// The atomic item's own fit starts after the closing inline edge. If that
/// edge overflows a separately shaped collapsible space, the break must rewind
/// into the preceding text before the atomic item is considered.
pub(super) fn closing_edge_overflows_before_atomic(
    p: PreparedRef<'_>,
    end: usize,
    used: f64,
    width: f64,
) -> bool {
    if end < 2
        || p.trim_end_at(end) != end - 1
        || !p.flow.cells.get(end).is_some_and(|c| c.is_atomic())
    {
        return false;
    }
    let space = p.flow.cells[end - 1];
    let edge = p.edge_width_at(end - 1).1;
    if edge <= 0.
        || space.ch() != ' '
        || whitespace::phase_two(p.styles[p.flow.style(end - 1)].white_space)
            != whitespace::Trailing::Remove
        || p.bidi.level(end - 1) == p.bidi.level(end - 2)
    {
        return false;
    }
    let through_edge = used + (p.prefix[end] - p.prefix[end - 1]);
    through_edge - edge <= width && through_edge > width
}

#[derive(Clone, Copy)]
pub(super) enum CandidateAction {
    Skip,
    Stop,
    Push {
        emergency: bool,
        stop: bool,
        wrap_newline: bool,
    },
}

/// Single shared candidate-decision rule used by both `LineJob::candidate` and
/// `PreparedCore`'s glyphless line walker (`P11`, `LLP 1186.004` D2).
#[inline]
pub(super) fn classify_candidate(
    p: PreparedRef<'_>,
    start: usize,
    end: usize,
    b: BreakPoint,
    used: f64,
    width: f64,
    has_any: bool,
    fits_line: bool,
) -> CandidateAction {
    if !fits_line && has_any {
        return CandidateAction::Stop;
    }
    if !fits_line && p.after_hanging_space_with(end, p.settings) {
        return CandidateAction::Skip;
    }
    let emergency = b.kind == BreakKind::Emergency;
    let stop = !fits_line || matches!(b.kind, BreakKind::Forced | BreakKind::End);
    let wrap_newline = stop
        && !fits_line
        && b.kind == BreakKind::Forced
        && wrap_before_newline(p, start, end, used, width);
    CandidateAction::Push {
        emergency,
        stop,
        wrap_newline,
    }
}

impl Measure {
    pub(super) fn new(p: PreparedRef<'_>, start: usize, origin: f64) -> Self {
        let start = p.trim_start_at(start);
        Self {
            start,
            settled: start,
            next_tab: p.tabs().partition_point(|t| t.0 < start),
            x: origin,
            origin,
        }
    }
    pub(super) fn through(
        &mut self,
        p: PreparedRef<'_>,
        end: usize,
        soft: bool,
        budget: &mut Budget,
    ) -> Option<f64> {
        let mut fit_end = p.trim_end_at(end).max(self.start).min(end);
        if !soft {
            fit_end = p.before_ending_places(self.start, fit_end);
        }
        let tabs = p.tabs();
        while let Some(&(i, stop)) = tabs.get(self.next_tab) {
            if i >= fit_end {
                break;
            }
            if !budget.charge(1) {
                return None;
            }
            let ew = p.edge_width_at(i);
            self.x += p.prefix[i] - p.prefix[self.settled] + ew.0;
            self.x += stop.advance(self.x) + ew.1;
            self.settled = i + 1;
            self.next_tab += 1;
        }
        let edge_prefix = p.edge_prefix();
        let removed_edge_prefix = p.removed_edge_prefix();
        let edges = edge_prefix
            .get(end)
            .map_or(0., |after| after - edge_prefix[fit_end])
            - if soft {
                removed_edge_prefix
                    .get(end)
                    .map_or(0., |after| after - removed_edge_prefix[fit_end])
            } else {
                0.
            };
        let used = self.x + (p.prefix[fit_end] - p.prefix[self.settled]) + edges - self.origin;
        // The breaker's word offer includes the possible discretionary ending.
        // An earlier word can wrap on that offer even if the settled line
        // removes the space and leaves its soft hyphen invisible.
        Some(match p.spaced_hyphen(self.start, end) {
            Some(h) => used
                .max(self.x - self.origin + (p.prefix[h.cell] - p.prefix[self.settled]) + h.width),
            None => used,
        })
    }
}
#[derive(Default)]
pub struct LineJob {
    pub(crate) start: usize,
    pub block: LayoutUnit,
    pub continuation: bool,
    break_cursor: usize,
    regular_buf: Vec<usize>,
    emergency_buf: Vec<usize>,
    scan: Option<Scan>,
    synchronous: bool,
    render: Option<Render>,
    probe_height: LayoutUnit,
    #[cfg(test)]
    paint_steps: usize,
    #[cfg(test)]
    atomic_break_work: AtomicBreakWork,
}

#[cfg(test)]
#[derive(Default)]
struct AtomicBreakWork {
    candidates: usize,
    checks: usize,
    repeat_check: bool,
}

struct Scan {
    measure: Measure,
    origin: f64,
    width: f64,
    next: usize,
    cell_cursor: usize,
    /// Where the line's first content begins: no line ends before it.
    leading: usize,
    measuring: bool,
    regular: Vec<usize>,
    emergency: Vec<usize>,
}
impl LineJob {
    pub fn next(
        &mut self,
        p: &Prepared,
        shaper: &mut dyn Shaper,
        bands: Option<&Exclusions<'_>>,
        budget: &mut Budget,
    ) -> Poll<Option<Line>> {
        self.next_ref(p.as_ref(), shaper, bands, budget)
    }
    pub(super) fn next_ref(
        &mut self,
        p: PreparedRef<'_>,
        shaper: &mut dyn Shaper,
        bands: Option<&Exclusions<'_>>,
        budget: &mut Budget,
    ) -> Poll<Option<Line>> {
        loop {
            let candidate = self.candidate(p, shaper, bands, budget);
            let Poll::Ready(Some(line)) = candidate else {
                return candidate;
            };
            if bands.is_some() && line.height > self.probe_height {
                self.probe_height = line.height;
                continue;
            }
            self.probe_height = LayoutUnit::ZERO;
            let mut next_cell = self.start;
            self.start = walk::advance_cell(&p.flow, &mut next_cell, line.bytes.end);
            self.block = self.block.add(line.height);
            self.continuation = true;
            return Poll::Ready(Some(line));
        }
    }
    fn candidate(
        &mut self,
        p: PreparedRef<'_>,
        shaper: &mut dyn Shaper,
        bands: Option<&Exclusions<'_>>,
        budget: &mut Budget,
    ) -> Poll<Option<Line>> {
        if self.start == p.flow.cells.len() {
            return Poll::Ready(None);
        }
        if self.render.is_some() {
            return self.render(p, shaper, budget);
        }
        let byte = p.flow.byte(self.start);
        while self.scan.is_none() {
            if !budget.charge(1) {
                return Poll::Pending;
            }
            let hint = self.break_cursor;
            let base_idx = if hint < p.breaks.len()
                && p.breaks[hint].byte() > byte
                && (hint == 0 || p.breaks[hint - 1].byte() <= byte)
            {
                hint
            } else {
                p.breaks.partition_point(|b| b.byte() <= byte)
            };
            let next = p.next_filtered_break(base_idx, p.filter);
            let indent = if self.continuation {
                0.
            } else {
                p.settings.indent.to_f64()
            };
            // Tab stops count from the paragraph's inline start. The line's
            // physical origin and its distance from that edge can differ
            // when a float excludes one side of a right-to-left line.
            let tab_origin = |left: LayoutUnit, right: LayoutUnit| {
                let inset = if !p.tabs().is_empty()
                    && p.base_at(self.start) == 1
                    && p.settings.applies(PlaceRule::TabRange)
                {
                    p.settings.width - right
                } else {
                    left
                };
                inset.to_f64() + indent
            };
            let mut segment = (LayoutUnit::ZERO, p.settings.width);
            if let Some(bands) = bands {
                let h = unit(height(p.strut, &p.styles[0]), Rounding::Ceil)
                    .max(LayoutUnit::from_raw(1))
                    .max(self.probe_height);
                self.probe_height = h;
                let available = bands(self.block, self.block.add(h));
                let first_b = p.filter_break(p.breaks[next], p.filter).unwrap();
                let end = p.flow.index(first_b.byte());
                if let Some(b) = available.iter().copied().find(|&(left, right)| {
                    let width = right.to_f64() - left.to_f64();
                    width >= p.settings.width.to_f64()
                        || fits(
                            Measure::new(p, self.start, tab_origin(left, right))
                                .through(p, end, false, &mut Budget::new(u32::MAX))
                                .expect("the tab count fits the paragraph index range")
                                + indent,
                            width,
                        )
                }) {
                    segment = b
                } else {
                    // Empty inline positions can stand beside the exclusion
                    // even when the first word must move below it.
                    let prefix = p.flow.cells[self.start..end]
                        .iter()
                        .take_while(|c| c.is_empty_inline())
                        .count();
                    let boundary = self.start + prefix;
                    let closed = prefix > 0 && {
                        let mut owner = p.itemization.context(boundary - 1);
                        while let Some(index) = owner {
                            let bx = &p.itemization.boxes[index];
                            if bx.cells.end > boundary {
                                break;
                            }
                            owner = bx.parent;
                        }
                        owner.is_none()
                    };
                    if let Some(&(left, right)) = available.first().filter(|_| closed) {
                        let width = (right - left).to_f64().max(0.) - indent;
                        let origin = left.to_f64() + indent;
                        let mut b = first_b;
                        if whitespace::wraps(p.styles[p.flow.style(self.start)].white_space)
                            && self.start + prefix < end
                        {
                            b = BreakPoint::new(p.flow.byte(self.start + prefix), BreakKind::Soft);
                        }
                        let mut paint =
                            paint::PaintJob::new(p, self.start, b, self.block, origin, width);
                        paint.synchronous = self.synchronous;
                        paint.tab_offset = tab_origin(left, right) - origin;
                        self.render = Some(Render {
                            wrap_newline: false,
                            tab_offset: paint.tab_offset,
                            origin,
                            width,
                            choices: vec![next],
                            earlier: vec![],
                            attempt: Attempt::Last,
                            paint: Some(paint),
                            best_line: None,
                        });
                        return self.render(p, shaper, budget);
                    }
                    self.block = self.block.add(h);
                    continue;
                }
            }
            let mut regular = core::mem::take(&mut self.regular_buf);
            regular.clear();
            let mut emergency = core::mem::take(&mut self.emergency_buf);
            emergency.clear();
            self.scan = Some(Scan {
                measure: Measure::new(p, self.start, tab_origin(segment.0, segment.1)),
                origin: segment.0.to_f64() + indent,
                width: segment.1.to_f64() - segment.0.to_f64() - indent,
                next,
                cell_cursor: self.start,
                leading: p.leading(self.start),
                measuring: false,
                regular,
                emergency,
            });
        }
        let scan = self.scan.as_mut().unwrap();
        let plain_measure = p.tabs().is_empty()
            && p.edge_prefix().is_empty()
            && p.spaced_hyphens().is_empty()
            && !p.flow.has_place
            && p.itemization.boxes.is_empty();
        let prefix_start = p.prefix[scan.measure.start];
        let wrap_newline = loop {
            let raw_b = p.breaks[scan.next];
            let Some(b) = p.filter_break(raw_b, p.filter) else {
                scan.next += 1;
                continue;
            };
            let end = walk::advance_cell(&p.flow, &mut scan.cell_cursor, b.byte());
            let i = scan.next;
            if !scan.measuring {
                if !budget.charge(1) {
                    return Poll::Pending;
                }
                if (end <= scan.leading && matches!(b.kind, BreakKind::Emergency | BreakKind::Soft))
                    || !p.allowed_with(&b, p.settings.joining)
                {
                    scan.next += 1;
                    continue;
                }
                scan.measuring = true;
            }
            let soft = matches!(b.kind, BreakKind::Soft | BreakKind::Emergency);
            let used = if plain_measure {
                let fit_end = p.trim_end_at(end).max(scan.measure.start).min(end);
                (scan.measure.origin + (p.prefix[fit_end] - prefix_start)) - scan.measure.origin
            } else {
                let Some(u) = scan.measure.through(p, end, soft, budget) else {
                    return Poll::Pending;
                };
                u
            };
            scan.measuring = false;
            scan.next += 1;
            let width = scan.width + FIT_ALLOWANCE;
            let mut fits_line = fits(used, scan.width);
            if fits_line && soft {
                #[cfg(test)]
                {
                    self.atomic_break_work.candidates += 1;
                    self.atomic_break_work.checks += 1;
                    if self.atomic_break_work.repeat_check {
                        self.atomic_break_work.checks += 1;
                        core::hint::black_box(closing_edge_overflows_before_atomic(
                            p, end, used, width,
                        ));
                    }
                    fits_line = !closing_edge_overflows_before_atomic(p, end, used, width);
                }
                #[cfg(not(test))]
                if !plain_measure {
                    fits_line = !closing_edge_overflows_before_atomic(p, end, used, width);
                }
            }
            let has_any = !scan.regular.is_empty() || !scan.emergency.is_empty();
            match classify_candidate(p, self.start, end, b, used, scan.width, has_any, fits_line) {
                CandidateAction::Stop => break false,
                CandidateAction::Skip => continue,
                CandidateAction::Push {
                    emergency,
                    stop,
                    wrap_newline,
                } => {
                    // A line's candidates are few. A list that has filled 256 places is a line
                    // as long as its paragraph: it takes a place for every break left, once, so
                    // a candidate found moves none before it.
                    let found = if emergency {
                        &mut scan.emergency
                    } else {
                        &mut scan.regular
                    };
                    if found.len() == found.capacity() && found.len() >= 256 {
                        found.reserve_exact(p.breaks.len() - i);
                    }
                    found.push(i);
                    if stop {
                        break wrap_newline;
                    }
                }
            }
        };
        let scan = self.scan.take().unwrap();
        let (choices, mut earlier) = if scan.regular.is_empty() {
            (scan.emergency, scan.regular)
        } else {
            (scan.regular, scan.emergency)
        };
        earlier.truncate(earlier.partition_point(|&j| j < choices[0]));
        self.render = Some(Render {
            wrap_newline,
            tab_offset: scan.measure.origin - scan.origin,
            origin: scan.origin,
            width: scan.width,
            choices,
            earlier,
            attempt: Attempt::Last,
            paint: None,
            best_line: None,
        });
        self.render(p, shaper, budget)
    }

    fn render(
        &mut self,
        p: PreparedRef<'_>,
        shaper: &mut dyn Shaper,
        budget: &mut Budget,
    ) -> Poll<Option<Line>> {
        let render = self.render.as_mut().unwrap();
        loop {
            let index = match render.attempt {
                Attempt::Last => render.choices.len() - 1,
                Attempt::Probe { low, high } => low + (high - low) / 2,
                Attempt::Best(index) => {
                    // Carry the winning `Attempt::Probe` line directly into emission
                    // without re-painting or double-shaping (LLP 1186.004 S2).
                    if let Some((cached_idx, line)) = render.best_line.take() {
                        if cached_idx == index {
                            let finished = self.render.take().unwrap();
                            self.break_cursor = finished.choices[index] + 1;
                            self.regular_buf = finished.choices;
                            self.emergency_buf = finished.earlier;
                            return Poll::Ready(Some(line));
                        }
                    }
                    index
                }
            };
            let paint = render.paint.get_or_insert_with(|| {
                let mut b = p
                    .filter_break(p.breaks[render.choices[index]], p.filter)
                    .unwrap();
                if render.wrap_newline {
                    b = BreakPoint::new(p.flow.byte(p.flow.index(b.byte()) - 1), BreakKind::Soft);
                }
                let mut paint =
                    paint::PaintJob::new(p, self.start, b, self.block, render.origin, render.width);
                paint.tab_offset = render.tab_offset;
                paint.synchronous = self.synchronous;
                paint
            });
            #[cfg(test)]
            let before = paint.steps;
            let result = paint.poll(p, shaper, budget);
            #[cfg(test)]
            {
                self.paint_steps += paint.steps - before;
            }
            let Poll::Ready((line, used)) = result else {
                return Poll::Pending;
            };
            render.paint = None;
            let fits = fits(used, render.width);
            match render.attempt {
                Attempt::Last if !fits && render.choices.len() > 1 => {
                    // `choices.len() - 1` was just proven not to fit; exclude it
                    // from the binary-search range so it is never shaped twice.
                    render.attempt = if render.choices.len() == 2 {
                        Attempt::Best(0)
                    } else {
                        Attempt::Probe {
                            low: 0,
                            high: render.choices.len() - 1,
                        }
                    };
                }
                Attempt::Probe { low, high } => {
                    if fits {
                        render.best_line = Some((index, line));
                    }
                    let (low, high) = if fits { (index, high) } else { (low, index) };
                    render.attempt = if low + 1 < high {
                        Attempt::Probe { low, high }
                    } else {
                        Attempt::Best(low)
                    };
                }
                _ if !fits && !render.earlier.is_empty() => {
                    render.choices = core::mem::take(&mut render.earlier);
                    render.best_line = None;
                    render.attempt = render.refit();
                }
                _ => {
                    let finished = self.render.take().unwrap();
                    if !finished.wrap_newline {
                        self.break_cursor = finished.choices[index] + 1;
                    }
                    self.regular_buf = finished.choices;
                    self.emergency_buf = finished.earlier;
                    return Poll::Ready(Some(line));
                }
            }
        }
    }
}

enum Attempt {
    Last,
    Probe { low: usize, high: usize },
    Best(usize),
}

struct Render {
    wrap_newline: bool,
    tab_offset: f64,
    origin: f64,
    width: f64,
    choices: Vec<usize>,
    earlier: Vec<usize>,
    attempt: Attempt,
    paint: Option<paint::PaintJob>,
    /// Cached winning line from `Attempt::Probe` so `Attempt::Best` emits
    /// without re-shaping.
    best_line: Option<(usize, Line)>,
}

impl Render {
    fn refit(&self) -> Attempt {
        if self.choices.len() == 1 {
            Attempt::Best(0)
        } else {
            Attempt::Probe {
                low: 0,
                high: self.choices.len(),
            }
        }
    }
}

#[cfg(test)]
mod scheduling_tests;

#[cfg(test)]
mod tests;
