//! Extra passes registered only by an effect that declares them.
use super::*;
use exact_game_render_core::{Blend, StepPipeline, StepPipelines};

/// One shader entry drawing a full-screen triangle. The three read lists are for
/// an effect placed after the scene, after post.a and after post.b respectively.
/// The first colour uses binding 0; `post.depth` uses binding 1 (`Sampled::Depth`).
/// Additional colours use bindings 2, 3 and 4. A filtered step binds its sampler at 6
/// and may not read `post.depth`.
pub struct EffectStep {
    pub fragment: &'static str,
    pub reads: [&'static [&'static str]; 3],
    /// A named linear colour target and its number of halvings, or the chain output.
    pub target: Option<(&'static str, u8)>,
    /// Omit this step when either view dimension is smaller than 2^level.
    pub level: u8,
    pub filtered: bool,
    pub blend: Blend,
}

/// Shader module and ordered steps of an effect. At sizes below its first level
/// the ordinary effect function handles the single remaining sample.
pub struct EffectSteps {
    /// Fragment used when no chain-output step fits the view.
    pub single: &'static str,
    pub vertex: &'static str,
    pub steps: &'static [EffectStep],
}

pub(super) struct RegisteredSteps {
    declaration: &'static EffectSteps,
    minimum_output_level: u8,
    pipelines: Vec<[PipelineId; 6]>,
}

pub(super) fn validate_declaration<E: Effect>(declaration: &'static EffectSteps) {
    let mut any_depth_read = false;
    for step in declaration.steps {
        for reads in step.reads {
            assert!(
                reads.len() <= exact_game_render_core::MAX_READS,
                "effect `{}` step `{}` reads {} textures; an effect step reads at most {} textures",
                E::NAME,
                step.fragment,
                reads.len(),
                exact_game_render_core::MAX_READS
            );
            let depth_reads = reads.iter().filter(|&&t| t == "post.depth").count();
            assert!(
                depth_reads <= 1,
                "effect `{}` step `{}` reads `post.depth` more than once",
                E::NAME,
                step.fragment
            );
            if depth_reads == 1 {
                any_depth_read = true;
                assert!(
                    E::DEPTH,
                    "effect `{}` step `{}` reads `post.depth` without setting `DEPTH = true`",
                    E::NAME,
                    step.fragment
                );
                assert!(
                    !step.filtered,
                    "effect `{}` step `{}` sets `filtered: true` while reading `post.depth`; use `filtered: false` and `textureLoad`",
                    E::NAME,
                    step.fragment
                );
            }
        }
    }
    if E::DEPTH {
        assert!(
            any_depth_read,
            "effect `{}` declares `DEPTH = true` with steps, so at least one step must read `post.depth`",
            E::NAME
        );
    }
}

impl EffectSteps {
    pub(super) const fn minimum_output_level(&self) -> Option<u8> {
        let mut result = None;
        let mut i = 0;
        while i < self.steps.len() {
            let step = &self.steps[i];
            if step.target.is_none() {
                result = Some(match result {
                    Some(level) if level < step.level => level,
                    _ => step.level,
                });
            }
            i += 1;
        }
        result
    }
}

impl RegisteredSteps {
    pub(super) fn new(declaration: &'static EffectSteps, minimum_output_level: u8) -> Self {
        Self {
            declaration,
            minimum_output_level,
            pipelines: Vec::new(),
        }
    }

    fn register(
        &mut self,
        name: &'static str,
        depth: bool,
        drop_single_depth: bool,
        r: &mut Registrar<'_>,
        table: &mut StepPipelines,
    ) -> [PipelineId; 6] {
        let d = self.declaration;
        self.pipelines.clear();
        self.pipelines.reserve_exact(d.steps.len());
        for step in d.steps {
            self.pipelines
                .push(variants(r, table, name, depth, d.vertex, step));
        }
        let single_reads: [&[&str]; 3] = if depth && !drop_single_depth {
            [
                &["post.scene", "post.depth"],
                &["post.a", "post.depth"],
                &["post.b", "post.depth"],
            ]
        } else {
            [&["post.scene"], &["post.a"], &["post.b"]]
        };
        variants(
            r,
            table,
            name,
            depth,
            d.vertex,
            &EffectStep {
                fragment: d.single,
                reads: single_reads,
                target: None,
                level: 0,
                filtered: false,
                blend: Blend::Opaque,
            },
        )
    }
}

