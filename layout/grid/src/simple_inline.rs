//! Synchronous cold inline fast path for horizontal sparse-row CSS Grids with
//! definite inline size and fixed/flexible explicit columns (no auto-repeat, no
//! `fr` rows, no baselines, no out-of-flow children).
mod patch;
mod patch_env;
pub(crate) mod support;
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::sizing::finalize_simple_tracks;
use crate::tracks::{unit, Breadth, Track};
use exact_layout::*;
use support::{
    exact_intrinsic_inline, item_min_inline_upper, parse_simple_placement, solve_childless_item,
    ColPlace, PlacedGridItem, PrebuiltGuard, MAX_MIN_PROBE_DEPTH,
};

const MAX_SIMPLE_COLS: usize = 32;
const MAX_SIMPLE_ITEMS: usize = 4096;

impl BoxGeometry {
    fn simple_gaps(&self, style: &BoxStyle, calc: &CalcTable) -> Option<[LayoutUnit; 2]> {
        if self.basis[1].is_none() && style.gap[1].reads_basis(calc) {
            return None;
        }
        Some(
            resolve_lengths(style.gap, self.basis, calc)
                .ok()?
                .map(|gap| gap.unwrap_or_default().max(LayoutUnit::ZERO)),
        )
    }

    fn simple_row(&self, style: &BoxStyle, row: usize, calc: &CalcTable) -> Option<Track> {
        use Breadth::{Auto, Fixed};
        let (track, cyclic) = Track::new(
            row as i64,
            (style.grid.rows.len(), style.grid.rows.get(row)),
            &style.grid_container.auto_tracks[1],
            self.basis[1],
            calc,
        )
        .ok()?;
        // A fixed maximum can cap a content-based automatic minimum.
        match (track.min, track.max) {
            (Auto, Auto) | (Fixed(_), Fixed(_) | Auto) if !cyclic => Some(track),
            _ => None,
        }
    }

    fn natural_height_suffices(&self, item: &BoxStyle, calc: &CalcTable) -> bool {
        // A row in a definite grid can shrink below the natural height when
        // the item's preferred height depends on the row.
        self.basis[1].is_none()
            || item.automatic_content_minimum(1)
            || matches!(resolve_length(item.size[1], None, calc), Ok(Some(_)))
    }
}

/// The initial layout and a patch must agree on which items can be
/// solved without measuring intrinsic keywords or reviewing columns.
struct ItemSolvers {
    block: bool,
    flex: bool,
    leaf: bool,
}

impl ItemSolvers {
    fn new(cold: &mut ColdContext<'_>) -> Self {
        Self {
            block: cold.has_builtin(Solver::Block),
            flex: cold.has_builtin(Solver::Flex),
            leaf: cold.has_builtin_leaf(),
        }
    }

    fn eligible(
        &self,
        tree: &dyn LayoutTree,
        parent: &BoxStyle,
        calc: &CalcTable,
        node: NodeKey,
        info: &NodeInfo<'_>,
    ) -> Option<(bool, bool)> {
        let style = info.style;
        if !matches!(style.position, Position::Static | Position::Relative)
            || style.order != 0
            || style.writing != Writing::default()
            || style.columns.is_some()
            || style.uses_intrinsic_keyword(0)
            || style.has_intrinsic_bounds(1)
            || info.has_text
            || info.deps.nan_lengths != 0
            || row_dependent_ratio(style, calc).ok()?.is_some()
        {
            return None;
        }
        let has_kids = !info.children.is_empty();
        let is_leaf = !has_kids && info.has_leaf;
        let supported = match style.display {
            Display::Block => self.block,
            Display::Flex => self.flex,
            Display::Grid | Display::GridLanes => true,
            _ => return None,
        };
        if has_kids {
            if !supported || info.has_leaf || !non_scrolling_overflow(style) {
                return None;
            }
        } else {
            if style.is_scroll_container()
                || !style
                    .overflow
                    .iter()
                    .all(|v| matches!(v, Overflow::Visible | Overflow::Clip))
            {
                return None;
            }
            if is_leaf {
                if !self.leaf
                    || style.aspect_ratio.is_some()
                    || style.leaf_sizing.is_replaced()
                    || matches!(style.leaf_sizing, LeafSizing::Block { .. })
                    || tree.text_style(node).properties.is_some()
                    || !tree
                        .leaf_source(node)
                        .flatten()
                        .is_some_and(|src| src.natural_block_is_final())
                {
                    return None;
                }
            } else if !supported
                || (style.aspect_ratio.is_some() && style.display != Display::Block)
            {
                return None;
            }
        }
        for axis in 0..2 {
            if matches!(
                item_alignment(parent, style, axis).0,
                AlignSelf::Baseline | AlignSelf::LastBaseline
            ) {
                return None;
            }
        }
        Some((has_kids, is_leaf))
    }
}

