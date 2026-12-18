//! Cold flex layout phases kept out of the hot `Layout::step` path.
use super::*;

impl Layout {
    #[cold]
    #[inline(never)]
    pub(super) fn pop_next_ordered_item(&mut self) -> Option<NodeKey> {
        let negative_order = self
            .extras
            .as_deref()
            .and_then(|e| e.ordered.first_key_value())
            .is_some_and(|(&(order, _), _)| order < 0);
        if negative_order {
            self.extras().ordered.pop_first().map(|(_, n)| n)
        } else {
            self.in_source_order.pop_front().or_else(|| {
                self.extras
                    .as_deref_mut()
                    .and_then(|e| e.ordered.pop_first().map(|(_, n)| n))
            })
        }
    }

    #[inline]
    pub(super) fn ask_place(
        &mut self,
        ctx: &StepContext<'_>,
        parent: &BoxStyle,
        line_cross: U,
    ) -> FrameStep {
        let b = 1 - self.c.main;
        let item = &self.items[self.i];
        let style = ctx.tree.style(item.node);
        let ratio_content_floor =
            item.uses_ratio_content_floor(style) && !style.leaf_sizing.is_replaced();
        // Keep the preferred percentage basis when stretching leaves the
        // measured ratio item unchanged.
        let measured_auto = parent.flex_wrap != FlexWrap::Nowrap || self.c.inner[b].is_none();
        let unchanged_ratio_size = ratio_content_floor
            && item.axis == 0
            && measured_auto
            && item.stretched(&self.c, line_cross) == item.natural;
        let stretch = (item.stretch && !unchanged_ratio_size).then_some((
            line_cross,
            if measured_auto {
                true
            } else {
                self.c.definite[b]
            },
        ));
        self.phase = Phase::PlaceAnswer;
        FrameStep::Ask(item.layout_question(
            style,
            &self.c,
            self.space.env,
            self.targets[self.i].size,
            stretch,
            false,
            ratio_content_floor,
        ))
    }

    #[cold]
    #[inline(never)]
    pub(super) fn position(&mut self, node: NodeKey, ctx: &StepContext<'_>, parent: &BoxStyle) {
        let c = &self.c;
        let a = c.main;
        let b = 1 - a;
        let mut sides = [StaticAlignment::Near; 2];
        sides[physical(a, c.writing)] = Packing::justify(parent.justify_content, c.flex_reverse[a])
            .static_alignment(c.flex_reverse[a], c.reverse[a]);
        let alignment = match ctx.tree.style(node).alignment_in(parent) {
            AlignItems::Baseline => AlignItems::Start,
            AlignItems::LastBaseline => AlignItems::End,
            other => other,
        };
        sides[physical(b, c.writing)] = cross_packing(alignment, c.flex_reverse[b])
            .static_alignment(c.flex_reverse[b], c.reverse[b]);
        let entry = OutOfFlow {
            node,
            static_position: LayoutPoint {
                x: c.metrics.padding.left + c.metrics.border.left,
                y: c.metrics.padding.top + c.metrics.border.top,
            },
            static_writing: c.writing,
            static_rect: Some(StaticPositionRect {
                size: physical_size(self.inner(), c.writing),
                align: sides,
            }),
            containing_block: None,
        };
        self.extras().pending_oof.push_back(entry);
        self.i += 1;
    }

    #[cold]
    #[inline(never)]
    pub(super) fn forward_descendant(&mut self, ctx: &StepContext<'_>) -> bool {
        let last = *self.placed.get(self.placed.len() - 1).unwrap();
        let forwarded = ctx.arena.with(last.fragment, |child| {
            child
                .out_of_flow
                .get(self.descendants)
                .map(|entry| entry.forwarded(last.offset, child, ctx.tree))
        });
        if let Some(forwarded) = forwarded {
            self.extras().pending_oof.push_back(forwarded);
            self.descendants += 1;
            return true;
        }
        false
    }

