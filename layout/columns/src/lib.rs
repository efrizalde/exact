//! Multi-column formatting (LLP 1186): block flow lays the content out once
//! at the column width, unbroken; each column is cut from that layout.
#![forbid(unsafe_code)]

mod balance;
mod cut;
mod intrinsic;
mod positioned_flow;
mod record;
mod scope;

use cut::Resume;
use exact_layout::*;
use exact_layout_block::BlockMetrics;

type U = LayoutUnit;
const ZERO: U = U::ZERO;

fn fixed_static_block(style: &BoxStyle) -> bool {
    style.display == Display::Block
        && !style.is_scroll_container()
        && !style.establishes_columns()
        && style.size.iter().all(|s| matches!(s, LengthValue::Px(_)))
}

pub fn register_columns(registry: &mut SolverRegistry) {
    registry.columns = columns_factory;
}

pub fn columns_factory(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    let space = match kind {
        QuestionKind::Layout(space) | QuestionKind::Measure(space) => space,
        QuestionKind::Intrinsic(input) => {
            return Ok(Box::new(intrinsic::Intrinsic::new(*input)));
        }
    };
    Ok(Box::new(Columns::new(
        space.clone(),
        matches!(kind, QuestionKind::Measure(_)),
    )))
}

/// The outer column box of a button that fits its inline content. Its
/// anonymous column-content question still uses the assigned track width.
pub fn fitted_button(
    node: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    match kind {
        QuestionKind::Layout(space) | QuestionKind::Measure(space)
            if space.fixed[0].is_none() && matches!(space.available[0], Available::Definite(_)) =>
        {
            let mut frame = Columns::new(space.clone(), matches!(kind, QuestionKind::Measure(_)));
            frame.phase = Phase::FitButton;
            Ok(Box::new(frame))
        }
        _ => columns_factory(node, kind),
    }
}

struct Tracks {
    width: U,
    count: i64,
    advance: i64,
}

impl Tracks {
    fn new(
        inline: U,
        gaps: impl Fn(i64) -> i64,
        style: ColumnStyle,
    ) -> Result<Self, LayoutRefusal> {
        let gap = gaps(1);
        let inline = i64::from(inline.raw());
        let preferred = style.width.map(|width| i64::from(width.raw()));
        let authored_count = style.count.map(|count| i64::from(count.get()));
        let count = match (preferred, authored_count) {
            (Some(width), count) if width >= 0 => {
                let fit = ((inline + gap) / (width.max(64) + gap)).max(1);
                count.map_or(fit, |n| n.min(fit))
            }
            (None, Some(count)) => count,
            _ => return Err(LayoutRefusal::UnsupportedSpace),
        };
        let remaining = (inline - gaps(count - 1)).max(0);
        Ok(Self {
            width: unit(remaining / count),
            count,
            advance: remaining + gaps(count),
        })
    }

    fn offset(&self, index: u32) -> U {
        let numerator = i128::from(self.advance) * i128::from(index);
        let count = i128::from(self.count);
        unit(i64::try_from((numerator + count / 2) / count).unwrap_or(i64::MAX))
    }
}

fn unit(raw: i64) -> U {
    LayoutSum::from_raw(raw).saturate_to_unit()
}

/// One column gap as its terms against the inline size, not yet summed: the sum of
/// several gaps is resolved before it is truncated (LLP 1186 §1.2, column track width).
/// A percentage and its `calc()` spelling are one gap; a negative gap is none.
#[derive(Clone, Copy)]
pub(crate) struct Gap(CalcExpression, U);

impl Gap {
    pub(crate) fn new(
        value: LengthValue,
        font: f32,
        inline: U,
        calc: &CalcTable,
    ) -> Result<Self, LayoutRefusal> {
        let terms = match value {
            LengthValue::Auto => CalcExpression {
                px: f64::from(font),
                ..Default::default()
            },
            LengthValue::Keyword(k) => return Err(LayoutRefusal::UnlinkedSolver(k.name())),
            LengthValue::Px(px) => CalcExpression {
                px: f64::from(px),
                ..Default::default()
            },
            LengthValue::Percent(fraction) => CalcExpression {
                fraction: f64::from(fraction),
                ..Default::default()
            },
            LengthValue::AuthoredPercent(percent) => CalcExpression {
                percent,
                ..Default::default()
            },
            // A comparison entry resolves through the shared resolver.
            LengthValue::Calc(id) if calc.get(id).fraction.is_infinite() => CalcExpression {
                px: exact_layout::resolve_length(value, Some(inline), calc)
                    .map_err(LayoutRefusal::InvalidLength)?
                    .map_or(f64::NAN, |v| v.to_f64()),
                ..Default::default()
            },
            LengthValue::Calc(id) => *calc.get(id),
        };
        let px = terms.at(inline);
        if !px.is_finite() {
            return Err(LayoutRefusal::InvalidLength(UnitDiagnostic::NanInput));
        }
        let terms = if px < 0. {
            CalcExpression::default()
        } else {
            terms
        };
        Ok(Self(terms, inline))
    }

