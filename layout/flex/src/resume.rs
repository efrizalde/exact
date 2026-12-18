//! An unwrapped column with an independently determined width and natural
//! height offers the same space to each item wherever it appears in the list.
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

pub(crate) fn column(c: &Container, s: &BoxStyle) -> bool {
    s.writing.mode == WritingMode::HorizontalTb
        && s.flex_direction == FlexDirection::Column
        && s.flex_wrap == FlexWrap::Nowrap
        && c.definite[0]
        && c.inner[1].is_none()
        && c.metrics.max[1].is_none()
        && c.metrics.min[1] == c.metrics.edges[1]
        && c.ratio_axis.is_none()
        && !c.reverse[0]
        && !c.reverse[1]
        && !s.is_scroll_container()
        && matches!(
            s.justify_content,
            JustifyContent::Normal | JustifyContent::Start | JustifyContent::FlexStart
        )
}

pub(crate) fn item(s: &BoxStyle, parent: &BoxStyle) -> bool {
    matches!(s.display, Display::Block | Display::Flex | Display::Grid)
        && s.position == Position::Static
        && s.order == 0
        && s.flex_grow == 0.
        && s.writing == parent.writing
        && s.flex_outset.is_none()
        && s.margin == [LengthValue::Px(0.); 4]
        && s.alignment_in(parent) != AlignItems::Baseline
}

/// With each child's visual overflow inside its own vertical band and the
/// column's inline extent, the border box is also the column's overflow.
pub(crate) fn contained(f: &Fragment, s: &BoxStyle, x: U, c: &Container) -> bool {
    let r = f.overflow_for_parent(s);
    let left = c.metrics.padding.left + c.metrics.border.left;
    f.out_of_flow.is_empty()
        && f.provisional.is_none()
        && f.proof != HeightProof::Unproved
        && r.y >= ZERO
        && i64::from(r.y.raw()) + i64::from(r.height.raw()) <= i64::from(f.size.height.raw())
        && i64::from(x.raw()) + i64::from(r.x.raw()) >= i64::from(left.raw())
        && i64::from(x.raw()) + i64::from(r.x.raw()) + i64::from(r.width.raw())
            <= i64::from(left.raw()) + i64::from(c.inner[0].unwrap().raw())
}

/// A column laid out from its kept layout, as its frame steps it. Only a frame that resumes
/// makes one, so a product whose frames resume nothing links none of it.
pub(crate) trait Resuming {
    fn check(
        &mut self,
        ctx: &StepContext<'_>,
        c: &Container,
        solve: &mut crate::layout::SourceOrder,
    ) -> Option<bool>;
    fn place(&mut self, ctx: &StepContext<'_>, c: &Container, solved: &ChildList) -> Option<bool>;
    fn finish(
        self: Box<Self>,
        ctx: &StepContext<'_>,
        c: &Container,
    ) -> Option<(ChildList, U, Baselines)>;
}

pub(crate) struct Resume {
    /// The column's list, written from its first changed row: the kept rows before that
    /// row, or every kept row where the column has as many as it had.
    list: ChildList,
    first: usize,
    end: usize,
    /// Within the edited range, an existing fragment or a newly solved item.
    rows: Vec<Option<PlacedChild>>,
    /// The row to place next.
    next: usize,
    solved_index: usize,
    cursor: i64,
}

impl Resume {
    pub fn new(ctx: ChildResume<'_>, space: &ConstraintSpace) -> Option<Self> {
        let parent = ctx.tree.style(ctx.node);
        let c = Container::new(parent, space, ctx.tree.calc_table()).ok()?;
        if !column(&c, parent) {
            return None;
        }
        let list = ctx.children;
        let children = ctx.tree.children(ctx.node);
        if ctx.first > list.len() {
            return None;
        }
        let end = if children.len() == list.len() {
            ctx.end
        } else {
            children.len()
        };
        let top = c.metrics.padding.top + c.metrics.border.top;
        let cursor = ctx.first.checked_sub(1).map_or(i64::from(top.raw()), |i| {
            let p = list.get(i).unwrap();
            let h = ctx.arena.with(p.fragment, |f| f.size.height.raw());
            i64::from(p.offset.y.raw()) + i64::from(h) + i64::from(c.gap[1].raw())
        });
        Some(Self {
            list,
            first: ctx.first,
            end,
            rows: Vec::new(),
            next: ctx.first,
            solved_index: 0,
            cursor,
        })
    }
}

impl Resuming for Resume {
    /// Check one edited slot. Only a row whose observed inputs changed enters
    /// the ordinary flex sizing pass.
    fn check(
        &mut self,
        ctx: &StepContext<'_>,
        c: &Container,
        solve: &mut crate::layout::SourceOrder,
    ) -> Option<bool> {
        let i = self.first + self.rows.len();
        if i == self.end {
            return Some(true);
        }
        let key = ctx.tree.children(ctx.node)[i];
        let s = ctx.tree.style(key);
        let parent = ctx.tree.style(ctx.node);
        if !item(s, parent) {
            return None;
        }
        let mut kept = None;
        if let Some(fragment) = ctx.previous_child(key) {
            let x = ctx.arena.with(fragment, |f| {
                let free = i64::from(c.inner[0]?.raw()) - i64::from(f.size.width.raw());
                let x = unit(
                    i64::from(c.metrics.padding.left.raw())
                        + i64::from(c.metrics.border.left.raw())
                        + crate::alignment::cross_offset(s.alignment_in(parent), false, free),
                );
                contained(f, s, x, c).then_some(x)
            })?;
            kept = Some(PlacedChild {
                offset: LayoutPoint { x, y: ZERO },
                fragment,
            });
        } else {
            solve.push_back(key, self.end.saturating_sub(i));
        }
        self.rows.push(kept);
        Some(false)
    }

