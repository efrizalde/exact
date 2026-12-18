//! Resumable grid placement, sizing and alignment (LLP 1186 E3, E4).
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
pub(crate) mod no_std_prelude {
    pub use alloc::{
        borrow::ToOwned,
        boxed::Box,
        format,
        string::{String, ToString},
        vec,
        vec::Vec,
    };
}
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use no_std_prelude::*;
mod geometry;
mod lanes;
mod named_lines;
mod oof;
mod placement;
mod position;
mod repeat;
mod simple_inline;
mod sizing;
mod style;
mod tracks;

use alloc::collections::{BTreeMap, VecDeque};
use exact_layout::*;
use geometry::*;
pub use named_lines::{valid_name as is_grid_line_name, GridLineNames};
pub use placement::MAX_GRID_TRACKS;
use placement::{Item, Placement};
use position::Positioned;
pub use repeat::auto_repeat_count;
use repeat::RepeatPlan;
use simple_inline::support::ChildFragments;
use sizing::{AxisSizing, Progress};
use style::{as_self, resolve_alignment, ContentAlign};
use tracks::{unit, Contribution};

pub fn register_grid(registry: &mut SolverRegistry) {
    registry.grid = |_, kind| Ok(Box::new(GridFrame::new(kind)));
}

pub fn register_measured_grid(registry: &mut SolverRegistry) {
    registry.grid = |_, kind| {
        Ok(Box::new(GridFrame::with_children(
            kind,
            BoxChildren::measured,
        )))
    };
}

enum Phase {
    Initialize,
    PrepareRepeat(usize),
    Place,
    Size(usize),
    PrepareRows(usize),
    RecordIntrinsicRows(usize),
    ReviewInline,
    Layout,
    Position,
    Forward(usize, bool),
    OutOfFlow,
    Publish,
    Release,
}

struct RowMeasureSpec {
    space: ConstraintSpace,
    exact_only: bool,
    fitted_inline: bool,
}

struct RowMeasured {
    id: FragmentId,
    spec: RowMeasureSpec,
}

impl RowMeasured {
    fn retire(rows: &mut Vec<Option<Self>>, arena: &FragmentArena) {
        if !rows.is_empty() {
            let held = arena.clone();
            let ids: Vec<FragmentId> = core::mem::take(rows)
                .into_iter()
                .flatten()
                .map(|rm| rm.id)
                .collect();
            if !ids.is_empty() {
                arena.retire_values(ids.into_iter().map(move |id| held.release(id)));
            }
        }
    }
}

enum ContributionProbe {
    Column,
    RatioColumn(AspectRatio, ConstraintSpace),
    Row(Option<RowMeasureSpec>),
}

enum Pending {
    ContainerInline,
    Contribution(usize, ContributionProbe),
    FitInline(usize, ItemGeometry, bool),
    Layout(usize, ItemGeometry),
    Positioned(Positioned),
}

#[derive(Default)]
struct GridBaselines {
    first: Option<((usize, usize), LayoutUnit)>,
    last: Option<((usize, usize), LayoutUnit)>,
    shared: [BTreeMap<usize, i64>; 2],
    shared_last: [BTreeMap<usize, i64>; 2],
}

struct LaidOutItem {
    id: FragmentId,
    geometry: ItemGeometry,
}

#[derive(Clone, Copy)]
enum ColumnInput {
    Content(MinMaxSizes),
    Remeasure,
    /// Inline size with a zero column basis for edges, and the row extent
    /// recorded while fitting an intrinsic column or row.
    Orthogonal(LayoutUnit, Option<LayoutUnit>),
    /// Row extent and fitted inline size from column review.
    RowFit {
        row: LayoutUnit,
        inline: LayoutUnit,
    },
}

#[derive(Clone, Copy)]
struct InlineContribution {
    input: ColumnInput,
    // The row can raise the automatic minimum above the initial column cap.
    initial: Contribution,
    revised: Option<(bool, Contribution)>,
}

pub struct GridFrame {
    children_of: fn(NodeKey) -> BoxChildren,
    kind: QuestionKind,
    phase: Phase,
    pending: Option<Pending>,
    geometry: Option<BoxGeometry>,
    placement: Option<Placement>,
    repeats: [RepeatPlan; 2],
    axes: [Option<AxisSizing>; 2],
    intrinsic_min: Option<LayoutUnit>,
    inline_contributions: Vec<(usize, InlineContribution)>,
    inline_cursor: usize,
    column_review: Option<ColumnReview>,
    reviewed_columns: bool,
    repeat_columns: bool,
    repeated_for_intrinsic: bool,
    index: usize,
    refs: ChildFragments,
    laid_out: Vec<LaidOutItem>,
    laid_out_held_from: usize,
    row_measured: Vec<Option<RowMeasured>>,
    children: ChildList,
    out_of_flow: Vec<OutOfFlow>,
    positioned: VecDeque<OutOfFlow>,
    baselines: GridBaselines,
    overflow: LayoutRect,
    scroll_content: Option<ScrollContent>,
    measured_block: bool,
    lanes: Option<Box<lanes::LanesFrame>>,
}

/// The maps a frame keeps an entry of for each item or occupied cell go to the arena
/// when the frame ends, an entry a step.
impl Drop for GridFrame {
    fn drop(&mut self) {
        let Some(arena) = &self.refs.arena else {
            return;
        };
        if self.laid_out_held_from < self.laid_out.len() {
            let held = arena.clone();
            let ids: Vec<FragmentId> = self
                .laid_out
                .drain(self.laid_out_held_from..)
                .map(|item| item.id)
                .collect();
            arena.retire_values(ids.into_iter().map(move |id| held.release(id)));
        }
        RowMeasured::retire(&mut self.row_measured, arena);
        if let Some(placement) = &mut self.placement {
            placement.retire(arena);
        }
    }
}

impl GridFrame {
    pub fn new(kind: &QuestionKind) -> Self {
        Self::with_children(kind, BoxChildren::new)
    }

    fn with_children(kind: &QuestionKind, children_of: fn(NodeKey) -> BoxChildren) -> Self {
        Self {
            children_of,
            kind: kind.clone(),
            phase: Phase::Initialize,
            pending: None,
            geometry: None,
            placement: None,
            repeats: Default::default(),
            axes: [None, None],
            intrinsic_min: None,
            inline_contributions: Vec::new(),
            inline_cursor: 0,
            column_review: None,
            reviewed_columns: false,
            repeat_columns: false,
            repeated_for_intrinsic: false,
            index: 0,
            refs: ChildFragments::default(),
            laid_out: Vec::new(),
            laid_out_held_from: 0,
            row_measured: Vec::new(),
            children: ChildList::default(),
            out_of_flow: Vec::new(),
            positioned: VecDeque::new(),
            baselines: GridBaselines::default(),
            overflow: LayoutRect::default(),
            scroll_content: None,
            measured_block: true,
            lanes: None,
        }
    }

