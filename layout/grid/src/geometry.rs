#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{tracks::unit, *};

pub(crate) fn logical_sides(writing: Writing, s: LayoutSides) -> [[LayoutUnit; 2]; 2] {
    logical_edges(writing, [s.top, s.right, s.bottom, s.left])
}

pub(crate) fn logical_edges<T: Copy>(writing: Writing, edges: [T; 4]) -> [[T; 2]; 2] {
    [0, 1].map(|axis| writing.logical_sides(axis).map(|side| edges[side]))
}

pub(crate) fn physical_offset(
    writing: Writing,
    parent: [LayoutUnit; 2],
    child: [LayoutUnit; 2],
    [mut inline, mut block]: [i64; 2],
) -> LayoutPoint {
    if writing.direction == Direction::Rtl {
        inline = i64::from(parent[0].raw()) - inline - i64::from(child[0].raw());
    }
    if writing.mode == WritingMode::VerticalRl {
        block = i64::from(parent[1].raw()) - block - i64::from(child[1].raw());
    }
    let [inline, block] = [unit(inline), unit(block)];
    if writing.mode == WritingMode::HorizontalTb {
        LayoutPoint {
            x: inline,
            y: block,
        }
    } else {
        LayoutPoint {
            x: block,
            y: inline,
        }
    }
}

pub(crate) fn union(a: LayoutRect, b: LayoutRect, offset: LayoutPoint) -> LayoutRect {
    if !has_scrollable_area(b) {
        return a;
    }
    let ax = i64::from(a.x.raw());
    let ay = i64::from(a.y.raw());
    let bx = i64::from(b.x.raw()) + i64::from(offset.x.raw());
    let by = i64::from(b.y.raw()) + i64::from(offset.y.raw());
    let x = ax.min(bx);
    let y = ay.min(by);
    LayoutRect {
        x: unit(x),
        y: unit(y),
        width: unit((ax + i64::from(a.width.raw())).max(bx + i64::from(b.width.raw())) - x),
        height: unit((ay + i64::from(a.height.raw())).max(by + i64::from(b.height.raw())) - y),
    }
}

pub(crate) fn intrinsic_row_bounds(style: &BoxStyle, kind: &QuestionKind) -> [bool; 2] {
    let (QuestionKind::Layout(space) | QuestionKind::Measure(space)) = kind else {
        return [false; 2];
    };
    if matches!(kind, QuestionKind::Measure(_)) && space.block_measurement_target().is_some() {
        return [true; 2];
    }
    let limits = space.content_block_limits(style);
    [limits.minimum, limits.maximum]
}

pub(crate) fn border_box(size: LayoutSize) -> LayoutRect {
    LayoutRect {
        width: size.width,
        height: size.height,
        ..Default::default()
    }
}

pub(crate) struct BoxGeometry {
    pub writing: Writing,
    pub text_orientation: TextOrientation,
    pub padding: LayoutSides,
    pub border: LayoutSides,
    pub start: [LayoutUnit; 2],
    // Track insets include the outer table spacing. CSS box sizing excludes it.
    pub edges: [LayoutUnit; 2],
    box_edges: [LayoutUnit; 2],
    pub basis: [Option<LayoutUnit>; 2],
    pub definite_block: bool,
    pub ratio_minimum: [bool; 2],
    ratio: Option<AspectRatio>,
    ratio_edges: [LayoutUnit; 2],
    pub limits: [[LayoutUnit; 2]; 2],
    pub repeat_limits: [[LayoutUnit; 2]; 2],
    pub available: [Available; 2],
    pub env: EnvRevision,
    pub align: [ContentAlign; 2],
}

impl BoxGeometry {
    fn inline_transfer(&self, style: &BoxStyle) -> Option<InlineTransfer> {
        let block = self.basis[1].map(|h| h + self.edges[1]);
        let limits = self.limits[1].map(|h| h + self.edges[1]);
        Some(InlineTransfer::new(
            style,
            self.ratio?,
            self.box_edges,
            block,
            limits,
        ))
    }

    pub(super) fn intrinsic_widths(
        &self,
        style: &BoxStyle,
        input: &IntrinsicInput,
        raw: MinMaxSizes,
        calc: &CalcTable,
    ) -> Result<MinMaxSizes, UnitDiagnostic> {
        let mut limits = self.limits[0].map(|v| v + self.edges[0]);
        let mut sizes = raw;
        let mut specified = None;
        if style.display == Display::Table {
            let space = input.constraint_space();
            specified = space.border_size(style, 0, style.size[0], self.box_edges[0], calc)?;
            let mut floor = raw.min_content;
            if !input.ignore_inline_bounds {
                limits = space.border_limits(style, 0, self.box_edges[0], calc)?;
                if let Some(fit) = self.inline_transfer(style) {
                    // A definite height supplies a preferred width. Otherwise
                    // the block limits constrain the contribution of the columns.
                    if fit.size.is_none() {
                        sizes = fit.apply(raw);
                        floor = sizes.min_content;
                    } else if specified.is_none() && !input.ignore_preferred_inline_size {
                        sizes = fit.apply(raw);
                    }
                }
            }
            limits[0] = limits[0].max(floor);
        } else if !input.ignore_preferred_inline_size
            && !input.ignore_inline_bounds
            && (style.uses_intrinsic_keyword(0) || style.flex_item_keywords.preferred(0).is_some())
        {
            if let Some(fit) = self.inline_transfer(style) {
                sizes = fit.apply(raw);
            }
        }
        Ok(input.inline_contribution(style, sizes, limits, specified))
    }