    /// The raw units of `count` gaps: their sum, toward zero, held to the unit's
    /// range. The authored percentage is multiplied by the count before its one
    /// division, and the whole units of each term are added as integers, so no
    /// product of an already rounded gap decides the last unit.
    pub(crate) fn sum(self, count: i64) -> i64 {
        let Self(terms, inline) = self;
        let (whole, part) = terms.percent.sum_against(inline, count);
        let n = count as f64;
        let rest = terms.px * 64. * n + terms.fraction * (f64::from(inline.raw()) * n);
        let low = rest.floor();
        let carry = if rest == low {
            0.
        } else {
            (rest - low + part).floor()
        };
        let sum = whole
            .saturating_add(low as i128)
            .saturating_add(carry as i128);
        sum.clamp(0, i128::from(U::MAX.raw())) as i64
    }
}

fn spans(style: &BoxStyle) -> bool {
    style.column_style().spans_all
        && !exact_layout_block::positioned(style)
        && style.float == FloatSide::None
        && matches!(
            style.display,
            Display::Block | Display::Flex | Display::Grid
        )
}

enum Phase {
    FitButton,
    Start,
    Measure,
    Balance,
    Column,
    Spanner,
    Position,
    Release,
}

struct Columns {
    space: ConstraintSpace,
    measure: bool,
    metrics: BlockMetrics,
    tracks: Option<Tracks>,
    phase: Phase,
    size: LayoutSize,
    available_block: U,
    sequential_extent: Option<U>,
    /// The unbroken column content every column is cut from.
    content: Option<FragmentId>,
    /// The runs of top-level children between column spanners; the
    /// spanner after a run is the child at its end.
    segments: Vec<std::ops::Range<usize>>,
    segment: usize,
    /// Where the current row of columns starts, below the content edge.
    row: U,
    resume: Resume,
    column: u32,
    /// The columns of the container's last cut this layout may take back,
    /// and the record of this cut, a column at a time.
    retained: Option<record::Retained>,
    balancer: Option<balance::Balancer>,
    /// Absolutely positioned boxes the content holds: placed here against
    /// this container's padding box once its size is known, or passed on.
    positioned: std::collections::VecDeque<OutOfFlow>,
    position: Option<exact_layout_block::positioned::PositionedBox>,
    exported: Vec<OutOfFlow>,
    record: Vec<RecordedColumn>,
    children: Vec<PlacedChild>,
    flow_containers: std::collections::HashMap<NodeKey, PlacedChild>,
    placed_containers: Vec<(usize, u32)>,
    static_anchors: std::collections::HashMap<NodeKey, (usize, LayoutPoint)>,
    refs: Vec<FragmentId>,
    arena: Option<FragmentArena>,
    scroll: ScrollContent,
    /// A scrolling container's placed children, folded into its scroll
    /// bounds at publication.
    scrolled: Vec<(LayoutRect, LayoutPoint)>,
    baselines: Baselines,
    root: Option<FragmentId>,
}

fn include_baselines(group: &mut Baselines, child: &Fragment, style: &BoxStyle, y: U) {
    if style.float == FloatSide::None && !exact_layout_block::positioned(style) {
        if group.first.is_none() {
            group.first = child.baselines.first.map(|b| y + b);
        }
        if let Some(last) = child.baselines.last {
            group.last = Some(y + last);
        }
    }
}

fn alignment_divisor(style: &BoxStyle) -> i32 {
    match style.align_content {
        AlignContent::End | AlignContent::FlexEnd => 1,
        AlignContent::Center | AlignContent::SpaceAround | AlignContent::SpaceEvenly => 2,
        _ => 0,
    }
}

impl Columns {
    fn new(space: ConstraintSpace, measure: bool) -> Self {
        Self {
            space,
            measure,
            metrics: BlockMetrics::default(),
            tracks: None,
            phase: Phase::Start,
            size: LayoutSize::default(),
            available_block: ZERO,
            sequential_extent: None,
            content: None,
            segments: Vec::new(),
            segment: 0,
            row: ZERO,
            resume: Resume::default(),
            column: 0,
            retained: None,
            balancer: None,
            positioned: Default::default(),
            position: None,
            exported: Vec::new(),
            record: Vec::new(),
            children: Vec::new(),
            flow_containers: Default::default(),
            placed_containers: Vec::new(),
            static_anchors: Default::default(),
            refs: Vec::new(),
            arena: None,
            scroll: ScrollContent::default(),
            scrolled: Vec::new(),
            baselines: Baselines::default(),
            root: None,
        }
    }

    /// The unbroken column content: block flow at the column width with an
    /// unbounded column offer.
    fn ask_content(&self, ctx: &StepContext<'_>) -> FrameStep {
        let width = self.tracks.as_ref().unwrap().width;
        let space = ConstraintSpace {
            available: [Available::Definite(width), Available::MaxContent],
            percent_basis: [
                Some(width),
                self.metrics.inner(1).filter(|_| self.metrics.definite[1]),
            ],
            fragmentainer: Some(Fragmentainer {
                available_block: U::MAX,
                break_rules: BreakRules::COLUMN_CONTENT,
            }),
            writing: self.space.writing,
            env: self.space.env,
            ..ConstraintSpace::default()
        };
        FrameStep::Ask(Question {
            solver: Solver::Block,
            node: ctx.node,
            kind: if self.measure {
                QuestionKind::Measure(space)
            } else {
                QuestionKind::Layout(space)
            },
        })
    }

