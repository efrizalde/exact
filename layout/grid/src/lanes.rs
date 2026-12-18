//! Resumable CSS Grid Layout Level 3 Grid Lanes solver (`display: grid-lanes` / `inline-grid-lanes`).
//! Supports column and row lanes, definite / flexible / intrinsic / auto-repeat tracks,
//! spanning & explicitly placed items, `flow-tolerance` tie-breaking with forward-moving
//! cursor, CSS `order`, relative & absolute positioning, alignment, and bounded preemption.
pub(crate) mod incremental;

use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::placement::MAX_GRID_TRACKS;
use crate::repeat::RepeatPlan;
use crate::sizing::finalize_simple_tracks;
use crate::style::{as_self, resolve_alignment};
use crate::tracks::{unit, Breadth, Track};
use alloc::rc::Rc;
use exact_layout::*;

const ZERO: LayoutUnit = LayoutUnit::ZERO;

/// Determine the grid (track) axis for a Grid Lanes container per CSS Grid Level 3:
/// row lanes (`1`) when only `grid-template-rows` (or row `auto-repeat`) is specified;
/// otherwise column lanes (`0`, stacking vertically).
#[inline]
pub(crate) fn grid_axis_for(s: &BoxStyle) -> usize {
    let row_lanes = s.grid.columns.is_empty()
        && s.grid_container.auto_repeat[0].is_none()
        && (!s.grid.rows.is_empty() || s.grid_container.auto_repeat[1].is_some());
    usize::from(row_lanes)
}

