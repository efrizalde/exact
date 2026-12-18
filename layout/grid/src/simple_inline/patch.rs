//! Chunk-shared incremental patch for CSS Grids in cold-inline mode.
//!
//! When a small set of grid items changed (or their descendants changed) without
//! altering the container's geometry, item count, or column track widths:
//! - In-place patch (Sparse & Dense): re-solves only the dirty item(s) when
//!   row heights are unchanged.
//! - Single-row patch (Sparse): when a single row's height changes by `dy`,
//!   re-solves only the `<= ncols` cells on that row and shifts subsequent rows
//!   via `ChildList::shift_y_from`.
use super::patch_env::{recover_extent, rect_fits_in_box, ItemCell, PatchEnv};
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::simple_inline::support::{
    exact_intrinsic_inline, item_min_inline_upper, parse_simple_placement, ColPlace,
    MAX_MIN_PROBE_DEPTH,
};
use crate::simple_inline::{MAX_SIMPLE_COLS, MAX_SIMPLE_ITEMS};
use crate::sizing::finalize_simple_tracks;
use crate::style::ContentAlign;
use crate::tracks::{unit, Breadth, Track};
use exact_layout::*;

const MAX_DIRTY: usize = 8;
const MAX_DENSE_ROWS: usize = 256;

#[inline]
fn parse_dense_span(line: [GridLine; 2], limit: usize) -> Option<usize> {
    match line {
        [GridLine::Auto, GridLine::Auto] => Some(1),
        [GridLine::Auto, GridLine::Span(k)] | [GridLine::Span(k), GridLine::Auto]
            if k >= 1 && (k as usize) <= limit =>
        {
            Some(k as usize)
        }
        _ => None,
    }
}

fn place_items(
    tree: &dyn LayoutTree,
    kids: &[NodeKey],
    ncols: usize,
    is_dense: bool,
    dirty: &[usize],
) -> Option<(Vec<ItemCell>, usize, [Option<usize>; MAX_SIMPLE_COLS])> {
    let mut cells = Vec::with_capacity(kids.len());
    let mut max_row = 0usize;
    let mut clean_col_sample = [None; MAX_SIMPLE_COLS];
    if !is_dense {
        let (mut cur_row, mut cur_col) = (0usize, 0usize);
        for (i, &ch) in kids.iter().enumerate() {
            let cs = tree.style(ch);
            if cs.display == Display::None || cs.order != 0 {
                return None;
            }
            let place = parse_simple_placement(
                cs.grid_item.placement[0],
                cs.grid_item.placement[1],
                ncols,
            )?;
            let (row, c0, c1) = match place {
                ColPlace::Auto(span) => {
                    if cur_col + span > ncols {
                        cur_row += 1;
                        cur_col = 0;
                    }
                    let (r, s0, s1) = (cur_row, cur_col, cur_col + span);
                    cur_col = s1;
                    if cur_col == ncols {
                        cur_row += 1;
                        cur_col = 0;
                    }
                    (r, s0, s1)
                }
                ColPlace::Definite(s0, s1) => {
                    if s0 < cur_col {
                        cur_row += 1;
                    }
                    let r = cur_row;
                    cur_col = s1;
                    if cur_col == ncols {
                        cur_row += 1;
                        cur_col = 0;
                    }
                    (r, s0, s1)
                }
            };
            max_row = max_row.max(row);
            if c1 - c0 == 1 && clean_col_sample[c0].is_none() && !dirty.contains(&i) {
                clean_col_sample[c0] = Some(i);
            }
            cells.push(ItemCell {
                row_start: row,
                row_end: row + 1,
                col_start: c0,
                col_end: c1,
            });
        }
    } else {
        let mut occ = [0u32; MAX_DENSE_ROWS];
        for (i, &ch) in kids.iter().enumerate() {
            let cs = tree.style(ch);
            if cs.display == Display::None || cs.order != 0 {
                return None;
            }
            let cspan = parse_dense_span(cs.grid_item.placement[0], ncols)?;
            let rspan = parse_dense_span(cs.grid_item.placement[1], 8)?;
            let mask = ((1u64 << cspan) - 1) as u32;
            let mut placed = None;
            'search: for r in 0..=MAX_DENSE_ROWS.saturating_sub(rspan) {
                for c in 0..=(ncols - cspan) {
                    let bits = mask << c;
                    if (r..r + rspan).all(|rr| (occ[rr] & bits) == 0) {
                        for rr in r..r + rspan {
                            occ[rr] |= bits;
                        }
                        placed = Some((r, r + rspan, c, c + cspan));
                        break 'search;
                    }
                }
            }
            let (r0, r1, c0, c1) = placed?;
            max_row = max_row.max(r1 - 1);
            if c1 - c0 == 1 && clean_col_sample[c0].is_none() && !dirty.contains(&i) {
                clean_col_sample[c0] = Some(i);
            }
            cells.push(ItemCell {
                row_start: r0,
                row_end: r1,
                col_start: c0,
                col_end: c1,
            });
        }
    }
    Some((cells, max_row, clean_col_sample))
}

