//! Revalidate the dirty boundaries against their accepted questions.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

impl LayoutJob {
    /// Incrementally revalidate all dirty nodes against `roots`.
    /// Stops at the lowest relayout boundary whose parent-observable outputs did not change,
    /// and only walks the changed subtrees to build diff receipts.
    pub fn txn_revalidate_roots<'a>(
        &'a mut self,
        roots: &'a [(NodeKey, ConstraintSpace, Solver)],
        slices: &'a LayoutCheckpoints,
    ) -> core::pin::Pin<
        Box<dyn core::future::Future<Output = Result<RevalidationResult, LayoutRefusal>> + 'a>,
    > {
        Box::pin(async move {
            finished!(self, "txn_revalidate_roots", "turn");
            self.state.txn.validating = true;
            let result = self.validate(roots, slices).await;
            self.state.txn.validating = false;
            result
        })
    }

    async fn validate(
        &mut self,
        roots: &[(NodeKey, ConstraintSpace, Solver)],
        slices: &LayoutCheckpoints,
    ) -> Result<RevalidationResult, LayoutRefusal> {
        // The boxes of the layouts the turn's edits retired, 256 a charge at most.
        while !self.state.txn.retiring.is_empty() {
            slices.charge().await;
            for _ in 0..8 {
                self.retire_one(true);
            }
        }
        let mut out = RevalidationResult {
            retired: core::mem::take(&mut self.state.txn.retired),
            ..Default::default()
        };
        // Check if any root is newly added or changed its ConstraintSpace/Solver.
        for &(r, ref space, solver) in roots {
            slices.charge().await;
            if !self.tree.contains(r) {
                continue;
            }
            let deps = self.tree.deps(r);
            let hints = self.tree.hints(r);
            let mut root_space = space.clone();
            root_space.layout_root = true;
            let space_id = self.state.arena.intern_space_for(&root_space, deps, hints);
            let changed = match self.state.accepted_roots.get(&r) {
                None => true,
                Some(&(old_space, old_solver, _)) => old_space != space_id || old_solver != solver,
            };
            self.state.arena.release_space(space_id);
            if changed {
                self.state.txn.mark_dirty(r);
            }
        }
        if self.state.txn.dirty.is_empty() {
            return Ok(out);
        }
        self.ensure_txn_turn();
        let mut heap = core::mem::take(&mut self.state.txn.scratch_heap);
        let mut marks = HeldMarks {
            arena: self.state.arena.clone(),
            queued: core::mem::take(&mut self.state.txn.scratch_queued),
            solved_roots: core::mem::take(&mut self.state.txn.scratch_solved),
        };
        heap.clear();
        // The queue takes its room once, a place for each edited box, so a box queued
        // moves none before it.
        heap.reserve(self.state.txn.dirty.len());
        // The edited boxes are read from the last: the queue orders them by depth and
        // box, whatever order they enter it in.
        while let Some(node) = self.state.txn.dirty.pop() {
            if self.state.txn.dirty.len() % 32 == 0 {
                slices.charge().await;
            }
            if !self.tree.contains(node) {
                continue;
            }
            // A newly mounted child has no accepted question to revalidate.
            // Its dirty parent will ask for the first answer in source order.
            if self.state.txn.inserted(node)
                && self.tree.epoch(node) == self.tree.turn()
                && self.state.caches.observation(&node).is_none()
                && self.tree.parent(node).is_some_and(|p| {
                    self.state.txn.dirty_set.contains(&p) && self.tree.epoch(p) == self.tree.turn()
                })
                && !roots.iter().any(|(r, ..)| *r == node)
            {
                continue;
            }
            if marks.queued.insert(node) {
                let depth = self.depth_of(node, slices).await;
                heap.push((depth, node));
            }
        }
        self.state.txn.dirty_set.reclaim(&self.state.arena);
        let result: Result<(), LayoutRefusal> = async {
            let mut questions = Vec::new();
            let mut spare = Vec::new();
            while let Some((_, node)) = heap.pop() {
                slices.charge().await;
                if !self.tree.contains(node) {
                    continue;
                }
                // If this node is a root:
                if let Some((_, space, solver)) = roots.iter().find(|(k, ..)| *k == node) {
                    if !marks.solved_roots.insert(node) {
                        continue;
                    }
                    self.touch_local_with_undo(node);
                    let old_root = self.state.accepted_roots.get(&node).map(|&(_, _, f)| f);
                    let mut root_space = space.clone();
                    root_space.layout_root = true;
                    let solver = *solver;
                    let new_frag = match self
                        .run_isolated(
                            node,
                            solver,
                            QuestionKind::Layout(root_space.clone()),
                            slices,
                            &mut out,
                        )
                        .await?
                    {
                        FrameAnswer::Layout(id) => id,
                        FrameAnswer::Intrinsic(_) => unreachable!(),
                    };
                    let _held = HeldFragment(self.state.arena.clone(), new_frag);
                    out.nodes_revalidated += 1;
                    out.full_roots += 1;
                    let (receipt, mut consumed) = ReceiptDiffJob::diff_with_patches(
                        &self.state.arena,
                        old_root,
                        new_frag,
                        &self.state.patched_live,
                        &self.state.patched_above,
                        slices,
                    )
                    .await;
                    consumed.push(node);
                    self.consume_patched_live(consumed, slices).await;
                    let space_id = self.state.arena.intern_space_for(
                        &root_space,
                        self.tree.deps(node),
                        self.tree.hints(node),
                    );
                    self.save_accepted_root_for_txn(node);
                    self.state.arena.retain(new_frag);
                    if let Some((old_s, _, old_f)) = self
                        .state
                        .accepted_roots
                        .insert(node, (space_id, solver, new_frag))
                    {
                        self.state.arena.release_space(old_s);
                        self.state.arena.release(old_f);
                    }
                    if roots.len() == 1 {
                        self.save_legacy_accepted_for_txn();
                        self.state.arena.retain(new_frag);
                        if let Some(old) = self.state.accepted.replace(new_frag) {
                            self.state.arena.release(old);
                        }
                    }
                    self.record_observation(
                        None,
                        node,
                        solver,
                        CacheInput::Box(CacheKind::Layout, space_id, self.tree.epoch(node)),
                        FrameAnswer::Layout(new_frag),
                        (self.state.last_root_run_serial != 0)
                            .then_some(self.state.last_root_run_serial),
                    );
                    out.receive(heap.len(), (node, true, receipt));
                    continue;
                }

                // Non-root node: check if we can revalidate in isolation at this boundary.
                let isolated = self.state.caches.observation(&node).and_then(|obs| {
                    let parent = obs.parent?;
                    let refused = obs.ineligible
                        || obs.questions.is_empty()
                        || !self.tree.contains(parent)
                        || self.tree.style(node).display == Display::None
                        || marks.queued.contains(&parent)
                        // A flex parent may consume sizing keywords that are
                        // invalid when this child is asked as a root.
                        || self.tree.has_unread_keywords(node);
                    (!refused).then_some(parent)
                });
                let parent = match isolated {
                    Some(parent) if self.isolates(node, slices).await => {
                        let obs = self.state.caches.observation(&node);
                        questions.clone_from(&obs.expect("read above").questions);
                        Some(parent)
                    }
                    _ => None,
                };

                let Some(parent) = parent else {
                    let parent = self
                        .state
                        .caches
                        .observation(&node)
                        .and_then(|o| o.parent)
                        .or_else(|| self.tree.parent(node));
                    self.touch_local_with_undo(node);
                    if let Some(p) = parent.filter(|&p| self.tree.contains(p)) {
                        self.child_changed(node);
                        self.touch_local_with_undo(p);
                        if marks.queued.insert(p) {
                            let depth = self.depth_of(p, slices).await;
                            heap.push((depth, p));
                        }
                    }
                    continue;
                };

                // Try isolated revalidation of every question `parent` observed from `node`.
                self.touch_local_with_undo(node);
                out.nodes_revalidated += 1;
                let node_epoch = self.tree.epoch(node);
                let mut all_equal = true;
                let mut updated = HeldAnswers {
                    arena: self.state.arena.clone(),
                    answers: core::mem::take(&mut spare),
                };
                updated.answers.reserve_exact(questions.len());
                let mut layout_diff: Option<(FragmentId, FragmentId)> = None;
                let mut layout_run_serial: u64 = 0;
                for &(solver, ref ans) in &questions {
                    let qkind = match *ans {
                        ObservedAnswer::Layout { space, .. } => {
                            QuestionKind::Layout(self.state.arena.space(space))
                        }
                        ObservedAnswer::Measure { space, .. } => {
                            QuestionKind::Measure(self.state.arena.space(space))
                        }
                        ObservedAnswer::Intrinsic(ref old) => {
                            let mut input = old.input;
                            input.epoch = node_epoch;
                            QuestionKind::Intrinsic(input)
                        }
                    };
                    let new_ans = self
                        .run_isolated(node, solver, qkind, slices, &mut out)
                        .await?;
                    let style = self.tree.style(node);
                    match (ans, new_ans) {
                        (
                            ObservedAnswer::Layout {
                                space,
                                fragment: old_frag,
                            }
                            | ObservedAnswer::Measure {
                                space,
                                fragment: old_frag,
                            },
                            FrameAnswer::Layout(new_frag),
                        ) => {
                            let layout = matches!(ans, ObservedAnswer::Layout { .. });
                            let equal = self.state.arena.with_pair(*old_frag, new_frag, |a, b| {
                                parent_summary_eq(style, a, b)
                            });
                            let serial = self.state.last_root_run_serial;
                            if !equal {
                                if layout && serial != 0 && !self.tree.children(node).is_empty() {
                                    self.state.txn.isolated.insert(node, (new_frag, serial));
                                }
                                self.state.arena.release(new_frag);
                                all_equal = false;
                                break;
                            }
                            self.state.arena.retain_space(*space);
                            let next = if layout {
                                layout_diff = Some((*old_frag, new_frag));
                                layout_run_serial = serial;
                                ObservedAnswer::Layout {
                                    space: *space,
                                    fragment: new_frag,
                                }
                            } else {
                                ObservedAnswer::Measure {
                                    space: *space,
                                    fragment: new_frag,
                                }
                            };
                            updated.answers.push((solver, next));
                        }
                        (ObservedAnswer::Intrinsic(old), FrameAnswer::Intrinsic(new_sizes)) => {
                            if new_sizes != old.sizes {
                                all_equal = false;
                                break;
                            }
                            let mut input = old.input;
                            input.epoch = node_epoch;
                            updated.answers.push((
                                solver,
                                ObservedAnswer::Intrinsic(alloc::rc::Rc::new(IntrinsicAnswer {
                                    input,
                                    sizes: new_sizes,
                                })),
                            ));
                        }
                        (_, FrameAnswer::Layout(id)) => {
                            self.state.arena.release(id);
                            all_equal = false;
                            break;
                        }
                        _ => {
                            all_equal = false;
                            break;
                        }
                    }
                }

                if all_equal {
                    // Boundary holds! Nothing outside `node` can move or resize.
                    out.short_circuits += 1;
                    let has_patched_inside = self.state.patched_above.contains_key(&node);
                    if let Some((old_frag, new_frag)) = layout_diff {
                        // A measured leaf can change its text without changing
                        // any geometry. It still accepts its new fragment below.
                        let unchanged = !has_patched_inside
                            && (old_frag == new_frag
                                || self.tree.has_measured_leaf(node)
                                    && !self.state.patched_live.contains_key(&node)
                                    && self.state.arena.with_pair(old_frag, new_frag, |a, b| {
                                        a.node == b.node
                                            && a.index == b.index
                                            && a.scroll.is_none()
                                            && b.scroll.is_none()
                                            && a.children.is_empty()
                                            && b.children.is_empty()
                                            && Geometry::from(a) == Geometry::from(b)
                                    }));
                        if !unchanged {
                            let (receipt, consumed) = ReceiptDiffJob::diff_with_patches(
                                &self.state.arena,
                                Some(old_frag),
                                new_frag,
                                &self.state.patched_live,
                                &self.state.patched_above,
                                slices,
                            )
                            .await;
                            let emitted = !receipt.ops.is_empty();
                            // An equal leaf still owns its current answer. Only a
                            // difference from the published subtree needs a substitute
                            // in the next receipt comparison.
                            let keep = emitted
                                || !consumed.is_empty()
                                || self.state.patched_live.contains_key(&node)
                                || !self.tree.has_measured_leaf(node);
                            if emitted {
                                out.receive(heap.len(), (node, false, receipt));
                            }
                            self.consume_patched_live(consumed, slices).await;
                            if keep {
                                self.record_patched_live(node, new_frag, Some(parent), slices)
                                    .await;
                            }
                        }
                    }
                    self.save_observed_for_txn(node);
                    let obs = self.state.caches.observation_mut(&node).unwrap();
                    let standing = obs.standing;
                    obs.clear_questions(&self.state.arena);
                    // The old list owns no answers after clear_questions.
                    spare = core::mem::replace(
                        &mut obs.questions,
                        core::mem::take(&mut updated.answers),
                    );
                    obs.standing = standing;
                    if layout_run_serial != 0 {
                        obs.run_serial = layout_run_serial;
                    }
                    if let Some((_, new_frag)) = layout_diff {
                        self.state.arena.retain(new_frag);
                        if let Some(old) = obs.accepted.replace(new_frag) {
                            self.state.arena.release(old);
                        }
                    }
                    self.mark_patched_ancestors(node, Some(parent), slices)
                        .await;
                } else {
                    self.child_changed(node);
                    self.touch_local_with_undo(parent);
                    if marks.queued.insert(parent) {
                        let depth = self.depth_of(parent, slices).await;
                        heap.push((depth, parent));
                    }
                }
            }
            Ok(())
        }
        .await;
        heap.clear();
        marks.reclaim();
        self.state.txn.scratch_heap = heap;
        self.state.txn.scratch_queued = core::mem::take(&mut marks.queued);
        self.state.txn.scratch_solved = core::mem::take(&mut marks.solved_roots);
        self.state.txn.flushed_since_turn = true;
        self.retire_isolated();
        result?;
        Ok(out)
    }
}

/// Revalidation owns these marks while it can suspend. Returning or dropping the
/// future leaves their large chunks for the arena to release in parts.
struct HeldMarks {
    arena: FragmentArena,
    queued: NodeMarks,
    solved_roots: NodeMarks,
}

impl HeldMarks {
    fn reclaim(&mut self) {
        self.queued.reclaim(&self.arena);
        self.solved_roots.reclaim(&self.arena);
    }
}

impl Drop for HeldMarks {
    fn drop(&mut self) {
        self.reclaim();
    }
}

struct HeldFragment(FragmentArena, FragmentId);
impl Drop for HeldFragment {
    fn drop(&mut self) {
        self.0.release(self.1);
    }
}

/// An observation admits at most six questions. A refusal or an abandoned
/// poll returns each answer that has not yet been installed in the job.
struct HeldAnswers {
    arena: FragmentArena,
    answers: Vec<(Solver, ObservedAnswer)>,
}
impl Drop for HeldAnswers {
    fn drop(&mut self) {
        for (_, answer) in self.answers.drain(..) {
            answer.release(&self.arena);
        }
    }
}
