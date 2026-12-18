//! Incremental resume for plain horizontal block containers whose children form
//! an independent vertical flow with non-self-collapsing boxes.
use super::content_alignment;
use super::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

const BASELINE_SCAN: usize = 16;

#[inline]
fn plain_flow(s: &BoxStyle, space: &ConstraintSpace) -> bool {
    s.display == Display::Block
        && s.writing == Writing::default()
        && s.aspect_ratio.is_none()
        && s.columns.is_none()
        && !content_alignment::Alignment::new(s).is_active()
        && plain_align(s.grid_container.justify_items)
        && space.fragmentainer.is_none()
        && space.incoming_break.is_none()
        && space.exclusions.is_none()
        && space.clearance_floor.is_none()
        && space.writing == Writing::default()
}

pub(crate) fn container(
    metrics: &Metrics,
    s: &BoxStyle,
    space: &ConstraintSpace,
    separate: bool,
) -> bool {
    separate
        && !s.is_scroll_container()
        && plain_flow(s, space)
        && metrics.inner(0).is_some()
        && !metrics.grows[0]
        && metrics.size[1].is_none()
        && metrics.block_bounds()[1] == U::MAX
        && metrics.min[1] == metrics.edges[1]
}

pub(crate) fn scroll_container(
    ctx: &StepContext<'_>,
    metrics: &Metrics,
    s: &BoxStyle,
    space: &ConstraintSpace,
) -> bool {
    // In forward flow the leading edge clips each child's bounds. The
    // trailing edge enters only at publication, once the port has a height.
    s.is_scroll_container()
        && plain_flow(s, space)
        && s.scrollbar_gutter == LayoutSides::default()
        && metrics.definite == [true; 2]
        && matches!(
            space.fixed,
            [Some((_, Definite(true))), Some((_, Definite(true)))]
        )
        && ctx.tree.children(ctx.node).len() <= CHUNK_SIZE * 64
        // The parent has resolved the port's own height. No row may read that basis.
        && ctx.tree.deps(ctx.node).percentage[1] == u32::from(s.size[1].is_percentage())
        && ctx.tree.deps(ctx.node).calc[1] == 0
}

#[inline]
pub(crate) fn child_style_ok(s: &BoxStyle) -> bool {
    matches!(s.display, Display::Block | Display::Flex | Display::Grid)
        && s.position == Position::Static
        && s.float == FloatSide::None
        && s.clear == ClearSide::None
        && s.writing == Writing::default()
        && s.margin.iter().all(|m| *m != LengthValue::Auto)
        && plain_align(s.grid_item.justify_self)
}

#[inline]
pub(crate) fn child_placed_ok(
    f: &Fragment,
    cs: &BoxStyle,
    m: LayoutSides,
    x: U,
    inner_w: U,
    left: U,
) -> bool {
    if f.self_collapsing
        || !f.out_of_flow.is_empty()
        || f.provisional.is_some()
        || f.proof == HeightProof::Unproved
        || f.exclusions_out.is_some()
        || m.top < Z
        || m.bottom < Z
    {
        return false;
    }
    let r = f.overflow_for_parent(cs);
    r.y >= Z
        && i64::from(r.y.raw()) + i64::from(r.height.raw()) <= i64::from(f.size.height.raw())
        && i64::from(x.raw()) + i64::from(r.x.raw()) >= i64::from(left.raw())
        && i64::from(x.raw()) + i64::from(r.x.raw()) + i64::from(r.width.raw())
            <= i64::from(left.raw()) + i64::from(inner_w.raw())
}

pub(crate) enum ResumeStep {
    Continue,
    Ask(Question),
    Done(ChildList, U, Baselines),
    Abort,
    Error(UnitDiagnostic),
}

