//! Helper environment for `try_patch_prev_grid`: eligibility, offset recovery,
//! natural row-height probing, item finalization, and `ColdObs` recording.
use super::{layout_container, ItemSolvers};
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::simple_inline::support::solve_childless_item;
use crate::tracks::{unit, Breadth, Track};
use exact_layout::*;

#[derive(Clone, Copy)]
pub(super) struct ItemCell {
    pub(super) row_start: usize,
    pub(super) row_end: usize,
    pub(super) col_start: usize,
    pub(super) col_end: usize,
}

#[inline]
pub(super) fn rect_fits_in_box(ov: LayoutRect, off: LayoutPoint, size: LayoutSize) -> bool {
    i64::from(off.x.raw()) + i64::from(ov.x.raw()) >= 0
        && i64::from(off.y.raw()) + i64::from(ov.y.raw()) >= 0
        && i64::from(off.x.raw()) + i64::from(ov.x.raw()) + i64::from(ov.width.raw())
            <= i64::from(size.width.raw())
        && i64::from(off.y.raw()) + i64::from(ov.y.raw()) + i64::from(ov.height.raw())
            <= i64::from(size.height.raw())
}

/// When normalization drops the area basis, undo the margin subtraction
/// only if the offer or a stretched border box still determines the area.
/// Row recovery already knows the column width for percentage edges.
pub(super) fn recover_extent(
    tree: &dyn LayoutTree,
    parent: &BoxStyle,
    calc: &CalcTable,
    node: NodeKey,
    space: &ConstraintSpace,
    axis: usize,
    column: Option<LayoutUnit>,
) -> Option<LayoutUnit> {
    if let Some(size) = space.percent_basis[axis] {
        return Some(size);
    }
    let style = tree.style(node);
    let margin = |side: usize| {
        let length = style.margin[side];
        if length == LengthValue::Auto || column.is_none() && length.reads_basis(calc) {
            return None;
        }
        Some(
            resolve_length(length, column, calc)
                .ok()?
                .unwrap_or_default(),
        )
    };
    let [start, end] = [[3, 1], [0, 2]][axis];
    let (before, after) = (margin(start)?, margin(end)?);
    if let Available::Definite(offer) = space.available[axis] {
        if offer > LayoutUnit::ZERO || (before == LayoutUnit::ZERO && after == LayoutUnit::ZERO) {
            return Some(offer + before + after);
        }
    }
    let (fixed, _) = space.fixed[axis]?;
    let align = item_alignment(parent, style, axis).0;
    let stretched = (align == AlignSelf::Stretch
        || (align == AlignSelf::Normal && style.aspect_ratio.is_none()))
        && !style.leaf_sizing.is_replaced()
        && style.size[axis] == LengthValue::Auto
        && (style.min_size[axis] == LengthValue::Auto || style.min_size[axis].is_zero_px())
        && style.max_size[axis] == LengthValue::Auto
        && (column.is_some() || !style.padding.iter().any(|p| p.reads_basis(calc)));
    if !stretched || fixed <= box_edges(style, column, calc).ok()?[axis] {
        return None;
    }
    Some(fixed + before + after)
}

pub(super) struct PatchEnv<'a, 'b> {
    pub(super) ctx: &'a StepContext<'b>,
    pub(super) s: &'a BoxStyle,
    pub(super) geom: &'a BoxGeometry,
    pub(super) cols: &'a [Track],
    pub(super) calc: &'a CalcTable,
    pub(super) pf: FragmentId,
    pub(super) solvers: ItemSolvers,
    pub(super) rec_obs: bool,
}

impl<'a, 'b> PatchEnv<'a, 'b> {
    #[inline]
    pub(super) fn col_area_x(&self, c0: usize, c1: usize) -> (i64, LayoutUnit) {
        let cx = self.cols[c0].start;
        let last = &self.cols[c1 - 1];
        let cw = unit(last.start - cx + i64::from(last.base.raw()));
        (cx + i64::from(self.geom.start[0].raw()), cw)
    }

    pub(super) fn item_eligible(&self, ch: NodeKey, cinfo: &NodeInfo<'_>) -> Option<(bool, bool)> {
        self.solvers
            .eligible(self.ctx.tree, self.s, self.calc, ch, cinfo)
    }