    /// Place one row, stopping at the first untouched tail whose offset stands.
    fn place(&mut self, ctx: &StepContext<'_>, c: &Container, solved: &ChildList) -> Option<bool> {
        let i = self.next;
        if i == ctx.tree.children(ctx.node).len() {
            return Some(true);
        }
        let kept = if i >= self.end {
            let p = self.list.get(i)?;
            if self.cursor == i64::from(p.offset.y.raw()) {
                return Some(true);
            }
            *p
        } else if let Some(p) = self.rows[i - self.first] {
            p
        } else {
            let p = *solved.get(self.solved_index)?;
            self.solved_index += 1;
            p
        };
        let height = ctx.arena.with(kept.fragment, |f| f.size.height.raw());
        let offset = LayoutPoint {
            y: U::from_raw(i32::try_from(self.cursor).ok()?),
            ..kept.offset
        };
        let placed = PlacedChild { offset, ..kept };
        if i < self.list.len() {
            self.list.replace(ctx.arena, i, placed);
        } else {
            self.list.extend([(ctx.arena, placed)]);
        }
        self.next = i + 1;
        self.cursor += i64::from(height) + i64::from(c.gap[1].raw());
        Some(false)
    }

    fn finish(
        self: Box<Self>,
        ctx: &StepContext<'_>,
        c: &Container,
    ) -> Option<(ChildList, U, Baselines)> {
        let top = c.metrics.padding.top + c.metrics.border.top;
        let len = ctx.tree.children(ctx.node).len();
        let children = self.list;
        let mut baselines = Baselines::default();
        let mut height = ZERO;
        if let Some(first) = children.get(0) {
            baselines.first = Some(ctx.arena.with(first.fragment, |f| {
                first.offset.y + f.baselines.first.unwrap_or(f.size.height)
            }));
            let last = children.get(len - 1)?;
            let (last_baseline, last_height) = ctx.arena.with(last.fragment, |f| {
                (f.baselines.last.unwrap_or(f.size.height), f.size.height)
            });
            baselines.last = Some(last.offset.y + last_baseline);
            let bottom = i64::from(last.offset.y.raw()) + i64::from(last_height.raw());
            // At saturation, line distribution and overflow need the full sum.
            i32::try_from(bottom + i64::from(c.metrics.edges[1].raw())).ok()?;
            height = U::from_raw(i32::try_from(bottom - i64::from(top.raw())).ok()?);
        }
        Some((children, height, baselines))
    }
}