/// Resumed block layout, held opaquely behind a trait object so binaries that
/// never call `resume` link none of it (P9).
pub(crate) trait Resuming {
    fn step(
        &mut self,
        ctx: &StepContext<'_>,
        metrics: &Metrics,
        space: &ConstraintSpace,
    ) -> ResumeStep;
    fn receive(&mut self, ctx: &StepContext<'_>, metrics: &Metrics, id: FragmentId) -> ResumeStep;
}

pub(crate) struct Resume {
    list: ChildList,
    end: usize,
    same_len: bool,
    index: usize,
    cursor: LayoutSum,
    pending: MarginStrut,
    /// State saved for the child currently being asked.
    asking: Option<AskingChild>,
}

struct AskingChild {
    node: NodeKey,
    m: LayoutSides,
    strut: MarginStrut,
    bfc: bool,
    base: U,
}

fn has_edge_baselines(
    arena: &FragmentArena,
    tree: &dyn LayoutTree,
    children: &[NodeKey],
    list: &ChildList,
) -> bool {
    let len = list.len();
    if len <= BASELINE_SCAN * 2 {
        return true;
    }
    let has_first = (0..BASELINE_SCAN).any(|i| {
        list.get(i)
            .is_some_and(|p| arena.with(p.fragment, |f| f.baselines.first.is_some()))
    });
    if !has_first {
        return false;
    }
    (len - BASELINE_SCAN..len).rev().any(|i| {
        let Some(p) = list.get(i) else { return false };
        let Some(&ch) = children.get(i) else {
            return false;
        };
        let disp = tree.style(ch).display;
        arena.with(p.fragment, |f| {
            super::alignment_baseline(disp, f.baselines).is_some()
        })
    })
}

pub(crate) fn compute_baselines(
    arena: &FragmentArena,
    tree: &dyn LayoutTree,
    children: &[NodeKey],
    list: &ChildList,
) -> Option<Baselines> {
    let len = children.len();
    if list.len() != len {
        return None;
    }
    let mut bl = Baselines::default();
    if len == 0 {
        return Some(bl);
    }
    let front_end = if len <= BASELINE_SCAN * 2 {
        len
    } else {
        BASELINE_SCAN
    };
    for i in 0..front_end {
        let p = list.get(i)?;
        if let Some(first) = arena.with(p.fragment, |f| f.baselines.first) {
            bl.first = Some(p.offset.y + first);
            break;
        }
    }
    if bl.first.is_none() && len > BASELINE_SCAN * 2 {
        return None;
    }
    let back_start = if len <= BASELINE_SCAN * 2 {
        0
    } else {
        len - BASELINE_SCAN
    };
    for i in (back_start..len).rev() {
        let p = list.get(i)?;
        let disp = tree.style(children[i]).display;
        if let Some(last) = arena.with(p.fragment, |f| super::alignment_baseline(disp, f.baselines))
        {
            bl.last = Some(p.offset.y + last);
            break;
        }
    }
    if bl.last.is_none() && len > BASELINE_SCAN * 2 {
        return None;
    }
    Some(bl)
}

impl Resume {
    pub fn new(ctx: ChildResume<'_>, space: &ConstraintSpace) -> Option<Self> {
        let parent = ctx.tree.style(ctx.node);
        let calc = ctx.tree.calc_table();
        let metrics = Metrics::new(parent, space, calc).ok()?;
        let sep = ctx.tree.parent(ctx.node).is_none()
            || space.new_formatting_context
            || super::separate(parent);
        if !container(&metrics, parent, space, sep) {
            return None;
        }
        let list = ctx.children;
        let children = ctx.tree.children(ctx.node);
        if ctx.first > list.len() || children.is_empty() {
            return None;
        }
        let same_len = children.len() == list.len();
        if same_len && !has_edge_baselines(ctx.arena, ctx.tree, children, &list) {
            return None;
        }
        let end = if same_len { ctx.end } else { children.len() };
        let inner_w = metrics.inner(0)?;
        let (cursor, pending) = if let Some(prev_i) = ctx.first.checked_sub(1) {
            let p = list.get(prev_i)?;
            let prev_key = *children.get(prev_i)?;
            let prev_style = ctx.tree.style(prev_key);
            if !child_style_ok(prev_style) {
                return None;
            }
            let prev_m = block_margins(prev_style, Some(inner_w), calc).ok()?;
            if prev_m.top < Z || prev_m.bottom < Z {
                return None;
            }
            let (prev_h, prev_end, prev_sc) = ctx.arena.with(p.fragment, |f| {
                (f.size.height, f.end_margin_strut, f.self_collapsing)
            });
            if prev_sc {
                return None;
            }
            let cur = LayoutSum::ZERO.add_unit(p.offset.y).add_unit(prev_h);
            let pend = margin(prev_end, prev_m.bottom);
            (cur, pend)
        } else {
            (
                LayoutSum::ZERO.add_unit(metrics.start.y),
                MarginStrut::default(),
            )
        };
        Some(Self {
            list,
            end,
            same_len,
            index: ctx.first,
            cursor,
            pending,
            asking: None,
        })
    }