#[allow(clippy::too_many_arguments)]
fn check_auto_min_bound(
    tree: &dyn LayoutTree,
    ch: NodeKey,
    cell: ItemCell,
    cols: &[Track],
    col_gap: LayoutUnit,
    env: EnvRevision,
    memos: &mut Pages<LeafMemo>,
    slack: i64,
) -> Option<()> {
    let mut k_auto = 0i64;
    let mut min_auto_w = i64::MAX;
    let mut non_auto_sum = 0i64;
    for c in cell.col_start..cell.col_end {
        let w = i64::from(cols[c].base.raw());
        if cols[c].min == Breadth::Auto && matches!(cols[c].max, Breadth::Flex(_)) {
            k_auto += 1;
            min_auto_w = min_auto_w.min(w);
        } else {
            non_auto_sum += w;
        }
    }
    if k_auto > 0 {
        let cinfo = tree.node_info(ch);
        let span_gaps = i64::from(col_gap.raw()) * (cell.col_end - cell.col_start - 1) as i64;
        let allowed = min_auto_w * k_auto + non_auto_sum + span_gaps - slack;
        let min_upper = item_min_inline_upper(tree, ch, &cinfo, env, memos)?;
        if min_upper > allowed {
            return None;
        }
    }
    Some(())
}

#[allow(clippy::too_many_arguments)]
fn verify_columns(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    s: &BoxStyle,
    kids: &[NodeKey],
    list: &ChildList,
    cells: &[ItemCell],
    dirty: &[usize],
    cols: &mut [Track],
    clean_col_sample: &[Option<usize>; MAX_SIMPLE_COLS],
    col_gap: LayoutUnit,
    basis_x: LayoutUnit,
    geom: &BoxGeometry,
    old_width: LayoutUnit,
    any_auto_col: bool,
    any_auto_min_col: bool,
    env: EnvRevision,
    memos: &mut Pages<LeafMemo>,
    calc: &CalcTable,
) -> Option<()> {
    let recover_clean_col_w = |si: usize| -> Option<LayoutUnit> {
        let sp = arena.space(arena.with(list.get(si)?.fragment, |f| f.key.0));
        recover_extent(tree, s, calc, kids[si], &sp, 0, None)
    };

    let ncols = cols.len();
    if !any_auto_col {
        let inner_x = finalize_simple_tracks(
            cols,
            col_gap,
            Some(basis_x),
            geom.limits[0][0],
            geom.limits[0][1],
            geom.align[0],
        );
        if old_width != inner_x + geom.edges[0] {
            return None;
        }
        if any_auto_min_col {
            for c in 0..ncols {
                if let Some(si) = clean_col_sample[c] {
                    if recover_clean_col_w(si)? != cols[c].base {
                        return None;
                    }
                }
            }
            for &di in dirty {
                check_auto_min_bound(tree, kids[di], cells[di], cols, col_gap, env, memos, 0)?;
            }
        }
        return Some(());
    }

    let mut settled_w = [LayoutUnit::ZERO; MAX_SIMPLE_COLS];
    let mut was_auto_mask = 0u32;
    let mut settled_sum = i64::from(col_gap.raw()) * ncols.saturating_sub(1) as i64;
    for c in 0..ncols {
        let si = clean_col_sample[c]?;
        let w = recover_clean_col_w(si)?;
        settled_w[c] = w;
        settled_sum += i64::from(w.raw());
        if cols[c].min == Breadth::Auto && cols[c].max == Breadth::Auto {
            was_auto_mask |= 1u32 << c;
            cols[c].min = Breadth::Fixed(w);
            cols[c].max = Breadth::Fixed(w);
            cols[c].base = w;
            cols[c].limit = Some(w);
        }
    }
    let inner_x = finalize_simple_tracks(
        cols,
        col_gap,
        Some(basis_x),
        geom.limits[0][0],
        geom.limits[0][1],
        geom.align[0],
    );
    for c in 0..ncols {
        if (was_auto_mask & (1u32 << c)) != 0 {
            cols[c].min = Breadth::Auto;
            cols[c].max = Breadth::Auto;
        }
    }
    if old_width != inner_x + geom.edges[0] {
        return None;
    }
    // Check whether settled widths match `finalize_simple_tracks` verbatim, or
    // within ±1/64 px when `ContentAlign::Stretch` absorbed a 1-unit `fr` remainder
    // into an `auto` column and all settled columns tile `inner_x` exactly.
    let exact_match = (0..ncols).all(|c| cols[c].base == settled_w[c]);
    if !exact_match {
        let tight_tile = settled_sum == i64::from(inner_x.raw())
            && matches!(geom.align[0], ContentAlign::Start | ContentAlign::Stretch)
            && (0..ncols).all(|c| (cols[c].base.raw() - settled_w[c].raw()).abs() <= 1);
        if !tight_tile {
            return None;
        }
        let mut off = 0i64;
        for c in 0..ncols {
            if c > 0 {
                off += i64::from(col_gap.raw());
            }
            cols[c].start = off;
            cols[c].base = settled_w[c];
            off += i64::from(settled_w[c].raw());
        }
    }
    for &di in dirty {
        let cell = cells[di];
        let touches_auto = (cell.col_start..cell.col_end)
            .any(|c| cols[c].min == Breadth::Auto && cols[c].max == Breadth::Auto);
        if touches_auto {
            if cell.col_end - cell.col_start != 1 {
                return None;
            }
            let c = cell.col_start;
            let cs = tree.style(kids[di]);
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
            let (min_c, max_c) =
                exact_intrinsic_inline(tree, kids[di], env, memos, MAX_MIN_PROBE_DEPTH)?;
            let col_w = cols[c].base;
            if min_c + m > col_w || max_c + m > col_w {
                return None;
            }
            if max_c + m < col_w {
                let mut witnessed = false;
                for (j, cj) in cells.iter().enumerate() {
                    if j == di || dirty.contains(&j) || cj.col_start != c || cj.col_end != c + 1 {
                        continue;
                    }
                    let csj = tree.style(kids[j]);
                    let mj = if all_zero_edges(&csj.margin) {
                        LayoutUnit::ZERO
                    } else {
                        let mv = resolve_signed_edges(&csj.margin, None, calc).ok()?;
                        mv[3] + mv[1]
                    };
                    if let Some((_, cmax)) =
                        exact_intrinsic_inline(tree, kids[j], env, memos, MAX_MIN_PROBE_DEPTH)
                    {
                        if cmax + mj >= col_w {
                            witnessed = true;
                            break;
                        }
                    }
                }
                if !witnessed {
                    return None;
                }
            }
        } else if any_auto_min_col {
            check_auto_min_bound(
                tree,
                kids[di],
                cell,
                cols,
                col_gap,
                env,
                memos,
                i64::from(!exact_match),
            )?;
        }
    }
    Some(())
}