    fn start_layout(&mut self) {
        if let Some(p) = &self.placement {
            self.children = ChildList::with_hint(p.items.len() + p.out_of_flow.len());
        }
        self.overflow = border_box(physical_size(
            self.geometry.as_ref().unwrap().writing,
            self.logical_size(),
        ));
        self.inline_cursor = 0;
        self.phase = Phase::Layout;
    }

    fn minimum_pass(&self, axis: usize) -> bool {
        if matches!(self.kind, QuestionKind::Intrinsic(_)) {
            axis == 0 && self.intrinsic_min.is_none()
        } else {
            self.geometry.as_ref().unwrap().available[axis] == Available::MinContent
        }
    }

    #[inline(never)]
    fn initialize(&mut self, ctx: &StepContext<'_>) -> Result<(), LayoutRefusal> {
        let style = ctx.tree.style(ctx.node);
        self.scroll_content = style.is_scroll_container().then(ScrollContent::default);
        self.geometry = Some(
            BoxGeometry::new(style, &self.kind, ctx.tree.calc_table())
                .map_err(LayoutRefusal::InvalidLength)?,
        );
        if style.grid_container.auto_repeat.iter().any(Option::is_some) {
            self.phase = Phase::PrepareRepeat(0);
            Ok(())
        } else {
            self.start_placement(ctx)
        }
    }

    #[cold]
    #[inline(never)]
    fn prepare_repeat(&mut self, ctx: &StepContext<'_>, axis: usize) -> Result<(), LayoutRefusal> {
        let style = ctx.tree.style(ctx.node);
        let geometry = self.geometry.as_ref().unwrap();
        if !self.repeats[axis].step(style, axis, geometry, ctx.tree.calc_table())? {
            return Ok(());
        }
        if axis == 0 {
            self.phase = Phase::PrepareRepeat(1);
            Ok(())
        } else {
            self.start_placement(ctx)
        }
    }

    fn start_placement(&mut self, ctx: &StepContext<'_>) -> Result<(), LayoutRefusal> {
        let style = ctx.tree.style(ctx.node);
        let explicit = [style.grid.columns.len(), style.grid.rows.len()];
        let mut placement = Placement::new(
            core::array::from_fn(|axis| self.repeats[axis].count(explicit[axis])),
            style.grid_container.auto_flow,
            (self.children_of)(ctx.node),
            ctx.tree.children(ctx.node).len(),
            style.grid_container.track_limit,
        )?;
        // Reconstruct the rows used to fit the grid only when an orthogonal
        // item can resolve its sizing edges differently in the final column.
        if let QuestionKind::Layout(space) | QuestionKind::Measure(space) = &self.kind {
            let fitted = style.size[0] == LengthValue::Auto
                && (space.auto_inline == AutoInline::FitContent
                    || style.display == Display::InlineGrid);
            if fitted || style.uses_intrinsic_keyword(0) {
                placement.intrinsic_grid_mode = Some(style.writing.mode);
            }
        }
        placement.coverage = core::array::from_fn(|axis| {
            style.grid_container.auto_repeat[axis]
                .as_ref()
                .filter(|r| r.fit)
                .map(|_| BTreeMap::new())
        });
        self.placement = Some(placement);
        self.phase = Phase::Place;
        Ok(())
    }

    #[inline(never)]
    fn start_axis(
        &mut self,
        ctx: &StepContext<'_>,
        axis: usize,
        retry: Option<LayoutUnit>,
    ) -> Result<(), UnitDiagnostic> {
        let placement = self.placement.as_ref().unwrap();
        let geometry = self.geometry.as_ref().unwrap();
        let intrinsic_columns = placement.measure_intrinsic_rows && axis == 0;
        let (basis, limits) = if intrinsic_columns {
            (None, [LayoutUnit::ZERO, LayoutUnit::MAX])
        } else if let Some(resolved) = retry {
            (retry, [resolved; 2])
        } else {
            (geometry.basis[axis], geometry.limits[axis])
        };
        let style = ctx.tree.style(ctx.node);
        let calc = ctx.tree.calc_table();
        let gap_value = style.gap[axis];
        let gap = resolve_length(gap_value, basis, calc)?
            .unwrap_or_default()
            .max(LayoutUnit::ZERO);
        let mut sizing = AxisSizing::new(
            placement.first[axis]..placement.end[axis],
            gap,
            basis,
            limits,
            !intrinsic_columns && basis.is_none() && self.minimum_pass(axis),
            geometry.align[axis],
        );
        sizing.ratio_minimum = geometry.ratio_minimum[axis];
        // Cyclic percentages resolve against the size from the first
        // pass. The resolved tracks cannot change that size a second time.
        if axis == 1 && retry.is_none() {
            sizing.intrinsic_bounds = intrinsic_row_bounds(style, &self.kind);
        }
        sizing.fit_range =
            self.repeats[axis].fit_range(style.grid_container.auto_repeat[axis].as_ref());
        sizing.cyclic_percentages = basis.is_none() && gap_value.reads_basis(calc);
        self.axes[axis] = Some(sizing);
        if axis == 0 {
            self.inline_cursor = 0;
        } else if retry.is_none() {
            RowMeasured::retire(&mut self.row_measured, ctx.arena);
        }
        self.phase = Phase::Size(axis);
        Ok(())
    }

    fn item(&self, index: usize) -> Item {
        self.placement.as_ref().unwrap().items[index]
    }

    fn range(&self, item: Item, axis: usize) -> core::ops::Range<usize> {
        item.range(axis, self.placement.as_ref().unwrap().first[axis])
    }

    fn child_question(ctx: &StepContext<'_>, node: NodeKey, kind: QuestionKind) -> FrameStep {
        let solver = ctx.tree.style(node).display.child_solver();
        FrameStep::Ask(Question { solver, node, kind })
    }