    fn start(&mut self, ctx: &StepContext<'_>) -> Result<FrameStep, LayoutRefusal> {
        let style = ctx.tree.style(ctx.node);
        scope::column_item(ctx.tree, ctx.node)?;
        if self.space.fragmentainer.is_some() {
            return Err(LayoutRefusal::UnsupportedFragmentation(
                "nested column offer",
            ));
        }
        if alignment_divisor(style) != 0
            && ctx
                .tree
                .children(ctx.node)
                .iter()
                .any(|&child| ctx.tree.style(child).size[1].is_percentage())
        {
            return Err(LayoutRefusal::UnsupportedFragmentation(
                "aligned columns with percentage block sizes",
            ));
        }
        self.metrics = BlockMetrics::new(style, &self.space, ctx.tree.calc_table())?;
        let inline = self
            .metrics
            .inner(0)
            .ok_or(LayoutRefusal::UnsupportedFragmentation(
                "indefinite column width",
            ))?;
        self.size.width = self.metrics.used(0, ZERO);
        let gap = Gap::new(
            style.column_style().gap,
            ctx.tree.text_style(ctx.node).font.size,
            inline,
            ctx.tree.calc_table(),
        )?;
        self.tracks = Some(Tracks::new(
            inline,
            |count| gap.sum(count),
            *style.column_style(),
        )?);
        self.arena = Some(ctx.arena.clone());
        self.phase = Phase::Measure;
        Ok(self.ask_content(ctx))
    }

    /// The column block size of a row when it needs no search: none for
    /// an empty row, the height left when the last row fills in sequence.
    /// Otherwise the balancer that searches for it.
    fn row_block_size(
        &mut self,
        ctx: &StepContext<'_>,
        content: &Fragment,
        segment: &std::ops::Range<usize>,
        start: &Resume,
    ) -> Result<U, balance::Balancer> {
        let style = ctx.tree.style(ctx.node);
        let end = content
            .children
            .iter()
            .enumerate()
            .filter(|(i, _)| segment.contains(i))
            .filter_map(|(_, c)| {
                let f = ctx.arena.get(c.fragment);
                let child_style = ctx.tree.style(f.node);
                let mut height = f.size.height;
                if style.column_style().fill == ColumnFill::Auto && self.metrics.inner(1).is_none()
                {
                    let visible = f.overflow_for_parent(child_style);
                    height = height.max(visible.y + visible.height);
                }
                if self.segments.len() == 1 && positioned_flow::can_place(child_style, style) {
                    let end = f
                        .children
                        .iter()
                        .filter_map(|p| {
                            let child = ctx.arena.get(p.fragment);
                            exact_layout_block::positioned(ctx.tree.style(child.node))
                                .then(|| p.offset.y + child.size.height)
                        })
                        .max();
                    if let Some(end) = end {
                        self.flow_containers.insert(f.node, *c);
                        height = height.max(end);
                    }
                }
                (!exact_layout_block::positioned(child_style)).then(|| c.offset.y + height)
            })
            .max();
        let Some(end) = end else {
            return Ok(ZERO);
        };
        let natural = (end - start.start()).max(ZERO);
        let cap = self.metrics.clamp(1, U::MAX) - self.metrics.edges[1] - self.row;
        let remaining = self.metrics.inner(1).map(|inner| inner - self.row);
        let last = self.segment + 1 == self.segments.len();
        let pixel = U::from_raw(64);
        // A sequentially filled last row with an automatic height is as
        // tall as its content, under a pixel as well; a definite height
        // gets columns of at least a pixel, so content always advances.
        if style.column_style().fill == ColumnFill::Auto && last {
            self.sequential_extent =
                (remaining.is_none() || alignment_divisor(style) != 0).then_some(ZERO);
            return Ok(match remaining {
                Some(remaining) => remaining.max(pixel),
                None if natural < pixel => natural,
                None => natural.min(cap).max(pixel),
            });
        }
        if natural == ZERO {
            return Ok(ZERO);
        }
        Err(balance::Balancer::new(
            segment.clone(),
            start.clone(),
            end,
            remaining.unwrap_or(cap).max(pixel),
            self.tracks.as_ref().unwrap().count,
        ))
    }

    /// Starts the current row: its first continuation and block size.
    fn start_row(&mut self, ctx: &StepContext<'_>) -> FrameStep {
        let content = ctx.arena.get(self.content.unwrap());
        let segment = self.segments[self.segment].clone();
        let start = match self.segment {
            0 => Resume::default(),
            _ => match Resume::segment(ctx, &content, segment.start) {
                Ok(start) => start,
                Err(reason) => return FrameStep::Refuse(reason),
            },
        };
        match self.row_block_size(ctx, &content, &segment, &start) {
            Ok(block) => self.begin_columns(ctx, block, start),
            Err(balancer) => {
                self.balancer = Some(balancer);
                self.phase = Phase::Balance;
                FrameStep::Continue
            }
        }
    }

    /// One step of the balancing search: one cut.
    fn balance_step(&mut self, ctx: &StepContext<'_>, budget: &mut Budget) -> FrameStep {
        let content = ctx.arena.get(self.content.unwrap());
        let balancer = self.balancer.as_mut().unwrap();
        #[cfg(debug_assertions)]
        {
            budget.layout_work.column_answers += 1;
        }
        let _ = &budget;
        match balancer.step(ctx, &content) {
            Ok(None) => FrameStep::Continue,
            Ok(Some(block)) => {
                let start = self.balancer.take().unwrap().start();
                self.begin_columns(ctx, block, start)
            }
            Err(reason) => FrameStep::Refuse(reason),
        }
    }

