use crate::alignment::*;
use crate::distribution::{Resolution, Target};
use crate::fast_path::{in_flow, Admission, Bases, Stack};
use crate::geometry::*;
use crate::item::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::{BTreeMap, VecDeque};
use exact_layout::*;
use exact_layout_block::positioned::{PositionedBox, PositionedStep};

mod cold;

#[derive(Default)]
struct Line {
    start: usize,
    end: usize,
    hypothetical: LayoutSum,
    extras: i64,
    bases: Bases,
    cross: U,
    groups: [Option<[U; 2]>; 2],
    main_used: i64,
    auto_margins: usize,
    has_baseline: bool,
}

impl Line {
    fn baseline(&self, end: bool) -> Option<U> {
        let [above, below] = self.groups[usize::from(end)]?;
        Some(if end { self.cross - below } else { above })
    }
}

#[derive(Default)]
struct SmallLines {
    first: Option<Line>,
    rest: Vec<Line>,
}

impl SmallLines {
    #[inline]
    fn len(&self) -> usize {
        usize::from(self.first.is_some()) + self.rest.len()
    }
    #[inline]
    fn is_empty(&self) -> bool {
        self.first.is_none()
    }
    #[inline]
    fn push(&mut self, line: Line) {
        if self.first.is_none() {
            self.first = Some(line);
        } else {
            self.rest.push(line);
        }
    }
    #[inline]
    fn last(&self) -> Option<&Line> {
        self.rest.last().or(self.first.as_ref())
    }
    #[inline]
    fn last_mut(&mut self) -> Option<&mut Line> {
        if !self.rest.is_empty() {
            self.rest.last_mut()
        } else {
            self.first.as_mut()
        }
    }
}

impl core::ops::Index<usize> for SmallLines {
    type Output = Line;
    #[inline]
    fn index(&self, idx: usize) -> &Line {
        if idx == 0 {
            self.first.as_ref().expect("line 0")
        } else {
            &self.rest[idx - 1]
        }
    }
}

impl core::ops::IndexMut<usize> for SmallLines {
    #[inline]
    fn index_mut(&mut self, idx: usize) -> &mut Line {
        if idx == 0 {
            self.first.as_mut().expect("line 0")
        } else {
            &mut self.rest[idx - 1]
        }
    }
}

pub(crate) use crate::geometry::SourceOrder;

enum Phase {
    CheckText { inline_size: bool },
    ResumeCheck,
    InlineSize,
    InlineSizeAnswer,
    Collect,
    Base,
    BaseFitAnswer(U, bool),
    BaseAnswer(bool),
    Line,
    Minimum,
    MinimumFitAnswer(U),
    MinimumAnswer,
    Resolve,
    Cross,
    CrossFitAnswer(Available),
    CrossAnswer(bool),
    Pack,
    Place,
    PlaceAnswer,
    Descendants,
    Positioned,
    ResolvePositioned,
    PositionedDescendants,
    Finish,
}

enum Lengths {
    Stack(Stack),
    General(Resolution),
}

#[derive(Default)]
struct FlexExtras {
    ordered: BTreeMap<(i32, usize), NodeKey>,
    positioned: Vec<NodeKey>,
    pending_oof: VecDeque<OutOfFlow>,
    oof: Vec<OutOfFlow>,
    position: Option<Box<PositionedBox>>,
}

pub(crate) struct Layout {
    c: Container,
    space: ConstraintSpace,
    phase: Phase,
    children: BoxChildren,
    in_source_order: SourceOrder,
    admission: Admission,
    fast: bool,
    items: Vec<Item>,
    targets: Vec<Target>,
    lines: SmallLines,
    line: usize,
    i: usize,
    natural_main: U,
    main: U,
    cross: U,
    ratio_block_floor: bool,
    cross_sum: i64,
    resolution: Option<Lengths>,
    main_cursor: i64,
    cross_cursor: i64,
    line_offset: i64,
    auto_index: usize,
    descendants: usize,
    placed: ChildList,
    extras: Option<Box<FlexExtras>>,
    held_count: usize,
    arena: FragmentArena,
    bounds: ScrollContent,
    baselines: Baselines,
    first_aligned: bool,
    last_aligned: bool,
    proved: bool,
    pub independent: bool,
    sole_flex: Option<NodeKey>,
    flex_count: u8,
    resume: Option<Box<dyn crate::resume::Resuming>>,
}

const MAX_SCRATCH_CAP: usize = 64;

#[derive(Default)]
pub(crate) struct FlexScratch {
    pub items: Vec<Item>,
    pub targets: Vec<Target>,
}

/// A frame holds a fragment for each unplaced item it laid out: if the frame is
/// abandoned before placement, the arena takes those references one a step.
impl Drop for Layout {
    fn drop(&mut self) {
        if self.held_count != 0 {
            let arena = self.arena.clone();
            let items = core::mem::take(&mut self.items);
            self.arena.retire_values(
                items
                    .into_iter()
                    .filter_map(|item| item.final_id)
                    .map(move |id| arena.release(id)),
            );
        }
    }
}
impl Layout {
    #[cfg(debug_assertions)]
    pub fn scroll_visits(&self) -> u32 {
        self.bounds.visits()
    }

    pub(crate) fn take_scratch(&mut self) -> FlexScratch {
        if self.held_count != 0 {
            return FlexScratch::default();
        }
        let mut items = core::mem::take(&mut self.items);
        let mut targets = core::mem::take(&mut self.targets);
        items.clear();
        targets.clear();
        if items.capacity() > MAX_SCRATCH_CAP {
            items = Vec::new();
        }
        if targets.capacity() > MAX_SCRATCH_CAP {
            targets = Vec::new();
        }
        FlexScratch { items, targets }
    }

    #[inline(never)]
    fn can_skip_row_inline(node: NodeKey, ctx: &StepContext<'_>) -> bool {
        let deps = ctx.tree.deps(node);
        deps.percentage[0] == 0
            && deps.calc[0] == 0
            && ctx.tree.text(node).is_empty()
            && ctx.tree.children(node).iter().all(|&ch| {
                let cs = ctx.tree.style(ch);
                cs.display == Display::None
                    || (cs.display != Display::Contents
                        && in_flow(cs)
                        && cs.writing.mode == WritingMode::HorizontalTb
                        && cs.flex_basis == LengthValue::Auto
                        && !has_item_keywords(cs)
                        && cs.aspect_ratio.is_none())
            })
    }