    fn finish_layout(&mut self, ctx: &StepContext<'_>, metrics: &Metrics) -> ResumeStep {
        let children = ctx.tree.children(ctx.node);
        let len = children.len();
        let Some(last) = self.list.get(len - 1) else {
            return ResumeStep::Abort;
        };
        let last_style = ctx.tree.style(children[len - 1]);
        let Some(inner_w) = metrics.inner(0) else {
            return ResumeStep::Abort;
        };
        let Ok(last_m) = block_margins(last_style, Some(inner_w), ctx.tree.calc_table()) else {
            return ResumeStep::Abort;
        };
        let (last_h, last_end, last_sc) = ctx.arena.with(last.fragment, |f| {
            (f.size.height, f.end_margin_strut, f.self_collapsing)
        });
        if last_sc {
            return ResumeStep::Abort;
        }
        let end_cur = LayoutSum::ZERO
            .add_unit(last.offset.y)
            .add_unit(last_h)
            .add_unit(sum(margin(last_end, last_m.bottom)));
        let height = metrics.used(1, end_cur.sub_unit(metrics.start.y).saturate_to_unit());
        let Some(baselines) = compute_baselines(ctx.arena, ctx.tree, children, &self.list) else {
            return ResumeStep::Abort;
        };
        ResumeStep::Done(core::mem::take(&mut self.list), height, baselines)
    }