    /// The row's block size is known: its columns are cut from `start`.
    fn begin_columns(&mut self, ctx: &StepContext<'_>, block: U, start: Resume) -> FrameStep {
        if self.segments.len() != 1 && alignment_divisor(ctx.tree.style(ctx.node)) != 0 {
            return FrameStep::Refuse(LayoutRefusal::UnsupportedFragmentation(
                "alignment across column spanners",
            ));
        }
        self.available_block = block;
        self.resume = start;
        self.column = 0;
        self.phase = Phase::Column;
        if self.segments.len() == 1 {
            let content = ctx.arena.get(self.content.unwrap());
            let width = self.tracks.as_ref().unwrap().width;
            self.retained = record::Retained::new(ctx, &content, width, block);
        }
        FrameStep::Continue
    }

    /// Ends the current row and asks for the spanner after it, if any.
    fn end_row(&mut self, ctx: &StepContext<'_>, _budget: &mut Budget) -> FrameStep {
        let style = ctx.tree.style(ctx.node);
        let divisor = alignment_divisor(style);
        let used = self
            .sequential_extent
            .take()
            .filter(|_| {
                if self.metrics.inner(1).is_some() {
                    self.column == 0
                } else {
                    self.column > 0 || divisor != 0
                }
            })
            .map_or(self.available_block, |extent| {
                extent.min(self.available_block)
            });
        let shift = if divisor == 0 {
            ZERO
        } else {
            let space = self.metrics.used(1, used) - self.metrics.edges[1];
            U::from_raw((space - used).max(ZERO).raw() / divisor)
        };
        if !self.placed_containers.is_empty() {
            if let Err(reason) = self.positioned_in_flow(ctx, shift, used, _budget) {
                return FrameStep::Refuse(reason);
            }
        }
        if shift != ZERO {
            for placed in &mut self.children {
                placed.offset.y = placed.offset.y + shift;
            }
            for (_, offset) in &mut self.scrolled {
                offset.y = offset.y + shift;
            }
            self.baselines.first = self.baselines.first.map(|b| b + shift);
            self.baselines.last = self.baselines.last.map(|b| b + shift);
            self.scroll.shift_block(shift);
            self.row = self.row + shift;
        }
        let tracks = self.tracks.as_ref().unwrap();
        if self.metrics.definite[1] && i64::from(self.column) >= tracks.count && tracks.width > ZERO
        {
            let origin = self.position(ctx.tree.style(ctx.node));
            #[cfg(debug_assertions)]
            let before = self.scroll.visits();
            self.scroll.include(
                LayoutRect {
                    width: tracks.width,
                    height: self.available_block,
                    ..Default::default()
                },
                origin,
            );
            #[cfg(debug_assertions)]
            {
                _budget.layout_work.column_overflow_tracks += self.scroll.visits() - before;
            }
        }
        let style = ctx.tree.style(ctx.node);
        if (self.column > 0 || self.segments.len() > 1) && style.is_scroll_container() {
            // End padding follows the last anonymous column. A box wider
            // than its track contributes only its visible overflow.
            self.scroll.include_flow(
                self.position(style),
                LayoutSize {
                    width: tracks.width,
                    height: if self.segments.len() > 1 {
                        self.metrics
                            .inner(1)
                            .map_or(self.available_block, |extent| {
                                self.available_block.min((extent - self.row).max(ZERO))
                            })
                    } else {
                        used
                    },
                },
                LayoutSides::default(),
                self.metrics.padding,
                style.writing.reversed_physical_axes(),
            );
        }
        let row_origin = self.row;
        self.row = self.row + used;
        let segment = self.segments[self.segment].clone();
        let content = ctx.arena.get(self.content.unwrap());
        let Some(spanner) = content.children.get(segment.end) else {
            return self.start_positioning(ctx, &content, row_origin, _budget);
        };
        let node = ctx.arena.get(spanner.fragment).node;
        let style = ctx.tree.style(node);
        if !matches!(
            style.display,
            Display::Block | Display::Flex | Display::Grid
        ) {
            return FrameStep::Refuse(LayoutRefusal::UnsupportedFragmentation(
                "a column spanner that is not a block, flex or grid container",
            ));
        }
        let inline = self.metrics.inner(0).unwrap();
        let space = ConstraintSpace {
            available: [Available::Definite(inline), Available::MaxContent],
            percent_basis: [Some(inline), None],
            new_formatting_context: true,
            writing: style.writing,
            env: self.space.env,
            ..ConstraintSpace::default()
        };
        self.phase = Phase::Spanner;
        FrameStep::Ask(Question {
            solver: exact_layout_block::solver(style),
            node,
            kind: if self.measure {
                QuestionKind::Measure(space)
            } else {
                QuestionKind::Layout(space)
            },
        })
    }