    pub fn new(
        style: &BoxStyle,
        kind: &QuestionKind,
        calc: &CalcTable,
    ) -> Result<Self, UnitDiagnostic> {
        let mut space = match kind {
            QuestionKind::Layout(space) | QuestionKind::Measure(space) => *space,
            QuestionKind::Intrinsic(input) => input.content_space(),
        };
        if let Some(target) = space.block_measurement_target() {
            space.fixed[1] = Some((target, Definite(true)));
            if matches!(kind, QuestionKind::Layout(_)) {
                space.ignore_own_size[1] = false;
            }
        }
        let writing = space.writing;
        let padding = physical_sides(resolve_nonneg_edges(
            &style.padding,
            space.padding_basis(),
            calc,
        )?);
        let border = style.padding_edge_inset();
        let padding_sides = logical_sides(writing, padding);
        let border_sides = logical_sides(writing, border);
        let mut start = core::array::from_fn(|a| padding_sides[a][0] + border_sides[a][0]);
        let box_edges =
            core::array::from_fn(|a| start[a] + padding_sides[a][1] + border_sides[a][1]);
        let mut edges = box_edges;
        if style.display == Display::Table && !style.grid.columns.is_empty() {
            for a in 0..2 {
                let gap = resolve_length(style.gap[a], None, calc)?
                    .unwrap_or_default()
                    .max(LayoutUnit::ZERO);
                start[a] = start[a] + gap;
                edges[a] = edges[a] + gap + gap;
            }
        }
        let mut limits = [[LayoutUnit::ZERO, LayoutUnit::MAX]; 2];
        let mut repeat_limits = limits;
        let mut basis = [None; 2];
        let mut definite = [false; 2];
        for axis in 0..2 {
            let resolve = |value| {
                space
                    .border_size(style, axis, value, box_edges[axis], calc)
                    .map(|size| size.map(|v| (v - edges[axis]).max(LayoutUnit::ZERO)))
            };
            // Even an unclamped intrinsic contribution counts complete
            // repeats against definite limits (CSS Grid 2 §7.2.3.2).
            let constrain = !space.ignore_own_size[axis] && !space.ignore_own_bounds[axis];
            if constrain || style.grid_container.auto_repeat[axis].is_some() {
                let min = resolve(style.min_size[axis])?.unwrap_or_default();
                let max = resolve(style.max_size[axis])?.unwrap_or(LayoutUnit::MAX);
                repeat_limits[axis] = [min, max.max(min)];
                if constrain {
                    limits[axis] = repeat_limits[axis];
                }
            }
            let [min, max] = limits[axis];
            let size = if let Some((size, fixed)) = space.fixed[axis] {
                definite[axis] = fixed.0;
                Some((size - edges[axis]).max(LayoutUnit::ZERO))
            } else if !space.ignore_own_size[axis] {
                let specified = resolve(style.size[axis])?;
                definite[axis] = specified.is_some();
                specified
            } else {
                None
            };
            basis[axis] = size.map(|v| v.max(min).min(max));
        }
        let ratio = AspectRatio::preferred(style.aspect_ratio)?;
        // Gutters and outer spacing are inside the content box for ratio transfer.
        let ratio_edges = if style.ratio_box_sizing() == BoxSizing::BorderBox {
            edges
        } else {
            [0, 1].map(|a| style.gutter_extent(a) + (edges[a] - box_edges[a]))
        };
        let mut geometry = Self {
            writing,
            text_orientation: style.text_orientation,
            padding,
            border,
            start,
            edges,
            box_edges,
            basis,
            definite_block: definite[1],
            ratio_minimum: [false; 2],
            ratio,
            ratio_edges,
            limits,
            repeat_limits,
            available: space.available,
            env: space.env,
            align: [style.justify_content.into(), style.align_content.into()],
        };
        let inline_kw = !space.ignore_own_size[0] && style.size[0].is_intrinsic_keyword();
        let inline_bound_kw = !space.ignore_own_bounds[0] && style.has_intrinsic_bounds(0);
        if !space.ignore_own_size[0]
            && geometry.basis[0].is_none()
            && !inline_kw
            && !inline_bound_kw
        {
            if let Some(width) = geometry.basis[1].and_then(|h| geometry.transfer(0, h)) {
                geometry.basis[0] = Some(geometry.clamp(0, width));
                geometry.ratio_minimum[0] = style.automatic_content_minimum(0);
            }
            if geometry.basis[0].is_none()
                && matches!(style.display, Display::Grid | Display::GridLanes)
            {
                if let Available::Definite(width) = space.available[0] {
                    let mut width = (width - edges[0]).max(LayoutUnit::ZERO);
                    if let Some(min) = geometry.transfer(0, limits[1][0]) {
                        width = width.max(min);
                    }
                    if limits[1][1] != LayoutUnit::MAX {
                        if let Some(max) = geometry.transfer(0, limits[1][1]) {
                            width = width.min(max);
                        }
                    }
                    geometry.basis[0] = Some(geometry.clamp(0, width));
                    definite[0] = true;
                }
            }
        } else if inline_bound_kw && space.fixed[0].is_none() {
            geometry.basis[0] = None;
        }
        // Propagate inline intrinsic keyword intent to available[0] when not already fixed.
        if space.fixed[0].is_none() && inline_kw {
            if let Some(SizeKeyword::MinContent) = style.size[0].intrinsic_keyword() {
                geometry.available[0] = Available::MinContent;
            } else if let Some(SizeKeyword::MaxContent) = style.size[0].intrinsic_keyword() {
                geometry.available[0] = Available::MaxContent;
            }
        }
        // Only a table's finished columns establish the width to transfer.
        if let Some(inline) = geometry.basis[0].filter(|_| style.display != Display::Table) {
            geometry.fit_ratio_block(style, &space, inline, definite[0]);
        }
        Ok(geometry)
    }

