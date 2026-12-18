//! Width-independent immutable `PreparedCore`, detached `EditState`, and
//! read-only `BreakFilter` / `LineOffer` query descriptors (LLP 1186.004 S1).
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

/// Compact 8-byte break opportunity stored on `PreparedCore::breaks`.
/// Incremental-edit `BreakState`s live in optional `EditState` so non-editable
/// paragraphs pay zero bytes for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BreakPoint {
    pub byte: u32,
    pub kind: BreakKind,
}

impl BreakPoint {
    #[inline(always)]
    pub fn new(byte: usize, kind: BreakKind) -> Self {
        Self {
            byte: u32::try_from(byte).expect("paragraph exceeds u32 byte range"),
            kind,
        }
    }

    #[inline(always)]
    pub fn byte(self) -> usize {
        self.byte as usize
    }
}

/// Read-only break filter applied during line walking without mutating
/// `PreparedCore::breaks` (replaces in-place `switch_to_min_intrinsic_step`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BreakFilter {
    #[default]
    Layout,
    MaxContent,
    MinContent,
}

/// Width-dependent line query offer passed alongside `&PreparedCore`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineOffer {
    pub width: LayoutUnit,
    pub indent: LayoutUnit,
    pub filter: BreakFilter,
}

impl LineOffer {
    #[inline(always)]
    pub fn width(width: LayoutUnit) -> Self {
        Self {
            width,
            indent: LayoutUnit::ZERO,
            filter: BreakFilter::Layout,
        }
    }
}

impl Default for LineOffer {
    fn default() -> Self {
        Self::width(LayoutUnit::MAX)
    }
}

/// Edit-only restart state detached from non-editable `PreparedCore`.
#[derive(Clone, Debug)]
pub struct EditState {
    pub checkpoints: Vec<bidi::Checkpoint>,
    pub break_states: Vec<(BreakState, BreakState)>,
    pub cluster_starts: Vec<u32>,
}

/// Rare per-paragraph tables boxed out of `PreparedCore` so plain single-style
/// paragraphs pay only an 8-byte `None` pointer instead of ~240 bytes of empty
/// `Vec` headers (LLP 1186.004 S1).
#[derive(Clone, Debug, Default)]
pub(super) struct RareData {
    pub(super) bases: Vec<u8>,
    pub(super) break_space_items: Vec<Range<usize>>,
    pub(super) spaced_hyphens: Vec<SpacedHyphen>,
    pub(super) tabs: Vec<(usize, TabStop)>,
    pub(super) edge_width: Vec<(f64, f64)>,
    pub(super) edge_prefix: Vec<f64>,
    pub(super) removed_edge_prefix: Vec<f64>,
    pub(super) box_fonts: Vec<FontMetrics>,
    pub(super) word_segmentations: Vec<Segmentation>,
    pub(super) vertical_calc: alloc::rc::Rc<[CalcExpression]>,
}