    /// Places a spanner across the full content width below its row, and
    /// starts the row after it.
    fn place_spanner(&mut self, ctx: &StepContext<'_>, budget: &mut Budget) -> FrameStep {
        let Some(Ok(FrameAnswer::Layout(id))) = ctx.child else {
            unreachable!()
        };
        let fragment = ctx.arena.get(id);
        let spanner = ctx.tree.style(fragment.node);
        let inline = self.metrics.inner(0).unwrap();
        let margin =
            match exact_layout_block::sides(spanner.margin, Some(inline), ctx.tree.calc_table()) {
                Ok(margin) => margin,
                Err(error) => return error.into(),
            };
        let x = match ctx.tree.style(ctx.node).writing.direction {
            Direction::Ltr => margin.left,
            Direction::Rtl => inline - fragment.size.width - margin.right,
        };
        let origin = LayoutPoint {
            x: self.metrics.start.x + x,
            y: self.metrics.start.y + self.row + margin.top,
        };
        let placed = PlacedChild {
            offset: LayoutPoint::default(),
            fragment: id,
        };
        self.place(ctx, origin, placed, budget);
        self.row = self.row + margin.top + fragment.size.height + margin.bottom;
        self.segment += 1;
        self.start_row(ctx)
    }

    fn position(&self, style: &BoxStyle) -> LayoutPoint {
        let tracks = self.tracks.as_ref().unwrap();
        let advance = tracks.offset(self.column);
        let x = match style.writing.direction {
            Direction::Ltr => advance,
            Direction::Rtl => self.metrics.inner(0).unwrap() - tracks.width - advance,
        };
        LayoutPoint {
            x: x + self.metrics.start.x,
            y: self.metrics.start.y + self.row,
        }
    }

    fn place(
        &mut self,
        ctx: &StepContext<'_>,
        offset: LayoutPoint,
        child: PlacedChild,
        _budget: &mut Budget,
    ) {
        let fragment = ctx.arena.get(child.fragment);
        if let Some(height) = &mut self.sequential_extent {
            *height = (*height).max(child.offset.y + fragment.size.height);
        }
        let child_style = ctx.tree.style(fragment.node);
        let rect = fragment.overflow_for_parent(child_style);
        let offset = LayoutPoint {
            x: offset.x + child.offset.x,
            y: offset.y + child.offset.y,
        };
        include_baselines(&mut self.baselines, &fragment, child_style, offset.y);
        ctx.arena.retain(child.fragment);
        self.refs.push(child.fragment);
        self.children.push(PlacedChild { offset, ..child });
        if fragment.index == 0 && child_style.display == Display::Block {
            for entry in &fragment.out_of_flow {
                if ctx.tree.parent(entry.node) == Some(fragment.node)
                    && entry.containing_block.is_none()
                    && (fragment.size.height == ZERO
                        || entry.static_position.y == ZERO
                            && fixed_static_block(ctx.tree.style(entry.node)))
                {
                    #[cfg(debug_assertions)]
                    {
                        _budget.layout_work.column_static_anchors += 1;
                    }
                    self.static_anchors
                        .insert(entry.node, (self.children.len() - 1, entry.static_position));
                }
            }
        }
        let style = ctx.tree.style(ctx.node);
        if child_style.position == Position::Relative
            && self.flow_containers.contains_key(&fragment.node)
        {
            self.placed_containers
                .push((self.children.len() - 1, self.column));
            return;
        }
        if style.is_scroll_container() {
            // The scrollport needs the final size, known once the last row
            // ends: the contribution is folded in at publication.
            self.scrolled.push((rect, offset));
        } else {
            self.scroll.include(rect, offset);
        }
    }