    #[inline(never)]
    fn ask_in_flow(
        &mut self,
        ctx: &StepContext<'_>,
        index: usize,
        mut geometry: ItemGeometry,
        measure: bool,
        fitted_inline: bool,
    ) -> Result<FrameStep, UnitDiagnostic> {
        let node = self.item(index).node;
        let style = ctx.tree.style(node);
        if geometry.fit_inline && !measure && style.aspect_ratio.is_some() {
            let parent = self.geometry.as_ref().unwrap().writing;
            geometry.resolve_inline_fit(style, parent, None, ctx.tree.calc_table())?;
        }
        if geometry.fit_inline {
            let space = &geometry.space;
            let has_kw = style.uses_intrinsic_keyword(0);
            let kind = QuestionKind::Intrinsic(IntrinsicInput {
                ignore_preferred_inline_size: has_kw,
                ignore_inline_bounds: has_kw || space.orthogonal_flow,
                definite_block: space.fixed[1].filter(|v| v.1 .0).map(|v| v.0),
                ..inline_content(space, ctx.tree.epoch(node))
            });
            self.pending = Some(Pending::FitInline(index, geometry, measure));
            return Ok(Self::child_question(ctx, node, kind));
        }
        geometry.fit_block(style, ctx.tree.calc_table())?;
        let kind = if measure {
            let can_save = !matches!(self.kind, QuestionKind::Intrinsic(_))
                && (self.column_review.is_none() || self.reviewed_columns);
            let spec = if can_save {
                let deps = ctx.tree.deps(node);
                let block_independent = row_basis_independent(deps)
                    && style.aspect_ratio.is_none()
                    && !style.has_intrinsic_bounds(1)
                    && !style.establishes_columns()
                    && !style.is_scroll_container()
                    && style.writing.mode == WritingMode::HorizontalTb;
                if block_independent {
                    let natural_ok = natural_grid_item(ctx.tree, node, style);
                    let fixed_or_non_stretch = deps.available_block == 0
                        && (style.size[1] != LengthValue::Auto
                            || !matches!(
                                geometry.align[1],
                                AlignSelf::Normal | AlignSelf::Stretch
                            )
                            || style.leaf_sizing.is_replaced()
                            || !geometry.margin[1].iter().all(Option::is_some));
                    (natural_ok || fixed_or_non_stretch).then_some(RowMeasureSpec {
                        space: geometry.space,
                        exact_only: !natural_ok,
                        fitted_inline,
                    })
                } else {
                    None
                }
            } else {
                None
            };
            let ask_layout = spec.is_some() && matches!(self.kind, QuestionKind::Layout(_));
            self.pending = Some(Pending::Contribution(index, ContributionProbe::Row(spec)));
            if ask_layout {
                QuestionKind::Layout(geometry.space)
            } else {
                QuestionKind::Measure(geometry.space)
            }
        } else {
            let kind = QuestionKind::Layout(geometry.space);
            self.pending = Some(Pending::Layout(index, geometry));
            kind
        };
        Ok(Self::child_question(ctx, node, kind))
    }

    // Sizing and placement both visit items in order, including those
    // without a contribution. Advance once even if a repeat skips the item.
    fn next_column(&mut self, index: usize) -> Option<&InlineContribution> {
        let (item, value) = self.inline_contributions.get(self.inline_cursor)?;
        if *item != index {
            return None;
        }
        self.inline_cursor += 1;
        Some(value)
    }

    #[inline(never)]
    fn collect(
        &mut self,
        ctx: &StepContext<'_>,
        axis: usize,
        index: usize,
    ) -> Result<Option<FrameStep>, UnitDiagnostic> {
        let item = self.item(index);
        let range = self.range(item, axis);
        let prior = if axis == 0 {
            self.next_column(index).copied()
        } else {
            None
        };
        let need = self.axes[axis].as_ref().unwrap().contribution_need(&range);
        if need == sizing::ContributionNeed::None {
            return Ok(None);
        }
        if axis == 1 {
            let geometry = self.item_geometry(ctx, item, Some(1))?;
            let parent = self.geometry.as_ref().unwrap();
            let child = ctx.tree.style(item.node);
            if parent.writing.mode.is_vertical() != child.writing.mode.is_vertical() {
                // The column supplies the padding basis. Inline lengths
                // that depend on the row cannot size that row (Grid §11.5).
                let space = &geometry.space;
                let kind =
                    QuestionKind::Intrinsic(inline_content(space, ctx.tree.epoch(item.node)));
                self.pending = Some(Pending::Contribution(index, ContributionProbe::Row(None)));
                return Ok(Some(Self::child_question(ctx, item.node, kind)));
            }
            if let Some(saved) = self.row_measured.get(index).and_then(Option::as_ref) {
                if self.try_reuse_row_measured(ctx, saved, &geometry) {
                    let id = saved.id;
                    return self.advance_contribution(
                        ctx,
                        index,
                        ContributionProbe::Row(None),
                        FrameAnswer::Layout(id),
                    );
                }
                if let Some(old) = self.row_measured[index].take() {
                    ctx.arena.release(old.id);
                }
            }
            return Ok(Some(self.ask_in_flow(ctx, index, geometry, true, false)?));
        }
        let parent = self.geometry.as_ref().unwrap();
        let child = ctx.tree.style(item.node);
        if let Some(contribution) = prior {
            let part = match contribution.revised {
                Some((max_pass, revised))
                    if self.reviewed_columns && max_pass == self.intrinsic_min.is_some() =>
                {
                    revised
                }
                _ => contribution.initial,
            };
            self.axes[axis].as_mut().unwrap().contribution(range, part);
            return Ok(None);
        }
        if self.axes[1].is_none()
            && (parent.writing.mode.is_vertical() != child.writing.mode.is_vertical()
                || row_dependent_ratio(child, ctx.tree.calc_table())?.is_some())
        {
            // An orthogonal or ratio contribution needs the row maxima. Initialize
            // their prefix once, then resume this column measurement.
            self.start_axis(ctx, 1, None)?;
            self.phase = Phase::PrepareRows(index);
            return Ok(None);
        }
        let calc = ctx.tree.calc_table();
        let specified = resolve_length(child.size[0], None, calc)?;
        let authored_min = resolve_length(child.min_size[0], None, calc)?;
        let can_skip_intrinsic = child.writing == parent.writing
            && child.aspect_ratio.is_none()
            && child.leaf_sizing == LeafSizing::Intrinsic
            && !ctx.tree.has_measured_leaf(item.node)
            && ctx.tree.hints(item.node).intrinsic_depends_on_block == 0
            && child.flex_item_keywords == FlexItemKeywords::default()
            && !child.uses_intrinsic_keyword(0)
            && (specified.is_some()
                || (need == sizing::ContributionNeed::MinOnly
                    && (authored_min.is_some()
                        || !matches!(child.overflow[0], Overflow::Visible | Overflow::Clip))));
        if can_skip_intrinsic {
            return self.advance_contribution(
                ctx,
                index,
                ContributionProbe::Column,
                FrameAnswer::Intrinsic(MinMaxSizes::default()),
            );
        }
        self.measure_column(ctx, index).map(Some)
    }

