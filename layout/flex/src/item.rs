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
        percent_basis: [0, 1].map(|a| {
            let basis = if a == 0 {
                space.padding_basis()
            } else {
                space.percent_basis[1]
            };
            basis.filter(|_| deps.percentage[a] != 0 || deps.calc[a] != 0)
        }),
        definite_block: space.fixed[1]
            .filter(|v| v.1 .0 && reads_block)
            .map(|v| v.0),
        // Orthogonal probes use the container's inline basis for padding.
        // The caller applies inline bounds using the child's own axis.
        ignore_inline_bounds: space.ignore_own_bounds[0] || space.orthogonal_flow,
        ..space.intrinsic_input(tree.epoch(node))
    }
}

/// Before `Item::new` merges preferred sizes with flex-specific keywords,
/// both representations can require intrinsic measurement.
pub(crate) fn has_item_keywords(s: &BoxStyle) -> bool {
    s.flex_item_keywords != FlexItemKeywords::default()
        || s.uses_intrinsic_keyword(0)
        || s.size[1].is_intrinsic_keyword()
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
    pub stretch_bound: bool,
    single_line: bool,
    ratio_inline_bounds: bool,
    needs_inline_fit: bool,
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
        let mut metrics = BoxMetrics::new(s, [basis[swap], basis[1 ^ swap]], basis[0], calc, None)?;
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
        let auto = s.margin.map(|v| v == LengthValue::Auto);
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
        let specified = metrics.size[axis].map(|v| v - metrics.edges[axis]);
        let base = explicit.or_else(|| {
            (s.flex_basis == LengthValue::Auto && keywords.basis().is_none())
                .then_some(specified)
                .flatten()
        });
        let measure_cross = leaf_fits_bounds(s, other);
        let cross = if measure_cross {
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
        let automatic = s.automatic_content_minimum(axis);
        let no_ratio = s.aspect_ratio.is_none() && !s.leaf_sizing.is_replaced();
        let mut deferred = automatic
            && base.is_some_and(|b| {
                specified.is_some_and(|sp| sp == b || (no_ratio && sp <= b))
                    || (no_ratio && metrics.max[axis].is_some_and(|m| m - metrics.edges[axis] <= b))
            });
        let ratio_block = axis == 1 && metrics.has_ratio() && !s.leaf_sizing.is_replaced();
        let ratio_inline_bounds = ratio_block && s.has_intrinsic_bounds(0);
        // A definite cross size supplies the main limits directly unless
        // fitting an inline bound can change it.
        let transfer_main_limits = ratio_block
            && c.main == 1
            && s.has_intrinsic_bounds(1)
            && (ratio_inline_bounds || keywords.preferred(1).is_none());
        let fit_column =
            c.main == 1 && (cross.is_some() || s.max_size[1].is_stretch() && specified.is_some());
        let fit_cross_bounds = c.main == 1
            && axis == 1
            && no_ratio
            && (stretch || cross.is_some())
            && s.has_intrinsic_bounds(0);
        let needs_inline_fit = fit_cross_bounds
            || ratio_inline_bounds
                && (stretch || s.min_size[0].is_intrinsic_keyword() || fit_column)
            || transfer_main_limits && (ratio_inline_bounds || transfer_cross.is_none());
        let base = base.or_else(|| {
            // An intrinsic bound can change the width that supplies the basis.
            let transferred = transfer_cross
                .filter(|_| !measure_cross && !needs_inline_fit)
                .filter(|_| keywords.basis().is_none() && keywords.preferred(axis).is_none())
                .and_then(|v| metrics.ratio(s, axis, v))
                .map(|v| (v - metrics.edges[axis]).max(ZERO));
            if transferred.is_some() && automatic && empty_box {
                deferred = true;
            }
            transferred
        });
        let mut item = Self {
            node,
            metrics,
            keywords,
            axis,
            margin,
            auto,
            align,
            stretch,
            stretch_bound: s.min_size[other].is_stretch() || s.max_size[other].is_stretch(),
            single_line: parent.flex_wrap == FlexWrap::Nowrap,
            ratio_inline_bounds,
            needs_inline_fit,
            base,
            basis_definite: base.is_some(),
            minimum: (!automatic && !s.min_size[axis].is_intrinsic_keyword())
                .then_some(metrics.min[axis] - metrics.edges[axis]),
            deferred: deferred && !s.has_intrinsic_bounds(axis),
            cross,
            cross_size_suggestion: transfer_cross,
            natural: ZERO,
            baseline: ZERO,
            natural_cross: false,
            relative: s.position == Position::Relative,
            clips_overflow: s.overflow[0] != Overflow::Visible
                || s.overflow[1] != Overflow::Visible,
            final_id: None,
        };
        item.fit_orthogonal_preference(s, c, ZERO);
        if let Some(inline) =
            transfer_cross.filter(|_| transfer_main_limits && !ratio_inline_bounds)
        {
            item.fit_block_limits(s, inline);
        }
        Ok(item)
    }

    /// For an orthogonal row item the preferred block size supplies the
    /// intrinsic inline bounds. Fit the cross size to them before transferring
    /// it back to the main axis. An automatic cross size can grow to fit content.
    fn fit_orthogonal_preference(&mut self, s: &BoxStyle, c: &Container, floor: U) -> bool {
        if self.axis != 1 || c.main != 0 || s.leaf_sizing.is_replaced() {
            return false;
        }
        let Some(from_main) =
            self.metrics.size[1].and_then(|v| self.metrics.ratio(s, 0, self.metrics.clamp(1, v)))
        else {
            return false;
        };
        let bounds = [self.metrics.min[0], self.metrics.max[0].unwrap_or(U::MAX)];
        let [min, max] = MinMaxSizes::fixed(from_main).inline_limits(s, bounds, None, false);
        let inline = self
            .cross_size_suggestion
            .unwrap_or(from_main)
            .max(floor)
            .min(max)
            .max(min);
        self.cross_size_suggestion = Some(inline);
        self.fit_block_limits(s, inline);
        true
    }

    // Flex distribution takes a content minimum and basis. The maximum
    // stays a border-box size until the item supplies its flex target.
    fn fit_block_limits(&mut self, s: &BoxStyle, inline: U) -> Option<U> {
        let block = self.metrics.ratio(s, 1, inline)?.max(self.metrics.edges[1]);
        let content = block - self.metrics.edges[1];
        if s.min_size[1].is_intrinsic_keyword() {
            self.minimum = Some(content);
        }
        if s.max_size[1].is_intrinsic_keyword() {
            self.metrics.max[1] = Some(block);
        }
        Some(content)
    }

    // Non-replaced ratio items transfer their block limits from the fitted inline size.
    fn measures_main_limits(&self, style: &BoxStyle) -> bool {
        self.axis == 0 || !self.metrics.has_ratio() || style.leaf_sizing.is_replaced()
    }

    pub fn needs_base_measurement(&self, style: &BoxStyle) -> bool {
        self.base.is_none()
            || (self.minimum.is_none() && !self.deferred)
            || (style.max_size[self.axis].is_intrinsic_keyword()
                && self.measures_main_limits(style))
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
    /// The line can be larger than the container used to measure the item.
    /// Reapply its limits to the preferred size before placing it on that line.
    pub fn fit_line_limits(&mut self, style: &BoxStyle, c: &Container, line: U) -> U {
        let b = 1 - self.axis;
        let room =
            unit(i64::from(line.raw()) - self.margin_sum(c, 1 - c.main)).max(self.metrics.edges[b]);
        if style.min_size[b].is_stretch() {
            self.metrics.min[b] = room;
        }
        if style.max_size[b].is_stretch() {
            self.metrics.max[b] = Some(room);
        }
        self.cross = self.metrics.size[b]
            .or(self.cross)
            .map(|v| self.metrics.clamp(b, v));
        room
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
            orthogonal_flow: swap != 0,
            ..Default::default()
        };
        let b = 1 - self.axis;
        if self.stretch_bound && c.definite[1 - c.main] {
            space.stretch_fit[b] = self.cross_offer(c);
        }
        let cross = self.cross.or_else(|| {
            (self.stretch && self.single_line && c.definite[1 - c.main])
                .then(|| self.stretched(c, c.inner[1 - c.main].unwrap()))
        });
        if let Some(v) = cross {
            space.fixed[b] = Some((v, Definite(true)));
            space.available[b] = Available::Definite(v);
        } else if let Some(v) = c.inner[1 - c.main] {
            space.ignore_own_size[b] = b == 0 && !s.leaf_sizing.is_replaced();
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
        minimum_only: bool,
    ) -> Option<(U, Question, bool)> {
        if self.axis != 1 || leaf_fits_bounds(s, 0) {
            return None;
        }
        let fixed =
            self.cross.is_some() || self.stretch && self.single_line && c.definite[1 - c.main];
        if fixed && c.main == 0 && self.metrics.size[1].is_some() {
            return None;
        }
        let intrinsic_main = self.orthogonal_main_keyword(s, c);
        let fit = self.needs_inline_fit;
        let probe = !intrinsic_main
            && self.metrics.has_ratio()
            && (self.metrics.size[1].is_some() || fit && (fixed || self.stretch));
        if !intrinsic_main && !fit && (fixed || self.stretch && !probe) {
            return None;
        }
        // A definite main preference still needs a content measurement
        // when either flex limit depends on it.
        if probe {
            let needed = minimum_only
                || c.main == 1 && fit
                || s.has_intrinsic_bounds(1)
                || self.needs_base_measurement(s);
            if s.leaf_sizing.is_replaced() || !needed {
                return None;
            }
        } else if minimum_only {
            return None;
        }
        self.ask_inline_fit(s, c, ctx, env, intrinsic_main, probe)
    }
    #[cold]
    #[inline(never)]
    fn ask_inline_fit(
        &self,
        s: &BoxStyle,
        c: &Container,
        ctx: &StepContext<'_>,
        env: EnvRevision,
        intrinsic_main: bool,
        probe: bool,
    ) -> Option<(U, Question, bool)> {
        let mut space = self.base_space(s, c, env);
        let measure_minimum = self.metrics.has_ratio()
            && self.keywords.preferred(0).is_some()
            && self.uses_inline_content_minimum(s);
        space.ignore_own_size[0] =
            intrinsic_main || probe || self.needs_inline_fit || measure_minimum;
        space.ignore_own_bounds[0] = measure_minimum
            || self.needs_inline_fit
                && !self.ratio_inline_bounds
                && (!self.metrics.has_ratio() || s.min_size[1].is_intrinsic_keyword());
        let offer = match space.available[0] {
            Available::Definite(offer) => offer,
            Available::MaxContent if intrinsic_main => U::MAX,
            _ => return None,
        };
        Some((
            offer,
            Question {
                node: self.node,
                solver: solver(s),
                kind: QuestionKind::Intrinsic(intrinsic_input(ctx.tree, self.node, &space)),
            },
            probe,
        ))
    }
    pub fn inline_preference(&self, available: U, sizes: MinMaxSizes) -> U {
        keyword_size(
            self.keywords
                .preferred(0)
                .unwrap_or(IntrinsicSizeKeyword::FitContent),
            available,
            sizes,
        )
    }
    fn orthogonal_main_keyword(&self, s: &BoxStyle, c: &Container) -> bool {
        self.axis == 1
            && c.main == 0
            && (!self.stretch || !self.single_line)
            && self.metrics.has_ratio()
            && self.keywords.preferred(1).is_some()
            && self.metrics.size[0].is_none()
            && !s.leaf_sizing.is_replaced()
    }
    // An unresolved non-auto preference preserves the content floor
    // before the main limits transfer through the ratio.
    fn uses_inline_content_minimum(&self, s: &BoxStyle) -> bool {
        self.axis == 1
            && (self.keywords.preferred(1).is_some()
                || s.size[1] != LengthValue::Auto && self.metrics.size[1].is_none())
            && s.ratio_can_grow_to_content(0)
    }
    /// A wrapping column measures its intrinsic width and each line before
    /// the line can supply a stretch bound. Main limits already apply.
    pub fn wrapped_column_sizes(
        &self,
        s: &BoxStyle,
        c: &Container,
        sizes: MinMaxSizes,
    ) -> MinMaxSizes {
        if self.single_line
            || c.main != 1
            || self.axis != 1
            || !self.metrics.has_ratio()
            || s.size[0] != LengthValue::Auto
            || self.metrics.size[1].is_some()
            || s.leaf_sizing.is_replaced()
        {
            return sizes;
        }
        if self.stretch_bound {
            sizes.constrained(self.metrics.ratio_inline_limits(s), None, None)
        } else {
            self.fit_to_ratio_limits(s, sizes)
        }
    }
    fn fit_to_ratio_limits(&self, s: &BoxStyle, sizes: MinMaxSizes) -> MinMaxSizes {
        let [min, max] = self.metrics.ratio_inline_limits(s);
        let floor = if self.uses_inline_content_minimum(s) {
            sizes.min_content
        } else {
            self.metrics.edges[0]
        };
        sizes.constrained([min.max(floor), max], None, None)
    }
    pub fn resolve_inline_fit(
        &mut self,
        s: &BoxStyle,
        available: U,
        sizes: MinMaxSizes,
        c: &Container,
        calc: &CalcTable,
    ) -> U {
        if self.orthogonal_main_keyword(s, c) {
            let fitted = self.fit_to_ratio_limits(s, sizes);
            let inline = self
                .metrics
                .clamp(0, self.inline_preference(available, fitted));
            if let Some(block) = self.metrics.ratio(s, 1, inline) {
                self.supply_content(s, block, block, false);
            }
            // Distribution can change the transfer. Keep the original content floor.
            self.cross_size_suggestion = Some(sizes.min_content);
            return self.inline_preference(available, sizes);
        }
        let intrinsic_height = s.min_size[1].is_intrinsic_keyword();
        let defer = c.main == 1 && self.needs_inline_fit && intrinsic_height;
        let (sizes, [mut min, mut max]) = self.fit_inline_keywords(s, available, sizes, defer);
        let m = &self.metrics;
        let mut inline = m.clamp(0, self.inline_preference(available, sizes));
        if self.needs_inline_fit && !m.has_ratio() {
            // In a wrapping column an automatic width sizes the line
            // before stretch alignment can supply a definite target.
            return self.cross_size_suggestion.map_or(inline, |v| m.clamp(0, v));
        }
        let floor = if !self.stretch && s.automatic_content_minimum(0) {
            sizes.min_content
        } else {
            ZERO
        };
        if self.fit_orthogonal_preference(s, c, floor) {
            // The suggestion uses the preferred main size. Probe content at its own fit.
            return inline;
        }
        // A column's fitted content width can supply both its basis and
        // its automatic minimum even when only the maximum is intrinsic.
        if self.needs_inline_fit
            || (self.ratio_inline_bounds && c.main == 1 && self.metrics.size[0].is_none())
        {
            let m = &self.metrics;
            let limit = s.max_size[1];
            if intrinsic_height && !limit.is_stretch() && !limit.reads_basis(calc) {
                // A definite block maximum caps the content measurement
                // before a wider definite or stretched width is applied.
                min = m.constrain_ratio_inline(s, min);
                if c.main == 1 && s.max_size[0].is_intrinsic_keyword() {
                    max = m.constrain_ratio_inline(s, max);
                }
                inline = m.constrain_ratio_inline(s, inline);
            }
            if let Some(cross) = self.cross_size_suggestion {
                inline = cross.min(max).max(min);
                self.basis_definite |= self.base.is_none() && self.keywords.basis().is_none();
                self.cross_size_suggestion = Some(inline);
            } else {
                self.cross_size_suggestion = Some(if self.transfers_inline_minimum(s) {
                    min
                } else {
                    sizes.min_content.min(max).max(min)
                });
                inline = inline.min(max).max(min);
            }
            if let Some(content) = self.fit_block_limits(s, inline) {
                self.base.get_or_insert(content);
            }
        }
        inline
    }

    /// When the main minimum depends on this width, defer the transfer
    /// back to the width until the minimum is known.
    fn fit_inline_keywords(
        &mut self,
        s: &BoxStyle,
        offer: U,
        sizes: MinMaxSizes,
        defer_block_limits: bool,
    ) -> (MinMaxSizes, [U; 2]) {
        let intrinsic_cross =
            self.keywords.preferred(0).is_some() && self.metrics.size[1].is_none();
        let transfer = self.metrics.has_ratio()
            && !s.leaf_sizing.is_replaced()
            && (self.axis == 0 || intrinsic_cross && !defer_block_limits);
        let sizes = if transfer {
            let transferred = self
                .cross_size_suggestion
                .filter(|_| self.axis == 0)
                .and_then(|cross| self.metrics.ratio(s, 0, cross));
            if let Some(size) = transferred {
                MinMaxSizes::fixed(size.max(self.metrics.edges[0]))
            } else {
                self.fit_to_ratio_limits(s, sizes)
            }
        } else {
            sizes
        };
        // Even when the main limit needs this fit, its border and padding
        // are independent. Apply their transfer before the inline limits.
        let sizes = if intrinsic_cross && !s.leaf_sizing.is_replaced() {
            let m = &self.metrics;
            let floor = m.ratio(s, 0, m.edges[1]).unwrap_or(ZERO);
            sizes.constrained([floor, U::MAX], None, None)
        } else {
            sizes
        };
        let limits = [self.metrics.min[0], self.metrics.max[0].unwrap_or(U::MAX)];
        let [min, max] = sizes.inline_limits(s, limits, Some(offer), false);
        if self.axis == 0 || transfer || self.needs_inline_fit && !self.metrics.has_ratio() {
            self.metrics.min[0] = min;
            if s.max_size[0].is_intrinsic_keyword() {
                self.metrics.max[0] = Some(max);
            }
        }
        (sizes, [min, max])
    }

    /// Return the fitted range for the flex basis. The automatic minimum
    /// still needs the original content measurement.
    pub fn resolve_inline_keywords(
        &mut self,
        s: &BoxStyle,
        offer: U,
        sizes: MinMaxSizes,
    ) -> MinMaxSizes {
        debug_assert_eq!(self.axis, 0);
        if !self.metrics.has_ratio() && !self.has_keywords(s, 0) {
            return sizes;
        }
        let (sizes, _) = self.fit_inline_keywords(s, offer, sizes, false);
        if s.min_size[0].is_intrinsic_keyword() {
            self.minimum = Some((self.metrics.min[0] - self.metrics.edges[0]).max(ZERO));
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
        sizes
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
            space.ignore_own_size[0] = space.orthogonal_flow
                || self.metrics.size[0].is_some()
                || s.size[0].is_intrinsic_keyword();
            space.ignore_own_bounds[0] = space.ignore_own_bounds[0] || s.has_intrinsic_bounds(0);
            // A ratio-only replaced item needs the available main size to
            // resolve its content basis (CSS Flexbox 1 §9.2, step 3E).
            if let Some(width) = c.inner[0].filter(|_| {
                c.main == 0
                    && c.definite[0]
                    && self.base.is_none()
                    && s.leaf_sizing.is_replaced()
                    && !s.has_intrinsic_bounds(0)
            }) {
                let offer = unit(i64::from(width.raw()) - self.margin_sum(c, 0));
                space.available[0] = Available::Definite(offer.max(ZERO));
                QuestionKind::Measure(space)
            } else {
                QuestionKind::Intrinsic(intrinsic_input(ctx.tree, self.node, &space))
            }
        } else {
            // A smaller maximum must not cap the width that supplies
            // the leaf’s intrinsic block minimum through its ratio.
            space.ignore_own_bounds[1] |= leaf_fits_bounds(s, 1);
            space.ignore_own_size[1] = true;
            if c.main == 0 && (self.minimum.is_none() || s.has_intrinsic_bounds(1)) {
                if let Some(size) = self.metrics.size[1] {
                    space.available[1] = Available::Definite(self.metrics.clamp(1, size));
                }
            }
            QuestionKind::Measure(space)
        };
        Question {
            solver: solver(s),
            node: self.node,
            kind,
        }
    }
    pub fn has_keywords(&self, s: &BoxStyle, axis: usize) -> bool {
        self.keywords != FlexItemKeywords::default() || s.has_intrinsic_bounds(axis)
    }

    pub fn read_content(&mut self, ctx: &StepContext<'_>, offer: Available, c: &Container) {
        let s = ctx.tree.style(self.node);
        match child_answer(ctx) {
            FrameAnswer::Intrinsic(sizes) => {
                let available = c.inner[c.main].map_or(sizes.max_content, |v| {
                    unit(i64::from(v.raw()) - self.margin_sum(c, c.main))
                });
                let basis = self.resolve_inline_keywords(s, available, sizes);
                self.supply_content(
                    s,
                    sizes.min_content,
                    if offer == Available::MinContent {
                        basis.min_content
                    } else {
                        basis.max_content
                    },
                    s.leaf_sizing.is_replaced(),
                );
            }
            FrameAnswer::Layout(id) => {
                let size = logical_size(s.writing, ctx.arena.with(id, |f| f.size))[self.axis];
                if self.measures_main_limits(s) {
                    // Keep the target the descendants read before the content
                    // limit replaces the independent bound.
                    if self.axis == 1 && c.main == 0 && s.has_content_block_limits() {
                        self.metrics.size[1] =
                            self.metrics.size[1].map(|v| self.metrics.clamp(1, v));
                    }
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
        // A replaced item with intrinsic limits needs both percentage
        // bases. Its leaf measurement already fits the cross size.
        if self.single_line || self.axis != 1 || leaf_fits_bounds(style, 0) {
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
        // The hypothetical width reads the distributed height even when
        // the flex basis does not make descendant percentages definite.
        if let Some((_, definite)) = &mut space.fixed[1] {
            *definite = Definite(true);
        }
        // Keep the unconstrained fit for placement. The line can relax a
        // maximum that constrained this first measurement.
        space.ignore_own_bounds[0] |= self.stretch_bound;
        *kind = QuestionKind::Intrinsic(intrinsic_input(tree, self.node, space));
        Some(offer)
    }

    /// The distributed height supplies an automatic column width subject
    /// to its intrinsic maximum. A stretch cap leaves room for the margins.
    fn transferred_cross(&self, s: &BoxStyle, c: &Container, main: U) -> Option<U> {
        let m = &self.metrics;
        let room = || unit(i64::from(main.raw()) - self.margin_sum(c, c.main));
        if c.main == 1 {
            let [width, height] = m.size;
            if self.axis != 1
                || width.is_some()
                || self.keywords.preferred(0).is_some()
                || s.leaf_sizing.is_replaced()
            {
                return None;
            }
            let auto_height = height.is_none() && self.keywords.preferred(1).is_none();
            let stretch_max = s.max_size[1].is_stretch();
            let intrinsic_min = s.min_size[1].is_intrinsic_keyword();
            let transfer = |h| m.ratio(s, 0, h);
            let inline = if auto_height && intrinsic_min && !stretch_max && m.max[1].is_some() {
                transfer(m.clamp(1, main))?
            } else if !s.max_size[0].is_intrinsic_keyword() {
                return None;
            } else if !self.stretch && stretch_max {
                let min = if intrinsic_min {
                    self.minimum? + m.edges[1]
                } else {
                    m.min[1]
                };
                let size = transfer(main.min(room().max(min)))?;
                if height.is_some() {
                    // Keep the measured floor within the full transfer.
                    size.max(self.cross_size_suggestion.unwrap_or(ZERO))
                        .min(transfer(main)?)
                } else {
                    size
                }
            } else if self.stretch && height.is_some() && s.has_intrinsic_bounds(1)
                || !self.stretch && s.max_size[1].is_intrinsic_keyword()
            {
                transfer(main)?
            } else {
                return None;
            };
            return Some(m.clamp(0, inline));
        }
        if !self.orthogonal_main_keyword(s, c) {
            return None;
        }
        let mut preferred = main;
        if self.keywords.preferred(0).is_none() {
            let limit = |v: LengthValue, resolved| {
                if v.is_stretch() {
                    room().max(self.metrics.edges[1])
                } else {
                    resolved
                }
            };
            let min = limit(s.min_size[1], self.metrics.min[1]);
            let max = limit(s.max_size[1], self.metrics.max[1].unwrap_or(U::MAX));
            preferred = main.min(max.max(min));
        }
        let mut inline = self.metrics.ratio(s, 0, preferred)?;
        if s.automatic_content_minimum(0) {
            inline = inline.max(self.cross_size_suggestion.unwrap_or(ZERO));
        }
        if s.max_size[0].is_intrinsic_keyword() {
            inline = inline.min(self.metrics.ratio(s, 0, main)?);
        }
        Some(self.metrics.clamp(0, inline))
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
        let transferred_min = self.transfers_inline_minimum(s);
        // A stretched line must not change limits already used for distribution.
        space.ignore_own_bounds[a] = s.has_intrinsic_bounds(a);
        if a == 1 && c.main == 0 && s.has_content_block_limits() {
            // Replay the original basis only when the intrinsic limit
            // determined the distributed size. Flexing can change it.
            if let Some(target) =
                self.metrics.size[1].filter(|&v| v != main && self.metrics.clamp(1, v) == main)
            {
                space.fixed[1] = Some((target, Definite(true)));
                space.ignore_own_bounds[1] = false;
            }
        }
        let fitted = self.transferred_cross(s, c, main);
        let cross = if let Some((line, definite)) = stretch {
            Some((self.stretched(c, line), Definite(definite)))
        } else if let Some(size) = fitted {
            Some((size, Definite(true)))
        } else {
            self.cross
                .filter(|_| !self.transfers_flexed_height(s))
                .map(|v| (v, Definite(true)))
        };
        let transfer_bounds = self.ratio_inline_bounds
            && (transferred_min || stretch.is_some() || self.metrics.size[0].is_some());
        let measure_cross = leaf_fits_bounds(s, b) && stretch.is_none();
        space.fixed[b] = if measure_cross {
            None
        } else if transfer_bounds {
            // The used height supplies both intrinsic inline bounds even
            // when the line stretches the item or its width is definite.
            let (width, definite) = cross.unwrap_or((self.metrics.edges[b], Definite(true)));
            let limit = self.metrics.ratio(s, b, main).unwrap();
            let [min, max] = MinMaxSizes::fixed(limit).inline_limits(
                s,
                [self.metrics.min[b], U::MAX],
                None,
                false,
            );
            Some((width.min(max).max(min), definite))
        } else if cross.is_some() || ratio_content_floor {
            // A ratio-dependent auto size can grow to its content floor.
            cross
        } else {
            self.metrics
                .ratio(s, b, main)
                .map(|v| (self.metrics.clamp(b, v), Definite(true)))
        };
        if let Some((size, _)) = &mut space.fixed[b] {
            space.ignore_own_bounds[b] = transfer_bounds || fitted.is_some();
            // The used main size can differ from the flex basis even with
            // two definite preferences. Keep the line’s percentage definiteness.
            if b == 1 && s.has_intrinsic_bounds(b) && !s.leaf_sizing.is_replaced() {
                let m = &self.metrics;
                if let Some(block) = m.ratio(s, b, main) {
                    let target = Some(*size);
                    let limits = [m.min[b], m.max[b].unwrap_or(U::MAX)];
                    *size = BlockFit { target, limits }.resolve(s, block);
                    space.ignore_own_bounds[b] = true;
                }
            }
            space.available[b] = Available::Definite(*size);
        } else if b == 0 && space.available[b] != Available::MinContent {
            // An auto cross size without a ratio is fit-content.
            space.ignore_own_size[b] = !ratio_content_floor && !measure_cross;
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
            && s.automatic_content_minimum(cross)
    }

    fn transfers_inline_minimum(&self, style: &BoxStyle) -> bool {
        self.ratio_inline_bounds && style.min_size[0].is_intrinsic_keyword()
    }

    fn transfers_flexed_height(&self, style: &BoxStyle) -> bool {
        // A replaced item resolves intrinsic cross preferences at its used height.
        let automatic = self.keywords.preferred(0).is_none()
            && (self.keywords.preferred(1).is_none() || self.transfers_inline_minimum(style));
        self.axis == 1
            && self.metrics.has_ratio()
            && self.metrics.size == [None; 2]
            && (style.leaf_sizing.is_replaced() || automatic)
    }
}

pub(crate) fn child_answer(ctx: &StepContext<'_>) -> FrameAnswer {
    match ctx.child {
        Some(Ok(answer)) => answer,
        _ => unreachable!("a flex child refusal ends the job before its parent resumes"),
    }
}

// Only the leaf has both the natural size and the item's percentage bases.
fn leaf_fits_bounds(s: &BoxStyle, axis: usize) -> bool {
    s.leaf_sizing.is_replaced() && s.has_intrinsic_bounds(axis)
}

fn keyword_size(keyword: IntrinsicSizeKeyword, offer: U, sizes: MinMaxSizes) -> U {
    match keyword {
        IntrinsicSizeKeyword::MinContent => sizes.min_content,
        IntrinsicSizeKeyword::MaxContent => sizes.max_content,
        IntrinsicSizeKeyword::FitContent => offer.min(sizes.max_content).max(sizes.min_content),
    }
}

#[inline]
pub(crate) fn natural_fragment_matches(
    arena: &FragmentArena,
    id: FragmentId,
    axis: usize,
    target: U,
    style: &BoxStyle,
) -> bool {
    arena.with(id, |frag| {
        let fits = if axis == 0 {
            target == frag.size.width
        } else {
            target == frag.size.height && frag.proof != HeightProof::Unproved
        };
        fits && frag.out_of_flow.is_empty()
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
    let is_block = s.display == Display::Block;
    if !is_block
        && (s.display != Display::Flex
            || s.flex_wrap != FlexWrap::Nowrap
            || s.gap[0].reads_basis(calc))
    {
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
    let is_block = s.display == Display::Block;
    let is_row = !is_block
        && matches!(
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
        let block_ok =
            !is_block || (cs.display == Display::Block && tree.text_style(c).properties.is_none());
        let ok = if tree.has_measured_leaf(c) {
            block_ok
                && !cs.leaf_sizing.is_replaced()
                && !matches!(cs.leaf_sizing, LeafSizing::Block { .. })
                && tree
                    .leaf_source(c)
                    .flatten()
                    .is_some_and(|src| src.natural_block_is_final())
        } else if tree.children(c).is_empty() && tree.text(c).is_empty() {
            block_ok && matches!(cs.display, Display::Block | Display::Flex)
        } else {
            !is_block
                && cs.display == Display::Flex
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