    #[inline(never)]
    pub fn new_with_scratch(
        node: NodeKey,
        s: &BoxStyle,
        space: ConstraintSpace,
        ctx: &StepContext<'_>,
        enable_fast: bool,
        resume: Option<Box<dyn crate::resume::Resuming>>,
        children: BoxChildren,
        scratch: FlexScratch,
    ) -> Result<Self, UnitDiagnostic> {
        let c = Container::new(s, &space, ctx.tree.calc_table())?;
        let admission = Admission::new(node, s, &c, &space, ctx.tree.calc_table());
        let intrinsic_ratio = s.aspect_ratio.is_some()
            && c.inner[1].is_none()
            && !space.ignore_own_size[0]
            && !space.ignore_own_size[1];
        let ratio_inline_floor = c.ratio_axis == Some(0)
            && s.min_size[0] == LengthValue::Auto
            && matches!(s.overflow[0], Overflow::Visible | Overflow::Clip)
            && !s.leaf_sizing.is_replaced();
        let children_len = ctx.tree.children(node).len();
        let empty = children_len == 0;
        let inline_kw = !space.ignore_own_size[0] && s.size[0].is_intrinsic_keyword();
        let inline_bound_kw = !space.ignore_own_bounds[0]
            && (s.min_size[0].is_intrinsic_keyword() || s.max_size[0].is_intrinsic_keyword());
        let skip_row_inline = !empty
            && c.main == 0
            && c.inner[0].is_none()
            && !inline_kw
            && !inline_bound_kw
            && !ratio_inline_floor
            && !intrinsic_ratio
            && s.flex_wrap == FlexWrap::Nowrap
            && space.available[0] == Available::MaxContent
            && s.aspect_ratio.is_none()
            && !s.gap[0].reads_basis(ctx.tree.calc_table())
            && Self::can_skip_row_inline(node, ctx);
        let inline_size = !skip_row_inline
            && (ratio_inline_floor
                || inline_kw
                || inline_bound_kw
                || (c.inner[0].is_none() && (c.main == 0 || intrinsic_ratio)));
        let independent = enable_fast && ctx.prior.is_some() && crate::resume::column(&c, s);
        let phase = if (empty || independent || resume.is_some())
            && children.has_raw_text(ctx.tree, node)
        {
            Phase::CheckText { inline_size }
        } else {
            Self::first_phase(inline_size, empty, resume.is_some())
        };
        Ok(Self {
            c,
            space,
            phase,
            children,
            in_source_order: SourceOrder::default(),
            admission,
            fast: enable_fast,
            items: scratch.items,
            targets: scratch.targets,
            lines: SmallLines::default(),
            line: 0,
            i: 0,
            natural_main: ZERO,
            main: c.used_inner(c.main, ZERO),
            cross: c.used_inner(1 - c.main, ZERO),
            ratio_block_floor: s.aspect_ratio.is_some()
                && s.min_size[1] == LengthValue::Auto
                && matches!(s.overflow[1], Overflow::Visible | Overflow::Clip)
                && !s.leaf_sizing.is_replaced(),
            cross_sum: 0,
            resolution: None,
            main_cursor: 0,
            cross_cursor: 0,
            line_offset: 0,
            auto_index: 0,
            descendants: 0,
            placed: ChildList::with_hint(children_len),
            extras: None,
            held_count: 0,
            arena: ctx.arena.clone(),
            bounds: ScrollContent::default(),
            baselines: Baselines::default(),
            first_aligned: false,
            last_aligned: false,
            proved: true,
            independent,
            sole_flex: None,
            flex_count: 0,
            resume,
        })
    }
    #[inline]
    fn extras(&mut self) -> &mut FlexExtras {
        self.extras.get_or_insert_with(Box::default)
    }
    #[inline]
    fn hold_final(&mut self, arena: &FragmentArena, idx: usize, id: FragmentId) {
        if let Some(old) = self.items[idx].final_id.replace(id) {
            arena.release(old);
        } else {
            self.held_count += 1;
        }
        arena.retain(id);
    }
    #[inline]
    fn take_final(&mut self, idx: usize) -> Option<FragmentId> {
        let id = self.items[idx].final_id.take()?;
        self.held_count -= 1;
        Some(id)
    }
    fn first_phase(inline_size: bool, empty: bool, resume: bool) -> Phase {
        if resume {
            Phase::ResumeCheck
        } else if empty {
            Phase::Finish
        } else if inline_size {
            Phase::InlineSize
        } else {
            Phase::Collect
        }
    }
    fn restart(&mut self, ctx: &StepContext<'_>, parent: &BoxStyle) -> Result<(), UnitDiagnostic> {
        *self = Self::new_with_scratch(
            ctx.node,
            parent,
            self.space.clone(),
            ctx,
            true,
            None,
            self.children.restarted(ctx.node),
            FlexScratch::default(),
        )?;
        Ok(())
    }
    fn add_to_line(&mut self, parent: &BoxStyle, s: &BoxStyle) {
        let item = self.items.last().unwrap();
        let c = &self.c;
        let a = c.main;
        let mut target = Target::new(item.target(s));
        let extras = item.margin_sum(c, a) + i64::from(item.metrics.edges[item.axis].raw());
        let outer = extras + i64::from(target.hypothetical().raw());
        let gap = i64::from(c.gap[a].raw());
        let limit = self.wrap_limit();
        if self.lines.last().is_none_or(|l| {
            parent.flex_wrap != FlexWrap::Nowrap
                && limit.is_some_and(|v| l.hypothetical.raw() + gap + outer > i64::from(v.raw()))
        }) {
            if let Some(l) = self.lines.last() {
                self.natural_main = self.natural_main.max(l.hypothetical.saturate_to_unit());
            }
            self.lines.push(Line {
                start: self.targets.len(),
                end: self.targets.len(),
                ..Default::default()
            });
        }
        let l = self.lines.last_mut().unwrap();
        let gap = if l.start == l.end { 0 } else { gap };
        l.end += 1;
        l.extras += extras + gap;
        l.hypothetical = LayoutSum::from_raw(l.hypothetical.raw() + gap + outer);
        l.bases.add(item.node, target.css.base, s);
        target.through = l.bases.grows;
        l.auto_margins += c.sides(a).iter().filter(|&&i| item.auto[i]).count();
        l.has_baseline |= item.baseline_group(c).is_some();
        self.targets.push(target);
    }
    #[inline(never)]
    fn measure_base(
        &mut self,
        ctx: &StepContext<'_>,
        parent: &BoxStyle,
        style: &BoxStyle,
        fitted_inline: Option<U>,
    ) -> Option<Question> {
        let item = self.items.last().unwrap();
        if item.base.is_none() || (item.minimum.is_none() && !item.deferred) {
            let single_pass_column = self.c.main == 1
                && (self.c.definite[0]
                    || (self.c.inner[0].is_none()
                        && self.space.available[0] == Available::MaxContent))
                && parent.flex_wrap == FlexWrap::Nowrap
                && self.space.fragmentainer.is_none();
            let natural_col = single_pass_column
                && (self.c.definite[0] && item.stretch || !self.c.definite[0])
                && item.cross.is_none()
                && !item.basis_definite
                && fitted_inline.is_none()
                && (style.flex_grow == 0. || self.c.inner[1].is_none())
                && (self.c.definite[0]
                    || !item.stretch
                    || natural_width_item(ctx.tree, ctx.arena, item.node, style))
                && natural_height_item(ctx.tree, ctx.arena, item.node, style);
            let single_pass_row = self.c.main == 0
                && parent.flex_wrap == FlexWrap::Nowrap
                && self.space.fragmentainer.is_none()
                && self.space.available[0] != Available::MinContent;
            let natural_row = single_pass_row
                && item.axis == 0
                && !item.basis_definite
                && fitted_inline.is_none()
                && (style.flex_grow == 0. || self.c.inner[0].is_none())
                && !item.has_keywords(style, 0)
                && style.aspect_ratio.is_none()
                && (style.min_size[0] == LengthValue::Auto || style.min_size[0].is_zero_px())
                && style.max_size[0] == LengthValue::Auto
                && (!item.stretch
                    || self.c.definite[1]
                    || natural_height_item(ctx.tree, ctx.arena, item.node, style))
                && !ctx
                    .tree
                    .leaf_source(item.node)
                    .flatten()
                    .is_some_and(|s| !s.natural_block_is_final())
                && natural_width_item(ctx.tree, ctx.arena, item.node, style);
            let q = if natural_row {
                let space = item.base_space(style, &self.c, self.space.env);
                Question {
                    solver: solver(style),
                    node: item.node,
                    kind: QuestionKind::Layout(space),
                }
            } else {
                let mut q =
                    item.content_question(style, &self.c, ctx, self.space.env, fitted_inline);
                if natural_col {
                    let QuestionKind::Measure(mut space) = q.kind else {
                        unreachable!()
                    };
                    space.ignore_own_size[1] = false;
                    q.kind = QuestionKind::Layout(space);
                }
                q
            };
            self.phase = Phase::BaseAnswer(natural_col || natural_row);
            return Some(q);
        }
        self.add_to_line(parent, style);
        self.phase = Phase::Base;
        None
    }
    fn wrap_limit(&self) -> Option<U> {
        let a = self.c.main;
        self.c.inner[a].or_else(|| {
            let available = match self.space.available[a] {
                Available::Definite(v) if a == 0 => Some(v),
                Available::MinContent => Some(ZERO),
                _ => self.c.metrics.max[a],
            }?;
            Some((self.c.metrics.clamp(a, available) - self.c.metrics.edges[a]).max(ZERO))
        })
    }
    fn begin_cross(&mut self) {
        let l = &self.lines[self.line];
        self.i = l.start;
        self.phase = Phase::Cross;
    }
    fn inner(&self) -> [U; 2] {
        if self.c.main == 0 {
            [self.main, self.cross]
        } else {
            [self.cross, self.main]
        }
    }
    fn used_inner(&self, axis: usize, content: U) -> U {
        let used = self.c.used_inner(axis, content);
        if axis == 1 && self.c.ratio_axis == Some(1) && self.ratio_block_floor {
            let m = self.c.metrics;
            used.max(m.clamp(axis, content + m.edges[axis]) - m.edges[axis])
        } else {
            used
        }
    }
    #[inline(never)]
    fn collect_cross(
        &mut self,
        ctx: &StepContext<'_>,
        id: FragmentId,
        keep_new: bool,
        #[cfg(debug_assertions)] budget: &mut Budget,
    ) {
        let (f_proof, f_size, f_baselines) = ctx.arena.with(id, |f| (f.proof, f.size, f.baselines));
        let c = &self.c;
        let b = 1 - c.main;
        let item = &mut self.items[self.i];
        let l = &mut self.lines[self.line];
        self.proved &= b != 1 || f_proof != HeightProof::Unproved;
        item.natural = dimensions(f_size, c.writing)[b];
        let [before, after] = c.sides(b);
        let outer = item.natural + item.margin[before] + item.margin[after];
        l.cross = l.cross.max(outer);
        if let Some(end) = item.baseline_group(c) {
            #[cfg(debug_assertions)]
            {
                budget.layout_work.flex_baseline_items += 1;
            }
            item.baseline = item.cross_baseline(c, ctx.tree.style(item.node).writing, f_baselines);
            let ascent = item.baseline + item.margin[before];
            let descent = item.natural - item.baseline + item.margin[after];
            let [above, below] = l.groups[usize::from(end)].get_or_insert([ascent, descent]);
            *above = (*above).max(ascent);
            *below = (*below).max(descent);
        }
        l.main_used += i64::from(self.targets[self.i].size.raw());
        if keep_new {
            self.hold_final(ctx.arena, self.i, id);
        }
        self.i += 1;
        self.phase = Phase::Cross;
    }
    fn pack(&mut self, s: &BoxStyle) {
        let c = &self.c;
        let b = 1 - c.main;
        let free = i64::from(self.cross.raw()) - self.cross_sum;
        let n = self.lines.len();
        let l = &mut self.lines[self.line];
        let stretch = matches!(
            s.align_content,
            AlignContent::Stretch | AlignContent::Normal
        ) && free > 0;
        self.line_offset = self.cross_cursor;
        if s.flex_wrap == FlexWrap::Nowrap {
            l.cross = self.cross;
        } else if stretch {
            let share = |i| share_prefix(free, i, n, c.flex_reverse[b]);
            l.cross = l.cross + unit(share(self.line + 1) - share(self.line));
        } else {
            self.line_offset +=
                Packing::lines(s.align_content, c.flex_reverse[b]).before(self.line, n, free);
        }
        self.cross_cursor += i64::from(l.cross.raw()) + i64::from(c.gap[b].raw());
        self.main_cursor = 0;
        self.auto_index = 0;
        self.i = l.start;
        self.phase = Phase::Place;
    }
    #[cold]
    #[inline(never)]
    fn include_scrolling_bounds(
        &mut self,
        parent: &BoxStyle,
        f_overflow: LayoutRect,
        offset: LayoutPoint,
        flow_offset: LayoutPoint,
        f_size: LayoutSize,
        margin: [U; 4],
    ) {
        let port = parent.scrollport(self.border_size());
        let axes = self.scroll_axes();
        self.bounds.include_in_flow(f_overflow, offset, port, axes);
        self.bounds.include_flow(
            flow_offset,
            f_size,
            outer(margin),
            self.c.metrics.padding,
            self.c.physical_reverse(),
        );
    }