/// Compact, immutable, width-independent prepared paragraph core shareable via
/// `Rc<PreparedCore>` across intrinsic probes, layout, resizes, and glyphless
/// line walking (LLP 1186.004 S1).
#[derive(Clone, Debug)]
pub struct PreparedCore {
    #[cfg(test)]
    pub(super) separator_reads: core::cell::Cell<usize>,
    pub flow: Flow,
    pub styles: alloc::rc::Rc<Vec<TextStyle>>,
    pub bidi: bidi::Paragraph,
    pub breaks: Vec<BreakPoint>,
    pub itemization: Itemization,
    pub runs: CachedRuns,
    pub shape_failure: Option<ShapeFailure>,
    pub default_base: u8,
    pub direction: Direction,
    pub joining: Joining,
    pub shaper_caps: ShaperCapabilities,
    /// True iff every break boundary in this paragraph satisfies the proven
    /// plain cached LTR/pure-RTL invariants under `shaper_caps` (`LLP 1186.004` D1/D2).
    pub all_breaks_prefix_exact: bool,
    /// True iff every non-emergency break boundary (`Soft | Forced | End`) and
    /// paragraph start satisfies the proven plain cached LTR/pure-RTL invariants.
    pub(crate) soft_breaks_prefix_exact: bool,
    /// True iff paragraph-level invariants hold for per-line O(1) prefix walking
    /// (single style, plain text without boxes/tabs/edges/shy/justify, uniform
    /// base level `0` or pure-RTL `1`).
    pub(crate) plain_prefix_header: bool,
    /// True iff at least one run belongs to a cursive joining script (`Arabic`, etc.).
    pub(crate) has_joining_runs: bool,
    pub(crate) estimated_heap_bytes: u32,
    pub tab_size: f64,
    pub(super) prefix: Vec<f64>,
    /// Empty when computed inline (plain `<= 1024` cells) or identity.
    pub(super) trim_end: Vec<u32>,
    /// Empty when computed inline (plain `<= 1024` cells) or identity.
    pub(super) trim_start: Vec<u32>,
    /// Empty when every run shares `strut` metrics.
    pub(super) metrics: Vec<FontMetrics>,
    pub(super) strut: FontMetrics,
    /// Rare tables (tabs, hyphens, inline edges, non-uniform bases, word segs).
    pub(super) rare: Option<Box<RareData>>,
    /// Optional detached incremental-edit restart tables (`None` for layout).
    pub edit: Option<Box<EditState>>,
}

impl PreparedCore {
    /// Approximate retained Rust-heap bytes of this `PreparedCore` in O(1) time,
    /// used for bounded session LRU accounting (`LLP 1186.004` D3).
    #[inline(always)]
    pub fn estimated_bytes(&self) -> usize {
        self.estimated_heap_bytes as usize
    }

    #[inline(always)]
    pub(super) fn vertical_calc(&self) -> alloc::rc::Rc<[CalcExpression]> {
        self.rare
            .as_deref()
            .map_or_else(|| alloc::rc::Rc::from([]), |r| r.vertical_calc.clone())
    }

    pub(super) fn spaced_hyphen(&self, start: usize, end: usize) -> Option<&SpacedHyphen> {
        let hyphens = self.spaced_hyphens();
        let at = hyphens.partition_point(|h| h.end < end);
        hyphens.get(at).filter(|h| {
            start <= h.cell && (h.cell + 1 < end || end == self.flow.cells.len() && h.end == end)
        })
    }

    /// The line scanner can use prefix differences without inspecting boxes.
    #[inline]
    pub(super) fn plain_measure(&self) -> bool {
        self.tabs().is_empty()
            && self.edge_prefix().is_empty()
            && self.spaced_hyphens().is_empty()
            && !self.flow.has_place
            && self.itemization.boxes.is_empty()
    }
}

impl Flow {
    #[inline(always)]
    pub(super) fn trimmed_start(&self, styles: &[TextStyle], table: &[u32], mut i: usize) -> usize {
        if !table.is_empty() {
            return table[i] as usize;
        }
        // Inline path used only when `!has_edges && !has_place && !has_paint_positions`
        // (or when precomputed `trim_start` was strictly identity).
        let cells = &self.cells;
        while i < cells.len()
            && cells[i].ch() == ' '
            && whitespace::collapses(styles[self.style(i)].white_space)
        {
            i += 1;
        }
        i
    }

    #[inline(always)]
    pub(super) fn trimmed_end(&self, styles: &[TextStyle], table: &[u32], mut i: usize) -> usize {
        if !table.is_empty() {
            return table[i] as usize;
        }
        let cells = &self.cells;
        while i > 0 {
            let c = cells[i - 1];
            let trailing = whitespace::phase_two(styles[self.style(i - 1)].white_space);
            if (matches!(c.ch(), ' ' | '\t') && trailing != whitespace::Trailing::Keep)
                || c.is_forced_break()
            {
                i -= 1;
            } else {
                break;
            }
        }
        i
    }
}

