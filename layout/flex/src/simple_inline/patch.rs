//! Observation recording and chunk-shared incremental patching for `simple_inline` flex.
use super::solve_child_container;
use super::support::{
    all_zero_edges, needs_general_sizing, prebuilt_info, resolve_border_axis, ContainerMetrics,
    SimpleItem,
};
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

/// Resolve a nested container flex item: try `prev` verbatim reuse, then `TX` cache lookup,
/// then synchronous cold-inline solve. Updates `it.obs_serial` and `it.obs_reused_prev`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_flex_child_container(
    it: &mut SimpleItem,
    idx: usize,
    child_space: &ConstraintSpace,
    provisional: Option<EstimateRevision>,
    prev: Option<FragmentId>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<FragmentId> {
    let tree = ctx.tree;
    let ch = it.node;
    it.set_obs_reused_prev(false);
    if prev.is_some() || cold.has_caches() {
        let cinfo = tree.node_info(ch);
        if !cold.has_patched(ch) {
            if let Some(reused) = prev.and_then(|pf| {
                ctx.arena.reuse_child_if_matches(
                    pf,
                    idx,
                    ch,
                    cinfo.epoch,
                    child_space,
                    cinfo.deps,
                    cinfo.hints,
                )
            }) {
                it.set_obs_reused_prev(true);
                it.obs_serial = 0;
                return Some(reused);
            }
        }
        let csolver = it.child_display.child_solver();
        if let Some(cached) = cold.lookup_cached(
            ctx.arena,
            ch,
            csolver,
            child_space,
            cinfo.deps,
            cinfo.hints,
            cinfo.epoch,
        ) {
            it.obs_serial = 0;
            return Some(cached);
        }
    }
    let child_prev = prev
        .and_then(|pf| ctx.arena.prev_child_at(pf, idx, ch))
        .map(|(id, _)| id);
    let id = solve_child_container(
        ch,
        it.child_display,
        child_space,
        provisional,
        ctx,
        cold,
        child_prev,
        budget,
        depth,
        prev.is_none(),
    )?;
    it.obs_serial = if cold.recording_obs() {
        cold.last_serial()
    } else {
        0
    };
    Some(id)
}

#[inline]
pub(super) fn can_bookmark_flex_column(s: &BoxStyle, m: &ContainerMetrics, inner_main: U) -> bool {
    m.a == 1
        && s.writing.mode == WritingMode::HorizontalTb
        && s.flex_direction == FlexDirection::Column
        && s.flex_wrap == FlexWrap::Nowrap
        && m.c_definite[0]
        && m.c_inner[1].is_none()
        && m.c_max[1].is_none()
        && m.c_min[1] == m.c_edges[1]
        && !s.is_scroll_container()
        && m.abs_count == 0
        && inner_main < U::MAX - m.c_edges[1]
        && matches!(
            s.justify_content,
            JustifyContent::Normal | JustifyContent::Start | JustifyContent::FlexStart
        )
}

#[inline]
pub(super) fn flex_item_bookmark_ok(
    s: &BoxStyle,
    cs: &BoxStyle,
    child_overflow: LayoutRect,
    offset: LayoutPoint,
    h: U,
    left: U,
    inner_w: U,
    child_proof: HeightProof,
) -> bool {
    crate::resume::item(cs, s)
        && child_proof != HeightProof::Unproved
        && child_overflow.y >= ZERO
        && i64::from(child_overflow.y.raw()) + i64::from(child_overflow.height.raw())
            <= i64::from(h.raw())
        && i64::from(offset.x.raw()) + i64::from(child_overflow.x.raw()) >= i64::from(left.raw())
        && i64::from(offset.x.raw())
            + i64::from(child_overflow.x.raw())
            + i64::from(child_overflow.width.raw())
            <= i64::from(left.raw()) + i64::from(inner_w.raw())
}

