//! Synchronous cold inline fast path for plain horizontal block containers whose
//! children are static empty blocks, `natural_block_is_final()` measured leaves,
//! nested simple blocks, or cold-inline flex/grid containers (up to bounded depth).
mod patch;
use super::content_alignment;
use super::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;
use patch::try_patch_prev_block;

const MAX_BLOCK_INLINE_DEPTH: u8 = 12;

#[inline]
fn simple_pos(s: &BoxStyle) -> bool {
    s.position == Position::Static || s.position == Position::Relative
}

#[inline]
fn child_solver_for(cs: &BoxStyle) -> Solver {
    match cs.display {
        Display::Flex | Display::InlineFlex => Solver::Flex,
        Display::Grid | Display::InlineGrid | Display::GridLanes | Display::InlineGridLanes => {
            Solver::Grid
        }
        _ => Solver::Block,
    }
}

#[inline]
fn reusable_child_style_ok(cs: &BoxStyle, info: &NodeInfo<'_>) -> bool {
    simple_pos(cs)
        && cs.float == FloatSide::None
        && cs.clear == ClearSide::None
        && cs.writing == Writing::default()
        && cs.columns.is_none()
        && plain_align(cs.grid_item.justify_self)
        && !info.has_text
        && cs.margin.iter().all(|m| *m != LengthValue::Auto)
        && info.deps.nan_lengths == 0
        && matches!(
            cs.display,
            Display::Block | Display::Flex | Display::Grid | Display::GridLanes
        )
}

#[inline]
fn include_overflow(acc: &mut LayoutRect, r: LayoutRect, offset: LayoutPoint) {
    if !has_scrollable_area(r) {
        return;
    }
    let left = offset.x + r.x;
    let top = offset.y + r.y;
    let before = *acc;
    let x = before.x.min(left);
    let y = before.y.min(top);
    *acc = LayoutRect {
        x,
        y,
        width: (before.x + before.width).max(left + r.width) - x,
        height: (before.y + before.height).max(top + r.height) - y,
    };
}

#[inline]
fn simple_child_ok(
    tree: &dyn LayoutTree,
    ch: NodeKey,
    info: &NodeInfo<'_>,
    depth: u8,
    allow_flex: bool,
    allow_grid: bool,
    allow_leaf: bool,
) -> bool {
    let cs = info.style;
    if !simple_pos(cs)
        || cs.float != FloatSide::None
        || cs.clear != ClearSide::None
        || cs.writing != Writing::default()
        || cs.columns.is_some()
        || !plain_align(cs.grid_item.justify_self)
        || info.has_text
        || cs.margin.iter().any(|m| *m == LengthValue::Auto)
        || cs.size[0].is_intrinsic_keyword()
        || cs.min_size[0].is_intrinsic_keyword()
        || cs.max_size[0].is_intrinsic_keyword()
        || info.deps.nan_lengths != 0
    {
        return false;
    }
    match cs.display {
        Display::Block => {
            if cs.aspect_ratio.is_some()
                || cs.is_scroll_container()
                || !matches!(cs.overflow[0], Overflow::Visible | Overflow::Clip)
                || !matches!(cs.overflow[1], Overflow::Visible | Overflow::Clip)
                || tree.text_style(ch).properties.is_some()
            {
                return false;
            }
            if !info.children.is_empty() {
                return depth < MAX_BLOCK_INLINE_DEPTH
                    && !info.has_leaf
                    && plain_align(cs.grid_container.justify_items)
                    && !content_alignment::Alignment::new(cs).is_active();
            }
            if info.has_leaf {
                allow_leaf
                    && !cs.leaf_sizing.is_replaced()
                    && !matches!(cs.leaf_sizing, LeafSizing::Block { .. })
                    && tree
                        .leaf_source(ch)
                        .flatten()
                        .is_some_and(|src| src.natural_block_is_final())
            } else {
                true
            }
        }
        Display::Flex => {
            allow_flex
                && depth < MAX_BLOCK_INLINE_DEPTH
                && !info.has_leaf
                && !info.children.is_empty()
                && !cs.is_scroll_container()
                && cs.aspect_ratio.is_none()
        }
        Display::Grid | Display::GridLanes => {
            allow_grid
                && depth < MAX_BLOCK_INLINE_DEPTH
                && !info.has_leaf
                && !info.children.is_empty()
                && !cs.is_scroll_container()
                && cs.aspect_ratio.is_none()
        }
        _ => false,
    }
}

