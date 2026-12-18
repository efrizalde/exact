use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

pub(crate) fn intrinsic_input(
    tree: &dyn LayoutTree,
    node: NodeKey,
    space: &ConstraintSpace,
) -> IntrinsicInput {
    let deps = tree.deps(node);
    let s = tree.style(node);
    let reads_block = deps.available_block != 0
        || deps.percentage[1] != 0
        || deps.calc[1] != 0
        || s.aspect_ratio.is_some()
        || matches!(
            s.flex_direction,
            FlexDirection::Column | FlexDirection::ColumnReverse
        );
    IntrinsicInput {
        writing: s.writing,
        epoch: tree.epoch(node),
        env: space.env,
        percent_basis: [0, 1].map(|a| {
            space.percent_basis[a].filter(|_| deps.percentage[a] != 0 || deps.calc[a] != 0)
        }),
        definite_block: space.fixed[1]
            .filter(|v| v.1 .0 && reads_block)
            .map(|v| v.0),
        ignore_preferred_inline_size: space.ignore_own_size[0],
        ignore_inline_bounds: space.ignore_own_bounds[0],
    }
}

/// Before `Item::new` merges preferred sizes with flex-specific keywords,
/// both representations can require intrinsic measurement.
pub(crate) fn has_item_keywords(s: &BoxStyle) -> bool {
    s.flex_item_keywords != FlexItemKeywords::default()
        || s.size[0].is_intrinsic_keyword()
        || s.size[1].is_intrinsic_keyword()
        || s.min_size[0].is_intrinsic_keyword()
        || s.max_size[0].is_intrinsic_keyword()
}

pub(crate) struct Item {
    pub node: NodeKey,
    pub metrics: BoxMetrics,
    pub keywords: FlexItemKeywords,
    pub axis: usize, // main axis in the child's writing mode
    pub margin: [U; 4],
    pub auto: [bool; 4],
    pub align: AlignItems,
    pub stretch: bool,
    single_line: bool,
    pub base: Option<U>, // content box
    pub basis_definite: bool,
    pub minimum: Option<U>,
    pub deferred: bool,
    pub cross: Option<U>, // border box
    cross_size_suggestion: Option<U>,
    pub natural: U,
    pub baseline: U,
    pub natural_cross: bool,
    pub relative: bool,
    pub clips_overflow: bool,
    pub final_id: Option<FragmentId>,
}

impl Item {
    /// `None` excludes the item from sharing. `Some(true)` measures from the cross end.
    pub fn baseline_group(&self, c: &Container) -> Option<bool> {
        if !matches!(self.align, AlignItems::Baseline | AlignItems::LastBaseline)
            || c.sides(1 - c.main).into_iter().any(|side| self.auto[side])
        {
            return None;
        }
        // Horizontal line baselines progress downwards, even when the
        // container's inline direction runs from bottom to top.
        let reversed = c.main == 1 && vertical(c.writing) && c.writing.direction == Direction::Rtl;
        Some((self.align == AlignItems::LastBaseline) ^ reversed)
    }

    pub fn cross_baseline(&self, c: &Container, writing: Writing, lines: Baselines) -> U {
        let b = 1 - c.main;
        let last = self.align == AlignItems::LastBaseline;
        let (offset, reversed) = if physical(b, c.writing) == 1 {
            (
                lines.horizontal(c.writing.mode, writing.mode, self.natural, last),
                c.reverse[b],
            )
        } else if c.main == 0 {
            let line = lines.for_alignment(last);
            (line.unwrap_or(self.natural), c.flex_reverse[b])
        } else {
            (ZERO, c.reverse[b])
        };
        if reversed {
            self.natural - offset
        } else {
            offset
        }
    }