    fn measure_column(
        &mut self,
        ctx: &StepContext<'_>,
        index: usize,
    ) -> Result<FrameStep, UnitDiagnostic> {
        let item = self.item(index);
        let parent = self.geometry.as_ref().unwrap();
        let child = ctx.tree.style(item.node);
        let calc = ctx.tree.calc_table();
        if parent.writing.mode.is_vertical() != child.writing.mode.is_vertical() {
            let (probe, kind) = self.orthogonal_column(ctx, item)?;
            self.pending = Some(Pending::Contribution(index, probe));
            return Ok(Self::child_question(ctx, item.node, kind));
        }
        let row_dependent = row_dependent_ratio(child, calc)?.is_some();
        // A replaced item's ratio can come from its host. Measure the
        // leaf again once the rows supply the missing block constraint.
        let (block_basis, definite_block) = if !child.leaf_sizing.is_replaced() {
            (parent.basis[1].filter(|_| !row_dependent), None)
        } else if matches!(self.phase, Phase::ReviewInline) {
            let rows = self.axes[1].as_ref().unwrap();
            let area = self.item_geometry(ctx, item, Some(0))?;
            let fixed = area.space.fixed[1].map(|(v, _)| v);
            let layout = !matches!(self.kind, QuestionKind::Intrinsic(_));
            let basis = if fixed.is_some()
                || matches!(self.column_review, Some(ColumnReview::RowArea))
                || layout && rows.depends_on_resolved_size()
                || block_reads_percentage(child, calc)
            {
                Some(area.size[1])
            } else {
                rows.fixed_maximum(&self.range(item, 1))
            };
            (basis, fixed)
        } else {
            (None, None)
        };
        let kind = QuestionKind::Intrinsic(IntrinsicInput {
            writing: child.writing,
            epoch: ctx.tree.epoch(item.node),
            env: parent.env,
            percent_basis: [None, block_basis],
            definite_block,
            ignore_preferred_inline_size: row_dependent,
            ignore_inline_bounds: row_dependent,
            ..Default::default()
        });
        self.pending = Some(Pending::Contribution(index, ContributionProbe::Column));
        Ok(Self::child_question(ctx, item.node, kind))
    }