    #[inline(never)]
    fn place(
        &mut self,
        ctx: &StepContext<'_>,
        parent: &BoxStyle,
        id: FragmentId,
        owned: bool,
    ) -> Result<(), UnitDiagnostic> {
        let c = &self.c;
        let a = c.main;
        let b = 1 - a;
        let l = &self.lines[self.line];
        let item = &self.items[self.i];
        let style = (item.clips_overflow || item.relative).then(|| ctx.tree.style(item.node));
        let (f_size, f_baselines, f_proof, f_overflow, f_oof_empty, f_provisional_none) =
            ctx.arena.with(id, |f| {
                (
                    f.size,
                    f.baselines,
                    f.proof,
                    match style {
                        Some(s) if item.clips_overflow => f.overflow_for_parent(s),
                        _ => f.overflow,
                    },
                    f.out_of_flow.is_empty(),
                    f.provisional.is_none(),
                )
            });
        let size = dimensions(f_size, c.writing);
        let free = i64::from(self.main.raw()) - l.extras - l.main_used;
        let [before, after] = c.sides(a);
        self.main_cursor += i64::from(item.margin[before].raw());
        self.auto_index += usize::from(item.auto[before]);
        let distribute_auto = l.auto_margins > 0 && free > 0;
        let offset = if distribute_auto {
            share_prefix(free, self.auto_index, l.auto_margins, c.flex_reverse[a])
        } else {
            Packing::justify(parent.justify_content, c.flex_reverse[a]).before(
                self.i - l.start,
                l.end - l.start,
                free,
            )
        };
        let mut pos = [0; 2];
        pos[a] = self.main_cursor + offset;
        self.auto_index += usize::from(item.auto[after]);
        self.main_cursor += i64::from(size[a].raw())
            + i64::from(item.margin[after].raw())
            + i64::from(c.gap[a].raw());
        let [before, after] = c.sides(b);
        let free_cross =
            i64::from(l.cross.raw()) - i64::from(size[b].raw()) - item.margin_sum(c, b);
        let group = item.baseline_group(c);
        let delta = if let Some(end) = group {
            let shared = l
                .baseline(end)
                .expect("baseline collected before placement");
            i64::from((shared - item.baseline - item.margin[before]).raw())
        } else if item.auto[before] || item.auto[after] {
            if item.auto[before] {
                free_cross.max(0) / (1 + i64::from(item.auto[after]))
            } else {
                0
            }
        } else {
            cross_offset(item.align, c.flex_reverse[b], free_cross)
        };
        pos[b] = self.line_offset + i64::from(item.margin[before].raw()) + delta;
        let flow_offset = c.point(pos, size, self.inner());
        let mut offset = flow_offset;
        if item.relative {
            let style = style.unwrap();
            let shift = match relative_offset(
                style.inset,
                [
                    Some(self.inner()[0]),
                    c.definite[1].then_some(self.inner()[1]),
                ],
                c.writing,
                ctx.tree.calc_table(),
            ) {
                Ok(shift) => shift,
                Err(error) => {
                    if owned {
                        ctx.arena.release(id);
                    }
                    return Err(error);
                }
            };
            offset.x = offset.x + shift.x;
            offset.y = offset.y + shift.y;
        }
        if self.independent {
            let left = c.metrics.padding.left + c.metrics.border.left;
            self.independent = f_oof_empty
                && f_provisional_none
                && f_proof != HeightProof::Unproved
                && f_overflow.y >= ZERO
                && i64::from(f_overflow.y.raw()) + i64::from(f_overflow.height.raw())
                    <= i64::from(f_size.height.raw())
                && i64::from(offset.x.raw()) + i64::from(f_overflow.x.raw())
                    >= i64::from(left.raw())
                && i64::from(offset.x.raw())
                    + i64::from(f_overflow.x.raw())
                    + i64::from(f_overflow.width.raw())
                    <= i64::from(left.raw()) + i64::from(c.inner[0].unwrap().raw());
        }
        let placed = PlacedChild {
            offset,
            fragment: id,
        };
        if owned {
            self.placed.push_retained(ctx.arena, placed);
        } else {
            self.placed.push(ctx.arena, placed);
        }
        // A perpendicular line cannot supply the row's horizontal baseline.
        let f_baselines = if !vertical(c.writing) && item.axis != a {
            Baselines::default()
        } else {
            f_baselines
        };
        let aligned = group.is_some() && item.align == AlignItems::Baseline;
        let block_start = match c.writing.mode {
            WritingMode::HorizontalTb => flow_offset.y,
            WritingMode::VerticalLr | WritingMode::SidewaysLr => flow_offset.x,
            WritingMode::VerticalRl | WritingMode::SidewaysRl => {
                self.border_size().width - flow_offset.x - f_size.width
            }
        };
        let reverse_lines = a == 0 && c.flex_reverse[1];
        let last = self.lines.len() - 1;
        let (first_line, last_line) = if reverse_lines { (last, 0) } else { (0, last) };
        if a == 0 && !vertical(c.writing) && l.has_baseline {
            // The opposite group supplies the baseline if the edge's own group is absent.
            let export = |end: bool| {
                let line = l.baseline(end).or(l.baseline(!end))?;
                let y = self.line_offset + i64::from(line.raw());
                Some(c.point([0, y], [ZERO; 2], [self.main, self.cross]).y)
            };
            if self.i == l.start && self.line == first_line {
                self.baselines.first = export(reverse_lines);
            }
            if self.i == l.start && self.line == last_line {
                self.baselines.last = export(!reverse_lines);
            }
        } else {
            // A reversed row visits the item at its inline start last.
            let reverse_row = a == 0 && c.flex_reverse[0];
            if self.line == first_line
                && (self.baselines.first.is_none()
                    || !self.first_aligned && (aligned || reverse_row))
            {
                self.baselines.first = Some(block_start + f_baselines.first.unwrap_or(size[1]));
                self.first_aligned = aligned;
            }
            let last_fallback = if reverse_row && !vertical(c.writing) {
                self.baselines.last.is_none()
            } else {
                !self.last_aligned
            };
            if self.line == last_line && (last_fallback || aligned) {
                self.baselines.last = Some(block_start + f_baselines.last.unwrap_or(size[1]));
                self.last_aligned = aligned;
            }
        }
        self.proved &= f_proof != HeightProof::Unproved;
        if parent.is_scroll_container() {
            let margin = item.margin;
            self.include_scrolling_bounds(parent, f_overflow, offset, flow_offset, f_size, margin);
        } else {
            self.bounds.include(f_overflow, offset);
        }
        if f_oof_empty {
            self.i += 1;
            self.phase = Phase::Place;
        } else {
            self.descendants = 0;
            self.phase = Phase::Descendants;
        }
        Ok(())
    }
    fn border_size(&self) -> LayoutSize {
        let c = &self.c;
        let inner = self.inner();
        let axes = [0, 1].map(|a| {
            // If an explicit fixed border size was handed in by the parent (e.g. a
            // flex item whose CSS height is smaller than its reserved scrollbar
            // gutter), keep the fixed border size rather than expanding to `edges`.
            if let Some((fixed, _)) = self.space.fixed[a] {
                if c.inner[a] == Some(inner[a]) && fixed < c.metrics.edges[a] {
                    return fixed;
                }
            }
            inner[a] + c.metrics.edges[a]
        });
        physical_size(axes, c.writing)
    }
    /// A flex scroll container's reversed physical axes.
    fn scroll_axes(&self) -> [bool; 2] {
        self.c.physical_reverse()
    }
    #[inline(never)]
    fn finish_fragment(&mut self, ctx: &StepContext<'_>, parent: &BoxStyle) -> FrameStep {
        let inner = self.inner();
        let size = self.border_size();
        let scroll = self.bounds.finish(parent, size, self.scroll_axes());
        let overflow = scroll.as_deref().map_or_else(
            || self.bounds.border_overflow(size),
            |scroll| scroll.border_overflow(size),
        );
        let definite = self.c.definite[1] && (self.c.ratio_axis != Some(1) || self.c.definite[0]);
        let proof = if definite && self.c.inner[1] == Some(inner[1]) {
            HeightProof::Definite
        } else if self.proved {
            HeightProof::Measured
        } else {
            HeightProof::Unproved
        };
        let oof = self
            .extras
            .as_deref_mut()
            .map_or_else(Vec::new, |e| core::mem::take(&mut e.oof));
        let id = ctx.arena.insert(Fragment {
            node: ctx.node,
            key: ctx.key.unwrap(),
            size,
            overflow,
            scroll,
            proof,
            padding: self.c.metrics.padding,
            border: parent.border,
            baselines: self.baselines,
            children: core::mem::take(&mut self.placed),
            out_of_flow: oof.into(),
            provisional: ctx.provisional,
            ..Default::default()
        });
        FrameStep::Finish(FrameAnswer::Layout(id))
    }
    pub fn step(
        &mut self,
        ctx: &mut StepContext<'_>,
        parent: &BoxStyle,
        budget: &mut Budget,
        limit: u32,
    ) -> FrameStep {
        let mut steps = 0u32;
        let a = self.c.main;
        let b = 1 - a;
        #[cfg(debug_assertions)]
        let mut before_scroll = self.scroll_visits();

        macro_rules! finish_return {
            ($step:expr) => {{
                #[cfg(debug_assertions)]
                {
                    budget.layout_work.scroll_rectangles +=
                        self.scroll_visits().saturating_sub(before_scroll);
                }
                return $step;
            }};
        }
        macro_rules! charge {
            () => {
                if steps >= limit || !budget.charge(1) {
                    finish_return!(FrameStep::Continue);
                }
                steps += 1;
            };
        }

        // Handle resuming from a child answer or a cold phase without a full jump table.
        match self.phase {
            Phase::BaseAnswer(natural) => {
                charge!();
                if natural {
                    let FrameAnswer::Layout(id) = child_answer(ctx) else {
                        unreachable!()
                    };
                    let last = self.items.len() - 1;
                    self.hold_final(ctx.arena, last, id);
                    if a == 0 {
                        let item = &mut self.items[last];
                        let node = item.node;
                        let s = ctx.tree.style(node);
                        let size = dimensions(ctx.arena.with(id, |f| f.size), s.writing)[item.axis];
                        item.base = Some((size - item.metrics.edges[item.axis]).max(ZERO));
                        if item.minimum.is_none() {
                            item.deferred = true;
                        }
                        if item.stretch && !self.c.definite[1] {
                            item.natural_cross = true;
                        }
                        self.add_to_line(parent, s);
                        self.phase = Phase::Base;
                    } else {
                        if self.items[last].stretch && !self.c.definite[0] {
                            self.items[last].natural_cross = true;
                        }
                        self.proved &= ctx.child_proof != Some(HeightProof::Unproved);
                        let item = self.items.last_mut().unwrap();
                        let node = item.node;
                        item.read_content(ctx, self.space.available[a], &self.c);
                        self.add_to_line(parent, ctx.tree.style(node));
                        self.phase = Phase::Base;
                    }
                } else {
                    self.proved &= a != 1 || ctx.child_proof != Some(HeightProof::Unproved);
                    let item = self.items.last_mut().unwrap();
                    let node = item.node;
                    item.read_content(ctx, self.space.available[a], &self.c);
                    self.add_to_line(parent, ctx.tree.style(node));
                    self.phase = Phase::Base;
                }
            }
            Phase::CrossAnswer(measure) => {
                charge!();
                let FrameAnswer::Layout(id) = child_answer(ctx) else {
                    unreachable!()
                };
                self.collect_cross(
                    ctx,
                    id,
                    !measure,
                    #[cfg(debug_assertions)]
                    budget,
                );
            }
            Phase::PlaceAnswer => {
                charge!();
                let FrameAnswer::Layout(id) = child_answer(ctx) else {
                    panic!("expected stretched fragment")
                };
                if let Err(error) = self.place(ctx, parent, id, false) {
                    finish_return!(error.into());
                }
                if !matches!(self.phase, Phase::Place) {
                    if let Some(step) = self.step_cold_loop(
                        ctx,
                        parent,
                        budget,
                        &mut steps,
                        limit,
                        #[cfg(debug_assertions)]
                        &mut before_scroll,
                    ) {
                        finish_return!(step);
                    }
                }
            }
            Phase::Collect
            | Phase::Base
            | Phase::Line
            | Phase::Resolve
            | Phase::Cross
            | Phase::Pack
            | Phase::Place
            | Phase::Finish => {}
            _ => {
                if let Some(step) = self.step_cold_loop(
                    ctx,
                    parent,
                    budget,
                    &mut steps,
                    limit,
                    #[cfg(debug_assertions)]
                    &mut before_scroll,
                ) {
                    finish_return!(step);
                }
            }
        }

        // 1. Collect items -> falls straight into Base.
        if matches!(self.phase, Phase::Collect) {
            loop {
                charge!();
                match self.children.step(ctx.tree) {
                    Some(Some(node)) => {
                        #[cfg(debug_assertions)]
                        {
                            budget.layout_work.flex_items += 1;
                        }
                        let s = ctx.tree.style(node);
                        self.independent = self.independent
                            && ctx.tree.parent(node) == Some(ctx.node)
                            && crate::resume::item(s, parent);
                        if in_flow(s) {
                            if s.flex_grow > 0. || s.flex_shrink > 0. {
                                self.flex_count = self.flex_count.saturating_add(1);
                                if self.flex_count == 1 {
                                    self.sole_flex = Some(node);
                                } else {
                                    self.sole_flex = None;
                                }
                            }
                            if self.fast && self.admission.exit.is_none() {
                                if let Err(error) = self.admission.item(
                                    node,
                                    parent,
                                    s,
                                    &self.c,
                                    ctx.tree.calc_table(),
                                ) {
                                    finish_return!(error.into());
                                }
                            }
                            if s.order == 0 {
                                self.in_source_order
                                    .push_back(node, ctx.tree.children(ctx.node).len());
                            } else {
                                let ord = &mut self.extras().ordered;
                                let len = ord.len();
                                ord.insert((s.order, len), node);
                            }
                        } else {
                            self.extras().positioned.push(node);
                        }
                    }
                    Some(None) => {}
                    None => {
                        self.fast &= self.admission.finish(ctx.node).is_none();
                        self.phase = Phase::Base;
                        break;
                    }
                }
            }
        }

        // 2. Base -> falls straight into Line.
        if matches!(self.phase, Phase::Base) {
            loop {
                charge!();
                // The lists of items take their room once: a list that doubled would
                // move half the items in one step.
                if self.items.is_empty() {
                    let ordered_len = self.extras.as_deref().map_or(0, |e| e.ordered.len());
                    let items = self.in_source_order.len() + ordered_len;
                    if self.items.capacity() < items {
                        self.items.reserve(items);
                    }
                    if self.targets.capacity() < items {
                        self.targets.reserve(items);
                    }
                }
                let next = if self.extras.is_none() {
                    self.in_source_order.pop_front()
                } else {
                    self.pop_next_ordered_item()
                };
                if let Some(node) = next {
                    let s = ctx.tree.style(node);
                    let empty_box = ctx.tree.children(node).is_empty()
                        && ctx.tree.text(node).is_empty()
                        && !ctx.tree.has_measured_leaf(node)
                        && s.columns.is_none()
                        && matches!(s.display, Display::Block | Display::Flex);
                    let mut item =
                        match Item::new(node, parent, s, &self.c, ctx.tree.calc_table(), empty_box)
                        {
                            Ok(item) => item,
                            Err(error) => finish_return!(error.into()),
                        };
                    // Sole flexible item theorem (CSS Flexbox §9.7): on a single-line
                    // container with definite main size, if one item is the sole item
                    // with grow > 0 or shrink > 0, has grow >= 1 and shrink >= 1, and
                    // has a known minimum (not auto), its final main size is
                    // clamp(remaining, min, max) independent of its intrinsic base size.
                    if self.flex_count == 1
                        && self.sole_flex == Some(node)
                        && item.base.is_none()
                        && item.minimum.is_some()
                        && self.c.inner[a].is_some()
                        && self.c.definite[a]
                        && self.c.ratio_axis != Some(a)
                        && parent.flex_wrap == FlexWrap::Nowrap
                        && self.space.fragmentainer.is_none()
                        && s.flex_grow >= 1.
                        && s.flex_shrink >= 1.
                        && !item.has_keywords(s, a)
                        && s.aspect_ratio.is_none()
                        && !s.leaf_sizing.is_replaced()
                        && item.axis == a
                    {
                        item.base = item.minimum;
                    }
                    let mut fitted_minimum = false;
                    let mut fit = item.fit_inline_question(s, &self.c, ctx, self.space.env, false);
                    if fit.is_none()
                        && (item.base.is_none() || (item.minimum.is_none() && !item.deferred))
                        && !s.leaf_sizing.is_replaced()
                    {
                        fit = item.fit_inline_question(s, &self.c, ctx, self.space.env, true);
                        fitted_minimum = fit.is_some();
                    }
                    self.items.push(item);
                    if let Some((offer, question)) = fit {
                        self.phase = Phase::BaseFitAnswer(offer, fitted_minimum);
                        finish_return!(FrameStep::Ask(question));
                    } else if let Some(q) = self.measure_base(ctx, parent, s, None) {
                        finish_return!(FrameStep::Ask(q));
                    }
                } else {
                    if let Some(l) = self.lines.last() {
                        self.natural_main =
                            self.natural_main.max(l.hypothetical.saturate_to_unit());
                    }
                    let mut content = self.natural_main;
                    if let (0, Available::Definite(v)) = (a, self.space.available[a]) {
                        content = content.min((v - self.c.metrics.edges[a]).max(ZERO));
                    }
                    self.main = self.used_inner(a, content);
                    self.phase = Phase::Line;
                    break;
                }
            }
        }

        // 3. Line -> Resolve -> Cross.
        while matches!(self.phase, Phase::Line | Phase::Resolve | Phase::Cross) {
            if matches!(self.phase, Phase::Line) {
                charge!();
                if self.line == self.lines.len() {
                    self.cross = self.used_inner(b, unit(self.cross_sum));
                    self.line = 0;
                    self.i = 0;
                    let has_pos = self
                        .extras
                        .as_deref()
                        .is_some_and(|e| !e.positioned.is_empty());
                    let has_oof = self
                        .extras
                        .as_deref()
                        .is_some_and(|e| !e.pending_oof.is_empty());
                    self.phase = if !self.lines.is_empty() {
                        Phase::Pack
                    } else if has_pos {
                        Phase::Positioned
                    } else if has_oof {
                        Phase::ResolvePositioned
                    } else {
                        Phase::Finish
                    };
                    break;
                }
                let l = &self.lines[self.line];
                let capacity = i64::from(self.main.raw()) - l.extras;
                self.fast &= l
                    .bases
                    .exit(capacity, l.hypothetical.raw() - l.extras)
                    .is_none();
                self.i = l.start;
                let growing = l.hypothetical.raw() < i64::from(self.main.raw());
                let resolution = if self.fast {
                    Lengths::Stack(Stack::new(
                        capacity,
                        &l.bases,
                        &self.targets[l.start..l.end],
                    ))
                } else {
                    Lengths::General(Resolution::new(capacity, growing))
                };
                #[cfg(debug_assertions)]
                if let Some(counts) = budget.flex_paths.as_mut().filter(|c| c.node == ctx.node) {
                    match resolution {
                        Lengths::Stack(_) => counts.stack += 1,
                        Lengths::General(_) => counts.general += 1,
                    }
                }
                self.resolution = Some(resolution);
                if !growing
                    && l.bases.shrink.is_some()
                    && l.hypothetical.raw() > i64::from(self.main.raw())
                {
                    self.phase = Phase::Minimum;
                    if let Some(step) = self.step_cold_loop(
                        ctx,
                        parent,
                        budget,
                        &mut steps,
                        limit,
                        #[cfg(debug_assertions)]
                        &mut before_scroll,
                    ) {
                        finish_return!(step);
                    }
                    continue;
                }
                self.phase = Phase::Resolve;
            }

            if matches!(self.phase, Phase::Resolve) {
                let l = &self.lines[self.line];
                let targets = &mut self.targets[l.start..l.end];
                match self.resolution.as_mut().unwrap() {
                    Lengths::Stack(path) => loop {
                        charge!();
                        if path.step(targets) {
                            break;
                        }
                    },
                    Lengths::General(rounds) => loop {
                        charge!();
                        if rounds.step(targets) {
                            break;
                        }
                    },
                }
                self.begin_cross();
            }

            if matches!(self.phase, Phase::Cross) {
                let skip_cross = parent.flex_wrap == FlexWrap::Nowrap
                    && self.c.inner[b].is_some()
                    && !(b == 1 && self.c.ratio_axis == Some(1) && self.ratio_block_floor)
                    && !self.lines[self.line].has_baseline;
                loop {
                    charge!();
                    let l = &mut self.lines[self.line];
                    if self.i == l.end {
                        for [above, below] in l.groups.into_iter().flatten() {
                            l.cross = l.cross.max(above + below);
                        }
                        self.cross_sum += i64::from(l.cross.raw());
                        if self.line > 0 {
                            self.cross_sum += i64::from(self.c.gap[b].raw());
                        }
                        self.line += 1;
                        self.phase = Phase::Line;
                        break;
                    }
                    if skip_cross {
                        l.main_used += i64::from(self.targets[self.i].size.raw());
                        if let Some(natural) = self.items[self.i].final_id {
                            let item = &self.items[self.i];
                            let target = self.targets[self.i].size + item.metrics.edges[item.axis];
                            let style = ctx.tree.style(item.node);
                            let matches = if a == 0 {
                                natural_width_fragment_matches(ctx.arena, natural, target, style)
                            } else {
                                natural_fragment_matches(ctx.arena, natural, target, style)
                            };
                            if !matches {
                                let old = self.take_final(self.i).unwrap();
                                ctx.arena.release(old);
                                self.items[self.i].natural_cross = false;
                            }
                        }
                        self.i += 1;
                        continue;
                    }
                    if let Some(natural) = self.items[self.i].final_id {
                        let item = &self.items[self.i];
                        let target = self.targets[self.i].size + item.metrics.edges[item.axis];
                        let style = ctx.tree.style(item.node);
                        let matches = if a == 0 {
                            natural_width_fragment_matches(ctx.arena, natural, target, style)
                        } else {
                            natural_fragment_matches(ctx.arena, natural, target, style)
                        };
                        if matches {
                            // `natural` is already held in `self.items[self.i].final_id`.
                            self.collect_cross(
                                ctx,
                                natural,
                                false,
                                #[cfg(debug_assertions)]
                                budget,
                            );
                        } else {
                            let old = self.take_final(self.i).unwrap();
                            ctx.arena.release(old);
                            self.items[self.i].natural_cross = false;
                            finish_return!(self.ask_cross(ctx, parent));
                        }
                    } else {
                        finish_return!(self.ask_cross(ctx, parent));
                    }
                }
            }
        }

        // 4. Pack -> Place.
        while matches!(self.phase, Phase::Pack | Phase::Place) {
            if matches!(self.phase, Phase::Pack) {
                charge!();
                self.pack(parent);
            }
            if matches!(self.phase, Phase::Place) {
                loop {
                    charge!();
                    let (end, line_cross) = {
                        let l = &self.lines[self.line];
                        (l.end, l.cross)
                    };
                    if self.i == end {
                        self.line += 1;
                        if self.line == self.lines.len() {
                            let has_pos = self
                                .extras
                                .as_deref()
                                .is_some_and(|e| !e.positioned.is_empty());
                            let has_oof = self
                                .extras
                                .as_deref()
                                .is_some_and(|e| !e.pending_oof.is_empty());
                            if has_pos {
                                self.i = 0;
                                self.phase = Phase::Positioned;
                            } else if has_oof {
                                self.phase = Phase::ResolvePositioned;
                            } else {
                                self.phase = Phase::Finish;
                            }
                        } else {
                            self.phase = Phase::Pack;
                        }
                        break;
                    }
                    if self.items[self.i].natural_cross {
                        let keep = self.items[self.i].final_id.is_some_and(|id| {
                            let target = self.items[self.i].stretched(&self.c, line_cross);
                            let style = ctx.tree.style(self.items[self.i].node);
                            if b == 0 {
                                natural_width_fragment_matches(ctx.arena, id, target, style)
                            } else {
                                natural_fragment_matches(ctx.arena, id, target, style)
                            }
                        });
                        if !keep {
                            if let Some(old) = self.take_final(self.i) {
                                ctx.arena.release(old);
                            }
                        }
                    }
                    if let Some(id) = self.take_final(self.i) {
                        if let Err(error) = self.place(ctx, parent, id, true) {
                            finish_return!(error.into());
                        }
                        if !matches!(self.phase, Phase::Place) {
                            if let Some(step) = self.step_cold_loop(
                                ctx,
                                parent,
                                budget,
                                &mut steps,
                                limit,
                                #[cfg(debug_assertions)]
                                &mut before_scroll,
                            ) {
                                finish_return!(step);
                            }
                        }
                    } else {
                        finish_return!(self.ask_place(ctx, parent, line_cross));
                    }
                }
            }
        }

        // 5. Trailing positioned / out-of-flow phases before Finish.
        if matches!(
            self.phase,
            Phase::Positioned | Phase::ResolvePositioned | Phase::PositionedDescendants
        ) {
            if let Some(step) = self.step_cold_loop(
                ctx,
                parent,
                budget,
                &mut steps,
                limit,
                #[cfg(debug_assertions)]
                &mut before_scroll,
            ) {
                finish_return!(step);
            }
        }

        // 6. Finish.
        if matches!(self.phase, Phase::Finish) {
            if self.resume.is_some() {
                if let Some(step) = self.finish_resume(
                    ctx,
                    parent,
                    budget,
                    &mut steps,
                    limit,
                    #[cfg(debug_assertions)]
                    &mut before_scroll,
                ) {
                    finish_return!(step);
                }
                #[cfg(debug_assertions)]
                {
                    budget.layout_work.scroll_rectangles +=
                        self.scroll_visits().saturating_sub(before_scroll);
                }
                return self.step(ctx, parent, budget, limit - steps);
            }
            if steps >= limit || !budget.charge(1) {
                finish_return!(FrameStep::Continue);
            }
            self.independent &= self.placed.len() == ctx.tree.children(ctx.node).len()
                && self.main < U::MAX - self.c.metrics.edges[1]
                && self.proved;
            finish_return!(self.finish_fragment(ctx, parent));
        }

        finish_return!(FrameStep::Continue);
    }

