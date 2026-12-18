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
pub(super) fn physical_sides([top, right, bottom, left]: [U; 4]) -> LayoutSides {
    LayoutSides {
        top,
        right,
        bottom,
        left,
    }
}
#[inline]
pub(super) fn plain_align(a: GridAlignment) -> bool {
    matches!(
        a,
        GridAlignment::Standard(AlignSelf::Auto | AlignSelf::Normal | AlignSelf::Stretch)
    )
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
pub(crate) fn separate(s: &BoxStyle) -> bool {
    positioned(s)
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
    match s.display {
        Display::Flex | Display::InlineFlex => Solver::Flex,
        Display::Grid | Display::InlineGrid | Display::GridLanes | Display::InlineGridLanes => {
            Solver::Grid
        }
        Display::Table => Solver::Table,
        _ => Solver::Block,
    }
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
}
impl Metrics {
    /// The border-box block bounds resolved in this layout offer.
    pub(crate) fn block_bounds(&self) -> [U; 2] {
        [self.min[1], self.max[1]]
    }
    pub(crate) fn column_content(width: U) -> Self {
        Self {
            size: [Some(width), None],
            definite: [true, false],
            max: [U::MAX; 2],
            ..Self::default()
        }
    }
    #[cold]
    #[inline(never)]
    fn apply_aspect_ratio(
        s: &BoxStyle,
        sp: &ConstraintSpace,
        edges: [U; 2],
        min: &mut [U; 2],
        max: &mut [U; 2],
        size: &mut [Option<U>; 2],
        definite: &mut [bool; 2],
        grows: &mut [bool; 2],
    ) -> Result<(), UnitDiagnostic> {
        let Some(r) = AspectRatio::preferred(s.aspect_ratio)? else {
            return Ok(());
        };
        let raw = |value: U, to: usize| {
            let e = if s.ratio_box_sizing() == BoxSizing::ContentBox {
                [0, 1].map(|a| edges[a] - s.gutter_extent(a))
            } else {
                [Z; 2]
            };
            let to_width = (to == 0) ^ s.writing.mode.is_vertical();
            r.transfer(value - e[1 - to], to_width) + e[to]
        };
        let content_min =
            |a: usize| s.min_size[a] == LengthValue::Auto && !s.overflow[a].is_scrollable();
        if let (None, Some(h), false) = (size[0], size[1], sp.ignore_own_size[0]) {
            size[0] = Some(raw(h, 0).min(max[0]).max(min[0]));
            definite[0] = definite[1];
            grows[0] = content_min(0);
        }
        if size[0].is_none() && size[1].is_none() {
            if !sp.ignore_own_bounds[0] && s.min_size[1] != LengthValue::Auto {
                min[0] = min[0].max(raw(min[1], 0).min(max[0]));
            }
            if !sp.ignore_own_bounds[0] && max[1] != U::MAX {
                max[0] = max[0].min(raw(max[1], 0).max(min[0]));
            }
        }
        if size[0].is_none() {
            if let Available::Definite(w) = sp.available[0] {
                size[0] = Some(w.min(max[0]).max(min[0]));
                definite[0] = true;
            }
        }
        if let (Some(w), None) = (size[0], size[1]) {
            size[1] = Some(raw(w, 1).min(max[1]).max(min[1]));
            definite[1] = definite[0];
            grows[1] = content_min(1);
        }
        Ok(())
    }

    #[inline(never)]
    pub fn new(
        s: &BoxStyle,
        sp: &ConstraintSpace,
        calc: &CalcTable,
    ) -> Result<Self, UnitDiagnostic> {
        let padding = sides(s.padding, sp.percent_basis[0], calc)?;
        let border = s.padding_edge_inset();
        let pad = crate::logical::physical_axis_sides(s.writing, padding);
        let brd = crate::logical::physical_axis_sides(s.writing, border);
        // Logical inline-low and block-start insets from the container's own edges.
        let start = point(pad[0][0] + brd[0][0], pad[1][0] + brd[1][0]);
        let edges = [
            start.x + pad[0][1] + brd[0][1],
            start.y + pad[1][1] + brd[1][1],
        ];
        let mut min = edges;
        let mut max = [U::MAX; 2];
        let mut size = [None; 2];
        for a in 0..2 {
            let stretch_basis = match sp.available[a] {
                Available::Definite(v) => Some(v),
                _ => sp.percent_basis[a],
            };
            if !sp.ignore_own_bounds[a] {
                if s.min_size[a].is_stretch() {
                    if let Some(v) = resolve_stretch(
                        s,
                        a,
                        sp.percent_basis[a],
                        sp.percent_basis[0],
                        edges[a],
                        calc,
                    )? {
                        min[a] = v;
                    }
                } else if s.min_size[a] != LengthValue::Auto && !s.min_size[a].is_zero_px() {
                    min[a] = resolve_length(s.min_size[a], sp.percent_basis[a], calc)?
                        .map_or(edges[a], |v| s.specified_border_size(v, a, edges[a]));
                }
                if s.max_size[a].is_stretch() {
                    if let Some(v) = resolve_stretch(
                        s,
                        a,
                        sp.percent_basis[a],
                        sp.percent_basis[0],
                        edges[a],
                        calc,
                    )? {
                        max[a] = v;
                    }
                } else if s.max_size[a] != LengthValue::Auto {
                    max[a] = resolve_length(s.max_size[a], sp.percent_basis[a], calc)?
                        .map_or(U::MAX, |v| s.specified_border_size(v, a, edges[a]));
                }
            }
            size[a] = if let Some((fixed, _)) = sp.fixed[a] {
                Some(fixed)
            } else if sp.ignore_own_size[a] || s.size[a] == LengthValue::Auto {
                None
            } else if s.size[a].is_stretch() {
                let basis_for_stretch = if a == 0 {
                    stretch_basis
                } else {
                    sp.percent_basis[a]
                };
                if a == 0 {
                    // For inline-axis block flow, `sp.available[0]` already has margins subtracted
                    // when passed from a block parent; if `sp.percent_basis[0]` is definite,
                    // `resolve_stretch` computes `cb - non_auto_margins` cleanly!
                    resolve_stretch(
                        s,
                        a,
                        sp.percent_basis[0].or(basis_for_stretch),
                        sp.percent_basis[0],
                        edges[a],
                        calc,
                    )?
                    .map(|v| v.min(max[a]).max(min[a]))
                } else {
                    resolve_stretch(s, a, basis_for_stretch, sp.percent_basis[0], edges[a], calc)?
                        .map(|v| v.min(max[a]).max(min[a]))
                }
            } else {
                resolve_length(s.size[a], sp.percent_basis[a], calc)?.map(|v| {
                    s.specified_border_size(v, a, edges[a])
                        .min(max[a])
                        .max(min[a])
                })
            };
        }
        let mut definite = [0, 1].map(|a| size[a].is_some() && sp.fixed[a].is_none_or(|p| p.1 .0));
        let mut grows = [false; 2];
        let inline_keyword = !sp.ignore_own_size[0] && s.size[0].is_intrinsic_keyword();
        let inline_bound_keyword = !sp.ignore_own_bounds[0]
            && (s.min_size[0].is_intrinsic_keyword() || s.max_size[0].is_intrinsic_keyword());
        if s.aspect_ratio.is_some() {
            Self::apply_aspect_ratio(
                s,
                sp,
                edges,
                &mut min,
                &mut max,
                &mut size,
                &mut definite,
                &mut grows,
            )?;
            if inline_keyword && sp.fixed[0].is_none() {
                size[0] = None;
                definite[0] = false;
            }
        } else if size[0].is_none() && !inline_keyword && !inline_bound_keyword {
            if let Available::Definite(w) = sp.available[0] {
                size[0] = Some(w.min(max[0]).max(min[0]));
                definite[0] = true;
            }
        } else if size[0].is_some() && inline_bound_keyword && sp.fixed[0].is_none() {
            // Defer final inline clamping until intrinsic content sizes are measured.
            size[0] = None;
            definite[0] = false;
        }
        Ok(Self {
            padding,
            start,
            edges,
            size,
            definite,
            min,
            max,
            grows,
        })
    }
    pub fn clamp(&self, axis: usize, border: U) -> U {
        border.min(self.max[axis]).max(self.min[axis])
    }
    fn natural(&self, axis: usize, content: U) -> U {
        (content + self.edges[axis])
            .min(self.max[axis])
            .max(self.min[axis])
    }
    pub fn used(&self, axis: usize, content: U) -> U {
        let natural = self.natural(axis, content);
        match self.size[axis] {
            Some(size) if self.grows[axis] => size.max(natural),
            Some(size) => size,
            None => natural,
        }
    }
    pub fn inline_contribution_for(
        &self,
        style: &BoxStyle,
        space: &ConstraintSpace,
        calc: &CalcTable,
        content: MinMaxSizes,
    ) -> MinMaxSizes {
        let has_kw = (!space.ignore_own_size[0] && style.size[0].is_intrinsic_keyword())
            || (!space.ignore_own_bounds[0]
                && (style.min_size[0].is_intrinsic_keyword()
                    || style.max_size[0].is_intrinsic_keyword()));
        if !has_kw {
            return self.inline_contribution(content);
        }
        let content_border = MinMaxSizes {
            min_content: content.min_content + self.edges[0],
            max_content: content.max_content + self.edges[0],
        };
        let mut min_bound = self.min[0];
        let mut max_bound = self.max[0];
        if !space.ignore_own_bounds[0] {
            if let Some(kw) = style.min_size[0].intrinsic_keyword() {
                if let Some(v) = kw.evaluate(content_border, None) {
                    min_bound = min_bound.max(v);
                }
            }
            if let Some(kw) = style.max_size[0].intrinsic_keyword() {
                if let Some(v) = kw.evaluate(content_border, None) {
                    max_bound = max_bound.min(v);
                }
            }
        }
        let clamp = |v: U| v.min(max_bound).max(min_bound);
        if !space.ignore_own_size[0] {
            if let Some(kw) = style.size[0].intrinsic_keyword() {
                return match kw {
                    SizeKeyword::MinContent => {
                        let v = clamp(content_border.min_content);
                        MinMaxSizes {
                            min_content: v,
                            max_content: v,
                        }
                    }
                    SizeKeyword::MaxContent => {
                        let v = clamp(content_border.max_content);
                        MinMaxSizes {
                            min_content: v,
                            max_content: v,
                        }
                    }
                    SizeKeyword::FitContent => MinMaxSizes {
                        min_content: clamp(content_border.min_content),
                        max_content: clamp(content_border.max_content),
                    },
                    _ => unreachable!(),
                };
            }
        }
        let spec_size = if !space.ignore_own_size[0] {
            self.size[0].or_else(|| {
                resolve_length(style.size[0], space.percent_basis[0], calc)
                    .ok()
                    .flatten()
                    .map(|v| style.specified_border_size(v, 0, self.edges[0]))
            })
        } else {
            self.size[0]
        };
        let min_content = match spec_size {
            Some(size) if self.grows[0] => size.max(clamp(content_border.min_content)),
            Some(size) => clamp(size),
            None => clamp(content_border.min_content),
        };
        let max_content = if spec_size.is_some() && !self.grows[0] {
            min_content
        } else {
            match spec_size {
                Some(size) if self.grows[0] => size.max(clamp(content_border.max_content)),
                _ => clamp(content_border.max_content),
            }
        };
        MinMaxSizes {
            min_content,
            max_content,
        }
    }
    pub(crate) fn resolve_natural_width(
        &self,
        style: &BoxStyle,
        space: &ConstraintSpace,
        calc: &CalcTable,
        intrinsic: MinMaxSizes,
    ) -> Result<(U, bool), UnitDiagnostic> {
        let has_kw = style.size[0].is_intrinsic_keyword()
            || style.min_size[0].is_intrinsic_keyword()
            || style.max_size[0].is_intrinsic_keyword();
        if !has_kw {
            let w = if space.available[0] == Available::MinContent {
                intrinsic.min_content
            } else {
                intrinsic.max_content
            };
            return Ok((w, self.definite[0]));
        }
        let offer = match space.available[0] {
            Available::Definite(w) => Some(w),
            _ => None,
        };
        let mut min_bound = self.min[0];
        let mut max_bound = self.max[0];
        if !space.ignore_own_bounds[0] {
            if let Some(kw) = style.min_size[0].intrinsic_keyword() {
                if let Some(v) = kw.evaluate(intrinsic, offer) {
                    min_bound = min_bound.max(v);
                }
            }
            if let Some(kw) = style.max_size[0].intrinsic_keyword() {
                if let Some(v) = kw.evaluate(intrinsic, offer) {
                    max_bound = max_bound.min(v);
                }
            }
        }
        let clamp = |v: U| v.min(max_bound).max(min_bound);
        let preferred = if space.ignore_own_size[0] {
            None
        } else if let Some(kw) = style.size[0].intrinsic_keyword() {
            kw.evaluate(intrinsic, offer)
        } else {
            resolve_length(style.size[0], space.percent_basis[0], calc)?
                .map(|v| style.specified_border_size(v, 0, self.edges[0]))
        };
        if let Some(pref) = preferred {
            return Ok((clamp(pref), true));
        }
        let base = match space.available[0] {
            Available::Definite(w) => w,
            Available::MinContent => intrinsic.min_content,
            Available::MaxContent => intrinsic.max_content,
        };
        Ok((clamp(base), self.definite[0] || offer.is_some()))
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
    pub fn can_collapse_end(&self) -> bool {
        self.edges[1] == self.start.y && self.size[1].is_none()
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
        let (contribution, margins) = self.intrinsic_child_contribution(ctx, n, v)?;
        let style = ctx.tree.style(n);
        let min_outer = contribution.min_content + margins;
        let max_outer = contribution.max_content + margins;
        self.intrinsics.min_content = self.intrinsics.min_content.max(min_outer);
        let dir = ctx.tree.style(ctx.node).writing.direction;
        self.clear_float_run(style.clear, dir);
        let side = usize::from(!left(style.float, dir));
        self.float_run[side] = self.float_run[side] + max_outer;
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
    ) -> Result<(MinMaxSizes, U), UnitDiagnostic> {
        let style = ctx.tree.style(n);
        let calc = ctx.tree.calc_table();
        let parent_writing = ctx.tree.style(ctx.node).writing;
        let m = sides(style.margin, self.metrics.inner(0), calc)?;
        let [m_inline, _] = crate::logical::physical_axis_sides(parent_writing, m);
        // A replaced leaf's answer already includes its CSS sizing.
        // Resolving the preferred width again loses the cyclic
        // maximum used in its min-content contribution.
        let contribution = if style.leaf_sizing.is_replaced()
            || crate::logical::is_orthogonal(parent_writing, style.writing)
            || style.size[0].is_intrinsic_keyword()
            || style.min_size[0].is_intrinsic_keyword()
            || style.max_size[0].is_intrinsic_keyword()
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
        Ok((contribution, m_inline[0] + m_inline[1]))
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
        let (contribution, margins) = self.intrinsic_child_contribution(ctx, n, v)?;
        let min_outer = contribution.min_content + margins;
        let max_outer = contribution.max_content + margins;
        self.intrinsics.min_content = self.intrinsics.min_content.max(min_outer);
        let dir = ctx.tree.style(ctx.node).writing.direction;
        if separate(style) {
            self.clear_float_run(style.clear, dir);
            self.intrinsics.max_content = self
                .intrinsics
                .max_content
                .max(self.float_run[0] + self.float_run[1] + max_outer);
        } else {
            self.intrinsics.max_content = self
                .intrinsics
                .max_content
                .max(self.float_run[0] + self.float_run[1])
                .max(max_outer);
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
        || s.size[0].is_intrinsic_keyword()
        || s.min_size[0].is_intrinsic_keyword()
        || s.max_size[0].is_intrinsic_keyword()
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