fn variants(
    r: &mut Registrar<'_>,
    table: &mut StepPipelines,
    name: &'static str,
    depth: bool,
    vertex: &'static str,
    step: &EffectStep,
) -> [PipelineId; 6] {
    const COLOR_BINDINGS: [u32; 4] = [0, 2, 3, 4];
    let mut variants = [None; 6];
    for n in 0..6 {
        let reads = step.reads[n / 2];
        let scratch = step.target.is_some();
        let prior = (0..n).find(|k| step.reads[k / 2] == reads && (scratch || k % 2 == n % 2));
        if let Some(k) = prior {
            variants[n] = variants[k];
            continue;
        }
        assert!(
            reads.len() <= exact_game_render_core::MAX_READS,
            "an effect step reads at most four textures"
        );
        let mut p = Pipeline::new(Role::Color, vertex, &[VertexFormat::Float32])
            .fragment(step.fragment)
            .depth_write(false)
            .blend(step.blend);
        let mut color_slots = COLOR_BINDINGS.into_iter();
        let mut has_depth = false;
        for &texture in reads {
            if texture == "post.depth" {
                assert!(
                    depth,
                    "effect `{name}` reads post.depth without DEPTH = true"
                );
                assert!(
                    !has_depth,
                    "effect `{name}` binds post.depth more than once in one step"
                );
                has_depth = true;
                p = p.samples(1, texture, Sampled::Depth);
            } else {
                let binding = color_slots
                    .next()
                    .expect("an effect step reads at most four colour textures");
                p = p.samples(binding, texture, Sampled::Color);
            }
        }
        if scratch || n % 2 == 1 {
            p = p.linear();
        }
        let id = r.pipeline(p.lazy());
        if step.filtered || scratch {
            table.insert(
                id,
                StepPipeline {
                    color_only: scratch,
                    filter_binding: step.filtered.then_some(6),
                },
            );
        }
        variants[n] = Some(id);
    }
    variants.map(Option::unwrap)
}

pub(super) fn register(
    entries: &mut [Entry],
    #[cfg(not(exact_baked_shaders))] source: &mut String,
    drop_single_depth: bool,
    r: &mut Registrar<'_>,
    table: &mut StepPipelines,
) {
    for entry in entries {
        if let Some(steps) = &mut entry.steps {
            #[cfg(not(exact_baked_shaders))]
            source.push_str(entry.snippet.source());
            entry.pipelines =
                Some(steps.register(entry.name, entry.depth, drop_single_depth, r, table));
        }
    }
}

pub(super) fn expand(
    state: &ViewState,
    entries: &[Entry],
    size: [u32; 2],
    passes: &mut Vec<ScheduledPass>,
) {
    let old = std::mem::take(passes);
    passes.reserve(old.len());
    for pass in old {
        let steps = pass
            .effect_ordinal()
            .and_then(|order| entries[state.active[order as usize].entry].steps.as_ref());
        let Some(steps) = steps.filter(|s| fits(size, s.minimum_output_level)) else {
            passes.push(pass);
            continue;
        };
        let source = SOURCES.iter().position(|s| pass.reads.contains(s)).unwrap();
        let variant = 2 * source + usize::from(matches!(pass.target, PassTarget::Linear(..)));
        for (step, ids) in steps.declaration.steps.iter().zip(&steps.pipelines) {
            if !fits(size, step.level) {
                continue;
            }
            let mut draw = pass.reads(step.reads[source]).step(ids[variant]);
            if let Some((name, shift)) = step.target {
                draw = draw
                    .target(PassTarget::Linear(name, size.map(|n| n >> shift)))
                    .color_only();
            }
            passes.push(draw);
        }
    }
}

fn fits(size: [u32; 2], level: u8) -> bool {
    size[0]
        .min(size[1])
        .checked_shr(u32::from(level))
        .unwrap_or(0)
        != 0
}