    fn place_and_advance(
        &mut self,
        ctx: &StepContext<'_>,
        metrics: &Metrics,
        cs: &BoxStyle,
        id: FragmentId,
        m: LayoutSides,
        strut: MarginStrut,
        bfc: bool,
        base: U,
    ) -> bool {
        let Some(inner_w) = metrics.inner(0) else {
            return false;
        };
        let x = metrics.start.x + m.left;
        let (ok, h, end_strut, bfc_off) = ctx.arena.with(id, |f| {
            (
                child_placed_ok(f, cs, m, x, inner_w, metrics.start.x),
                f.size.height,
                f.end_margin_strut,
                f.bfc_block_offset,
            )
        });
        if !ok {
            return false;
        }
        let lead = if bfc {
            sum(strut)
        } else {
            bfc_off.unwrap_or_else(|| sum(strut))
        };
        let offset_y = base + lead;
        let placed = PlacedChild {
            fragment: id,
            offset: point(x, offset_y),
        };
        if self.index < self.list.len() {
            self.list.replace(ctx.arena, self.index, placed);
        } else {
            self.list.extend([(ctx.arena, placed)]);
        }
        self.cursor = self.cursor.add_unit(offset_y - base).add_unit(h);
        self.pending = margin(end_strut, m.bottom);
        self.index += 1;
        true
    }
}

impl Resuming for Resume {
    fn step(
        &mut self,
        ctx: &StepContext<'_>,
        metrics: &Metrics,
        space: &ConstraintSpace,
    ) -> ResumeStep {
        let children = ctx.tree.children(ctx.node);
        let len = children.len();
        if self.index == len {
            return self.finish_layout(ctx, metrics);
        }
        let key = children[self.index];
        let cs = ctx.tree.style(key);
        if !child_style_ok(cs) {
            return ResumeStep::Abort;
        }
        let Some(inner_w) = metrics.inner(0) else {
            return ResumeStep::Abort;
        };
        let m = match block_margins(cs, Some(inner_w), ctx.tree.calc_table()) {
            Ok(m) => m,
            Err(e) => return ResumeStep::Error(e),
        };
        if m.top < Z || m.bottom < Z {
            return ResumeStep::Abort;
        }
        let bfc = super::separate(cs) || ctx.tree.has_measured_leaf(key);
        let strut = margin(self.pending, m.top);
        let base = self.cursor.saturate_to_unit();

        // Untouched tail child: check the 4-condition margin-strut early stop or slide.
        if self.same_len && self.index >= self.end {
            let Some(old) = self.list.get(self.index).copied() else {
                return ResumeStep::Abort;
            };
            let (old_node, old_space_id, old_h, old_end, old_sc, old_bfc_off, old_ok) =
                ctx.arena.with(old.fragment, |f| {
                    (
                        f.node,
                        f.key.0,
                        f.size.height,
                        f.end_margin_strut,
                        f.self_collapsing,
                        f.bfc_block_offset,
                        child_placed_ok(f, cs, m, old.offset.x, inner_w, metrics.start.x),
                    )
                });
            if old_node != key || old_sc || !old_ok {
                return ResumeStep::Abort;
            }
            let strut_matches = bfc || ctx.arena.space(old_space_id).margin_strut == strut;
            if strut_matches {
                let lead = if bfc {
                    sum(strut)
                } else {
                    old_bfc_off.unwrap_or_else(|| sum(strut))
                };
                let offset_y = base + lead;
                // 4-condition early stop: same length, non-self-collapsing, identical
                // incoming margin strut, and identical block offset -> untouched tail stands.
                if self.index > 0 && offset_y == old.offset.y {
                    return self.finish_layout(ctx, metrics);
                }
                let x = metrics.start.x + m.left;
                let placed = PlacedChild {
                    fragment: old.fragment,
                    offset: point(x, offset_y),
                };
                self.list.replace(ctx.arena, self.index, placed);
                self.cursor = self.cursor.add_unit(offset_y - base).add_unit(old_h);
                self.pending = margin(old_end, m.bottom);
                self.index += 1;
                return ResumeStep::Continue;
            }
            // Margin strut changed into a non-BFC tail child: re-layout this tail child.
        } else if self.index < self.end {
            // Inside edited range: reuse previous child if its observed inputs still stand.
            if let Some(fragment) = ctx.previous_child(key) {
                let strut_matches = bfc
                    || ctx
                        .arena
                        .space(ctx.arena.with(fragment, |f| f.key.0))
                        .margin_strut
                        == strut;
                if strut_matches
                    && self.place_and_advance(ctx, metrics, cs, fragment, m, strut, bfc, base)
                {
                    return ResumeStep::Continue;
                }
            }
        }

        let avail_w = (inner_w - m.left - m.right).max(Z);
        let child_space = ConstraintSpace {
            available: [Available::Definite(avail_w), Available::MaxContent],
            percent_basis: [Some(inner_w), None],
            new_formatting_context: bfc,
            margin_strut: if bfc { MarginStrut::default() } else { strut },
            writing: Writing::default(),
            env: space.env,
            ..Default::default()
        };
        self.asking = Some(AskingChild {
            node: key,
            m,
            strut,
            bfc,
            base,
        });
        ResumeStep::Ask(Question {
            node: key,
            solver: super::solver(cs),
            kind: QuestionKind::Layout(child_space),
        })
    }