    #[inline(never)]
    pub fn new(
        node: NodeKey,
        parent: &BoxStyle,
        s: &BoxStyle,
        c: &Container,
        calc: &CalcTable,
        empty_box: bool,
    ) -> Result<Self, UnitDiagnostic> {
        let swap = usize::from(vertical(s.writing) != vertical(c.writing));
        let axis = c.main ^ swap;
        let other = 1 - axis;
        let basis = c.item_basis();
        // The gutter consumes part of the item after its CSS size is assigned.
        let mut metrics =
            BoxMetrics::new(s, [basis[swap], basis[1 ^ swap]], basis[0], calc, false)?;
        let basis_length = if s.flex_basis == LengthValue::Auto {
            None
        } else {
            resolve_length(s.flex_basis, basis[c.main], calc)?
        };
        let mut margin = resolve_signed_edges(&s.margin, basis[0], calc)?;
        if let Some(outset) = &s.flex_outset {
            // Keep automatic margins automatic. Their share of free space
            // can move the item away from an edge on a later resize.
            for (amount, by) in margin.iter_mut().zip(outset.by) {
                *amount = *amount - by;
            }
            // Exclude the extension from the shrink weight, without making
            // it a second physical minimum when padding fills the band.
            let physical = metrics.edges[axis];
            let mut edge = physical + outset.fixed;
            if s.box_sizing == BoxSizing::BorderBox {
                edge = edge
                    .min(basis_length.or(metrics.size[axis]).unwrap_or(U::MAX))
                    .min(metrics.max[axis].unwrap_or(U::MAX))
                    .max(physical);
            }
            metrics.edges[axis] = edge;
            metrics.min[axis] = metrics.min[axis].max(edge);
            metrics.size[axis] = metrics.size[axis].map(|n| n.max(edge));
        }
        let auto = [
            s.margin[0] == LengthValue::Auto,
            s.margin[1] == LengthValue::Auto,
            s.margin[2] == LengthValue::Auto,
            s.margin[3] == LengthValue::Auto,
        ];
        let (align, stretch) = s.cross_alignment(parent, other);
        let cross_sides = c.sides(1 - c.main);
        let mut keywords = s.flex_item_keywords;
        for a in 0..2 {
            if keywords.preferred(a).is_none() {
                if let Some(kw) = s.size[a].intrinsic_keyword() {
                    let mapped = match kw {
                        SizeKeyword::MinContent => IntrinsicSizeKeyword::MinContent,
                        SizeKeyword::MaxContent => IntrinsicSizeKeyword::MaxContent,
                        SizeKeyword::FitContent => IntrinsicSizeKeyword::FitContent,
                        _ => unreachable!(),
                    };
                    keywords.set_preferred(a, Some(mapped));
                }
            }
        }
        let inner_base = |v: U| match s.box_sizing {
            BoxSizing::ContentBox => v.max(ZERO),
            // CSS Box Sizing 3 §3.1: the content box is floored at zero.
            BoxSizing::BorderBox => (v.max(ZERO) - metrics.edges[axis]).max(ZERO),
        };
        let explicit = basis_length.map(inner_base);
        // `metrics.size[axis]` already resolved `s.size[axis]` against `basis[c.main]`.
        let specified = if s.leaf_sizing.is_replaced()
            && (s.min_size[axis].is_intrinsic_keyword() || s.max_size[axis].is_intrinsic_keyword())
        {
            None
        } else {
            metrics.size[axis].map(|v| v - metrics.edges[axis])
        };
        let base = explicit.or_else(|| {
            (s.flex_basis == LengthValue::Auto && keywords.basis().is_none())
                .then_some(specified)
                .flatten()
        });
        let cross = if s.leaf_sizing.is_replaced()
            && (s.min_size[other].is_intrinsic_keyword()
                || s.max_size[other].is_intrinsic_keyword())
        {
            None
        } else {
            metrics.size[other].map(|v| metrics.clamp(other, v))
        };
        let transfer_cross = cross.or_else(|| {
            (stretch && parent.flex_wrap == FlexWrap::Nowrap && c.definite[1 - c.main]).then(|| {
                metrics.clamp(
                    other,
                    c.inner[1 - c.main].unwrap() - margin[cross_sides[0]] - margin[cross_sides[1]],
                )
            })
        });
        let automatic = s.min_size[axis] == LengthValue::Auto
            && matches!(s.overflow[axis], Overflow::Visible | Overflow::Clip);
        let no_ratio = s.aspect_ratio.is_none() && !s.leaf_sizing.is_replaced();
        let mut deferred = automatic
            && base.is_some_and(|b| {
                specified.is_some_and(|sp| sp == b || (no_ratio && sp <= b))
                    || (no_ratio && metrics.max[axis].is_some_and(|m| m - metrics.edges[axis] <= b))
            });
        let base = base.or_else(|| {
            let transferred = transfer_cross
                .filter(|_| keywords.basis().is_none() && keywords.preferred(axis).is_none())
                .and_then(|v| metrics.ratio(s, axis, v))
                .map(|v| (v - metrics.edges[axis]).max(ZERO));
            if transferred.is_some() && automatic && empty_box {
                deferred = true;
            }
            transferred
        });
        let needs_min_kw = s.min_size[axis].is_intrinsic_keyword();
        let needs_max_kw = s.max_size[axis].is_intrinsic_keyword();
        if needs_min_kw || needs_max_kw {
            deferred = false;
        }
        Ok(Self {
            node,
            metrics,
            keywords,
            axis,
            margin,
            auto,
            align,
            stretch,
            single_line: parent.flex_wrap == FlexWrap::Nowrap,
            base,
            basis_definite: base.is_some(),
            minimum: (!automatic && !needs_min_kw)
                .then_some(metrics.min[axis] - metrics.edges[axis]),
            deferred,
            cross,
            cross_size_suggestion: transfer_cross,
            natural: ZERO,
            baseline: ZERO,
            natural_cross: false,
            relative: s.position == Position::Relative,
            clips_overflow: s.overflow[0] != Overflow::Visible
                || s.overflow[1] != Overflow::Visible,
            final_id: None,
        })
    }
    pub fn supply_content(&mut self, s: &BoxStyle, min: U, max: U, replaced: bool) {
        let a = self.axis;
        let edges = self.metrics.edges[a];
        self.base.get_or_insert((max - edges).max(ZERO));
        if self.minimum.is_none() {
            let cross = 1 - a;
            let mut suggestion = min;
            if let Some(lower) = self.metrics.ratio(s, a, self.metrics.min[cross]) {
                suggestion = suggestion.max(lower);
            }
            // Chrome preserves the content minimum for parallel,
            // non-replaced row items with a definite cross size.
            let cross_max_caps_content = replaced || a != 0 || self.cross_size_suggestion.is_none();
            if let Some(upper) = self.metrics.max[cross]
                .filter(|_| cross_max_caps_content)
                .and_then(|max| self.metrics.ratio(s, a, max.max(self.metrics.min[cross])))
            {
                suggestion = suggestion.min(upper);
            }
            if let Some(transferred) = self
                .cross_size_suggestion
                .and_then(|v| self.metrics.ratio(s, a, v))
            {
                suggestion = if replaced {
                    suggestion.min(transferred)
                } else {
                    suggestion.max(transferred)
                };
            }
            suggestion = suggestion
                .min(self.metrics.size[a].unwrap_or(U::MAX))
                .min(self.metrics.max[a].unwrap_or(U::MAX));
            self.minimum = Some((suggestion - edges).max(ZERO));
        }
    }
    pub fn target(&self, s: &BoxStyle) -> FlexItem {
        FlexItem {
            base: self.base.unwrap(),
            min: self.minimum.unwrap_or(ZERO),
            max: self.metrics.max[self.axis].unwrap_or(U::MAX) - self.metrics.edges[self.axis],
            grow: s.flex_grow,
            shrink: s.flex_shrink,
        }
    }
    pub fn margin_sum(&self, c: &Container, a: usize) -> i64 {
        let [i, j] = c.sides(a);
        i64::from(self.margin[i].raw()) + i64::from(self.margin[j].raw())
    }
    pub fn stretched(&self, c: &Container, line: U) -> U {
        self.metrics.clamp(
            1 - self.axis,
            unit(i64::from(line.raw()) - self.margin_sum(c, 1 - c.main)),
        )
    }
    /// The fit-content offer in the cross axis, whatever an earlier probe fixed.
    pub fn cross_offer(&self, c: &Container) -> Option<U> {
        c.inner[1 - c.main].map(|v| unit(i64::from(v.raw()) - self.margin_sum(c, 1 - c.main)))
    }
    pub fn base_space(&self, s: &BoxStyle, c: &Container, env: EnvRevision) -> ConstraintSpace {
        let swap = usize::from(vertical(s.writing) != vertical(c.writing));
        let item_basis = c.item_basis();
        let mut space = ConstraintSpace {
            writing: s.writing,
            env,
            new_formatting_context: true,
            percent_basis: [item_basis[swap], item_basis[1 ^ swap]],
            ..Default::default()
        };
        let b = 1 - self.axis;
        let cross = self.cross.or_else(|| {
            (self.stretch && self.single_line && c.definite[1 - c.main])
                .then(|| self.stretched(c, c.inner[1 - c.main].unwrap()))
        });
        if let Some(v) = cross {
            space.fixed[b] = Some((v, Definite(true)));
            space.available[b] = Available::Definite(v);
        } else if let Some(v) = c.inner[1 - c.main] {
            space.ignore_own_size[b] = b == 0;
            space.available[b] =
                Available::Definite(unit(i64::from(v.raw()) - self.margin_sum(c, 1 - c.main)));
        }
        space
    }
    #[inline]
    pub fn fit_inline_question(
        &self,
        s: &BoxStyle,
        c: &Container,
        ctx: &StepContext<'_>,
        env: EnvRevision,
        probe_ratio_minimum: bool,
    ) -> Option<(U, Question)> {
        let stretch_is_definite = self.stretch && self.single_line && c.definite[1 - c.main];
        if self.axis != 1
            || self.cross.is_some()
            || stretch_is_definite
            || (self.stretch && !probe_ratio_minimum)
        {
            return None;
        }
        let preferred_ratio_cross = self.metrics.size[1].is_some() && s.aspect_ratio.is_some();
        if preferred_ratio_cross != probe_ratio_minimum {
            return None;
        }
        self.fit_inline_question_slow(s, c, ctx, env, probe_ratio_minimum)
    }
    #[cold]
    #[inline(never)]
    fn fit_inline_question_slow(
        &self,
        s: &BoxStyle,
        c: &Container,
        ctx: &StepContext<'_>,
        env: EnvRevision,
        probe_ratio_minimum: bool,
    ) -> Option<(U, Question)> {
        let mut space = self.base_space(s, c, env);
        // A definite preferred main size supplies the final cross size
        // through the ratio, but the content probe needs its own width.
        space.ignore_own_size[0] = probe_ratio_minimum;
        let Available::Definite(offer) = space.available[0] else {
            return None;
        };
        Some((
            offer,
            Question {
                node: self.node,
                solver: solver(s),
                kind: QuestionKind::Intrinsic(intrinsic_input(ctx.tree, self.node, &space)),
            },
        ))
    }
    pub fn fitted_inline(&self, available: U, sizes: MinMaxSizes) -> U {
        self.metrics.clamp(
            0,
            keyword_size(
                self.keywords
                    .preferred(0)
                    .unwrap_or(IntrinsicSizeKeyword::FitContent),
                available,
                sizes,
            ),
        )
    }

