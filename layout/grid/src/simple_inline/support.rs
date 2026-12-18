//! Read-only intrinsic helpers, item sizing helpers, and frame-pool reset for
//! the simple cold grid fast path.
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{GridFrame, Phase};
use exact_layout::*;

pub(super) const MAX_MIN_PROBE_DEPTH: u8 = 5;

pub(super) enum ColPlace {
    Auto(usize),
    Definite(usize, usize),
}

#[derive(Clone, Copy)]
pub(super) struct PlacedGridItem {
    pub(super) node: NodeKey,
    pub(super) row: usize,
    pub(super) col_start: usize,
    pub(super) col_end: usize,
    pub(super) has_kids: bool,
    pub(super) is_leaf: bool,
    pub(super) natural_reusable: bool,
    pub(super) display: Display,
    /// Natural border-box size measured in Pass 2 (for leaves / empty boxes / prebuilt containers).
    pub(super) nat_size: [LayoutUnit; 2],
    pub(super) nat_padding: LayoutSides,
    pub(super) nat_baseline: Option<LayoutUnit>,
    pub(super) nat_overflow: LayoutRect,
    pub(super) nat_baselines: Baselines,
    pub(super) nat_proof: HeightProof,
    /// Probe space saved from Pass 2 for `try_reuse_row_measured`.
    pub(super) probe_avail_x: Available,
    pub(super) probe_fixed_x: Option<(LayoutUnit, Definite)>,
    pub(super) probe_percent_x: Option<LayoutUnit>,
    pub(super) probe_fit_inline: bool,
    pub(super) obs_serial: u64,
    pub(super) obs_reused_prev: bool,
}

/// Releases any speculatively built child container fragments if the fast path bails out.
pub(super) struct PrebuiltGuard<'a> {
    arena: &'a FragmentArena,
    pub(super) ids: Vec<Option<FragmentId>>,
}

impl<'a> PrebuiltGuard<'a> {
    pub(super) fn new(arena: &'a FragmentArena, len: usize) -> Self {
        Self {
            arena,
            ids: vec![None; len],
        }
    }
    #[inline]
    pub(super) fn set(&mut self, idx: usize, id: FragmentId) {
        if let Some(old) = self.ids[idx].replace(id) {
            self.arena.release(old);
        }
    }
    #[inline]
    pub(super) fn take(&mut self, idx: usize) -> Option<FragmentId> {
        self.ids[idx].take()
    }
}

