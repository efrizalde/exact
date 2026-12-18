//! Synchronous cold-inline, O(1) tail-append, and checkpointed smooth-resize fast paths
//! for CSS Grid Level 3 Grid Lanes (`display: grid-lanes` / `inline-grid-lanes`).
use super::{
    advance_cursor, grid_axis_for, has_item_bit, lanes_item_geometry, pick_lane, resolve_lane_span,
    resolve_tolerance, set_item_bit, span_extent, try_resolve_definite_tracks,
};
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::repeat::RepeatPlan;
use crate::simple_inline::support::{solve_empty_grid_item, solve_leaf_grid_item};
use crate::tracks::unit;
use alloc::rc::Rc;
use exact_layout::*;

const ZERO: LayoutUnit = LayoutUnit::ZERO;
const MAX_FAST_LANES: usize = 64;
const MAX_FAST_ITEMS: usize = 16_384;
const MAX_APPEND_BATCH: usize = 32;

#[inline(never)]
pub(crate) fn try_answer_cold_grid_lanes(
    kind: &QuestionKind,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<Result<FrameAnswer, LayoutRefusal>> {
    let obs_mark = cold.obs_mark();
    let res = try_answer_cold_grid_lanes_inner(kind, ctx, cold, budget);
    if !matches!(res, Some(Ok(_))) {
        cold.truncate_obs(obs_mark);
    }
    res
}

struct LanesParams<'a> {
    node: NodeKey,
    info: &'a NodeInfo<'a>,
    space: &'a ConstraintSpace,
    geom: BoxGeometry,
    grid_axis: usize,
    track_starts: Vec<i64>,
    track_sizes: Vec<LayoutUnit>,
    equal_tracks: bool,
    grid_inner: LayoutUnit,
    grid_gap: LayoutUnit,
    stack_gap: LayoutUnit,
    tolerance: i64,
    tolerance_infinite: bool,
    allow_block: bool,
    allow_flex: bool,
    allow_leaf: bool,
}

#[inline]
fn is_explicit_placement(cs: &BoxStyle, grid_axis: usize) -> bool {
    let [a, b] = cs.grid_item.placement[grid_axis];
    matches!(a, GridLine::Line(_)) || matches!(b, GridLine::Line(_))
}

#[inline]
fn record_matches(
    rec: &LanesRecord,
    pf: FragmentId,
    p: &LanesParams<'_>,
    arena: &FragmentArena,
) -> bool {
    if rec.fragment != pf
        || rec.grid_axis as usize != p.grid_axis
        || rec.grid_gap != p.grid_gap
        || rec.stack_gap != p.stack_gap
        || rec.tolerance != p.tolerance
        || rec.tolerance_infinite != p.tolerance_infinite
        || rec.content_start.x != p.geom.start[0]
        || rec.content_start.y != p.geom.start[1]
        || rec.padding != p.geom.padding
        || rec.border != p.info.style.border
        || rec.justify_items != p.info.style.grid_container.justify_items
        || rec.align_items != p.info.style.align_items
        || rec.track_starts != p.track_starts
        || rec.track_sizes != p.track_sizes
    {
        return false;
    }
    let norm = p.space.normalize_for(p.info.deps, p.info.hints);
    arena.space(rec.space) == norm
}

struct SolvedChild {
    id: FragmentId,
    size: LayoutSize,
    overflow: LayoutRect,
    baselines: Baselines,
    proof: HeightProof,
    outer_stack: i64,
    offset: LayoutPoint,
    flow_y: i64,
    child_run: u64,
    contained: bool,
    solver: Solver,
}