    pub(super) fn expected_offset(
        &self,
        cs: &BoxStyle,
        is_leaf: bool,
        area: [(i64, LayoutUnit); 2],
        sz: LayoutSize,
    ) -> Option<(LayoutPoint, i64)> {
        let fgeo =
            ItemGeometry::new((self.geom, self.s), (cs, is_leaf), area, false, self.calc).ok()?;
        let ox = fgeo.offset(0, sz.width);
        let oy = fgeo.offset(1, sz.height);
        let mut offset = LayoutPoint {
            x: unit(ox),
            y: unit(oy),
        };
        if cs.position == Position::Relative && cs.inset != [LengthValue::Auto; 4] {
            let delta =
                relative_offset(cs.inset, fgeo.size.map(Some), Writing::default(), self.calc)
                    .ok()?;
            offset.x = offset.x + delta.x;
            offset.y = offset.y + delta.y;
        }
        Some((offset, oy))
    }

    pub(super) fn recover_col_w(&self, ch: NodeKey, sp: &ConstraintSpace) -> Option<LayoutUnit> {
        recover_extent(self.ctx.tree, self.s, self.calc, ch, sp, 0, None)
    }

    pub(super) fn recover_row_h(
        &self,
        ch: NodeKey,
        sp: &ConstraintSpace,
        col_w: LayoutUnit,
    ) -> Option<LayoutUnit> {
        recover_extent(self.ctx.tree, self.s, self.calc, ch, sp, 1, Some(col_w))
    }