    /// The rows are done: the size is final, so the positioned boxes the
    /// content holds can be placed.
    fn start_positioning(
        &mut self,
        ctx: &StepContext<'_>,
        content: &Fragment,
        row_origin: U,
        _budget: &mut Budget,
    ) -> FrameStep {
        self.size.height = self.metrics.used(1, self.row);
        let tracks = self.tracks.as_ref().unwrap();
        let style = ctx.tree.style(ctx.node);
        let origin = self.metrics.start;
        for e in &content.out_of_flow {
            let inset = ctx.tree.style(e.node).inset;
            let auto =
                |a: usize, b: usize| inset[a] == LengthValue::Auto && inset[b] == LengthValue::Auto;
            if self.segments.len() != 1 && (auto(0, 2) || auto(1, 3)) {
                return FrameStep::Refuse(LayoutRefusal::UnsupportedFragmentation(
                    "static position across column spanners",
                ));
            }
            let mut e = e.clone();
            let y = e.static_position.y;
            let anchor = (auto(0, 2)
                && auto(1, 3)
                && e.containing_block.is_none()
                && ((ctx.tree.children(e.node).is_empty() && ctx.tree.text(e.node).is_empty())
                    || fixed_static_block(ctx.tree.style(e.node)))
                && !ctx.tree.style(e.node).establishes_columns()
                && !ctx
                    .tree
                    .style(e.node)
                    .size
                    .iter()
                    .any(|v| v.is_percentage())
                && ctx
                    .tree
                    .parent(e.node)
                    .is_none_or(|p| !ctx.tree.style(p).establishes_columns()))
            .then(|| self.static_anchors.get(&e.node))
            .flatten();
            if let Some(&(index, local)) = anchor {
                #[cfg(debug_assertions)]
                {
                    _budget.layout_work.column_static_anchors += 1;
                }
                let anchor = self.children[index].offset;
                e.static_position = LayoutPoint {
                    x: anchor.x + local.x,
                    y: anchor.y + local.y,
                };
            } else if auto(0, 2) || auto(1, 3) {
                // A static position exactly at a break belongs to the preceding column.
                let tree = ctx.tree;
                let direct = tree.parent(e.node) == Some(ctx.node);
                let plain =
                    direct && tree.children(e.node).is_empty() && tree.text(e.node).is_empty();
                let positioned = tree.style(e.node);
                if positioned.establishes_columns()
                    && !tree.children(e.node).is_empty()
                    && auto(0, 2)
                    && auto(1, 3)
                    && style.size[1] == LengthValue::Auto
                    && positioned.size[1] == LengthValue::Auto
                {
                    return FrameStep::Refuse(LayoutRefusal::UnsupportedFragmentation(
                        "automatic static position of an intrinsically balanced column container",
                    ));
                }
                if positioned.establishes_columns()
                    && positioned.size[1] == LengthValue::Auto
                    && auto(0, 2)
                    && auto(1, 3)
                    && scope::nested_positioned_height(tree, e.node)
                {
                    return FrameStep::Refuse(LayoutRefusal::UnsupportedFragmentation(
                        "static column position with a nested position-dependent track height",
                    ));
                }
                let block_static = fixed_static_block(positioned)
                    && style.column_style().fill == ColumnFill::Auto
                    && auto(0, 2)
                    && auto(1, 3)
                    && e.containing_block.is_none()
                    && tree
                        .parent(e.node)
                        .is_some_and(|p| tree.style(p).display == Display::Block);
                let column = if plain || block_static {
                    self.record
                        .partition_point(|r| {
                            #[cfg(debug_assertions)]
                            {
                                _budget.layout_work.column_static_probes += 1;
                            }
                            r.start < y
                        })
                        .saturating_sub(1)
                } else {
                    #[cfg(debug_assertions)]
                    {
                        _budget.layout_work.column_static_probes += 1;
                    }
                    if self.record.get(1).is_some_and(|r| y >= r.start) {
                        return FrameStep::Refuse(LayoutRefusal::UnsupportedFragmentation(
                            "static position of a nested box or subtree past the first column",
                        ));
                    }
                    0
                };
                let start = self.record.get(column).map_or(ZERO, |r| r.start);
                let step = tracks.offset(column as u32);
                let x = match style.writing.direction {
                    Direction::Ltr => step,
                    Direction::Rtl => self.metrics.inner(0).unwrap() - tracks.width - step,
                };
                e.static_position.x = e.static_position.x + origin.x + x;
                e.static_position.y = y + origin.y + row_origin - start;
            }
            if let Some(cb) = &mut e.containing_block {
                cb.padding_box.x = cb.padding_box.x + origin.x;
                cb.padding_box.y = cb.padding_box.y + origin.y;
            }
            self.positioned.push_back(e);
        }
        self.phase = Phase::Position;
        FrameStep::Continue
    }

    fn position_step(&mut self, ctx: &StepContext<'_>, budget: &mut Budget) -> FrameStep {
        use exact_layout_block::positioned::{PositionedBox, PositionedStep};
        if self.position.is_none() {
            let Some(e) = self.positioned.pop_front() else {
                return self.publish(ctx);
            };
            let style = ctx.tree.style(ctx.node);
            let child = ctx.tree.style(e.node);
            let contains = e.containing_block.is_some()
                || self.space.layout_root
                || ctx.tree.parent(ctx.node).is_none()
                || (style.position != Position::Static && child.position != Position::Fixed);
            if !contains {
                self.exported.push(e);
                return FrameStep::Continue;
            }
            let b = style.padding_edge_inset();
            let cb = PositioningContainer {
                padding_box: LayoutRect {
                    x: b.left,
                    y: b.top,
                    width: self.size.width - b.left - b.right,
                    height: self.size.height - b.top - b.bottom,
                },
                writing: style.writing,
            };
            let solver = exact_layout_block::solver(child);
            match PositionedBox::new(e, solver, cb, self.space.env, ctx.tree) {
                Ok(position) => self.position = Some(position),
                Err(error) => return error.into(),
            }
        }
        match self.position.as_mut().unwrap().step(ctx) {
            PositionedStep::Ask(question) => FrameStep::Ask(question),
            PositionedStep::Place(id, offset) => {
                self.position = None;
                let placed = PlacedChild {
                    offset: LayoutPoint::default(),
                    fragment: id,
                };
                self.place(ctx, offset, placed, budget);
                FrameStep::Continue
            }
        }
    }