    /// Resolve the authored inline size before the automatic minimum caps its suggestion.
    pub fn resolve_inline_keywords(&mut self, s: &BoxStyle, offer: U, sizes: MinMaxSizes) {
        if let Some(kw) = s.min_size[0].intrinsic_keyword() {
            if let Some(v) = kw.evaluate(sizes, Some(offer)) {
                self.metrics.min[0] = self.metrics.min[0].max(v);
                if self.axis == 0 {
                    self.minimum = Some((self.metrics.min[0] - self.metrics.edges[0]).max(ZERO));
                }
            }
        }
        if let Some(kw) = s.max_size[0].intrinsic_keyword() {
            if let Some(v) = kw.evaluate(sizes, Some(offer)) {
                self.metrics.max[0] = Some(self.metrics.max[0].map_or(v, |m| m.min(v)));
            }
        }
        let preferred = self
            .keywords
            .preferred(0)
            .map(|k| keyword_size(k, offer, sizes));
        if let Some(value) = preferred {
            self.metrics.size[0] = Some(value);
        }
        let basis = match self.keywords.basis() {
            Some(keyword) => Some(keyword_size(keyword, offer, sizes)),
            None if s.flex_basis == LengthValue::Auto => preferred,
            None => None,
        };
        if let Some(value) = basis {
            self.base = Some((value - self.metrics.edges[0]).max(ZERO));
        }
    }
    pub fn content_question(
        &self,
        s: &BoxStyle,
        c: &Container,
        ctx: &StepContext<'_>,
        env: EnvRevision,
        fitted_inline: Option<U>,
    ) -> Question {
        let mut space = self.base_space(s, c, env);
        space.ignore_own_bounds[self.axis] = self.base.is_none()
            && (s.min_size[self.axis] != LengthValue::Auto
                || s.max_size[self.axis] != LengthValue::Auto);
        if let Some(inline) = fitted_inline {
            space.fixed[0] = Some((inline, Definite(true)));
            space.available[0] = Available::Definite(inline);
        }
        let kind = if self.axis == 0 {
            space.ignore_own_size[0] =
                self.metrics.size[0].is_some() || s.size[0].is_intrinsic_keyword();
            space.ignore_own_bounds[0] = space.ignore_own_bounds[0]
                || s.min_size[0].is_intrinsic_keyword()
                || s.max_size[0].is_intrinsic_keyword();
            // A ratio-only replaced item needs the available main size to
            // resolve its content basis (CSS Flexbox 1 §9.2, step 3E).
            if let Some(width) = c.inner[0].filter(|_| {
                c.main == 0
                    && c.definite[0]
                    && self.base.is_none()
                    && s.leaf_sizing.is_replaced()
                    && !s.min_size[0].is_intrinsic_keyword()
                    && !s.max_size[0].is_intrinsic_keyword()
            }) {
                let offer = unit(i64::from(width.raw()) - self.margin_sum(c, 0));
                space.available[0] = Available::Definite(offer.max(ZERO));
                QuestionKind::Measure(space)
            } else {
                QuestionKind::Intrinsic(intrinsic_input(ctx.tree, self.node, &space))
            }
        } else {
            space.ignore_own_size[1] = true;
            QuestionKind::Measure(space)
        };
        Question {
            solver: solver(s),
            node: self.node,
            kind,
        }
    }
    pub fn has_keywords(&self, s: &BoxStyle, axis: usize) -> bool {
        self.keywords != FlexItemKeywords::default()
            || s.min_size[axis].is_intrinsic_keyword()
            || s.max_size[axis].is_intrinsic_keyword()
    }

