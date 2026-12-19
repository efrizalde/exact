//! HTML's button layout (HTML §15.5.3) as the pinned browser does it: the
//! content sits in an anonymous box centred safely in the block axis, an
//! automatic inline size of a block-level button in block flow fits its
//! content, and a button whose content has no baseline takes its content
//! box's block end as the baseline a line aligns. Only an adapter that finds
//! a button builds `ButtonFrame`, so a tree without one links none of it.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

/// Prepare a button's computed style: a block or inline-block button centres
/// its content; a flex or grid button keeps its formatting context.
pub fn configure_button_content(style: &mut BoxStyle) -> Result<(), &'static str> {
    if !matches!(
        style.leaf_sizing,
        LeafSizing::Intrinsic | LeafSizing::Button
    ) {
        return Err("button-content-layout");
    }
    match style.display {
        Display::Block | Display::InlineBlock => style.align_content = AlignContent::Center,
        Display::None
        | Display::Flex
        | Display::Grid
        | Display::InlineFlex
        | Display::InlineGrid => (),
        _ => return Err("button-content-layout"),
    }
    style.leaf_sizing = LeafSizing::Button;
    Ok(())
}

/// Whether a button's automatic inline size fits its content (HTML
/// §15.5.3): a block-level button, block, flex or grid, with an automatic
/// inline size in block flow, neither floated nor positioned. Both adapters
/// choose the frame by this one rule.
pub fn button_fits(style: &BoxStyle, parent: Option<Display>) -> bool {
    matches!(
        style.display,
        Display::Block | Display::Flex | Display::Grid
    ) && style.size[0] == LengthValue::Auto
        && style.float == FloatSide::None
        && !crate::positioned(style)
        && matches!(parent, Some(Display::Block | Display::InlineBlock))
}

type MakeFrame = dyn Fn(&QuestionKind) -> Result<Box<dyn SolverFrame>, LayoutRefusal>;

/// A frame whose solver refused to be built: it refuses at its first step.
struct Refused(LayoutRefusal);

impl SolverFrame for Refused {
    fn step(&mut self, _: &mut StepContext<'_>, _: &mut Budget) -> FrameStep {
        FrameStep::Refuse(self.0.clone())
    }
}

fn build(make: &MakeFrame, kind: &QuestionKind) -> Box<dyn SolverFrame> {
    make(kind).unwrap_or_else(|refusal| Box::new(Refused(refusal)))
}

struct Fitting {
    kind: QuestionKind,
    make: Box<MakeFrame>,
    offer: LayoutUnit,
    max: Option<LayoutUnit>,
}

/// A frame for a button around its own block, flex or grid frame.
pub struct ButtonFrame {
    inner: Box<dyn SolverFrame>,
    fitting: Option<Box<Fitting>>,
    checked: bool,
    allow_clamped_labels: bool,
}

impl ButtonFrame {
    /// `fits` is [`button_fits`]; `make` builds the button's own solver
    /// frame (block, flex or grid) for a question.
    pub fn new(
        kind: &QuestionKind,
        fits: bool,
        make: impl Fn(&QuestionKind) -> Result<Box<dyn SolverFrame>, LayoutRefusal> + 'static,
    ) -> Self {
        let offer = match kind {
            QuestionKind::Layout(space) | QuestionKind::Measure(space)
                if fits && space.fragmentainer.is_none() && space.fixed[0].is_none() =>
            {
                match space.available[0] {
                    Available::Definite(available) => Some((space, available)),
                    _ => None,
                }
            }
            _ => None,
        };
        let (inner, fitting) = if let Some((space, offer)) = offer {
            let mut first = space.clone();
            first.available[0] = Available::MaxContent;
            let inner = build(&make, &QuestionKind::Layout(first));
            let fit = Fitting {
                kind: kind.clone(),
                make: Box::new(make),
                offer,
                max: None,
            };
            (inner, Some(Box::new(fit)))
        } else {
            (build(&make, kind), None)
        };
        Self {
            inner,
            fitting,
            checked: false,
            allow_clamped_labels: false,
        }
    }

    /// Admit paragraph line-clamping (`paragraph_limit`) inside Tier-2 compound buttons
    /// (such as product-card buttons holding `line-clamp` titles) while keeping the default
    /// parity refusal unchanged (`P9`).
    pub fn with_clamped_labels(mut self) -> Self {
        self.allow_clamped_labels = true;
        self
    }
}

impl SolverFrame for ButtonFrame {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        if !self.checked {
            let check = if self.allow_clamped_labels {
                crate::button_scope::check_button_contents_with_clamped_labels(ctx.tree, ctx.node)
            } else {
                crate::check_button_contents(ctx.tree, ctx.node)
            };
            if let Err(reason) = check {
                return FrameStep::Refuse(reason);
            }
            self.checked = true;
        }
        let step = self.inner.step(ctx, budget);
        let FrameStep::Finish(FrameAnswer::Layout(id)) = step else {
            return step;
        };
        if let Some(mut fit) = self.fitting.take() {
            let width = ctx.arena.get(id).size.width;
            ctx.arena.release(id);
            let (QuestionKind::Layout(space) | QuestionKind::Measure(space)) = &mut fit.kind else {
                unreachable!()
            };
            if fit.max.is_none() && width > fit.offer {
                fit.max = Some(width);
                let mut min = space.clone();
                min.available[0] = Available::MinContent;
                self.inner = build(&*fit.make, &QuestionKind::Layout(min));
                self.fitting = Some(fit);
            } else {
                let inline = fit.max.map_or(width, |max| max.min(fit.offer).max(width));
                space.fixed[0] = Some((inline, Definite(true)));
                self.inner = build(&*fit.make, &fit.kind);
            }
            return FrameStep::Continue;
        }
        let fragment = ctx.arena.get(id);
        if fragment.baselines.first.is_some() || fragment.baselines.last.is_some() {
            return FrameStep::Finish(FrameAnswer::Layout(id));
        }
        // A line aligns a button without a baseline at its content box's
        // block end; a flex or grid container still synthesizes one from
        // its border box, so the first baseline stays unset.
        let mut button = (*fragment).clone();
        drop(fragment);
        button.baselines.last =
            Some(button.size.height - button.padding.bottom - button.border.bottom);
        let answer = ctx.arena.insert(button);
        ctx.arena.release(id);
        FrameStep::Finish(FrameAnswer::Layout(answer))
    }
}
