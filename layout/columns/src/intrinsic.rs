//! A multi-column container's intrinsic inline sizes, as the pinned browser
//! gives them (the `column-intrinsic` controls). The content's min-content
//! and max-content sizes are the block solver's, asked of the container
//! itself. With an authored column width, the min-content size is the
//! smaller of that width and the content's; without one, it is the
//! content's on every column, with the gaps between them. The max-content
//! size is the larger of the column width and the content's on every
//! column, with the gaps. An automatic count is one column; a percentage gap
//! is zero. The container's own size, bounds and edges apply after, as for
//! any block.
use crate::{unit, Gap, ZERO};
use exact_layout::*;
use exact_layout_block::BlockMetrics;

pub(crate) struct Intrinsic {
    input: IntrinsicInput,
    checked: usize,
    asked: bool,
}

impl Intrinsic {
    pub(crate) fn new(input: IntrinsicInput) -> Self {
        Self {
            input,
            checked: 0,
            asked: false,
        }
    }

    fn finish(
        &self,
        ctx: &StepContext<'_>,
        content: MinMaxSizes,
    ) -> Result<MinMaxSizes, LayoutRefusal> {
        let i = self.input;
        let space = i.constraint_space();
        let style = ctx.tree.style(ctx.node);
        let calc = ctx.tree.calc_table();
        let metrics =
            BlockMetrics::new(style, &space, calc).map_err(LayoutRefusal::InvalidLength)?;
        // The content answer carries the container's edges and nothing else.
        let edges = metrics.edges[0];
        let [min, max] = [content.min_content, content.max_content]
            .map(|v| i64::from((v - edges).max(ZERO).raw()));
        let columns = style.column_style();
        let count = i64::from(columns.count.map_or(1, |n| n.get()));
        let font = ctx.tree.text_style(ctx.node).font.size;
        let gaps = Gap::new(columns.gap, font, ZERO, calc)?.sum(count - 1);
        let width = columns.width.map(|w| i64::from(w.raw()));
        let min = match width {
            Some(width) => min.min(width),
            None => min.saturating_mul(count).saturating_add(gaps),
        };
        let max = max
            .max(width.unwrap_or(0))
            .saturating_mul(count)
            .saturating_add(gaps);
        Ok(metrics.inline_contribution(MinMaxSizes {
            min_content: unit(min),
            max_content: unit(max.max(min)),
        }))
    }
}

impl SolverFrame for Intrinsic {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        let children = ctx.tree.children(ctx.node);
        while self.checked < children.len() {
            if !budget.charge(1) {
                return FrameStep::Continue;
            }
            let child = ctx.tree.style(children[self.checked]);
            if super::spans(child) {
                return FrameStep::Refuse(LayoutRefusal::UnsupportedFragmentation(
                    "intrinsic size of a column spanner",
                ));
            }
            self.checked += 1;
        }
        if !self.asked {
            self.asked = true;
            return FrameStep::Ask(Question {
                node: ctx.node,
                solver: Solver::Block,
                kind: QuestionKind::Intrinsic(IntrinsicInput {
                    ignore_preferred_inline_size: true,
                    ignore_inline_bounds: true,
                    ..self.input
                }),
            });
        }
        let content = match ctx.child.take() {
            Some(Ok(FrameAnswer::Intrinsic(sizes))) => sizes,
            Some(Err(refusal)) => return FrameStep::Refuse(refusal),
            _ => panic!("expected the content's intrinsic sizes"),
        };
        match self.finish(ctx, content) {
            Ok(sizes) => FrameStep::Finish(FrameAnswer::Intrinsic(sizes)),
            Err(refusal) => FrameStep::Refuse(refusal),
        }
    }
}