    pub fn read_content(&mut self, ctx: &StepContext<'_>, offer: Available, c: &Container) {
        let s = ctx.tree.style(self.node);
        match child_answer(ctx) {
            FrameAnswer::Intrinsic(sizes) => {
                if self.has_keywords(s, 0) {
                    let available = c.inner[0].map_or(sizes.max_content, |v| {
                        unit(i64::from(v.raw()) - self.margin_sum(c, 0))
                    });
                    self.resolve_inline_keywords(s, available, sizes);
                }
                self.supply_content(
                    s,
                    sizes.min_content,
                    if offer == Available::MinContent {
                        sizes.min_content
                    } else {
                        sizes.max_content
                    },
                    s.leaf_sizing.is_replaced(),
                );
            }
            FrameAnswer::Layout(id) => {
                let size = dimensions(ctx.arena.with(id, |f| f.size), s.writing)[self.axis];
                if s.leaf_sizing.is_replaced()
                    && (s.min_size[self.axis].is_intrinsic_keyword()
                        || s.max_size[self.axis].is_intrinsic_keyword())
                {
                    if s.min_size[self.axis].is_intrinsic_keyword() {
                        self.metrics.min[self.axis] = self.metrics.min[self.axis].max(size);
                        self.minimum = Some(
                            (self.metrics.min[self.axis] - self.metrics.edges[self.axis]).max(ZERO),
                        );
                    }
                    if s.max_size[self.axis].is_intrinsic_keyword() {
                        self.metrics.max[self.axis] =
                            Some(self.metrics.max[self.axis].map_or(size, |m| m.min(size)));
                    }
                }
                self.supply_content(s, size, size, s.leaf_sizing.is_replaced());
            }
        }
    }
    /// The hypothetical cross size of an item in a wrapping column (Flexbox §9.4).
    pub fn wrapped_cross_fit(
        &self,
        style: &BoxStyle,
        c: &Container,
        tree: &dyn LayoutTree,
        parent: &ConstraintSpace,
        kind: &mut QuestionKind,
    ) -> Option<Available> {
        if self.single_line || self.axis != 1 {
            return None;
        }
        let measure_stretch = self.stretch && matches!(kind, QuestionKind::Measure(_));
        let (QuestionKind::Measure(space) | QuestionKind::Layout(space)) = kind else {
            unreachable!()
        };
        let offer = if style.aspect_ratio.is_some()
            && style.size[0] == LengthValue::Auto
            && c.inner[0].is_none()
            && parent.available[0] == Available::MaxContent
        {
            // Intrinsic line widths precede transfer from the flexed height.
            space.fixed[1] = None;
            space.ignore_own_size[0] = false;
            Available::MaxContent
        } else if !self.stretch
            && style.aspect_ratio.is_none()
            && style.size[0] == LengthValue::Auto
        {
            let offer = self.cross_offer(c)?;
            // Fit the item at its used main size, including an indefinite flex basis.
            space.fixed[1].as_mut()?.1 = Definite(true);
            space.ignore_own_size[0] = true;
            Available::Definite(offer)
        } else if measure_stretch
            && space.fixed[0].is_none()
            && matches!(space.available[0], Available::Definite(_))
        {
            space.available[0]
        } else {
            return None;
        };
        *kind = QuestionKind::Intrinsic(intrinsic_input(tree, self.node, space));
        Some(offer)
    }

