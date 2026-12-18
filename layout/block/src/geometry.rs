#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

pub(crate) type U = LayoutUnit;
pub(crate) const Z: U = U::ZERO;
#[inline]
pub fn sides(
    values: [LengthValue; 4],
    basis: Option<U>,
    calc: &CalcTable,
) -> Result<LayoutSides, UnitDiagnostic> {
    resolve_signed_edges(&values, basis, calc).map(physical_sides)
}
#[inline]
pub(crate) fn block_margins(
    style: &BoxStyle,
    basis: Option<U>,
    calc: &CalcTable,
) -> Result<LayoutSides, UnitDiagnostic> {
    resolve_margins(style, basis, calc).map(physical_sides)
}
#[inline]
pub(super) fn plain_align(a: GridAlignment) -> bool {
    matches!(
        a,
        GridAlignment::Standard(AlignSelf::Auto | AlignSelf::Normal | AlignSelf::Stretch)
    )
}

/// Placement inputs shared by cold block layout and incremental row reuse.
#[inline]
pub(super) fn plain_placement(s: &BoxStyle) -> bool {
    !s.rendered_legend
        && s.float == FloatSide::None
        && s.clear == ClearSide::None
        && s.writing == Writing::default()
        && !s.margin.contains(&LengthValue::Auto)
        && plain_align(s.grid_item.justify_self)
}

