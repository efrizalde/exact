//! Pass schedule validation, depth attachment resolution, and batch planning.

use super::*;
use crate::producer::{Pass, Sampled};
use crate::schedule::validate_tile_rect;

pub(super) fn depth_ops(
    passes: &[ScheduledPass],
    n: usize,
    depth_source: impl Fn(usize, &ScheduledPass) -> Option<PassTarget>,
    seeded: bool,
) -> Option<(DepthLoad, Keep)> {
    let pass = &passes[n];
    let source = depth_source(n, pass)?;
    let same_depth = |(at, other): (usize, &ScheduledPass)| depth_source(at, other) == Some(source);
    let load =
        if pass.clear_depth || (!seeded && !passes.iter().enumerate().take(n).any(same_depth)) {
            DepthLoad::Clear(Scalar::new(0.0))
        } else {
            DepthLoad::Load
        };
    let next = passes
        .iter()
        .enumerate()
        .skip(n + 1)
        .find(|&(at, pass)| same_depth((at, pass)));
    let store = if seeded
        || matches!(source, PassTarget::Depth(..))
        || next.is_some_and(|(_, p)| !p.clear_depth)
    {
        Keep::Store
    } else {
        Keep::Discard
    };
    Some((load, store))
}

fn check_depth(passes: &[ScheduledPass], pixels: [u32; 2]) {
    for (at, pass) in passes.iter().enumerate() {
        let Some(source) = pass.depth_from else {
            continue;
        };
        let earlier = passes[..at]
            .iter()
            .rposition(|p| p.target == source && p.depth_from.is_none() && !p.color_only);
        let live = earlier.is_some_and(|first| {
            !passes[first + 1..at]
                .iter()
                .any(|p| p.depth_from == Some(source) && p.clear_depth)
        });
        if !live
            || pass.color_only
            || pass.clear_depth
            || source.extent(pixels) != pass.target.extent(pixels)
        {
            crate::refusal::shared_depth(pass.name);
        }
    }
}

pub(crate) struct Plan {
    pub producer: usize,
    pub batches: Vec<CheckedBatch>,
}

impl CheckedBatch {
    /// Whether the batch draws a primitive. Every pipeline lists triangles, so a
    /// range of fewer than three elements writes no pixel and no depth.
    pub(crate) fn emits(&self) -> bool {
        self.range.1 >= 3 && !self.spans.is_empty()
    }
}

pub(super) fn has_draws(plans: &[Plan]) -> bool {
    plans
        .iter()
        .any(|plan| plan.batches.iter().any(CheckedBatch::emits))
}

pub(super) fn check_colour_reads(passes: &[ScheduledPass], plans: &[Vec<Plan>]) {
    let mut colour_targets = Vec::new();
    for (pass, draws) in passes.iter().zip(plans) {
        for name in pass.reads {
            if colour_targets.contains(&(*name, false)) {
                crate::refusal::pass_reads_missing(pass.name, name);
            }
        }
        if let PassTarget::Color(name, _) | PassTarget::Linear(name, _) = pass.target {
            let wrote = pass.clear_color.is_some() || has_draws(draws);
            if let Some((_, written)) = colour_targets
                .iter_mut()
                .find(|(target, _)| *target == name)
            {
                *written |= wrote;
            } else {
                colour_targets.push((name, wrote));
            }
        }
    }
}