#[inline]
pub(super) fn flex_prev_keep_serial(
    node: NodeKey,
    space: &ConstraintSpace,
    info: &NodeInfo<'_>,
    total_children: usize,
    provisional: Option<EstimateRevision>,
    ctx: &StepContext<'_>,
    cold: &ColdContext<'_>,
) -> Option<u64> {
    if !cold.recording_obs() {
        return None;
    }
    let pf = cold.prev?;
    let norm = space.normalize_for(info.deps, info.hints);
    let ok = ctx.arena.with(pf, |f| {
        f.node == node
            && f.children.len() == total_children
            && f.out_of_flow.is_empty()
            && f.provisional == provisional
            && ctx.arena.space(f.key.0) == norm
    });
    ok.then(|| cold.prev_serial(node)).flatten()
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn record_flex_child_obs(
    node: NodeKey,
    my_serial: u64,
    prev_keep_serial: Option<u64>,
    a: usize,
    b: usize,
    single_line: bool,
    c_inner: [Option<U>; 2],
    c_definite: [bool; 2],
    it: &SimpleItem,
    child_id: FragmentId,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
) {
    if !cold.recording_obs() {
        return;
    }
    if prev_keep_serial.is_some() && it.obs_reused_prev() {
        return;
    }
    let child_space_id = ctx.arena.with(child_id, |f| f.key.0);
    let final_space = ctx.arena.space(child_space_id);
    let mut main_ok = final_space.fixed[a].is_none()
        || (!it.obs_content_main()
            && !it.has_ratio()
            && (!it.needs_auto_min()
                || (it.size[a].is_some()
                    && (it.target + it.edges[a]) >= it.size[a].unwrap_or(ZERO))));
    let mut measure_unconstrained_block = false;
    if a == 1
        && !c_definite[1]
        && it.is_leaf()
        && !main_ok
        && final_space.fixed[1].is_some()
        && it.target == it.nat_h
        && !it.size[1].is_some()
        && it.min[1] == it.edges[1]
        && !it.max[1].is_some()
    {
        measure_unconstrained_block = true;
        main_ok = true;
    }
    let intrinsic_main = a == 0
        && it.is_leaf()
        && !main_ok
        && final_space.fixed[0].is_some()
        && it.measured_unconstrained()
        && !it.has_ratio()
        && !it.nat_block_cap.is_some()
        && !it.size[0].is_some();
    // A column can fix the final width to a fit-content measurement. Replaying
    // that fixed width alone cannot detect a change in the intrinsic widths.
    let fitted_cross = a == 1 && it.measured_unconstrained() && it.cross_known.is_some();
    let intrinsic_sizes = (intrinsic_main || fitted_cross).then(|| MinMaxSizes {
        min_content: it.clamp(0, it.nat_min_w + it.edges[0]),
        max_content: it.clamp(0, it.nat_w + it.edges[0]),
    });
    main_ok |= intrinsic_main;
    let cross_ok = final_space.fixed[b].is_none()
        || it.cross_known.is_some()
        || (single_line && c_inner[b].is_some());
    cold.record_obs(ColdObs {
        parent: node,
        parent_solver: Solver::Flex,
        parent_run: my_serial,
        child: it.node,
        child_solver: it.child_display.child_solver(),
        child_run: (it.obs_serial != 0).then_some(it.obs_serial),
        fragment: child_id,
        space: child_space_id,
        ineligible: !(main_ok && cross_ok),
        measure_unconstrained_block,
        intrinsic_sizes,
    });
}

/// Compute automatic minimum main size when `flex-basis` is definite (`opt_base`) and
/// the item has children or a measured leaf, returning `None` when `FlexJob` is needed.
#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn auto_min_for_opt_base(
    a: usize,
    base: U,
    ch: NodeKey,
    edges: [U; 2],
    size: [Option<U>; 2],
    max: [Option<U>; 2],
    cross_known: Option<U>,
    leaf_src: Option<&dyn MeasureLeaf>,
    tree: &dyn LayoutTree,
    env: EnvRevision,
    memos: &mut Pages<LeafMemo>,
    depth: u8,
) -> Option<U> {
    if a == 1 {
        return None;
    }
    if let Some(src) = leaf_src {
        let known_b = cross_known.map(|v| (v - edges[1]).max(ZERO));
        let (min_w, _, _, _) = measure_leaf_cached(tree, ch, src, env, [None, known_b], memos)?;
        let sugg = (min_w + edges[0])
            .min(size[0].unwrap_or(U::MAX))
            .min(max[0].unwrap_or(U::MAX));
        return Some((sugg - edges[0]).max(ZERO));
    }
    let min_w = simple_min_content_width(tree, ch, env, memos, depth)?;
    let sugg = min_w
        .min(size[0].unwrap_or(U::MAX))
        .min(max[0].unwrap_or(U::MAX));
    if (sugg - edges[0]).max(ZERO) > base {
        return None;
    }
    Some(ZERO)
}

/// Simple upper bound on a flex item's min-content inline width when it is a plain
/// vertical flex/block container holding empty boxes or measured leaves.
fn simple_min_content_width(
    tree: &dyn LayoutTree,
    node: NodeKey,
    env: EnvRevision,
    memos: &mut Pages<LeafMemo>,
    depth: u8,
) -> Option<U> {
    if depth == 0 {
        return None;
    }
    let info = tree.node_info(node);
    let s = info.style;
    if s.min_size[0] != LengthValue::Auto && !s.min_size[0].is_zero_px() {
        return None;
    }
    let calc = tree.calc_table();
    let pad = if all_zero_edges(&s.padding) {
        [ZERO; 4]
    } else {
        resolve_nonneg_edges(&s.padding, None, calc).ok()?
    };
    let edges_x = pad[3] + pad[1] + s.border.left + s.border.right;
    if let Some(w) = (s.size[0] != LengthValue::Auto)
        .then(|| resolve_border_axis(s.size[0], None, s.box_sizing, edges_x, calc))
        .flatten()
        .flatten()
    {
        return Some(w);
    }
    if info.children.is_empty() {
        if info.has_leaf {
            let src = tree.leaf_source(node).flatten()?;
            let (min_w, _, _, _) =
                measure_leaf_cached(tree, node, src.as_ref(), env, [None, None], memos)?;
            return Some(min_w + edges_x);
        }
        return Some(edges_x);
    }
    if s.display == Display::Block
        || (s.display == Display::Flex && s.flex_direction == FlexDirection::Column)
    {
        let mut max_child = ZERO;
        for &ch in info.children {
            let cs = tree.style(ch);
            if cs.display == Display::None || cs.position == Position::Absolute {
                continue;
            }
            if cs.margin.iter().any(|m| *m == LengthValue::Auto) {
                return None;
            }
            let cm = resolve_lengths(cs.margin, [None; 4], calc).ok()?;
            let mx = cm[3].unwrap_or(ZERO) + cm[1].unwrap_or(ZERO);
            let cw = simple_min_content_width(tree, ch, env, memos, depth - 1)?;
            max_child = max_child.max(cw + mx);
        }
        return Some(max_child + edges_x);
    }
    None
}

#[inline]
fn rect_fits_in_box(ov: LayoutRect, off: LayoutPoint, size: LayoutSize) -> bool {
    i64::from(off.x.raw()) + i64::from(ov.x.raw()) >= 0
        && i64::from(off.y.raw()) + i64::from(ov.y.raw()) >= 0
        && i64::from(off.x.raw()) + i64::from(ov.x.raw()) + i64::from(ov.width.raw())
            <= i64::from(size.width.raw())
        && i64::from(off.y.raw()) + i64::from(ov.y.raw()) + i64::from(ov.height.raw())
            <= i64::from(size.height.raw())
}

