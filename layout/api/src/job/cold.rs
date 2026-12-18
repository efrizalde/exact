//! Session-scoped cold inline dispatch across registered solvers.
use super::*;

impl LayoutCheckpoints {
    /// Drive a checkpointed operation synchronously to completion without per-unit
    /// yields, spending up to `budget.remaining` in one pass. Callers that need
    /// bounded-turn preemption must use [`Self::poll`].
    pub fn run_to_completion<F: core::future::Future + ?Sized>(
        &self,
        mut task: core::pin::Pin<&mut F>,
        budget: &mut Budget,
    ) -> F::Output {
        self.0.set(*budget);
        let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
        loop {
            match task.as_mut().poll(&mut cx) {
                core::task::Poll::Ready(out) => {
                    *budget = self.0.get();
                    return out;
                }
                core::task::Poll::Pending => {
                    let cur = self.0.get();
                    assert!(cur.remaining > 0, "checkpointed operation exhausted budget");
                }
            }
        }
    }
}

impl SolverRegistry {
    /// Supply a configured factory that is inactive whenever `active()` returns `false`,
    /// preserving built-in pooling and cold-inline fast paths while no overrides exist.
    pub fn with_guarded_configured_factory(
        mut self,
        active: impl Fn() -> bool + 'static,
        factory: impl Fn(&Question) -> Option<Result<Box<dyn SolverFrame>, LayoutRefusal>> + 'static,
    ) -> Self {
        self.configured = Some(Box::new(factory));
        self.configured_active = Some(Box::new(active));
        self
    }
}

/// One child answer observed by a parent during a synchronous cold-inline run under `TX`.
/// Holds no arena refcounts: every referenced fragment is retained inside the returned root tree.
#[derive(Clone, Copy)]
pub struct ColdObs {
    pub parent: NodeKey,
    pub parent_solver: Solver,
    pub parent_run: u64,
    pub child: NodeKey,
    pub child_solver: Solver,
    /// `Some(serial)` when `child` was solved fresh inside this cold-inline pass (store
    /// in `NodeCache` and assign `obs.run_serial`); `None` when reused verbatim from `prev`/cache.
    pub child_run: Option<u64>,
    pub fragment: FragmentId,
    pub space: SpaceId,
    /// True if the parent depended on child content beyond `Layout(space)`.
    pub ineligible: bool,
    /// True if the parent also measured this child with an unconstrained block axis
    /// (`fixed[1] = None`, `available[1] = MaxContent`, `ignore_own_size[1] = true`)
    /// and observed the same fragment summary.
    pub measure_unconstrained_block: bool,
    /// Intrinsic widths used to size the child along the main axis of a row
    /// or the cross axis of a column.
    pub intrinsic_sizes: Option<MinMaxSizes>,
}

#[derive(Default)]
pub(crate) struct ColdObsSink {
    pub(crate) records: Vec<ColdObs>,
    pub(crate) bookmarks: Vec<(NodeKey, FragmentId, u64)>,
    pub(crate) pass_serial: u64,
    pub(crate) last_serial: u64,
    pub(crate) drained_questions: u32,
    #[cfg(debug_assertions)]
    pub(crate) drained_leaf_questions: u32,
}

impl ColdObsSink {
    #[inline]
    pub(crate) fn reset(&mut self, pass_serial: u64) {
        self.records.clear();
        self.bookmarks.clear();
        self.pass_serial = pass_serial;
        self.last_serial = 0;
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.records.clear();
        self.bookmarks.clear();
        self.last_serial = 0;
    }

    #[inline]
    pub(crate) fn take_counts(&mut self) -> (u32, u32) {
        let q = core::mem::take(&mut self.drained_questions);
        #[cfg(debug_assertions)]
        let leaf = core::mem::take(&mut self.drained_leaf_questions);
        #[cfg(not(debug_assertions))]
        let leaf = 0;
        (q, leaf)
    }
}