    #[inline(never)]
    fn advance_contribution(
        &mut self,
        ctx: &StepContext<'_>,
        index: usize,
        probe: ContributionProbe,
        answer: FrameAnswer,
    ) -> Result<Option<FrameStep>, UnitDiagnostic> {
        let axis = usize::from(matches!(probe, ContributionProbe::Row(_)));
        let item = self.item(index);
        let parent = self.geometry.as_ref().unwrap();
        let style = ctx.tree.style(item.node);
        let inline_basis = if axis == 0 {
            None
        } else {
            Some(self.axes[0].as_ref().unwrap().area(self.range(item, 0)).1)
        };
        let margin = logical_edges(
            parent.writing,
            resolve_lengths(style.margin, [inline_basis; 4], ctx.tree.calc_table())?
                .map(Option::unwrap_or_default),
        )[axis];
        let margins = margin[0] + margin[1];
        let calc = ctx.tree.calc_table();
        let orthogonal = parent.writing.mode.is_vertical() != style.writing.mode.is_vertical();
        let axis_edges = box_edges(style, inline_basis, calc)?;
        let (content, measured_baseline, orthogonal_inline) = match answer {
            FrameAnswer::Intrinsic(sizes) => {
                if let ContributionProbe::RatioColumn(ratio, mut space) = probe {
                    let inline = ratio_column_inline(style, &space, sizes, axis_edges, calc)?;
                    if style.size[1].is_auto_or_intrinsic() && style.ratio_can_grow_to_content(1) {
                        // The ratio supplies a floor. Measure the block contents
                        // at the fitted inline size in case they need more room.
                        space.fixed[0] = Some((inline, Definite(true)));
                        space.ignore_own_bounds[0] = true;
                        space.ignore_own_size[0] = true;
                        self.pending =
                            Some(Pending::Contribution(index, ContributionProbe::Column));
                        return Ok(Some(Self::child_question(
                            ctx,
                            item.node,
                            QuestionKind::Measure(space),
                        )));
                    }
                    let size = style.transfer_border_size(ratio, axis_edges, 1, inline);
                    (MinMaxSizes::fixed(size), None, Some(inline))
                } else {
                    (sizes, None, None)
                }
            }
            FrameAnswer::Layout(id) => {
                let (proof, f_size, f_baselines, can_reuse) = ctx.arena.with(id, |fragment| {
                    (
                        fragment.proof,
                        fragment.size,
                        fragment.baselines,
                        fragment.proof != HeightProof::Unproved
                            && fragment.out_of_flow.is_empty()
                            && (fragment.scroll.is_none() || non_scrolling_overflow(style)),
                    )
                });
                self.measured_block &= proof != HeightProof::Unproved;
                if let ContributionProbe::Row(Some(spec)) = probe {
                    if can_reuse {
                        if self.row_measured.is_empty() {
                            let count = self.placement.as_ref().unwrap().items.len();
                            self.row_measured.resize_with(count, || None);
                        }
                        ctx.arena.retain(id);
                        self.row_measured[index] = Some(RowMeasured { id, spec });
                    }
                }
                let measured = logical_size(parent.writing, f_size);
                let mut size = measured[axis];
                // A row-dependent height contributes the fitted width through
                // the ratio, even if taller content overflows the item.
                if axis == 1
                    && !orthogonal
                    && !style.leaf_sizing.is_replaced()
                    && depends_on_area(style.size[1], calc)
                {
                    if let Some(ratio) = AspectRatio::preferred(style.aspect_ratio)? {
                        size = style.transfer_border_size(ratio, axis_edges, 1, measured[0]);
                    }
                }
                (
                    MinMaxSizes::fixed(size),
                    Some(f_baselines),
                    (axis == 0 && orthogonal).then_some(measured[1]),
                )
            }
        };
        let child_axis = axis ^ usize::from(orthogonal);
        let column_ratio = if axis == 0 && !orthogonal {
            row_dependent_ratio(style, calc)?
        } else {
            None
        };
        let preferred = resolve_length(style.size[child_axis], None, calc)?;
        let edges = axis_edges[child_axis];
        let outer_size = |v: LayoutUnit| style.specified_border_size(v, child_axis, edges);
        let min_bound =
            resolve_length(style.min_size[child_axis], None, calc)?.map_or(edges, outer_size);
        let max_bound = resolve_length(style.max_size[child_axis], None, calc)?
            .map_or(LayoutUnit::MAX, outer_size);
        let limits = [min_bound, max_bound];
        let MinMaxSizes {
            min_content,
            max_content,
        } = if axis == 1 && orthogonal {
            let content = self.orthogonal_row_content(ctx, item, axis_edges, content)?;
            let limits = content.inline_limits(style, limits, None, false);
            let mut sizes = content.constrained(
                limits,
                style.size[0].intrinsic_keyword(),
                preferred.map(outer_size),
            );
            // A replaced item's cyclic percentage can shrink its min-content
            // contribution to the independent minimum. Its max-content size
            // still uses the natural dimensions (CSS Sizing 3 §5.2.1).
            if style.leaf_sizing.is_replaced()
                && (style.size[0].reads_basis(calc) || style.max_size[0].reads_basis(calc))
            {
                sizes.min_content = limits[0];
            } else if let Some(block) = parent.basis[1] {
                sizes.max_content = sizes
                    .max_content
                    .min(block - margins)
                    .max(sizes.min_content);
            }
            sizes
        } else if let Some(ratio) = column_ratio {
            let rows = self.axes[1].as_ref().unwrap();
            let area = rows
                .fixed_maximum(&self.range(item, 1))
                .map(|row| {
                    ItemGeometry::new(
                        (parent, ctx.tree.style(ctx.node)),
                        (style, ctx.tree.has_measured_leaf(item.node)),
                        [(0, LayoutUnit::ZERO), (0, row)],
                        false,
                        calc,
                    )
                })
                .transpose()?;
            ratio_column_sizes(style, ratio, axis_edges, content, area.as_ref(), calc)?
        } else if child_axis == 1 && style.min_size[1].is_intrinsic_keyword() {
            // The measured minimum can exceed a numeric maximum.
            content
        } else {
            let specified = preferred.filter(|_| !style.has_intrinsic_bounds(child_axis));
            content.constrained(limits, None, specified.map(outer_size))
        };
        let span = self.range(item, axis);
        let horizontal = axis == usize::from(!parent.writing.mode.is_vertical());
        let mut baseline = None;
        if span.len() == 1 && (horizontal || (axis == 1 && measured_baseline.is_some())) {
            let align = item_alignment(ctx.tree.style(ctx.node), style, axis).0;
            let last = align == AlignSelf::LastBaseline;
            let lines = measured_baseline.unwrap_or_default();
            if (last || align == AlignSelf::Baseline)
                && !logical_edges(parent.writing, style.margin)[axis].contains(&LengthValue::Auto)
                && !(horizontal && cyclic_baseline(style, lines, last, calc))
            {
                let end = last ^ (horizontal && parent.writing.reversed_physical_axes()[1]);
                let distances = [min_content, max_content].map(|size| {
                    let offset = if horizontal {
                        lines.horizontal(parent.writing.mode, style.writing.mode, size, last)
                    } else {
                        lines.for_alignment(last).unwrap_or(size)
                    };
                    let distance = if last { size - offset } else { offset };
                    distance + margin[usize::from(end)]
                });
                baseline = Some((end, distances));
            }
        }
        let specified_size =
            preferred.is_some() || prefers_intrinsic_endpoint(style.size[child_axis]);
        let automatic = !specified_size && style.automatic_content_minimum(child_axis);
        let explicit_minimum =
            if specified_size || child_axis == 0 && style.min_size[0].is_intrinsic_keyword() {
                min_content
            } else {
                min_bound
            };
        let minimum = if automatic {
            min_content
        } else {
            explicit_minimum
        };
        let contribution = Contribution {
            baseline,
            specified_size,
            cap_automatic_minimum: automatic,
            minimum: minimum + margins,
            authored_minimum: min_bound + margins,
            explicit_minimum: explicit_minimum + margins,
            min_content: min_content + margins,
            max_content: max_content + margins,
            ..Default::default()
        };
        let replaced_reads_row = || {
            block_reads_percentage(style, calc)
                || style.size[1] == LengthValue::Auto
                    && item_alignment(ctx.tree.style(ctx.node), style, 1).0 == AlignSelf::Stretch
                    && !logical_edges(parent.writing, style.margin)[1].contains(&LengthValue::Auto)
        };
        if matches!(self.phase, Phase::ReviewInline) {
            let input = self.inline_contributions[self.index].1.input;
            if let (ColumnInput::Orthogonal(initial, prior), Some(inline)) =
                (input, orthogonal_inline)
            {
                self.inline_contributions[self.index].1.input =
                    self.review_row_fit(item, initial, prior, inline);
            }
            self.revise_column(item, contribution, orthogonal || replaced_reads_row());
            self.index += 1;
            return Ok(None);
        }
        if axis == 0 && !self.reviewed_columns {
            if self.inline_contributions.capacity() == 0 {
                self.inline_contributions =
                    Vec::with_capacity(self.placement.as_ref().unwrap().items.len());
            }
            let input = if orthogonal {
                self.column_review = Some(ColumnReview::RowArea);
                orthogonal_inline
                    .filter(|_| {
                        !matches!(self.kind, QuestionKind::Intrinsic(_))
                            && orthogonal_fit_reads_edges(style, calc)
                    })
                    .map_or(ColumnInput::Remeasure, |v| ColumnInput::Orthogonal(v, None))
            } else if style.leaf_sizing.is_replaced()
                && (style.uses_stretch(1) || replaced_reads_row())
            {
                self.column_review.get_or_insert(ColumnReview::ReplacedOnly);
                ColumnInput::Remeasure
            } else {
                if column_ratio.is_some() {
                    self.column_review = Some(ColumnReview::RowArea);
                }
                ColumnInput::Content(content)
            };
            self.inline_contributions.push((
                index,
                InlineContribution {
                    input,
                    initial: contribution,
                    revised: None,
                },
            ));
        }
        self.axes[axis]
            .as_mut()
            .unwrap()
            .contribution(span, contribution);
        Ok(None)
    }

    fn revise_column(&mut self, item: Item, contribution: Contribution, reads_row: bool) {
        if reads_row {
            let span = self.range(item, 1);
            let uses_content = self.column_uses_content(item);
            let rows = self.axes[1].as_mut().unwrap();
            if uses_content {
                // The column used the row even if its contribution stayed the same.
                rows.used_by_columns = true;
            } else if rows.intrinsic_or_flexible(&span) {
                // An explicit minimum keeps its first measurement when
                // it helped size the row it would now depend on.
                return;
            }
        }
        let stored = &mut self.inline_contributions[self.index].1;
        if contribution != stored.initial {
            stored.revised = Some((self.intrinsic_min.is_some(), contribution));
            self.repeat_columns = true;
        }
    }