    #[cold]
    #[inline(never)]
    pub(super) fn resolve_positioned(
        &mut self,
        ctx: &StepContext<'_>,
        parent: &BoxStyle,
    ) -> Option<FrameStep> {
        if self.extras.as_deref().is_none_or(|e| e.position.is_none()) {
            let Some(entry) = self
                .extras
                .as_deref_mut()
                .and_then(|e| e.pending_oof.pop_front())
            else {
                self.phase = Phase::Finish;
                return None;
            };
            let child = ctx.tree.style(entry.node);
            if !self.space.layout_root
                && entry.containing_block.is_none()
                && (parent.position == Position::Static || child.position == Position::Fixed)
            {
                self.extras().oof.push(entry);
                return None;
            }
            let c = &self.c;
            let b = c.metrics.border;
            let cl = parent.absolute_clearance;
            let size = self.border_size();
            let cb = PositioningContainer {
                padding_box: LayoutRect {
                    x: b.left + cl.left,
                    y: b.top + cl.top,
                    width: (size.width - b.left - b.right - cl.left - cl.right).max(ZERO),
                    height: (size.height - b.top - b.bottom - cl.top - cl.bottom).max(ZERO),
                },
                writing: c.writing,
            };
            let eff_cl = if entry.containing_block.is_some() {
                LayoutSides::default()
            } else {
                cl
            };
            match PositionedBox::new_with_clearance(
                entry,
                solver(child),
                cb,
                eff_cl,
                self.space.env,
                ctx.tree,
            ) {
                Ok(position) => self.extras().position = Some(Box::new(position)),
                Err(error) => return Some(error.into()),
            }
        }
        match self.extras().position.as_mut().unwrap().step(ctx) {
            PositionedStep::Ask(question) => Some(FrameStep::Ask(question)),
            PositionedStep::Place(id, offset) => {
                self.extras().position = None;
                let (overflow, frag_size, oof_empty) = ctx.arena.with(id, |f| {
                    (
                        f.overflow_for_parent(ctx.tree.style(f.node)),
                        f.size,
                        f.out_of_flow.is_empty(),
                    )
                });
                if parent.is_scroll_container() {
                    let port = parent.scrollport(self.border_size());
                    let axes = self.scroll_axes();
                    self.bounds
                        .include_positioned(overflow, offset, frag_size, port, axes);
                } else {
                    self.bounds.include(overflow, offset);
                }
                let placed = PlacedChild {
                    fragment: id,
                    offset,
                };
                self.placed.push(ctx.arena, placed);
                if oof_empty {
                    self.phase = Phase::ResolvePositioned;
                } else {
                    self.descendants = 0;
                    self.phase = Phase::PositionedDescendants;
                }
                None
            }
        }
    }