/// Mutable session context for synchronous cold inline fast paths.
/// Uses the job's existing `SolverRegistry` and `Work::frame_pool`, so unused
/// solvers link no code (P9).
pub struct ColdContext<'a> {
    pub leaf_memos: &'a mut Pages<LeafMemo>,
    pub prev: Option<FragmentId>,
    cold_declined: &'a mut NodeMarks,
    transient_decline: bool,
    pool: &'a mut [Vec<Box<dyn SolverFrame>>; 3],
    builtin: &'a mut [u8; 3],
    registry: &'a SolverRegistry,
    caches: Option<&'a Pages<NodeCache>>,
    patched_live: Option<&'a Pages<(FragmentId, Vec<NodeKey>)>>,
    any_patched: bool,
    bookmarks: Option<&'a crate::incremental::Bookmarks>,
    obs: Option<&'a mut ColdObsSink>,
}

impl<'a> ColdContext<'a> {
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        leaf_memos: &'a mut Pages<LeafMemo>,
        prev: Option<FragmentId>,
        cold_declined: &'a mut NodeMarks,
        pool: &'a mut [Vec<Box<dyn SolverFrame>>; 3],
        builtin: &'a mut [u8; 3],
        registry: &'a SolverRegistry,
        caches: Option<&'a Pages<NodeCache>>,
        patched_live: Option<&'a Pages<(FragmentId, Vec<NodeKey>)>>,
        any_patched: bool,
        bookmarks: Option<&'a crate::incremental::Bookmarks>,
        obs: Option<&'a mut ColdObsSink>,
    ) -> Self {
        Self {
            leaf_memos,
            prev,
            cold_declined,
            transient_decline: false,
            pool,
            builtin,
            registry,
            caches,
            patched_live,
            any_patched,
            bookmarks,
            obs,
        }
    }

    /// Exact `(first, end)` dirty child index range recorded by `TX` bookmarks for
    /// `node` against `prev`, or `None` when no matching bookmark exists.
    #[inline]
    pub fn bookmark_dirty(&self, node: NodeKey, prev: FragmentId) -> Option<(usize, usize)> {
        let mark = self.bookmarks?.get(&node)?;
        (mark.fragment == prev).then(|| mark.dirty_range())
    }

    /// Child indices in `node` whose fragments were patched in place (short-circuited
    /// with unchanged outer geometry) since `prev` was accepted.
    #[inline]
    pub fn bookmark_overlays(
        &self,
        node: NodeKey,
        prev: FragmentId,
    ) -> Option<&alloc::collections::BTreeSet<usize>> {
        let mark = self.bookmarks?.get(&node)?;
        (mark.fragment == prev).then_some(&mark.overlays)
    }

    /// Latest accepted/patched fragment for an overlay child `node` (not retained).
    #[inline]
    pub fn patched_fragment(&self, node: NodeKey) -> Option<FragmentId> {
        self.patched_live
            .and_then(|p| p.get(&node).map(|v| v.0))
            .or_else(|| self.caches?.observation(&node).and_then(|o| o.accepted()))
    }

    /// True iff `node` is a held patched boundary or has a held patched descendant whose
    /// `prev` fragment must not be reused verbatim.
    #[inline]
    pub fn has_patched(&self, node: NodeKey) -> bool {
        if !self.any_patched {
            return false;
        }
        self.patched_live.is_some_and(|p| p.contains_key(&node))
            || self.caches.is_some_and(|c| {
                c.observation(&node)
                    .is_some_and(|o| o.has_patched_descendant)
            })
    }

    /// True iff this cold-inline pass must record `TX` observations for incremental revalidation.
    #[inline]
    pub fn recording_obs(&self) -> bool {
        self.obs.is_some()
    }

    /// Snapshot current `(records, bookmarks)` lengths for rollback on cold decline.
    #[inline]
    pub fn obs_mark(&self) -> (usize, usize) {
        self.obs
            .as_deref()
            .map_or((0, 0), |s| (s.records.len(), s.bookmarks.len()))
    }

    /// Roll back recorded cold observations to `mark` after a solver declines.
    #[inline]
    pub fn truncate_obs(&mut self, mark: (usize, usize)) {
        if let Some(s) = self.obs.as_deref_mut() {
            s.records.truncate(mark.0);
            s.bookmarks.truncate(mark.1);
        }
    }

    /// Allocate a fresh nonzero `run_serial` for a container or leaf solved during `TX`.
    #[inline]
    pub fn alloc_serial(&mut self) -> u64 {
        let Some(s) = self.obs.as_deref_mut() else {
            return 0;
        };
        s.pass_serial = s.pass_serial.wrapping_add(1).max(1);
        s.pass_serial
    }

    /// Publish the `run_serial` assigned to the container that just completed.
    #[inline]
    pub fn set_last_serial(&mut self, serial: u64) {
        if let Some(s) = self.obs.as_deref_mut() {
            s.last_serial = serial;
        }
    }

    /// Read the `run_serial` published by the child container that just completed.
    #[inline]
    pub fn last_serial(&self) -> u64 {
        self.obs.as_deref().map_or(0, |s| s.last_serial)
    }

    /// Record one child answer observed during a `TX` cold-inline pass.
    #[inline]
    pub fn record_obs(&mut self, obs: ColdObs) {
        if let Some(s) = self.obs.as_deref_mut() {
            s.records.push(obs);
        }
    }

    /// Keep a block bookmark for `node` when this `TX` cold-inline pass completes.
    #[inline]
    pub fn record_bookmark(&mut self, node: NodeKey, fragment: FragmentId, serial: u64) {
        if let Some(s) = self.obs.as_deref_mut() {
            if serial != 0 {
                s.bookmarks.push((node, fragment, serial));
            }
        }
    }

    /// Previous accepted `run_serial` for `node` (nonzero if previously laid out under `TX`).
    #[inline]
    pub fn prev_serial(&self, node: NodeKey) -> Option<u64> {
        self.caches?
            .observation(&node)
            .map(|o| o.run_serial)
            .filter(|&s| s != 0)
    }

    /// Look up an already-cached `Layout` fragment for `node` at `(space, epoch)`,
    /// returning a retained `FragmentId` on hit (e.g. a boundary already revalidated in `TX`).
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn lookup_cached(
        &self,
        arena: &FragmentArena,
        node: NodeKey,
        solver: Solver,
        space: &ConstraintSpace,
        deps: &SubtreeDeps,
        hints: SubtreeHints,
        epoch: Epoch,
    ) -> Option<FragmentId> {
        let cache = self.caches?.get(&node)?;
        let norm = space.normalize_for(deps, hints);
        let hash = crate::space::fast_hash(&norm);
        let space_id = arena.lookup_space_hashed(&norm, hash)?;
        let (frag_id, _) = cache.lookup(solver, CacheKind::Layout, (space_id, epoch))?;
        arena.retain(frag_id);
        Some(frag_id)
    }

    /// True if `node` already dynamically declined cold-inline during this layout run.
    #[inline]
    pub fn is_declined(&self, node: NodeKey) -> bool {
        self.cold_declined.contains(&node)
    }

    /// Record that `node` dynamically declined cold-inline during this layout run.
    #[inline]
    pub fn mark_declined(&mut self, node: NodeKey) {
        self.cold_declined.insert(node);
    }

    /// Signal that the current cold decline was transient (budget or recursion depth),
    /// so the caller should not mark this node declined for the rest of the run.
    #[inline]
    pub fn mark_transient_decline(&mut self) {
        self.transient_decline = true;
    }

    #[inline]
    pub fn take_transient_decline(&mut self) -> bool {
        core::mem::replace(&mut self.transient_decline, false)
    }

    /// True iff `solver` is registered with a built-in frame that permits
    /// synchronous inline child evaluation (never true for custom, reference,
    /// configured, or unlinked solvers).
    #[inline]
    pub fn has_builtin(&mut self, solver: Solver) -> bool {
        if !self.registry.is_default() {
            return false;
        }
        let Some(slot) = Work::pool_slot(solver) else {
            return false;
        };
        let state = self.builtin[slot];
        if state != 0 {
            return state == 2;
        }
        self.probe_builtin(solver, slot)
    }

    #[cold]
    #[inline(never)]
    fn probe_builtin(&mut self, solver: Solver, slot: usize) -> bool {
        if let Some(f) = self.pool[slot].last() {
            let ok = f.allows_cold_inline_dispatch();
            self.builtin[slot] = if ok { 2 } else { 1 };
            return ok;
        }
        let q = Question {
            solver,
            node: NodeKey::default(),
            kind: QuestionKind::Layout(ConstraintSpace::default()),
        };
        let ok = match self.registry.frame_non_leaf(&q) {
            Ok(mut f) => {
                let allowed = f.allows_cold_inline_dispatch();
                if allowed && self.pool[slot].len() < MAX_POOLED_FRAMES && f.prepare_for_pool() {
                    self.pool[slot].push(f);
                }
                allowed
            }
            Err(_) => false,
        };
        self.builtin[slot] = if ok { 2 } else { 1 };
        ok
    }

    /// True iff default measured leaves are registered with no configured
    /// per-job override.
    #[inline]
    pub fn has_builtin_leaf(&self) -> bool {
        self.registry.is_default() && self.registry.has_leaf_factory()
    }

    /// Ask `solver` to answer `kind` synchronously via its cold inline fast path,
    /// optionally reusing clean children from `prev`.
    /// Returns `None` when the solver declines or is not registered.
    #[inline]
    pub fn try_answer(
        &mut self,
        solver: Solver,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        prev: Option<FragmentId>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        if ctx.provisional.is_some()
            || !self.has_builtin(solver)
            || self.cold_declined.contains(&ctx.node)
        {
            return None;
        }
        let slot = Work::pool_slot(solver)?;
        let frame = match self.pool[slot].pop() {
            Some(f) => f,
            None => {
                let q = Question {
                    solver,
                    node: ctx.node,
                    kind: kind.clone(),
                };
                let mut f = self.registry.frame_non_leaf(&q).ok()?;
                if !f.allows_cold_inline_dispatch() || !f.prepare_for_pool() {
                    return None;
                }
                f
            }
        };
        let saved_prev = core::mem::replace(&mut self.prev, prev);
        let saved_transient = core::mem::replace(&mut self.transient_decline, false);
        let obs_mark = self.obs_mark();
        let res = frame.try_answer_cold_inline(kind, ctx, self, budget);
        let transient = core::mem::replace(&mut self.transient_decline, saved_transient);
        self.prev = saved_prev;
        if !matches!(res, Some(Ok(_))) {
            self.truncate_obs(obs_mark);
        }
        if res.is_none() && !transient && can_memo_decline(kind) {
            self.cold_declined.insert(ctx.node);
        }
        if self.pool[slot].len() < MAX_POOLED_FRAMES {
            self.pool[slot].push(frame);
        }
        res
    }
}

