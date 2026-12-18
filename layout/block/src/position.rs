use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

impl MeasuredBlockFrame {
    pub(super) fn place_positioned(
        &mut self,
        ctx: &StepContext<'_>,
        id: FragmentId,
        offset: LayoutPoint,
    ) {
        let owner_vertical = ctx.tree.style(ctx.node).writing.mode.is_vertical();
        if !owner_vertical {
            self.place(ctx, id, offset);
            return;
        }
        let placed = PlacedChild {
            fragment: id,
            offset,
        };
        self.children.extend([(ctx.arena, placed)]);
        let has_oof = ctx.arena.with(id, |f| !f.out_of_flow.is_empty());
        if has_oof {
            let f = ctx.arena.get(id);
            for oof in f.out_of_flow.iter() {
                self.extras()
                    .pending_oof
                    .push_back(oof.forwarded(offset, &f, ctx.tree));
            }
        }
    }

    pub(super) fn position_step(&mut self, ctx: &StepContext<'_>) -> FrameStep {
        if self.extras().position.is_none() {
            let Some(e) = self.extras().pending_oof.pop_front() else {
                self.phase = Phase::Publish;
                return FrameStep::Continue;
            };
            let style = ctx.tree.style(ctx.node);
            let child = ctx.tree.style(e.node);
            let contains = e.containing_block.is_some()
                || self.space.layout_root
                || ctx.tree.parent(ctx.node).is_none()
                || (style.position != Position::Static && child.position != Position::Fixed);
            // Column contents are a cut of the flow: the columns solver,
            // which knows the container's size, positions what they hold.
            if !contains || self.column_content() || self.export_all_oof {
                self.extras().exported.push(e);
                return FrameStep::Continue;
            }
            let b = style.padding_edge_inset();
            let cl = style.absolute_clearance;
            let physical = self.border_box_size(style.writing);
            let cb = PositioningContainer {
                padding_box: LayoutRect {
                    x: b.left + cl.left,
                    y: b.top + cl.top,
                    width: (physical.width - b.left - b.right - cl.left - cl.right).max(Z),
                    height: (physical.height - b.top - b.bottom - cl.top - cl.bottom).max(Z),
                },
                writing: style.writing,
            };
            #[cfg(debug_assertions)]
            let e = self.seeded_static_entry(e, e.containing_block.unwrap_or(cb));
            match PositionedBox::new_with_clearance(
                e,
                solver(child),
                cb,
                if e.containing_block.is_some() {
                    LayoutSides::default()
                } else {
                    cl
                },
                self.space.env,
                ctx.tree,
            ) {
                #[cfg(debug_assertions)]
                Ok(position) if !self.applies(BlockRule::StaticPositionInContainingBlock) => {
                    self.extras().position = Some(Box::new(position.resolving_in_the_exporter()))
                }
                Ok(position) => self.extras().position = Some(Box::new(position)),
                Err(error) => return error.into(),
            }
        }
        match self.extras().position.as_mut().unwrap().step(ctx) {
            PositionedStep::Ask(question) => FrameStep::Ask(question),
            PositionedStep::Place(id, offset) => {
                self.extras().position = None;
                self.place_positioned(ctx, id, offset);
                FrameStep::Continue
            }
        }
    }

    pub(super) fn publish(&mut self, ctx: &StepContext<'_>, budget: &mut Budget) -> FrameStep {
        if self.intrinsic() {
            return match self.metrics.inline_contribution_for(
                ctx.tree.style(ctx.node),
                &self.space,
                ctx.tree.calc_table(),
                self.intrinsics,
            ) {
                Ok(sizes) => FrameStep::Finish(FrameAnswer::Intrinsic(sizes)),
                Err(error) => error.into(),
            };
        }
        // Insertion retains the shared list a chunk at a time. Account for
        // those references even when this turn skipped all child questions.
        if let Some(ex) = self.extras.as_deref_mut().filter(|e| e.shared_chunks != 0) {
            let paid = budget.remaining.min(ex.shared_chunks);
            budget.charge(paid);
            ex.shared_chunks -= paid;
            if budget.remaining == 0 {
                return FrameStep::Continue;
            }
        }
        let style = ctx.tree.style(ctx.node);
        let size = self.border_box_size(style.writing);
        let lines = if let Some(output) = &mut self.lines {
            let Some(id) = output.publish(ctx.arena, budget) else {
                return FrameStep::Continue;
            };
            self.lines = None;
            Some(id)
        } else {
            None
        };
        let collapsing = !self.separate && !self.has_content && self.metrics.empty();
        let end = if collapsing {
            join(self.leading, self.pending)
        } else if !self.separate
            && !self.cleared_end_margin
            && self.metrics.can_collapse_end()
            && (self.metrics.min[1] == self.metrics.edges[1]
                || self.cursor.saturate_to_unit() >= self.metrics.min[1])
        {
            self.pending
        } else {
            MarginStrut::default()
        };
        let out = if self.separate {
            None
        } else {
            self.exclusion_id(ctx)
        };
        let (overflow, scroll) = if style.writing.mode.is_vertical() {
            logical::rebuild_vertical_overflow_and_scroll(
                style.writing,
                style,
                size,
                &self.children,
                ctx.arena,
                ctx.tree,
            )
        } else {
            let scroll = self.scroll_content().copied().and_then(|content| {
                let reverse = if self.applies(BlockRule::RightToLeftOverflow) {
                    style.writing.reversed_physical_axes()
                } else {
                    [false; 2]
                };
                content.finish(style, size, reverse)
            });
            if scroll.is_none() {
                self.include_overflow(
                    LayoutRect {
                        width: size.width,
                        height: size.height,
                        ..Default::default()
                    },
                    LayoutPoint::default(),
                );
            }
            let overflow = scroll
                .as_deref()
                .map_or(self.overflow, |scroll| scroll.border_overflow(size));
            (overflow, scroll)
        };
        let exported = self
            .extras
            .as_deref_mut()
            .map_or_else(Vec::new, |ex| core::mem::take(&mut ex.exported));
        let id = ctx.arena.insert(Fragment {
            node: ctx.node,
            key: ctx.key.unwrap(),
            size,
            lines,
            children: core::mem::take(&mut self.children),
            padding: self.metrics.padding,
            border: Some(style)
                .filter(|s| s.display != Display::None)
                .map_or_else(LayoutSides::default, |s| s.border),
            baselines: self.baselines,
            overflow,
            scroll,
            bfc_block_offset: Some(self.space.bfc_offset.map_or(self.resolved_leading, |p| p.y)),
            self_collapsing: collapsing,
            end_margin_strut: end,
            exclusions_out: out,
            out_of_flow: exported.into(),
            proof: if self.metrics.size[1].is_some_and(|h| h == self.height)
                && self.metrics.definite[1]
            {
                HeightProof::Definite
            } else if self.measured {
                HeightProof::Measured
            } else {
                HeightProof::Unproved
            },
            provisional: ctx.provisional,
            ..Default::default()
        });
        if let Some(l) = lines {
            ctx.arena.release_lines(l)
        }
        if let Some(ex) = self.extras.as_deref_mut().filter(|e| !e.refs.is_empty()) {
            ex.root = Some(id);
            self.phase = Phase::Release;
            FrameStep::Continue
        } else {
            FrameStep::Finish(FrameAnswer::Layout(id))
        }
    }
}