impl PreparedRef<'_> {
    /// Refitting can rewind the cursor past the break found by the scan.
    pub(super) fn first_break(self, start: usize, hint: usize) -> usize {
        let byte = self.flow.byte(start);
        if self.breaks.get(hint).is_some_and(|b| b.byte() > byte)
            && (hint == 0 || self.breaks[hint - 1].byte() <= byte)
        {
            hint
        } else {
            self.breaks.partition_point(|b| b.byte() <= byte)
        }
    }

    /// A new inline takes its empty first child with the place that
    /// follows it. If the separator itself overflowed, the child stays
    /// on the preceding line. A final collapsible space disappears.
    pub(super) fn line_break(
        self,
        raw: BreakPoint,
        start: usize,
        width: f64,
    ) -> Option<BreakPoint> {
        let b = self.filter_break(raw, self.filter)?;
        if self.filter != BreakFilter::Layout || !self.flow.has_place || b.kind != BreakKind::Soft {
            return Some(b);
        }
        let cells = &self.flow.cells;
        let end = self.flow.index(b.byte());
        if end > 0
            && cells[end - 1].is_empty_inline()
            && cells.get(end).is_some_and(|c| c.is_place())
            && self
                .itemization
                .context(end)
                .is_some_and(|i| self.itemization.boxes[i].cells.start == end - 1)
        {
            let empty = end - 1;
            let start = self.trim_start_at(start);
            // A continuation must advance past the same opportunity.
            if empty <= start {
                return None;
            }
            let final_space = end + 1 == self.trim_end_at(cells.len())
                && (self.collapsible_space(empty - 1) || self.collapsible_space(end + 1));
            let space_fits = cells[empty - 1].ch() == ' '
                && !self.hangs_at(end + 1)
                && fits(self.prefix[empty] - self.prefix[start], width);
            if final_space || space_fits {
                return Some(BreakPoint::new(self.flow.byte(empty), b.kind));
            }
        }
        Some(b)
    }

    pub(super) fn hanging_boundary(self, end: usize) -> bool {
        self.hangs_at(end - 1) || self.hangs_at(end)
    }

    pub(super) fn opens_with_hanging_space(self, i: usize) -> bool {
        self.hangs_at(i) && self.flow.opens_inline_at(self.flow.byte(i))
    }

    pub(super) fn emergency_at(self, i: usize) -> bool {
        crate::linebreak::CssLineBreakConfig::from(&self.styles[self.flow.style(i)]).emergency()
    }

    pub(super) fn hanging_end(self, first: usize, end: usize) -> bool {
        let cells = &self.flow.cells;
        self.filter == BreakFilter::Layout
            && self.settings.applies(PlaceRule::WrapBeforeNewline)
            && first + 1 < end
            && cells[end - 1].is_empty_inline()
            && cells.get(end).is_some_and(|c| c.is_forced_break())
            && self.hangs_at(first)
    }

    /// Only line fitting can let decoration overflow. Both intrinsic
    /// measurements count the full signed edge even at a soft break.
    pub(super) fn overflow_edges(&self, start: usize, end: usize, soft: bool) -> f64 {
        let edges = self.edge_prefix();
        if self.filter != BreakFilter::Layout || edges.is_empty() || start >= end {
            return 0.;
        }
        let cells = &self.flow.cells;
        let total = edges[end] - edges[start];
        let tail = end - usize::from(cells[end - 1].is_forced_break());
        if self.hanging_end(start, tail)
            || soft && self.hangs_at(start) && self.hanging_boundary(end)
        {
            return total;
        }
        // A word must fit before a negative margin can pull it back
        // across an emergency break.
        if cells[start].is_empty_inline()
            && cells.get(start + 1).is_some_and(|c| c.is_place())
            && self.follows_word(start)
            && self.emergency_at(start - 1)
        {
            return total.min(0.);
        }
        let mut cut = end;
        if self.flow.has_place {
            let i = self.trim_end_at(end);
            // An opening position wraps with its own inline edges.
            if i < end
                && self.empty_after_place(i)
                && tail == end
                && self
                    .itemization
                    .context(i - 1)
                    .is_none_or(|owner| self.itemization.boxes[owner].cells.start < i - 1)
            {
                // The padding must fit before a new inline opens or the
                // same bidi run continues with another hanging space.
                let space = self.trim_end_at(i - 1);
                let joined = self.opens_with_hanging_space(end - 1)
                    || self.hangs_at(space)
                        && self.follows_word(space)
                        && self.bidi.level(space) == self.bidi.level(space - 1);
                if !self.hanging_boundary(end) || edges[end] >= edges[i] && !joined {
                    cut = i.max(start);
                }
            }
        }
        let removed = self.removed_edges(start..cut);
        let excess = if removed < 0.
            && start > 0
            && cells[start - 1].ch() == ' '
            && cells[start].is_empty_inline()
        {
            // A kept space at the start of a separate inline can fit with
            // its following margin. A space joined to text must fit first.
            let space = start - 1;
            if space == 0 && (!soft || cells.get(end).is_some_and(|c| c.is_place())) {
                0.
            } else if space == 0
                || self.itemization.context(space - 1) == self.itemization.context(space)
                || cells[space - 1].ch() == ' ' && self.emergency_at(space)
            {
                removed
            } else {
                let advance = self.prefix[start] - self.prefix[space] - self.edge_width_at(space).0;
                (removed + advance).min(0.)
            }
        } else if soft {
            removed
        } else {
            0.
        };
        // A place can also carry closing padding. Only the net negative
        // margin remains outside the fit once that padding is included.
        if excess < 0. && tail > start && cells[tail - 1].is_place() {
            return excess.max(total.min(0.));
        }
        edges[end] - edges[cut] + excess
    }
}