    fn publish(&mut self, ctx: &StepContext<'_>) -> FrameStep {
        let style = ctx.tree.style(ctx.node);
        if let Err(reason) = scope::column_baseline(ctx, &self.record) {
            return FrameStep::Refuse(reason);
        }
        let reverse = style.writing.reversed_physical_axes();
        for (rect, offset) in std::mem::take(&mut self.scrolled) {
            let port = style.scrollport(self.size);
            self.scroll.include_in_flow(rect, offset, port, reverse);
        }
        let width = self.tracks.as_ref().unwrap().width;
        if width == ZERO && self.column != 0 {
            let last = self.position(style);
            let first = self.metrics.start.x
                + match style.writing.direction {
                    Direction::Ltr => ZERO,
                    Direction::Rtl => self.metrics.inner(0).unwrap(),
                };
            let x = first.min(last.x);
            self.scroll.include(
                LayoutRect {
                    width: first.max(last.x) - x,
                    height: self.available_block,
                    ..LayoutRect::default()
                },
                LayoutPoint {
                    x,
                    y: last.y - self.available_block,
                },
            );
        }
        let scroll = self
            .scroll
            .finish(style, self.size, style.writing.reversed_physical_axes());
        let overflow = scroll.as_deref().map_or_else(
            || self.scroll.border_overflow(self.size),
            |scroll| scroll.border_overflow(self.size),
        );
        let id = ctx.arena.insert(Fragment {
            node: ctx.node,
            key: ctx.key.unwrap(),
            size: self.size,
            baselines: self.baselines,
            children: std::mem::take(&mut self.children).into(),
            padding: self.metrics.padding,
            border: style.border,
            scroll,
            overflow,
            proof: if self.metrics.definite[1] {
                HeightProof::Definite
            } else {
                HeightProof::Measured
            },
            provisional: ctx.provisional,
            out_of_flow: std::mem::take(&mut self.exported).into(),
            ..Fragment::default()
        });
        self.root = Some(id);
        self.phase = Phase::Release;
        let record = (self.segments.len() == 1).then(|| ColumnRecord {
            node: ctx.node,
            content: self.content.unwrap(),
            column_width: self.tracks.as_ref().unwrap().width,
            block_size: self.available_block,
            columns: std::mem::take(&mut self.record),
        });
        // The record is this frame's own and names only fragments it holds.
        let _ = ctx.arena.set_column_record(ctx.node, record);
        FrameStep::Continue
    }

    /// Places a column taken back from the record, if the record holds the
    /// current one.
    fn take_back(&mut self, ctx: &StepContext<'_>, budget: &mut Budget) -> Option<FrameStep> {
        let retained = self.retained.as_mut()?;
        let (column, next) = match retained.tail {
            Some(m) => {
                retained.tail = Some(m + 1);
                retained.column(m, ctx.node)?
            }
            None if !retained.prefix_done => {
                retained.prefix_column(self.column as usize, &self.resume)?
            }
            None => return None,
        };
        #[cfg(debug_assertions)]
        {
            let mut pieces = column.pieces.iter();
            assert!(
                pieces.all(|piece| ctx.arena.contains(piece.fragment)),
                "a column record dropped before the layout that reads it is finished"
            );
            budget.layout_work.column_retained += column.pieces.len() as u32;
        }
        let _ = &budget;
        let position = self.position(ctx.tree.style(ctx.node));
        for child in &column.pieces {
            self.place(ctx, position, *child, budget);
        }
        self.record.push(column);
        Some(match next {
            Some(next) => {
                self.column = self.column.checked_add(1).expect("column ordinal overflow");
                self.resume = next;
                FrameStep::Continue
            }
            None => self.end_row(ctx, budget),
        })
    }
}

impl SolverFrame for Columns {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        if !budget.charge(1) {
            return FrameStep::Continue;
        }
        let style = ctx.tree.style(ctx.node);
        match self.phase {
            Phase::FitButton => {
                if let Some(Ok(FrameAnswer::Intrinsic(sizes))) = ctx.child {
                    let Available::Definite(offer) = self.space.available[0] else {
                        unreachable!()
                    };
                    self.space.fixed[0] = Some((
                        sizes.max_content.min(offer).max(sizes.min_content),
                        Definite(true),
                    ));
                    self.phase = Phase::Start;
                    FrameStep::Continue
                } else {
                    FrameStep::Ask(Question {
                        node: ctx.node,
                        solver: Solver::Columns,
                        kind: QuestionKind::Intrinsic(
                            self.space.intrinsic_input(ctx.tree.epoch(ctx.node)),
                        ),
                    })
                }
            }
            Phase::Start => self.start(ctx).unwrap_or_else(FrameStep::Refuse),
            Phase::Measure => {
                let Some(Ok(FrameAnswer::Layout(id))) = ctx.child else {
                    unreachable!()
                };
                ctx.arena.retain(id);
                self.refs.push(id);
                self.content = Some(id);
                let content = ctx.arena.get(id);
                if content.lines.is_some() {
                    return FrameStep::Refuse(LayoutRefusal::UnsupportedFragmentation(
                        "the multi-column container's own text",
                    ));
                }
                let mut first = 0;
                for (i, child) in content.children.iter().enumerate() {
                    let style = ctx.tree.style(ctx.arena.get(child.fragment).node);
                    if spans(style) {
                        self.segments.push(first..i);
                        first = i + 1;
                    }
                }
                self.segments.push(first..content.children.len());
                self.start_row(ctx)
            }
            Phase::Balance => self.balance_step(ctx, budget),
            Phase::Column => {
                let content = ctx.arena.get(self.content.unwrap());
                let segment = self.segments[self.segment].clone();
                if segment.is_empty() {
                    return self.end_row(ctx, budget);
                }
                if let Some(step) = self.take_back(ctx, budget) {
                    return step;
                }
                if let Some(retained) = &mut self.retained {
                    retained.prefix_done = true;
                }
                let column = cut::column_in(
                    ctx,
                    &content,
                    &self.resume,
                    self.available_block,
                    segment,
                    if self.metrics.inner(1).is_none()
                        && style.column_style().fill == ColumnFill::Auto
                    {
                        cut::CutPurpose::PlaceNaturalSequential
                    } else if self.metrics.definite[1]
                        && style.column_style().fill == ColumnFill::Auto
                        && self.segment + 1 == self.segments.len()
                    {
                        cut::CutPurpose::PlaceDefiniteSequential
                    } else {
                        cut::CutPurpose::Place {
                            balanced_tracks: style.column_style().fill == ColumnFill::Balance
                                && self.tracks.as_ref().unwrap().count > 1,
                        }
                    },
                );
                let column = match column {
                    Ok(column) => column,
                    Err(reason) => return FrameStep::Refuse(reason),
                };
                #[cfg(debug_assertions)]
                {
                    budget.layout_work.column_answers += 1;
                    budget.layout_work.column_placements += column.children.len() as u32;
                }
                let position = self.position(style);
                for child in &column.children {
                    self.place(ctx, position, *child, budget);
                }
                let next = column.next.clone();
                self.record.push(RecordedColumn {
                    pieces: column.children.clone(),
                    next: next.as_ref().map(Resume::to_bytes),
                    start: self.resume.start(),
                    reach: column.reach,
                });
                column.release(&ctx.arena);
                if let (Some(retained), Some(next)) = (&mut self.retained, &next) {
                    retained.tail = retained.converge(next, ctx.node);
                }
                match next {
                    Some(next) => {
                        self.column = self.column.checked_add(1).expect("column ordinal overflow");
                        self.resume = next;
                        FrameStep::Continue
                    }
                    None => self.end_row(ctx, budget),
                }
            }
            Phase::Spanner => self.place_spanner(ctx, budget),
            Phase::Position => self.position_step(ctx, budget),
            Phase::Release => {
                if let Some(id) = self.refs.pop() {
                    ctx.arena.release(id);
                    FrameStep::Continue
                } else {
                    FrameStep::Finish(FrameAnswer::Layout(self.root.take().unwrap()))
                }
            }
        }
    }
}