#[inline]
pub(crate) fn try_answer_cold_block(
    kind: &QuestionKind,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<Result<FrameAnswer, LayoutRefusal>> {
    if ctx.provisional.is_some() || !cold.has_builtin(Solver::Block) || cold.is_declined(ctx.node) {
        return None;
    }
    let (QuestionKind::Layout(sp) | QuestionKind::Measure(sp)) = kind else {
        return None;
    };
    let id = try_answer_cold_block_inner(ctx.node, sp, ctx.key, ctx, cold, budget, 0)?;
    Some(Ok(FrameAnswer::Layout(id)))
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn try_answer_cold_block_inner(
    node: NodeKey,
    sp: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<FragmentId> {
    if cold.prev.is_none() && budget.remaining < (u32::from(depth) + 1) * 7 {
        cold.mark_transient_decline();
        return None;
    }
    if sp.fragmentainer.is_some()
        || sp.incoming_break.is_some()
        || sp.exclusions.is_some()
        || sp.clearance_floor.is_some()
        || sp.writing != Writing::default()
    {
        return None;
    }
    let tree = ctx.tree;
    let info = tree.node_info(node);
    let s = info.style;
    if !(s.display == Display::Block
        || (s.display == Display::Inline
            && matches!(s.position, Position::Absolute | Position::Fixed)))
        || s.writing != Writing::default()
        || s.aspect_ratio.is_some()
        || s.columns.is_some()
        || s.size[0].is_intrinsic_keyword()
        || s.min_size[0].is_intrinsic_keyword()
        || s.max_size[0].is_intrinsic_keyword()
        || s.is_scroll_container()
        || !matches!(s.overflow[0], Overflow::Visible | Overflow::Clip)
        || !matches!(s.overflow[1], Overflow::Visible | Overflow::Clip)
        || !plain_align(s.grid_container.justify_items)
        || content_alignment::Alignment::new(s).is_active()
        || info.has_text
        || info.has_leaf
        || tree.text_style(node).properties.is_some()
    {
        return None;
    }
    if s.position == Position::Static
        && sp.fixed[0].is_none()
        && !matches!(sp.available[0], Available::Definite(_))
        && s.size[0] == LengthValue::Auto
    {
        return None;
    }
    let kids = info.children;
    if kids.is_empty() {
        return None;
    }
    let calc = tree.calc_table();
    let allow_flex = cold.has_builtin(Solver::Flex);
    let allow_grid = cold.has_builtin(Solver::Grid);
    let allow_leaf = cold.has_builtin_leaf();
    if let Some(pf) = cold.prev {
        if kids.len() >= 16 {
            if let Some(id) = try_patch_prev_block(
                node, s, sp, key, &info, kids, pf, ctx, cold, budget, depth, allow_flex,
                allow_grid, allow_leaf,
            ) {
                return Some(id);
            }
        }
    }
    let needed = (kids.len() as u32).saturating_mul(3).saturating_add(4);
    if budget.remaining < needed {
        cold.mark_transient_decline();
        return None;
    }
    let prev = cold.prev;
    let mut visible_kids = 0usize;
    let mut abs_kids = 0usize;
    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None {
            continue;
        }
        if cs.position == Position::Absolute {
            abs_kids += 1;
            continue;
        }
        if !simple_child_ok(tree, ch, &cinfo, depth, allow_flex, allow_grid, allow_leaf)
            && !(prev.is_some() && reusable_child_style_ok(cs, &cinfo))
        {
            return None;
        }
        visible_kids += 1;
    }
    if abs_kids > 0 {
        if visible_kids == 0 && s.position != Position::Static {
            return solve_abs_only_block(
                node, s, sp, key, info.deps, info.hints, info.epoch, kids, abs_kids, ctx, cold,
                budget, depth,
            );
        }
        return None;
    }
    let metrics = Metrics::new(s, sp, calc).ok()?;
    if metrics.size[0].is_none() || metrics.grows[0] {
        return None;
    }
    let inner_w = metrics.inner(0)?;
    let inner_h = metrics.inner(1).filter(|_| metrics.definite[1]);
    let basis = [Some(inner_w), inner_h];
    let separate = tree.parent(node).is_none() || sp.new_formatting_context || super::separate(s);
    let rec_obs = cold.recording_obs();
    let obs_mark = cold.obs_mark();
    let prev_keep_serial = if rec_obs {
        prev.and_then(|pf| {
            let norm = sp.normalize_for(info.deps, info.hints);
            let ok = ctx.arena.with(pf, |f| {
                f.node == node
                    && f.children.len() == visible_kids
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
    let mut can_bookmark = rec_obs && super::resume::container(&metrics, s, sp, separate);

    let mut leading = sp.margin_strut;
    let mut resolved_leading = sum(leading);
    let mut cursor = LayoutSum::ZERO.add_unit(metrics.start.y);
    let mut adjoins = !separate && metrics.start.y == Z;
    let mut pending = if adjoins {
        leading
    } else {
        MarginStrut::default()
    };
    let mut has_content = false;
    let mut baselines = Baselines::default();
    let mut overflow = LayoutRect::default();
    let mut placed_shared = prev.and_then(|pf| {
        ctx.arena.with(pf, |f| {
            (f.node == node && f.children.len() == visible_kids).then(|| f.children.clone())
        })
    });
    let mut placed = if let Some(list) = placed_shared.take() {
        placed_shared = Some(ChildList::default()); // sentinel: patching in-place
        list
    } else {
        ChildList::with_hint(visible_kids)
    };
    let patching_list = placed_shared.is_some();
    let mut vis_idx = 0usize;

    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None {
            continue;
        }
        let child_idx = vis_idx;
        vis_idx += 1;
        let m = block_margins(cs, basis[0], calc).ok()?;
        let strut = margin(pending, m.top);
        let child_adjoins = adjoins;
        let base = cursor.saturate_to_unit();
        let avail_w = (inner_w - m.left - m.right).max(Z);
        let is_leaf = cinfo.has_leaf;
        let has_kids = !cinfo.children.is_empty();
        let child_bfc = super::separate(cs) || is_leaf;
        let mut child_space = ConstraintSpace {
            available: [
                Available::Definite(avail_w),
                basis[1].map_or(Available::MaxContent, Available::Definite),
            ],
            percent_basis: basis,
            new_formatting_context: child_bfc,
            writing: Writing::default(),
            env: sp.env,
            ..Default::default()
        };
        if !child_bfc {
            child_space.margin_strut = strut;
        }
        if !has_kids && is_leaf && cs.leaf_sizing == LeafSizing::BlockText {
            let spec_w_none = resolve_length(cs.size[0], basis[0], calc).ok()?.is_none();
            if spec_w_none {
                child_space.fixed[0] = Some((avail_w, Definite(true)));
            }
        }

        let reused_prev = if cold.has_patched(ch) {
            None
        } else {
            prev.and_then(|pf| {
                ctx.arena.reuse_child_if_matches(
                    pf,
                    child_idx,
                    ch,
                    cinfo.epoch,
                    &child_space,
                    cinfo.deps,
                    cinfo.hints,
                )
            })
        };
        let csolver = child_solver_for(cs);
        let reused_id = reused_prev.or_else(|| {
            cold.lookup_cached(
                ctx.arena,
                ch,
                csolver,
                &child_space,
                cinfo.deps,
                cinfo.hints,
                cinfo.epoch,
            )
        });
        let (
            child_id,
            child_size,
            child_ov,
            child_bl,
            child_self_collapsing,
            child_end_strut,
            child_bfc_off,
            child_run,
        ) = if let Some(cid) = reused_id {
            let (sz, ov, bl, sc, es, bo, oof_empty) = ctx.arena.with(cid, |f| {
                (
                    f.size,
                    f.overflow_for_parent(cs),
                    f.baselines,
                    f.self_collapsing,
                    f.end_margin_strut,
                    f.bfc_block_offset,
                    f.out_of_flow.is_empty(),
                )
            });
            if !oof_empty {
                ctx.arena.release(cid);
                cold.truncate_obs(obs_mark);
                return None;
            }
            (cid, sz, ov, bl, sc, es, bo, None)
        } else {
            if prev.is_some()
                && !simple_child_ok(tree, ch, &cinfo, depth, allow_flex, allow_grid, allow_leaf)
            {
                cold.truncate_obs(obs_mark);
                return None;
            }
            let child_prev = prev
                .and_then(|pf| ctx.arena.prev_child_at(pf, child_idx, ch))
                .map(|(cid, _)| cid);
            let Some((cid, sz, ov, bl, sc, es, bo, crun)) = solve_simple_child(
                ch,
                &cinfo,
                &child_space,
                basis,
                child_bfc,
                child_prev,
                ctx,
                cold,
                budget,
                depth,
            ) else {
                cold.truncate_obs(obs_mark);
                return None;
            };
            (cid, sz, ov, bl, sc, es, bo, crun)
        };

        let mut lead = sum(strut);
        if !child_bfc {
            lead = child_bfc_off.unwrap_or(lead);
        }
        let offset_y = if child_bfc {
            if child_adjoins {
                base
            } else {
                base + sum(strut)
            }
        } else if child_adjoins {
            base
        } else {
            base + lead
        };
        let flow_offset = point(metrics.start.x + m.left, offset_y);
        let offset = if cs.position == Position::Relative && cs.inset != [LengthValue::Auto; 4] {
            let Ok(shift) = relative_offset(cs.inset, basis, Writing::default(), calc) else {
                ctx.arena.release(child_id);
                cold.truncate_obs(obs_mark);
                return None;
            };
            translate(flow_offset, shift)
        } else {
            flow_offset
        };
        if can_bookmark {
            can_bookmark = super::resume::child_style_ok(cs)
                && ctx.arena.with(child_id, |f| {
                    super::resume::child_placed_ok(
                        f,
                        cs,
                        m,
                        flow_offset.x,
                        inner_w,
                        metrics.start.x,
                    )
                });
        }
        if rec_obs && (prev_keep_serial.is_none() || reused_prev.is_none()) {
            let child_space_id = ctx.arena.with(child_id, |f| f.key.0);
            cold.record_obs(ColdObs {
                parent: node,
                parent_solver: Solver::Block,
                parent_run: my_serial,
                child: ch,
                child_solver: csolver,
                child_run,
                fragment: child_id,
                space: child_space_id,
                ineligible: false,
                measure_unconstrained_block: false,
                intrinsic_sizes: None,
            });
        }
        let item = PlacedChild {
            fragment: child_id,
            offset,
        };
        if patching_list {
            if placed.get(child_idx) != Some(&item) {
                placed.replace(ctx.arena, child_idx, item);
            }
            ctx.arena.release(child_id);
        } else {
            placed.push_retained(ctx.arena, item);
        }
        include_overflow(&mut overflow, child_ov, offset);
        if baselines.first.is_none() {
            baselines.first = child_bl.first.map(|n| offset.y + n);
        }
        if let Some(n) = super::alignment_baseline(cs.display, child_bl) {
            baselines.last = Some(offset.y + n);
        }
        if child_self_collapsing {
            pending = margin(join(strut, child_end_strut), m.bottom);
            if child_adjoins {
                leading = pending;
                resolved_leading = sum(leading);
            }
        } else {
            if child_adjoins {
                resolved_leading = lead;
            }
            has_content = true;
            adjoins = false;
            cursor = cursor.add_unit(offset_y - base).add_unit(child_size.height);
            pending = margin(child_end_strut, m.bottom);
        }
    }

    let mut end_cursor = cursor;
    if (separate || !metrics.can_collapse_end()) && !adjoins {
        end_cursor = end_cursor.add_unit(sum(pending));
    }
    let height = metrics.used(1, end_cursor.sub_unit(metrics.start.y).saturate_to_unit());
    let size = LayoutSize {
        width: metrics.used(0, Z),
        height,
    };
    let collapsing = !separate && !has_content && metrics.empty();
    let end_strut = if collapsing {
        join(leading, pending)
    } else if !separate
        && metrics.can_collapse_end()
        && (metrics.min[1] == metrics.edges[1] || cursor.saturate_to_unit() >= metrics.min[1])
    {
        pending
    } else {
        MarginStrut::default()
    };
    include_overflow(
        &mut overflow,
        LayoutRect {
            width: size.width,
            height: size.height,
            ..Default::default()
        },
        LayoutPoint::default(),
    );

    budget.charge((visible_kids as u32) * 3 + 3);
    #[cfg(debug_assertions)]
    {
        budget.layout_work.child_questions += visible_kids as u32;
    }

    let proof = if metrics.size[1].is_some_and(|h| h == height) && metrics.definite[1] {
        HeightProof::Definite
    } else {
        HeightProof::Measured
    };
    let frag = Fragment {
        node,
        key: key.unwrap_or((SpaceId::default(), Epoch::default())),
        size,
        children: placed,
        padding: metrics.padding,
        border: s.border,
        baselines,
        overflow,
        bfc_block_offset: Some(sp.bfc_offset.map_or(resolved_leading, |p| p.y)),
        self_collapsing: collapsing,
        end_margin_strut: end_strut,
        proof,
        provisional: ctx.provisional,
        ..Default::default()
    };
    let id = match key {
        Some(_) => ctx.arena.insert(frag),
        None => ctx
            .arena
            .insert_in_space(sp, info.deps, info.hints, info.epoch, frag),
    };
    if rec_obs {
        cold.set_last_serial(my_serial);
        if can_bookmark {
            cold.record_bookmark(node, id, my_serial);
        }
    }
    Some(id)
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn solve_abs_only_block(
    node: NodeKey,
    s: &BoxStyle,
    sp: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    deps: &SubtreeDeps,
    hints: SubtreeHints,
    epoch: Epoch,
    kids: &[NodeKey],
    abs_kids: usize,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<FragmentId> {
    if depth >= MAX_BLOCK_INLINE_DEPTH {
        return None;
    }
    let tree = ctx.tree;
    let separate = tree.parent(node).is_none() || sp.new_formatting_context || super::separate(s);
    if !separate {
        return None;
    }
    let calc = tree.calc_table();
    let metrics = Metrics::new(s, sp, calc).ok()?;
    let width = metrics.size[0]?;
    if metrics.grows[0] {
        return None;
    }
    let height = metrics.size[1].unwrap_or_else(|| metrics.clamp(1, metrics.edges[1]));
    let may_self_collapse = !sp.new_formatting_context
        && metrics.size[1].is_none()
        && metrics.min[1] == Z
        && metrics.edges[1] == Z;
    if may_self_collapse {
        return None;
    }
    let size = LayoutSize { width, height };
    let cb = LayoutRect {
        x: s.border.left,
        y: s.border.top,
        width: width - s.border.left - s.border.right,
        height: height - s.border.top - s.border.bottom,
    };
    let basis = [Some(cb.width), Some(cb.height)];
    let inset_basis = [
        Some(cb.height),
        Some(cb.width),
        Some(cb.height),
        Some(cb.width),
    ];
    let prev = cold.prev;
    let rec_obs = cold.recording_obs();
    let obs_mark = cold.obs_mark();
    let prev_keep_serial = if rec_obs {
        prev.and_then(|pf| {
            let norm = sp.normalize_for(deps, hints);
            let ok = ctx.arena.with(pf, |f| {
                f.node == node
                    && f.children.len() == abs_kids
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
    let mut patching_list = false;
    let mut placed = if let Some(list) = prev.and_then(|pf| {
        ctx.arena.with(pf, |f| {
            (f.node == node && f.children.len() == abs_kids).then(|| f.children.clone())
        })
    }) {
        patching_list = true;
        list
    } else {
        ChildList::with_hint(abs_kids)
    };
    let mut overflow = LayoutRect {
        x: Z,
        y: Z,
        width,
        height,
    };
    let mut abs_idx = 0usize;

    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None {
            continue;
        }
        if cs.position != Position::Absolute
            || cinfo.children.is_empty()
            || cinfo.has_leaf
            || cinfo.has_text
            || cs.writing != Writing::default()
            || cs.aspect_ratio.is_some()
            || cs.columns.is_some()
            || cs.margin.iter().any(|m| *m == LengthValue::Auto)
            || cinfo.deps.nan_lengths != 0
            || !matches!(
                cs.display,
                Display::Block
                    | Display::Flex
                    | Display::Grid
                    | Display::GridLanes
                    | Display::Inline
            )
            || !matches!(
                cs.overflow[0],
                Overflow::Visible | Overflow::Clip | Overflow::Hidden
            )
            || !matches!(
                cs.overflow[1],
                Overflow::Visible | Overflow::Clip | Overflow::Hidden
            )
            || cs.gutter_extent(0) != Z
            || cs.gutter_extent(1) != Z
        {
            cold.truncate_obs(obs_mark);
            return None;
        }
        let slot = abs_idx;
        abs_idx += 1;
        let insets = match resolve_lengths(cs.inset, inset_basis, calc) {
            Ok(v) => v,
            Err(_) => {
                cold.truncate_obs(obs_mark);
                return None;
            }
        };
        if (insets[3].is_none() && insets[1].is_none())
            || (insets[0].is_none() && insets[2].is_none())
        {
            cold.truncate_obs(obs_mark);
            return None;
        }
        let Ok(margin) = sides(cs.margin, basis[0], calc) else {
            cold.truncate_obs(obs_mark);
            return None;
        };
        let Ok(pad) = sides(cs.padding, basis[0], calc) else {
            cold.truncate_obs(obs_mark);
            return None;
        };
        let edges = [
            pad.left + pad.right + cs.border.left + cs.border.right,
            pad.top + pad.bottom + cs.border.top + cs.border.bottom,
        ];
        let mut child_space = ConstraintSpace {
            available: [
                Available::Definite(cb.width),
                Available::Definite(cb.height),
            ],
            percent_basis: basis,
            new_formatting_context: true,
            env: sp.env,
            writing: Writing::default(),
            ..Default::default()
        };
        let mut has_w = cs.size[0] != LengthValue::Auto;
        if let (LengthValue::Auto, Some(lo), Some(hi)) = (cs.size[0], insets[3], insets[1]) {
            let fill = (cb.width - lo - hi - margin.left - margin.right).max(Z);
            let Ok(min_opt) = resolve_length(cs.min_size[0], basis[0], calc) else {
                cold.truncate_obs(obs_mark);
                return None;
            };
            let Ok(max_opt) = resolve_length(cs.max_size[0], basis[0], calc) else {
                cold.truncate_obs(obs_mark);
                return None;
            };
            let min = min_opt.map_or(edges[0], |v| cs.specified_border_size(v, 0, edges[0]));
            let max = max_opt.map_or(U::MAX, |v| cs.specified_border_size(v, 0, edges[0]));
            child_space.available[0] = Available::Definite(fill);
            child_space.fixed[0] = Some((fill.min(max).max(min), Definite(true)));
            has_w = true;
        }
        if !has_w {
            cold.truncate_obs(obs_mark);
            return None;
        }
        if let (LengthValue::Auto, Some(lo), Some(hi)) = (cs.size[1], insets[0], insets[2]) {
            let fill = (cb.height - lo - hi - margin.top - margin.bottom).max(Z);
            let Ok(min_opt) = resolve_length(cs.min_size[1], basis[1], calc) else {
                cold.truncate_obs(obs_mark);
                return None;
            };
            let Ok(max_opt) = resolve_length(cs.max_size[1], basis[1], calc) else {
                cold.truncate_obs(obs_mark);
                return None;
            };
            let min = min_opt.map_or(edges[1], |v| cs.specified_border_size(v, 1, edges[1]));
            let max = max_opt.map_or(U::MAX, |v| cs.specified_border_size(v, 1, edges[1]));
            child_space.available[1] = Available::Definite(fill);
            child_space.fixed[1] = Some((fill.min(max).max(min), Definite(true)));
        }
        let solver = child_solver_for(cs);
        let reused_prev = if cold.has_patched(ch) {
            None
        } else {
            prev.and_then(|pf| {
                ctx.arena.reuse_child_if_matches(
                    pf,
                    slot,
                    ch,
                    cinfo.epoch,
                    &child_space,
                    cinfo.deps,
                    cinfo.hints,
                )
            })
        };
        let reused = reused_prev.or_else(|| {
            cold.lookup_cached(
                ctx.arena,
                ch,
                solver,
                &child_space,
                cinfo.deps,
                cinfo.hints,
                cinfo.epoch,
            )
        });
        let (cid, child_run) = if let Some(id) = reused {
            (id, None)
        } else {
            let child_prev = prev
                .and_then(|pf| ctx.arena.prev_child_at(pf, slot, ch))
                .map(|(id, _)| id);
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
            let qk = QuestionKind::Layout(child_space);
            match cold.try_answer(solver, &qk, &child_ctx, child_prev, budget) {
                Some(Ok(FrameAnswer::Layout(id))) => {
                    (id, rec_obs.then(|| cold.last_serial()).filter(|&s| s != 0))
                }
                _ => {
                    cold.truncate_obs(obs_mark);
                    return None;
                }
            }
        };
        let (f_size, f_ov, oof_empty, child_space_id) = ctx.arena.with(cid, |f| {
            (
                f.size,
                f.overflow_for_parent(cs),
                f.out_of_flow.is_empty(),
                f.key.0,
            )
        });
        if !oof_empty {
            ctx.arena.release(cid);
            cold.truncate_obs(obs_mark);
            return None;
        }
        let x = match (insets[3], insets[1]) {
            (Some(lo), _) => cb.x + lo + margin.left,
            (None, Some(hi)) => cb.x + cb.width - hi - f_size.width - margin.right,
            (None, None) => {
                ctx.arena.release(cid);
                cold.truncate_obs(obs_mark);
                return None;
            }
        };
        let y = match (insets[0], insets[2]) {
            (Some(lo), _) => cb.y + lo + margin.top,
            (None, Some(hi)) => cb.y + cb.height - hi - f_size.height - margin.bottom,
            (None, None) => {
                ctx.arena.release(cid);
                cold.truncate_obs(obs_mark);
                return None;
            }
        };
        let offset = LayoutPoint { x, y };
        if rec_obs && (prev_keep_serial.is_none() || reused_prev.is_none()) {
            cold.record_obs(ColdObs {
                parent: node,
                parent_solver: Solver::Block,
                parent_run: my_serial,
                child: ch,
                child_solver: solver,
                child_run,
                fragment: cid,
                space: child_space_id,
                ineligible: false,
                measure_unconstrained_block: false,
                intrinsic_sizes: None,
            });
        }
        include_overflow(&mut overflow, f_ov, offset);
        let item = PlacedChild {
            offset,
            fragment: cid,
        };
        if patching_list {
            if placed.get(slot) != Some(&item) {
                placed.replace(ctx.arena, slot, item);
            }
            ctx.arena.release(cid);
        } else {
            placed.push_retained(ctx.arena, item);
        }
    }

    budget.charge((abs_kids as u32).saturating_mul(3).saturating_add(3));
    #[cfg(debug_assertions)]
    {
        budget.layout_work.child_questions += abs_kids as u32;
    }
    let proof = if metrics.size[1].is_some_and(|h| h == height) && metrics.definite[1] {
        HeightProof::Definite
    } else {
        HeightProof::Measured
    };
    let frag = Fragment {
        node,
        key: key.unwrap_or((SpaceId::default(), Epoch::default())),
        size,
        children: placed,
        padding: metrics.padding,
        border: s.border,
        overflow,
        bfc_block_offset: Some(sp.bfc_offset.map_or(sum(sp.margin_strut), |p| p.y)),
        proof,
        provisional: ctx.provisional,
        ..Default::default()
    };
    let id = match key {
        Some(_) => ctx.arena.insert(frag),
        None => ctx.arena.insert_in_space(sp, deps, hints, epoch, frag),
    };
    if rec_obs {
        cold.set_last_serial(my_serial);
    }
    Some(id)
}

#[allow(clippy::too_many_arguments)]
fn solve_simple_child(
    ch: NodeKey,
    cinfo: &NodeInfo<'_>,
    child_space: &ConstraintSpace,
    basis: [Option<U>; 2],
    child_bfc: bool,
    child_prev: Option<FragmentId>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<(
    FragmentId,
    LayoutSize,
    LayoutRect,
    Baselines,
    bool,
    MarginStrut,
    Option<U>,
    Option<u64>,
)> {
    let tree = ctx.tree;
    let calc = tree.calc_table();
    let cs = cinfo.style;
    let is_leaf = cinfo.has_leaf;
    let has_kids = !cinfo.children.is_empty();
    if has_kids {
        let cid = match cs.display {
            Display::Block => {
                if cold.is_declined(ch) {
                    return None;
                }
                let saved = core::mem::replace(&mut cold.prev, child_prev);
                let res = try_answer_cold_block_inner(
                    ch,
                    child_space,
                    None,
                    ctx,
                    cold,
                    budget,
                    depth + 1,
                );
                cold.prev = saved;
                let transient = cold.take_transient_decline();
                if res.is_none()
                    && !transient
                    && depth + 1 < MAX_BLOCK_INLINE_DEPTH
                    && child_space.available[0] != Available::MinContent
                    && child_space.available[1] != Available::MinContent
                {
                    cold.mark_declined(ch);
                }
                if transient {
                    cold.mark_transient_decline();
                }
                res?
            }
            Display::Flex | Display::Grid | Display::GridLanes => {
                let solver = if cs.display == Display::Flex {
                    Solver::Flex
                } else {
                    Solver::Grid
                };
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
                let qk = QuestionKind::Layout(child_space.clone());
                match cold.try_answer(solver, &qk, &child_ctx, child_prev, budget)? {
                    Ok(FrameAnswer::Layout(id)) => id,
                    _ => return None,
                }
            }
            _ => return None,
        };
        let (sz, ov, bl, sc, es, bo, oof_empty) = ctx.arena.with(cid, |f| {
            (
                f.size,
                f.overflow_for_parent(cs),
                f.baselines,
                f.self_collapsing,
                f.end_margin_strut,
                f.bfc_block_offset,
                f.out_of_flow.is_empty(),
            )
        });
        if !oof_empty {
            ctx.arena.release(cid);
            return None;
        }
        let crun = cold
            .recording_obs()
            .then(|| cold.last_serial())
            .filter(|&s| s != 0);
        Some((cid, sz, ov, bl, sc, es, bo, crun))
    } else if is_leaf {
        let cpad = sides(cs.padding, basis[0], calc).ok()?;
        let cborder = cs.padding_edge_inset();
        let cedges = [
            cpad.left + cpad.right + cborder.left + cborder.right,
            cpad.top + cpad.bottom + cborder.top + cborder.bottom,
        ];
        let mut cmin = [Z; 2];
        let mut cmax = [U::MAX; 2];
        let mut cspec = [None; 2];
        for a in 0..2 {
            let to_content = |v: U| match cs.box_sizing {
                BoxSizing::ContentBox => v.max(Z),
                BoxSizing::BorderBox => (v - cedges[a]).max(Z),
            };
            if cs.min_size[a] != LengthValue::Auto && !cs.min_size[a].is_zero_px() {
                if let Some(v) = resolve_length(cs.min_size[a], basis[a], calc).ok()? {
                    cmin[a] = to_content(v);
                }
            }
            if cs.max_size[a] != LengthValue::Auto {
                if let Some(v) = resolve_length(cs.max_size[a], basis[a], calc).ok()? {
                    cmax[a] = to_content(v);
                }
            }
            if cs.size[a] != LengthValue::Auto {
                if let Some(v) = resolve_length(cs.size[a], basis[a], calc).ok()? {
                    cspec[a] = Some(to_content(v));
                }
            }
        }
        let cclamp = |a: usize, v: U| v.min(cmax[a]).max(cmin[a]);
        let known_w = child_space.fixed[0]
            .map(|(v, _)| cclamp(0, (v - cedges[0]).max(Z)))
            .or_else(|| cspec[0].map(|v| cclamp(0, v)));
        let known_h = cspec[1].map(|v| cclamp(1, v));
        let src = tree.leaf_source(ch).flatten()?;
        let (w_c, h_c, bl) = if let Some(kw) = known_w {
            let (_, _, nat_h, bl) = measure_leaf_cached(
                tree,
                ch,
                src.as_ref(),
                child_space.env,
                [Some(kw), known_h],
                cold.leaf_memos,
            )?;
            let h_c = known_h.unwrap_or_else(|| cclamp(1, nat_h));
            let bl = if known_h.is_none() && h_c != nat_h {
                measure_leaf_cached(
                    tree,
                    ch,
                    src.as_ref(),
                    child_space.env,
                    [Some(kw), Some(h_c)],
                    cold.leaf_memos,
                )?
                .3
            } else {
                bl
            };
            (kw, h_c, bl)
        } else {
            let (_, max_w, nat_h, bl) = measure_leaf_cached(
                tree,
                ch,
                src.as_ref(),
                child_space.env,
                [None, known_h],
                cold.leaf_memos,
            )?;
            let w_c = cclamp(0, max_w);
            let (h_c, bl) = if w_c != max_w {
                let (_, _, h2, bl2) = measure_leaf_cached(
                    tree,
                    ch,
                    src.as_ref(),
                    child_space.env,
                    [Some(w_c), known_h],
                    cold.leaf_memos,
                )?;
                let h_c = known_h.unwrap_or_else(|| cclamp(1, h2));
                let bl = if known_h.is_none() && h_c != h2 {
                    measure_leaf_cached(
                        tree,
                        ch,
                        src.as_ref(),
                        child_space.env,
                        [Some(w_c), Some(h_c)],
                        cold.leaf_memos,
                    )?
                    .3
                } else {
                    bl2
                };
                (h_c, bl)
            } else {
                let h_c = known_h.unwrap_or_else(|| cclamp(1, nat_h));
                let bl = if known_h.is_none() && h_c != nat_h {
                    measure_leaf_cached(
                        tree,
                        ch,
                        src.as_ref(),
                        child_space.env,
                        [Some(w_c), Some(h_c)],
                        cold.leaf_memos,
                    )?
                    .3
                } else {
                    bl
                };
                (h_c, bl)
            };
            (w_c, h_c, bl)
        };
        let size = LayoutSize {
            width: w_c + cedges[0],
            height: h_c + cedges[1],
        };
        let child_bl = bl.map(|b| b + cpad.top + cborder.top);
        let bls = Baselines {
            first: child_bl,
            last: child_bl,
        };
        let cproof = if known_h.is_some() {
            HeightProof::Definite
        } else {
            HeightProof::Measured
        };
        let cid = ctx.arena.insert_leaf_in_space(
            child_space,
            cinfo.deps,
            cinfo.hints,
            cinfo.epoch,
            ch,
            size,
            cpad,
            cs.border,
            bls,
            None,
            cproof,
        );
        let ov = LayoutRect {
            width: size.width,
            height: size.height,
            ..Default::default()
        };
        let crun = cold.recording_obs().then(|| cold.alloc_serial());
        Some((
            cid,
            size,
            ov,
            bls,
            false,
            MarginStrut::default(),
            None,
            crun,
        ))
    } else {
        let cm = Metrics::new(cs, child_space, calc).ok()?;
        let cw = cm.used(0, Z);
        let ch_h = cm.used(1, Z);
        let size = LayoutSize {
            width: cw,
            height: ch_h,
        };
        let cproof = if cm.size[1].is_some_and(|h| h == ch_h) && cm.definite[1] {
            HeightProof::Definite
        } else {
            HeightProof::Measured
        };
        let self_collapsing = !child_bfc && cm.empty();
        let bfc_off = Some(
            child_space
                .bfc_offset
                .map_or(sum(child_space.margin_strut), |p| p.y),
        );
        let end_strut = if self_collapsing {
            child_space.margin_strut
        } else {
            MarginStrut::default()
        };
        let ov = LayoutRect {
            width: cw,
            height: ch_h,
            ..Default::default()
        };
        let cid = ctx.arena.insert_in_space(
            child_space,
            cinfo.deps,
            cinfo.hints,
            cinfo.epoch,
            Fragment {
                node: ch,
                key: (SpaceId::default(), Epoch::default()),
                size,
                padding: cm.padding,
                border: cs.border,
                overflow: ov,
                bfc_block_offset: bfc_off,
                self_collapsing,
                end_margin_strut: end_strut,
                proof: cproof,
                provisional: ctx.provisional,
                ..Default::default()
            },
        );
        let crun = cold.recording_obs().then(|| cold.alloc_serial());
        Some((
            cid,
            size,
            ov,
            Baselines::default(),
            self_collapsing,
            end_strut,
            bfc_off,
            crun,
        ))
    }
}