    /// Runs cold phases until transitioning to a hot phase, returning an ask/error, or running
    /// out of budget. Returns `None` once `self.phase` is a hot phase and stepping may continue.
    #[cold]
    #[inline(never)]
    pub(super) fn step_cold_loop(
        &mut self,
        ctx: &mut StepContext<'_>,
        parent: &BoxStyle,
        budget: &mut Budget,
        steps: &mut u32,
        limit: u32,
        #[cfg(debug_assertions)] before_scroll: &mut u32,
    ) -> Option<FrameStep> {
        let a = self.c.main;
        loop {
            match self.phase {
                Phase::Collect
                | Phase::Base
                | Phase::BaseAnswer(_)
                | Phase::Line
                | Phase::Resolve
                | Phase::Cross
                | Phase::CrossAnswer(_)
                | Phase::Pack
                | Phase::Place
                | Phase::PlaceAnswer
                | Phase::Finish => return None,
                _ => {}
            }
            if *steps >= limit || !budget.charge(1) {
                return Some(FrameStep::Continue);
            }
            *steps += 1;
            match self.phase {
                Phase::CheckText { inline_size } => {
                    if let Some(renders) = self.children.scan_text(ctx.tree, ctx.node) {
                        if renders {
                            self.independent = false;
                            self.resume = None;
                        }
                        let empty = !renders && ctx.tree.children(ctx.node).is_empty();
                        self.phase = Self::first_phase(inline_size, empty, self.resume.is_some());
                    }
                }
                Phase::ResumeCheck => {
                    self.fast = false;
                    match self.resume.as_mut().unwrap().check(
                        ctx,
                        &self.c,
                        &mut self.in_source_order,
                    ) {
                        None => {
                            #[cfg(debug_assertions)]
                            {
                                budget.layout_work.scroll_rectangles +=
                                    self.scroll_visits().saturating_sub(*before_scroll);
                                *before_scroll = 0;
                            }
                            if let Err(e) = self.restart(ctx, parent) {
                                return Some(e.into());
                            }
                        }
                        Some(true) => {
                            self.phase = if self.in_source_order.is_empty() {
                                Phase::Finish
                            } else {
                                Phase::Base
                            };
                        }
                        Some(false) => {}
                    }
                }
                Phase::InlineSize => {
                    self.phase = Phase::InlineSizeAnswer;
                    let mut input = intrinsic_input(ctx.tree, ctx.node, &self.space);
                    if parent.size[0].is_intrinsic_keyword()
                        || parent.min_size[0].is_intrinsic_keyword()
                        || parent.max_size[0].is_intrinsic_keyword()
                    {
                        input.ignore_preferred_inline_size = true;
                        input.ignore_inline_bounds = true;
                    }
                    return Some(FrameStep::Ask(Question {
                        node: ctx.node,
                        solver: Solver::Flex,
                        kind: QuestionKind::Intrinsic(input),
                    }));
                }
                Phase::InlineSizeAnswer => {
                    let FrameAnswer::Intrinsic(sizes) = child_answer(ctx) else {
                        panic!("expected intrinsic flex sizes")
                    };
                    let has_kw = parent.size[0].is_intrinsic_keyword()
                        || parent.min_size[0].is_intrinsic_keyword()
                        || parent.max_size[0].is_intrinsic_keyword();
                    let (border, was_kw_definite) = if !has_kw {
                        let border = if let Some(inline) = self.c.inner[0] {
                            // A transferred preferred inline size uses the min-content
                            // floor before line collection (CSS Sizing 4 §4.3).
                            (inline + self.c.metrics.edges[0]).max(sizes.min_content)
                        } else {
                            match self.space.available[0] {
                                Available::MinContent => sizes.min_content,
                                Available::MaxContent => sizes.max_content,
                                Available::Definite(v) => {
                                    v.min(sizes.max_content).max(sizes.min_content)
                                }
                            }
                        };
                        (border, false)
                    } else {
                        let offer = match self.space.available[0] {
                            Available::Definite(v) => Some(v),
                            _ => None,
                        };
                        let mut min_b = self.c.metrics.min[0];
                        let mut max_b = self.c.metrics.max[0].unwrap_or(U::MAX);
                        if !self.space.ignore_own_bounds[0] {
                            if let Some(kw) = parent.min_size[0].intrinsic_keyword() {
                                if let Some(v) = kw.evaluate(sizes, offer) {
                                    min_b = min_b.max(v);
                                }
                            }
                            if let Some(kw) = parent.max_size[0].intrinsic_keyword() {
                                if let Some(v) = kw.evaluate(sizes, offer) {
                                    max_b = max_b.min(v);
                                }
                            }
                        }
                        let clamp_kw = |v: U| v.min(max_b).max(min_b);
                        let border = if let Some(inline) = self.c.inner[0] {
                            clamp_kw((inline + self.c.metrics.edges[0]).max(sizes.min_content))
                        } else if !self.space.ignore_own_size[0]
                            && parent.size[0].is_intrinsic_keyword()
                        {
                            let kw = parent.size[0].intrinsic_keyword().unwrap();
                            clamp_kw(kw.evaluate(sizes, offer).unwrap_or(sizes.max_content))
                        } else if !self.space.ignore_own_size[0] && self.c.metrics.size[0].is_some()
                        {
                            clamp_kw(self.c.metrics.size[0].unwrap())
                        } else {
                            clamp_kw(match self.space.available[0] {
                                Available::MinContent => sizes.min_content,
                                Available::MaxContent => sizes.max_content,
                                Available::Definite(v) => {
                                    if parent.display == Display::Flex
                                        && (parent.min_size[0].is_intrinsic_keyword()
                                            || parent.max_size[0].is_intrinsic_keyword())
                                    {
                                        v
                                    } else {
                                        v.min(sizes.max_content).max(sizes.min_content)
                                    }
                                }
                            })
                        };
                        let definite = (!self.space.ignore_own_size[0]
                            && (parent.size[0].is_intrinsic_keyword()
                                || self.c.metrics.size[0].is_some()))
                            || (parent.display == Display::Flex && offer.is_some());
                        (border, definite)
                    };
                    if let Err(error) = self.c.set_intrinsic_inline(
                        parent,
                        border,
                        !self.space.ignore_own_size[1],
                        ctx.tree.calc_table(),
                    ) {
                        return Some(error.into());
                    }
                    if was_kw_definite {
                        self.c.definite[0] = true;
                        self.space.available[0] = Available::Definite(border);
                    }
                    // Re-resolve percentage bases on wrapped rows after determining
                    // the used min-content width.
                    if a == 0
                        && parent.flex_wrap != FlexWrap::Nowrap
                        && self.space.available[0] == Available::MinContent
                    {
                        let width = self.c.inner[0].unwrap();
                        self.c.definite[0] = true;
                        self.space.available[0] =
                            Available::Definite(width + self.c.metrics.edges[0]);
                    }
                    if self.c.definite[0] {
                        self.c.gap[0] = match resolve_length(
                            parent.gap[0],
                            self.c.inner[0],
                            ctx.tree.calc_table(),
                        ) {
                            Ok(gap) => gap.unwrap_or(ZERO).max(ZERO),
                            Err(error) => return Some(error.into()),
                        };
                    }
                    self.phase = Phase::Collect;
                }
                Phase::BaseFitAnswer(offer, fitted_minimum) => {
                    let FrameAnswer::Intrinsic(sizes) = child_answer(ctx) else {
                        panic!("expected the flex item's intrinsic inline sizes")
                    };
                    let item = self.items.last_mut().unwrap();
                    let inline = item.fitted_inline(offer, sizes);
                    if !fitted_minimum {
                        item.cross = Some(inline);
                    }
                    let style = ctx.tree.style(item.node);
                    if let Some(q) =
                        self.measure_base(ctx, parent, style, fitted_minimum.then_some(inline))
                    {
                        return Some(FrameStep::Ask(q));
                    }
                }
                Phase::Minimum => {
                    if self.i == self.lines[self.line].end {
                        self.phase = Phase::Resolve;
                    } else {
                        let item = &self.items[self.i];
                        if item.minimum.is_none() && self.targets[self.i].css.shrink > 0. {
                            let style = ctx.tree.style(item.node);
                            // A replaced item's host measurement supplies its
                            // content suggestion without a fitted inline probe.
                            if !style.leaf_sizing.is_replaced() {
                                if let Some((offer, question)) = item.fit_inline_question(
                                    style,
                                    &self.c,
                                    ctx,
                                    self.space.env,
                                    true,
                                ) {
                                    self.phase = Phase::MinimumFitAnswer(offer);
                                    return Some(FrameStep::Ask(question));
                                }
                            }
                            self.phase = Phase::MinimumAnswer;
                            return Some(FrameStep::Ask(item.content_question(
                                style,
                                &self.c,
                                ctx,
                                self.space.env,
                                None,
                            )));
                        } else {
                            self.i += 1;
                        }
                    }
                }
                Phase::MinimumFitAnswer(offer) => {
                    let FrameAnswer::Intrinsic(sizes) = child_answer(ctx) else {
                        panic!("expected the flex item's intrinsic inline sizes");
                    };
                    let item = &self.items[self.i];
                    self.phase = Phase::MinimumAnswer;
                    return Some(FrameStep::Ask(item.content_question(
                        ctx.tree.style(item.node),
                        &self.c,
                        ctx,
                        self.space.env,
                        Some(item.fitted_inline(offer, sizes)),
                    )));
                }
                Phase::MinimumAnswer => {
                    self.proved &= a != 1 || ctx.child_proof != Some(HeightProof::Unproved);
                    let item = &mut self.items[self.i];
                    item.read_content(ctx, self.space.available[a], &self.c);
                    self.targets[self.i].css.min = item.minimum.unwrap();
                    self.i += 1;
                    self.phase = Phase::Minimum;
                }
                Phase::CrossFitAnswer(offer) => {
                    let FrameAnswer::Intrinsic(sizes) = child_answer(ctx) else {
                        panic!("expected hypothetical cross contributions")
                    };
                    let item = &mut self.items[self.i];
                    let style = ctx.tree.style(item.node);
                    let fitted = item.fitted_inline(
                        match offer {
                            Available::Definite(width) => width,
                            Available::MaxContent => sizes.max_content,
                            Available::MinContent => sizes.min_content,
                        },
                        sizes,
                    );
                    // A stretched item is measured and stretched later; any other
                    // keeps the fit-content size as its final cross size.
                    let measure = item.stretch;
                    if !measure {
                        item.cross = Some(fitted);
                    }
                    let mut question = item.layout_question(
                        style,
                        &self.c,
                        self.space.env,
                        self.targets[self.i].size,
                        None,
                        measure,
                        item.uses_ratio_content_floor(style) && !style.leaf_sizing.is_replaced(),
                    );
                    let (QuestionKind::Measure(space) | QuestionKind::Layout(space)) =
                        &mut question.kind
                    else {
                        unreachable!()
                    };
                    space.fixed[0] = Some((fitted, Definite(true)));
                    space.available[0] = Available::Definite(fitted);
                    self.phase = Phase::CrossAnswer(measure);
                    return Some(FrameStep::Ask(question));
                }
                Phase::Descendants => {
                    if !self.forward_descendant(ctx) {
                        self.i += 1;
                        self.phase = Phase::Place;
                    }
                }
                Phase::Positioned => {
                    let node = self
                        .extras
                        .as_deref()
                        .and_then(|e| e.positioned.get(self.i).copied());
                    if let Some(node) = node {
                        self.position(node, ctx, parent);
                    } else {
                        self.phase = Phase::ResolvePositioned;
                    }
                }
                Phase::ResolvePositioned => {
                    if let Some(step) = self.resolve_positioned(ctx, parent) {
                        return Some(step);
                    }
                }
                Phase::PositionedDescendants => {
                    if !self.forward_descendant(ctx) {
                        self.phase = Phase::ResolvePositioned;
                    }
                }
                _ => unreachable!(),
            }
        }
    }