impl Renderer {
    /// Collects every draw and refuses the schedule before any upload is consumed.
    #[inline(never)]
    pub(super) fn plan<const LIT: bool, const MULTI: bool, const FIXED: bool>(
        &self,
        passes: &[ScheduledPass],
        scopes: &[Scope],
        (view_id, pixels): (ViewId, [u32; 2]),
        lit: bool,
    ) -> Vec<Vec<Plan>> {
        let passes = if FIXED { &SCHEDULE } else { passes };
        if let Some(slot) = self
            .slots
            .iter()
            .find(|slot| slot.registered.passes.as_slice() == ["post.hud"])
        {
            if !passes.iter().any(|pass| pass.name == "post.hud") {
                crate::refusal::hud_pass_missing(slot.registered.name);
            }
        }
        struct Target<'a> {
            name: &'static str,
            attachment: &'a PassTarget,
            bound: bool,
        }
        let mut targets: Vec<Target> = Vec::new();
        if !FIXED {
            check_depth(passes, pixels);
            for pass in passes {
                let name = pass.name;
                if pass
                    .clear_color
                    .is_some_and(|rgba| !rgba.into_iter().all(f32::is_finite))
                {
                    crate::refusal::pass_clear_nonfinite(name);
                }
                if pass.color_only && pass.role == Role::DepthOnly {
                    crate::refusal::pass_role_target(name, name);
                }
                if let Some(rect) = pass.tile {
                    validate_tile_rect(name, pass.target.extent(pixels), rect);
                }
                let own = match pass.target {
                    PassTarget::View => None,
                    PassTarget::Color(target, size)
                    | PassTarget::Depth(target, size)
                    | PassTarget::Linear(target, size) => {
                        let depth = matches!(pass.target, PassTarget::Depth(..));
                        if (pass.role == Role::DepthOnly) != depth {
                            crate::refusal::pass_role_target(name, target);
                        }
                        if !size.into_iter().all(|n| n > 0) {
                            crate::refusal::pass_target_empty(name, target);
                        }
                        // Only a depth pass using another attachment can read its own
                        // named target. It needs an earlier binding in that case.
                        let bound = !depth || pass.depth_from.is_none_or(|d| d == pass.target);
                        if let Some(prior) = targets.iter_mut().find(|t| t.name == target) {
                            if *prior.attachment != pass.target
                                && !self.fault(RenderFault::TargetAliases)
                            {
                                crate::refusal::pass_target_redeclared(name, target);
                            }
                            prior.bound |= bound;
                        } else {
                            targets.push(Target {
                                name: target,
                                attachment: &pass.target,
                                bound,
                            });
                        }
                        Some(target)
                    }
                };
                if pass.reads.len() > gpu::MAX_READS {
                    crate::refusal::pass_too_many_reads(name, gpu::MAX_READS);
                }
                let depth = pass.depth_from.unwrap_or(pass.target);
                for read in pass.reads {
                    if (pass.role != Role::DepthOnly && own == Some(*read))
                        || (!pass.color_only
                            && matches!(depth, PassTarget::Depth(name, _) if name == *read))
                    {
                        crate::refusal::pass_reads_own(name, read);
                    }
                    if !targets.iter().any(|t| t.name == *read && t.bound) {
                        crate::refusal::pass_reads_missing(name, read);
                    }
                }
            }
        }
        let all = self.fault(RenderFault::PassNamesIgnored);
        let mut planned = Vec::with_capacity(passes.len());
        for pass in passes {
            let mut drawing = Vec::new();
            if !FIXED && pass.clear_only {
                planned.push(drawing);
                continue;
            }
            for (producer, slot) in self.slots.iter().enumerate() {
                if !slot.registered.draws(pass, all) {
                    continue;
                }
                let (mut batches, mut draws) = (Vec::new(), 0);
                for scope in scopes.iter().filter(|scope| slot.store.len(**scope) > 0) {
                    let mut collect = Pass {
                        view_id,
                        view_pixels: pixels,
                        filter: if LIT && lit {
                            self.post.and_then(|(_, hooks)| hooks.filter)
                        } else {
                            None
                        },
                        collected: Some(&mut batches),
                        store: &slot.store,
                        scope: *scope,
                        registered: &slot.registered,
                        pass,
                        validate_reads: true,
                        unchecked: self.fault(RenderFault::UncheckedAllocation),
                        draws: &mut draws,
                    };
                    slot.producer.draw(pass.role, &mut collect);
                }
                for batch in &batches {
                    let pipeline = &slot.registered.pipelines[batch.pipeline as usize];
                    let wrong_color = pipeline.role == Role::Color
                        && pipeline.linear
                            != (!FIXED && matches!(pass.target, PassTarget::Linear(..)));
                    let wrong_depth = MULTI
                        && !(pass.color_only && matches!(pass.target, PassTarget::View))
                        && crate::StepPipelines::get(
                            slot.producer.step_pipelines(),
                            batch.pipeline,
                        )
                        .color_only
                            != pass.color_only;
                    if wrong_color || wrong_depth {
                        crate::refusal::pipeline_target(slot.registered.name);
                    }
                    if FIXED {
                        if let Some((_, texture, kind)) = pipeline.samples.first() {
                            crate::refusal::pass_sample_kind(
                                pass.name,
                                texture,
                                crate::refusal::sampled_name(*kind),
                            );
                        }
                    } else {
                        for (_, texture, kind) in &pipeline.samples {
                            let declared = targets
                                .iter()
                                .find(|t| t.name == *texture)
                                .map(|t| matches!(t.attachment, PassTarget::Depth(..)));
                            if declared != Some(*kind == Sampled::Depth) {
                                crate::refusal::pass_sample_kind(
                                    pass.name,
                                    texture,
                                    crate::refusal::sampled_name(*kind),
                                );
                            }
                        }
                    }
                }
                if !batches.is_empty() {
                    drawing.push(Plan { producer, batches });
                }
            }
            planned.push(drawing);
        }
        planned
    }
}