    #[inline(never)]
    pub fn layout_question(
        &self,
        s: &BoxStyle,
        c: &Container,
        env: EnvRevision,
        main: U,
        stretch: Option<(U, bool)>,
        measure: bool,
        ratio_content_floor: bool,
    ) -> Question {
        let mut space = self.base_space(s, c, env);
        let a = self.axis;
        let b = 1 - a;
        let main = main + self.metrics.edges[a];
        space.fixed[a] = Some((main, Definite(c.definite[c.main] || self.basis_definite)));
        space.available[a] = Available::Definite(main);
        space.fixed[b] = stretch
            .map(|(v, d)| (self.stretched(c, v), Definite(d)))
            .or_else(|| {
                self.cross
                    .filter(|_| !self.transfers_flexed_height(s))
                    .or_else(|| {
                        // Flexbox §9.4 measures the hypothetical cross size
                        // with the used main size. A ratio-dependent auto
                        // size can grow to its content floor (Sizing
                        // 4 §4.3), so pass the main size and let it measure.
                        self.metrics
                            .ratio(s, b, main)
                            .filter(|_| !ratio_content_floor)
                            .map(|v| self.metrics.clamp(b, v))
                    })
                    .map(|v| (v, Definite(true)))
            });
        if let Some((v, _)) = space.fixed[b] {
            space.available[b] = Available::Definite(v);
        } else if b == 0 && space.available[b] != Available::MinContent {
            // An auto cross size without a ratio is fit-content.
            space.ignore_own_size[b] = !ratio_content_floor;
        }
        let kind = if measure {
            QuestionKind::Measure(space)
        } else {
            QuestionKind::Layout(space)
        };
        Question {
            solver: solver(s),
            node: self.node,
            kind,
        }
    }

    pub fn uses_ratio_content_floor(&self, s: &BoxStyle) -> bool {
        let cross = 1 - self.axis;
        s.aspect_ratio.is_some()
            && !self.transfers_flexed_height(s)
            && s.size[cross] == LengthValue::Auto
            && s.min_size[cross] == LengthValue::Auto
            && matches!(s.overflow[cross], Overflow::Visible | Overflow::Clip)
    }