/// Only a matching slot in the previous grid can skip a new observation.
/// A patch can also supply a prior child for recursive layout on a cache miss.
fn layout_container(
    ctx: &StepContext<'_>,
    (node, info): (NodeKey, &NodeInfo<'_>),
    space: &ConstraintSpace,
    slot: Option<(FragmentId, usize)>,
    prior: Option<FragmentId>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<(FragmentId, u64, bool)> {
    let arena = ctx.arena;
    if let Some((parent, index)) = slot.filter(|_| !cold.has_patched(node)) {
        if let Some(id) = arena.reuse_child_if_matches(
            parent, index, node, info.epoch, space, info.deps, info.hints,
        ) {
            return Some((id, 0, true));
        }
    }
    let solver = info.style.display.child_solver();
    if let Some(id) = cold.lookup_cached(
        arena, node, solver, space, info.deps, info.hints, info.epoch,
    ) {
        return Some((id, 0, false));
    }
    let previous = prior.or_else(|| {
        let (parent, index) = slot?;
        arena.prev_child_at(parent, index, node).map(|(id, _)| id)
    });
    let child = StepContext {
        prior: None,
        tree: ctx.tree,
        arena,
        node,
        key: None,
        child: None,
        child_proof: None,
        provisional: ctx.provisional,
        shaping: &[],
        inline_cache: None,
    };
    let question = QuestionKind::Layout(*space);
    let Ok(FrameAnswer::Layout(id)) =
        cold.try_answer(solver, &question, &child, previous, budget)?
    else {
        return None;
    };
    let serial = if cold.recording_obs() {
        cold.last_serial()
    } else {
        0
    };
    Some((id, serial, false))
}

#[inline(never)]
pub(crate) fn try_answer_cold_grid(
    kind: &QuestionKind,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<Result<FrameAnswer, LayoutRefusal>> {
    let obs_mark = cold.obs_mark();
    let res = try_answer_cold_grid_inner(kind, ctx, cold, budget);
    if !matches!(res, Some(Ok(_))) {
        cold.truncate_obs(obs_mark);
    }
    res
}

#[inline(never)]
fn try_answer_cold_grid_inner(
    kind: &QuestionKind,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<Result<FrameAnswer, LayoutRefusal>> {
    if ctx.provisional.is_some() || !cold.has_builtin(Solver::Grid) || cold.is_declined(ctx.node) {
        return None;
    }
    let (QuestionKind::Layout(sp) | QuestionKind::Measure(sp)) = kind else {
        return None;
    };
    if sp.fragmentainer.is_some()
        || sp.block_measurement_target().is_some()
        || sp.exclusions.is_some()
        || sp.writing != Writing::default()
        || sp.available[0] == Available::MinContent
        || sp.available[1] == Available::MinContent
    {
        return None;
    }
    let tree = ctx.tree;
    let node = ctx.node;
    let info = tree.node_info(node);
    let s = info.style;
    if s.display.is_grid_lanes() {
        return crate::lanes::incremental::try_answer_cold_grid_lanes(kind, ctx, cold, budget);
    }
    if s.display != Display::Grid
        || s.writing != Writing::default()
        || s.aspect_ratio.is_some()
        || !non_scrolling_overflow(s)
        || s.columns.is_some()
        || s.uses_intrinsic_keyword(0)
        || intrinsic_row_bounds(s, kind) != [false; 2]
        || info.has_text
        || info.has_leaf
        || tree.text_style(node).properties.is_some()
        || s.grid_container.auto_repeat[0].is_some()
        || s.grid_container.auto_repeat[1].is_some()
        || s.grid_container.auto_flow.axis != GridFlowAxis::Row
        || s.grid.columns.is_empty()
        || s.grid.columns.len() > MAX_SIMPLE_COLS
    {
        return None;
    }
    let kids = info.children;
    if kids.is_empty() || kids.len() > MAX_SIMPLE_ITEMS {
        return None;
    }
    if cold.prev.is_some() && kids.len() >= 4 {
        if let Some(res) = patch::try_patch_prev_grid(kind, ctx, cold, budget) {
            return Some(res);
        }
    }
    if s.grid_container.auto_flow.packing != GridPacking::Sparse {
        return None;
    }
    let needed = (kids.len() as u32).saturating_mul(3).saturating_add(4);
    if budget.remaining < needed {
        cold.mark_transient_decline();
        return None;
    }

    let calc = tree.calc_table();
    let geom = BoxGeometry::new(s, kind, calc).ok()?;
    let basis_x = geom.basis[0]?;
    let ncols = s.grid.columns.len();

    // 1. Initialize and verify explicit column tracks.
    let mut col_tracks: [Track; MAX_SIMPLE_COLS] = core::array::from_fn(|_| Track::collapsed());
    let mut any_auto_min_col = false;
    let mut any_auto_col = false;
    for (c, track_spec) in s.grid.columns.iter().enumerate() {
        let (tr, cyclic) = Track::new(
            c as i64,
            (ncols, Some(track_spec)),
            &[],
            Some(basis_x),
            calc,
        )
        .ok()?;
        if cyclic {
            return None;
        }
        let ok = (matches!(tr.min, Breadth::Fixed(_))
            && matches!(tr.max, Breadth::Fixed(_) | Breadth::Flex(_)))
            || (tr.min == Breadth::Auto && matches!(tr.max, Breadth::Flex(_) | Breadth::Auto));
        if !ok {
            return None;
        }
        if tr.min == Breadth::Auto && matches!(tr.max, Breadth::Flex(_)) {
            any_auto_min_col = true;
        }
        if tr.min == Breadth::Auto && tr.max == Breadth::Auto {
            any_auto_col = true;
        }
        col_tracks[c] = tr;
    }
    let [col_gap, row_gap] = geom.simple_gaps(s, calc)?;

    let cols = &mut col_tracks[..ncols];

    let solvers = ItemSolvers::new(cold);

    // 2. Scan and place items in sparse row order (validating eligibility in one pass).
    let mut items: Vec<PlacedGridItem> = Vec::with_capacity(kids.len());
    let mut cur_row = 0usize;
    let mut cur_col = 0usize;
    let mut max_row = 0usize;
    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None {
            continue;
        }
        let (has_kids, is_leaf) = solvers.eligible(tree, s, calc, ch, &cinfo)?;
        let place =
            parse_simple_placement(cs.grid_item.placement[0], cs.grid_item.placement[1], ncols)?;
        let (row, col_start, col_end) = match place {
            ColPlace::Auto(span) => {
                if cur_col + span > ncols {
                    cur_row += 1;
                    cur_col = 0;
                }
                let r = cur_row;
                let c0 = cur_col;
                let c1 = c0 + span;
                cur_col = c1;
                if cur_col == ncols {
                    cur_row += 1;
                    cur_col = 0;
                }
                (r, c0, c1)
            }
            ColPlace::Definite(c0, c1) => {
                if c0 < cur_col {
                    cur_row += 1;
                }
                let r = cur_row;
                cur_col = c1;
                if cur_col == ncols {
                    cur_row += 1;
                    cur_col = 0;
                }
                (r, c0, c1)
            }
        };
        max_row = max_row.max(row);
        if any_auto_col {
            let touches_auto = (col_start..col_end)
                .any(|c| cols[c].min == Breadth::Auto && cols[c].max == Breadth::Auto);
            let single_auto_min_flex = col_end - col_start == 1
                && cols[col_start].min == Breadth::Auto
                && matches!(cols[col_start].max, Breadth::Flex(_));
            if touches_auto || single_auto_min_flex {
                if col_end - col_start != 1 {
                    return None;
                }
                let c = col_start;
                if cs.aspect_ratio.is_some()
                    || cs.size[0].reads_basis(calc)
                    || cs.min_size[0].reads_basis(calc)
                    || cs.max_size[0].reads_basis(calc)
                    || cs.padding.iter().any(|p| p.reads_basis(calc))
                    || cs
                        .margin
                        .iter()
                        .any(|m| *m == LengthValue::Auto || m.reads_basis(calc))
                {
                    return None;
                }
                let m = if all_zero_edges(&cs.margin) {
                    LayoutUnit::ZERO
                } else {
                    let mv = resolve_signed_edges(&cs.margin, None, calc).ok()?;
                    mv[3] + mv[1]
                };
                let edges_x = box_edges(cs, None, calc).ok()?[0];
                let outer_x = |v: LayoutUnit| cs.specified_border_size(v, 0, edges_x);
                let spec_x = resolve_length(cs.size[0], None, calc).ok()?;
                let min_x = resolve_length(cs.min_size[0], None, calc).ok()?;
                let max_x = resolve_length(cs.max_size[0], None, calc).ok()?;
                let min_bound = min_x.map_or(edges_x, outer_x);
                let max_bound = max_x.map_or(LayoutUnit::MAX, outer_x).max(min_bound);
                let content_min = matches!(cs.overflow[0], Overflow::Visible | Overflow::Clip);
                let explicit_min = spec_x.or(min_x).map(|sz| outer_x(sz).min(max_bound));
                let (min_contrib, max_contrib) = if !touches_auto {
                    if let Some(em) = explicit_min {
                        (em + m, LayoutUnit::ZERO)
                    } else if !content_min {
                        (edges_x + m, LayoutUnit::ZERO)
                    } else {
                        let (min_c, _) = exact_intrinsic_inline(
                            tree,
                            ch,
                            sp.env,
                            cold.leaf_memos,
                            MAX_MIN_PROBE_DEPTH,
                        )?;
                        (min_c + m, LayoutUnit::ZERO)
                    }
                } else {
                    let (min_c, max_c) = exact_intrinsic_inline(
                        tree,
                        ch,
                        sp.env,
                        cold.leaf_memos,
                        MAX_MIN_PROBE_DEPTH,
                    )?;
                    let min_b = if let Some(em) = explicit_min {
                        em
                    } else if content_min {
                        min_c
                    } else {
                        edges_x
                    };
                    (min_b + m, max_c + m)
                };
                if min_contrib > cols[c].base {
                    cols[c].base = min_contrib;
                }
                if touches_auto {
                    let lim = cols[c].limit.unwrap_or(cols[c].base).max(cols[c].base);
                    if max_contrib > lim {
                        cols[c].limit = Some(max_contrib);
                    }
                }
            }
        }
        items.push(PlacedGridItem {
            node: ch,
            row,
            col_start,
            col_end,
            has_kids,
            is_leaf,
            natural_reusable: has_kids && natural_grid_item(tree, ch, cs),
            display: cs.display,
            nat_size: [LayoutUnit::ZERO; 2],
            nat_padding: LayoutSides::default(),
            nat_baseline: None,
            nat_overflow: LayoutRect::default(),
            nat_baselines: Baselines::default(),
            nat_proof: HeightProof::Measured,
            probe_avail_x: Available::MaxContent,
            probe_fixed_x: None,
            probe_percent_x: None,
            probe_fit_inline: false,
            obs_serial: 0,
            obs_reused_prev: false,
        });
    }
    if items.is_empty() {
        return None;
    }

    let inner_x = finalize_simple_tracks(
        cols,
        col_gap,
        Some(basis_x),
        geom.limits[0][0],
        geom.limits[0][1],
        geom.align[0],
    );

    if any_auto_min_col {
        for it in &items {
            if any_auto_col && it.col_end - it.col_start == 1 {
                continue;
            }
            let mut k_auto = 0i64;
            let mut min_auto_w = i64::MAX;
            let mut non_auto_sum = 0i64;
            for c in it.col_start..it.col_end {
                let w = i64::from(cols[c].base.raw());
                if cols[c].min == Breadth::Auto && matches!(cols[c].max, Breadth::Flex(_)) {
                    k_auto += 1;
                    min_auto_w = min_auto_w.min(w);
                } else {
                    non_auto_sum += w;
                }
            }
            if k_auto > 0 {
                let cinfo = tree.node_info(it.node);
                let span_gaps = i64::from(col_gap.raw()) * (it.col_end - it.col_start - 1) as i64;
                let allowed = min_auto_w * k_auto + non_auto_sum + span_gaps;
                let min_upper =
                    item_min_inline_upper(tree, it.node, &cinfo, sp.env, cold.leaf_memos)?;
                if min_upper > allowed {
                    return None;
                }
            }
        }
    }

    // 3. Initialize and verify row tracks.
    let nrows = s.grid.rows.len().max(max_row + 1);
    let mut rows: Vec<Track> = Vec::with_capacity(nrows);
    for r in 0..nrows {
        rows.push(geom.simple_row(s, r, calc)?);
    }

    // 4. Pass 2: Measure natural block height for every item & accumulate row bases.
    let prev = cold.prev;
    let mut guard = PrebuiltGuard::new(ctx.arena, items.len());
    for (idx, it) in items.iter_mut().enumerate() {
        let cinfo = tree.node_info(it.node);
        let cs = cinfo.style;
        let col_x = cols[it.col_start].start;
        let last_col = &cols[it.col_end - 1];
        let col_w = unit(last_col.start - col_x + i64::from(last_col.base.raw()));
        let area_x = col_x + i64::from(geom.start[0].raw());
        let mut mgeo = ItemGeometry::new(
            (&geom, s),
            (cs, it.is_leaf),
            [(area_x, col_w), (0, LayoutUnit::ZERO)],
            true,
            calc,
        )
        .ok()?;
        let row_track = &mut rows[it.row];
        if row_track.min == Breadth::Auto && !geom.natural_height_suffices(cs, calc) {
            return None;
        }
        let needs_row_height = row_track.min == Breadth::Auto || row_track.max == Breadth::Auto;

        if it.has_kids {
            if mgeo.fit_inline {
                return None;
            }
            if needs_row_height {
                let (cid, serial, reused) = layout_container(
                    ctx,
                    (it.node, &cinfo),
                    &mgeo.space,
                    prev.map(|id| (id, idx)),
                    None,
                    cold,
                    budget,
                )?;
                it.obs_serial = serial;
                it.obs_reused_prev = reused;
                let (sz, ov, bl, pr, oof_empty) = ctx.arena.with(cid, |f| {
                    (
                        [f.size.width, f.size.height],
                        f.overflow_for_parent(cs),
                        f.baselines,
                        f.proof,
                        f.out_of_flow.is_empty(),
                    )
                });
                if !oof_empty {
                    ctx.arena.release(cid);
                    return None;
                }
                guard.set(idx, cid);
                it.nat_size = sz;
                it.nat_overflow = ov;
                it.nat_baselines = bl;
                it.nat_proof = pr;
                it.probe_avail_x = mgeo.space.available[0];
                it.probe_fixed_x = mgeo.space.fixed[0];
                it.probe_percent_x = mgeo.space.percent_basis[0];
                it.probe_fit_inline = mgeo.fit_inline;
            }
        } else {
            let (w, h, pad, bl, pr) =
                solve_childless_item(tree, it.node, cs, &mut mgeo, it.is_leaf, cold.leaf_memos)?;
            it.nat_size = [w, h];
            it.nat_padding = pad;
            it.nat_baseline = bl;
            it.nat_proof = pr;
        }
        if needs_row_height {
            let mb = mgeo.margin[1][0].unwrap_or_default() + mgeo.margin[1][1].unwrap_or_default();
            let contrib_h = it.nat_size[1] + mb;
            if row_track.min == Breadth::Auto {
                row_track.base = row_track.base.max(contrib_h);
            }
            if row_track.max == Breadth::Auto
                && contrib_h > row_track.limit.unwrap_or(row_track.base)
            {
                row_track.limit = Some(contrib_h);
            }
        }
    }

    // 5. Finalize row heights and positions (matching `AxisSizing`).
    let inner_y = finalize_simple_tracks(
        &mut rows,
        row_gap,
        geom.basis[1],
        geom.limits[1][0],
        geom.limits[1][1],
        geom.align[1],
    );
    let total_size = LayoutSize {
        width: inner_x + geom.edges[0],
        height: inner_y + geom.edges[1],
    };

    // 6. Pass 4: Finalize (re-layout only stretched/dependent containers) and place children.
    let rec_obs = cold.recording_obs();
    let prev_keep_serial = if rec_obs {
        prev.and_then(|pf| {
            let norm = sp.normalize_for(info.deps, info.hints);
            let ok = ctx.arena.with(pf, |f| {
                f.node == node
                    && f.children.len() == items.len()
                    && f.out_of_flow.is_empty()
                    && f.provisional == ctx.provisional
                    && ctx.arena.space(f.key.0) == norm
            });
            ok.then(|| cold.prev_serial(node)).flatten()
        })
    } else {
        None
    };
    let my_serial = if rec_obs {
        prev_keep_serial.unwrap_or_else(|| cold.alloc_serial())
    } else {
        0
    };
    let mut placed = ChildList::with_hint(items.len());
    let mut overflow = border_box(total_size);
    let mut scroll_content = s.is_scroll_container().then(ScrollContent::default);
    let mut first_bl: Option<((usize, usize), LayoutUnit)> = None;
    let mut last_bl: Option<((usize, usize), LayoutUnit)> = None;
    let mut proved = true;

    for (idx, it) in items.iter_mut().enumerate() {
        let cinfo = tree.node_info(it.node);
        let cs = cinfo.style;
        let col_x = cols[it.col_start].start;
        let last_col = &cols[it.col_end - 1];
        let col_w = unit(last_col.start - col_x + i64::from(last_col.base.raw()));
        let row_y = rows[it.row].start;
        let row_h = rows[it.row].base;
        let area = [
            (col_x + i64::from(geom.start[0].raw()), col_w),
            (row_y + i64::from(geom.start[1].raw()), row_h),
        ];
        let mut fgeo = ItemGeometry::new((&geom, s), (cs, it.is_leaf), area, false, calc).ok()?;

        let (cid, f_size, f_ov, f_bls, f_proof) = if it.has_kids {
            if fgeo.fit_inline {
                return None;
            }
            let can_reuse_prebuilt = guard.ids[idx].is_some()
                && row_basis_independent(cinfo.deps)
                && !it.probe_fit_inline
                && it.probe_percent_x == fgeo.space.percent_basis[0]
                && it.probe_avail_x == fgeo.space.available[0]
                && it.probe_fixed_x == fgeo.space.fixed[0]
                && (fgeo.space.fixed[1].is_none()
                    || (it.natural_reusable
                        && fgeo.space.fixed[1].is_some_and(|(th, d)| d.0 && th == it.nat_size[1])));
            if can_reuse_prebuilt {
                let cid = guard.take(idx).unwrap();
                (
                    cid,
                    LayoutSize {
                        width: it.nat_size[0],
                        height: it.nat_size[1],
                    },
                    it.nat_overflow,
                    it.nat_baselines,
                    it.nat_proof,
                )
            } else {
                let (cid, serial, reused) = layout_container(
                    ctx,
                    (it.node, &cinfo),
                    &fgeo.space,
                    prev.map(|id| (id, idx)),
                    None,
                    cold,
                    budget,
                )?;
                it.obs_serial = serial;
                it.obs_reused_prev = reused;
                let (sz, ov, bl, pr, oof_empty) = ctx.arena.with(cid, |f| {
                    (
                        f.size,
                        f.overflow_for_parent(cs),
                        f.baselines,
                        f.proof,
                        f.out_of_flow.is_empty(),
                    )
                });
                if !oof_empty {
                    ctx.arena.release(cid);
                    return None;
                }
                (cid, sz, ov, bl, pr)
            }
        } else {
            let (w, h, pad, bl, pr) = if it.is_leaf
                && fgeo.space.fixed[1].is_none()
                && !fgeo.fit_inline
                && cs.size[1] == LengthValue::Auto
                && row_basis_independent(cinfo.deps)
            {
                (
                    it.nat_size[0],
                    it.nat_size[1],
                    it.nat_padding,
                    it.nat_baseline,
                    it.nat_proof,
                )
            } else {
                solve_childless_item(tree, it.node, cs, &mut fgeo, it.is_leaf, cold.leaf_memos)?
            };
            let bls = Baselines {
                first: bl,
                last: bl,
            };
            let sz = LayoutSize {
                width: w,
                height: h,
            };
            let reused_prev = if cold.has_patched(it.node) {
                None
            } else {
                prev.and_then(|pf| {
                    ctx.arena.reuse_child_if_matches(
                        pf,
                        idx,
                        it.node,
                        cinfo.epoch,
                        &fgeo.space,
                        cinfo.deps,
                        cinfo.hints,
                    )
                })
            };
            let cid = if let Some(reused) = reused_prev {
                it.obs_reused_prev = true;
                it.obs_serial = 0;
                reused
            } else {
                it.obs_reused_prev = false;
                it.obs_serial = if rec_obs { cold.alloc_serial() } else { 0 };
                ctx.arena.insert_leaf_in_space(
                    &fgeo.space,
                    cinfo.deps,
                    cinfo.hints,
                    cinfo.epoch,
                    it.node,
                    sz,
                    pad,
                    cs.border,
                    bls,
                    (!it.is_leaf && it.display == Display::Block).then_some(LayoutUnit::ZERO),
                    pr,
                )
            };
            (
                cid,
                sz,
                LayoutRect {
                    width: w,
                    height: h,
                    ..Default::default()
                },
                bls,
                pr,
            )
        };

        let ox = fgeo.offset(0, f_size.width);
        let oy = fgeo.offset(1, f_size.height);
        let offset = LayoutPoint {
            x: unit(ox),
            y: unit(oy),
        };
        let first_key = (it.row, it.col_start);
        let last_key = (it.row + 1, it.col_start);
        let own_bl =
            |child: Option<LayoutUnit>| unit(oy + i64::from(child.unwrap_or(f_size.height).raw()));
        if first_bl.is_none_or(|(k, _)| first_key < k) {
            first_bl = Some((first_key, own_bl(f_bls.first)));
        }
        if last_bl.is_none_or(|(k, _)| last_key >= k) {
            last_bl = Some((last_key, own_bl(f_bls.last.or(f_bls.first))));
        }
        proved &= f_proof != HeightProof::Unproved;

        let offset = if cs.position == Position::Relative && cs.inset != [LengthValue::Auto; 4] {
            let Ok(delta) =
                relative_offset(cs.inset, fgeo.size.map(Some), Writing::default(), calc)
            else {
                ctx.arena.release(cid);
                return None;
            };
            LayoutPoint {
                x: offset.x + delta.x,
                y: offset.y + delta.y,
            }
        } else {
            offset
        };

        if let Some(scroll) = &mut scroll_content {
            let margin = LayoutSides {
                top: fgeo.margin[1][0].unwrap_or_default(),
                right: fgeo.margin[0][1].unwrap_or_default(),
                bottom: fgeo.margin[1][1].unwrap_or_default(),
                left: fgeo.margin[0][0].unwrap_or_default(),
            };
            scroll.include_flow(offset, f_size, margin, geom.padding, [false, false]);
            scroll.include_in_flow(f_ov, offset, s.scrollport(total_size), [false, false]);
        } else {
            overflow = union(overflow, f_ov, offset);
        }
        if rec_obs && (prev_keep_serial.is_none() || !it.obs_reused_prev) {
            let sp_id = ctx.arena.with(cid, |f| f.key.0);
            let final_sp = ctx.arena.space(sp_id);
            let col_auto = (it.col_start..it.col_end)
                .any(|c| cols[c].min == Breadth::Auto || cols[c].max == Breadth::Auto);
            let row_auto = rows[it.row].min == Breadth::Auto || rows[it.row].max == Breadth::Auto;
            let ineligible = (col_auto && final_sp.fixed[0].is_some())
                || (row_auto && final_sp.fixed[1].is_some());
            cold.record_obs(ColdObs {
                parent: node,
                parent_solver: Solver::Grid,
                parent_run: my_serial,
                child: it.node,
                child_solver: it.display.child_solver(),
                child_run: (it.obs_serial != 0).then_some(it.obs_serial),
                fragment: cid,
                space: sp_id,
                ineligible,
                measure_unconstrained_block: false,
                intrinsic_sizes: None,
            });
        }
        placed.push_retained(
            ctx.arena,
            PlacedChild {
                offset,
                fragment: cid,
            },
        );
    }

    if let Some(scroll) = &mut scroll_content {
        let first_c = cols[0].start;
        let last_c = &cols[ncols - 1];
        let c_span = [first_c, last_c.start + i64::from(last_c.base.raw())];
        let first_r = rows[0].start;
        let last_r = &rows[nrows - 1];
        let r_span = [first_r, last_r.start + i64::from(last_r.base.raw())];
        let logical = [unit(c_span[1] - c_span[0]), unit(r_span[1] - r_span[0])];
        scroll.include_flow(
            LayoutPoint {
                x: unit(i64::from(geom.start[0].raw()) + c_span[0]),
                y: unit(i64::from(geom.start[1].raw()) + r_span[0]),
            },
            LayoutSize {
                width: logical[0],
                height: logical[1],
            },
            LayoutSides::default(),
            geom.padding,
            [false, false],
        );
    }

    budget.charge((items.len() as u32).saturating_mul(3).saturating_add(3));
    #[cfg(debug_assertions)]
    {
        budget.layout_work.child_questions += items.len() as u32;
    }

    let scroll = scroll_content.and_then(|c| c.finish(s, total_size, [false, false]));
    let final_overflow = scroll
        .as_deref()
        .map_or(overflow, |sc| sc.border_overflow(total_size));
    let proof = if geom.definite_block && geom.basis[1] == Some(inner_y) {
        HeightProof::Definite
    } else if proved {
        HeightProof::Measured
    } else {
        HeightProof::Unproved
    };
    let frag = Fragment {
        node,
        key: ctx.key.unwrap_or_default(),
        size: total_size,
        children: placed,
        baselines: Baselines {
            first: first_bl.map(|(_, v)| v),
            last: last_bl.map(|(_, v)| v),
        },
        padding: geom.padding,
        border: s.border,
        overflow: final_overflow,
        scroll,
        proof,
        provisional: ctx.provisional,
        ..Default::default()
    };
    let id = if ctx.key.is_some() {
        ctx.arena.insert(frag)
    } else {
        ctx.arena
            .insert_in_space(sp, info.deps, info.hints, info.epoch, frag)
    };
    if rec_obs {
        cold.set_last_serial(my_serial);
    }
    Some(Ok(FrameAnswer::Layout(id)))
}