#[inline(never)]
pub(super) fn try_patch_prev_grid(
    kind: &QuestionKind,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<Result<FrameAnswer, LayoutRefusal>> {
    let obs_mark = cold.obs_mark();
    let res = try_patch_prev_grid_inner(kind, ctx, cold, budget);
    if res.is_none() {
        cold.truncate_obs(obs_mark);
    }
    res.map(|id| Ok(FrameAnswer::Layout(id)))
}

#[inline(never)]
fn try_patch_prev_grid_inner(
    kind: &QuestionKind,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<FragmentId> {
    let (QuestionKind::Layout(sp) | QuestionKind::Measure(sp)) = kind else {
        return None;
    };
    let pf = cold.prev?;
    let tree = ctx.tree;
    let node = ctx.node;
    let info = tree.node_info(node);
    let s = info.style;
    let kids = info.children;
    if kids.len() < 4 || kids.len() > MAX_SIMPLE_ITEMS {
        return None;
    }
    let is_dense = s.grid_container.auto_flow.packing == GridPacking::Dense;
    let calc = tree.calc_table();
    let geom = BoxGeometry::new(s, kind, calc).ok()?;
    let basis_x = geom.basis[0]?;
    let ncols = s.grid.columns.len();

    let mut col_tracks: [Track; MAX_SIMPLE_COLS] = core::array::from_fn(|_| Track::collapsed());
    let (mut any_auto_min_col, mut any_auto_col) = (false, false);
    for (c, track_spec) in s.grid.columns.iter().enumerate() {
        let (tr, cyclic) = Track::new(
            c as i64,
            (ncols, Some(track_spec)),
            &[],
            Some(basis_x),
            calc,
        )
        .ok()?;
        let ok = !cyclic
            && ((matches!(tr.min, Breadth::Fixed(_))
                && matches!(tr.max, Breadth::Fixed(_) | Breadth::Flex(_)))
                || (tr.min == Breadth::Auto && matches!(tr.max, Breadth::Flex(_) | Breadth::Auto)));
        if !ok {
            return None;
        }
        any_auto_min_col |= tr.min == Breadth::Auto && matches!(tr.max, Breadth::Flex(_));
        any_auto_col |= tr.min == Breadth::Auto && tr.max == Breadth::Auto;
        col_tracks[c] = tr;
    }
    if is_dense && any_auto_col {
        return None;
    }
    let [col_gap, row_gap] = geom.simple_gaps(s, calc)?;

    let norm = sp.normalize_for(info.deps, info.hints);
    let (prev_ok, old_size, old_bl, old_proof, list) = ctx.arena.with(pf, |f| {
        let ok = f.node == node
            && info.style_epoch <= f.key.1
            && f.children.len() == kids.len()
            && f.out_of_flow.is_empty()
            && f.padding == geom.padding
            && f.border == s.border
            && f.provisional == ctx.provisional
            && f.scroll.is_none()
            && f.proof != HeightProof::Unproved
            && f.overflow == border_box(f.size);
        (
            ok.then_some(f.key.0),
            f.size,
            f.baselines,
            f.proof,
            if ok {
                f.children.clone()
            } else {
                ChildList::default()
            },
        )
    });
    let pf_sp = ctx.arena.space(prev_ok?);
    let mut relaxed_block_fixed = false;
    let mut required_fixed_h: Option<LayoutUnit> = None;
    if pf_sp != norm {
        // A flex column parent stores its Pass-2 grid fragment with
        // `fixed[1] = Some((natural_h, Definite(true)))`, then probes Pass 1 with
        // `fixed[1] = None` (or Pass 2 with the updated natural height).
        let auto_block = s.size[1] == LengthValue::Auto
            && s.min_size[1] == LengthValue::Auto
            && s.max_size[1] == LengthValue::Auto
            && !s.gap[1].reads_basis(calc)
            && s.grid.rows.is_empty()
            && s.grid_container.auto_tracks[1].is_empty()
            && matches!(geom.align[1], ContentAlign::Start | ContentAlign::Stretch);
        if !auto_block || pf_sp.fixed[1] != Some((old_size.height, Definite(true))) {
            return None;
        }
        let mut pf_cmp = pf_sp;
        pf_cmp.fixed[1] = norm.fixed[1];
        pf_cmp.available[1] = norm.available[1];
        pf_cmp.percent_basis[1] = norm.percent_basis[1];
        if pf_cmp != norm {
            return None;
        }
        match norm.fixed[1] {
            None => {}
            Some((h, Definite(true))) => required_fixed_h = Some(h),
            _ => return None,
        }
        relaxed_block_fixed = true;
    }

    let mut dirty_buf = [0usize; MAX_DIRTY];
    let mut dirty_len = 0usize;
    for (i, &ch) in kids.iter().enumerate() {
        let p = list.get(i)?;
        let clean = !cold.has_patched(ch)
            && ctx
                .arena
                .with(p.fragment, |f| f.node == ch && f.key.1 == tree.epoch(ch));
        if !clean {
            if dirty_len == MAX_DIRTY {
                return None;
            }
            dirty_buf[dirty_len] = i;
            dirty_len += 1;
        }
    }
    if dirty_len == 0 {
        return None;
    }
    let dirty = &dirty_buf[..dirty_len];
    let rec_obs = cold.recording_obs();
    let prev_serial = if rec_obs {
        Some(cold.prev_serial(node)?)
    } else {
        None
    };

    let min_budget = ((ncols as u32).saturating_add(dirty_len as u32))
        .saturating_mul(4)
        .saturating_add(16);
    if budget.remaining < min_budget {
        return None;
    }

    let (cells, max_row, clean_col_sample) = place_items(tree, kids, ncols, is_dense, dirty)?;
    let cols = &mut col_tracks[..ncols];
    verify_columns(
        tree,
        ctx.arena,
        s,
        kids,
        &list,
        &cells,
        dirty,
        cols,
        &clean_col_sample,
        col_gap,
        basis_x,
        &geom,
        old_size.width,
        any_auto_col,
        any_auto_min_col,
        sp.env,
        cold.leaf_memos,
        calc,
    )?;

    let env = PatchEnv {
        ctx,
        s,
        geom: &geom,
        cols,
        calc,
        pf,
        solvers: super::ItemSolvers::new(cold),
        rec_obs,
    };

    if relaxed_block_fixed {
        // Prove `pf`'s fixed[1] equaled the grid's natural content height (not clamped/stretched).
        let bottom_edge = i64::from(geom.edges[1].raw()) - i64::from(geom.start[1].raw());
        let mut natural_verified = false;
        for j in (0..kids.len()).rev() {
            if dirty.contains(&j) || cells[j].row_end != max_row + 1 {
                continue;
            }
            let jp = *list.get(j)?;
            let (j_sp_id, j_sz) = ctx.arena.with(jp.fragment, |f| (f.key.0, f.size));
            let j_sp = ctx.arena.space(j_sp_id);
            let (_, j_cw) = env.col_area_x(cells[j].col_start, cells[j].col_end);
            let Some(j_rh) = env.recover_row_h(kids[j], &j_sp, j_cw) else {
                continue;
            };
            let jinfo = tree.node_info(kids[j]);
            let Some(j_ry) = env.recover_row_y(
                jinfo.style,
                jinfo.children.is_empty() && jinfo.has_leaf,
                j_cw,
                j_rh,
                jp,
                j_sz,
            ) else {
                continue;
            };
            natural_verified =
                j_ry + i64::from(j_rh.raw()) + bottom_edge == i64::from(old_size.height.raw());
            break;
        }
        if !natural_verified {
            return None;
        }
    }

    let mut dirty_flags = [(false, false); MAX_DIRTY];
    for (k, &di) in dirty.iter().enumerate() {
        let cinfo = tree.node_info(kids[di]);
        dirty_flags[k] = env.item_eligible(kids[di], &cinfo)?;
        let cell = cells[di];
        let (area_x, col_w) = env.col_area_x(cell.col_start, cell.col_end);
        let old_p = *list.get(di)?;
        let old_sp = ctx.arena.space(ctx.arena.with(old_p.fragment, |f| f.key.0));
        if old_sp.percent_basis[0].is_some_and(|w| w != col_w) {
            return None;
        }
        if let Some(next_i) = ((di + 1)..kids.len()).find(|&j| !dirty.contains(&j)) {
            let nc = cells[next_i];
            let (n_ax, n_cw) = env.col_area_x(nc.col_start, nc.col_end);
            let np = *list.get(next_i)?;
            let (n_sp_id, n_sz) = ctx.arena.with(np.fragment, |f| (f.key.0, f.size));
            let n_sp = ctx.arena.space(n_sp_id);
            if env.recover_col_w(kids[next_i], &n_sp) != Some(n_cw) {
                return None;
            }
            let n_rh = env
                .recover_row_h(kids[next_i], &n_sp, n_cw)
                .unwrap_or(n_sz.height);
            let ninfo = tree.node_info(kids[next_i]);
            let (exp_off, _) = env.expected_offset(
                ninfo.style,
                ninfo.children.is_empty() && ninfo.has_leaf,
                [(n_ax, n_cw), (0, n_rh)],
                n_sz,
            )?;
            if exp_off.x != np.offset.x {
                return None;
            }
        }
        let cs = cinfo.style;
        if cs.position == Position::Static {
            let ml =
                resolve_lengths(cs.margin, [Some(col_w); 4], calc).ok()?[3].unwrap_or_default();
            if ml >= LayoutUnit::ZERO
                && (i64::from(old_p.offset.x.raw()) < area_x
                    || i64::from(old_p.offset.x.raw()) > area_x + i64::from(col_w.raw()))
            {
                return None;
            }
        }
    }

    let row_track_for = |r| geom.simple_row(s, r, calc);

    let single_sparse_row = (!is_dense
        && cells[dirty[0]].row_end == cells[dirty[0]].row_start + 1
        && dirty
            .iter()
            .all(|&di| cells[di].row_start == cells[dirty[0]].row_start))
    .then_some(cells[dirty[0]].row_start);

    if let Some(target_row) = single_sparse_row {
        return patch_single_sparse_row(
            &env,
            sp,
            &info,
            kids,
            &cells,
            dirty,
            &dirty_flags[..dirty_len],
            target_row,
            max_row,
            row_track_for(target_row)?,
            row_gap,
            old_size,
            old_bl,
            old_proof,
            relaxed_block_fixed,
            required_fixed_h,
            list,
            prev_serial,
            cold,
            budget,
        );
    }

    patch_in_place_multi(
        &env,
        sp,
        &info,
        kids,
        &cells,
        dirty,
        &dirty_flags[..dirty_len],
        max_row,
        row_track_for,
        old_size,
        old_bl,
        old_proof,
        relaxed_block_fixed,
        required_fixed_h,
        list,
        prev_serial,
        cold,
        budget,
    )
}

#[allow(clippy::too_many_arguments)]
fn patch_single_sparse_row(
    env: &PatchEnv<'_, '_>,
    sp: &ConstraintSpace,
    info: &NodeInfo<'_>,
    kids: &[NodeKey],
    cells: &[ItemCell],
    dirty: &[usize],
    dirty_flags: &[(bool, bool)],
    target_row: usize,
    max_row: usize,
    tr: Track,
    row_gap: LayoutUnit,
    old_size: LayoutSize,
    old_bl: Baselines,
    old_proof: HeightProof,
    relaxed_block_fixed: bool,
    required_fixed_h: Option<LayoutUnit>,
    mut list: ChildList,
    prev_serial: Option<u64>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<FragmentId> {
    let arena = env.ctx.arena;
    let tree = env.ctx.tree;
    let row_auto = tr.min == Breadth::Auto || tr.max == Breadth::Auto;
    let mut row_lo = dirty[0];
    while row_lo > 0 && cells[row_lo - 1].row_start == target_row {
        row_lo -= 1;
    }
    let mut row_hi = dirty[dirty.len() - 1] + 1;
    while row_hi < kids.len() && cells[row_hi].row_start == target_row {
        row_hi += 1;
    }
    let row_len = row_hi - row_lo;
    if row_len == 0 || row_len > MAX_SIMPLE_COLS {
        return None;
    }
    let mut old_row_h_opt: Option<LayoutUnit> = None;
    let mut row_y_opt = None;
    for j in row_lo..row_hi {
        if dirty.contains(&j) {
            continue;
        }
        let jp = *list.get(j)?;
        let (j_sp_id, j_sz) = arena.with(jp.fragment, |f| (f.key.0, f.size));
        let j_sp = arena.space(j_sp_id);
        let (_, j_cw) = env.col_area_x(cells[j].col_start, cells[j].col_end);
        let Some(j_rh) = env.recover_row_h(kids[j], &j_sp, j_cw) else {
            continue;
        };
        if old_row_h_opt.is_some_and(|prev_rh| prev_rh != j_rh) {
            return None;
        }
        old_row_h_opt = Some(j_rh);
        let jinfo = tree.node_info(kids[j]);
        let ry = env.recover_row_y(
            jinfo.style,
            jinfo.children.is_empty() && jinfo.has_leaf,
            j_cw,
            j_rh,
            jp,
            j_sz,
        )?;
        if row_y_opt.is_some_and(|prev_ry| prev_ry != ry) {
            return None;
        }
        row_y_opt = Some(ry);
    }
    if row_y_opt.is_none() {
        if target_row == 0 {
            row_y_opt = Some(i64::from(env.geom.start[1].raw()));
        } else if row_lo > 0 && cells[row_lo - 1].row_start + 1 == target_row {
            let pi = row_lo - 1;
            let pp = *list.get(pi)?;
            let (p_sp_id, p_sz) = arena.with(pp.fragment, |f| (f.key.0, f.size));
            let p_sp = arena.space(p_sp_id);
            let (_, p_cw) = env.col_area_x(cells[pi].col_start, cells[pi].col_end);
            let p_rh = env.recover_row_h(kids[pi], &p_sp, p_cw)?;
            let pinfo = tree.node_info(kids[pi]);
            let p_ry = env.recover_row_y(
                pinfo.style,
                pinfo.children.is_empty() && pinfo.has_leaf,
                p_cw,
                p_rh,
                pp,
                p_sz,
            )?;
            row_y_opt = Some(p_ry + i64::from(p_rh.raw()) + i64::from(row_gap.raw()));
        }
    }
    let row_y = row_y_opt?;
    if old_row_h_opt.is_none() {
        if row_hi < kids.len() && cells[row_hi].row_start == target_row + 1 {
            let ni = row_hi;
            let np = *list.get(ni)?;
            let (n_sp_id, n_sz) = arena.with(np.fragment, |f| (f.key.0, f.size));
            let n_sp = arena.space(n_sp_id);
            let (_, n_cw) = env.col_area_x(cells[ni].col_start, cells[ni].col_end);
            if let Some(n_rh) = env.recover_row_h(kids[ni], &n_sp, n_cw) {
                let ninfo = tree.node_info(kids[ni]);
                if let Some(n_ry) = env.recover_row_y(
                    ninfo.style,
                    ninfo.children.is_empty() && ninfo.has_leaf,
                    n_cw,
                    n_rh,
                    np,
                    n_sz,
                ) {
                    let h = n_ry - row_y - i64::from(row_gap.raw());
                    if h >= 0 {
                        old_row_h_opt = Some(unit(h));
                    }
                }
            }
        } else if target_row == max_row
            && (relaxed_block_fixed
                || (env.geom.basis[1].is_none()
                    && env.geom.limits[1][0] == LayoutUnit::ZERO
                    && env.geom.limits[1][1] == LayoutUnit::MAX))
        {
            let bottom_edge =
                i64::from(env.geom.edges[1].raw()) - i64::from(env.geom.start[1].raw());
            let h = i64::from(old_size.height.raw()) - bottom_edge - row_y;
            if h >= 0 {
                old_row_h_opt = Some(unit(h));
            }
        }
    }
    let old_row_h = old_row_h_opt?;

    let mut prebuilts: [Option<(FragmentId, ConstraintSpace, u64)>; MAX_SIMPLE_COLS] =
        [None; MAX_SIMPLE_COLS];
    let release_pbs = |pbs: &mut [Option<(FragmentId, ConstraintSpace, u64)>]| {
        for slot in pbs.iter_mut() {
            if let Some((pid, _, _)) = slot.take() {
                arena.release(pid);
            }
        }
    };

    let mut max_dirty_contrib = LayoutUnit::ZERO;
    for (k, &di) in dirty.iter().enumerate() {
        if row_auto {
            let (hk, il) = dirty_flags[k];
            let cinfo = tree.node_info(kids[di]);
            let (ax, cw) = env.col_area_x(cells[di].col_start, cells[di].col_end);
            let Some((contrib_h, pb)) = env.measure_natural_height(
                kids[di],
                &cinfo,
                hk,
                il,
                ax,
                cw,
                list.get(di)?.fragment,
                cold,
                budget,
            ) else {
                release_pbs(&mut prebuilts);
                return None;
            };
            prebuilts[di - row_lo] = pb;
            max_dirty_contrib = max_dirty_contrib.max(contrib_h);
        }
    }

    let new_row_h = if !row_auto {
        old_row_h
    } else if max_dirty_contrib >= old_row_h {
        tr.base.max(max_dirty_contrib)
    } else {
        let mut row_max = tr.base.max(max_dirty_contrib);
        for j in row_lo..row_hi {
            if dirty.contains(&j) {
                continue;
            }
            let cinfo = tree.node_info(kids[j]);
            let Some((hk, il)) = env.item_eligible(kids[j], &cinfo) else {
                release_pbs(&mut prebuilts);
                return None;
            };
            let (ax, cw) = env.col_area_x(cells[j].col_start, cells[j].col_end);
            let Some((contrib_h, pb)) = env.measure_natural_height(
                kids[j],
                &cinfo,
                hk,
                il,
                ax,
                cw,
                list.get(j)?.fragment,
                cold,
                budget,
            ) else {
                release_pbs(&mut prebuilts);
                return None;
            };
            prebuilts[j - row_lo] = pb;
            row_max = row_max.max(contrib_h);
        }
        row_max
    };

    let dy_raw = i64::from(new_row_h.raw()) - i64::from(old_row_h.raw());
    let dy = LayoutUnit::from_raw(dy_raw as i32);
    if dy != LayoutUnit::ZERO
        && !relaxed_block_fixed
        && (env.geom.basis[1].is_some()
            || env.geom.limits[1][0] != LayoutUnit::ZERO
            || env.geom.limits[1][1] != LayoutUnit::MAX
            || !matches!(
                env.geom.align[1],
                ContentAlign::Start | ContentAlign::Stretch
            ))
    {
        release_pbs(&mut prebuilts);
        return None;
    }
    let new_h_raw = i64::from(old_size.height.raw()) + dy_raw;
    if new_h_raw < 0 || new_h_raw >= i64::from(LayoutUnit::MAX.raw()) {
        release_pbs(&mut prebuilts);
        return None;
    }
    let new_size = LayoutSize {
        width: old_size.width,
        height: LayoutUnit::from_raw(new_h_raw as i32),
    };
    if required_fixed_h.is_some_and(|req| req != new_size.height) {
        release_pbs(&mut prebuilts);
        return None;
    }
    if dy < LayoutUnit::ZERO {
        for j in row_hi..kids.len() {
            let p = list.get(j)?;
            let ov_y = arena.with(p.fragment, |f| f.overflow.y);
            if i64::from(p.offset.y.raw()) + i64::from(ov_y.raw()) + dy_raw < 0 {
                release_pbs(&mut prebuilts);
                return None;
            }
        }
    }

    let mut touched = 0u32;
    let mut bl_changed = dy != LayoutUnit::ZERO;
    let count = if dy == LayoutUnit::ZERO {
        dirty.len()
    } else {
        row_len
    };
    for step in 0..count {
        let j = if dy == LayoutUnit::ZERO {
            dirty[step]
        } else {
            row_lo + step
        };
        let ch = kids[j];
        let cinfo = tree.node_info(ch);
        let Some((hk, il)) = env.item_eligible(ch, &cinfo) else {
            release_pbs(&mut prebuilts);
            return None;
        };
        let (ax, cw) = env.col_area_x(cells[j].col_start, cells[j].col_end);
        let old_p = *list.get(j)?;
        let (old_sz_c, old_bl_c) = arena.with(old_p.fragment, |f| (f.size, f.baselines));
        let pb = prebuilts[j - row_lo].take();
        let Some((cid, f_sz, f_ov, f_bls, new_off, child_run, reused_p)) = env.finalize_item(
            j,
            ch,
            &cinfo,
            hk,
            il,
            [(ax, cw), (row_y, new_row_h)],
            old_p.fragment,
            pb,
            cold,
            budget,
        ) else {
            release_pbs(&mut prebuilts);
            return None;
        };
        if !rect_fits_in_box(f_ov, new_off, new_size) {
            arena.release(cid);
            release_pbs(&mut prebuilts);
            return None;
        }
        if f_sz.height != old_sz_c.height || f_bls != old_bl_c || new_off.y != old_p.offset.y {
            bl_changed = true;
        }
        env.record_child_obs(
            cold,
            prev_serial,
            ch,
            cinfo.style.display,
            cells[j],
            row_auto,
            cid,
            child_run,
            reused_p,
        );
        list.replace(
            arena,
            j,
            PlacedChild {
                offset: new_off,
                fragment: cid,
            },
        );
        arena.release(cid);
        touched += 1;
    }
    release_pbs(&mut prebuilts);

    if dy != LayoutUnit::ZERO {
        list.shift_y_from(arena, row_hi, dy);
    }

    let mut first_bl = old_bl.first;
    let mut last_bl = if dy != LayoutUnit::ZERO && target_row < max_row {
        old_bl.last.map(|v| v + dy)
    } else {
        old_bl.last
    };
    if bl_changed && (target_row == 0 || target_row == max_row) {
        let mut f_best: Option<(usize, LayoutUnit)> = None;
        let mut l_best: Option<(usize, LayoutUnit)> = None;
        for j in row_lo..row_hi {
            let p = list.get(j)?;
            let (sz, bls) = arena.with(p.fragment, |f| (f.size, f.baselines));
            let jinfo = tree.node_info(kids[j]);
            let (ax, cw) = env.col_area_x(cells[j].col_start, cells[j].col_end);
            let (_, oy) = env.expected_offset(
                jinfo.style,
                jinfo.children.is_empty() && jinfo.has_leaf,
                [(ax, cw), (row_y, new_row_h)],
                sz,
            )?;
            let own_f = unit(oy + i64::from(bls.first.unwrap_or(sz.height).raw()));
            let own_l = unit(oy + i64::from(bls.last.or(bls.first).unwrap_or(sz.height).raw()));
            let col_s = cells[j].col_start;
            if f_best.is_none_or(|(c, _)| col_s < c) {
                f_best = Some((col_s, own_f));
            }
            if l_best.is_none_or(|(c, _)| col_s >= c) {
                l_best = Some((col_s, own_l));
            }
        }
        if target_row == 0 {
            first_bl = f_best.map(|(_, v)| v);
        }
        if target_row == max_row {
            last_bl = l_best.map(|(_, v)| v);
        }
    }

    let proof = if relaxed_block_fixed {
        if required_fixed_h.is_some() {
            HeightProof::Definite
        } else {
            HeightProof::Measured
        }
    } else if dy != LayoutUnit::ZERO {
        HeightProof::Measured
    } else {
        old_proof
    };
    budget.charge(touched.saturating_mul(3).saturating_add(3));
    let frag = Fragment {
        node: env.ctx.node,
        key: env.ctx.key.unwrap_or_default(),
        size: new_size,
        children: list,
        baselines: Baselines {
            first: first_bl,
            last: last_bl,
        },
        padding: env.geom.padding,
        border: env.s.border,
        overflow: border_box(new_size),
        scroll: None,
        proof,
        provisional: env.ctx.provisional,
        ..Default::default()
    };
    let id = if env.ctx.key.is_some() {
        arena.insert(frag)
    } else {
        arena.insert_in_space(sp, info.deps, info.hints, info.epoch, frag)
    };
    if let Some(pser) = prev_serial {
        cold.set_last_serial(pser);
    }
    Some(id)
}

#[allow(clippy::too_many_arguments)]
fn patch_in_place_multi<F: Fn(usize) -> Option<Track>>(
    env: &PatchEnv<'_, '_>,
    sp: &ConstraintSpace,
    info: &NodeInfo<'_>,
    kids: &[NodeKey],
    cells: &[ItemCell],
    dirty: &[usize],
    dirty_flags: &[(bool, bool)],
    max_row: usize,
    row_track_for: F,
    old_size: LayoutSize,
    old_bl: Baselines,
    old_proof: HeightProof,
    relaxed_block_fixed: bool,
    required_fixed_h: Option<LayoutUnit>,
    mut list: ChildList,
    prev_serial: Option<u64>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<FragmentId> {
    if required_fixed_h.is_some_and(|req| req != old_size.height) {
        return None;
    }
    let arena = env.ctx.arena;
    let tree = env.ctx.tree;
    let mut touched = 0u32;

    for (k, &di) in dirty.iter().enumerate() {
        let cell = cells[di];
        let (hk, il) = dirty_flags[k];
        let ch = kids[di];
        let cinfo = tree.node_info(ch);
        let (ax, cw) = env.col_area_x(cell.col_start, cell.col_end);
        let old_p = *list.get(di)?;
        let (old_sp_id, old_sz, old_bl_c) =
            arena.with(old_p.fragment, |f| (f.key.0, f.size, f.baselines));
        let old_sp = arena.space(old_sp_id);
        let mut old_row_h_opt = env.recover_row_h(ch, &old_sp, cw);
        let mut area_y_opt = None;
        for (j, cj) in cells.iter().enumerate() {
            if j == di || dirty.contains(&j) || cj.row_start != cell.row_start {
                continue;
            }
            let jp = *list.get(j)?;
            let (j_sp_id, j_sz) = arena.with(jp.fragment, |f| (f.key.0, f.size));
            let j_sp = arena.space(j_sp_id);
            let (_, j_cw) = env.col_area_x(cj.col_start, cj.col_end);
            let Some(j_rh) = env.recover_row_h(kids[j], &j_sp, j_cw) else {
                continue;
            };
            if old_row_h_opt.is_none() && cj.row_end == cell.row_end {
                old_row_h_opt = Some(j_rh);
            }
            let jinfo = tree.node_info(kids[j]);
            area_y_opt = env.recover_row_y(
                jinfo.style,
                jinfo.children.is_empty() && jinfo.has_leaf,
                j_cw,
                j_rh,
                jp,
                j_sz,
            );
            if area_y_opt.is_some() {
                break;
            }
        }
        if area_y_opt.is_none() && cell.row_start == 0 {
            area_y_opt = Some(i64::from(env.geom.start[1].raw()));
        }
        let old_row_h = old_row_h_opt?;
        let area_y = area_y_opt?;

        let mut any_row_auto = false;
        for r in cell.row_start..cell.row_end {
            let tr = row_track_for(r)?;
            any_row_auto |= tr.min == Breadth::Auto || tr.max == Breadth::Auto;
        }
        let mut pb = None;
        if any_row_auto {
            let (contrib_h, measured_pb) = env.measure_natural_height(
                ch,
                &cinfo,
                hk,
                il,
                ax,
                cw,
                old_p.fragment,
                cold,
                budget,
            )?;
            pb = measured_pb;
            if contrib_h > old_row_h {
                if let Some((pid, _, _)) = pb {
                    arena.release(pid);
                }
                return None;
            }
            if contrib_h < old_row_h {
                for r in cell.row_start..cell.row_end {
                    let tr = row_track_for(r)?;
                    if tr.min != Breadth::Auto && tr.max != Breadth::Auto {
                        continue;
                    }
                    let mut r_witnessed = false;
                    for (j, cj) in cells.iter().enumerate() {
                        if j == di || dirty.contains(&j) || cj.row_start != r || cj.row_end != r + 1
                        {
                            continue;
                        }
                        let jp = *list.get(j)?;
                        let j_sp = arena.space(arena.with(jp.fragment, |f| f.key.0));
                        let (j_ax, j_cw) = env.col_area_x(cj.col_start, cj.col_end);
                        let Some(j_rh) = env.recover_row_h(kids[j], &j_sp, j_cw) else {
                            continue;
                        };
                        let jinfo = tree.node_info(kids[j]);
                        let Some((jhk, jil)) = env.item_eligible(kids[j], &jinfo) else {
                            continue;
                        };
                        if let Some((j_contrib, j_pb)) = env.measure_natural_height(
                            kids[j],
                            &jinfo,
                            jhk,
                            jil,
                            j_ax,
                            j_cw,
                            jp.fragment,
                            cold,
                            budget,
                        ) {
                            if let Some((jpid, _, _)) = j_pb {
                                arena.release(jpid);
                            }
                            if j_contrib >= j_rh {
                                r_witnessed = true;
                                break;
                            }
                        }
                    }
                    if !r_witnessed {
                        if let Some((pid, _, _)) = pb {
                            arena.release(pid);
                        }
                        return None;
                    }
                }
            }
        }

        let (cid, f_sz, f_ov, f_bls, new_off, child_run, reused_p) = env.finalize_item(
            di,
            ch,
            &cinfo,
            hk,
            il,
            [(ax, cw), (area_y, old_row_h)],
            old_p.fragment,
            pb,
            cold,
            budget,
        )?;
        if !rect_fits_in_box(f_ov, new_off, old_size)
            || ((cell.row_start == 0 || cell.row_end > max_row)
                && (f_sz.height != old_sz.height
                    || f_bls != old_bl_c
                    || new_off.y != old_p.offset.y))
        {
            arena.release(cid);
            return None;
        }
        env.record_child_obs(
            cold,
            prev_serial,
            ch,
            cinfo.style.display,
            cell,
            any_row_auto,
            cid,
            child_run,
            reused_p,
        );
        list.replace(
            arena,
            di,
            PlacedChild {
                offset: new_off,
                fragment: cid,
            },
        );
        arena.release(cid);
        touched += 1;
    }

    let proof = if relaxed_block_fixed {
        if required_fixed_h.is_some() {
            HeightProof::Definite
        } else {
            HeightProof::Measured
        }
    } else {
        old_proof
    };
    budget.charge(touched.saturating_mul(3).saturating_add(3));
    let frag = Fragment {
        node: env.ctx.node,
        key: env.ctx.key.unwrap_or_default(),
        size: old_size,
        children: list,
        baselines: old_bl,
        padding: env.geom.padding,
        border: env.s.border,
        overflow: border_box(old_size),
        scroll: None,
        proof,
        provisional: env.ctx.provisional,
        ..Default::default()
    };
    let id = if env.ctx.key.is_some() {
        arena.insert(frag)
    } else {
        arena.insert_in_space(sp, info.deps, info.hints, info.epoch, frag)
    };
    if let Some(pser) = prev_serial {
        cold.set_last_serial(pser);
    }
    Some(id)
}