    fn clamp(&self, axis: usize, value: LayoutUnit) -> LayoutUnit {
        let [min, max] = self.limits[axis];
        value.max(min).min(max)
    }

    pub(super) fn transfer(&self, to: usize, from: LayoutUnit) -> Option<LayoutUnit> {
        let size = from + self.ratio_edges[1 - to];
        let width = (to == 0) == (self.writing.mode == WritingMode::HorizontalTb);
        Some(self.ratio?.transfer(size, width) - self.ratio_edges[to])
    }

    /// A known inline size constrains the row count before placement.
    /// An automatic inline size can first become known after sizing columns.
    pub(super) fn fit_ratio_block(
        &mut self,
        style: &BoxStyle,
        space: &ConstraintSpace,
        inline: LayoutUnit,
        definite: bool,
    ) {
        let from_inline = self.basis[1].is_none() && definite;
        if let Some(block) = space.fit_ratio_block(style, self.basis[1], self.limits[1], || {
            self.transfer(1, inline)
        }) {
            self.basis[1] = Some(block);
            // The transferred minimum can exceed the numeric maximum.
            self.limits[1] = [block; 2];
            self.ratio_minimum[1] = false;
        } else if self.basis[1].is_none() && !space.ignore_own_size[1] {
            self.basis[1] = self.transfer(1, inline).map(|v| self.clamp(1, v));
            self.ratio_minimum[1] = self.basis[1].is_some() && style.automatic_content_minimum(1);
        }
        self.definite_block |= from_inline && self.basis[1].is_some();
    }
}

pub(crate) fn depends_on_area(value: LengthValue, calc: &CalcTable) -> bool {
    value.is_stretch() || value.reads_basis(calc)
}

// CSS Grid 2 §11.5 excludes a synthesized baseline if
// the border box depends on the track it would grow.
pub(crate) fn cyclic_baseline(
    style: &BoxStyle,
    axis: usize,
    lines: Baselines,
    last: bool,
    calc: &CalcTable,
) -> bool {
    (axis == 0 || lines.for_alignment(last).is_none())
        && [style.size, style.min_size, style.max_size]
            .iter()
            .any(|size| depends_on_area(size[axis], calc))
}

pub(crate) fn item_alignment(
    parent: &BoxStyle,
    child: &BoxStyle,
    axis: usize,
) -> (AlignSelf, bool) {
    let container = &parent.grid_container;
    let item = &child.grid_item;
    let auto = GridAlignment::default();
    let (own, default, fallback) = if axis == 0 {
        (
            item.justify_self,
            container.justify_items,
            AlignSelf::Normal,
        )
    } else if item.align_self == auto && child.align_self != AlignSelf::Auto {
        (
            GridAlignment::Standard(child.align_self),
            auto,
            AlignSelf::Normal,
        )
    } else {
        (
            item.align_self,
            container.align_items,
            as_self(parent.align_items),
        )
    };
    let value = if own == auto { default } else { own };
    resolve_alignment(value, fallback, axis, parent.writing, child.writing)
}

pub(crate) fn prefers_intrinsic_endpoint(size: LengthValue) -> bool {
    matches!(
        size.intrinsic_keyword(),
        Some(SizeKeyword::MinContent | SizeKeyword::MaxContent)
    )
}

/// Use a definite row maximum for the first transfer and the allocated
/// row for review. Both passes defer the column percentage basis.
pub(super) fn ratio_column_sizes(
    style: &BoxStyle,
    ratio: AspectRatio,
    edges: [LayoutUnit; 2],
    content: MinMaxSizes,
    area: Option<&ItemGeometry>,
    calc: &CalcTable,
) -> Result<MinMaxSizes, UnitDiagnostic> {
    let indefinite = ConstraintSpace::default();
    let fit = if let Some(area) = area {
        area.inline_transfer(style, ratio, edges, 1, calc)?
    } else {
        let [min, max] = indefinite.border_limits(style, 1, edges[1], calc)?;
        let block = indefinite
            .border_size(style, 1, style.size[1], edges[1], calc)?
            .map(|v| v.min(max).max(min));
        InlineTransfer::new(style, ratio, edges, block, [min, max])
    };
    let sizes = fit.apply(content);
    let preferred = indefinite.border_size(style, 0, style.size[0], edges[0], calc)?;
    let bounds = indefinite.border_limits(style, 0, edges[0], calc)?;
    let mut bounds = sizes.inline_limits(style, bounds, None, false);
    if style.display == Display::Table {
        bounds[0] = bounds[0].max(content.min_content);
    }
    Ok(sizes.constrained(bounds, style.size[0].intrinsic_keyword(), preferred))
}

fn fitted_inline_size(
    space: &ConstraintSpace,
    style: &BoxStyle,
    edges: LayoutUnit,
    sizes: MinMaxSizes,
    offer: Option<LayoutUnit>,
    fallback: LayoutUnit,
    calc: &CalcTable,
) -> Result<LayoutUnit, UnitDiagnostic> {
    let limits = space.border_limits(style, 0, edges, calc)?;
    let [min, max] = sizes.inline_limits(style, limits, offer, false);
    let preferred = space
        .border_size(style, 0, style.size[0], edges, calc)?
        .or_else(|| style.size[0].intrinsic_keyword()?.evaluate(sizes, offer))
        .unwrap_or(fallback);
    Ok(preferred.min(max).max(min))
}

pub(crate) struct ItemGeometry {
    pub align: [AlignSelf; 2],
    pub safe: [bool; 2],
    pub margin: [[Option<LayoutUnit>; 2]; 2],
    pub space: ConstraintSpace,
    pub origin: [i64; 2],
    pub size: [LayoutUnit; 2],
    pub fit_inline: bool,
}