impl PreparedCore {
    /// A final place can stay with the word once the collapsible space
    /// disappears. Preserved spaces must fit before the place.
    pub(super) fn before_ending_places(&self, start: usize, end: usize) -> usize {
        let cells = &self.flow.cells;
        if end <= start || !cells[end - 1].is_place() {
            return end;
        }
        let mut content = end;
        while content > start {
            if !(cells[content - 1].is_outside_line_breaking()
                || self.collapsible_space(content - 1))
            {
                break;
            }
            content -= 1;
        }
        match cells.get(content.wrapping_sub(1)) {
            Some(c) if content > start && matches!(c.ch(), ' ' | '\t') => end,
            _ => content,
        }
    }

    /// Ignore breaks through the line's leading spaces and paint positions.
    pub(super) fn leading(&self, start: usize) -> usize {
        let cells = &self.flow.cells;
        if self.empty_after_kept_space(start) && !cells[start].is_undecorated_empty() {
            return start;
        }
        let mut i = self.trim_start_at(start);
        while cells.get(i).is_some_and(|c| c.is_undecorated_empty()) {
            i = self.trim_start_at(i + 1);
        }
        // On a continuation an empty inline keeps the break before a
        // wrapping word. The separator can be trimmed or preserved.
        if start > 0 && i > start && self.empty_after_place(start + 1) {
            let space = i - usize::from(self.collapsible_space(i - 1));
            if let Some(c) = cells.get(space).filter(|c| c.ch() == ' ') {
                let mode = whitespace::wrapping_mode(&self.styles[self.flow.style(space)]);
                if whitespace::wraps(mode) && !self.flow.opens_inline_at(c.byte()) {
                    return i - 1;
                }
            } else if self.follows_word(start) {
                return start + 1;
            }
        }
        i
    }

    pub(super) fn collapsible_space(&self, i: usize) -> bool {
        self.flow.cells.get(i).is_some_and(|c| c.ch() == ' ')
            && whitespace::collapses(self.styles[self.flow.style(i)].white_space)
    }