    #[inline(never)]
    fn intrinsic_answer(
        &mut self,
        ctx: &StepContext<'_>,
    ) -> Result<Option<FrameAnswer>, UnitDiagnostic> {
        let size = self.axes[0].as_ref().unwrap().inner + self.geometry.as_ref().unwrap().edges[0];
        if let (Some(min_content), QuestionKind::Intrinsic(input)) =
            (self.intrinsic_min, &self.kind)
        {
            let raw = MinMaxSizes {
                min_content,
                max_content: size.max(min_content),
            };
            let geom = self.geometry.as_ref().unwrap();
            let style = ctx.tree.style(ctx.node);
            let raw = if !input.ignore_preferred_inline_size
                && !input.ignore_inline_bounds
                && (style.uses_intrinsic_keyword(0)
                    || style.flex_item_keywords.preferred(0).is_some())
            {
                geom.inline_transfer(style)
                    .map_or(raw, |fit| fit.apply(raw))
            } else {
                raw
            };
            let limits = geom.limits[0].map(|v| v + geom.edges[0]);
            let out = input.inline_contribution(style, raw, limits, None);
            return Ok(Some(FrameAnswer::Intrinsic(out)));
        }
        self.intrinsic_min = Some(size);
        self.reviewed_columns = false;
        self.repeat_columns = false;
        self.start_axis(ctx, 0, None)?;
        Ok(None)
    }

    #[inline(never)]
    fn finish_axis(
        &mut self,
        ctx: &StepContext<'_>,
        axis: usize,
    ) -> Result<Option<FrameAnswer>, UnitDiagnostic> {
        let intrinsic = matches!(self.kind, QuestionKind::Intrinsic(_));
        let style = ctx.tree.style(ctx.node);
        if self.placement.as_ref().unwrap().measure_intrinsic_rows {
            // The first orthogonal measurement prepared the row tracks.
            self.phase = if axis == 0 && self.axes[1].is_some() {
                Phase::Size(1)
            } else {
                Phase::RecordIntrinsicRows(0)
            };
            return Ok(None);
        }
        let sizing = self.axes[axis].as_ref().unwrap();
        // Review columns against the intrinsic rows before resolving
        // percentages that depend on the grid's own block size.
        if axis == 1 && self.column_review.is_some() && !self.reviewed_columns {
            self.index = 0;
            self.phase = Phase::ReviewInline;
        } else if !(intrinsic && axis == 0) && sizing.needs_definite_pass() {
            self.start_axis(ctx, axis, Some(sizing.inner))?;
        } else if axis == 0 {
            if intrinsic && (self.column_review.is_none() || self.reviewed_columns) {
                return self.intrinsic_answer(ctx);
            }
            let geometry = self.geometry.as_mut().unwrap();
            if let QuestionKind::Measure(space) | QuestionKind::Layout(space) = &self.kind {
                let repeats = &style.grid_container.auto_repeat;
                let columns = repeats[0].is_some()
                    && geometry.basis[0].is_none()
                    && style.size[0].is_intrinsic_keyword();
                let block = geometry.basis[1];
                geometry.fit_ratio_block(style, space, sizing.inner, false);
                let rows = repeats[1].is_some() && geometry.basis[1] != block;
                if !self.repeated_for_intrinsic && (columns || rows) {
                    // Freeze the used width so the new placement cannot
                    // feed a different column contribution back into the count.
                    self.repeated_for_intrinsic = true;
                    geometry.basis[0] = Some(sizing.inner);
                    self.repeats = Default::default();
                    self.inline_contributions.clear();
                    self.column_review = None;
                    self.reviewed_columns = false;
                    self.repeat_columns = false;
                    self.axes = [None, None];
                    self.placement.take().unwrap().retire(ctx.arena);
                    self.phase = Phase::PrepareRepeat(0);
                    return Ok(None);
                }
            }
            let resolved = self.axes[1]
                .as_ref()
                .filter(|_| self.reviewed_columns)
                .and_then(AxisSizing::reviewed_basis);
            if self.axes[1]
                .as_ref()
                .is_some_and(|rows| rows.prepared_for(geometry.basis[1]))
            {
                self.phase = Phase::Size(1);
            } else {
                self.start_axis(ctx, 1, resolved)?;
            }
        } else {
            self.start_layout();
        }
        Ok(None)
    }

    #[inline(never)]
    fn record_layout(
        &mut self,
        ctx: &StepContext<'_>,
        index: usize,
        mut geometry: ItemGeometry,
        id: FragmentId,
        already_retained: bool,
    ) {
        let parent = self.geometry.as_ref().unwrap();
        let item = self.item(index);
        let (size, lines) = ctx
            .arena
            .with(id, |f| (logical_size(parent.writing, f.size), f.baselines));
        let axis = usize::from(!parent.writing.mode.is_vertical());
        let align = geometry.align[axis];
        let last = align == AlignSelf::LastBaseline;
        if (last || align == AlignSelf::Baseline)
            && cyclic_baseline(
                ctx.tree.style(item.node),
                lines,
                last,
                ctx.tree.calc_table(),
            )
            && self.axes[axis]
                .as_ref()
                .unwrap()
                .intrinsic_or_flexible(&self.range(item, axis))
        {
            geometry.align[axis] = if last ^ parent.writing.reversed_physical_axes()[1] {
                AlignSelf::End
            } else {
                AlignSelf::Start
            };
            geometry.safe[axis] = true;
        }
        for (axis, sz) in size.into_iter().enumerate() {
            let Some((b, use_end)) = geometry.baseline(parent.writing, axis, sz, lines) else {
                continue;
            };
            let track = self.range(item, axis);
            if !use_end {
                let ascent = i64::from(b.raw())
                    + i64::from(geometry.margin[axis][0].unwrap_or_default().raw());
                self.baselines.shared[axis]
                    .entry(track.start)
                    .and_modify(|cur| *cur = (*cur).max(ascent))
                    .or_insert(ascent);
            } else {
                let descent = i64::from((sz - b).raw())
                    + i64::from(geometry.margin[axis][1].unwrap_or_default().raw());
                let key = track.end.saturating_sub(1);
                self.baselines.shared_last[axis]
                    .entry(key)
                    .and_modify(|cur| *cur = (*cur).max(descent))
                    .or_insert(descent);
            }
        }
        if !already_retained {
            ctx.arena.retain(id);
        }
        // The list takes its room once: one that doubled would move half the items in a
        // step.
        if self.laid_out.capacity() == 0 {
            self.laid_out = Vec::with_capacity(self.placement.as_ref().unwrap().items.len());
        }
        self.laid_out.push(LaidOutItem { id, geometry });
    }

