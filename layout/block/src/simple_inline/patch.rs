//! Chunk-shared single-range incremental patch for plain horizontal block containers
//! in cold-inline mode, with the 4-condition margin-strut early stop.
use super::{simple_child_ok, solve_simple_child};
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn try_patch_prev_block(
    node: NodeKey,
    s: &BoxStyle,
    sp: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    info: &NodeInfo<'_>,
    kids: &[NodeKey],
    pf: FragmentId,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
    allow_flex: bool,
    allow_grid: bool,
    allow_leaf: bool,
) -> Option<FragmentId> {
    let obs_mark = cold.obs_mark();
    let res = try_patch_prev_block_inner(
        node, s, sp, key, info, kids, pf, ctx, cold, budget, depth, allow_flex, allow_grid,
        allow_leaf,
    );
    if res.is_none() {
        cold.truncate_obs(obs_mark);
    }
    res
}

#[allow(clippy::too_many_arguments)]
fn try_patch_prev_block_inner(
    node: NodeKey,
    s: &BoxStyle,
    sp: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    info: &NodeInfo<'_>,
    kids: &[NodeKey],
    pf: FragmentId,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
    allow_flex: bool,
    allow_grid: bool,
    allow_leaf: bool,
) -> Option<FragmentId> {
    let tree = ctx.tree;
    let calc = tree.calc_table();
    let metrics = Metrics::new(s, sp, calc).ok()?;
    let separate = tree.parent(node).is_none() || sp.new_formatting_context || crate::separate(s);
    // A patch can skip the entire prefix, but baseline collection reads
    // it. A leading legend belongs to the border, outside that scan.
    if !crate::resume::container(&metrics, s, sp, separate)
        || !crate::resume::child_style_ok(tree.style(*kids.first()?))
    {
        return None;
    }
    let inner_w = metrics.inner(0)?;
    let target_w = metrics.used(0, Z);
    let norm = sp.normalize_for(info.deps, info.hints);
    let (prev_ok, mut list) = ctx.arena.with(pf, |f| {
        let ok = f.node == node
            && info.style_epoch <= f.key.1
            && f.children.len() == kids.len()
            && f.padding == metrics.padding
            && f.border == s.border
            && f.size.width == target_w
            && f.proof == HeightProof::Measured
            && f.provisional == ctx.provisional
            && f.out_of_flow.is_empty()
            && f.overflow
                == LayoutRect {
                    width: f.size.width,
                    height: f.size.height,
                    ..Default::default()
                };
        (
            ok.then_some(f.key.0),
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
    let mut first_dirty: Option<usize> = None;
    let mut last_dirty = 0usize;
    for (i, &ch) in kids.iter().enumerate() {
        let p = list.get(i)?;
        let clean = !cold.has_patched(ch)
            && ctx
                .arena
                .with(p.fragment, |f| f.node == ch && f.key.1 == tree.epoch(ch));
        if !clean {
            if first_dirty.is_none() {
                first_dirty = Some(i);
            }
            last_dirty = i;
            if last_dirty - first_dirty.unwrap() >= 16 {
                return None;
            }
        }
    }
    let first = first_dirty?;
    let needed = ((kids.len() - first).min(32) as u32)
        .saturating_mul(3)
        .saturating_add(4);
    if budget.remaining < needed {
        return None;
    }
    let (mut cursor, mut pending) = if let Some(prev_i) = first.checked_sub(1) {
        let p = list.get(prev_i)?;
        let prev_key = kids[prev_i];
        let prev_style = tree.style(prev_key);
        if !crate::resume::child_style_ok(prev_style) {
            return None;
        }
        let prev_m = block_margins(prev_style, Some(inner_w), calc).ok()?;
        if prev_m.top < Z || prev_m.bottom < Z {
            return None;
        }
        let (prev_h, prev_end, prev_sc) = ctx.arena.with(p.fragment, |f| {
            (f.size.height, f.end_margin_strut, f.self_collapsing)
        });
        if prev_sc {
            return None;
        }
        (
            LayoutSum::ZERO.add_unit(p.offset.y).add_unit(prev_h),
            margin(prev_end, prev_m.bottom),
        )
    } else {
        (
            LayoutSum::ZERO.add_unit(metrics.start.y),
            MarginStrut::default(),
        )
    };
    let rec_obs = cold.recording_obs();
    let prev_serial = if rec_obs {
        Some(cold.prev_serial(node)?)
    } else {
        None
    };
    let basis = [Some(inner_w), None];
    let mut touched = 0u32;
    for i in first..=last_dirty {
        let ch = kids[i];
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if !crate::resume::child_style_ok(cs) {
            return None;
        }
        let m = block_margins(cs, basis[0], calc).ok()?;
        if m.top < Z || m.bottom < Z {
            return None;
        }
        let strut = margin(pending, m.top);
        let base = cursor.saturate_to_unit();
        let avail_w = (inner_w - m.left - m.right).max(Z);
        let is_leaf = cinfo.has_leaf;
        let has_kids = !cinfo.children.is_empty();
        let child_bfc = crate::separate(cs) || is_leaf;
        let mut child_space = ConstraintSpace {
            available: [Available::Definite(avail_w), Available::MaxContent],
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
            if resolve_length(cs.size[0], basis[0], calc).ok()?.is_none() {
                child_space.fixed[0] = Some((avail_w, Definite(true)));
            }
        }
        let csolver = cs.display.child_solver();
        let (child_id, child_size, child_sc, child_end, child_bfc_off, child_run) =
            if let Some(cid) = cold.lookup_cached(
                ctx.arena,
                ch,
                csolver,
                &child_space,
                cinfo.deps,
                cinfo.hints,
                cinfo.epoch,
            ) {
                let (sz, sc, es, bo, oof_empty) = ctx.arena.with(cid, |f| {
                    (
                        f.size,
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
                (cid, sz, sc, es, bo, None)
            } else {
                if !simple_child_ok(tree, ch, &cinfo, depth, allow_flex, allow_grid, allow_leaf) {
                    return None;
                }
                let child_prev = list.get(i).and_then(|p| {
                    ctx.arena
                        .with(p.fragment, |f| (f.node == ch).then_some(p.fragment))
                });
                let (cid, sz, _, _, sc, es, bo, crun) = solve_simple_child(
                    ch,
                    &cinfo,
                    &child_space,
                    child_bfc,
                    child_prev,
                    ctx,
                    cold,
                    budget,
                    depth,
                )?;
                (cid, sz, sc, es, bo, crun)
            };
        let x = metrics.start.x + m.left;
        let (placed_ok, child_space_id) = ctx.arena.with(child_id, |f| {
            (
                crate::resume::child_placed_ok(f, cs, m, x, inner_w, metrics.start.x),
                f.key.0,
            )
        });
        if child_sc || !placed_ok {
            ctx.arena.release(child_id);
            return None;
        }
        let lead = if child_bfc {
            sum(strut)
        } else {
            child_bfc_off.unwrap_or_else(|| sum(strut))
        };
        let offset_y = base + lead;
        if let Some(pser) = prev_serial {
            cold.record_obs(ColdObs {
                parent: node,
                parent_solver: Solver::Block,
                parent_run: pser,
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
        list.replace(
            ctx.arena,
            i,
            PlacedChild {
                fragment: child_id,
                offset: point(x, offset_y),
            },
        );
        ctx.arena.release(child_id);
        cursor = cursor.add_unit(offset_y - base).add_unit(child_size.height);
        pending = margin(child_end, m.bottom);
        touched += 1;
    }
    for i in (last_dirty + 1)..kids.len() {
        let ch = kids[i];
        let cs = tree.style(ch);
        if !crate::resume::child_style_ok(cs) {
            return None;
        }
        let m = block_margins(cs, basis[0], calc).ok()?;
        if m.top < Z || m.bottom < Z {
            return None;
        }
        let old = *list.get(i)?;
        let (old_space_id, old_h, old_end, old_sc, old_bfc_off, old_ok) =
            ctx.arena.with(old.fragment, |f| {
                (
                    f.key.0,
                    f.size.height,
                    f.end_margin_strut,
                    f.self_collapsing,
                    f.bfc_block_offset,
                    crate::resume::child_placed_ok(
                        f,
                        cs,
                        m,
                        old.offset.x,
                        inner_w,
                        metrics.start.x,
                    ),
                )
            });
        if old_sc || !old_ok {
            return None;
        }
        let child_bfc = crate::separate(cs) || tree.has_measured_leaf(ch);
        let strut = margin(pending, m.top);
        if !child_bfc && ctx.arena.space(old_space_id).margin_strut != strut {
            return None;
        }
        let base = cursor.saturate_to_unit();
        let lead = if child_bfc {
            sum(strut)
        } else {
            old_bfc_off.unwrap_or_else(|| sum(strut))
        };
        let offset_y = base + lead;
        if i > 0 && offset_y == old.offset.y {
            break;
        }
        if budget.remaining < 3 {
            return None;
        }
        list.replace(
            ctx.arena,
            i,
            PlacedChild {
                fragment: old.fragment,
                offset: point(metrics.start.x + m.left, offset_y),
            },
        );
        cursor = cursor.add_unit(offset_y - base).add_unit(old_h);
        pending = margin(old_end, m.bottom);
        touched += 1;
    }
    let last = *list.get(kids.len() - 1)?;
    let last_style = tree.style(kids[kids.len() - 1]);
    let last_m = block_margins(last_style, basis[0], calc).ok()?;
    let (last_h, last_end, last_sc) = ctx.arena.with(last.fragment, |f| {
        (f.size.height, f.end_margin_strut, f.self_collapsing)
    });
    if last_sc {
        return None;
    }
    let end_cursor = LayoutSum::ZERO
        .add_unit(last.offset.y)
        .add_unit(last_h)
        .add_unit(sum(margin(last_end, last_m.bottom)));
    let height = metrics.used(1, end_cursor.sub_unit(metrics.start.y).saturate_to_unit());
    let baselines = crate::resume::compute_baselines(ctx.arena, tree, kids, &list)?;
    let size = LayoutSize {
        width: target_w,
        height,
    };
    let overflow = LayoutRect {
        width: size.width,
        height: size.height,
        ..Default::default()
    };
    budget.charge(touched.saturating_mul(3).saturating_add(3));
    let frag = Fragment {
        node,
        key: key.unwrap_or((SpaceId::default(), Epoch::default())),
        size,
        children: list,
        padding: metrics.padding,
        border: s.border,
        baselines,
        overflow,
        bfc_block_offset: Some(sp.bfc_offset.map_or(sum(sp.margin_strut), |p| p.y)),
        self_collapsing: false,
        end_margin_strut: MarginStrut::default(),
        proof: HeightProof::Measured,
        provisional: ctx.provisional,
        ..Default::default()
    };
    let id = match key {
        Some(_) => ctx.arena.insert(frag),
        None => ctx
            .arena
            .insert_in_space(sp, info.deps, info.hints, info.epoch, frag),
    };
    if let Some(pser) = prev_serial {
        cold.set_last_serial(pser);
        cold.record_bookmark(node, id, pser);
    }
    Some(id)
}