    fn receive(&mut self, ctx: &StepContext<'_>, metrics: &Metrics, id: FragmentId) -> ResumeStep {
        let Some(ask) = self.asking.take() else {
            return ResumeStep::Abort;
        };
        let cs = ctx.tree.style(ask.node);
        if !self.place_and_advance(ctx, metrics, cs, id, ask.m, ask.strut, ask.bfc, ask.base) {
            return ResumeStep::Abort;
        }
        ResumeStep::Continue
    }
}

impl super::MeasuredBlockFrame {
    #[cold]
    #[inline(never)]
    pub(crate) fn try_resume(&mut self, saved: &SavedChildren<'_>) -> bool {
        #[cfg(debug_assertions)]
        if self.omitted.is_some() {
            return false;
        }
        if !matches!(self.kind, super::QuestionTag::Layout) {
            return false;
        }
        if let Some((children, baselines, content)) = saved.resized_scroll() {
            let ex = self.extras();
            ex.scroll_content = Some(content);
            ex.shared_chunks = children.len().div_ceil(CHUNK_SIZE) as u32;
            self.children = children;
            self.baselines = baselines;
            return true;
        }
        let resumed = saved
            .placements()
            .and_then(|ctx| Resume::new(ctx, &self.space));
        if let Some(resume) = resumed {
            self.extras().resume = Some(Box::new(resume));
            true
        } else {
            false
        }
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn step_resume(&mut self, ctx: &StepContext<'_>, answering: bool) -> FrameStep {
        let mut resume = self.extras().resume.take().unwrap();
        let step = if answering {
            let FrameAnswer::Layout(id) = ctx.child.unwrap().expect("resumed block child answer")
            else {
                unreachable!()
            };
            resume.receive(ctx, &self.metrics, id)
        } else {
            resume.step(ctx, &self.metrics, &self.space)
        };
        match step {
            ResumeStep::Continue => {
                self.extras().resume = Some(resume);
                self.phase = super::Phase::Resume;
                FrameStep::Continue
            }
            ResumeStep::Ask(q) => {
                self.extras().resume = Some(resume);
                self.phase = super::Phase::ResumeAnswer;
                FrameStep::Ask(q)
            }
            ResumeStep::Done(children, height, baselines) => {
                self.children = children;
                self.height = height;
                self.baselines = baselines;
                self.has_content = true;
                self.adjoins = false;
                self.independent = true;
                self.measured = true;
                self.phase = super::Phase::Publish;
                FrameStep::Continue
            }
            ResumeStep::Error(e) => e.into(),
            ResumeStep::Abort => {
                drop(resume);
                self.children = ChildList::with_hint(ctx.tree.children(ctx.node).len());
                self.index = 0;
                self.cursor = LayoutSum::ZERO.add_unit(self.metrics.start.y);
                self.pending = MarginStrut::default();
                self.has_content = false;
                self.adjoins = !self.separate && self.metrics.start.y == Z;
                if self.adjoins {
                    self.pending = self.leading;
                }
                self.baselines = Baselines::default();
                self.overflow = LayoutRect::default();
                self.independent = false;
                self.measured = true;
                self.phase = super::Phase::Children;
                FrameStep::Continue
            }
        }
    }
}

#[test]
fn a_measured_block_frame_has_no_raw_text_cursor() {
    let node = NodeKey::default();
    let kind = QuestionKind::Layout(ConstraintSpace::default());
    let measured = super::block_factory_with_measured_leaves(node, &kind).unwrap();
    let raw = super::block_factory_without_inline(node, &kind).unwrap();
    let measured_bytes = std::mem::size_of_val(&*measured);
    let raw_bytes = std::mem::size_of_val(&*raw);
    println!("block frame: measured {measured_bytes} B, raw {raw_bytes} B");
    assert!(measured_bytes < raw_bytes);
}