    pub(super) fn hangs_at(&self, i: usize) -> bool {
        self.flow
            .cells
            .get(i)
            .is_some_and(|c| matches!(c.ch(), ' ' | '\t'))
            && self.styles[self.flow.style(i)].white_space == WhiteSpace::PreWrap
    }

    /// An overflowing word keeps the next space in its bidi run.
    /// A tab starts a separate text item.
    pub(super) fn keeps_separator_group(&self, end: usize, settings: &Settings) -> bool {
        let cells = &self.flow.cells;
        let word = self.trim_end_at(end);
        if self.collapsible_space(end) {
            // A closing inline can leave a break before the outer separator.
            let byte = cells[end].byte();
            return self.hangs_at(word)
                && !cells[word].is_tab()
                && !self.flow.resumes_outer_text(byte, byte);
        }
        if word == end || !matches!(cells[end - 1].ch(), ' ' | '\t') {
            return false;
        }
        let Some(place) = cells.get(end).filter(|c| c.is_place()) else {
            return false;
        };
        #[cfg(test)]
        self.separator_reads.set(self.separator_reads.get() + 1);
        if !place.precedes_space() && !place.precedes_break() {
            return false;
        }
        let byte = place.byte();
        let separate_level = word > 0 && self.bidi.level(word - 1) != self.bidi.level(end - 1);
        let separate_text = self.flow.resumes_outer_text(byte, byte)
            || word > 0 && self.itemization.context(word - 1) != self.itemization.context(end - 1);
        let separated = separate_level || place.precedes_space() && separate_text;
        !separated || !settings.applies(PlaceRule::OverflowingWord)
    }

    #[inline(always)]
    pub(super) fn allowed_with(&self, b: &BreakPoint, joining: Joining) -> bool {
        if joining != Joining::WholeRun || !self.has_joining_runs {
            return true;
        }
        let byte = b.byte();
        let j = self.runs.partition_point(|r| r.run.bytes.end <= byte);
        self.runs.get(j).is_none_or(|r| {
            !shaping::joining_run(&r.run)
                || r.run.bytes.start == byte
                || r.cluster_start(byte) == byte
        })
    }

    #[inline(always)]
    fn rare_slice<T>(&self, get: impl FnOnce(&RareData) -> &[T]) -> &[T] {
        self.rare.as_deref().map_or(&[], get)
    }

    #[inline(always)]
    pub fn word_segmentations(&self) -> &[Segmentation] {
        self.rare_slice(|r| &r.word_segmentations)
    }

    #[inline(always)]
    pub(crate) fn run_metrics(&self, run: usize) -> FontMetrics {
        if self.metrics.is_empty() {
            self.strut
        } else {
            self.metrics[run]
        }
    }

    #[inline(always)]
    pub(crate) fn box_fonts(&self) -> &[FontMetrics] {
        self.rare_slice(|r| &r.box_fonts)
    }

    #[inline(always)]
    pub(super) fn tabs(&self) -> &[(usize, TabStop)] {
        self.rare_slice(|r| &r.tabs)
    }

    #[inline(always)]
    pub(super) fn spaced_hyphens(&self) -> &[SpacedHyphen] {
        self.rare_slice(|r| &r.spaced_hyphens)
    }

    #[inline(always)]
    pub(crate) fn break_space_items(&self) -> &[Range<usize>] {
        self.rare_slice(|r| &r.break_space_items)
    }

    #[inline(always)]
    pub(crate) fn edge_prefix(&self) -> &[f64] {
        self.rare_slice(|r| &r.edge_prefix)
    }

    #[inline(always)]
    pub(super) fn removed_edges(&self, cells: Range<usize>) -> f64 {
        let prefix = self.rare_slice(|r| &r.removed_edge_prefix);
        prefix
            .get(cells.end)
            .map_or(0., |after| after - prefix[cells.start])
    }

    #[inline(always)]
    pub(crate) fn trim_start_at(&self, i: usize) -> usize {
        self.flow.trimmed_start(&self.styles, &self.trim_start, i)
    }