#[allow(clippy::too_many_arguments)]
fn solve_lanes_child(
    p: &LanesParams<'_>,
    ch: NodeKey,
    start_lane: usize,
    span: usize,
    stack_pos: i64,
    child_prev: Option<FragmentId>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<SolvedChild> {
    let tree = ctx.tree;
    let calc = tree.calc_table();
    let s = p.info.style;
    let cinfo = tree.node_info(ch);
    let cs = cinfo.style;
    if cs.display == Display::None
        || !matches!(cs.position, Position::Static | Position::Relative)
        || cs.order != 0
        || cs.writing != Writing::default()
        || cs.columns.is_some()
        || cinfo.has_text
        || cinfo.deps.nan_lengths != 0
        || !matches!(
            cs.display,
            Display::Block
                | Display::Flex
                | Display::Grid
                | Display::GridLanes
                | Display::InlineGridLanes
        )
    {
        return None;
    }
    let has_kids = !cinfo.children.is_empty();
    let is_leaf = !has_kids && cinfo.has_leaf;
    let csolver = cs.display.child_solver();
    let span_size = span_extent(&p.track_starts, &p.track_sizes, start_lane, span);
    let mut item_geom = lanes_item_geometry(
        &p.geom,
        s,
        cs,
        cinfo.has_leaf,
        p.grid_axis,
        p.track_starts[start_lane],
        span_size,
        stack_pos,
        calc,
    )
    .ok()?;
    let rec_obs = cold.recording_obs();
    let (cid, f_size, f_ov, f_bls, f_proof, child_run) = if has_kids {
        let solver_ok = match csolver {
            Solver::Block => p.allow_block,
            Solver::Flex => p.allow_flex,
            Solver::Grid => true,
            _ => false,
        };
        if !solver_ok || cinfo.has_leaf || !non_scrolling_overflow(cs) {
            return None;
        }
        let (cid, run) = if let Some(cached) = cold.lookup_cached(
            ctx.arena,
            ch,
            csolver,
            &item_geom.space,
            cinfo.deps,
            cinfo.hints,
            cinfo.epoch,
        ) {
            (cached, 0)
        } else {
            let child_kind = QuestionKind::Layout(item_geom.space.clone());
            let child_ctx = StepContext {
                prior: None,
                tree,
                arena: ctx.arena,
                node: ch,
                key: None,
                child: None,
                child_proof: None,
                provisional: ctx.provisional,
                shaping: &[],
                inline_cache: None,
            };
            let id = match cold.try_answer(csolver, &child_kind, &child_ctx, child_prev, budget) {
                Some(Ok(FrameAnswer::Layout(id))) => id,
                _ => return None,
            };
            let r = if rec_obs { cold.last_serial() } else { 0 };
            (id, r)
        };
        let (sz, ov, bls, pr, oof_empty) = ctx.arena.with(cid, |f| {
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
        (cid, sz, ov, bls, pr, run)
    } else if is_leaf {
        if !p.allow_leaf
            || cs.aspect_ratio.is_some()
            || cs.is_scroll_container()
            || !matches!(cs.overflow[0], Overflow::Visible | Overflow::Clip)
            || !matches!(cs.overflow[1], Overflow::Visible | Overflow::Clip)
            || cs.leaf_sizing.is_replaced()
            || matches!(cs.leaf_sizing, LeafSizing::Block { .. })
            || tree.text_style(ch).properties.is_some()
            || !tree
                .leaf_source(ch)
                .flatten()
                .is_some_and(|src| src.natural_block_is_final())
        {
            return None;
        }
        let (w, h, pad, bl, pr) = solve_leaf_grid_item(
            tree,
            ch,
            cs,
            &mut item_geom.space,
            item_geom.fit_inline,
            cold.leaf_memos,
            calc,
        )?;
        let bls = Baselines {
            first: bl,
            last: bl,
        };
        let sz = LayoutSize {
            width: w,
            height: h,
        };
        let run = if rec_obs { cold.alloc_serial() } else { 0 };
        let cid = ctx.arena.insert_leaf_in_space(
            &item_geom.space,
            cinfo.deps,
            cinfo.hints,
            cinfo.epoch,
            ch,
            sz,
            pad,
            cs.padding_edge_inset(),
            bls,
            None,
            pr,
        );
        let ov = LayoutRect {
            width: w,
            height: h,
            ..Default::default()
        };
        (cid, sz, ov, bls, pr, run)
    } else {
        if (cs.display == Display::Block && !p.allow_block)
            || (cs.display == Display::Flex && !p.allow_flex)
            || cs.is_scroll_container()
            || !matches!(cs.overflow[0], Overflow::Visible | Overflow::Clip)
            || !matches!(cs.overflow[1], Overflow::Visible | Overflow::Clip)
            || (cs.aspect_ratio.is_some() && cs.display != Display::Block)
        {
            return None;
        }
        let (w, h, pad, pr) = solve_empty_grid_item(cs, &item_geom.space, calc)?;
        let sz = LayoutSize {
            width: w,
            height: h,
        };
        let run = if rec_obs { cold.alloc_serial() } else { 0 };
        let cid = ctx.arena.insert_leaf_in_space(
            &item_geom.space,
            cinfo.deps,
            cinfo.hints,
            cinfo.epoch,
            ch,
            sz,
            pad,
            cs.padding_edge_inset(),
            Baselines::default(),
            (cs.display == Display::Block).then_some(ZERO),
            pr,
        );
        let ov = LayoutRect {
            width: w,
            height: h,
            ..Default::default()
        };
        (cid, sz, ov, Baselines::default(), pr, run)
    };

    let stack_axis = 1 - p.grid_axis;
    let f_logical = [f_size.width, f_size.height];
    let m_before = i64::from(item_geom.margin[stack_axis][0].unwrap_or_default().raw());
    let m_after = i64::from(item_geom.margin[stack_axis][1].unwrap_or_default().raw());
    let outer_stack = m_before + i64::from(f_logical[stack_axis].raw()) + m_after;
    let grid_off = item_geom.offset(p.grid_axis, f_logical[p.grid_axis]);
    let stack_off = i64::from(p.geom.start[stack_axis].raw()) + stack_pos + m_before;
    let logical_off = if p.grid_axis == 0 {
        [grid_off, stack_off]
    } else {
        [stack_off, grid_off]
    };
    let flow_y = logical_off[1];
    let mut offset = LayoutPoint {
        x: unit(logical_off[0]),
        y: unit(logical_off[1]),
    };
    let is_rel = cs.position == Position::Relative && cs.inset != [LengthValue::Auto; 4];
    if is_rel {
        let Ok(delta) = relative_offset(
            cs.inset,
            [
                Some(item_geom.size[0]),
                (p.grid_axis == 1).then_some(item_geom.size[1]),
            ],
            Writing::default(),
            calc,
        ) else {
            ctx.arena.release(cid);
            return None;
        };
        offset = LayoutPoint {
            x: offset.x + delta.x,
            y: offset.y + delta.y,
        };
    }
    let total_w = p.grid_inner + p.geom.edges[0];
    let contained = p.grid_axis == 0
        && p.geom.basis[1].is_none()
        && !is_rel
        && m_before >= 0
        && m_after >= 0
        && f_ov.x >= ZERO
        && f_ov.y >= ZERO
        && f_ov.x + f_ov.width <= f_size.width
        && f_ov.y + f_ov.height <= f_size.height
        && offset.x >= ZERO
        && offset.y >= ZERO
        && offset.x + f_size.width <= total_w;
    Some(SolvedChild {
        id: cid,
        size: f_size,
        overflow: f_ov,
        baselines: f_bls,
        proof: f_proof,
        outer_stack,
        offset,
        flow_y,
        child_run,
        contained,
        solver: csolver,
    })
}

#[inline]
fn record_child_obs(
    p: &LanesParams<'_>,
    my_serial: u64,
    ch: NodeKey,
    solved: &SolvedChild,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
) {
    if !cold.recording_obs() {
        return;
    }
    let sp_id = ctx.arena.with(solved.id, |f| f.key.0);
    cold.record_obs(ColdObs {
        parent: p.node,
        parent_solver: Solver::Grid,
        parent_run: my_serial,
        child: ch,
        child_solver: solved.solver,
        child_run: (solved.child_run != 0).then_some(solved.child_run),
        fragment: solved.id,
        space: sp_id,
        ineligible: false,
        measure_unconstrained_block: false,
        intrinsic_sizes: None,
    });
}

#[inline]
fn finish_lanes_fragment(
    p: &LanesParams<'_>,
    list: ChildList,
    running_pos: Vec<i64>,
    has_item: u64,
    cursor: usize,
    items: LaneItemList,
    checkpoints: Vec<Rc<LaneCheckpoint>>,
    overflow_contained: bool,
    overflow_accum: LayoutRect,
    baselines: Baselines,
    proved: bool,
    save_record: bool,
    my_serial: u64,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
) -> FragmentId {
    let stack_axis = 1 - p.grid_axis;
    let stack_content = unit(running_pos.iter().copied().max().unwrap_or(0));
    let [smin, smax] = p.geom.limits[stack_axis];
    let stack_inner = p.geom.basis[stack_axis].unwrap_or_else(|| stack_content.max(smin).min(smax));
    let total_size = if p.grid_axis == 0 {
        LayoutSize {
            width: p.grid_inner + p.geom.edges[0],
            height: stack_inner + p.geom.edges[1],
        }
    } else {
        LayoutSize {
            width: stack_inner + p.geom.edges[0],
            height: p.grid_inner + p.geom.edges[1],
        }
    };
    let final_overflow = if overflow_contained {
        border_box(total_size)
    } else {
        union(
            border_box(total_size),
            overflow_accum,
            LayoutPoint::default(),
        )
    };
    let proof = if p.geom.definite_block {
        HeightProof::Definite
    } else if proved {
        HeightProof::Measured
    } else {
        HeightProof::Unproved
    };
    let frag = Fragment {
        node: p.node,
        key: ctx.key.unwrap_or_default(),
        size: total_size,
        children: list,
        baselines,
        padding: p.geom.padding,
        border: p.info.style.border,
        overflow: final_overflow,
        proof,
        provisional: ctx.provisional,
        ..Default::default()
    };
    let id = if ctx.key.is_some() {
        ctx.arena.insert(frag)
    } else {
        ctx.arena
            .insert_in_space(p.space, p.info.deps, p.info.hints, p.info.epoch, frag)
    };
    if save_record && p.grid_axis == 0 {
        let space_id = ctx.arena.with(id, |f| f.key.0);
        let rec = LanesRecord {
            fragment: id,
            space: space_id,
            run_serial: my_serial,
            grid_axis: 0,
            track_starts: p.track_starts.clone(),
            track_sizes: p.track_sizes.clone(),
            equal_tracks: p.equal_tracks,
            grid_gap: p.grid_gap,
            stack_gap: p.stack_gap,
            tolerance: p.tolerance,
            tolerance_infinite: p.tolerance_infinite,
            content_start: LayoutPoint {
                x: p.geom.start[0],
                y: p.geom.start[1],
            },
            padding: p.geom.padding,
            border: p.info.style.border,
            justify_items: p.info.style.grid_container.justify_items,
            align_items: p.info.style.align_items,
            checkpoints,
            overflow_contained,
            tail_cursor: cursor as u32,
            tail_running_pos: running_pos,
            tail_has_item: has_item,
            items,
        };
        ctx.arena.set_lanes_record(p.node, Some(Rc::new(rec)));
    }
    if cold.recording_obs() {
        cold.set_last_serial(my_serial);
        if save_record && p.grid_axis == 0 {
            cold.record_bookmark(p.node, id, my_serial);
        }
    }
    id
}

/// Splice any short-circuited overlay fragments in `0..limit` whose indices are outside
/// `skip_lo..skip_hi`. Returns `false` if any overlay does not match expected geometry.
fn splice_overlays(
    node: NodeKey,
    pf: FragmentId,
    kids: &[NodeKey],
    limit: usize,
    skip_lo: usize,
    skip_hi: usize,
    list: &mut ChildList,
    ctx: &StepContext<'_>,
    cold: &ColdContext<'_>,
) -> bool {
    let Some(overlays) = cold.bookmark_overlays(node, pf) else {
        return true;
    };
    for &idx in overlays {
        if idx >= limit || (idx >= skip_lo && idx < skip_hi) {
            continue;
        }
        let Some(&old_placed) = list.get(idx) else {
            return false;
        };
        let ch = kids[idx];
        let Some(new_fid) = cold.patched_fragment(ch) else {
            return false;
        };
        if new_fid != old_placed.fragment {
            let (old_sz, new_sz) = (
                ctx.arena.with(old_placed.fragment, |f| f.size),
                ctx.arena.with(new_fid, |f| f.size),
            );
            if old_sz != new_sz {
                return false;
            }
            list.replace(
                ctx.arena,
                idx,
                PlacedChild {
                    fragment: new_fid,
                    ..old_placed
                },
            );
        }
    }
    true
}

/// Fast Path A: O(1) tail append (`N -> N + delta`, `delta <= 32`) using persistent
/// chunk-shared `ChildList` + `LaneItemList` + `LanesRecord::tail_*`.
fn try_append_grid_lanes(
    p: &LanesParams<'_>,
    pf: FragmentId,
    rec: &LanesRecord,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<FragmentId> {
    let kids = p.info.children;
    let prev_len = rec.items.len();
    let delta = kids.len().checked_sub(prev_len)?;
    if prev_len == 0 || delta == 0 || delta > MAX_APPEND_BATCH {
        return None;
    }
    let rec_obs = cold.recording_obs();
    let my_serial = if rec_obs {
        cold.prev_serial(p.node)?
    } else {
        0
    };
    let prev_children = ctx.arena.with(pf, |f| f.children.clone());
    if prev_children.len() != prev_len {
        return None;
    }
    if let Some((first, _end)) = cold.bookmark_dirty(p.node, pf) {
        if first < prev_len {
            return None;
        }
    } else {
        // Non-TX fallback: verify prefix children unchanged by node + epoch.
        let tree = ctx.tree;
        for i in 0..prev_len {
            let ch = kids[i];
            let pc = prev_children.get(i)?;
            if cold.has_patched(ch) {
                return None;
            }
            let ok = ctx.arena.with(pc.fragment, |cf| {
                cf.node == ch && cf.key.1 == tree.epoch(ch)
            });
            if !ok {
                return None;
            }
        }
    }
    let needed = (delta as u32).saturating_mul(3).saturating_add(4);
    if budget.remaining < needed {
        cold.mark_transient_decline();
        return None;
    }

    let mut list = prev_children.clone_prefix(ctx.arena, prev_len);
    if !splice_overlays(
        p.node, pf, kids, prev_len, prev_len, prev_len, &mut list, ctx, cold,
    ) {
        return None;
    }
    let mut new_items = rec.items.clone();
    let mut checkpoints = rec.checkpoints.clone();
    let mut running_pos = rec.tail_running_pos.clone();
    let mut has_item = rec.tail_has_item;
    let mut cursor = rec.tail_cursor as usize;
    let mut overflow_contained = rec.overflow_contained && p.geom.basis[1].is_none();
    let mut overflow_accum = if overflow_contained {
        LayoutRect::default()
    } else {
        ctx.arena.with(pf, |f| f.overflow)
    };
    let mut baselines = ctx.arena.with(pf, |f| f.baselines);
    let mut proved = ctx.arena.with(pf, |f| f.proof != HeightProof::Unproved);
    let k = p.track_sizes.len();
    let stack_gap_raw = i64::from(p.stack_gap.raw());

    for i in prev_len..kids.len() {
        if i % LANE_CHECKPOINT_STRIDE == 0 {
            checkpoints.push(Rc::new(LaneCheckpoint {
                item_idx: i,
                cursor: cursor as u32,
                running_pos: running_pos.clone(),
                has_item,
            }));
        }
        let ch = kids[i];
        let cs = ctx.tree.style(ch);
        let (explicit, span) = resolve_lane_span(cs, 0, k);
        let (start_lane, stack_pos) = pick_lane(
            &running_pos,
            |t| has_item_bit(has_item, t),
            cursor,
            explicit,
            span,
            stack_gap_raw,
            p.tolerance,
            p.tolerance_infinite,
        );
        let solved =
            solve_lanes_child(p, ch, start_lane, span, stack_pos, None, ctx, cold, budget)?;
        let new_end = stack_pos + solved.outer_stack;
        for t in start_lane..(start_lane + span) {
            running_pos[t] = new_end;
        }
        set_item_bit(&mut has_item, start_lane, span);
        cursor = advance_cursor(cursor, explicit.is_some(), start_lane, span, k);
        baselines.last = Some(
            unit(solved.flow_y)
                + solved
                    .baselines
                    .last
                    .or(solved.baselines.first)
                    .unwrap_or(solved.size.height),
        );
        proved &= solved.proof != HeightProof::Unproved;
        if overflow_contained && !solved.contained {
            overflow_contained = false;
            overflow_accum = ctx.arena.with(pf, |f| f.overflow);
        }
        if !overflow_contained {
            overflow_accum = union(overflow_accum, solved.overflow, solved.offset);
        }
        record_child_obs(p, my_serial, ch, &solved, ctx, cold);
        list.push_retained(
            ctx.arena,
            PlacedChild {
                offset: solved.offset,
                fragment: solved.id,
            },
        );
        new_items.push(LaneItemRecord {
            start_lane: start_lane as u16,
            span: span as u16,
            stack_start: stack_pos.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            outer_stack: solved.outer_stack.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        });
    }

    budget.charge(needed);
    #[cfg(debug_assertions)]
    {
        budget.layout_work.child_questions += delta as u32;
    }
    Some(finish_lanes_fragment(
        p,
        list,
        running_pos,
        has_item,
        cursor,
        new_items,
        checkpoints,
        overflow_contained,
        overflow_accum,
        baselines,
        proved,
        true,
        my_serial,
        ctx,
        cold,
    ))
}

/// Fast Path B: Checkpointed smooth box resize (`N == prev_len`).
/// Jumps in O(1) to checkpoint `first_dirty / 32`, re-lays out ONLY dirty items (and any
/// item whose track span width changed on unequal tracks), re-packs clean items in pure
/// integer arithmetic with zero child relayout, and early-stops on exact lane convergence.
fn try_patch_grid_lanes(
    p: &LanesParams<'_>,
    pf: FragmentId,
    rec: &LanesRecord,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<FragmentId> {
    let kids = p.info.children;
    let n = kids.len();
    if n == 0
        || n != rec.items.len()
        || !rec.overflow_contained
        || p.geom.basis[1].is_some()
        || rec.checkpoints.is_empty()
    {
        return None;
    }
    let rec_obs = cold.recording_obs();
    let my_serial = if rec_obs {
        cold.prev_serial(p.node)?
    } else {
        0
    };
    let mut list = ctx.arena.with(pf, |f| f.children.clone());
    if list.len() != n {
        return None;
    }
    let (has_bookmark, first_dirty, end_dirty) =
        if let Some((f, e)) = cold.bookmark_dirty(p.node, pf) {
            (true, f, e)
        } else {
            // Non-TX fallback: scan epochs to locate exact dirty range.
            let tree = ctx.tree;
            let mut lo = usize::MAX;
            let mut hi = 0usize;
            for i in 0..n {
                let ch = kids[i];
                let pc = list.get(i)?;
                let clean = !cold.has_patched(ch)
                    && ctx.arena.with(pc.fragment, |cf| {
                        cf.node == ch && cf.key.1 == tree.epoch(ch)
                    });
                if !clean {
                    if lo == usize::MAX {
                        lo = i;
                    }
                    hi = i + 1;
                }
            }
            (false, lo, hi)
        };
    // Pure overlay-only turn (no item changed outer geometry): splice overlays in O(|overlays|).
    if first_dirty >= n {
        if !splice_overlays(p.node, pf, kids, n, n, n, &mut list, ctx, cold) {
            return None;
        }
        let baselines = ctx.arena.with(pf, |f| f.baselines);
        let proved = ctx.arena.with(pf, |f| f.proof != HeightProof::Unproved);
        budget.charge(2);
        return Some(finish_lanes_fragment(
            p,
            list,
            rec.tail_running_pos.clone(),
            rec.tail_has_item,
            rec.tail_cursor as usize,
            rec.items.clone(),
            rec.checkpoints.clone(),
            true,
            LayoutRect::default(),
            baselines,
            proved,
            true,
            my_serial,
            ctx,
            cold,
        ));
    }

    let first_dirty = first_dirty.min(n);
    let end_dirty = end_dirty.min(n);
    let k = p.track_sizes.len();
    let stack_gap_raw = i64::from(p.stack_gap.raw());
    let dirty_count = end_dirty.saturating_sub(first_dirty);
    let min_budget = (dirty_count as u32).saturating_mul(3).saturating_add(4);
    if budget.remaining < min_budget {
        cold.mark_transient_decline();
        return None;
    }

    if !splice_overlays(
        p.node,
        pf,
        kids,
        n,
        first_dirty,
        end_dirty,
        &mut list,
        ctx,
        cold,
    ) {
        return None;
    }

    // O(1) jump to the checkpoint immediately preceding `first_dirty`.
    let cp_idx = (first_dirty / LANE_CHECKPOINT_STRIDE).min(rec.checkpoints.len() - 1);
    let cp = &rec.checkpoints[cp_idx];
    let mut running_pos = cp.running_pos.clone();
    let mut has_item = cp.has_item;
    let mut cursor = cp.cursor as usize;
    for j in cp.item_idx..first_dirty {
        let old = rec.items.get(j)?;
        let st = old.start_lane as usize;
        let sp = old.span as usize;
        let end_y = i64::from(old.stack_start) + i64::from(old.outer_stack);
        for t in st..(st + sp) {
            running_pos[t] = end_y;
        }
        set_item_bit(&mut has_item, st, sp);
        let explicit = is_explicit_placement(ctx.tree.style(kids[j]), 0);
        cursor = advance_cursor(cursor, explicit, st, sp, k);
    }

    let mut new_items = rec.items.clone();
    let mut checkpoints = rec.checkpoints.clone();
    let mut proved = ctx.arena.with(pf, |f| f.proof != HeightProof::Unproved);
    let mut first_bl = ctx.arena.with(pf, |f| f.baselines.first);
    let mut resolved_count = 0u32;
    let mut converged = false;

    for i in first_dirty..n {
        if i % LANE_CHECKPOINT_STRIDE == 0 {
            let slot = i / LANE_CHECKPOINT_STRIDE;
            if i >= end_dirty {
                if let Some(old_cp) = rec.checkpoints.get(slot) {
                    if old_cp.cursor as usize == cursor
                        && old_cp.has_item == has_item
                        && old_cp.running_pos == running_pos
                    {
                        running_pos = rec.tail_running_pos.clone();
                        has_item = rec.tail_has_item;
                        cursor = rec.tail_cursor as usize;
                        converged = true;
                        break;
                    }
                }
            }
            let updated = Rc::new(LaneCheckpoint {
                item_idx: i,
                cursor: cursor as u32,
                running_pos: running_pos.clone(),
                has_item,
            });
            if slot < checkpoints.len() {
                checkpoints[slot] = updated;
            } else {
                checkpoints.push(updated);
            }
        }

        let ch = kids[i];
        let cs = ctx.tree.style(ch);
        let (explicit, span) = resolve_lane_span(cs, 0, k);
        let (start_lane, stack_pos) = pick_lane(
            &running_pos,
            |t| has_item_bit(has_item, t),
            cursor,
            explicit,
            span,
            stack_gap_raw,
            p.tolerance,
            p.tolerance_infinite,
        );
        let old_rec = rec.items.get(i)?;
        let old_placed = *list.get(i)?;
        let in_dirty = if has_bookmark {
            i < end_dirty
        } else {
            i < end_dirty
                && (cold.has_patched(ch)
                    || ctx.arena.with(old_placed.fragment, |cf| {
                        cf.node != ch || cf.key.1 != ctx.tree.epoch(ch)
                    }))
        };
        let old_lane = old_rec.start_lane as usize;
        let old_span = old_rec.span as usize;
        let same_width = span == old_span
            && (p.equal_tracks
                || span_extent(&p.track_starts, &p.track_sizes, start_lane, span)
                    == span_extent(&p.track_starts, &p.track_sizes, old_lane, old_span));

        if !in_dirty && same_width {
            // Pure integer waterfall re-pack — zero child relayout even across lane flips!
            let dx = p.track_starts[start_lane] - p.track_starts[old_lane];
            let dy = stack_pos - i64::from(old_rec.stack_start);
            if dx != 0 || dy != 0 {
                let new_off = LayoutPoint {
                    x: unit(i64::from(old_placed.offset.x.raw()) + dx),
                    y: unit(i64::from(old_placed.offset.y.raw()) + dy),
                };
                list.replace(
                    ctx.arena,
                    i,
                    PlacedChild {
                        offset: new_off,
                        fragment: old_placed.fragment,
                    },
                );
                if i == 0 {
                    first_bl = first_bl.map(|b| unit(i64::from(b.raw()) + dy));
                }
            }
            let outer_stack = i64::from(old_rec.outer_stack);
            let new_end = stack_pos + outer_stack;
            for t in start_lane..(start_lane + span) {
                running_pos[t] = new_end;
            }
            set_item_bit(&mut has_item, start_lane, span);
            cursor = advance_cursor(cursor, explicit.is_some(), start_lane, span, k);
            let updated_rec = LaneItemRecord {
                start_lane: start_lane as u16,
                span: span as u16,
                stack_start: stack_pos.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                outer_stack: old_rec.outer_stack,
            };
            if updated_rec != old_rec {
                new_items.set(i, updated_rec);
            }
        } else {
            if budget.remaining < 4 {
                cold.mark_transient_decline();
                return None;
            }
            let solved = solve_lanes_child(
                p,
                ch,
                start_lane,
                span,
                stack_pos,
                Some(old_placed.fragment),
                ctx,
                cold,
                budget,
            )?;
            if !solved.contained {
                ctx.arena.release(solved.id);
                return None;
            }
            let new_end = stack_pos + solved.outer_stack;
            for t in start_lane..(start_lane + span) {
                running_pos[t] = new_end;
            }
            set_item_bit(&mut has_item, start_lane, span);
            cursor = advance_cursor(cursor, explicit.is_some(), start_lane, span, k);
            if i == 0 {
                first_bl = Some(
                    unit(solved.flow_y) + solved.baselines.first.unwrap_or(solved.size.height),
                );
            }
            proved &= solved.proof != HeightProof::Unproved;
            record_child_obs(p, my_serial, ch, &solved, ctx, cold);
            list.replace(
                ctx.arena,
                i,
                PlacedChild {
                    offset: solved.offset,
                    fragment: solved.id,
                },
            );
            ctx.arena.release(solved.id);
            new_items.set(
                i,
                LaneItemRecord {
                    start_lane: start_lane as u16,
                    span: span as u16,
                    stack_start: stack_pos.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                    outer_stack: solved.outer_stack.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                },
            );
            resolved_count = resolved_count.saturating_add(1);
        }
    }

    let last_bl = if converged {
        ctx.arena.with(pf, |f| f.baselines.last)
    } else {
        let last_pc = list.get(n - 1)?;
        ctx.arena.with(last_pc.fragment, |f| {
            Some(
                last_pc.offset.y
                    + f.baselines
                        .last
                        .or(f.baselines.first)
                        .unwrap_or(f.size.height),
            )
        })
    };
    let baselines = Baselines {
        first: first_bl,
        last: last_bl,
    };

    let charge = resolved_count.saturating_mul(3).saturating_add(2);
    budget.charge(charge);
    #[cfg(debug_assertions)]
    {
        budget.layout_work.child_questions += resolved_count;
    }
    Some(finish_lanes_fragment(
        p,
        list,
        running_pos,
        has_item,
        cursor,
        new_items,
        checkpoints,
        true,
        LayoutRect::default(),
        baselines,
        proved,
        true,
        my_serial,
        ctx,
        cold,
    ))
}

/// Fast Path C: Synchronous cold inline Grid Lanes pass (column or row lanes with definite
/// tracks), populating `LanesRecord` + sparse checkpoints + `Bookmark` for future O(1) turns.
fn solve_cold_grid_lanes(
    p: &LanesParams<'_>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<FragmentId> {
    let kids = p.info.children;
    let n = kids.len();
    let needed = (n as u32).saturating_mul(3).saturating_add(4);
    if budget.remaining < needed {
        cold.mark_transient_decline();
        return None;
    }
    let k = p.track_sizes.len();
    let stack_gap_raw = i64::from(p.stack_gap.raw());
    let rec_obs = cold.recording_obs();
    let my_serial = if rec_obs { cold.alloc_serial() } else { 0 };

    let mut running_pos = vec![0i64; k];
    let mut has_item = 0u64;
    let mut cursor = 0usize;
    let mut list = ChildList::with_hint(n);
    let mut record_items = if p.grid_axis == 0 {
        LaneItemList::with_capacity(n)
    } else {
        LaneItemList::default()
    };
    let mut checkpoints = if p.grid_axis == 0 {
        Vec::with_capacity(n.div_ceil(LANE_CHECKPOINT_STRIDE))
    } else {
        Vec::new()
    };
    let mut overflow_contained = p.grid_axis == 0 && p.geom.basis[1].is_none();
    let mut overflow_accum = LayoutRect::default();
    let mut baselines = Baselines::default();
    let mut proved = true;

    for (i, &ch) in kids.iter().enumerate() {
        if p.grid_axis == 0 && i % LANE_CHECKPOINT_STRIDE == 0 {
            checkpoints.push(Rc::new(LaneCheckpoint {
                item_idx: i,
                cursor: cursor as u32,
                running_pos: running_pos.clone(),
                has_item,
            }));
        }
        let cs = ctx.tree.style(ch);
        let (explicit, span) = resolve_lane_span(cs, p.grid_axis, k);
        let (start_lane, stack_pos) = pick_lane(
            &running_pos,
            |t| has_item_bit(has_item, t),
            cursor,
            explicit,
            span,
            stack_gap_raw,
            p.tolerance,
            p.tolerance_infinite,
        );
        let child_prev = cold
            .prev
            .and_then(|pf| ctx.arena.prev_child_at(pf, i, ch))
            .map(|(id, _)| id);
        let solved = solve_lanes_child(
            p, ch, start_lane, span, stack_pos, child_prev, ctx, cold, budget,
        )?;
        let new_end = stack_pos + solved.outer_stack;
        for t in start_lane..(start_lane + span) {
            running_pos[t] = new_end;
        }
        set_item_bit(&mut has_item, start_lane, span);
        cursor = advance_cursor(cursor, explicit.is_some(), start_lane, span, k);
        if baselines.first.is_none() {
            baselines.first =
                Some(unit(solved.flow_y) + solved.baselines.first.unwrap_or(solved.size.height));
        }
        baselines.last = Some(
            unit(solved.flow_y)
                + solved
                    .baselines
                    .last
                    .or(solved.baselines.first)
                    .unwrap_or(solved.size.height),
        );
        proved &= solved.proof != HeightProof::Unproved;
        if overflow_contained && !solved.contained {
            overflow_contained = false;
        }
        overflow_accum = union(overflow_accum, solved.overflow, solved.offset);
        record_child_obs(p, my_serial, ch, &solved, ctx, cold);
        list.push_retained(
            ctx.arena,
            PlacedChild {
                offset: solved.offset,
                fragment: solved.id,
            },
        );
        if p.grid_axis == 0 {
            record_items.push(LaneItemRecord {
                start_lane: start_lane as u16,
                span: span as u16,
                stack_start: stack_pos.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                outer_stack: solved.outer_stack.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            });
        }
    }

    budget.charge(needed);
    #[cfg(debug_assertions)]
    {
        budget.layout_work.child_questions += n as u32;
    }
    Some(finish_lanes_fragment(
        p,
        list,
        running_pos,
        has_item,
        cursor,
        record_items,
        checkpoints,
        overflow_contained,
        overflow_accum,
        baselines,
        proved,
        p.grid_axis == 0,
        my_serial,
        ctx,
        cold,
    ))
}

#[inline(never)]
fn try_answer_cold_grid_lanes_inner(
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
    if !s.display.is_grid_lanes()
        || s.writing != Writing::default()
        || s.aspect_ratio.is_some()
        || !non_scrolling_overflow(s)
        || s.columns.is_some()
        || info.has_text
        || info.has_leaf
        || tree.text_style(node).properties.is_some()
        || info.children.len() > MAX_FAST_ITEMS
    {
        return None;
    }
    let calc = tree.calc_table();
    let geom = BoxGeometry::new(s, kind, calc).ok()?;
    let grid_axis = grid_axis_for(s);
    let stack_axis = 1 - grid_axis;
    let mut repeat = RepeatPlan::default();
    if s.grid_container.auto_repeat[grid_axis].is_some() {
        let mut done = false;
        for _ in 0..8 {
            if repeat.step(s, grid_axis, &geom, calc).ok()? {
                done = true;
                break;
            }
        }
        if !done {
            return None;
        }
    }
    let (tracks, grid_gap, grid_inner) =
        try_resolve_definite_tracks(s, &geom, grid_axis, &repeat, calc)?;
    if tracks.is_empty() || tracks.len() > MAX_FAST_LANES {
        return None;
    }
    let stack_gap = resolve_length(s.gap[stack_axis], geom.basis[stack_axis], calc)
        .ok()?
        .unwrap_or(ZERO)
        .max(ZERO);
    let (tolerance, tolerance_infinite) =
        resolve_tolerance(s, tree.text_style(node), geom.basis[stack_axis], calc).ok()?;
    let track_starts: Vec<i64> = tracks.iter().map(|t| t.start).collect();
    let track_sizes: Vec<LayoutUnit> = tracks.iter().map(|t| t.base).collect();
    let equal_tracks = track_sizes
        .first()
        .is_none_or(|&w| track_sizes.iter().all(|&x| x == w));
    let allow_block = cold.has_builtin(Solver::Block);
    let allow_flex = cold.has_builtin(Solver::Flex);
    let allow_leaf = cold.has_builtin_leaf();

    let params = LanesParams {
        node,
        info: &info,
        space: sp,
        geom,
        grid_axis,
        track_starts,
        track_sizes,
        equal_tracks,
        grid_inner,
        grid_gap,
        stack_gap,
        tolerance,
        tolerance_infinite,
        allow_block,
        allow_flex,
        allow_leaf,
    };

    if grid_axis == 0 {
        if let Some(pf) = cold.prev {
            if let Some(rec) = ctx.arena.lanes_record(node) {
                if record_matches(&rec, pf, &params, ctx.arena) {
                    let prev_len = rec.items.len();
                    let cur_len = info.children.len();
                    if cur_len > prev_len {
                        let mark = cold.obs_mark();
                        if let Some(id) =
                            try_append_grid_lanes(&params, pf, &rec, ctx, cold, budget)
                        {
                            return Some(Ok(FrameAnswer::Layout(id)));
                        }
                        cold.truncate_obs(mark);
                    } else if cur_len == prev_len {
                        let mark = cold.obs_mark();
                        if let Some(id) = try_patch_grid_lanes(&params, pf, &rec, ctx, cold, budget)
                        {
                            return Some(Ok(FrameAnswer::Layout(id)));
                        }
                        cold.truncate_obs(mark);
                    }
                }
            }
        }
    }

    let id = solve_cold_grid_lanes(&params, ctx, cold, budget)?;
    Some(Ok(FrameAnswer::Layout(id)))
}