pub(crate) fn join(a: MarginStrut, b: MarginStrut) -> MarginStrut {
    MarginStrut {
        positive: a.positive.max(b.positive),
        negative: a.negative.min(b.negative),
    }
}
pub(crate) fn margin(a: MarginStrut, b: U) -> MarginStrut {
    join(
        a,
        MarginStrut {
            positive: b.max(Z),
            negative: b.min(Z),
        },
    )
}
pub(crate) fn sum(s: MarginStrut) -> U {
    s.positive + s.negative
}
pub fn positioned(s: &BoxStyle) -> bool {
    matches!(s.position, Position::Absolute | Position::Fixed)
}
/// Whether a block-level box's own style isolates its contents from outer
/// floats. The parent can also isolate it, for example as a flex item.
pub fn separate(s: &BoxStyle) -> bool {
    positioned(s)
        || s.rendered_legend
        || s.float != FloatSide::None
        // CSS Box Alignment 3 §5.1: a block container with content
        // alignment establishes an independent formatting context.
        || s.align_content != AlignContent::Normal
        || matches!(
            s.display,
            Display::FlowRoot
                | Display::Flex
                | Display::InlineFlex
                | Display::Grid
                | Display::InlineGrid
                | Display::GridLanes
                | Display::InlineGridLanes
                | Display::InlineBlock
                | Display::Table
                | Display::TableCell
        )
        || s.is_scroll_container()
        || s.establishes_columns()
}
pub fn solver(s: &BoxStyle) -> Solver {
    s.display.child_solver()
}
pub fn is_inline(s: &BoxStyle) -> bool {
    !positioned(s)
        && s.float == FloatSide::None
        && !(s.display == Display::Inline && s.clear != ClearSide::None)
        && matches!(
            s.display,
            Display::Inline
                | Display::InlineBlock
                | Display::InlineGrid
                | Display::InlineGridLanes
                | Display::InlineFlex
        )
}
pub(crate) fn point(x: U, y: U) -> LayoutPoint {
    LayoutPoint { x, y }
}
pub(crate) fn translate(p: LayoutPoint, d: LayoutPoint) -> LayoutPoint {
    point(p.x + d.x, p.y + d.y)
}
#[inline]
pub(crate) fn extend_overflow(acc: &mut LayoutRect, r: LayoutRect, offset: LayoutPoint) {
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

pub(crate) fn left(side: FloatSide, dir: Direction) -> bool {
    matches!(
        (side, dir),
        (FloatSide::Left, _)
            | (FloatSide::InlineStart, Direction::Ltr)
            | (FloatSide::InlineEnd, Direction::Rtl)
    )
}
pub(crate) fn clears(clear: ClearSide, on_left: bool, dir: Direction) -> bool {
    match clear {
        ClearSide::None => false,
        ClearSide::Both => true,
        ClearSide::Left => on_left,
        ClearSide::Right => !on_left,
        ClearSide::InlineStart => on_left == (dir == Direction::Ltr),
        ClearSide::InlineEnd => on_left == (dir == Direction::Rtl),
    }
}
#[derive(Default)]
pub struct Metrics {
    pub padding: LayoutSides,
    pub start: LayoutPoint,
    pub edges: [U; 2],
    pub size: [Option<U>; 2],
    pub definite: [bool; 2],
    pub min: [U; 2],
    max: [U; 2],
    /// An axis whose size the ratio derived and whose automatic minimum is
    /// the content (css-sizing-4 §5.2): it grows to taller or wider content.
    pub grows: [bool; 2],
    content_limits: ContentBlockLimits,
}
impl Metrics {
    /// The border-box block bounds resolved in this layout offer.
    pub(crate) fn block_bounds(&self) -> [U; 2] {
        [self.min[1], self.max[1]]
    }
    /// HTML §15.3.12. The legend extends the block-start edge. Even a
    /// stretched fieldset must fit that edge, and only the remaining room
    /// supplies a percentage basis for the content.
    pub(super) fn reserve_legend(&mut self, border: U, legend: U) -> (U, U) {
        let inset = U::from_raw((border - legend).max(Z).raw() / 2);
        let excess = (legend - border).max(Z);
        self.start.y = self.start.y + excess;
        self.edges[1] = self.edges[1] + excess;
        self.min[1] = self.min[1].max(self.edges[1]);
        self.size[1] = self.size[1].map(|size| size.max(self.edges[1]));
        (inset, excess)
    }
    pub(crate) fn column_content(width: U) -> Self {
        Self {
            size: [Some(width), None],
            definite: [true, false],
            max: [U::MAX; 2],
            ..Self::default()
        }
    }
    fn fill_available_inline(&mut self, space: &ConstraintSpace) {
        if let (None, Available::Definite(width)) = (self.size[0], space.available[0]) {
            self.size[0] = Some(self.clamp(0, width));
            self.definite[0] = true;
        }
    }

    #[cold]
    #[inline(never)]
    fn apply_aspect_ratio(
        &mut self,
        s: &BoxStyle,
        sp: &ConstraintSpace,
    ) -> Result<(), UnitDiagnostic> {
        let Some(r) = AspectRatio::preferred(s.aspect_ratio)? else {
            return Ok(());
        };
        let edges = self.edges;
        let raw = |value, to| s.transfer_border_size(r, edges, to, value);
        if let [None, Some(h)] = self.size {
            if !sp.ignore_own_size[0] {
                self.size[0] = Some(self.clamp(0, raw(h, 0)));
                self.definite[0] = self.definite[1];
                self.grows[0] = s.automatic_content_minimum(0);
            }
        } else if self.size == [None; 2] && !sp.ignore_own_bounds[0] {
            if s.min_size[1] != LengthValue::Auto {
                self.min[0] = self.clamp(0, raw(self.min[1], 0));
            }
            if self.max[1] != U::MAX {
                self.max[0] = self.max[0].min(raw(self.max[1], 0).max(self.min[0]));
            }
        }
        self.fill_available_inline(sp);
        if let Some(block) = sp.fit_ratio_block(s, self.size[1], self.block_bounds(), || {
            self.size[0].map(|w| raw(w, 1))
        }) {
            self.size[1] = Some(block);
            self.definite[1] |= self.definite[0];
        } else if let [Some(w), None] = self.size {
            self.size[1] = Some(self.clamp(1, raw(w, 1)));
            self.definite[1] = self.definite[0];
            self.grows[1] = s.automatic_content_minimum(1);
        }
        Ok(())
    }

    #[inline(never)]
    pub fn new(
        s: &BoxStyle,
        sp: &ConstraintSpace,
        calc: &CalcTable,
    ) -> Result<Self, UnitDiagnostic> {
        let padding = sides(s.padding, sp.padding_basis(), calc)?;
        let border = s.padding_edge_inset();
        let pad = crate::logical::physical_axis_sides(s.writing, padding);
        let brd = crate::logical::physical_axis_sides(s.writing, border);
        // Logical inline-low and block-start insets from the container's own edges.
        let start = point(pad[0][0] + brd[0][0], pad[1][0] + brd[1][0]);
        let edges = [
            start.x + pad[0][1] + brd[0][1],
            start.y + pad[1][1] + brd[1][1],
        ];
        let mut metrics = Self {
            padding,
            start,
            edges,
            min: edges,
            max: [U::MAX; 2],
            content_limits: sp.content_block_limits(s),
            ..Self::default()
        };
        for a in 0..2 {
            if !sp.ignore_own_bounds[a] {
                [metrics.min[a], metrics.max[a]] = sp.border_limits(s, a, edges[a], calc)?;
            }
            if let Some((fixed, definite)) = sp.fixed[a] {
                metrics.size[a] = Some(fixed);
                metrics.definite[a] = definite.0;
            } else if !sp.ignore_own_size[a] && s.size[a] != LengthValue::Auto {
                let mut specified = sp.border_size(s, a, s.size[a], edges[a], calc)?;
                if a == 0 && specified.is_none() && s.size[a].is_stretch() {
                    if let Available::Definite(w) = sp.available[0] {
                        specified = resolve_stretch(s, a, Some(w), None, edges[a], calc)?;
                    }
                }
                metrics.size[a] = specified.map(|v| metrics.clamp(a, v));
                metrics.definite[a] = specified.is_some();
            }
        }
        if sp.fixed[0].is_none() && sp.needs_intrinsic_inline(s) {
            // Keep the independent block size until the content range is known.
            metrics.size[0] = None;
            metrics.definite[0] = false;
        } else if s.aspect_ratio.is_some() {
            metrics.apply_aspect_ratio(s, sp)?;
        } else {
            metrics.fill_available_inline(sp);
        }
        Ok(metrics)
    }
    pub fn clamp(&self, axis: usize, border: U) -> U {
        border.min(self.max[axis]).max(self.min[axis])
    }
    pub fn used(&self, axis: usize, content: U) -> U {
        let natural = self.clamp(axis, content + self.edges[axis]);
        let used = match self.size[axis] {
            Some(size) if self.grows[axis] => size.max(natural),
            Some(size) => size,
            None => natural,
        };
        if axis == 1 {
            self.content_limits
                .apply(used, content + self.edges[1], self.min[1])
        } else {
            used
        }
    }
    fn inline_transfer(&self, style: &BoxStyle) -> Result<Option<InlineTransfer>, UnitDiagnostic> {
        Ok(AspectRatio::preferred(style.aspect_ratio)?.map(|ratio| {
            InlineTransfer::new(style, ratio, self.edges, self.size[1], self.block_bounds())
        }))
    }
    pub fn inline_contribution_for(
        &self,
        style: &BoxStyle,
        space: &ConstraintSpace,
        calc: &CalcTable,
        content: MinMaxSizes,
    ) -> Result<MinMaxSizes, UnitDiagnostic> {
        if !space.needs_intrinsic_inline(style) {
            return Ok(self.inline_contribution(content));
        }
        let content_border = MinMaxSizes {
            min_content: content.min_content + self.edges[0],
            max_content: content.max_content + self.edges[0],
        };
        let content_border = if space.ignore_own_bounds[0] || space.ignore_own_size[0] {
            content_border
        } else {
            self.inline_transfer(style)?
                .map_or(content_border, |fit| fit.apply(content_border))
        };
        let limits = content_border.inline_limits(
            style,
            [self.min[0], self.max[0]],
            None,
            space.ignore_own_bounds[0],
        );
        let preferred = if space.ignore_own_size[0] {
            None
        } else {
            style.size[0].intrinsic_keyword()
        };
        let specified = if space.ignore_own_size[0] || preferred.is_some() {
            None
        } else {
            space.border_size(style, 0, style.size[0], self.edges[0], calc)?
        };
        Ok(content_border.constrained(limits, preferred, specified))
    }
    pub(crate) fn resolve_natural_width(
        &self,
        style: &BoxStyle,
        space: &ConstraintSpace,
        calc: &CalcTable,
        intrinsic: MinMaxSizes,
    ) -> Result<(U, bool), UnitDiagnostic> {
        let has_kw = style.uses_intrinsic_keyword(0);
        if !has_kw {
            let w = if space.available[0] == Available::MinContent {
                intrinsic.min_content
            } else {
                intrinsic.max_content
            };
            let used = if space.stretch_fit[0].is_some() || self.grows[0] {
                self.clamp(0, w)
            } else {
                w
            };
            return Ok((used, self.definite[0]));
        }
        self.fit_inline(style, space, calc, intrinsic)
    }

    pub(crate) fn fit_inline(
        &self,
        style: &BoxStyle,
        space: &ConstraintSpace,
        calc: &CalcTable,
        intrinsic: MinMaxSizes,
    ) -> Result<(U, bool), UnitDiagnostic> {
        let offer = space.inline_offer();
        let (intrinsic, base) =
            space.fit_intrinsic_inline(style, intrinsic, self.inline_transfer(style)?);
        let [min, max] = intrinsic.inline_limits(
            style,
            [self.min[0], self.max[0]],
            offer,
            space.ignore_own_bounds[0],
        );
        let clamp = |v: U| v.min(max).max(min);
        let preferred = if space.ignore_own_size[0] {
            None
        } else if let Some(kw) = style.size[0].intrinsic_keyword() {
            kw.evaluate(intrinsic, offer)
        } else {
            space.border_size(style, 0, style.size[0], self.edges[0], calc)?
        };
        if let Some(pref) = preferred {
            return Ok((clamp(pref), true));
        }
        let width = if self.grows[0] {
            base.max(intrinsic.min_content)
        } else {
            base
        };
        Ok((clamp(width), self.definite[0] || offer.is_some()))
    }
    pub fn inline_contribution(&self, content: MinMaxSizes) -> MinMaxSizes {
        let min_content = self.used(0, content.min_content);
        let max_content = if self.size[0].is_some() {
            min_content
        } else {
            self.used(0, content.max_content)
        };
        MinMaxSizes {
            min_content,
            max_content,
        }
    }
    pub fn inner(&self, axis: usize) -> Option<U> {
        self.size[axis].map(|n| (n - self.edges[axis]).max(Z))
    }
    /// A block stretch fit excludes margins only at edges where the
    /// parent prevents collapse. The child's offset still uses its strut.
    pub(crate) fn flow_block_fit(&self, basis: Option<U>, start: U, end: U) -> Option<U> {
        let start = if self.start.y == Z { Z } else { start };
        let end = if self.edges[1] == self.start.y {
            Z
        } else {
            end
        };
        Some((basis? - start - end).max(Z))
    }
    pub fn can_collapse_end(&self) -> bool {
        self.edges[1] == self.start.y && self.size[1].is_none()
    }
    /// An intrinsic height limit measures content as for an automatic
    /// height. The actual height still governs which margins pass out.
    pub(crate) fn measures_end_margin(&self) -> bool {
        self.edges[1] != self.start.y || (self.size[1].is_some() && !self.content_limits.any())
    }
    pub fn empty(&self) -> bool {
        self.edges[1] == Z && self.used(1, Z) == Z
    }
}

impl crate::MeasuredBlockFrame {
    pub(crate) fn clear_float_run(&mut self, clear: ClearSide, dir: Direction) {
        let clear_left = clears(clear, true, dir);
        let clear_right = clears(clear, false, dir);
        if (clear_left && self.float_run[0] > Z) || (clear_right && self.float_run[1] > Z) {
            let sum = self.float_run[0] + self.float_run[1];
            self.intrinsics.max_content = self.intrinsics.max_content.max(sum);
            if clear_left {
                self.float_run[0] = Z;
            }
            if clear_right {
                self.float_run[1] = Z;
            }
            self.float_run_peak = if self.float_run == [Z; 2] && clear_left && clear_right {
                Z
            } else {
                self.float_run_peak.max(sum)
            };
        }
    }

    pub(crate) fn record_intrinsic_float(
        &mut self,
        ctx: &StepContext<'_>,
        n: NodeKey,
        v: MinMaxSizes,
    ) -> Result<U, UnitDiagnostic> {
        let outer = self.intrinsic_child_contribution(ctx, n, v)?;
        let style = ctx.tree.style(n);
        self.intrinsics.min_content = self.intrinsics.min_content.max(outer.min_content);
        let dir = ctx.tree.style(ctx.node).writing.direction;
        self.clear_float_run(style.clear, dir);
        let side = usize::from(!left(style.float, dir));
        self.float_run[side] = self.float_run[side] + outer.max_content;
        let sum = self.float_run[0] + self.float_run[1];
        self.intrinsics.max_content = self.intrinsics.max_content.max(sum);
        self.float_run_peak = self.float_run_peak.max(sum);
        Ok(self.float_run_peak)
    }

    pub(crate) fn intrinsic_child_contribution(
        &self,
        ctx: &StepContext<'_>,
        n: NodeKey,
        v: MinMaxSizes,
    ) -> Result<MinMaxSizes, UnitDiagnostic> {
        let style = ctx.tree.style(n);
        let calc = ctx.tree.calc_table();
        let parent_writing = ctx.tree.style(ctx.node).writing;
        let m = sides(style.margin, self.metrics.inner(0), calc)?;
        let [m_inline, _] = crate::logical::physical_axis_sides(parent_writing, m);
        // Reapplying the preferred width loses a replaced leaf's cyclic
        // maximum or a table's column minimums.
        let contribution = if style.leaf_sizing.is_replaced()
            || style.display == Display::Table
            || crate::logical::is_orthogonal(parent_writing, style.writing)
            || style.uses_intrinsic_keyword(0)
        {
            v
        } else {
            let mut space = self.child_space(ctx, n);
            space.available = [Available::MaxContent; 2];
            let metrics = Metrics::new(style, &space, calc)?;
            metrics.inline_contribution(MinMaxSizes {
                min_content: v.min_content - metrics.edges[0],
                max_content: v.max_content - metrics.edges[0],
            })
        };
        let margins = m_inline[0] + m_inline[1];
        Ok(MinMaxSizes {
            min_content: contribution.min_content + margins,
            max_content: contribution.max_content + margins,
        })
    }

    pub(crate) fn record_intrinsic_child(
        &mut self,
        ctx: &StepContext<'_>,
        n: NodeKey,
        v: MinMaxSizes,
    ) -> Result<(), UnitDiagnostic> {
        let style = ctx.tree.style(n);
        if style.float != FloatSide::None {
            let _ = self.record_intrinsic_float(ctx, n, v)?;
            return Ok(());
        }
        let mut outer = self.intrinsic_child_contribution(ctx, n, v)?;
        let parent = ctx.tree.style(ctx.node);
        if style.rendered_legend && self.metrics.size[0].is_none() {
            // The anonymous content box measures percentage padding against
            // zero. Only the legend uses the fieldset's resolved padding.
            let fixed_edges = box_edges(parent, Some(Z), ctx.tree.calc_table())?[0];
            if self.space.padding_basis().is_some() {
                let extra = self.metrics.edges[0] - fixed_edges;
                outer.min_content = outer.min_content + extra;
                outer.max_content = outer.max_content + extra;
            }
            self.metrics.edges[0] = fixed_edges;
        }
        self.intrinsics.min_content = self.intrinsics.min_content.max(outer.min_content);
        if separate(style) {
            self.clear_float_run(style.clear, parent.writing.direction);
            self.intrinsics.max_content = self
                .intrinsics
                .max_content
                .max(self.float_run[0] + self.float_run[1] + outer.max_content);
        } else {
            self.intrinsics.max_content = self
                .intrinsics
                .max_content
                .max(self.float_run[0] + self.float_run[1])
                .max(outer.max_content);
        }
        self.float_run = [Z; 2];
        self.float_run_peak = Z;
        Ok(())
    }
}

pub(crate) fn try_answer_empty_block(
    kind: &QuestionKind,
    ctx: &StepContext<'_>,
    budget: &mut Budget,
) -> Option<Result<FrameAnswer, LayoutRefusal>> {
    let (QuestionKind::Layout(sp) | QuestionKind::Measure(sp)) = kind else {
        return None;
    };
    if !sp.new_formatting_context
        || sp.fragmentainer.is_some()
        || sp.incoming_break.is_some()
        || sp.writing.mode != WritingMode::HorizontalTb
    {
        return None;
    }
    let s = ctx.tree.style(ctx.node);
    if s.display != Display::Block
        || s.aspect_ratio.is_some()
        || s.columns.is_some()
        || s.is_scroll_container()
        || s.uses_intrinsic_keyword(0)
        || !ctx.tree.children(ctx.node).is_empty()
        || !ctx.tree.text(ctx.node).is_empty()
    {
        return None;
    }
    budget.charge(1);
    let calc = ctx.tree.calc_table();
    let metrics = match Metrics::new(s, sp, calc) {
        Ok(m) => m,
        Err(e) => return Some(Err(e.into())),
    };
    let width = metrics.used(0, Z);
    let height = metrics.used(1, Z);
    let size = LayoutSize { width, height };
    let proof = if metrics.size[1].is_some_and(|h| h == height) && metrics.definite[1] {
        HeightProof::Definite
    } else {
        HeightProof::Measured
    };
    let id = ctx.arena.insert(Fragment {
        node: ctx.node,
        key: ctx.key.unwrap(),
        size,
        padding: metrics.padding,
        border: s.border,
        overflow: LayoutRect {
            width,
            height,
            ..Default::default()
        },
        bfc_block_offset: Some(
            sp.bfc_offset
                .map_or(sp.margin_strut.positive + sp.margin_strut.negative, |p| p.y),
        ),
        proof,
        provisional: ctx.provisional,
        ..Default::default()
    });
    Some(Ok(FrameAnswer::Layout(id)))
}