pub(crate) fn orthogonal_fit_reads_edges(style: &BoxStyle, calc: &CalcTable) -> bool {
    !style.uses_intrinsic_keyword(0)
        && !style.uses_stretch(1)
        && !block_reads_percentage(style, calc)
        && style
            .padding
            .iter()
            .chain(&style.margin)
            .any(|e| e.reads_basis(calc))
}

fn orthogonal_stretch(child: &BoxStyle, align: AlignSelf, margin: [Option<LayoutUnit>; 2]) -> bool {
    !margin.contains(&None)
        && (align == AlignSelf::Stretch
            || align == AlignSelf::Normal && !child.leaf_sizing.is_replaced())
}

impl ItemGeometry {
    pub fn new(
        parent: (&BoxGeometry, &BoxStyle),
        item: (&BoxStyle, bool),
        area: [(i64, LayoutUnit); 2],
        measure: bool,
        calc: &CalcTable,
    ) -> Result<Self, UnitDiagnostic> {
        let (parent, parent_style) = parent;
        let (style, measured) = item;
        let ratio = AspectRatio::preferred(style.aspect_ratio)?;
        let orthogonal = parent.writing.mode.is_vertical() != style.writing.mode.is_vertical();
        let alignments = [0, 1].map(|axis| item_alignment(parent_style, style, axis));
        let align = alignments.map(|(align, _)| align);
        let margin = if all_zero_edges(&style.margin) {
            [[Some(LayoutUnit::ZERO); 2]; 2]
        } else {
            let values = resolve_lengths(style.margin, [Some(area[0].1); 4], calc)?;
            logical_edges(parent.writing, values)
        };
        let size = area.map(|a| a.1);
        let parent_basis = [Some(size[0]), (!measure).then_some(size[1])];
        let child_basis = if orthogonal {
            [parent_basis[1], parent_basis[0]]
        } else {
            parent_basis
        };
        let mut space = ConstraintSpace {
            available: [Available::MaxContent; 2],
            orthogonal_flow: orthogonal,
            percent_basis: child_basis,
            new_formatting_context: true,
            writing: style.writing,
            env: parent.env,
            ..Default::default()
        };
        for grid_axis in 0..if measure { 1 } else { 2 } {
            let child_axis = grid_axis ^ usize::from(orthogonal);
            let available_size = (size[grid_axis]
                - margin[grid_axis][0].unwrap_or_default()
                - margin[grid_axis][1].unwrap_or_default())
            .max(LayoutUnit::ZERO);
            // Orthogonal items cannot recover these margins from their
            // own inline percentage basis (CSS Grid 2 §6.4).
            if orthogonal && style.uses_stretch(child_axis) {
                space.stretch_fit[child_axis] = Some(available_size);
            }
            // CSS Grid 2 §6.2 uses block sizing under normal alignment
            // for a ratio box. Flow solvers already size an automatic
            // inline axis from its offer. Supply it to host leaves and
            // to shrink-wrapping tables while the row is unresolved.
            let normal_inline = !orthogonal
                && grid_axis == 0
                && (measured && align[1] != AlignSelf::Stretch
                    || measure && style.display == Display::Table)
                && resolve_length(style.size[1], child_basis[1], calc)?.is_none();
            // A replaced leaf fits intrinsic limits to an explicit stretch
            // target itself. Normal alignment keeps its natural dimensions.
            let stretch = if style.leaf_sizing.is_replaced() {
                measured && align[grid_axis] == AlignSelf::Stretch
            } else {
                (child_axis == 1 || !style.has_intrinsic_bounds(0))
                    && (align[grid_axis] == AlignSelf::Stretch
                        || align[grid_axis] == AlignSelf::Normal
                            && (ratio.is_none() || normal_inline))
            };
            if stretch
                && !margin[grid_axis].contains(&None)
                && style.size[child_axis] == LengthValue::Auto
            {
                let edges = box_edges(style, space.padding_basis(), calc)?;
                let [min, max] = space.border_limits(style, child_axis, edges[child_axis], calc)?;
                let mut size = available_size;
                if normal_inline && align[grid_axis] == AlignSelf::Normal {
                    if let Some(ratio) = ratio {
                        let limit = |value| space.border_size(style, 1, value, edges[1], calc);
                        if let Some(upper) = limit(style.max_size[1])? {
                            size = size.min(style.transfer_border_size(ratio, edges, 0, upper));
                        }
                        if let Some(lower) = limit(style.min_size[1])? {
                            size = size.max(style.transfer_border_size(ratio, edges, 0, lower));
                        }
                    }
                }
                space.fixed[child_axis] = Some((size.min(max).max(min), Definite(true)));
            }
            space.available[child_axis] = Available::Definite(available_size);
        }
        // While sizing rows, a normally aligned ratio item can use the
        // column offer directly. At placement it can also read the row size.
        let inline = usize::from(orthogonal);
        let fit_inline = space.fixed[0].is_none()
            && matches!(space.available[0], Available::Definite(_))
            && !style.leaf_sizing.is_replaced()
            && (style.uses_intrinsic_keyword(0)
                || style.size[0] == LengthValue::Auto
                    && (!measure
                        || ratio.is_none()
                        || margin[inline].contains(&None)
                        || !matches!(align[inline], AlignSelf::Normal | AlignSelf::Stretch)));
        Ok(Self {
            align,
            safe: alignments.map(|(_, safe)| safe),
            margin,
            space,
            origin: area.map(|a| a.0),
            size,
            fit_inline,
        })
    }