#[inline]
fn can_memo_decline(kind: &QuestionKind) -> bool {
    matches!(
        kind,
        QuestionKind::Layout(sp) | QuestionKind::Measure(sp)
            if sp.available[0] != Available::MinContent
                && sp.available[1] != Available::MinContent
    )
}

pub(crate) enum InlineOutcome {
    Answered(Result<FrameAnswer, LayoutRefusal>),
    Fallback(Option<Box<dyn SolverFrame>>),
}

impl<T: LayoutTree> LayoutJob<T> {
    #[inline]
    pub(crate) fn has_builtin_solver(&self, work: &mut Work, solver: Solver) -> bool {
        if !self.registry.is_default() {
            return false;
        }
        let Some(slot) = Work::pool_slot(solver) else {
            return false;
        };
        let state = work.builtin_solvers[slot];
        if state != 0 {
            return state == 2;
        }
        let mut dummy = Pages::default();
        let mut dummy_marks = NodeMarks::default();
        let mut cold = ColdContext::new(
            &mut dummy,
            None,
            &mut dummy_marks,
            &mut work.frame_pool,
            &mut work.builtin_solvers,
            &self.registry,
            None,
            None,
            false,
            None,
            None,
        );
        cold.has_builtin(solver)
    }

    #[inline(never)]
    pub(crate) fn drain_cold_observations(&mut self, work: &mut Work, kind: CacheKind) -> u64 {
        let serial = work.cold_obs.last_serial;
        if serial == 0 {
            return if kind == CacheKind::Layout {
                self.state.pass_serial = self.state.pass_serial.wrapping_add(1).max(1);
                self.state.pass_serial
            } else {
                0
            };
        }
        self.state.pass_serial = work.cold_obs.pass_serial;
        work.cold_obs.last_serial = 0;
        let mut records = core::mem::take(&mut work.cold_obs.records);
        let mut drained_q = 0u32;
        #[cfg(debug_assertions)]
        let mut drained_leaf = 0u32;
        for rec in records.drain(..) {
            drained_q = drained_q.saturating_add(1);
            #[cfg(debug_assertions)]
            if self.tree.has_measured_leaf(rec.child) {
                drained_leaf = drained_leaf.saturating_add(1);
            }
            if rec.child_run.is_some() {
                self.state
                    .caches
                    .cache_for(&self.state.arena, rec.child)
                    .store(rec.child_solver, CacheKind::Layout, rec.fragment);
            }
            let parent_epoch = self.tree.epoch(rec.parent);
            let child_epoch = self.tree.epoch(rec.child);
            let caller = Some((rec.parent, rec.parent_solver, parent_epoch, rec.parent_run));
            if let Some(sizes) = rec.intrinsic_sizes {
                let space = self.state.arena.space(rec.space);
                let mut inp = IntrinsicInput {
                    writing: self.tree.style(rec.child).writing,
                    env: space.env,
                    percent_basis: space.percent_basis,
                    epoch: child_epoch,
                    ..Default::default()
                };
                inp = inp.normalize_for(
                    rec.child_solver,
                    self.tree.deps(rec.child),
                    self.tree.hints(rec.child),
                    self.tree.style(rec.child),
                    self.tree.has_measured_leaf(rec.child),
                );
                self.record_observation_inner(
                    caller,
                    rec.child,
                    rec.child_solver,
                    CacheInput::Intrinsic(inp),
                    FrameAnswer::Intrinsic(sizes),
                    None,
                    rec.ineligible,
                );
            }
            if rec.measure_unconstrained_block {
                let mut msp = self.state.arena.space(rec.space);
                msp.fixed[1] = None;
                msp.available[1] = Available::MaxContent;
                msp.ignore_own_size[1] = true;
                let ms_id = self.state.arena.intern_space_for(
                    &msp,
                    self.tree.deps(rec.child),
                    self.tree.hints(rec.child),
                );
                self.record_observation_inner(
                    caller,
                    rec.child,
                    rec.child_solver,
                    CacheInput::Box(CacheKind::Measure, ms_id, child_epoch),
                    FrameAnswer::Layout(rec.fragment),
                    None,
                    rec.ineligible,
                );
                self.state.arena.release_space(ms_id);
            }
            self.record_observation_inner(
                caller,
                rec.child,
                rec.child_solver,
                CacheInput::Box(CacheKind::Layout, rec.space, child_epoch),
                FrameAnswer::Layout(rec.fragment),
                rec.child_run,
                rec.ineligible,
            );
        }
        work.cold_obs.records = records;
        work.cold_obs.drained_questions = work.cold_obs.drained_questions.saturating_add(drained_q);
        #[cfg(debug_assertions)]
        {
            work.cold_obs.drained_leaf_questions = work
                .cold_obs
                .drained_leaf_questions
                .saturating_add(drained_leaf);
        }
        let mut bookmarks = core::mem::take(&mut work.cold_obs.bookmarks);
        for (bnode, bfrag, bserial) in bookmarks.drain(..) {
            self.state
                .bookmarks
                .keep(&self.state.arena, bnode, bfrag, bserial);
        }
        work.cold_obs.bookmarks = bookmarks;
        serial
    }