    #[inline(always)]
    pub(crate) fn trim_end_at(&self, i: usize) -> usize {
        self.flow.trimmed_end(&self.styles, &self.trim_end, i)
    }

    #[inline(always)]
    pub(crate) fn edge_width_at(&self, i: usize) -> (f64, f64) {
        self.rare
            .as_deref()
            .and_then(|r| r.edge_width.get(i).copied())
            .unwrap_or((0., 0.))
    }

    #[inline(always)]
    pub(crate) fn base_at(&self, i: usize) -> u8 {
        self.rare
            .as_deref()
            .and_then(|r| r.bases.get(i).copied())
            .unwrap_or(self.default_base)
    }

    /// A place can separate the kept space from its following empty box.
    pub(super) fn kept_before_place(&self, end: usize) -> Option<usize> {
        let place = end.checked_sub(1)?;
        let cells = &self.flow.cells;
        if !cells[place].is_place() {
            return None;
        }
        let i = place.checked_sub(1)?;
        let space = i.checked_sub(usize::from(cells[i].is_closing_edge()))?;
        (cells[space].ch() == ' '
            && self.styles[self.flow.style(space)].white_space == WhiteSpace::BreakSpaces)
            .then_some(space)
    }

    pub(super) fn follows_word(&self, at: usize) -> bool {
        at > 0 && self.flow.cells[at - 1].is_text() && self.flow.cells[at - 1].ch() != ' '
    }

    pub(super) fn empty_after_kept_space(&self, i: usize) -> bool {
        i > 0
            && self.flow.cells.get(i).is_some_and(|c| c.is_empty_inline())
            && self.flow.cells[i - 1].ch() == ' '
            && self.styles[self.flow.style(i - 1)].white_space == WhiteSpace::BreakSpaces
    }

    pub(super) fn empty_after_place(&self, i: usize) -> bool {
        i > 0
            && self.flow.cells.get(i).is_some_and(|c| c.is_empty_inline())
            && self.flow.cells[i - 1].is_place()
    }

    /// On a fresh line the empty box travels with the next word.
    /// A space in the surrounding text can still separate them.
    pub(super) fn joins_continuation(&self, start: usize, end: usize) -> bool {
        if !self.empty_after_place(start) {
            return false;
        }
        let Some(next) = self.flow.cells.get(end) else {
            return false;
        };
        if let Some(space) = self.kept_before_place(start) {
            return self.follows_word(space) && next.ch() != ' ';
        }
        start > 1
            && (self.hangs_at(start - 2) || self.collapsible_space(start - 2))
            && self.flow.cells[end - 1].is_empty_inline()
            && (next.ch() != ' ' || self.flow.opens_inline_at(next.byte()))
    }

    /// An empty inline after a place contributes its edges to the next
    /// word. Only a separator can give it a minimum of its own.
    fn joins_next_word(&self, b: BreakPoint) -> bool {
        let end = self.flow.index(b.byte());
        let cut = self.trim_end_at(end);
        let cells = &self.flow.cells;
        if cut == end || !cells[end - 1].is_empty_inline() || !self.empty_after_place(cut) {
            return false;
        }
        cells.get(end).is_none_or(|c| c.ch() != ' ')
            || b.kind == BreakKind::Emergency
                && self.styles[self.flow.style(end)].white_space == WhiteSpace::BreakSpaces
            || cells[cut - 1].is_leading_place() && self.kept_before_place(cut).is_some()
    }