impl Drop for Columns {
    fn drop(&mut self) {
        if let Some(arena) = &self.arena {
            for id in self.refs.drain(..).chain(self.root.take()) {
                arena.release(id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculated_infinite_gaps_reach_the_same_limits_as_box_lengths() {
        use exact_layout::{CalcOperator, CalcValue};
        let mut calc = CalcTable::default();
        for (px, expected) in [(10., U::MAX), (-10., U::ZERO), (0., U::ZERO)] {
            let length = CalcExpression {
                px,
                ..Default::default()
            };
            let quotient =
                CalcValue::binary(CalcOperator::Divide, length.into(), CalcValue::Number(0.))
                    .unwrap();
            let gap = LengthValue::Calc(calc.insert_length(quotient).unwrap());
            assert_eq!(
                Gap::new(gap, 16., U::ZERO, &calc).unwrap().sum(1),
                i64::from(expected.raw())
            );
        }
    }

    /// `count` gaps of a decimal percentage sum to the exact product, toward zero, in
    /// each spelling, with and without a pixel term. The seeded defect is the product
    /// of one resolved gap: 25 gaps of 3.5% in 58 px are 3,248 units, and it gives 3,247.
    #[test]
    fn a_percentage_gap_sum_is_exact_for_every_count() {
        let cases = [
            ("3.5", 35, 1000),
            ("9", 9, 100),
            ("0.1", 1, 1000),
            ("33.333", 33_333, 100_000),
            ("12.5", 125, 1000),
            ("99.99", 9999, 10_000),
            ("0.07", 7, 10_000),
            ("150", 150, 100),
        ];
        let mut calc = CalcTable::default();
        let resolved_first = |gap: Gap, count: i64| {
            let px = gap.0.at(gap.1) * count as f64;
            i64::from(U::saturating_from_f64(px, Rounding::Trunc).unwrap().raw())
        };
        let (mut sums, mut short) = (0, 0);
        for (text, numerator, denominator) in cases {
            let percent: AuthoredPercentage = text.parse().unwrap();
            let term = |px| CalcExpression {
                px,
                percent,
                ..Default::default()
            };
            let spellings = [
                (LengthValue::AuthoredPercent(percent), 0),
                (LengthValue::Calc(calc.insert(term(0.))), 0),
                (LengthValue::Calc(calc.insert(term(2.))), 128),
            ];
            for raw in (64..=12_800).step_by(37) {
                for count in 0..=40 {
                    let exact = i64::from(raw) * numerator * count / denominator;
                    for (value, px) in spellings {
                        let gap = Gap::new(value, 16., U::from_raw(raw), &calc).unwrap();
                        assert_eq!(gap.sum(count), exact + px * count, "{text}% of {raw}");
                        sums += 1;
                        short += usize::from(px == 0 && resolved_first(gap, count) != exact);
                    }
                }
            }
        }
        let authored = LengthValue::AuthoredPercent("3.5".parse().unwrap());
        let witness = Gap::new(authored, 16., U::from_raw(58 * 64), &calc).unwrap();
        assert_eq!((witness.sum(25), resolved_first(witness, 25)), (3248, 3247));
        assert!(short > 0);
        println!("GAP {sums} sums exact; the product of a resolved gap is wrong in {short}");
    }
}