    #[inline]
    pub(crate) fn try_ask_inline(
        &mut self,
        work: &mut Work,
        q: &Question,
        input: CacheInput,
        budget: &mut Budget,
    ) -> Result<InlineOutcome, LayoutRefusal> {
        let Some(slot) = Work::pool_slot(q.solver) else {
            return Ok(InlineOutcome::Fallback(None));
        };
        let key = match input {
            CacheInput::Box(_, s, e) => Some((s, e)),
            _ => None,
        };
        let bookmark_matches = match input {
            CacheInput::Box(CacheKind::Layout, space, _) => self
                .state
                .bookmarks
                .get(&q.node)
                .is_some_and(|b| self.state.arena.with(b.fragment, |f| f.key.0) == space),
            _ => false,
        };
        let record_tx_cold = work.record_observations
            && matches!(input, CacheInput::Box(CacheKind::Layout, ..))
            && budget.remaining > 1
            && (!bookmark_matches
                || (q.solver == Solver::Grid && self.tree.style(q.node).display.is_grid_lanes()))
            && !self.state.patched_live.contains_key(&q.node);
        let prev_for_node = if record_tx_cold {
            self.state
                .caches
                .observation(&q.node)
                .and_then(|o| o.accepted())
        } else if work.dirty_prev.is_empty() {
            None
        } else {
            work.dirty_prev
                .iter()
                .find(|(n, _)| *n == q.node)
                .map(|(_, id)| *id)
        };
        let allow_cold =
            (!work.record_observations || record_tx_cold) && !work.cold_declined.contains(&q.node);
        let ctx = StepContext {
            prior: None,
            tree: &self.tree,
            arena: &self.state.arena,
            node: q.node,
            key,
            child: None,
            child_proof: None,
            provisional: None,
            shaping: &[],
            inline_cache: None,
        };
        let any_patched = self.state.any_patched_descendant || !self.state.patched_live.is_empty();
        if let Some(frame) = work.frame_pool[slot].pop() {
            let allow_cold = allow_cold && frame.allows_cold_inline_dispatch();
            if record_tx_cold && allow_cold {
                work.cold_obs.reset(self.state.pass_serial);
            } else {
                work.cold_obs.clear();
            }
            let mut cold = ColdContext::new(
                &mut self.state.leaf_memos,
                prev_for_node,
                &mut work.cold_declined,
                &mut work.frame_pool,
                &mut work.builtin_solvers,
                &self.registry,
                (!self.state.caches.is_empty()).then_some(&self.state.caches),
                Some(&self.state.patched_live),
                any_patched,
                (!self.state.bookmarks.is_empty()).then_some(&self.state.bookmarks),
                (record_tx_cold && allow_cold).then_some(&mut work.cold_obs),
            );
            let mut used_cold = false;
            let inline_res = frame.try_answer_inline(&q.kind, &ctx, budget).or_else(|| {
                if !allow_cold {
                    return None;
                }
                let res = frame.try_answer_cold_inline(&q.kind, &ctx, &mut cold, budget);
                let transient = cold.take_transient_decline();
                match &res {
                    Some(Ok(_)) => used_cold = true,
                    None if !transient && can_memo_decline(&q.kind) => cold.mark_declined(q.node),
                    _ => {}
                }
                res
            });
            drop(cold);
            work.frame_pool[slot].push(frame);
            if used_cold {
                work.used_cold = true;
            } else {
                work.cold_obs.clear();
            }
            return Ok(match inline_res {
                Some(res) => InlineOutcome::Answered(res),
                None => InlineOutcome::Fallback(None),
            });
        }
        let frame = self.registry.frame_non_leaf(q)?;
        let allow_cold = allow_cold && frame.allows_cold_inline_dispatch();
        if record_tx_cold && allow_cold {
            work.cold_obs.reset(self.state.pass_serial);
        } else {
            work.cold_obs.clear();
        }
        let mut cold = ColdContext::new(
            &mut self.state.leaf_memos,
            prev_for_node,
            &mut work.cold_declined,
            &mut work.frame_pool,
            &mut work.builtin_solvers,
            &self.registry,
            (!self.state.caches.is_empty()).then_some(&self.state.caches),
            Some(&self.state.patched_live),
            any_patched,
            (!self.state.bookmarks.is_empty()).then_some(&self.state.bookmarks),
            (record_tx_cold && allow_cold).then_some(&mut work.cold_obs),
        );
        let mut used_cold = false;
        let inline_res = frame.try_answer_inline(&q.kind, &ctx, budget).or_else(|| {
            if !allow_cold {
                return None;
            }
            let res = frame.try_answer_cold_inline(&q.kind, &ctx, &mut cold, budget);
            let transient = cold.take_transient_decline();
            match &res {
                Some(Ok(_)) => used_cold = true,
                None if !transient && can_memo_decline(&q.kind) => cold.mark_declined(q.node),
                _ => {}
            }
            res
        });
        drop(cold);
        if let Some(res) = inline_res {
            if used_cold {
                work.used_cold = true;
            } else {
                work.cold_obs.clear();
            }
            work.recycle_frame(q.solver, frame);
            Ok(InlineOutcome::Answered(res))
        } else {
            work.cold_obs.clear();
            Ok(InlineOutcome::Fallback(Some(frame)))
        }
    }