    fn try_reuse_row_measured(
        &self,
        ctx: &StepContext<'_>,
        saved: &RowMeasured,
        layout_geo: &ItemGeometry,
    ) -> bool {
        let spec = &saved.spec;
        let space = &layout_geo.space;
        if spec.space.writing != space.writing
            || spec.space.percent_basis[0] != space.percent_basis[0]
            || spec.space.available[0] != space.available[0]
            || spec.fitted_inline != layout_geo.fit_inline
            || (!spec.fitted_inline && spec.space.fixed[0] != space.fixed[0])
        {
            return false;
        }
        if space.fixed[1] == spec.space.fixed[1] {
            return true;
        }
        let Some((target_h, Definite(true))) = space.fixed[1].filter(|_| !spec.exact_only) else {
            return false;
        };
        let writing = self.geometry.as_ref().unwrap().writing;
        ctx.arena
            .with(saved.id, |f| logical_size(writing, f.size)[1] == target_h)
    }

    fn logical_size(&self) -> [LayoutUnit; 2] {
        let edges = self.geometry.as_ref().unwrap().edges;
        core::array::from_fn(|axis| self.axes[axis].as_ref().unwrap().inner + edges[axis])
    }

    // `place_child`, `position_next`, `ask_positioned`, and `publish` live in `oof.rs`.

    /// A grid scroll container's reversed physical axes; content alignment
    /// opens no start side (the pinned browser's `scroll-content-alignment`
    /// controls).
    fn scroll_axes(style: &BoxStyle) -> [bool; 2] {
        style.writing.reversed_physical_axes()
    }