    fn keep_review_fit(
        &mut self,
        child: &BoxStyle,
        inline: LayoutUnit,
        calc: &CalcTable,
    ) -> Result<(), UnitDiagnostic> {
        if orthogonal_stretch(child, self.align[0], self.margin[0])
            && (child.size[1] == LengthValue::Auto || child.min_size[1] == LengthValue::Auto)
        {
            return Ok(());
        }
        // A definite block preference supplies an automatic inline size
        // through the ratio unless the row sets a minimum.
        let automatic = child.size[0] == LengthValue::Auto;
        if automatic
            && self.align[1] == AlignSelf::Normal
            && AspectRatio::preferred(child.aspect_ratio)?.is_some()
            && !child.size[1].is_auto_or_intrinsic()
            && !depends_on_area(child.min_size[0], calc)
        {
            return Ok(());
        }
        if !orthogonal_stretch(child, self.align[1], self.margin[1]) {
            if automatic {
                return Ok(());
            }
            let edges = box_edges(child, self.space.padding_basis(), calc)?[0];
            let fit = fitted_inline_size(
                &self.space,
                child,
                edges,
                MinMaxSizes::fixed(inline),
                Some(self.size[1]),
                inline,
                calc,
            )?;
            if fit != inline {
                return Ok(());
            }
        }
        // Placement uses the finished column for offsets, but the fitted
        // border box and its padding still belong to the column measurement.
        self.space.percent_basis[1] = None;
        self.space.stretch_fit[0] = None;
        self.space.fixed[0] = Some((inline, Definite(true)));
        self.fit_inline = false;
        Ok(())
    }

    fn inline_transfer(
        &self,
        style: &BoxStyle,
        ratio: AspectRatio,
        edges: [LayoutUnit; 2],
        block_axis: usize,
        calc: &CalcTable,
    ) -> Result<InlineTransfer, UnitDiagnostic> {
        let (block, limits) = self.ratio_block_sizes(style, edges[1], block_axis, calc)?;
        Ok(InlineTransfer::new(style, ratio, edges, block, limits))
    }

    /// The ratio supplies both intrinsic sizes at a definite block size.
    /// An automatic minimum can still require the child's min-content size.
    pub fn resolve_inline_fit(
        &mut self,
        style: &BoxStyle,
        parent: Writing,
        mut sizes: Option<MinMaxSizes>,
        calc: &CalcTable,
    ) -> Result<(), UnitDiagnostic> {
        let space = &self.space;
        let Available::Definite(offer) = space.available[0] else {
            unreachable!("fit-content question has a definite offer")
        };
        let edges = box_edges(style, space.padding_basis(), calc)?;
        let ratio = AspectRatio::preferred(style.aspect_ratio)?;
        let axis = usize::from(parent.mode.is_vertical() != style.writing.mode.is_vertical());
        let aligned = !self.margin[axis].contains(&None);
        let mut automatic = (aligned
            && (self.align[axis] == AlignSelf::Stretch
                || self.align[axis] == AlignSelf::Normal && ratio.is_none()))
        .then_some(offer);
        if let Some(ratio) = ratio {
            let mut fit = self.inline_transfer(style, ratio, edges, 1 - axis, calc)?;
            fit.content_minimum &= style.size[0].is_auto_or_intrinsic()
                && (style.size[1] != LengthValue::Auto || space.fixed[1].is_some());
            if sizes.is_none() && (fit.size.is_none() || fit.content_minimum) {
                return Ok(());
            }
            sizes = Some(fit.apply(sizes.unwrap_or_default()));
            if aligned
                && self.align[axis] == AlignSelf::Normal
                && (fit.size.is_none() || style.size[1].is_auto_or_intrinsic())
                && space.fixed[1].is_none()
            {
                let [lower, upper] = fit.limits;
                automatic = Some(offer.min(upper).max(lower));
            }
        }
        let Some(sizes) = sizes else {
            return Ok(());
        };
        let fallback =
            automatic.unwrap_or_else(|| sizes.max_content.min(offer).max(sizes.min_content));
        let width = fitted_inline_size(space, style, edges[0], sizes, Some(offer), fallback, calc)?;
        // Incremental placement recovers the column from the original
        // offer. Only the fixed size describes the fitted item.
        self.space.fixed[0] = Some((width, Definite(true)));
        if ratio.is_some() || style.uses_intrinsic_keyword(0) {
            // The fit already applied both bounds. Applying the numeric
            // maximum again could undo an intrinsic minimum.
            self.space.ignore_own_size[0] = true;
            self.space.ignore_own_bounds[0] = true;
        }
        self.fit_inline = false;
        Ok(())
    }

    /// A ratio transfers the fitted inline size. Other boxes resolve
    /// content limits while laying out their own children.
    pub fn fit_block(&mut self, style: &BoxStyle, calc: &CalcTable) -> Result<(), UnitDiagnostic> {
        let space = &mut self.space;
        if !style.has_intrinsic_bounds(1)
            || style.leaf_sizing.is_replaced()
            || space.ignore_own_bounds[1]
        {
            return Ok(());
        }
        let edges = box_edges(style, space.padding_basis(), calc)?;
        let preferred =
            |axis: usize| space.border_size(style, axis, style.size[axis], edges[axis], calc);
        let target = match space.fixed[1] {
            Some((v, _)) => Some(v),
            None => preferred(1)?,
        };
        let limits = space.border_limits(style, 1, edges[1], calc)?;
        let Some(ratio) = AspectRatio::preferred(style.aspect_ratio)? else {
            space.fixed[1] = target.map(|v| (v.min(limits[1]).max(limits[0]), Definite(true)));
            return Ok(());
        };
        if target.is_none() && !style.size[1].is_auto_or_intrinsic() {
            return Ok(());
        }
        let inline = if let Some((width, _)) = space.fixed[0] {
            width
        } else {
            let Some(width) = preferred(0)? else {
                return Ok(());
            };
            let [min, max] = space.border_limits(style, 0, edges[0], calc)?;
            width.min(max).max(min)
        };
        let block = style.transfer_border_size(ratio, edges, 1, inline);
        BlockFit { target, limits }.apply(space, style, block);
        Ok(())
    }