    #[cold]
    #[inline(never)]
    fn seed_caches_along_dirty_path(
        &mut self,
        root_frag: FragmentId,
        seed_caches: bool,
        dirty_prev: &mut Vec<(NodeKey, FragmentId)>,
    ) {
        let mut stack = Vec::with_capacity(8);
        let mut children = Vec::new();
        stack.push(root_frag);
        while let Some(fid) = stack.pop() {
            children.clear();
            self.state.arena.with(fid, |f| {
                children.extend(f.children.iter().map(|c| c.fragment));
            });
            for &cid in &children {
                let (cnode, cspace, cepoch, cprov, has_children) =
                    self.state.arena.with(cid, |f| {
                        (
                            f.node,
                            f.key.0,
                            f.key.1,
                            f.provisional,
                            !f.children.is_empty(),
                        )
                    });
                if !self.tree.contains(cnode) || cprov.is_some() || cspace == SpaceId::default() {
                    continue;
                }
                if self.tree.epoch(cnode) != cepoch {
                    if has_children {
                        if dirty_prev.len() < 64 {
                            dirty_prev.push((cnode, cid));
                        }
                        stack.push(cid);
                    }
                    continue;
                }
                if !seed_caches {
                    continue;
                }
                let cs = self.tree.style(cnode);
                if cs.position == Position::Sticky || cs.establishes_columns() {
                    continue;
                }
                let solver = match cs.display {
                    Display::Flex | Display::InlineFlex => Solver::Flex,
                    Display::Grid
                    | Display::InlineGrid
                    | Display::GridLanes
                    | Display::InlineGridLanes => Solver::Grid,
                    Display::Block => Solver::Block,
                    _ => continue,
                };
                let cache = self.state.caches.cache_for(&self.state.arena, cnode);
                if cache
                    .lookup(solver, CacheKind::Layout, (cspace, cepoch))
                    .is_none()
                {
                    cache.store(solver, CacheKind::Layout, cid);
                }
            }
        }
    }