    pub(super) fn recover_row_y(
        &self,
        cs: &BoxStyle,
        is_leaf: bool,
        col_w: LayoutUnit,
        row_h: LayoutUnit,
        old_p: PlacedChild,
        old_sz: LayoutSize,
    ) -> Option<i64> {
        let (zero_off, _) = self.expected_offset(cs, is_leaf, [(0, col_w), (0, row_h)], old_sz)?;
        Some(i64::from(old_p.offset.y.raw()) - i64::from(zero_off.y.raw()))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn measure_natural_height(
        &self,
        ch: NodeKey,
        cinfo: &NodeInfo<'_>,
        has_kids: bool,
        is_leaf: bool,
        area_x: i64,
        col_w: LayoutUnit,
        old_frag: FragmentId,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<(LayoutUnit, Option<(FragmentId, ConstraintSpace, u64)>)> {
        let cs = cinfo.style;
        if !self.geom.natural_height_suffices(cs, self.calc) {
            return None;
        }
        let mut mgeo = ItemGeometry::new(
            (self.geom, self.s),
            (cs, is_leaf),
            [(area_x, col_w), (0, LayoutUnit::ZERO)],
            true,
            self.calc,
        )
        .ok()?;
        let mb = mgeo.margin[1][0].unwrap_or_default() + mgeo.margin[1][1].unwrap_or_default();
        if has_kids {
            if mgeo.fit_inline {
                return None;
            }
            let (cid, crun, _) = layout_container(
                self.ctx,
                (ch, cinfo),
                &mgeo.space,
                None,
                Some(old_frag),
                cold,
                budget,
            )?;
            let (h, oof_empty) = self
                .ctx
                .arena
                .with(cid, |f| (f.size.height, f.out_of_flow.is_empty()));
            if !oof_empty {
                self.ctx.arena.release(cid);
                return None;
            }
            Some((h + mb, Some((cid, mgeo.space, crun))))
        } else {
            let (_, h, _, _, _) =
                solve_childless_item(self.ctx.tree, ch, cs, &mut mgeo, is_leaf, cold.leaf_memos)?;
            Some((h + mb, None))
        }
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(super) fn finalize_item(
        &self,
        idx: usize,
        ch: NodeKey,
        cinfo: &NodeInfo<'_>,
        has_kids: bool,
        is_leaf: bool,
        area: [(i64, LayoutUnit); 2],
        old_frag: FragmentId,
        prebuilt: Option<(FragmentId, ConstraintSpace, u64)>,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<(
        FragmentId,
        LayoutSize,
        LayoutRect,
        Baselines,
        LayoutPoint,
        u64,
        bool,
    )> {
        let cs = cinfo.style;
        let mut fgeo =
            ItemGeometry::new((self.geom, self.s), (cs, is_leaf), area, false, self.calc).ok()?;
        let arena = self.ctx.arena;
        let (cid, f_size, f_ov, f_bls, child_run, reused_prev) = if has_kids {
            if fgeo.fit_inline {
                if let Some((pid, _, _)) = prebuilt {
                    arena.release(pid);
                }
                return None;
            }
            let mut reused_pb = None;
            if let Some((pid, pspace, prun)) = prebuilt {
                let p_h = arena.with(pid, |f| f.size.height);
                let ok = row_basis_independent(cinfo.deps)
                    && pspace.percent_basis[0] == fgeo.space.percent_basis[0]
                    && pspace.available[0] == fgeo.space.available[0]
                    && pspace.fixed[0] == fgeo.space.fixed[0]
                    && (fgeo.space.fixed[1].is_none()
                        || (natural_grid_item(self.ctx.tree, ch, cs)
                            && fgeo.space.fixed[1].is_some_and(|(th, d)| d.0 && th == p_h)));
                if ok {
                    reused_pb = Some((pid, prun));
                } else {
                    arena.release(pid);
                }
            }
            let (cid, crun, reused_p) = if let Some((pid, prun)) = reused_pb {
                (pid, prun, false)
            } else {
                layout_container(
                    self.ctx,
                    (ch, cinfo),
                    &fgeo.space,
                    Some((self.pf, idx)),
                    Some(old_frag),
                    cold,
                    budget,
                )?
            };
            let (sz, ov, bl, pr, oof_empty) = arena.with(cid, |f| {
                (
                    f.size,
                    f.overflow_for_parent(cs),
                    f.baselines,
                    f.proof,
                    f.out_of_flow.is_empty(),
                )
            });
            if !oof_empty || pr == HeightProof::Unproved {
                arena.release(cid);
                return None;
            }
            (cid, sz, ov, bl, crun, reused_p)
        } else {
            if let Some((pid, _, _)) = prebuilt {
                arena.release(pid);
            }
            let (w, h, pad, bl, pr) =
                solve_childless_item(self.ctx.tree, ch, cs, &mut fgeo, is_leaf, cold.leaf_memos)?;
            if pr == HeightProof::Unproved {
                return None;
            }
            let bls = Baselines {
                first: bl,
                last: bl,
            };
            let sz = LayoutSize {
                width: w,
                height: h,
            };
            let reused = if cold.has_patched(ch) {
                None
            } else {
                arena.reuse_child_if_matches(
                    self.pf,
                    idx,
                    ch,
                    cinfo.epoch,
                    &fgeo.space,
                    cinfo.deps,
                    cinfo.hints,
                )
            };
            let (cid, crun, reused_p) = if let Some(id) = reused {
                (id, 0, true)
            } else {
                let crun = if self.rec_obs { cold.alloc_serial() } else { 0 };
                let id = arena.insert_leaf_in_space(
                    &fgeo.space,
                    cinfo.deps,
                    cinfo.hints,
                    cinfo.epoch,
                    ch,
                    sz,
                    pad,
                    cs.border,
                    bls,
                    (!is_leaf && cs.display == Display::Block).then_some(LayoutUnit::ZERO),
                    pr,
                );
                (id, crun, false)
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
                crun,
                reused_p,
            )
        };

        let ox = fgeo.offset(0, f_size.width);
        let oy = fgeo.offset(1, f_size.height);
        let mut offset = LayoutPoint {
            x: unit(ox),
            y: unit(oy),
        };
        if cs.position == Position::Relative && cs.inset != [LengthValue::Auto; 4] {
            let Ok(delta) =
                relative_offset(cs.inset, fgeo.size.map(Some), Writing::default(), self.calc)
            else {
                arena.release(cid);
                return None;
            };
            offset.x = offset.x + delta.x;
            offset.y = offset.y + delta.y;
        }
        Some((cid, f_size, f_ov, f_bls, offset, child_run, reused_prev))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_child_obs(
        &self,
        cold: &mut ColdContext<'_>,
        prev_serial: Option<u64>,
        ch: NodeKey,
        display: Display,
        cell: ItemCell,
        row_auto: bool,
        cid: FragmentId,
        child_run: u64,
        reused_prev: bool,
    ) {
        if let Some(pser) = prev_serial {
            if !reused_prev {
                let sp_id = self.ctx.arena.with(cid, |f| f.key.0);
                let final_sp = self.ctx.arena.space(sp_id);
                let col_auto = (cell.col_start..cell.col_end).any(|c| {
                    self.cols[c].min == Breadth::Auto || self.cols[c].max == Breadth::Auto
                });
                let ineligible = (col_auto && final_sp.fixed[0].is_some())
                    || (row_auto && final_sp.fixed[1].is_some());
                cold.record_obs(ColdObs {
                    parent: self.ctx.node,
                    parent_solver: Solver::Grid,
                    parent_run: pser,
                    child: ch,
                    child_solver: display.child_solver(),
                    child_run: (child_run != 0).then_some(child_run),
                    fragment: cid,
                    space: sp_id,
                    ineligible,
                    measure_unconstrained_block: false,
                    intrinsic_sizes: None,
                });
            }
        }
    }
}