/// Chunk-shared incremental patch for auto-height `Column + Nowrap` and `Row + Wrap`
/// flex containers when a small set of children changed height without changing widths
/// or line breaks.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn try_patch_prev_flex(
    node: NodeKey,
    s: &BoxStyle,
    space: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    info: &NodeInfo<'_>,
    kids: &[NodeKey],
    pf: FragmentId,
    provisional: Option<EstimateRevision>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<FragmentId> {
    let obs_mark = cold.obs_mark();
    let res = try_patch_prev_flex_inner(
        node,
        s,
        space,
        key,
        info,
        kids,
        pf,
        provisional,
        ctx,
        cold,
        budget,
        depth,
    );
    if res.is_none() {
        cold.truncate_obs(obs_mark);
    }
    res
}

#[allow(clippy::too_many_arguments)]
fn try_patch_prev_flex_inner(
    node: NodeKey,
    s: &BoxStyle,
    space: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    info: &NodeInfo<'_>,
    kids: &[NodeKey],
    pf: FragmentId,
    provisional: Option<EstimateRevision>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<FragmentId> {
    let is_col = s.flex_direction == FlexDirection::Column && s.flex_wrap == FlexWrap::Nowrap;
    let is_row_wrap = s.flex_direction == FlexDirection::Row
        && s.flex_wrap == FlexWrap::Wrap
        && matches!(
            s.align_items,
            AlignItems::Stretch | AlignItems::FlexStart | AlignItems::Normal
        );
    if (!is_col && !is_row_wrap) || s.is_scroll_container() || s.aspect_ratio.is_some() {
        return None;
    }
    let tree = ctx.tree;
    let calc = tree.calc_table();
    let c_pad = if all_zero_edges(&s.padding) {
        [ZERO; 4]
    } else {
        resolve_nonneg_edges(&s.padding, space.padding_basis(), calc).ok()?
    };
    let c_border = s.border;
    let c_edges = [
        c_pad[3] + c_pad[1] + c_border.left + c_border.right,
        c_pad[0] + c_pad[2] + c_border.top + c_border.bottom,
    ];
    if s.size[1] != LengthValue::Auto
        || space.fixed[1].is_some()
        || (!space.ignore_own_bounds[1]
            && ((s.min_size[1] != LengthValue::Auto && !s.min_size[1].is_zero_px())
                || s.max_size[1] != LengthValue::Auto))
    {
        return None;
    }
    let mut c_min0 = c_edges[0];
    let mut c_max0 = None;
    if !space.ignore_own_bounds[0] {
        if s.min_size[0] != LengthValue::Auto && !s.min_size[0].is_zero_px() {
            c_min0 = resolve_border_axis(
                s.min_size[0],
                space.percent_basis[0],
                s.box_sizing,
                c_edges[0],
                calc,
            )?
            .unwrap_or(c_edges[0]);
        }
        if s.max_size[0] != LengthValue::Auto {
            c_max0 = resolve_border_axis(
                s.max_size[0],
                space.percent_basis[0],
                s.box_sizing,
                c_edges[0],
                calc,
            )?;
        }
    }
    let c_size0 = if s.size[0] != LengthValue::Auto && !space.ignore_own_size[0] {
        resolve_border_axis(
            s.size[0],
            space.percent_basis[0],
            s.box_sizing,
            c_edges[0],
            calc,
        )?
    } else {
        None
    };
    let clamp0 = |v: U| v.min(c_max0.unwrap_or(U::MAX)).max(c_min0);
    let target_w = if let Some((fw, _)) = space.fixed[0] {
        fw
    } else if let Some(sw) = c_size0 {
        clamp0(sw)
    } else if let Available::Definite(offer) = space.available[0] {
        if space.ignore_own_size[0] {
            return None;
        }
        clamp0(offer)
    } else {
        return None;
    };
    let c_inner0 = (target_w - c_edges[0]).max(ZERO);
    let item_basis = [Some(c_inner0), None];
    let m = ContainerMetrics {
        a: usize::from(is_col),
        b: usize::from(!is_col),
        c_pad,
        c_border,
        c_edges,
        c_min: [c_min0, c_edges[1]],
        c_max: [c_max0, None],
        c_inner: [Some(c_inner0), None],
        c_definite: [true, false],
        fit_offer: None,
        col_max_content: false,
        c_gap: [ZERO; 2],
        item_basis,
        sole_flex: None,
        abs_count: 0,
    };
    let norm = space.normalize_for(info.deps, info.hints);
    let (prev_ok, old_h, old_bl, mut list) = ctx.arena.with(pf, |f| {
        let ok = f.node == node
            && info.style_epoch <= f.key.1
            && f.children.len() == kids.len()
            && f.padding == physical_sides(m.c_pad)
            && f.border == m.c_border
            && f.size.width == target_w
            && f.proof == HeightProof::Measured
            && f.provisional == provisional
            && f.out_of_flow.is_empty()
            && f.overflow
                == LayoutRect {
                    width: f.size.width,
                    height: f.size.height,
                    ..Default::default()
                };
        (
            ok.then_some(f.key.0),
            f.size.height,
            f.baselines,
            if ok {
                f.children.clone()
            } else {
                ChildList::default()
            },
        )
    });
    let prev_space_id = prev_ok?;
    if ctx.arena.space(prev_space_id) != norm {
        return None;
    }

    let mut dirty = [0usize; 4];
    let mut dirty_len = 0usize;
    for (i, &ch) in kids.iter().enumerate() {
        let p = list.get(i)?;
        let clean = !cold.has_patched(ch)
            && ctx
                .arena
                .with(p.fragment, |f| f.node == ch && f.key.1 == tree.epoch(ch));
        if !clean {
            if dirty_len == dirty.len() || (is_row_wrap && dirty_len == 1) {
                return None;
            }
            dirty[dirty_len] = i;
            dirty_len += 1;
        }
    }
    if dirty_len == 0 {
        return None;
    }
    if is_col && dirty[dirty_len - 1] - dirty[0] >= 8 {
        return None;
    }
    let rec_obs = cold.recording_obs();
    let prev_serial = if rec_obs {
        Some(cold.prev_serial(node)?)
    } else {
        None
    };

    let needed = if is_col { 24u32 } else { 48u32 };
    if budget.remaining < needed {
        cold.mark_transient_decline();
        return None;
    }
    if is_col {
        patch_column_flex(
            node,
            s,
            space,
            key,
            info,
            kids,
            provisional,
            ctx,
            cold,
            budget,
            depth,
            &m,
            target_w,
            old_h,
            old_bl,
            &mut list,
            &dirty[..dirty_len],
            prev_serial,
        )
    } else {
        patch_row_wrap_flex(
            node,
            s,
            space,
            key,
            info,
            kids,
            provisional,
            ctx,
            cold,
            budget,
            depth,
            &m,
            target_w,
            old_h,
            old_bl,
            &mut list,
            dirty[0],
            prev_serial,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn patch_column_flex(
    node: NodeKey,
    s: &BoxStyle,
    space: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    info: &NodeInfo<'_>,
    kids: &[NodeKey],
    provisional: Option<EstimateRevision>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
    m: &ContainerMetrics,
    target_w: U,
    old_h: U,
    old_bl: Baselines,
    list: &mut ChildList,
    dirty: &[usize],
    prev_serial: Option<u64>,
) -> Option<FragmentId> {
    let tree = ctx.tree;
    let calc = tree.calc_table();
    let row_gap = resolve_length(s.gap[1], None, calc)
        .ok()?
        .unwrap_or(ZERO)
        .max(ZERO);
    let first = dirty[0];
    let last = dirty[dirty.len() - 1];
    let mut cum_dy = ZERO;
    let mut new_first_bl = old_bl.first;
    let mut new_last_bl = old_bl.last;
    let mut touched = 0u32;

    for i in first..=last {
        let old = *list.get(i)?;
        if !dirty.contains(&i) {
            if cum_dy != ZERO {
                list.replace(
                    ctx.arena,
                    i,
                    PlacedChild {
                        fragment: old.fragment,
                        offset: LayoutPoint {
                            x: old.offset.x,
                            y: old.offset.y + cum_dy,
                        },
                    },
                );
            }
            continue;
        }
        let ch = kids[i];
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None
            || cs.position != Position::Static
            || cs.order != 0
            || cs.float != FloatSide::None
            || cs.writing != Writing::default()
            || cs.columns.is_some()
            || cs.aspect_ratio.is_some()
            || cs.has_stretch_size()
            || cs.flex_basis != LengthValue::Auto
            || !(cs.min_size[1] == LengthValue::Auto || cs.min_size[1].is_zero_px())
            || cs.max_size[1] != LengthValue::Auto
            || cs.margin.iter().any(|mg| *mg == LengthValue::Auto)
            || cinfo.children.is_empty()
            || cinfo.has_leaf
            || cinfo.has_text
            || !matches!(cs.display, Display::Block | Display::Flex | Display::Grid)
        {
            return None;
        }
        let cm = resolve_lengths(cs.margin, [m.item_basis[0]; 4], calc).ok()?;
        let cm_top = cm[0].unwrap_or(ZERO);
        let cm_bot = cm[2].unwrap_or(ZERO);
        let ms0 = i64::from(cm[3].unwrap_or(ZERO).raw()) + i64::from(cm[1].unwrap_or(ZERO).raw());
        let (old_space_id, old_sz) = ctx.arena.with(old.fragment, |f| (f.key.0, f.size));
        let old_sp = ctx.arena.space(old_space_id);
        let mut child_space = ConstraintSpace {
            writing: Writing::default(),
            env: space.env,
            new_formatting_context: true,
            percent_basis: m.item_basis,
            ..Default::default()
        };
        if let Some(fx0) = old_sp.fixed[0] {
            // Confirm horizontal width/margin didn't change if stretched from container.
            if cs.size[0] == LengthValue::Auto {
                let expect_w = unit(i64::from(m.c_inner[0]?.raw()) - ms0);
                let expect_x = m.c_pad[3] + m.c_border.left + cm[3].unwrap_or(ZERO);
                if fx0.0 != expect_w || old.offset.x != expect_x {
                    return None;
                }
            } else {
                let cpad = if all_zero_edges(&cs.padding) {
                    [ZERO; 4]
                } else {
                    resolve_nonneg_edges(&cs.padding, m.item_basis[0], calc).ok()?
                };
                let edge0 = cpad[3] + cpad[1] + cs.border.left + cs.border.right;
                let spec_w =
                    resolve_border_axis(cs.size[0], m.item_basis[0], cs.box_sizing, edge0, calc)??;
                if spec_w != fx0.0 {
                    return None;
                }
            }
            child_space.fixed[0] = Some(fx0);
            child_space.available[0] = Available::Definite(fx0.0);
        } else {
            child_space.ignore_own_size[0] = true;
            child_space.available[0] =
                Available::Definite(unit(i64::from(m.c_inner[0]?.raw()) - ms0));
        }
        if cs.size[1] != LengthValue::Auto {
            let cpad = if all_zero_edges(&cs.padding) {
                [ZERO; 4]
            } else {
                resolve_nonneg_edges(&cs.padding, m.item_basis[0], calc).ok()?
            };
            let edge1 = cpad[0] + cpad[2] + cs.border.top + cs.border.bottom;
            let fixed_h = resolve_border_axis(cs.size[1], None, cs.box_sizing, edge1, calc)??;
            child_space.fixed[1] = Some((fixed_h, Definite(true)));
            child_space.available[1] = Available::Definite(fixed_h);
        }
        let csolver = cs.display.child_solver();
        let (new_id, child_run) = if let Some(cid) = cold.lookup_cached(
            ctx.arena,
            ch,
            csolver,
            &child_space,
            cinfo.deps,
            cinfo.hints,
            cinfo.epoch,
        ) {
            (cid, None)
        } else {
            let cid = solve_child_container(
                ch,
                cs.display,
                &child_space,
                provisional,
                ctx,
                cold,
                Some(old.fragment),
                budget,
                depth,
                false,
            )?;
            let crun = prev_serial
                .is_some()
                .then(|| cold.last_serial())
                .filter(|&v| v != 0);
            (cid, crun)
        };
        let (nsz, nov, nbl, npr, noof_empty) = prebuilt_info(ctx.arena, new_id, cs);
        if !noof_empty || npr == HeightProof::Unproved || nsz[0] != old_sz.width {
            ctx.arena.release(new_id);
            return None;
        }
        let prev_end_y = if i == 0 {
            m.c_pad[0] + m.c_border.top
        } else {
            let prev_p = *list.get(i - 1)?;
            let prev_s = tree.style(kids[i - 1]);
            if prev_s.position != Position::Static {
                ctx.arena.release(new_id);
                return None;
            }
            let Ok(pm_bot) = resolve_length(prev_s.margin[2], m.item_basis[0], calc) else {
                ctx.arena.release(new_id);
                return None;
            };
            let prev_h = ctx.arena.with(prev_p.fragment, |f| f.size.height);
            prev_p.offset.y + prev_h + pm_bot.unwrap_or(ZERO) + row_gap
        };
        let new_y = prev_end_y + cm_top;
        let old_end_y = if i + 1 < kids.len() {
            if dirty.contains(&(i + 1)) {
                // Multi-dirty adjacent items: fall back only if vertical margin shifted.
                if new_y != old.offset.y + cum_dy {
                    ctx.arena.release(new_id);
                    return None;
                }
                old.offset.y + old_sz.height + cm_bot
            } else {
                let old_next = *list.get(i + 1)?;
                let next_s = tree.style(kids[i + 1]);
                if next_s.position != Position::Static {
                    ctx.arena.release(new_id);
                    return None;
                }
                let Ok(nm_top) = resolve_length(next_s.margin[0], m.item_basis[0], calc) else {
                    ctx.arena.release(new_id);
                    return None;
                };
                old_next.offset.y - row_gap - nm_top.unwrap_or(ZERO)
            }
        } else {
            old_h - (m.c_pad[2] + m.c_border.bottom)
        };
        let next_cum_dy = (new_y + nsz[1] + cm_bot) - old_end_y;
        let new_off = LayoutPoint {
            x: old.offset.x,
            y: new_y,
        };
        let new_h_total = old_h + next_cum_dy;
        if new_h_total < m.c_edges[1]
            || !rect_fits_in_box(
                nov,
                new_off,
                LayoutSize {
                    width: target_w,
                    height: new_h_total,
                },
            )
        {
            ctx.arena.release(new_id);
            return None;
        }
        if let Some(pser) = prev_serial {
            let sp_id = ctx.arena.with(new_id, |f| f.key.0);
            cold.record_obs(ColdObs {
                parent: node,
                parent_solver: Solver::Flex,
                parent_run: pser,
                child: ch,
                child_solver: csolver,
                child_run,
                fragment: new_id,
                space: sp_id,
                ineligible: false,
                measure_unconstrained_block: false,
                intrinsic_sizes: None,
            });
        }
        list.replace(
            ctx.arena,
            i,
            PlacedChild {
                fragment: new_id,
                offset: new_off,
            },
        );
        ctx.arena.release(new_id);
        if i == 0 {
            new_first_bl = Some(new_off.y + nbl.first.unwrap_or(nsz[1]));
        }
        if i + 1 == kids.len() {
            new_last_bl = Some(new_off.y + nbl.last.unwrap_or(nsz[1]));
        }
        cum_dy = next_cum_dy;
        touched += 1;
    }

    if cum_dy != ZERO {
        list.shift_y_from(ctx.arena, last + 1, cum_dy);
        if last + 1 < kids.len() {
            new_last_bl = new_last_bl.map(|v| v + cum_dy);
        }
    }
    let size = LayoutSize {
        width: target_w,
        height: old_h + cum_dy,
    };
    let overflow = LayoutRect {
        width: size.width,
        height: size.height,
        ..Default::default()
    };
    budget.charge(touched.saturating_mul(4).saturating_add(4));
    let frag = Fragment {
        node,
        key: key.unwrap_or_default(),
        size,
        overflow,
        proof: HeightProof::Measured,
        padding: physical_sides(m.c_pad),
        border: m.c_border,
        baselines: Baselines {
            first: new_first_bl,
            last: new_last_bl,
        },
        children: core::mem::take(list),
        provisional,
        ..Default::default()
    };
    let id = if key.is_some() {
        ctx.arena.insert(frag)
    } else {
        ctx.arena
            .insert_in_space(space, info.deps, info.hints, info.epoch, frag)
    };
    if let Some(pser) = prev_serial {
        cold.set_last_serial(pser);
    }
    Some(id)
}

#[allow(clippy::too_many_arguments)]
fn patch_row_wrap_flex(
    node: NodeKey,
    s: &BoxStyle,
    space: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    info: &NodeInfo<'_>,
    kids: &[NodeKey],
    provisional: Option<EstimateRevision>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
    m: &ContainerMetrics,
    target_w: U,
    old_h: U,
    old_bl: Baselines,
    list: &mut ChildList,
    di: usize,
    prev_serial: Option<u64>,
) -> Option<FragmentId> {
    let tree = ctx.tree;
    let calc = tree.calc_table();
    let ch = kids[di];
    let cinfo = tree.node_info(ch);
    let cs = cinfo.style;
    if cs.display == Display::None
        || cs.position != Position::Static
        || cs.order != 0
        || cs.float != FloatSide::None
        || cs.writing != Writing::default()
        || cs.columns.is_some()
        || cs.aspect_ratio.is_some()
        || cs.size[1] != LengthValue::Auto
        || cs.min_size[1] != LengthValue::Auto
        || cs.max_size[1] != LengthValue::Auto
        || cs.margin.iter().any(|mg| *mg == LengthValue::Auto)
        || cinfo.children.is_empty()
        || cinfo.has_leaf
        || cinfo.has_text
        || !matches!(cs.display, Display::Block | Display::Flex | Display::Grid)
        || !matches!(
            cs.align_self,
            AlignSelf::Auto | AlignSelf::Normal | AlignSelf::Stretch | AlignSelf::FlexStart
        )
    {
        return None;
    }
    let old_p = *list.get(di)?;
    let (old_space_id, old_sz) = ctx.arena.with(old_p.fragment, |f| (f.key.0, f.size));
    let old_w = old_sz.width;
    let pad = if all_zero_edges(&cs.padding) {
        [ZERO; 4]
    } else {
        resolve_nonneg_edges(&cs.padding, m.item_basis[0], calc).ok()?
    };
    let edges_x = pad[3] + pad[1] + cs.border.left + cs.border.right;
    // Prove main width cannot have changed (definite basis <= old_w, automatic min <= basis).
    if cs.flex_basis == LengthValue::Auto && cs.size[0] != LengthValue::Auto {
        let spec_w =
            resolve_border_axis(cs.size[0], m.item_basis[0], cs.box_sizing, edges_x, calc)??;
        if old_w < spec_w {
            return None;
        }
    } else if cs.flex_basis != LengthValue::Auto {
        let fb_w =
            resolve_border_axis(cs.flex_basis, m.item_basis[0], cs.box_sizing, edges_x, calc)??;
        if old_w < fb_w {
            return None;
        }
        if cs.automatic_content_minimum(0) {
            let min_w = simple_min_content_width(tree, ch, space.env, cold.leaf_memos, 4)?;
            if min_w > fb_w {
                return None;
            }
        }
    } else {
        return None;
    }

    // Find flex line `[line_start..line_end)` containing `di`.
    let mut line_start = di;
    while line_start > 0 {
        let a = list.get(line_start - 1)?;
        let b = list.get(line_start)?;
        if b.offset.x <= a.offset.x {
            break;
        }
        line_start -= 1;
        if di - line_start >= 32 {
            return None;
        }
    }
    let mut line_end = di + 1;
    while line_end < kids.len() {
        let a = list.get(line_end - 1)?;
        let b = list.get(line_end)?;
        if b.offset.x <= a.offset.x {
            break;
        }
        line_end += 1;
        if line_end - line_start > 32 {
            return None;
        }
    }

    let mut line_top = None;
    let mut old_line_cross = ZERO;
    for j in line_start..line_end {
        let jp = list.get(j)?;
        let jst = tree.style(kids[j]);
        if needs_general_sizing(jst)
            || jst.margin.iter().any(|mg| *mg == LengthValue::Auto)
            || !matches!(
                jst.align_self,
                AlignSelf::Auto | AlignSelf::Normal | AlignSelf::Stretch | AlignSelf::FlexStart
            )
        {
            return None;
        }
        let jm = resolve_lengths(jst.margin, [m.item_basis[0]; 4], calc).ok()?;
        let mt = jm[0].unwrap_or(ZERO);
        let mb = jm[2].unwrap_or(ZERO);
        let top = jp.offset.y - mt;
        if let Some(lt) = line_top {
            if lt != top {
                return None;
            }
        } else {
            line_top = Some(top);
        }
        let jh = ctx.arena.with(jp.fragment, |f| f.size.height);
        old_line_cross = old_line_cross.max(mt + jh + mb);
    }

    let cm = resolve_lengths(cs.margin, [m.item_basis[0]; 4], calc).ok()?;
    let ch_mt = cm[0].unwrap_or(ZERO);
    let ch_mb = cm[2].unwrap_or(ZERO);
    let old_sp = ctx.arena.space(old_space_id);
    let mut unstretched = ConstraintSpace {
        writing: Writing::default(),
        env: space.env,
        new_formatting_context: true,
        percent_basis: m.item_basis,
        ..Default::default()
    };
    unstretched.fixed[0] = Some((old_w, old_sp.fixed[0].map_or(Definite(true), |(_, d)| d)));
    unstretched.available[0] = Available::Definite(old_w);

    let csolver = cs.display.child_solver();
    let (new_id, child_run) = if let Some(cid) = cold.lookup_cached(
        ctx.arena,
        ch,
        csolver,
        &unstretched,
        cinfo.deps,
        cinfo.hints,
        cinfo.epoch,
    ) {
        (cid, None)
    } else {
        let cid = solve_child_container(
            ch,
            cs.display,
            &unstretched,
            provisional,
            ctx,
            cold,
            Some(old_p.fragment),
            budget,
            depth,
            false,
        )?;
        let crun = prev_serial
            .is_some()
            .then(|| cold.last_serial())
            .filter(|&v| v != 0);
        (cid, crun)
    };
    let (nsz, nov, nbl, npr, noof_empty) = prebuilt_info(ctx.arena, new_id, cs);
    if !noof_empty || npr == HeightProof::Unproved || nsz[0] != old_w {
        ctx.arena.release(new_id);
        return None;
    }
    let new_outer_h = ch_mt + nsz[1] + ch_mb;
    // Measure siblings' natural heights only when the edited item shrank below `old_line_cross`
    // so we handle both grow and shrink toggles in O(line_len).
    let mut sib_nat_ids = [None; 32];
    let mut sib_nat_runs = [None; 32];
    let line_len = line_end - line_start;
    let mut new_line_cross = new_outer_h;
    if new_outer_h < old_line_cross {
        for j in line_start..line_end {
            if j == di {
                continue;
            }
            let jk = kids[j];
            let jinfo = tree.node_info(jk);
            let jst = jinfo.style;
            let jp = *list.get(j)?;
            let (jsp_id, jold_sz) = ctx.arena.with(jp.fragment, |f| (f.key.0, f.size));
            let jm = resolve_lengths(jst.margin, [m.item_basis[0]; 4], calc).ok()?;
            let jmt = jm[0].unwrap_or(ZERO);
            let jmb = jm[2].unwrap_or(ZERO);
            let jsp = ctx.arena.space(jsp_id);
            if jsp.fixed[1].is_none() {
                new_line_cross = new_line_cross.max(jmt + jold_sz.height + jmb);
                continue;
            }
            if jinfo.children.is_empty()
                || jinfo.has_leaf
                || jinfo.has_text
                || !matches!(jst.display, Display::Block | Display::Flex | Display::Grid)
            {
                ctx.arena.release(new_id);
                for id in sib_nat_ids.iter().flatten() {
                    ctx.arena.release(*id);
                }
                return None;
            }
            let mut j_un = jsp;
            j_un.fixed[1] = None;
            j_un.available[1] = Available::MaxContent;
            let jsolver = jst.display.child_solver();
            let (jid, jrun) = if let Some(cid) = cold.lookup_cached(
                ctx.arena,
                jk,
                jsolver,
                &j_un,
                jinfo.deps,
                jinfo.hints,
                jinfo.epoch,
            ) {
                (cid, None)
            } else {
                let Some(cid) = solve_child_container(
                    jk,
                    jst.display,
                    &j_un,
                    provisional,
                    ctx,
                    cold,
                    Some(jp.fragment),
                    budget,
                    depth,
                    false,
                ) else {
                    ctx.arena.release(new_id);
                    for id in sib_nat_ids.iter().flatten() {
                        ctx.arena.release(*id);
                    }
                    return None;
                };
                let crun = prev_serial
                    .is_some()
                    .then(|| cold.last_serial())
                    .filter(|&v| v != 0);
                (cid, crun)
            };
            let jh = ctx.arena.with(jid, |f| f.size.height);
            new_line_cross = new_line_cross.max(jmt + jh + jmb);
            sib_nat_ids[j - line_start] = Some(jid);
            sib_nat_runs[j - line_start] = jrun;
        }
    }
    let dy = new_line_cross - old_line_cross;
    let new_size = LayoutSize {
        width: target_w,
        height: old_h + dy,
    };
    let di_target_h = (new_line_cross - ch_mt - ch_mb).max(ZERO);
    let di_stretch = matches!(cs.alignment_in(s), AlignItems::Stretch | AlignItems::Normal);
    let (final_di_id, final_di_run, final_di_sz, final_di_ov, final_di_bl) =
        if di_stretch && di_target_h != nsz[1] {
            ctx.arena.release(new_id);
            let mut st_sp = unstretched;
            st_sp.fixed[1] = Some((di_target_h, Definite(true)));
            st_sp.available[1] = Available::Definite(di_target_h);
            let (sid, srun) = if let Some(cid) = cold.lookup_cached(
                ctx.arena,
                ch,
                csolver,
                &st_sp,
                cinfo.deps,
                cinfo.hints,
                cinfo.epoch,
            ) {
                (cid, None)
            } else {
                let Some(cid) = solve_child_container(
                    ch,
                    cs.display,
                    &st_sp,
                    provisional,
                    ctx,
                    cold,
                    Some(old_p.fragment),
                    budget,
                    depth,
                    false,
                ) else {
                    for id in sib_nat_ids.iter().flatten() {
                        ctx.arena.release(*id);
                    }
                    return None;
                };
                let crun = prev_serial
                    .is_some()
                    .then(|| cold.last_serial())
                    .filter(|&v| v != 0);
                (cid, crun)
            };
            let (ssz, sov, sbl, spr, soof) = prebuilt_info(ctx.arena, sid, cs);
            if !soof || spr == HeightProof::Unproved || ssz[0] != old_w {
                ctx.arena.release(sid);
                for id in sib_nat_ids.iter().flatten() {
                    ctx.arena.release(*id);
                }
                return None;
            }
            (sid, srun, ssz, sov, sbl)
        } else {
            (new_id, child_run, nsz, nov, nbl)
        };
    if !rect_fits_in_box(final_di_ov, old_p.offset, new_size) {
        ctx.arena.release(final_di_id);
        for id in sib_nat_ids.iter().flatten() {
            ctx.arena.release(*id);
        }
        return None;
    }
    if let Some(pser) = prev_serial {
        let sp_id = ctx.arena.with(final_di_id, |f| f.key.0);
        let di_main_ok = cs.flex_basis == LengthValue::Auto && cs.size[0] != LengthValue::Auto;
        let di_cross_ok = ctx.arena.space(sp_id).fixed[1].is_none();
        cold.record_obs(ColdObs {
            parent: node,
            parent_solver: Solver::Flex,
            parent_run: pser,
            child: ch,
            child_solver: csolver,
            child_run: final_di_run,
            fragment: final_di_id,
            space: sp_id,
            ineligible: !(di_main_ok && di_cross_ok),
            measure_unconstrained_block: false,
            intrinsic_sizes: None,
        });
    }
    list.replace(
        ctx.arena,
        di,
        PlacedChild {
            fragment: final_di_id,
            offset: old_p.offset,
        },
    );
    ctx.arena.release(final_di_id);

    // Re-stretch siblings on the same line if line cross height changed.
    let mut touched = 1u32;
    if dy != ZERO {
        for j in line_start..line_end {
            if j == di {
                continue;
            }
            let nat_id = sib_nat_ids[j - line_start].take();
            let nat_run = sib_nat_runs[j - line_start];
            let jk = kids[j];
            let jinfo = tree.node_info(jk);
            let jst = jinfo.style;
            let j_align = jst.alignment_in(s);
            let j_stretch = matches!(j_align, AlignItems::Stretch | AlignItems::Normal)
                && jst.size[1] == LengthValue::Auto;
            if !j_stretch {
                if let Some(nid) = nat_id {
                    ctx.arena.release(nid);
                }
                continue;
            }
            if jinfo.children.is_empty()
                || jinfo.has_leaf
                || jinfo.has_text
                || jst.min_size[1] != LengthValue::Auto
                || jst.max_size[1] != LengthValue::Auto
                || !matches!(jst.display, Display::Block | Display::Flex | Display::Grid)
            {
                if let Some(nid) = nat_id {
                    ctx.arena.release(nid);
                }
                for id in sib_nat_ids[..line_len].iter().flatten() {
                    ctx.arena.release(*id);
                }
                return None;
            }
            let jp = *list.get(j)?;
            let (jsp_id, jold_sz) = ctx.arena.with(jp.fragment, |f| (f.key.0, f.size));
            let Ok(jm) = resolve_lengths(jst.margin, [m.item_basis[0]; 4], calc) else {
                if let Some(nid) = nat_id {
                    ctx.arena.release(nid);
                }
                for id in sib_nat_ids[..line_len].iter().flatten() {
                    ctx.arena.release(*id);
                }
                return None;
            };
            let j_target_h =
                (new_line_cross - jm[0].unwrap_or(ZERO) - jm[2].unwrap_or(ZERO)).max(ZERO);
            if j_target_h == jold_sz.height {
                if let Some(nid) = nat_id {
                    ctx.arena.release(nid);
                }
                continue;
            }
            let jsolver = jst.display.child_solver();
            let (jid, jrun) = if let Some(nid) =
                nat_id.filter(|&nid| ctx.arena.with(nid, |f| f.size.height == j_target_h))
            {
                (nid, nat_run)
            } else {
                if let Some(nid) = nat_id {
                    ctx.arena.release(nid);
                }
                let mut jspace = ctx.arena.space(jsp_id);
                jspace.fixed[1] = Some((j_target_h, Definite(true)));
                jspace.available[1] = Available::Definite(j_target_h);
                if let Some(cid) = cold.lookup_cached(
                    ctx.arena,
                    jk,
                    jsolver,
                    &jspace,
                    jinfo.deps,
                    jinfo.hints,
                    jinfo.epoch,
                ) {
                    (cid, None)
                } else {
                    let Some(cid) = solve_child_container(
                        jk,
                        jst.display,
                        &jspace,
                        provisional,
                        ctx,
                        cold,
                        Some(jp.fragment),
                        budget,
                        depth,
                        false,
                    ) else {
                        for id in sib_nat_ids[..line_len].iter().flatten() {
                            ctx.arena.release(*id);
                        }
                        return None;
                    };
                    let crun = prev_serial
                        .is_some()
                        .then(|| cold.last_serial())
                        .filter(|&v| v != 0);
                    (cid, crun)
                }
            };
            let (jsz, jov, _, jpr, joof_empty) = prebuilt_info(ctx.arena, jid, jst);
            if !joof_empty
                || jpr == HeightProof::Unproved
                || jsz[0] != jold_sz.width
                || !rect_fits_in_box(jov, jp.offset, new_size)
            {
                ctx.arena.release(jid);
                for id in sib_nat_ids[..line_len].iter().flatten() {
                    ctx.arena.release(*id);
                }
                return None;
            }
            if let Some(pser) = prev_serial {
                let sp_id = ctx.arena.with(jid, |f| f.key.0);
                let j_main_ok =
                    jst.flex_basis == LengthValue::Auto && jst.size[0] != LengthValue::Auto;
                let j_cross_ok = ctx.arena.space(sp_id).fixed[1].is_none();
                cold.record_obs(ColdObs {
                    parent: node,
                    parent_solver: Solver::Flex,
                    parent_run: pser,
                    child: jk,
                    child_solver: jsolver,
                    child_run: jrun,
                    fragment: jid,
                    space: sp_id,
                    ineligible: !(j_main_ok && j_cross_ok),
                    measure_unconstrained_block: false,
                    intrinsic_sizes: None,
                });
            }
            list.replace(
                ctx.arena,
                j,
                PlacedChild {
                    fragment: jid,
                    offset: jp.offset,
                },
            );
            ctx.arena.release(jid);
            touched += 1;
        }
        list.shift_y_from(ctx.arena, line_end, dy);
    } else {
        for id in sib_nat_ids[..line_len].iter().flatten() {
            ctx.arena.release(*id);
        }
    }

    let first_bl = if line_start == 0 {
        let p0 = list.get(0)?;
        Some(
            p0.offset.y
                + ctx
                    .arena
                    .with(p0.fragment, |f| f.baselines.first.unwrap_or(f.size.height)),
        )
    } else {
        old_bl.first
    };
    let last_bl = if line_end == kids.len() {
        if di + 1 == line_end {
            Some(old_p.offset.y + final_di_bl.last.unwrap_or(final_di_sz[1]))
        } else {
            let pl = list.get(line_end - 1)?;
            Some(
                pl.offset.y
                    + ctx
                        .arena
                        .with(pl.fragment, |f| f.baselines.last.unwrap_or(f.size.height)),
            )
        }
    } else {
        old_bl.last.map(|v| v + dy)
    };
    budget.charge(touched.saturating_mul(4).saturating_add(4));
    let frag = Fragment {
        node,
        key: key.unwrap_or_default(),
        size: new_size,
        overflow: LayoutRect {
            width: new_size.width,
            height: new_size.height,
            ..Default::default()
        },
        proof: HeightProof::Measured,
        padding: physical_sides(m.c_pad),
        border: m.c_border,
        baselines: Baselines {
            first: first_bl,
            last: last_bl,
        },
        children: core::mem::take(list),
        provisional,
        ..Default::default()
    };
    let id = if key.is_some() {
        ctx.arena.insert(frag)
    } else {
        ctx.arena
            .insert_in_space(space, info.deps, info.hints, info.epoch, frag)
    };
    if let Some(pser) = prev_serial {
        cold.set_last_serial(pser);
    }
    Some(id)
}