    fn transfers_flexed_height(&self, style: &BoxStyle) -> bool {
        // The fitted inline size serves the main-size probe. A column item
        // with no resolved preferred size on either axis transfers its final
        // flexed block size through the aspect ratio for cross placement.
        self.axis == 1
            && style.aspect_ratio.is_some()
            && self.metrics.size == [None; 2]
            && self.keywords.preferred(0).is_none()
            && self.keywords.preferred(1).is_none()
    }
}

pub(crate) fn child_answer(ctx: &StepContext<'_>) -> FrameAnswer {
    match ctx.child {
        Some(Ok(answer)) => answer,
        _ => unreachable!("a flex child refusal ends the job before its parent resumes"),
    }
}

fn keyword_size(keyword: IntrinsicSizeKeyword, offer: U, sizes: MinMaxSizes) -> U {
    match keyword {
        IntrinsicSizeKeyword::MinContent => sizes.min_content,
        IntrinsicSizeKeyword::MaxContent => sizes.max_content,
        IntrinsicSizeKeyword::FitContent => offer.min(sizes.max_content).max(sizes.min_content),
    }
}

fn min_h_unbounded(s: &BoxStyle, calc: &CalcTable) -> bool {
    matches!(
        resolve_length(s.min_size[1], None, calc),
        Ok(None) | Ok(Some(ZERO))
    )
}

#[inline]
pub(crate) fn non_scrolling_overflow(s: &BoxStyle) -> bool {
    matches!(
        s.overflow[0],
        Overflow::Visible | Overflow::Clip | Overflow::Hidden
    ) && matches!(
        s.overflow[1],
        Overflow::Visible | Overflow::Clip | Overflow::Hidden
    ) && s.gutter_extent(0) == ZERO
        && s.gutter_extent(1) == ZERO
}

#[inline(never)]
pub(crate) fn natural_height_item(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
    s: &BoxStyle,
) -> bool {
    let gen = tree.natural_gen();
    if s.size[1] == LengthValue::Auto && tree.hints(node).unproven_natural_height == 0 {
        return true;
    }
    if let Some(g) = gen {
        if let Some(cached) = arena.natural_flag(node, g, 0) {
            return cached;
        }
    }
    let result = s.writing.mode == WritingMode::HorizontalTb
        && s.aspect_ratio.is_none()
        && s.size[1] == LengthValue::Auto
        && min_h_unbounded(s, tree.calc_table())
        && s.max_size[1] == LengthValue::Auto
        && if tree.has_measured_leaf(node) {
            tree.leaf_source(node)
                .flatten()
                .is_some_and(|src| src.natural_block_is_final())
        } else {
            let mut budget = 64u16;
            natural_row(tree, arena, gen, node, s, 12, &mut budget)
        };
    if let Some(g) = gen {
        arena.set_natural_flag(node, g, 0, result);
    }
    result
}

/// Whether a container is guaranteed to produce the exact same fragment when laid out
/// at its natural block size (`fixed[1] = None`) as when laid out with that height fixed
/// (`fixed[1] = Some((natural, Definite(true)))`): no block-axis percentage or calc in
/// its subtree, horizontal block or single-line flex flow, visible overflow, no
/// fragmentation, and every participating child is either independent of parent height,
/// an absolute leaf/empty box contained by a relative parent, or recursively such a
/// container.
fn row_track_independent(track: &GridTrackSize, calc: &CalcTable) -> bool {
    match track {
        GridTrackSize::Auto | GridTrackSize::MinContent | GridTrackSize::MaxContent => true,
        GridTrackSize::Length(v) | GridTrackSize::FitContent(v) => !v.reads_basis(calc),
        GridTrackSize::MinLength([a, b]) => !a.reads_basis(calc) && !b.reads_basis(calc),
        GridTrackSize::MinMax(pair) => {
            row_track_independent(&pair.0, calc) && row_track_independent(&pair.1, calc)
        }
        GridTrackSize::Fr(_) => false,
    }
}

fn natural_grid(tree: &dyn LayoutTree, node: NodeKey, s: &BoxStyle, calc: &CalcTable) -> bool {
    if s.display != Display::Grid
        || !matches!(s.position, Position::Static | Position::Relative)
        || s.float != FloatSide::None
        || s.writing.mode != WritingMode::HorizontalTb
        || s.aspect_ratio.is_some()
        || s.size[1] != LengthValue::Auto
        || !min_h_unbounded(s, calc)
        || s.max_size[1] != LengthValue::Auto
        || !non_scrolling_overflow(s)
        || s.columns.is_some()
        || s.grid_container.auto_repeat[1].is_some()
        || s.gap[1].reads_basis(calc)
        || !tree.text(node).is_empty()
        || tree.text_style(node).properties.is_some()
    {
        return false;
    }
    let deps = tree.deps(node);
    if deps.percentage[1] != 0 || deps.calc[1] != 0 {
        return false;
    }
    s.grid.rows.iter().all(|t| row_track_independent(t, calc))
        && s.grid_container.auto_tracks[1]
            .iter()
            .all(|t| row_track_independent(t, calc))
}