    /// Applies `filter` to a raw break opportunity without mutating `breaks`.
    #[inline]
    pub(crate) fn filter_break(
        &self,
        mut b: BreakPoint,
        filter: BreakFilter,
    ) -> Option<BreakPoint> {
        if matches!(b.kind, BreakKind::Forced | BreakKind::End) {
            return Some(b);
        }
        if filter == BreakFilter::MaxContent
            || filter == BreakFilter::MinContent && self.flow.has_place && self.joins_next_word(b)
        {
            return None;
        }
        if b.kind == BreakKind::Emergency {
            let end = self.flow.index(b.byte());
            if filter == BreakFilter::MinContent {
                let style = &self.styles[self.flow.style(end - 1)];
                if style.overflow_wrap != OverflowWrap::Anywhere
                    && style.word_break != WordBreak::BreakWord
                {
                    return None;
                }
                // A trailing space contributes its edges to the preceding word.
                // A collapsed space that begins a text run stays with that run.
                let trailing = self.hangs_at(end)
                    || self.collapsible_space(end)
                        && (end + 1 == self.flow.cells.len()
                            || !self.flow.same_text_item(end, end + 1));
                if self.empty_after_kept_space(end) || self.follows_word(end) && trailing {
                    return None;
                }
                b.kind = BreakKind::Soft;
            } else if self.flow.cells.get(end).is_some_and(|c| c.ch() == ' ')
                && !whitespace::wraps(whitespace::wrapping_mode(
                    &self.styles[self.flow.style(end)],
                ))
            {
                // Wrapping can resume before a nonwrapping run during layout.
                b.kind = BreakKind::Soft;
            }
        }
        Some(b)
    }
}

/// Borrowed view pairing `&PreparedCore` with `&Settings` and `BreakFilter` so
/// `PaintJob`, `LineJob`, and `PreparedCore` line walking share one core
/// without cloning `Rc<PreparedCore>` (`LLP 1186.004` D2).
#[derive(Clone, Copy)]
pub(crate) struct PreparedRef<'a> {
    pub(crate) core: &'a PreparedCore,
    pub(crate) settings: &'a Settings,
    pub(crate) filter: BreakFilter,
}

impl core::ops::Deref for PreparedRef<'_> {
    type Target = PreparedCore;
    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        self.core
    }
}

/// Prepared paragraph binding an immutable shared `Rc<PreparedCore>` to a
/// width/indent `Settings` and read-only `BreakFilter`.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub core: alloc::rc::Rc<PreparedCore>,
    pub settings: Settings,
    pub filter: BreakFilter,
}

impl core::ops::Deref for Prepared {
    type Target = PreparedCore;
    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl Prepared {
    #[inline(always)]
    pub(crate) fn as_ref(&self) -> PreparedRef<'_> {
        PreparedRef {
            core: &self.core,
            settings: &self.settings,
            filter: self.filter,
        }
    }

    /// Validates styles and resolves width-dependent `text-indent` for a cached
    /// `Rc<PreparedCore>` without re-preparing (`LLP 1186.004` D3).
    pub fn resolve_settings(
        styles: &[TextStyle],
        mut settings: Settings,
        basis: Option<LayoutUnit>,
        calc: Option<&CalcTable>,
    ) -> Result<Settings, LayoutRefusal> {
        settings.admit(styles, basis, calc)?;
        Ok(settings)
    }

    /// Constructs a `Prepared` view over an existing shared `Rc<PreparedCore>`
    /// at a new width/indent offer with zero re-preparation.
    pub fn from_core(
        core: alloc::rc::Rc<PreparedCore>,
        settings: Settings,
        filter: BreakFilter,
    ) -> Self {
        Self {
            core,
            settings,
            filter,
        }
    }

    /// Returns the current width/indent/filter query offer for this view.
    #[inline]
    pub fn offer(&self) -> LineOffer {
        LineOffer {
            width: self.settings.width,
            indent: self.settings.indent,
            filter: self.filter,
        }
    }

    /// Updates the active read-only break filter without mutating `PreparedCore`.
    #[inline]
    pub fn set_filter(&mut self, filter: BreakFilter) {
        self.filter = filter;
        match filter {
            BreakFilter::MinContent => self.settings.width = LayoutUnit::ZERO,
            BreakFilter::MaxContent => self.settings.width = LayoutUnit::MAX,
            BreakFilter::Layout => {}
        }
    }
}