    /// Finishes a resumed column layout; returns `None` only when `restart` reset the frame
    /// to a fresh layout so the caller can continue with the remaining budget.
    #[cold]
    #[inline(never)]
    pub(super) fn finish_resume(
        &mut self,
        ctx: &mut StepContext<'_>,
        parent: &BoxStyle,
        budget: &mut Budget,
        steps: &mut u32,
        limit: u32,
        #[cfg(debug_assertions)] before_scroll: &mut u32,
    ) -> Option<FrameStep> {
        loop {
            if *steps >= limit || !budget.charge(1) {
                return Some(FrameStep::Continue);
            }
            *steps += 1;
            let resume = self.resume.as_mut().unwrap();
            if !self.independent {
                #[cfg(debug_assertions)]
                {
                    budget.layout_work.scroll_rectangles +=
                        self.scroll_visits().saturating_sub(*before_scroll);
                    *before_scroll = 0;
                }
                return match self.restart(ctx, parent) {
                    Ok(()) => None,
                    Err(e) => Some(e.into()),
                };
            }
            match resume.place(ctx, &self.c, &self.placed) {
                None => {
                    #[cfg(debug_assertions)]
                    {
                        budget.layout_work.scroll_rectangles +=
                            self.scroll_visits().saturating_sub(*before_scroll);
                        *before_scroll = 0;
                    }
                    return match self.restart(ctx, parent) {
                        Ok(()) => None,
                        Err(e) => Some(e.into()),
                    };
                }
                Some(false) => continue,
                Some(true) => (),
            }
            let Some((joined, height, baselines)) =
                self.resume.take().unwrap().finish(ctx, &self.c)
            else {
                #[cfg(debug_assertions)]
                {
                    budget.layout_work.scroll_rectangles +=
                        self.scroll_visits().saturating_sub(*before_scroll);
                    *before_scroll = 0;
                }
                return match self.restart(ctx, parent) {
                    Ok(()) => None,
                    Err(e) => Some(e.into()),
                };
            };
            self.main = height;
            self.cross = self.c.inner[0].unwrap();
            self.baselines = baselines;
            // The rows solved give way to the column's list.
            self.placed = joined;
            return Some(self.finish_fragment(ctx, parent));
        }
    }
}