fn natural_row(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    gen: Option<u64>,
    node: NodeKey,
    s: &BoxStyle,
    depth: u8,
    budget: &mut u16,
) -> bool {
    let calc = tree.calc_table();
    if s.display == Display::Grid {
        return natural_grid(tree, node, s, calc);
    }
    let is_flex = s.display == Display::Flex
        && (s.flex_wrap == FlexWrap::Nowrap
            || matches!(
                s.flex_direction,
                FlexDirection::Row | FlexDirection::RowReverse
            ));
    if depth == 0
        || (s.display != Display::Block && !is_flex)
        || !matches!(s.position, Position::Static | Position::Relative)
        || s.float != FloatSide::None
        || s.writing.mode != WritingMode::HorizontalTb
        || s.aspect_ratio.is_some()
        || s.size[1] != LengthValue::Auto
        || !min_h_unbounded(s, calc)
        || s.max_size[1] != LengthValue::Auto
        || !non_scrolling_overflow(s)
        || s.columns.is_some()
        || !tree.text(node).is_empty()
        || tree.text_style(node).properties.is_some()
    {
        return false;
    }
    let deps = tree.deps(node);
    if deps.percentage[1] != 0 || deps.calc[1] != 0 {
        return false;
    }
    let children = tree.children(node);
    if children.is_empty() {
        return true;
    }
    if children.len() > usize::from(*budget) {
        return false;
    }
    *budget -= children.len() as u16;
    let col_flex = is_flex
        && matches!(
            s.flex_direction,
            FlexDirection::Column | FlexDirection::ColumnReverse
        );
    for &c in children {
        let cs = tree.style(c);
        if cs.display == Display::None {
            continue;
        }
        if cs.float != FloatSide::None || cs.writing.mode != WritingMode::HorizontalTb {
            return false;
        }
        if cs.position == Position::Absolute {
            if s.position != Position::Relative
                || !(tree.has_measured_leaf(c)
                    || (tree.children(c).is_empty() && tree.text(c).is_empty()))
            {
                return false;
            }
            continue;
        }
        if !matches!(cs.position, Position::Static | Position::Relative) {
            return false;
        }
        if col_flex && cs.flex_basis != LengthValue::Auto {
            return false;
        }
        let child_ok = if tree.has_measured_leaf(c) {
            tree.leaf_source(c).flatten().is_some_and(|src| {
                cs.aspect_ratio.is_none()
                    && (cs.size[1] == LengthValue::Auto
                        || matches!(resolve_length(cs.size[1], None, calc), Ok(Some(v)) if v >= ZERO))
                    && min_h_unbounded(cs, calc)
                    && cs.max_size[1] == LengthValue::Auto
                    && src.natural_block_is_final()
            })
        } else if tree.children(c).is_empty() && tree.text(c).is_empty() {
            let cdeps = tree.deps(c);
            cdeps.percentage[1] == 0
                && cdeps.calc[1] == 0
                && non_scrolling_overflow(cs)
                && cs.columns.is_none()
                && matches!(cs.display, Display::Block | Display::Flex | Display::Grid)
                && (cs.aspect_ratio.is_none()
                    || (col_flex
                        && cs.size[0] != LengthValue::Auto
                        && cs.size[1] == LengthValue::Auto
                        && min_h_unbounded(cs, calc)))
        } else {
            cs.aspect_ratio.is_none()
                && cs.size[1] == LengthValue::Auto
                && min_h_unbounded(cs, calc)
                && cs.max_size[1] == LengthValue::Auto
                && match gen.and_then(|g| arena.natural_flag(c, g, 0)) {
                    Some(true) => true,
                    _ => {
                        let ok = natural_row(tree, arena, gen, c, cs, depth - 1, budget);
                        if ok {
                            if let Some(g) = gen {
                                arena.set_natural_flag(c, g, 0, true);
                            }
                        }
                        ok
                    }
                }
        };
        if !child_ok {
            return false;
        }
    }
    true
}

#[inline]
pub(crate) fn natural_fragment_matches(
    arena: &FragmentArena,
    id: FragmentId,
    target: U,
    style: &BoxStyle,
) -> bool {
    arena.with(id, |frag| {
        target == frag.size.height
            && frag.proof != HeightProof::Unproved
            && frag.out_of_flow.is_empty()
            && (frag.scroll.is_none() || non_scrolling_overflow(style))
    })
}

#[inline]
pub(crate) fn natural_width_fragment_matches(
    arena: &FragmentArena,
    id: FragmentId,
    target: U,
    style: &BoxStyle,
) -> bool {
    arena.with(id, |frag| {
        target == frag.size.width
            && frag.out_of_flow.is_empty()
            && (frag.scroll.is_none() || non_scrolling_overflow(style))
    })
}