    fn ratio_block_sizes(
        &self,
        style: &BoxStyle,
        edges: LayoutUnit,
        axis: usize,
        calc: &CalcTable,
    ) -> Result<(Option<LayoutUnit>, [LayoutUnit; 2]), UnitDiagnostic> {
        let limits = self.space.border_limits(style, 1, edges, calc)?;
        if let Some((fixed, _)) = self.space.fixed[1] {
            return Ok((Some(fixed), limits));
        }
        let specified = self
            .space
            .border_size(style, 1, style.size[1], edges, calc)?;
        let size = specified.or_else(|| match self.space.available[1] {
            Available::Definite(v)
                if style.size[1] == LengthValue::Auto
                    && self.align[axis] == AlignSelf::Normal
                    && !self.margin[axis].contains(&None) =>
            {
                Some(v)
            }
            _ => None,
        });
        let [min, max] = limits;
        Ok((size.map(|s| s.min(max).max(min)), limits))
    }

    fn baseline_preference(&self, axis: usize) -> Option<bool> {
        if self.margin[axis].contains(&None) {
            return None;
        }
        match self.align[axis] {
            AlignSelf::Baseline => Some(false),
            AlignSelf::LastBaseline => Some(true),
            _ => None,
        }
    }

    /// Distance from the item's start edge and whether it shares a
    /// baseline at the end line of its span (CSS Align 3 §9).
    pub fn baseline(
        &self,
        parent: &BoxGeometry,
        axis: usize,
        size: LayoutUnit,
        lines: Baselines,
    ) -> Option<(LayoutUnit, bool)> {
        let last = self.baseline_preference(axis)?;
        Some(lines.in_axis(
            parent.writing,
            parent.text_orientation,
            axis,
            self.space.writing.mode,
            size,
            last,
        ))
    }

    pub fn offset(&self, axis: usize, child_size: LayoutUnit) -> i64 {
        let [before, after] = self.margin[axis];
        let before_raw = i64::from(before.unwrap_or_default().raw());
        let free = i64::from(self.size[axis].raw())
            - i64::from(child_size.raw())
            - before_raw
            - i64::from(after.unwrap_or_default().raw());
        let adjust = match (before, after) {
            (None, None) => free.max(0) / 2,
            (None, Some(_)) => free.max(0),
            (Some(_), None) => 0,
            (Some(_), Some(_)) if self.safe[axis] && free < 0 => 0,
            (Some(_), Some(_)) => match self.align[axis] {
                AlignSelf::End | AlignSelf::FlexEnd | AlignSelf::LastBaseline => free,
                AlignSelf::Center => free / 2,
                _ => 0,
            },
        };
        self.origin[axis] + before_raw + adjust
    }
}

#[inline]
pub(crate) fn all_zero_edges(edges: &[LengthValue; 4]) -> bool {
    edges[0].is_zero_px() && edges[1].is_zero_px() && edges[2].is_zero_px() && edges[3].is_zero_px()
}

pub(super) fn ratio_column_inline(
    style: &BoxStyle,
    space: &ConstraintSpace,
    sizes: MinMaxSizes,
    edges: [LayoutUnit; 2],
    calc: &CalcTable,
) -> Result<LayoutUnit, UnitDiagnostic> {
    let offer = space.inline_offer();
    let fallback = space.fixed[0].map_or(sizes.max_content, |(v, _)| v);
    fitted_inline_size(space, style, edges[0], sizes, offer, fallback, calc)
}

/// The parent fits the inline preference and bounds. Intrinsic content
/// still needs the containing inline size for padding on either writing axis.
pub(super) fn inline_content(space: &ConstraintSpace, epoch: Epoch) -> IntrinsicInput {
    IntrinsicInput {
        definite_block: space.fixed[1].map(|v| v.0),
        ignore_preferred_inline_size: true,
        ignore_inline_bounds: true,
        ..space.intrinsic_input(epoch)
    }
}

/// An orthogonal or ratio-dependent column makes the measured row area
/// available to every contribution during the column review.
pub(super) enum ColumnReview {
    ReplacedOnly,
    RowArea,
}

impl GridFrame {
    pub(super) fn container_probe(&self, ctx: &StepContext<'_>) -> Option<IntrinsicInput> {
        let (QuestionKind::Measure(space) | QuestionKind::Layout(space)) = &self.kind else {
            return None;
        };
        let style = ctx.tree.style(ctx.node);
        (space.fixed[0].is_none()
            && !space.ignore_own_size[0]
            && !space.ignore_own_bounds[0]
            && (style.uses_intrinsic_keyword(0)
                || (style.display == Display::Table
                    && style.size[0] == LengthValue::Auto
                    && space.inline_offer().is_some())))
        .then(|| inline_content(space, ctx.tree.epoch(ctx.node)))
    }

    /// Fit the grid itself before expanding auto-repeat or sizing tracks.
    /// An intrinsic minimum can exceed a numeric or stretched maximum.
    pub(super) fn fit_container(
        &mut self,
        ctx: &StepContext<'_>,
        sizes: MinMaxSizes,
    ) -> Result<(), UnitDiagnostic> {
        let (QuestionKind::Measure(space) | QuestionKind::Layout(space)) = &self.kind else {
            unreachable!("only measure and layout requests fit the grid to its intrinsic sizes")
        };
        let style = ctx.tree.style(ctx.node);
        let geom = self.geometry.as_mut().unwrap();
        let offer = space.inline_offer();
        let transfer = geom.inline_transfer(style).filter(|fit| {
            style.display != Display::Table
                || !style.size[0].is_intrinsic_keyword()
                || fit.size.is_some()
        });
        let (sizes, fallback) = space.fit_intrinsic_inline(style, sizes, transfer);
        let width = fitted_inline_size(
            space,
            style,
            geom.box_edges[0],
            sizes,
            offer,
            fallback,
            ctx.tree.calc_table(),
        )?;
        let inner = (width - geom.edges[0]).max(LayoutUnit::ZERO);
        geom.basis[0] = Some(inner);
        geom.limits[0] = [inner; 2];
        if style.display != Display::Table {
            geom.fit_ratio_block(style, space, inner, true);
        }
        Ok(())
    }