impl Drop for PrebuiltGuard<'_> {
    fn drop(&mut self) {
        for slot in &mut self.ids {
            if let Some(id) = slot.take() {
                self.arena.release(id);
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct ChildFragments {
    pub(crate) arena: Option<FragmentArena>,
    pub(crate) retained: Vec<FragmentId>,
    pub(crate) root: Option<FragmentId>,
}

impl Drop for ChildFragments {
    fn drop(&mut self) {
        if let Some(arena) = &self.arena {
            // A frame that ends before its release phase: the arena takes its
            // references, one a step.
            let held = arena.clone();
            let retained = core::mem::take(&mut self.retained).into_iter();
            arena.retire_values(retained.map(move |id| held.release(id)));
            if let Some(id) = self.root.take() {
                arena.release(id);
            }
        }
    }
}

pub(crate) fn prepare_grid_frame_for_pool(f: &mut GridFrame) -> bool {
    if !f.refs.retained.is_empty()
        || f.refs.root.is_some()
        || f.laid_out_held_from < f.laid_out.len()
        || f.row_measured.iter().any(Option::is_some)
    {
        return false;
    }
    f.pending = None;
    f.geometry = None;
    f.placement = None;
    f.lanes = None;
    f.axes = [None, None];
    f.refs.arena = None;
    f.children = ChildList::default();
    f.baselines.shared[0].clear();
    f.baselines.shared[1].clear();
    f.baselines.shared_last[0].clear();
    f.baselines.shared_last[1].clear();
    f.inline_contributions.clear();
    if f.inline_contributions.capacity() > 64 {
        f.inline_contributions.shrink_to(64);
    }
    f.laid_out.clear();
    if f.laid_out.capacity() > 64 {
        f.laid_out.shrink_to(64);
    }
    f.row_measured.clear();
    if f.row_measured.capacity() > 64 {
        f.row_measured.shrink_to(64);
    }
    f.out_of_flow.clear();
    if f.out_of_flow.capacity() > 64 {
        f.out_of_flow.shrink_to(64);
    }
    f.positioned.clear();
    if f.positioned.capacity() > 64 {
        f.positioned.shrink_to(64);
    }
    if f.refs.retained.capacity() > 64 {
        f.refs.retained.shrink_to(64);
    }
    true
}

pub(crate) fn recycle_grid_frame(f: &mut GridFrame, kind: &QuestionKind) -> bool {
    f.kind = kind.clone();
    f.phase = Phase::Initialize;
    f.repeats = Default::default();
    f.intrinsic_min = None;
    f.inline_cursor = 0;
    f.column_review = None;
    f.reviewed_columns = false;
    f.repeat_columns = false;
    f.repeated_for_intrinsic = false;
    f.index = 0;
    f.laid_out_held_from = 0;
    f.baselines.first = None;
    f.baselines.last = None;
    f.overflow = LayoutRect::default();
    f.scroll_content = None;
    f.measured_block = true;
    f.lanes = None;
    true
}

#[inline]
pub(super) fn parse_simple_placement(
    col: [GridLine; 2],
    row: [GridLine; 2],
    ncols: usize,
) -> Option<ColPlace> {
    let row_ok = matches!(
        row,
        [GridLine::Auto, GridLine::Auto]
            | [GridLine::Auto, GridLine::Span(1)]
            | [GridLine::Span(1), GridLine::Auto]
    );
    if !row_ok {
        return None;
    }
    match col {
        [GridLine::Auto, GridLine::Auto] => Some(ColPlace::Auto(1)),
        [GridLine::Auto, GridLine::Span(k)] | [GridLine::Span(k), GridLine::Auto]
            if k >= 1 && (k as usize) <= ncols =>
        {
            Some(ColPlace::Auto(k as usize))
        }
        [GridLine::Line(a), GridLine::Auto] if a >= 1 && (a as usize) <= ncols => {
            let s = (a as usize) - 1;
            Some(ColPlace::Definite(s, s + 1))
        }
        [GridLine::Line(a), GridLine::Span(k)]
            if a >= 1 && k >= 1 && (a as usize - 1) + (k as usize) <= ncols =>
        {
            let s = (a as usize) - 1;
            Some(ColPlace::Definite(s, s + k as usize))
        }
        [GridLine::Line(a), GridLine::Line(b)] if a >= 1 && b > a && (b as usize - 1) <= ncols => {
            Some(ColPlace::Definite((a as usize) - 1, (b as usize) - 1))
        }
        _ => None,
    }
}

#[inline]
fn intrinsic_inline_bounds(
    style: &BoxStyle,
    calc: &CalcTable,
) -> Option<(LayoutUnit, LayoutUnit, LayoutUnit)> {
    let edges = box_edges(style, None, calc).ok()?[0];
    let border = |v| style.specified_border_size(v, 0, edges);
    let min = resolve_length(style.min_size[0], None, calc)
        .ok()?
        .map_or(edges, border);
    let max = resolve_length(style.max_size[0], None, calc)
        .ok()?
        .map_or(LayoutUnit::MAX, border);
    Some((edges, min, max.max(min)))
}

/// Conservative read-only upper bound on a box's `min-content` inline border size.
/// Returns `None` if any unsupported feature is encountered.
#[allow(clippy::too_many_arguments)]
pub(super) fn upper_min_content_inline(
    tree: &dyn LayoutTree,
    node: NodeKey,
    info: &NodeInfo<'_>,
    precomputed: Option<(LayoutUnit, LayoutUnit, LayoutUnit)>,
    env: EnvRevision,
    leaf_memos: &mut Pages<LeafMemo>,
    depth: u8,
) -> Option<LayoutUnit> {
    let s = info.style;
    let ratio_neutral = s.aspect_ratio.is_none()
        || (s.size[1] == LengthValue::Auto
            && s.min_size[1] == LengthValue::Auto
            && s.max_size[1] == LengthValue::Auto);
    if !matches!(s.display, Display::Block | Display::Flex)
        || s.writing != Writing::default()
        || !ratio_neutral
        || s.columns.is_some()
        || info.has_text
        || info.deps.nan_lengths != 0
    {
        return None;
    }
    let calc = tree.calc_table();
    let (edges, min_b, max_b) = if let Some(bounds) = precomputed {
        bounds
    } else {
        let (edges, min_b, max_b) = intrinsic_inline_bounds(s, calc)?;
        if s.size[0] != LengthValue::Auto {
            if let Some(v) = resolve_length(s.size[0], None, calc).ok()? {
                return Some(s.specified_border_size(v, 0, edges).min(max_b).max(min_b));
            }
        }
        (edges, min_b, max_b)
    };
    let kids = info.children;
    if kids.is_empty() {
        if info.has_leaf {
            if s.leaf_sizing.is_replaced()
                || matches!(s.leaf_sizing, LeafSizing::Block { .. })
                || tree.text_style(node).properties.is_some()
            {
                return None;
            }
            let src = tree.leaf_source(node).flatten()?;
            let (min_w, _, _, _) =
                measure_leaf_cached(tree, node, src.as_ref(), env, [None, None], leaf_memos)?;
            return Some((min_w + edges).min(max_b).max(min_b));
        }
        return Some(edges.min(max_b).max(min_b));
    }
    if depth == 0 {
        return None;
    }
    let is_nowrap_row = s.display == Display::Flex
        && s.flex_direction == FlexDirection::Row
        && s.flex_wrap == FlexWrap::Nowrap;
    let gap = if is_nowrap_row && !s.gap[0].is_zero_px() {
        resolve_length(s.gap[0], None, calc)
            .ok()?
            .unwrap_or(LayoutUnit::ZERO)
            .max(LayoutUnit::ZERO)
    } else {
        LayoutUnit::ZERO
    };
    let mut acc = 0i64;
    let mut count = 0usize;
    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None || cs.position == Position::Absolute {
            continue;
        }
        let mut cw = upper_min_content_inline(tree, ch, &cinfo, None, env, leaf_memos, depth - 1)?;
        if is_nowrap_row && cs.flex_basis != LengthValue::Auto {
            if let Some(fb) = resolve_length(cs.flex_basis, None, calc).ok()? {
                let cedges = box_edges(cs, None, calc).ok()?[0];
                cw = cw.max(cs.specified_border_size(fb, 0, cedges));
            }
        }
        let m = if all_zero_edges(&cs.margin) {
            0i64
        } else {
            let mv = resolve_lengths(cs.margin, [None; 4], calc).ok()?;
            i64::from(mv[3].unwrap_or_default().max(LayoutUnit::ZERO).raw())
                + i64::from(mv[1].unwrap_or_default().max(LayoutUnit::ZERO).raw())
        };
        let outer = i64::from(cw.raw()) + m;
        if is_nowrap_row {
            if count > 0 {
                acc += i64::from(gap.raw());
            }
            acc += outer;
        } else {
            acc = acc.max(outer);
        }
        count += 1;
    }
    let content = LayoutSum::from_raw(acc).saturate_to_unit();
    Some((content + edges).min(max_b).max(min_b))
}

/// Exact read-only `(min_content, max_content)` inline border sizes for simple
/// boxes placed in `auto` column tracks. Returns `None` on any complex feature.
pub(super) fn exact_intrinsic_inline(
    tree: &dyn LayoutTree,
    node: NodeKey,
    env: EnvRevision,
    leaf_memos: &mut Pages<LeafMemo>,
    depth: u8,
) -> Option<(LayoutUnit, LayoutUnit)> {
    let info = tree.node_info(node);
    let s = info.style;
    let calc = tree.calc_table();
    if !matches!(s.display, Display::Block | Display::Flex)
        || s.writing != Writing::default()
        || s.aspect_ratio.is_some()
        || s.columns.is_some()
        || info.has_text
        || info.deps.nan_lengths != 0
        || s.size[0].reads_basis(calc)
        || s.min_size[0].reads_basis(calc)
        || s.max_size[0].reads_basis(calc)
        || s.padding.iter().any(|p| p.reads_basis(calc))
    {
        return None;
    }
    let (edges, min_b, max_b) = intrinsic_inline_bounds(s, calc)?;
    if s.size[0] != LengthValue::Auto {
        if let Some(v) = resolve_length(s.size[0], None, calc).ok()? {
            let sz = s.specified_border_size(v, 0, edges).min(max_b).max(min_b);
            return Some((sz, sz));
        }
    }
    let kids = info.children;
    if kids.is_empty() {
        if info.has_leaf {
            if s.leaf_sizing.is_replaced()
                || matches!(s.leaf_sizing, LeafSizing::Block { .. })
                || tree.text_style(node).properties.is_some()
            {
                return None;
            }
            let src = tree.leaf_source(node).flatten()?;
            let (min_w, max_w, _, _) =
                measure_leaf_cached(tree, node, src.as_ref(), env, [None, None], leaf_memos)?;
            let lo = (min_w + edges).min(max_b).max(min_b);
            let hi = (max_w + edges).min(max_b).max(lo);
            return Some((lo, hi));
        }
        let sz = edges.min(max_b).max(min_b);
        return Some((sz, sz));
    }
    if depth == 0 {
        return None;
    }
    let is_row = s.display == Display::Flex && s.flex_direction == FlexDirection::Row;
    let is_wrap = s.display == Display::Flex && s.flex_wrap == FlexWrap::Wrap;
    if s.display == Display::Flex
        && !matches!(s.flex_direction, FlexDirection::Row | FlexDirection::Column)
    {
        return None;
    }
    if s.display == Display::Flex && !matches!(s.flex_wrap, FlexWrap::Nowrap | FlexWrap::Wrap) {
        return None;
    }
    if s.gap[0].reads_basis(calc) {
        return None;
    }
    let gap = if is_row {
        resolve_length(s.gap[0], None, calc)
            .ok()?
            .unwrap_or(LayoutUnit::ZERO)
            .max(LayoutUnit::ZERO)
    } else {
        LayoutUnit::ZERO
    };
    let mut min_acc = 0i64;
    let mut max_acc = 0i64;
    let mut count = 0usize;
    for &ch in kids {
        let cs = tree.style(ch);
        if cs.display == Display::None || cs.position == Position::Absolute {
            continue;
        }
        if cs.uses_intrinsic_keyword(0) {
            return None;
        }
        if is_row
            && (cs.flex_basis != LengthValue::Auto
                || cs.flex_item_keywords != FlexItemKeywords::default()
                || cs.flex_grow != 0. && cs.flex_shrink == 0.)
        {
            return None;
        }
        if cs
            .margin
            .iter()
            .any(|m| *m == LengthValue::Auto || m.reads_basis(calc))
        {
            return None;
        }
        let (cmin, cmax) = exact_intrinsic_inline(tree, ch, env, leaf_memos, depth - 1)?;
        let m = if all_zero_edges(&cs.margin) {
            0i64
        } else {
            let mv = resolve_signed_edges(&cs.margin, None, calc).ok()?;
            i64::from(mv[3].raw()) + i64::from(mv[1].raw())
        };
        let o_min = (i64::from(cmin.raw()) + m).max(0);
        let o_max = (i64::from(cmax.raw()) + m).max(0);
        if is_row {
            if !is_wrap {
                if count > 0 {
                    min_acc += i64::from(gap.raw());
                }
                min_acc += o_min;
            } else {
                min_acc = min_acc.max(o_min);
            }
            if count > 0 {
                max_acc += i64::from(gap.raw());
            }
            max_acc += o_max;
        } else {
            min_acc = min_acc.max(o_min);
            max_acc = max_acc.max(o_max);
        }
        count += 1;
    }
    let lo = (LayoutSum::from_raw(min_acc).saturate_to_unit() + edges)
        .min(max_b)
        .max(min_b);
    let hi = (LayoutSum::from_raw(max_acc).saturate_to_unit() + edges)
        .min(max_b)
        .max(lo);
    Some((lo, hi))
}

/// Conservative upper bound on a Grid item's `Contribution::minimum` for axis 0.
pub(super) fn item_min_inline_upper(
    tree: &dyn LayoutTree,
    node: NodeKey,
    cinfo: &NodeInfo<'_>,
    env: EnvRevision,
    leaf_memos: &mut Pages<LeafMemo>,
) -> Option<i64> {
    let cs = cinfo.style;
    let calc = tree.calc_table();
    let edges = box_edges(cs, None, calc).ok()?[0];
    let margins = if all_zero_edges(&cs.margin) {
        0i64
    } else {
        let mv = resolve_lengths(cs.margin, [None; 4], calc).ok()?;
        i64::from(mv[3].unwrap_or_default().raw()) + i64::from(mv[1].unwrap_or_default().raw())
    };
    let outer_size = |v: LayoutUnit| cs.specified_border_size(v, 0, edges);
    let min_size = resolve_length(cs.min_size[0], None, calc).ok()?;
    let max_size = resolve_length(cs.max_size[0], None, calc).ok()?;
    let specified = resolve_length(cs.size[0], None, calc).ok()?;
    let min_bound = min_size.map_or(edges, outer_size);
    let max_bound = max_size.map_or(LayoutUnit::MAX, outer_size).max(min_bound);
    let content_minimum = matches!(cs.overflow[0], Overflow::Visible | Overflow::Clip);
    let minimum = if let Some(sz) = specified.or(min_size) {
        outer_size(sz).min(max_bound)
    } else if !content_minimum {
        edges
    } else {
        let bounds = Some((edges, min_bound, max_bound));
        let mc = upper_min_content_inline(
            tree,
            node,
            cinfo,
            bounds,
            env,
            leaf_memos,
            MAX_MIN_PROBE_DEPTH,
        )?;
        mc.max(min_bound).min(max_bound)
    };
    Some(i64::from(minimum.raw()) + margins)
}

#[inline]
pub(super) fn solve_childless_item(
    tree: &dyn LayoutTree,
    node: NodeKey,
    style: &BoxStyle,
    geometry: &mut ItemGeometry,
    is_leaf: bool,
    memos: &mut Pages<LeafMemo>,
) -> Option<(
    LayoutUnit,
    LayoutUnit,
    LayoutSides,
    Option<LayoutUnit>,
    HeightProof,
)> {
    let calc = tree.calc_table();
    if is_leaf {
        return solve_leaf_grid_item(
            tree,
            node,
            style,
            &mut geometry.space,
            geometry.fit_inline,
            memos,
            calc,
        );
    }
    if geometry.fit_inline {
        // An empty item's min-content and max-content sizes both consist
        // of its padding and border. Fit them before distributing free space.
        let edges = box_edges(style, geometry.space.padding_basis(), calc).ok()?[0];
        let sizes = MinMaxSizes {
            min_content: edges,
            max_content: edges,
        };
        geometry
            .resolve_inline_fit(style, Writing::default(), Some(sizes), calc)
            .ok()?;
    }
    let (w, h, pad, proof) = solve_empty_grid_item(style, &geometry.space, calc)?;
    Some((w, h, pad, None, proof))
}

#[inline]
pub(crate) fn solve_empty_grid_item(
    cs: &BoxStyle,
    space: &ConstraintSpace,
    calc: &CalcTable,
) -> Option<(LayoutUnit, LayoutUnit, LayoutSides, HeightProof)> {
    let pad = if all_zero_edges(&cs.padding) {
        [LayoutUnit::ZERO; 4]
    } else {
        resolve_nonneg_edges(&cs.padding, space.percent_basis[0], calc).ok()?
    };
    let border = cs.padding_edge_inset();
    let edges = [
        pad[3] + pad[1] + border.left + border.right,
        pad[0] + pad[2] + border.top + border.bottom,
    ];
    let mut min = edges;
    let mut max = [LayoutUnit::MAX; 2];
    let mut size = [None; 2];
    for a in 0..2 {
        if !space.ignore_own_bounds[a] {
            [min[a], max[a]] = space.border_limits(cs, a, edges[a], calc).ok()?;
        }
        size[a] = if let Some((fixed, _)) = space.fixed[a] {
            Some(fixed)
        } else if space.ignore_own_size[a] {
            None
        } else {
            space
                .border_size(cs, a, cs.size[a], edges[a], calc)
                .ok()?
                .map(|v| v.min(max[a]).max(min[a]))
        };
    }
    let mut definite = [0, 1].map(|a| size[a].is_some() && space.fixed[a].is_none_or(|p| p.1 .0));
    if let Some(r) = AspectRatio::preferred(cs.aspect_ratio).ok()? {
        let transfer = |v, to| cs.transfer_border_size(r, edges, to, v);
        if let (None, Some(h), false) = (size[0], size[1], space.ignore_own_size[0]) {
            size[0] = Some(transfer(h, 0).min(max[0]).max(min[0]));
            definite[0] = definite[1];
        }
        if size[0].is_none() && size[1].is_none() {
            if !space.ignore_own_bounds[0] && cs.min_size[1] != LengthValue::Auto {
                min[0] = min[0].max(transfer(min[1], 0).min(max[0]));
            }
            if !space.ignore_own_bounds[0] && max[1] != LayoutUnit::MAX {
                max[0] = max[0].min(transfer(max[1], 0).max(min[0]));
            }
        }
        if size[0].is_none() {
            if let Available::Definite(w) = space.available[0] {
                size[0] = Some(w.min(max[0]).max(min[0]));
                definite[0] = true;
            }
        }
        if let (Some(w), None) = (size[0], size[1]) {
            size[1] = Some(transfer(w, 1).min(max[1]).max(min[1]));
            definite[1] = definite[0];
        }
    }
    let w = size[0].unwrap_or_else(|| match space.available[0] {
        Available::Definite(v) if !space.ignore_own_size[0] => v.min(max[0]).max(min[0]),
        _ => edges[0].min(max[0]).max(min[0]),
    });
    let h = size[1].unwrap_or_else(|| edges[1].min(max[1]).max(min[1]));
    let proof = if size[1].is_some_and(|sh| sh == h) && definite[1] {
        HeightProof::Definite
    } else {
        HeightProof::Measured
    };
    Some((w, h, physical_sides(pad), proof))
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_leaf_grid_item(
    tree: &dyn LayoutTree,
    ch: NodeKey,
    cs: &BoxStyle,
    space: &mut ConstraintSpace,
    fit_inline: bool,
    leaf_memos: &mut Pages<LeafMemo>,
    calc: &CalcTable,
) -> Option<(
    LayoutUnit,
    LayoutUnit,
    LayoutSides,
    Option<LayoutUnit>,
    HeightProof,
)> {
    let src = tree.leaf_source(ch).flatten()?;
    let pad = if all_zero_edges(&cs.padding) {
        [LayoutUnit::ZERO; 4]
    } else {
        resolve_nonneg_edges(&cs.padding, space.percent_basis[0], calc).ok()?
    };
    let border = cs.padding_edge_inset();
    let edges = [
        pad[3] + pad[1] + border.left + border.right,
        pad[0] + pad[2] + border.top + border.bottom,
    ];
    if fit_inline {
        let Available::Definite(offer) = space.available[0] else {
            return None;
        };
        let (min_w, max_w, _, _) =
            measure_leaf_cached(tree, ch, src.as_ref(), space.env, [None, None], leaf_memos)?;
        let fitted = (max_w + edges[0]).min(offer).max(min_w + edges[0]);
        let [min, max] = space.border_limits(cs, 0, edges[0], calc).ok()?;
        space.fixed[0] = Some((fitted.min(max).max(min), Definite(true)));
    }
    let ([w, h], baseline, proof) =
        measure_simple_leaf(tree, ch, src.as_ref(), space, edges, leaf_memos)?;
    let bl_box = baseline.map(|b| b + pad[0] + border.top);
    Some((w, h, physical_sides(pad), bl_box, proof))
}