    #[inline]
    pub(crate) fn tx_root_cold_ok(&self, work: &Work, q: &Question, input: CacheInput) -> bool {
        !work.record_observations
            || (q.solver == Solver::Grid
                && matches!(
                    input,
                    CacheInput::Box(CacheKind::Layout | CacheKind::Measure, ..)
                )
                && !self.state.patched_live.contains_key(&q.node)
                && (self.state.bookmarks.get(&q.node).is_none()
                    || self.tree.style(q.node).display.is_grid_lanes()))
    }

    #[inline(never)]
    pub(crate) fn try_root_cold(
        &mut self,
        w: &mut Work,
        kind: QuestionKind,
        budget: &mut Budget,
    ) -> Option<Result<(), LayoutRefusal>> {
        if !self.registry.is_default() || budget.remaining <= 1 {
            return None;
        }
        let top = w.stack.pop()?;
        let is_tx_grid_box = w.record_observations
            && top.solver_id == Solver::Grid
            && matches!(
                top.input,
                CacheInput::Box(CacheKind::Layout | CacheKind::Measure, ..)
            )
            && !self.state.patched_live.contains_key(&top.node);
        let record_tx_cold =
            is_tx_grid_box && matches!(top.input, CacheInput::Box(CacheKind::Layout, ..));
        if (w.record_observations && !is_tx_grid_box)
            || top.provisional.is_some()
            || !top.solver.allows_cold_inline_dispatch()
        {
            w.stack.push(top);
            return None;
        }
        let key = match top.input {
            CacheInput::Box(_, s, e) => Some((s, e)),
            _ => None,
        };
        let prev_root = if is_tx_grid_box {
            self.state
                .caches
                .observation(&top.node)
                .and_then(|o| o.accepted())
        } else if !self.state.txn.active && !self.state.any_patched_descendant {
            self.state
                .accepted
                .filter(|&p| self.state.arena.with(p, |f| f.node == top.node))
        } else {
            None
        };
        if record_tx_cold {
            w.cold_obs.reset(self.state.pass_serial);
        } else {
            w.cold_obs.clear();
        }
        let any_patched = self.state.any_patched_descendant || !self.state.patched_live.is_empty();
        let ctx = StepContext {
            prior: None,
            tree: &self.tree,
            arena: &self.state.arena,
            node: top.node,
            key,
            child: None,
            child_proof: None,
            provisional: top.provisional,
            shaping: &[],
            inline_cache: None,
        };
        let mut cold = ColdContext::new(
            &mut self.state.leaf_memos,
            prev_root,
            &mut w.cold_declined,
            &mut w.frame_pool,
            &mut w.builtin_solvers,
            &self.registry,
            (!self.state.caches.is_empty()).then_some(&self.state.caches),
            is_tx_grid_box.then_some(&self.state.patched_live),
            is_tx_grid_box && any_patched,
            (is_tx_grid_box && !self.state.bookmarks.is_empty()).then_some(&self.state.bookmarks),
            record_tx_cold.then_some(&mut w.cold_obs),
        );
        let res = top
            .solver
            .try_answer_cold_inline(&kind, &ctx, &mut cold, budget);
        match res {
            Some(Ok(answer)) => {
                w.used_cold = true;
                w.recycle_frame(top.solver_id, top.solver);
                self.finish_inline_answer(
                    w,
                    top.caller,
                    top.node,
                    top.solver_id,
                    top.input,
                    answer,
                );
                Some(Ok(()))
            }
            Some(Err(e)) => {
                w.cold_obs.clear();
                if let CacheInput::Box(_, id, _) = top.input {
                    self.state.arena.release_space(id);
                }
                Some(Err(e))
            }
            None => {
                w.cold_obs.clear();
                if budget.remaining > 1 {
                    w.cold_declined.insert(top.node);
                }
                if !is_tx_grid_box {
                    if let Some(prev) = prev_root {
                        let (prev_space, prev_epoch) =
                            self.state.arena.with(prev, |f| (f.key.0, f.key.1));
                        if key.is_some_and(|(s, e)| s == prev_space && e != prev_epoch) {
                            w.warm_same_space = true;
                            let seed_caches = self.state.last_layout_used_cold;
                            self.seed_caches_along_dirty_path(prev, seed_caches, &mut w.dirty_prev);
                            if seed_caches {
                                self.state.last_layout_used_cold = false;
                            }
                        }
                    }
                }
                w.stack.push(top);
                None
            }
        }
    }
}