    #[inline(never)]
    pub(super) fn item_geometry(
        &self,
        ctx: &StepContext<'_>,
        item: Item,
        sizing_axis: Option<usize>,
    ) -> Result<ItemGeometry, UnitDiagnostic> {
        let parent = self.geometry.as_ref().unwrap();
        let areas = core::array::from_fn(|axis| {
            // The track being sized cannot supply its own percentage
            // padding or margins (CSS Sizing 3 §5.2.1).
            if sizing_axis == Some(axis) {
                return (0, LayoutUnit::ZERO);
            }
            let (offset, width) = self.axes[axis]
                .as_ref()
                .unwrap()
                .area(self.range(item, axis));
            (offset + i64::from(parent.start[axis].raw()), width)
        });
        let child = ctx.tree.style(item.node);
        ItemGeometry::new(
            (parent, ctx.tree.style(ctx.node)),
            (child, ctx.tree.has_measured_leaf(item.node)),
            areas,
            sizing_axis == Some(1),
            ctx.tree.calc_table(),
        )
    }

    pub(super) fn layout_geometry(
        &mut self,
        ctx: &StepContext<'_>,
        item: Item,
        index: usize,
    ) -> Result<ItemGeometry, UnitDiagnostic> {
        let mut geometry = self.item_geometry(ctx, item, None)?;
        let input = self.next_column(index).map(|c| c.input);
        if !geometry.space.orthogonal_flow || geometry.baseline_preference(1).is_some() {
            return Ok(geometry);
        }
        let style = ctx.tree.style(item.node);
        let calc = ctx.tree.calc_table();
        if let Some(ColumnInput::RowFit { row, inline }) = input {
            if row == geometry.size[1] {
                geometry.keep_review_fit(style, inline, calc)?;
            }
        } else if geometry.baseline_preference(0).is_some()
            && orthogonal_stretch(style, geometry.align[1], geometry.margin[1])
            && orthogonal_fit_reads_edges(style, calc)
            && self.axes[1]
                .as_ref()
                .unwrap()
                .fixed_maximum(&self.range(item, 1))
                == Some(geometry.size[1])
        {
            // Fixed columns skip contribution measurement. A baseline item
            // still fits the row with cyclic edges before the column is known.
            let fit = self.item_geometry(ctx, item, Some(0))?.space;
            geometry.space.percent_basis[1] = None;
            geometry.space.available[0] = fit.available[0];
            geometry.space.fixed[0] = fit.fixed[0];
            geometry.space.stretch_fit[0] = fit.stretch_fit[0];
        }
        Ok(geometry)
    }

    pub(super) fn orthogonal_column(
        &self,
        ctx: &StepContext<'_>,
        item: Item,
    ) -> Result<(ContributionProbe, QuestionKind), UnitDiagnostic> {
        let parent = self.geometry.as_ref().unwrap();
        let child = ctx.tree.style(item.node);
        let calc = ctx.tree.calc_table();
        let ratio = AspectRatio::preferred(child.aspect_ratio)?;
        let definite_block = resolve_length(child.size[1], None, calc)?.is_some();
        let rows = self.axes[1].as_ref().unwrap();
        let span = self.range(item, 1);
        let row = if matches!(self.phase, Phase::ReviewInline) {
            Some(rows.area(span).1)
        } else {
            rows.fixed_maximum(&span)
        };
        let [before, after] = logical_edges(
            parent.writing,
            resolve_lengths(child.margin, [Some(LayoutUnit::ZERO); 4], calc)?,
        )[1];
        let offer = row.map(|v| {
            (v - before.unwrap_or_default() - after.unwrap_or_default()).max(LayoutUnit::ZERO)
        });
        let align = item_alignment(ctx.tree.style(ctx.node), child, 1).0;
        let stretch = child.size[0] == LengthValue::Auto
            && orthogonal_stretch(child, align, [before, after])
            && (align != AlignSelf::Normal || ratio.is_none() || !definite_block);
        let mut space = ConstraintSpace {
            available: [
                offer.map_or(Available::MaxContent, Available::Definite),
                Available::MaxContent,
            ],
            percent_basis: [row, None],
            orthogonal_flow: true,
            new_formatting_context: true,
            writing: child.writing,
            env: parent.env,
            ..Default::default()
        };
        if let Some(size) = offer.filter(|_| stretch) {
            let edges = box_edges(child, space.padding_basis(), calc)?[0];
            let [min, max] = space.border_limits(child, 0, edges, calc)?;
            space.fixed[0] = Some((size.min(max).max(min), Definite(true)));
        }
        if let Some(ratio) = ratio.filter(|_| !definite_block && !child.leaf_sizing.is_replaced()) {
            let input = inline_content(&space, ctx.tree.epoch(item.node));
            Ok((
                ContributionProbe::RatioColumn(ratio, space),
                QuestionKind::Intrinsic(input),
            ))
        } else {
            Ok((ContributionProbe::Column, QuestionKind::Measure(space)))
        }
    }