/// Resolve CSS Grid Level 3 `flow-tolerance` into `(threshold_raw, is_infinite)`.
#[inline]
pub(crate) fn resolve_tolerance(
    s: &BoxStyle,
    text_style: &TextStyle,
    stack_basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<(i64, bool), UnitDiagnostic> {
    match s.grid_container.flow_tolerance {
        GridFlowTolerance::Infinite => Ok((0, true)),
        GridFlowTolerance::Normal => {
            let em = text_style.font_size_unit()?;
            Ok((i64::from(em.raw()), false))
        }
        GridFlowTolerance::Length(l) => {
            let v = resolve_length(l, stack_basis, calc)?
                .unwrap_or(ZERO)
                .max(ZERO);
            Ok((i64::from(v.raw()), false))
        }
    }
}

/// Resolve an item's grid-axis placement (`[start_line, end_line]`) against `track_count`
/// explicit lanes, returning `(explicit_start, clamped_span)`.
#[inline]
pub(crate) fn resolve_lane_span(
    cs: &BoxStyle,
    grid_axis: usize,
    track_count: usize,
) -> (Option<usize>, usize) {
    let k = track_count.max(1);
    let [start_line, end_line] = cs.grid_item.placement[grid_axis];
    let resolve_idx = |line: i32| -> usize {
        if line > 0 {
            (line - 1).clamp(0, k as i32) as usize
        } else if line < 0 {
            (k as i32 + 1 + line).clamp(0, k as i32) as usize
        } else {
            0
        }
    };
    match (start_line, end_line) {
        (GridLine::Line(s), GridLine::Line(e)) => {
            let a = resolve_idx(s);
            let b = resolve_idx(e);
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            let start = lo.min(k - 1);
            let span = hi.saturating_sub(lo).max(1).min(k - start);
            (Some(start), span)
        }
        (GridLine::Line(s), GridLine::Span(sp)) => {
            let start = resolve_idx(s).min(k - 1);
            let span = (sp as usize).max(1).min(k - start);
            (Some(start), span)
        }
        (GridLine::Line(s), GridLine::Auto) => {
            let start = resolve_idx(s).min(k - 1);
            (Some(start), 1)
        }
        (GridLine::Span(sp), GridLine::Line(e)) => {
            let end = resolve_idx(e).clamp(1, k);
            let span = (sp as usize).max(1).min(end);
            (Some(end - span), span)
        }
        (GridLine::Auto, GridLine::Line(e)) => {
            let end = resolve_idx(e).clamp(1, k);
            (Some(end - 1), 1)
        }
        (GridLine::Span(sp), _) | (_, GridLine::Span(sp)) => {
            let span = (sp as usize).max(1).min(k);
            (None, span)
        }
        (GridLine::Auto, GridLine::Auto) => (None, 1),
    }
}

/// Choose the placement track and stacking-axis start position for an item of width `span`
/// according to CSS Grid Level 3 waterfall packing with `flow-tolerance` and a
/// forward-moving cursor.
#[inline]
#[allow(clippy::too_many_arguments)]
pub(crate) fn pick_lane(
    running_pos: &[i64],
    has_item_at: impl Fn(usize) -> bool,
    cursor: usize,
    explicit: Option<usize>,
    span: usize,
    stack_gap: i64,
    tolerance: i64,
    tolerance_infinite: bool,
) -> (usize, i64) {
    let k = running_pos.len();
    debug_assert!(k >= 1 && span >= 1 && span <= k);
    let max_start = k - span;
    let window_pos = |c: usize| -> i64 {
        let mut best = 0i64;
        for t in c..(c + span) {
            let p = if has_item_at(t) {
                running_pos[t].saturating_add(stack_gap)
            } else {
                0
            };
            if p > best {
                best = p;
            }
        }
        best
    };

    if let Some(st) = explicit {
        let c = st.min(max_start);
        return (c, window_pos(c));
    }

    if tolerance_infinite {
        let c = if cursor <= max_start { cursor } else { 0 };
        return (c, window_pos(c));
    }

    let mut min_pos = i64::MAX;
    for c in 0..=max_start {
        let p = window_pos(c);
        if p < min_pos {
            min_pos = p;
        }
    }
    let limit = min_pos.saturating_add(tolerance);
    let start_scan = if cursor <= max_start { cursor } else { 0 };
    for c in start_scan..=max_start {
        let p = window_pos(c);
        if p <= limit {
            return (c, p);
        }
    }
    for c in 0..start_scan {
        let p = window_pos(c);
        if p <= limit {
            return (c, p);
        }
    }
    (0, min_pos)
}

#[inline]
pub(crate) fn advance_cursor(
    cursor: usize,
    explicit: bool,
    start: usize,
    span: usize,
    k: usize,
) -> usize {
    if explicit {
        cursor
    } else if start + span >= k {
        0
    } else {
        start + span
    }
}

#[inline]
pub(crate) fn has_item_bit(mask: u64, lane: usize) -> bool {
    lane < 64 && ((mask >> lane) & 1) != 0
}

#[inline]
pub(crate) fn set_item_bit(mask: &mut u64, start: usize, span: usize) {
    for t in start..(start + span) {
        if t < 64 {
            *mask |= 1u64 << t;
        }
    }
}

#[inline]
pub(crate) fn span_extent(
    track_starts: &[i64],
    track_sizes: &[LayoutUnit],
    start: usize,
    span: usize,
) -> LayoutUnit {
    let end = start + span - 1;
    unit(track_starts[end] + i64::from(track_sizes[end].raw()) - track_starts[start])
}

/// Build an `ItemGeometry` for an item placed in a Grid Lanes container (column or row lanes).
#[inline]
pub(crate) fn lanes_item_geometry(
    parent: &BoxGeometry,
    parent_style: &BoxStyle,
    child_style: &BoxStyle,
    has_leaf: bool,
    grid_axis: usize,
    track_start: i64,
    track_size: LayoutUnit,
    stack_pos: i64,
    calc: &CalcTable,
) -> Result<ItemGeometry, UnitDiagnostic> {
    if grid_axis == 0 {
        let areas = [
            (i64::from(parent.start[0].raw()) + track_start, track_size),
            (i64::from(parent.start[1].raw()) + stack_pos, ZERO),
        ];
        ItemGeometry::new(
            (parent, parent_style),
            (child_style, has_leaf),
            areas,
            true,
            calc,
        )
    } else {
        // Row lanes: grid_axis = 1 (definite track height), stack_axis = 0 (unconstrained width).
        let alignments = [0, 1].map(|axis| {
            let value = if axis == 0 {
                child_style.grid_item.justify_self
            } else {
                child_style.grid_item.align_self
            };
            let container = if axis == 0 {
                parent_style.grid_container.justify_items
            } else {
                parent_style.grid_container.align_items
            };
            let fallback = match container {
                GridAlignment::Standard(AlignSelf::Auto) => as_self(if axis == 0 {
                    AlignItems::Normal
                } else {
                    parent_style.align_items
                }),
                other => {
                    resolve_alignment(
                        other,
                        AlignSelf::Normal,
                        axis,
                        parent.writing,
                        child_style.writing,
                    )
                    .0
                }
            };
            resolve_alignment(value, fallback, axis, parent.writing, child_style.writing)
        });
        let align = alignments.map(|(a, _)| a);
        let safe = alignments.map(|(_, s)| s);
        let pct_w = parent.basis[0];
        let margin_values = resolve_lengths(child_style.margin, [pct_w; 4], calc)?;
        let margin = logical_edges(parent.writing, margin_values);
        let avail_h =
            (track_size - margin[1][0].unwrap_or_default() - margin[1][1].unwrap_or_default())
                .max(ZERO);
        let stretch_h = (align[1] == AlignSelf::Stretch
            || (align[1] == AlignSelf::Normal && child_style.aspect_ratio.is_none()))
            && !child_style.leaf_sizing.is_replaced()
            && margin[1].iter().all(Option::is_some)
            && child_style.size[1] == LengthValue::Auto;
        let fixed_h = if stretch_h {
            let clamped = clamp_stretch(child_style, 1, avail_h, Some(track_size), pct_w, calc)?;
            Some((clamped, Definite(true)))
        } else {
            None
        };
        let origin = [
            i64::from(parent.start[0].raw()) + stack_pos,
            i64::from(parent.start[1].raw()) + track_start,
        ];
        Ok(ItemGeometry {
            align,
            safe,
            margin,
            space: ConstraintSpace {
                available: [Available::MaxContent, Available::Definite(avail_h)],
                fixed: [None, fixed_h],
                percent_basis: [pct_w, Some(track_size)],
                new_formatting_context: true,
                writing: child_style.writing,
                env: parent.env,
                ..Default::default()
            },
            origin,
            size: [ZERO, track_size],
            fit_inline: false,
        })
    }
}

/// Check whether all template tracks on `grid_axis` can be resolved directly against a
/// definite container basis without probing item intrinsic contributions.
pub(crate) fn try_resolve_definite_tracks(
    s: &BoxStyle,
    geom: &BoxGeometry,
    grid_axis: usize,
    repeat: &RepeatPlan,
    calc: &CalcTable,
) -> Option<(Vec<Track>, LayoutUnit, LayoutUnit)> {
    let basis = geom.basis[grid_axis]?;
    let fixed = if grid_axis == 0 {
        &s.grid.columns
    } else {
        &s.grid.rows
    };
    let auto_rep = s.grid_container.auto_repeat[grid_axis].as_ref();
    let count = repeat.count(fixed.len()).max(1);
    if count > MAX_GRID_TRACKS {
        return None;
    }
    let gap = resolve_length(s.gap[grid_axis], Some(basis), calc)
        .ok()?
        .unwrap_or(ZERO)
        .max(ZERO);
    let mut tracks = Vec::with_capacity(count);
    for idx in 0..count {
        let spec = if fixed.is_empty() && auto_rep.is_none() {
            None
        } else {
            repeat.track(idx as i64, fixed, auto_rep)
        };
        let (tr, cyclic) = Track::new(
            idx as i64,
            (count, spec),
            &s.grid_container.auto_tracks[grid_axis],
            Some(basis),
            calc,
        )
        .ok()?;
        if cyclic {
            return None;
        }
        // Only definite / pure-flex tracks resolve without intrinsic item probing.
        let definite_ok = matches!(tr.min, Breadth::Fixed(_))
            && matches!(tr.max, Breadth::Fixed(_) | Breadth::Flex(_));
        let auto_fr_ok = tr.min == Breadth::Auto && matches!(tr.max, Breadth::Flex(_));
        if !definite_ok && !auto_fr_ok {
            return None;
        }
        tracks.push(tr);
    }
    let [min, max] = geom.limits[grid_axis];
    let inner = finalize_simple_tracks(
        &mut tracks,
        gap,
        Some(basis),
        min,
        max,
        geom.align[grid_axis],
    );
    Some((tracks, gap, inner))
}

#[derive(Clone, Copy)]
struct LanesItem {
    node: NodeKey,
    explicit: Option<usize>,
    span: usize,
}

enum LanesPhase {
    Init,
    PrepareRepeat,
    CollectChildren,
    ProbeIntrinsic,
    LayoutItems,
    OutOfFlow,
    Publish,
}

enum LanesPending {
    Intrinsic(usize),
    Layout {
        index: usize,
        start_lane: usize,
        span: usize,
        explicit: bool,
        stack_pos: i64,
        geometry: ItemGeometry,
    },
    PositionedLayout {
        node: NodeKey,
        origin: LayoutPoint,
    },
}

/// Full resumable CSS Grid Level 3 Grid Lanes solver (handles intrinsic tracks,
/// `repeat(auto-fill/auto-fit)`, column/row lanes, `order`, out-of-flow children,
/// and `Budget::new(1)` bounded preemption).
pub(crate) struct LanesFrame {
    children_of: fn(NodeKey) -> BoxChildren,
    kind: QuestionKind,
    phase: LanesPhase,
    pending: Option<LanesPending>,
    geometry: Option<BoxGeometry>,
    grid_axis: usize,
    repeat: RepeatPlan,
    track_count: usize,
    grid_gap: LayoutUnit,
    stack_gap: LayoutUnit,
    tolerance: i64,
    tolerance_infinite: bool,
    children_walk: Option<BoxChildren>,
    items: Vec<LanesItem>,
    ordered: bool,
    out_of_flow: Vec<NodeKey>,
    intrinsic_contribs: Vec<(usize, LayoutUnit, LayoutUnit)>,
    track_starts: Vec<i64>,
    track_sizes: Vec<LayoutUnit>,
    grid_inner: LayoutUnit,
    grid_min_inner: LayoutUnit,
    running_pos: Vec<i64>,
    has_item: Vec<bool>,
    cursor: usize,
    index: usize,
    children: ChildList,
    overflow: LayoutRect,
    baselines: Baselines,
    proved: bool,
    can_bookmark: bool,
    overflow_contained: bool,
    record_items: LaneItemList,
    checkpoints: Vec<Rc<LaneCheckpoint>>,
}

impl LanesFrame {
    pub(crate) fn new(kind: QuestionKind, children_of: fn(NodeKey) -> BoxChildren) -> Self {
        Self {
            children_of,
            kind,
            phase: LanesPhase::Init,
            pending: None,
            geometry: None,
            grid_axis: 0,
            repeat: RepeatPlan::default(),
            track_count: 1,
            grid_gap: ZERO,
            stack_gap: ZERO,
            tolerance: 0,
            tolerance_infinite: false,
            children_walk: None,
            items: Vec::new(),
            ordered: false,
            out_of_flow: Vec::new(),
            intrinsic_contribs: Vec::new(),
            track_starts: Vec::new(),
            track_sizes: Vec::new(),
            grid_inner: ZERO,
            grid_min_inner: ZERO,
            running_pos: Vec::new(),
            has_item: Vec::new(),
            cursor: 0,
            index: 0,
            children: ChildList::default(),
            overflow: LayoutRect::default(),
            baselines: Baselines::default(),
            proved: true,
            can_bookmark: false,
            overflow_contained: true,
            record_items: LaneItemList::default(),
            checkpoints: Vec::new(),
        }
    }

    #[inline]
    pub(crate) fn can_bookmark(&self) -> bool {
        self.can_bookmark
    }

    pub(crate) fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        if let Some(res) = ctx.child.take() {
            let answer = match res {
                Ok(a) => a,
                Err(e) => return FrameStep::Refuse(e),
            };
            let proof = ctx.child_proof.take();
            if let Err(err) = self.handle_answer(ctx, answer, proof) {
                return FrameStep::Refuse(err);
            }
        }
        while budget.charge(1) {
            match self.phase {
                LanesPhase::Init => {
                    if let Err(err) = self.init(ctx) {
                        return FrameStep::Refuse(err);
                    }
                }
                LanesPhase::PrepareRepeat => {
                    if let Err(err) = self.step_repeat(ctx) {
                        return FrameStep::Refuse(err);
                    }
                }
                LanesPhase::CollectChildren => {
                    self.step_collect(ctx);
                }
                LanesPhase::ProbeIntrinsic => {
                    if let Some(step) = self.step_probe_intrinsic(ctx) {
                        return step;
                    }
                }
                LanesPhase::LayoutItems => {
                    if let Some(step) = self.step_layout_item(ctx) {
                        return step;
                    }
                }
                LanesPhase::OutOfFlow => {
                    if let Some(step) = self.step_out_of_flow(ctx) {
                        return step;
                    }
                }
                LanesPhase::Publish => {
                    return self.publish(ctx);
                }
            }
        }
        FrameStep::Continue
    }

    fn init(&mut self, ctx: &StepContext<'_>) -> Result<(), LayoutRefusal> {
        let s = ctx.tree.style(ctx.node);
        let calc = ctx.tree.calc_table();
        let geom = BoxGeometry::new(s, &self.kind, calc).map_err(LayoutRefusal::InvalidLength)?;
        self.grid_axis = grid_axis_for(s);
        let stack_axis = 1 - self.grid_axis;
        self.grid_gap = resolve_length(s.gap[self.grid_axis], geom.basis[self.grid_axis], calc)
            .map_err(LayoutRefusal::InvalidLength)?
            .unwrap_or(ZERO)
            .max(ZERO);
        self.stack_gap = resolve_length(s.gap[stack_axis], geom.basis[stack_axis], calc)
            .map_err(LayoutRefusal::InvalidLength)?
            .unwrap_or(ZERO)
            .max(ZERO);
        let (tol, tol_inf) = resolve_tolerance(
            s,
            ctx.tree.text_style(ctx.node),
            geom.basis[stack_axis],
            calc,
        )
        .map_err(LayoutRefusal::InvalidLength)?;
        self.tolerance = tol;
        self.tolerance_infinite = tol_inf;
        let has_repeat = s.grid_container.auto_repeat[self.grid_axis].is_some();
        self.geometry = Some(geom);
        self.children_walk = Some((self.children_of)(ctx.node));
        if has_repeat {
            self.phase = LanesPhase::PrepareRepeat;
        } else {
            let fixed = if self.grid_axis == 0 {
                &s.grid.columns
            } else {
                &s.grid.rows
            };
            self.track_count = fixed.len().max(1);
            if self.track_count > MAX_GRID_TRACKS {
                return Err(crate::placement::track_limit());
            }
            self.phase = LanesPhase::CollectChildren;
        }
        Ok(())
    }

    fn step_repeat(&mut self, ctx: &StepContext<'_>) -> Result<(), LayoutRefusal> {
        let s = ctx.tree.style(ctx.node);
        let geom = self.geometry.as_ref().unwrap();
        let a = self.grid_axis;
        let fixed = if a == 0 {
            &s.grid.columns
        } else {
            &s.grid.rows
        };
        if self.repeat.step(s, a, geom, ctx.tree.calc_table())? {
            self.track_count = self.repeat.count(fixed.len()).max(1);
            self.phase = LanesPhase::CollectChildren;
        }
        Ok(())
    }

    fn step_collect(&mut self, ctx: &StepContext<'_>) {
        let walk = self.children_walk.as_mut().unwrap();
        let mut batch = 0usize;
        while batch < 32 {
            match walk.step(ctx.tree) {
                Some(Some(child)) => {
                    let cs = ctx.tree.style(child);
                    if cs.display == Display::None {
                        batch += 1;
                        continue;
                    }
                    if matches!(cs.position, Position::Absolute | Position::Fixed) {
                        self.out_of_flow.push(child);
                    } else {
                        if cs.order != 0 {
                            self.ordered = true;
                        }
                        let (explicit, span) =
                            resolve_lane_span(cs, self.grid_axis, self.track_count);
                        self.items.push(LanesItem {
                            node: child,
                            explicit,
                            span,
                        });
                    }
                    batch += 1;
                }
                Some(None) => {
                    batch += 1;
                }
                None => {
                    if self.ordered {
                        self.items.sort_by_key(|it| ctx.tree.style(it.node).order);
                    }
                    self.start_track_sizing(ctx);
                    return;
                }
            }
        }
    }

    fn start_track_sizing(&mut self, ctx: &StepContext<'_>) {
        let s = ctx.tree.style(ctx.node);
        let geom = self.geometry.as_ref().unwrap();
        let calc = ctx.tree.calc_table();
        if let Some((tracks, gap, inner)) =
            try_resolve_definite_tracks(s, geom, self.grid_axis, &self.repeat, calc)
        {
            self.grid_gap = gap;
            self.grid_inner = inner;
            self.grid_min_inner = inner;
            self.track_starts = tracks.iter().map(|t| t.start).collect();
            self.track_sizes = tracks.iter().map(|t| t.base).collect();
            self.begin_layout(ctx);
            return;
        }
        self.index = 0;
        self.intrinsic_contribs.clear();
        self.phase = LanesPhase::ProbeIntrinsic;
    }

    fn step_probe_intrinsic(&mut self, ctx: &StepContext<'_>) -> Option<FrameStep> {
        let geom = self.geometry.as_ref().unwrap();
        if let Some(&it) = self.items.get(self.index) {
            let idx = self.index;
            self.index += 1;
            self.pending = Some(LanesPending::Intrinsic(idx));
            let input = IntrinsicInput {
                writing: geom.writing,
                env: geom.env,
                percent_basis: geom.basis,
                definite_block: geom.basis[1].filter(|_| geom.definite_block),
                ignore_inline_bounds: false,
                ..Default::default()
            };
            let solver = ctx.tree.style(it.node).display.child_solver();
            return Some(FrameStep::Ask(Question {
                solver,
                node: it.node,
                kind: QuestionKind::Intrinsic(input),
            }));
        }
        // Build Track vector and AxisSizing on grid_axis.
        let s = ctx.tree.style(ctx.node);
        let calc = ctx.tree.calc_table();
        let a = self.grid_axis;
        let fixed = if a == 0 {
            &s.grid.columns
        } else {
            &s.grid.rows
        };
        let auto_rep = s.grid_container.auto_repeat[a].as_ref();
        let count = self.track_count.max(1);
        let mut tracks = Vec::with_capacity(count);
        for idx in 0..count {
            let spec = if fixed.is_empty() && auto_rep.is_none() {
                None
            } else {
                self.repeat.track(idx as i64, fixed, auto_rep)
            };
            let Ok((tr, _)) = Track::new(
                idx as i64,
                (count, spec),
                &s.grid_container.auto_tracks[a],
                geom.basis[a],
                calc,
            ) else {
                return Some(FrameStep::Refuse(LayoutRefusal::InvalidLength(
                    UnitDiagnostic::NanInput,
                )));
            };
            tracks.push(tr);
        }
        // Virtual Masonry Items (CSS Grid 3 §2.4): distribute each item's intrinsic
        // contribution across its explicit range or every eligible auto range.
        let finite_limit = |t: &Track| t.limit.unwrap_or(t.base);
        let apply_range = |tracks: &mut [Track],
                           st: usize,
                           span: usize,
                           cmin: LayoutUnit,
                           cmax: LayoutUnit,
                           gap: LayoutUnit| {
            if span == 1 {
                tracks[st].base = tracks[st].base.max(cmin);
                if tracks[st].max == Breadth::MinContent {
                    tracks[st].limit = Some(finite_limit(&tracks[st]).max(cmin));
                } else if matches!(tracks[st].max, Breadth::Auto | Breadth::MaxContent) {
                    tracks[st].limit = Some(finite_limit(&tracks[st]).max(cmax));
                }
            } else {
                let gaps = unit(i64::from(gap.raw()) * (span as i64 - 1));
                let cur_min: i64 = tracks[st..(st + span)]
                    .iter()
                    .map(|t| i64::from(t.base.raw()))
                    .sum();
                let need_min = (i64::from(cmin.raw()) - i64::from(gaps.raw()) - cur_min).max(0);
                if need_min > 0 {
                    let per = need_min / span as i64;
                    let rem = need_min % span as i64;
                    for (j, t) in tracks[st..(st + span)].iter_mut().enumerate() {
                        let extra = per + i64::from((j as i64) < rem);
                        t.base = unit(i64::from(t.base.raw()) + extra);
                    }
                }
                let cur_max: i64 = tracks[st..(st + span)]
                    .iter()
                    .map(|t| i64::from(finite_limit(t).raw()))
                    .sum();
                let need_max = (i64::from(cmax.raw()) - i64::from(gaps.raw()) - cur_max).max(0);
                if need_max > 0 {
                    let intrinsic_cnt = tracks[st..(st + span)]
                        .iter()
                        .filter(|t| matches!(t.max, Breadth::Auto | Breadth::MaxContent))
                        .count();
                    if intrinsic_cnt > 0 {
                        let per = need_max / intrinsic_cnt as i64;
                        let rem = need_max % intrinsic_cnt as i64;
                        let mut k = 0i64;
                        for t in &mut tracks[st..(st + span)] {
                            if matches!(t.max, Breadth::Auto | Breadth::MaxContent) {
                                let extra = per + i64::from(k < rem);
                                t.limit = Some(unit(i64::from(finite_limit(t).raw()) + extra));
                                k += 1;
                            }
                        }
                    }
                }
            }
        };
        for &(item_idx, cmin, cmax) in &self.intrinsic_contribs {
            let it = self.items[item_idx];
            let span = it.span.min(count);
            if let Some(st) = it.explicit {
                let st = st.min(count - span);
                apply_range(&mut tracks, st, span, cmin, cmax, self.grid_gap);
            } else {
                for c in 0..=(count - span) {
                    apply_range(&mut tracks, c, span, cmin, cmax, self.grid_gap);
                }
            }
        }
        let min_sum: i64 = tracks.iter().map(|t| i64::from(t.base.raw())).sum();
        let total_gaps = i64::from(self.grid_gap.raw()) * (count.saturating_sub(1) as i64);
        self.grid_min_inner = unit(min_sum + total_gaps);
        for t in &mut tracks {
            if let Some(lim) = t.limit {
                if lim < t.base {
                    t.limit = Some(t.base);
                }
            }
        }
        let [min, max] = geom.limits[a];
        let inner = finalize_simple_tracks(
            &mut tracks,
            self.grid_gap,
            geom.basis[a],
            min,
            max,
            geom.align[a],
        );
        self.grid_inner = inner;
        self.track_starts = tracks.iter().map(|t| t.start).collect();
        self.track_sizes = tracks.iter().map(|t| t.base).collect();
        self.begin_layout(ctx);
        None
    }

    fn begin_layout(&mut self, ctx: &StepContext<'_>) {
        if matches!(self.kind, QuestionKind::Intrinsic(_)) {
            self.phase = LanesPhase::Publish;
            return;
        }
        let k = self.track_sizes.len().max(1);
        self.running_pos = vec![0i64; k];
        self.has_item = vec![false; k];
        self.cursor = 0;
        self.index = 0;
        self.children = ChildList::with_hint(self.items.len() + self.out_of_flow.len());
        self.record_items = LaneItemList::with_capacity(self.items.len());
        self.checkpoints.clear();
        let s = ctx.tree.style(ctx.node);
        let geom = self.geometry.as_ref().unwrap();
        self.can_bookmark = ctx.provisional.is_none()
            && self.grid_axis == 0
            && !self.ordered
            && self.out_of_flow.is_empty()
            && k <= 64
            && geom.writing == Writing::default()
            && geom.basis[0].is_some()
            && !s.is_scroll_container()
            && s.aspect_ratio.is_none();
        self.overflow_contained = self.can_bookmark && geom.basis[1].is_none();
        self.phase = LanesPhase::LayoutItems;
    }

    fn step_layout_item(&mut self, ctx: &StepContext<'_>) -> Option<FrameStep> {
        let Some(&it) = self.items.get(self.index) else {
            self.index = 0;
            self.phase = if self.out_of_flow.is_empty() {
                LanesPhase::Publish
            } else {
                LanesPhase::OutOfFlow
            };
            return None;
        };
        let idx = self.index;
        self.index += 1;
        if self.can_bookmark && idx % LANE_CHECKPOINT_STRIDE == 0 {
            let mut mask = 0u64;
            for (t, &on) in self.has_item.iter().enumerate() {
                if on && t < 64 {
                    mask |= 1u64 << t;
                }
            }
            self.checkpoints.push(Rc::new(LaneCheckpoint {
                item_idx: idx,
                cursor: self.cursor as u32,
                running_pos: self.running_pos.clone(),
                has_item: mask,
            }));
        }
        let (start_lane, stack_pos) = pick_lane(
            &self.running_pos,
            |t| self.has_item[t],
            self.cursor,
            it.explicit,
            it.span,
            i64::from(self.stack_gap.raw()),
            self.tolerance,
            self.tolerance_infinite,
        );
        let span_size = span_extent(&self.track_starts, &self.track_sizes, start_lane, it.span);
        let s = ctx.tree.style(ctx.node);
        let cs = ctx.tree.style(it.node);
        let geom = self.geometry.as_ref().unwrap();
        let item_geom = match lanes_item_geometry(
            geom,
            s,
            cs,
            ctx.tree.has_measured_leaf(it.node),
            self.grid_axis,
            self.track_starts[start_lane],
            span_size,
            stack_pos,
            ctx.tree.calc_table(),
        ) {
            Ok(g) => g,
            Err(e) => return Some(FrameStep::Refuse(LayoutRefusal::InvalidLength(e))),
        };
        let child_space = item_geom.space.clone();
        self.pending = Some(LanesPending::Layout {
            index: idx,
            start_lane,
            span: it.span,
            explicit: it.explicit.is_some(),
            stack_pos,
            geometry: item_geom,
        });
        Some(FrameStep::Ask(Question {
            solver: cs.display.child_solver(),
            node: it.node,
            kind: QuestionKind::Layout(child_space),
        }))
    }

    fn step_out_of_flow(&mut self, ctx: &StepContext<'_>) -> Option<FrameStep> {
        let Some(&node) = self.out_of_flow.get(self.index) else {
            self.phase = LanesPhase::Publish;
            return None;
        };
        self.index += 1;
        let geom = self.geometry.as_ref().unwrap();
        let cs = ctx.tree.style(node);
        let cb_w = self.grid_inner;
        let stack_content = unit(self.running_pos.iter().copied().max().unwrap_or(0));
        let [stack_min, stack_max] = geom.limits[1 - self.grid_axis];
        let stack_inner = geom.basis[1 - self.grid_axis]
            .unwrap_or_else(|| stack_content.max(stack_min).min(stack_max));
        let cb = if self.grid_axis == 0 {
            [
                cb_w + geom.padding.left + geom.padding.right,
                stack_inner + geom.padding.top + geom.padding.bottom,
            ]
        } else {
            [
                stack_inner + geom.padding.left + geom.padding.right,
                cb_w + geom.padding.top + geom.padding.bottom,
            ]
        };
        let space = ConstraintSpace {
            available: [Available::Definite(cb[0]), Available::Definite(cb[1])],
            percent_basis: [Some(cb[0]), Some(cb[1])],
            new_formatting_context: true,
            writing: cs.writing,
            env: geom.env,
            ..Default::default()
        };
        let origin = LayoutPoint {
            x: geom.border.left,
            y: geom.border.top,
        };
        self.pending = Some(LanesPending::PositionedLayout { node, origin });
        Some(FrameStep::Ask(Question {
            solver: cs.display.child_solver(),
            node,
            kind: QuestionKind::Layout(space),
        }))
    }

    fn handle_answer(
        &mut self,
        ctx: &StepContext<'_>,
        answer: FrameAnswer,
        proof: Option<HeightProof>,
    ) -> Result<(), LayoutRefusal> {
        let Some(pending) = self.pending.take() else {
            return Ok(());
        };
        match (pending, answer) {
            (LanesPending::Intrinsic(idx), FrameAnswer::Intrinsic(sizes)) => {
                let it = self.items[idx];
                let cs = ctx.tree.style(it.node);
                let geom = self.geometry.as_ref().unwrap();
                let calc = ctx.tree.calc_table();
                let m = resolve_lengths(cs.margin, [geom.basis[0]; 4], calc)
                    .map_err(LayoutRefusal::InvalidLength)?;
                let m_sum = if self.grid_axis == 0 {
                    m[3].unwrap_or(ZERO) + m[1].unwrap_or(ZERO)
                } else {
                    m[0].unwrap_or(ZERO) + m[2].unwrap_or(ZERO)
                };
                self.intrinsic_contribs.push((
                    idx,
                    sizes.min_content + m_sum,
                    sizes.max_content + m_sum,
                ));
            }
            (
                LanesPending::Layout {
                    index,
                    start_lane,
                    span,
                    explicit,
                    stack_pos,
                    geometry,
                },
                FrameAnswer::Layout(fid),
            ) => {
                let node = self.items[index].node;
                let cs = ctx.tree.style(node);
                let geom = self.geometry.as_ref().unwrap();
                let (f_size, f_ov, f_bls, f_proof, oof_empty) = ctx.arena.with(fid, |f| {
                    (
                        f.size,
                        f.overflow_for_parent(cs),
                        f.baselines,
                        f.proof,
                        f.out_of_flow.is_empty(),
                    )
                });
                let f_logical = logical_size(geom.writing, f_size);
                let stack_axis = 1 - self.grid_axis;
                let m_before = i64::from(geometry.margin[stack_axis][0].unwrap_or_default().raw());
                let m_after = i64::from(geometry.margin[stack_axis][1].unwrap_or_default().raw());
                let outer_stack = m_before + i64::from(f_logical[stack_axis].raw()) + m_after;
                let new_end = stack_pos + outer_stack;
                for t in start_lane..(start_lane + span) {
                    self.running_pos[t] = new_end;
                    self.has_item[t] = true;
                }
                self.cursor = advance_cursor(
                    self.cursor,
                    explicit,
                    start_lane,
                    span,
                    self.running_pos.len(),
                );
                let grid_off = geometry.offset(self.grid_axis, f_logical[self.grid_axis]);
                let stack_off = i64::from(geom.start[stack_axis].raw()) + stack_pos + m_before;
                let logical_off = if self.grid_axis == 0 {
                    [grid_off, stack_off]
                } else {
                    [stack_off, grid_off]
                };
                let mut offset = LayoutPoint {
                    x: unit(logical_off[0]),
                    y: unit(logical_off[1]),
                };
                if cs.position == Position::Relative && cs.inset != [LengthValue::Auto; 4] {
                    let delta = relative_offset(
                        cs.inset,
                        [
                            Some(geometry.size[0]),
                            (self.grid_axis == 1).then_some(geometry.size[1]),
                        ],
                        geom.writing,
                        ctx.tree.calc_table(),
                    )
                    .map_err(LayoutRefusal::InvalidLength)?;
                    offset = LayoutPoint {
                        x: offset.x + delta.x,
                        y: offset.y + delta.y,
                    };
                }
                if self.baselines.first.is_none() {
                    self.baselines.first =
                        Some(unit(logical_off[1]) + f_bls.first.unwrap_or(f_size.height));
                }
                self.baselines.last = Some(
                    unit(logical_off[1]) + f_bls.last.or(f_bls.first).unwrap_or(f_size.height),
                );
                self.proved &= proof.unwrap_or(f_proof) != HeightProof::Unproved;
                if !oof_empty {
                    self.can_bookmark = false;
                }
                if self.overflow_contained {
                    let total_w = self.grid_inner + geom.edges[0];
                    let inside = f_ov.x >= ZERO
                        && f_ov.y >= ZERO
                        && f_ov.x + f_ov.width <= f_size.width
                        && f_ov.y + f_ov.height <= f_size.height
                        && m_before >= 0
                        && m_after >= 0
                        && offset.x >= ZERO
                        && offset.y >= ZERO
                        && offset.x + f_size.width <= total_w
                        && !(cs.position == Position::Relative
                            && cs.inset != [LengthValue::Auto; 4]);
                    if !inside {
                        self.overflow_contained = false;
                    }
                }
                self.overflow = union(self.overflow, f_ov, offset);
                self.children.push(
                    ctx.arena,
                    PlacedChild {
                        offset,
                        fragment: fid,
                    },
                );
                if self.can_bookmark {
                    self.record_items.push(LaneItemRecord {
                        start_lane: start_lane as u16,
                        span: span as u16,
                        stack_start: stack_pos.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                        outer_stack: outer_stack.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                    });
                }
            }
            (LanesPending::PositionedLayout { node, origin }, FrameAnswer::Layout(fid)) => {
                let cs = ctx.tree.style(node);
                let calc = ctx.tree.calc_table();
                let geom = self.geometry.as_ref().unwrap();
                let left = resolve_length(cs.inset[3], geom.basis[0], calc)
                    .map_err(LayoutRefusal::InvalidLength)?
                    .unwrap_or(ZERO);
                let top = resolve_length(cs.inset[0], geom.basis[1], calc)
                    .map_err(LayoutRefusal::InvalidLength)?
                    .unwrap_or(ZERO);
                let offset = LayoutPoint {
                    x: origin.x + left,
                    y: origin.y + top,
                };
                let f_ov = ctx.arena.with(fid, |f| f.overflow_for_parent(cs));
                self.overflow = union(self.overflow, f_ov, offset);
                self.children.push(
                    ctx.arena,
                    PlacedChild {
                        offset,
                        fragment: fid,
                    },
                );
            }
            _ => {}
        }
        Ok(())
    }

    fn publish(&mut self, ctx: &StepContext<'_>) -> FrameStep {
        let geom = self.geometry.as_ref().unwrap();
        if matches!(self.kind, QuestionKind::Intrinsic(_)) {
            let min_total = self.grid_min_inner + geom.edges[0];
            let max_total = self.grid_inner + geom.edges[0];
            return FrameStep::Finish(FrameAnswer::Intrinsic(MinMaxSizes {
                min_content: min_total.min(max_total),
                max_content: max_total,
            }));
        }
        let stack_axis = 1 - self.grid_axis;
        let stack_content = unit(self.running_pos.iter().copied().max().unwrap_or(0));
        let [smin, smax] = geom.limits[stack_axis];
        let stack_inner =
            geom.basis[stack_axis].unwrap_or_else(|| stack_content.max(smin).min(smax));
        let logical = if self.grid_axis == 0 {
            [self.grid_inner + geom.edges[0], stack_inner + geom.edges[1]]
        } else {
            [stack_inner + geom.edges[0], self.grid_inner + geom.edges[1]]
        };
        let size = physical_size(geom.writing, logical);
        let overflow = union(border_box(size), self.overflow, LayoutPoint::default());
        let proof = if geom.definite_block {
            HeightProof::Definite
        } else if self.proved {
            HeightProof::Measured
        } else {
            HeightProof::Unproved
        };
        let s = ctx.tree.style(ctx.node);
        let key = ctx.key.unwrap_or_default();
        let frag = Fragment {
            node: ctx.node,
            key,
            size,
            overflow,
            proof,
            padding: geom.padding,
            border: s.border,
            baselines: self.baselines,
            children: core::mem::take(&mut self.children),
            provisional: ctx.provisional,
            ..Default::default()
        };
        let fid = ctx.arena.insert(frag);
        if self.can_bookmark && ctx.provisional.is_none() {
            let mut tail_mask = 0u64;
            for (t, &on) in self.has_item.iter().enumerate() {
                if on && t < 64 {
                    tail_mask |= 1u64 << t;
                }
            }
            let equal_tracks = self
                .track_sizes
                .first()
                .is_none_or(|&w| self.track_sizes.iter().all(|&x| x == w));
            let rec = LanesRecord {
                fragment: fid,
                space: key.0,
                run_serial: 0,
                grid_axis: self.grid_axis as u8,
                track_starts: core::mem::take(&mut self.track_starts),
                track_sizes: core::mem::take(&mut self.track_sizes),
                equal_tracks,
                grid_gap: self.grid_gap,
                stack_gap: self.stack_gap,
                tolerance: self.tolerance,
                tolerance_infinite: self.tolerance_infinite,
                content_start: LayoutPoint {
                    x: geom.start[0],
                    y: geom.start[1],
                },
                padding: geom.padding,
                border: s.border,
                justify_items: s.grid_container.justify_items,
                align_items: s.align_items,
                checkpoints: core::mem::take(&mut self.checkpoints),
                overflow_contained: self.overflow_contained,
                tail_cursor: self.cursor as u32,
                tail_running_pos: core::mem::take(&mut self.running_pos),
                tail_has_item: tail_mask,
                items: core::mem::take(&mut self.record_items),
            };
            ctx.arena.set_lanes_record(ctx.node, Some(Rc::new(rec)));
        }
        FrameStep::Finish(FrameAnswer::Layout(fid))
    }
}