    #[inline(never)]
    fn place_fragment(
        &mut self,
        ctx: &StepContext<'_>,
        id: FragmentId,
        offset: LayoutPoint,
        in_flow: bool,
    ) {
        let (overflow, f_size, has_oof) = ctx.arena.with(id, |f| {
            (
                f.overflow_for_parent(ctx.tree.style(f.node)),
                f.size,
                !f.out_of_flow.is_empty(),
            )
        });
        self.place_fragment_with(ctx, id, offset, overflow, f_size, has_oof, in_flow, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn place_fragment_with(
        &mut self,
        ctx: &StepContext<'_>,
        id: FragmentId,
        offset: LayoutPoint,
        overflow: LayoutRect,
        f_size: LayoutSize,
        has_oof: bool,
        in_flow: bool,
        owned: bool,
    ) {
        // One accumulator a contribution: a scroll container publishes its
        // scroll bounds; any other grid its overflow rectangle, which a
        // child's contribution already unites with its border box.
        if self.scroll_content.is_some() {
            let style = ctx.tree.style(ctx.node);
            let size = physical_size(style.writing, self.logical_size());
            let port = style.scrollport(size);
            let axes = Self::scroll_axes(style);
            let scroll = self.scroll_content.as_mut().unwrap();
            if in_flow {
                scroll.include_in_flow(overflow, offset, port, axes);
            } else {
                scroll.include_positioned(overflow, offset, f_size, port, axes);
            }
        } else {
            self.overflow = union(self.overflow, overflow, offset);
        }
        let placed = PlacedChild {
            offset,
            fragment: id,
        };
        if owned {
            self.children.push_retained(ctx.arena, placed);
        } else {
            self.children.push(ctx.arena, placed);
        }
        if has_oof {
            self.phase = Phase::Forward(0, in_flow);
        }
    }

    fn finish_layout(&mut self) -> FrameStep {
        FrameStep::Finish(FrameAnswer::Layout(self.refs.root.take().unwrap()))
    }

    fn advance(
        &mut self,
        ctx: &mut StepContext<'_>,
        budget: &mut Budget,
    ) -> Result<FrameStep, LayoutRefusal> {
        while budget.charge(1) {
            if let Some(pending) = self.pending.take() {
                let answer = ctx.child.expect("grid child answer expected")?;
                match pending {
                    Pending::ContainerInline => {
                        let FrameAnswer::Intrinsic(sizes) = answer else {
                            unreachable!("container fit returns intrinsic inline sizes")
                        };
                        self.fit_container(ctx, sizes)?;
                    }
                    Pending::Contribution(index, probe) => {
                        if let Some(step) = self.advance_contribution(ctx, index, probe, answer)? {
                            return Ok(step);
                        }
                    }
                    Pending::FitInline(index, mut geometry, measure) => {
                        let FrameAnswer::Intrinsic(sizes) = answer else {
                            unreachable!("fit-content question returns inline sizes")
                        };
                        let style = ctx.tree.style(self.item(index).node);
                        let parent = self.geometry.as_ref().unwrap().writing;
                        geometry.resolve_inline_fit(
                            style,
                            parent,
                            Some(sizes),
                            ctx.tree.calc_table(),
                        )?;
                        return Ok(self.ask_in_flow(ctx, index, geometry, measure, true)?);
                    }
                    Pending::Layout(index, geometry) => {
                        let FrameAnswer::Layout(id) = answer else {
                            panic!("grid child layout returned intrinsic sizes")
                        };
                        self.record_layout(ctx, index, geometry, id, false);
                    }
                    Pending::Positioned(mut position) => {
                        let style = ctx.tree.style(position.node);
                        let Some(id) = position.fit.accept(answer, style) else {
                            return Ok(self.ask_positioned(ctx, position));
                        };
                        let offset = position.offset(ctx.arena.with(id, |f| f.size));
                        self.place_fragment(ctx, id, offset, false);
                    }
                }
                continue;
            }

            match self.phase {
                Phase::Initialize => {
                    self.refs.arena = Some(ctx.arena.clone());
                    self.initialize(ctx)?;
                    if let Some(input) = self.container_probe(ctx) {
                        self.pending = Some(Pending::ContainerInline);
                        let kind = QuestionKind::Intrinsic(input);
                        return Ok(Self::child_question(ctx, ctx.node, kind));
                    }
                }
                Phase::PrepareRepeat(axis) => self.prepare_repeat(ctx, axis)?,
                Phase::Place => {
                    if self.placement.as_mut().unwrap().step(ctx)? {
                        self.start_axis(ctx, 0, None)?;
                    }
                }
                Phase::Size(_) | Phase::PrepareRows(_) => {
                    let axis = if let Phase::Size(axis) = self.phase {
                        axis
                    } else {
                        1
                    };
                    let count = self.placement.as_ref().unwrap().items.len();
                    let sizing = self.axes[axis].as_mut().unwrap();
                    let coverage = self.placement.as_ref().unwrap().coverage[axis].as_ref();
                    match sizing.step(
                        ctx,
                        axis,
                        count,
                        &self.repeats[axis],
                        coverage,
                        #[cfg(debug_assertions)]
                        budget,
                    ) {
                        Progress::Continue => {}
                        Progress::Initialized => {
                            if let Phase::PrepareRows(index) = self.phase {
                                self.phase = Phase::Size(0);
                                return Ok(self.measure_column(ctx, index)?);
                            }
                        }
                        Progress::Refused(error) => return Err(error),
                        Progress::Collect(index) => {
                            if let Some(question) = self.collect(ctx, axis, index)? {
                                return Ok(question);
                            }
                        }
                        Progress::Done => {
                            if let Some(answer) = self.finish_axis(ctx, axis)? {
                                return Ok(FrameStep::Finish(answer));
                            }
                        }
                    }
                }
                Phase::RecordIntrinsicRows(slot) => {
                    if let Some((index, c)) = self.inline_contributions.get(slot) {
                        if let ColumnInput::Orthogonal(initial, _) = c.input {
                            let item = self.item(*index);
                            let span = self.range(item, 1);
                            let rows = self.axes[1].as_ref().unwrap();
                            let columns = self.axes[0].as_ref().unwrap();
                            let row = rows.area(span.clone()).1;
                            // Two fixed maxima need no intrinsic fit. A percentage
                            // column can become fixed once its grid has a width.
                            if rows.fixed_maximum(&span) != Some(row)
                                || columns.fixed_maximum(&self.range(item, 0)).is_none()
                            {
                                self.inline_contributions[slot].1.input =
                                    ColumnInput::Orthogonal(initial, Some(row));
                            }
                        }
                        self.phase = Phase::RecordIntrinsicRows(slot + 1);
                    } else {
                        self.placement.as_mut().unwrap().measure_intrinsic_rows = false;
                        self.start_axis(ctx, 0, None)?;
                    }
                }
                Phase::ReviewInline => {
                    // CSS Grid §12.1 allows one column repeat per size question.
                    if self.index < self.inline_contributions.len() {
                        #[cfg(debug_assertions)]
                        {
                            budget.layout_work.grid_ratio_items += 1;
                        }
                        let (index, part) = &self.inline_contributions[self.index];
                        let ColumnInput::Content(content) = part.input else {
                            return Ok(self.measure_column(ctx, *index)?);
                        };
                        self.review_ratio_column(ctx, self.item(*index), content)?;
                        self.index += 1;
                    } else {
                        self.index = 0;
                        self.reviewed_columns = true;
                        let result = if self.repeat_columns {
                            self.start_axis(ctx, 0, None).map(|_| None)
                        } else if matches!(self.kind, QuestionKind::Intrinsic(_)) {
                            self.intrinsic_answer(ctx)
                        } else {
                            self.finish_axis(ctx, 1)
                        };
                        if let Some(answer) = result? {
                            return Ok(FrameStep::Finish(answer));
                        }
                    }
                }
                Phase::Layout => {
                    if let Some(&item) = self.placement.as_ref().unwrap().items.get(self.index) {
                        let index = self.index;
                        let geometry = self.layout_geometry(ctx, item, index)?;
                        self.index += 1;
                        if let Some(saved) = self.row_measured.get_mut(index).and_then(Option::take)
                        {
                            if self.try_reuse_row_measured(ctx, &saved, &geometry) {
                                self.record_layout(ctx, index, geometry, saved.id, true);
                                continue;
                            }
                            ctx.arena.release(saved.id);
                        }
                        return Ok(self.ask_in_flow(ctx, index, geometry, false, false)?);
                    }
                    self.index = 0;
                    self.phase = Phase::Position;
                }
                Phase::Position => {
                    if self.index < self.laid_out.len() {
                        self.place_child(ctx, self.index)?;
                        self.index += 1;
                    } else {
                        self.index = 0;
                        let has_oof = !self.placement.as_ref().unwrap().out_of_flow.is_empty()
                            || !self.positioned.is_empty();
                        self.phase = if has_oof {
                            Phase::OutOfFlow
                        } else {
                            Phase::Publish
                        };
                    }
                }
                Phase::Forward(index, in_flow) => {
                    let child = self.children.get(self.children.len() - 1).unwrap();
                    let (entry, oof_len) = ctx.arena.with(child.fragment, |fragment| {
                        (
                            fragment.out_of_flow[index].forwarded(child.offset, fragment, ctx.tree),
                            fragment.out_of_flow.len(),
                        )
                    });
                    self.positioned.push_back(entry);
                    self.phase = if index + 1 < oof_len {
                        Phase::Forward(index + 1, in_flow)
                    } else if in_flow {
                        Phase::Position
                    } else {
                        Phase::OutOfFlow
                    };
                }
                Phase::OutOfFlow => {
                    if let Some(step) = self.position_next(ctx)? {
                        return Ok(step);
                    }
                }
                Phase::Publish => {
                    self.publish(ctx);
                    if self.refs.retained.is_empty() {
                        return Ok(self.finish_layout());
                    }
                }
                Phase::Release => {
                    let Some(id) = self.refs.retained.pop() else {
                        return Ok(self.finish_layout());
                    };
                    ctx.arena.release(id);
                }
            }
        }
        Ok(FrameStep::Continue)
    }
}

impl SolverFrame for GridFrame {
    fn prepare_for_pool(&mut self) -> bool {
        simple_inline::support::prepare_grid_frame_for_pool(self)
    }

    fn recycle(&mut self, _node: NodeKey, kind: &QuestionKind) -> bool {
        simple_inline::support::recycle_grid_frame(self, kind)
    }

    fn allows_cold_inline_dispatch(&self) -> bool {
        true
    }

    fn try_answer_cold_inline(
        &self,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        simple_inline::try_answer_cold_grid(kind, ctx, cold, budget)
    }

    fn finished_children(&self, kept: CompletedChildren<'_>) {
        if self.lanes.as_ref().is_some_and(|lf| lf.can_bookmark()) {
            kept.keep();
        }
    }

    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        if self.lanes.is_some()
            || (matches!(self.phase, Phase::Initialize)
                && ctx.tree.style(ctx.node).display.is_grid_lanes())
        {
            let lf = self.lanes.get_or_insert_with(|| {
                Box::new(lanes::LanesFrame::new(self.kind.clone(), self.children_of))
            });
            return lf.step(ctx, budget);
        }
        #[cfg(debug_assertions)]
        let before = self.scroll_content.map_or(0, ScrollContent::visits);
        let step = self.advance(ctx, budget).unwrap_or_else(FrameStep::Refuse);
        #[cfg(debug_assertions)]
        {
            budget.layout_work.scroll_rectangles +=
                self.scroll_content.map_or(0, ScrollContent::visits) - before;
        }
        step
    }
}