/// Whether laying out `node` with `available[0] = MaxContent, fixed[0] = None` produces
/// the same fragment as laying it out with `fixed[0] = Some(natural_width)` (no inline
/// percentages/calcs, no aspect ratio, horizontal flex/leaf/empty tree).
#[inline(never)]
pub(crate) fn natural_width_item(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
    s: &BoxStyle,
) -> bool {
    let gen = tree.natural_gen();
    if let Some(g) = gen {
        if let Some(cached) = arena.natural_flag(node, g, 1) {
            return cached;
        }
    }
    let result = compute_natural_width_item(tree, arena, gen, node, s);
    if let Some(g) = gen {
        arena.set_natural_flag(node, g, 1, result);
    }
    result
}

fn compute_natural_width_item(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    gen: Option<u64>,
    node: NodeKey,
    s: &BoxStyle,
) -> bool {
    if s.writing.mode != WritingMode::HorizontalTb
        || s.aspect_ratio.is_some()
        || s.size[0] != LengthValue::Auto
        || !(s.min_size[0] == LengthValue::Auto || s.min_size[0].is_zero_px())
        || s.max_size[0] != LengthValue::Auto
        || !non_scrolling_overflow(s)
        || s.columns.is_some()
        || !matches!(s.position, Position::Static | Position::Relative)
        || s.float != FloatSide::None
    {
        return false;
    }
    if tree.has_measured_leaf(node) {
        return !s.leaf_sizing.is_replaced()
            && !matches!(s.leaf_sizing, LeafSizing::Block { .. })
            && tree
                .leaf_source(node)
                .flatten()
                .is_some_and(|src| src.natural_block_is_final());
    }
    if !tree.text(node).is_empty() || tree.text_style(node).properties.is_some() {
        return false;
    }
    let deps = tree.deps(node);
    if deps.percentage[0] != 0 || deps.calc[0] != 0 {
        return false;
    }
    let children = tree.children(node);
    if children.is_empty() {
        return matches!(s.display, Display::Block | Display::Flex);
    }
    let calc = tree.calc_table();
    if s.display != Display::Flex || s.flex_wrap != FlexWrap::Nowrap || s.gap[0].reads_basis(calc) {
        return false;
    }
    let mut budget = 64u16;
    natural_width_flex(tree, arena, gen, node, s, 12, &mut budget)
}

// Descendant eligibility allows a fixed-width flex child; the item predicate requires auto width.
const WIDTH_DESCENDANTS: u8 = 2;

fn natural_width_flex(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    gen: Option<u64>,
    node: NodeKey,
    s: &BoxStyle,
    depth: u8,
    budget: &mut u16,
) -> bool {
    let children = tree.children(node);
    if depth == 0 || children.len() > usize::from(*budget) {
        return false;
    }
    *budget -= children.len() as u16;
    let calc = tree.calc_table();
    let is_row = matches!(
        s.flex_direction,
        FlexDirection::Row | FlexDirection::RowReverse
    );
    for &c in children {
        let cs = tree.style(c);
        if cs.display == Display::None {
            continue;
        }
        if cs.display == Display::Contents
            || !matches!(cs.position, Position::Static | Position::Relative)
            || cs.float != FloatSide::None
            || cs.writing.mode != WritingMode::HorizontalTb
            || cs.aspect_ratio.is_some()
            || has_item_keywords(cs)
            || !non_scrolling_overflow(cs)
            || cs.columns.is_some()
            || (is_row && cs.flex_basis != LengthValue::Auto)
        {
            return false;
        }
        let ok = if tree.has_measured_leaf(c) {
            !cs.leaf_sizing.is_replaced()
                && !matches!(cs.leaf_sizing, LeafSizing::Block { .. })
                && tree
                    .leaf_source(c)
                    .flatten()
                    .is_some_and(|src| src.natural_block_is_final())
        } else if tree.children(c).is_empty() && tree.text(c).is_empty() {
            matches!(cs.display, Display::Block | Display::Flex)
        } else {
            cs.display == Display::Flex
                && cs.flex_wrap == FlexWrap::Nowrap
                && !cs.gap[0].reads_basis(calc)
                && tree.text(c).is_empty()
                && tree.text_style(c).properties.is_none()
                && match gen.and_then(|g| arena.natural_flag(c, g, WIDTH_DESCENDANTS)) {
                    Some(true) => true,
                    _ => {
                        let ok = natural_width_flex(tree, arena, gen, c, cs, depth - 1, budget);
                        if ok {
                            if let Some(g) = gen {
                                arena.set_natural_flag(c, g, WIDTH_DESCENDANTS, true);
                            }
                        }
                        ok
                    }
                }
        };
        if !ok {
            return false;
        }
    }
    true
}

#[cfg(test)]
#[path = "item_tests.rs"]
mod tests;