    pub(super) fn column_uses_content(&self, item: Item) -> bool {
        let span = self.range(item, 0);
        match self.axes[0].as_ref().unwrap().contribution_need(&span) {
            sizing::ContributionNeed::Full => true,
            sizing::ContributionNeed::MinOnly => {
                let first = self.inline_contributions[self.index].1.initial;
                first.specified_size || first.cap_automatic_minimum
            }
            sizing::ContributionNeed::None => false,
        }
    }

    pub(super) fn review_row_fit(
        &self,
        item: Item,
        initial: LayoutUnit,
        intrinsic_row: Option<LayoutUnit>,
        inline: LayoutUnit,
    ) -> ColumnInput {
        let rows = self.axes[1].as_ref().unwrap();
        let span = self.range(item, 1);
        let row = rows.area(span.clone()).1;
        let uses_content = self.column_uses_content(item);
        let fixed_row = rows.fixed_maximum(&span) == Some(row);
        // A fixed row can supply a fit even to a column whose maximum
        // becomes definite only after intrinsic sizing. Refit other rows
        // when fitting the grid left their extent unchanged.
        let keep = if fixed_row {
            uses_content || intrinsic_row.is_some()
        } else {
            uses_content && initial != inline && intrinsic_row != Some(row)
        };
        if keep {
            ColumnInput::RowFit { row, inline }
        } else {
            ColumnInput::Remeasure
        }
    }

    #[cold]
    #[inline(never)]
    pub(super) fn review_ratio_column(
        &mut self,
        ctx: &StepContext<'_>,
        item: Item,
        content: MinMaxSizes,
    ) -> Result<(), UnitDiagnostic> {
        let style = ctx.tree.style(item.node);
        let calc = ctx.tree.calc_table();
        let Some(ratio) = row_dependent_ratio(style, calc)? else {
            return Ok(());
        };
        let reads_row = style.size[1].is_auto_or_intrinsic()
            || style.uses_stretch(1)
            || block_reads_percentage(style, calc);
        let area = self.item_geometry(ctx, item, Some(0))?;
        let edges = box_edges(style, area.space.padding_basis(), calc)?;
        let parent = self.geometry.as_ref().unwrap();
        let margins = area.margin[0].map(Option::unwrap_or_default);
        let initial = self.inline_contributions[self.index].1.initial;
        let mut contribution = initial;
        let sizes = ratio_column_sizes(style, ratio, edges, content, Some(&area), calc)?;
        contribution.min_content = sizes.min_content + margins[0] + margins[1];
        contribution.max_content = sizes.max_content + margins[0] + margins[1];
        if initial.cap_automatic_minimum {
            contribution.minimum = contribution.min_content;
        }
        if initial.specified_size || style.min_size[0].is_intrinsic_keyword() {
            contribution.minimum = contribution.min_content;
            contribution.explicit_minimum = contribution.min_content;
        }
        if contribution.baseline.is_some() {
            let distance = |outer| {
                let size = outer - margins[0] - margins[1];
                let (offset, end) = area.baseline(parent, 0, size, Baselines::default())?;
                let distance = if end { size - offset } else { offset };
                Some((end, distance + margins[usize::from(end)]))
            };
            contribution.baseline = distance(contribution.min_content)
                .zip(distance(contribution.max_content))
                .map(|((end, min), (_, max))| (end, [min, max]));
        }
        self.revise_column(item, contribution, reads_row);
        Ok(())
    }

    pub(super) fn orthogonal_row_content(
        &self,
        ctx: &StepContext<'_>,
        item: Item,
        edges: [LayoutUnit; 2],
        content: MinMaxSizes,
    ) -> Result<MinMaxSizes, UnitDiagnostic> {
        let style = ctx.tree.style(item.node);
        if !style.leaf_sizing.is_replaced() {
            if let Some(ratio) = AspectRatio::preferred(style.aspect_ratio)? {
                let area = self.item_geometry(ctx, item, Some(1))?;
                let transfer =
                    area.inline_transfer(style, ratio, edges, 0, ctx.tree.calc_table())?;
                return Ok(transfer.apply(content));
            }
        }
        Ok(content)
    }
}

pub(crate) fn clamp_stretch(
    style: &BoxStyle,
    axis: usize,
    size: LayoutUnit,
    basis: Option<LayoutUnit>,
    inline: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<LayoutUnit, UnitDiagnostic> {
    let edges = box_edges(style, inline, calc)?[axis];
    let min = if style.min_size[axis] == LengthValue::Auto || style.min_size[axis].is_zero_px() {
        edges
    } else {
        resolve_length(style.min_size[axis], basis, calc)?
            .map_or(edges, |v| style.specified_border_size(v, axis, edges))
    };
    let max = if style.max_size[axis] == LengthValue::Auto {
        LayoutUnit::MAX
    } else {
        resolve_length(style.max_size[axis], basis, calc)?.map_or(LayoutUnit::MAX, |v| {
            style.specified_border_size(v, axis, edges)
        })
    };
    Ok(size.min(max).max(min))
}

pub(super) fn block_reads_percentage(style: &BoxStyle, calc: &CalcTable) -> bool {
    [style.size[1], style.min_size[1], style.max_size[1]]
        .into_iter()
        .any(|v| v.reads_basis(calc))
}

pub(crate) fn row_dependent_ratio(
    style: &BoxStyle,
    calc: &CalcTable,
) -> Result<Option<AspectRatio>, UnitDiagnostic> {
    if style.leaf_sizing.is_replaced() {
        return Ok(None);
    }
    Ok(AspectRatio::preferred(style.aspect_ratio)?.filter(|_| {
        style.size[0].is_auto_or_intrinsic()
            || depends_on_area(style.size[0], calc)
            || style.has_intrinsic_bounds(0)
    }))
}
