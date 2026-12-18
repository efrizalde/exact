//! Compare the answers a later boundary revalidation reads, across arenas.
//! A standing sizing question can outlive the run that asked it. Replay that
//! actual question on the fresh tree, including its original constraint space.
use crate::incremental::{finished, parent_summary_eq, ObservedEntry};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;

impl LayoutJob {
    /// The accepted fragment and its run, and whether the solver saved its children.
    /// A different saved fragment with the same serial completed a resumed layout.
    /// Public for tests.
    pub fn accepted_child_layout(&self, node: NodeKey) -> Option<(FragmentId, u64, bool)> {
        let obs = self.state.caches.observation(&node)?;
        let fragment = obs.accepted()?;
        let saved = self
            .state
            .bookmarks
            .get(&node)
            .is_some_and(|b| b.fragment == fragment && b.serial == obs.run_serial);
        Some((fragment, obs.run_serial, saved))
    }

    /// How many of the questions `node`'s parent asked it `fresh` answers alike for
    /// `other`, or the one that differs. Public for tests.
    pub fn compare_observations(
        &self,
        node: NodeKey,
        fresh: &mut Self,
        other: NodeKey,
    ) -> Result<usize, String> {
        finished!(fresh, "compare_observations", "turn");
        let Some(obs) = self.state.caches.observation(&node) else {
            return Ok(0);
        };
        if obs.parent().is_none()
            || obs.ineligible
            || !self.asked_by_accepted_layout(node, obs, false)
        {
            return Ok(0);
        }
        for answer in obs.questions.iter() {
            let solver = answer.solver();
            let question = match answer {
                ObservedEntry::Box(CacheKind::Measure, _, space, _) => {
                    QuestionKind::Measure(self.arena().space(*space))
                }
                ObservedEntry::Box(CacheKind::Layout, _, space, _) => {
                    QuestionKind::Layout(self.arena().space(*space))
                }
                ObservedEntry::Intrinsic(_, a) => QuestionKind::Intrinsic(IntrinsicInput {
                    epoch: fresh.tree().epoch(other),
                    ..a.input()
                }),
            };
            let actual = {
                let slices = LayoutCheckpoints::default();
                let mut counts = RevalidationResult::default();
                let mut task = core::pin::pin!(fresh.run_isolated(
                    other,
                    solver,
                    question,
                    &slices,
                    &mut counts
                ));
                loop {
                    if let core::task::Poll::Ready(answer) =
                        slices.poll(task.as_mut(), &mut Budget::new(4096))
                    {
                        break answer.map_err(|e| format!("fresh sizing refusal {e:?}"))?;
                    }
                }
            };
            let equal = match (actual, answer) {
                (FrameAnswer::Layout(id), ObservedEntry::Box(_, _, _, fragment)) => {
                    let equal = parent_summary_eq(
                        self.tree().style(node),
                        &self.arena().get(*fragment),
                        &fresh.arena().get(id),
                    );
                    fresh.arena().release(id);
                    equal
                }
                (FrameAnswer::Intrinsic(sizes), ObservedEntry::Intrinsic(_, a)) => sizes == a.sizes,
                _ => false,
            };
            if !equal {
                return Err(format!(
                    "{solver:?} {answer:?} differs from fresh {actual:?}"
                ));
            }
        }
        Ok(obs.questions.len())
    }
}