    #[inline(never)]
    fn ask_cross(&mut self, ctx: &StepContext<'_>, parent: &BoxStyle) -> FrameStep {
        let c = &self.c;
        let b = 1 - c.main;
        let item = &mut self.items[self.i];
        let style = ctx.tree.style(item.node);
        let growing_ratio_cross = b == 1 && c.ratio_axis == Some(1) && self.ratio_block_floor;
        let known = if parent.flex_wrap == FlexWrap::Nowrap {
            c.inner[b]
        } else {
            None
        };
        let stretch = known.filter(|_| item.stretch).map(|v| (v, c.definite[b]));
        let mut measure =
            item.stretch && (growing_ratio_cross || (stretch.is_none() && !self.fast));
        let natural_cross = measure
            && b == 1
            && !growing_ratio_cross
            && stretch.is_none()
            && self.space.fragmentainer.is_none()
            && item.cross.is_none()
            && natural_height_item(ctx.tree, ctx.arena, item.node, style);
        if natural_cross {
            measure = false;
            item.natural_cross = true;
        }
        self.phase = Phase::CrossAnswer(measure);
        let mut question = item.layout_question(
            style,
            c,
            self.space.env,
            self.targets[self.i].size,
            stretch,
            measure,
            item.uses_ratio_content_floor(style) && !style.leaf_sizing.is_replaced(),
        );
        if let Some(offer) =
            item.wrapped_cross_fit(style, c, ctx.tree, &self.space, &mut question.kind)
        {
            self.phase = Phase::CrossFitAnswer(offer);
        }
        FrameStep::Ask(question)
    }
}
