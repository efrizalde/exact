//! A session runs one stack of solver frames between mutation turns.
use crate::incremental::finished;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;
mod cold;
mod shaping;
use crate::no_std_collections::HashMap;
use alloc::{
    collections::{BTreeMap, LinkedList, VecDeque},
    rc::Rc,
};
use cold::InlineOutcome;
pub use cold::{ColdContext, ColdObs};
use core::cell::RefCell;
pub(crate) use shaping::ShapeStore;

/// The current allowance of a suspended layout operation. Only its caller refills it.
#[derive(Default)]
pub struct LayoutCheckpoints(core::cell::Cell<Budget>);

impl LayoutCheckpoints {
    /// One poll of a suspended operation: one charge of `budget` at most, whatever the
    /// budget, so the run between two returns is one bounded part and a caller with
    /// more to spend polls again (LLP 1186 §3.1).
    pub fn poll<F: core::future::Future + ?Sized>(
        &self,
        task: core::pin::Pin<&mut F>,
        budget: &mut Budget,
    ) -> core::task::Poll<F::Output> {
        let withheld = budget.remaining.saturating_sub(1);
        budget.remaining -= withheld;
        self.0.set(*budget);
        let result = task.poll(&mut core::task::Context::from_waker(
            core::task::Waker::noop(),
        ));
        *budget = self.0.get();
        budget.remaining += withheld;
        result
    }

    pub async fn charge(&self) {
        self.advance(|budget| budget.charge(1).then_some(())).await
    }

    pub(crate) async fn advance<T>(&self, mut step: impl FnMut(&mut Budget) -> Option<T>) -> T {
        core::future::poll_fn(|_| {
            let mut budget = self.0.get();
            if budget.remaining == 0 {
                return core::task::Poll::Pending;
            }
            let result = step(&mut budget);
            self.0.set(budget);
            result.map_or(core::task::Poll::Pending, core::task::Poll::Ready)
        })
        .await
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Budget {
    pub remaining: u32,
    pub spent: u32,
    #[cfg(debug_assertions)]
    pub flex_paths: Option<FlexPathCounts>,
    #[cfg(debug_assertions)]
    pub layout_work: LayoutWork,
}
impl Budget {
    pub fn new(units: u32) -> Self {
        Self {
            remaining: units,
            spent: 0,
            #[cfg(debug_assertions)]
            flex_paths: None,
            #[cfg(debug_assertions)]
            layout_work: LayoutWork::default(),
        }
    }
    pub fn charge(&mut self, units: u32) -> bool {
        if units > self.remaining {
            return false;
        }
        self.remaining -= units;
        self.spent = self.spent.saturating_add(units);
        true
    }
}
#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlexPathCounts {
    pub node: NodeKey,
    pub stack: u32,
    pub general: u32,
}
/// Actual solver visits in a development layout budget.
#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutWork {
    pub line_boxes: u32,
    pub inline_pieces: u32,
    pub grid_ratio_items: u32,
    pub grid_limit_tracks: u32,
    pub flex_items: u32,
    pub flex_baseline_items: u32,
    pub child_questions: u32,
    pub cyclic_leaf_maxima: u32,
    pub cyclic_leaf_preferred: u32,
    pub aligned_block_records: u32,
    pub scroll_rectangles: u32,
    pub exclusion_visits: u32,
    pub column_answers: u32,
    pub column_placements: u32,
    pub column_overflow_tracks: u32,
    pub column_static_probes: u32,
    pub column_static_anchors: u32,
    pub column_position_probes: u32,
    pub column_position_pieces: u32,
    /// Pieces of columns taken back from the container's column record.
    pub column_retained: u32,
    /// Siblings a block frame reads to keep positioned boxes in an inline
    /// run, and atomics of each line that holds one.
    pub positioned_place_reads: u32,
}
#[derive(Debug)]
pub struct AcceptedLayout {
    pub root: FragmentId,
    pub receipt: LayoutReceipt,
}
#[derive(Debug)]
pub enum Poll {
    Yielded,
    NeedsShaping(ShapeBatch),
    Done(AcceptedLayout),
    Refused(LayoutRefusal),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuestionKind {
    Layout(ConstraintSpace),
    Measure(ConstraintSpace),
    Intrinsic(IntrinsicInput),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameAnswer {
    Layout(FragmentId),
    Intrinsic(MinMaxSizes),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutRefusal {
    UnlinkedSolver(&'static str),
    UnsupportedSpace,
    UnsupportedFragmentation(&'static str),
    Busy,
    UnknownNode,
    UnsupportedWritingMode,
    MisplacedFlexItemKeywords,
    GridTrackLimit { maximum: usize },
    InvalidLength(UnitDiagnostic),
    Leaf(LeafFailure),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Solver {
    Block,
    Flex,
    Grid,
    Table,
    Sticky,
    Columns,
    Shapes,
    Balance,
}
#[derive(Clone, Debug)]
pub struct Question {
    pub solver: Solver,
    pub node: NodeKey,
    pub kind: QuestionKind,
}
pub type SolverFactory = fn(NodeKey, &QuestionKind) -> Result<Box<dyn SolverFrame>, LayoutRefusal>;
type LeafFrameFactory = fn(&QuestionKind, Option<Rc<dyn MeasureLeaf>>) -> Box<dyn SolverFrame>;
type LeafInlineAnswer = fn(
    &QuestionKind,
    Option<&dyn MeasureLeaf>,
    &StepContext<'_>,
    Epoch,
    &mut Pages<LeafMemo>,
    &mut Budget,
) -> Result<FrameAnswer, LayoutRefusal>;
struct LeafFactory {
    frame: LeafFrameFactory,
    answer: LeafInlineAnswer,
    apply_offer: fn(&dyn LayoutTree, NodeKey, &mut ConstraintSpace) -> Result<(), LayoutRefusal>,
}
type ConfiguredFactory = dyn Fn(&Question) -> Option<Result<Box<dyn SolverFrame>, LayoutRefusal>>;
pub struct SolverRegistry {
    pub block: SolverFactory,
    pub flex: SolverFactory,
    pub grid: SolverFactory,
    pub table: SolverFactory,
    pub sticky: SolverFactory,
    pub columns: SolverFactory,
    pub shapes: SolverFactory,
    pub balance: SolverFactory,
    configured: Option<Box<ConfiguredFactory>>,
    configured_active: Option<Box<dyn Fn() -> bool>>,
    leaf: Option<&'static LeafFactory>,
}
impl SolverRegistry {
    #[inline]
    pub(crate) fn is_default(&self) -> bool {
        self.configured.is_none() || self.configured_active.as_ref().is_some_and(|a| !a())
    }
    #[inline]
    pub(crate) fn has_leaf_factory(&self) -> bool {
        self.leaf.is_some()
    }
    pub fn new(block: SolverFactory) -> Self {
        Self {
            block,
            flex: |_, _| Err(LayoutRefusal::UnlinkedSolver("flex")),
            grid: |_, _| Err(LayoutRefusal::UnlinkedSolver("grid")),
            table: |_, _| Err(LayoutRefusal::UnlinkedSolver("table")),
            sticky: |_, _| Err(LayoutRefusal::UnlinkedSolver("sticky")),
            columns: |_, _| Err(LayoutRefusal::UnlinkedSolver("columns")),
            shapes: |_, _| Err(LayoutRefusal::UnlinkedSolver("shapes")),
            balance: |_, _| Err(LayoutRefusal::UnlinkedSolver("balance")),
            configured: None,
            configured_active: None,
            leaf: None,
        }
    }
    /// Supply per-job options and services for the questions that need them.
    pub fn with_configured_factory(
        mut self,
        factory: impl Fn(&Question) -> Option<Result<Box<dyn SolverFrame>, LayoutRefusal>> + 'static,
    ) -> Self {
        self.configured = Some(Box::new(factory));
        self
    }

    pub fn register_measured_leaves(&mut self) {
        self.leaf = Some(&LeafFactory {
            frame: crate::leaf::frame,
            answer: crate::leaf::answer_inline,
            apply_offer: crate::leaf::apply_block_offer,
        });
    }

    fn configured_frame(
        &self,
        q: &Question,
    ) -> Option<Result<Box<dyn SolverFrame>, LayoutRefusal>> {
        self.configured.as_ref().and_then(|factory| factory(q))
    }

    fn frame_non_leaf(&self, q: &Question) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
        self.configured_frame(q)
            .unwrap_or_else(|| self.factory(q.solver)(q.node, &q.kind))
    }

    /// Public for tests.
    pub fn factory(&self, solver: Solver) -> SolverFactory {
        match solver {
            Solver::Block => self.block,
            Solver::Flex => self.flex,
            Solver::Grid => self.grid,
            Solver::Table => self.table,
            Solver::Sticky => self.sticky,
            Solver::Columns => self.columns,
            Solver::Shapes => self.shapes,
            Solver::Balance => self.balance,
        }
    }
}
impl From<UnitDiagnostic> for LayoutRefusal {
    fn from(error: UnitDiagnostic) -> Self {
        Self::InvalidLength(error)
    }
}
impl From<UnitDiagnostic> for FrameStep {
    fn from(error: UnitDiagnostic) -> Self {
        Self::Refuse(LayoutRefusal::InvalidLength(error))
    }
}
pub trait SolverFrame {
    /// Keep a finished layout only when each direct child's offer is independent.
    fn finished_children(&self, _: CompletedChildren<'_>) {}
    /// Prepare a run from that layout under the same constraint space.
    fn resume(&mut self, _: &SavedChildren<'_>) -> bool {
        false
    }
    /// Release arena references and trim oversized scratch buffers before entering
    /// the current layout's reusable frame pool.
    fn prepare_for_pool(&mut self) -> bool {
        false
    }
    /// Reinitialize a pooled frame for a new node and question, reusing its heap
    /// allocation and scratch vectors.
    fn recycle(&mut self, _node: NodeKey, _kind: &QuestionKind) -> bool {
        false
    }
    /// Answers a simple empty box inline without popping or resetting the pooled frame.
    fn try_answer_inline(
        &self,
        _kind: &QuestionKind,
        _ctx: &StepContext<'_>,
        _budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        None
    }
    /// True only for built-in solvers whose box semantics match synchronous
    /// inline child evaluation; custom and reference frames return `false`.
    fn allows_cold_inline_dispatch(&self) -> bool {
        false
    }
    /// Synchronous fast-path for simple containers when per-child
    /// incremental observations are not being recorded.
    fn try_answer_cold_inline(
        &self,
        _kind: &QuestionKind,
        _ctx: &StepContext<'_>,
        _cold: &mut ColdContext<'_>,
        _budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        None
    }
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeFailure {
    Unavailable,
    SessionClosed,
    InvalidReply,
}
pub type ShapeResult = Result<Rc<ShapedRun>, ShapeFailure>;
pub struct StepContext<'a> {
    pub prior: Option<ChildAnswers<'a>>,
    pub tree: &'a dyn LayoutTree,
    pub arena: &'a FragmentArena,
    pub node: NodeKey,
    pub key: Option<(SpaceId, Epoch)>,
    /// Borrowed until the frame asks its next question or returns.
    pub child: Option<Result<FrameAnswer, LayoutRefusal>>,
    pub child_proof: Option<HeightProof>,
    pub provisional: Option<EstimateRevision>,
    /// Batch order, including any previously cached runs.
    pub shaping: &'a [ShapeResult],
    pub inline_cache: Option<&'a InlineCacheSlot>,
}
pub enum FrameStep {
    Continue,
    Ask(Question),
    Shape(Vec<(NodeKey, ShapeInput)>),
    /// A layout answer transfers one arena reference to the runner.
    Finish(FrameAnswer),
    Refuse(LayoutRefusal),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stale;
#[derive(Clone, Copy)]
pub(crate) enum CacheInput {
    Box(CacheKind, SpaceId, Epoch),
    Intrinsic(IntrinsicInput),
}
pub(crate) struct ActiveFrame {
    pub(crate) poolable: bool,
    pub(crate) solver_id: Solver,
    pub(crate) node: NodeKey,
    pub(crate) caller: Option<(NodeKey, Solver, Epoch, u64)>,
    pub(crate) run_serial: u64,
    pub(crate) input: CacheInput,
    pub(crate) solver: Box<dyn SolverFrame>,
    pub(crate) shaping: Vec<ShapeResult>,
    pub(crate) provisional: Option<EstimateRevision>,
}
type Answer = Result<FrameAnswer, LayoutRefusal>;
type PendingShapes = BTreeMap<ShapeTicket, (usize, ShapeInput)>;
pub(crate) struct Posting {
    inputs: alloc::vec::IntoIter<(NodeKey, ShapeInput)>,
    batch: ShapeBatch,
    tickets: PendingShapes,
    shared_text: Option<(ShapeParagraph, ShapeParagraph)>,
    /// One comparison, kept whole from its first poll to its last: the input whose
    /// paragraph is being compared, the cached text of its hash it is compared with,
    /// and the bytes found equal so far, a part of the text a poll. The cached text is
    /// held here and not looked up again, since a reply to a cancelled batch may evict
    /// it from the cache between two polls.
    held: Option<(NodeKey, ShapeInput, ShapeParagraph, usize)>,
    /// A paragraph found to differ from the cached text of its hash.
    distinct: Option<ShapeParagraph>,
}

type RetiredWork = Rc<RefCell<LinkedList<Box<Work>>>>;

const MAX_POOLED_FRAMES: usize = 4;

#[derive(Default)]
pub(crate) struct Work {
    pub(crate) release: Option<RetiredWork>,
    pub(crate) stack: Vec<ActiveFrame>,
    pub(crate) frame_pool: [Vec<Box<dyn SolverFrame>>; 3],
    pub(crate) answer: Option<Answer>,
    pub(crate) answer_proof: Option<HeightProof>,
    pub(crate) pending_ask: Option<Question>,
    pub(crate) root_cold: Option<QuestionKind>,
    pub(crate) diff: Option<Box<ReceiptDiffJob>>,
    pub(crate) root: Option<FragmentId>,
    pub(crate) preserve_layout_root: bool,
    pub(crate) record_observations: bool,
    pub(crate) warm_same_space: bool,
    pub(crate) used_cold: bool,
    pub(crate) builtin_solvers: [u8; 3],
    pub(crate) dirty_prev: Vec<(NodeKey, FragmentId)>,
    /// Nodes whose cold-inline path declined dynamically during this layout run.
    pub(crate) cold_declined: NodeMarks,
    pub(crate) cold_obs: cold::ColdObsSink,
    /// What the box of the frame on top saved, while it is read: that frame waits. Only
    /// a solver that resumes knows its type.
    pub(crate) resuming: core::cell::Cell<Option<Box<dyn core::any::Any>>>,
    pub(crate) next_run: u32,
    pub(crate) posting: Option<Box<dyn shaping::ShapePost>>,
    pub(crate) requested: usize,
    pub(crate) received: usize,
    /// The batch of queued writes this layout is applying, where one call did not
    /// apply it whole.
    pub(crate) batch: Option<Box<Batch>>,
}
/// A batch of queued writes a layout in flight applies over its polls: the oldest
/// `left` of the queue, counted when the batch begins. A write that arrives meanwhile
/// is behind the batch and no part of it, so a host that keeps writing does not keep
/// the layout from what follows its batch (LLP 1186 §3.3).
pub(crate) struct Batch {
    left: usize,
    /// The root's question, for a layout started behind the batch, which asks it when
    /// the batch is applied. A layout that finished ahead of its batch has none: it is
    /// accepted then.
    root: Option<Question>,
}
impl Drop for Work {
    fn drop(&mut self) {
        // A frame factory can unwind while its parent cursor is outside the job's current slot.
        if let Some(queue) = self.release.take() {
            queue
                .borrow_mut()
                .push_back(Box::new(core::mem::take(self)));
        }
    }
}
impl Work {
    #[inline]
    pub(crate) fn pool_slot(solver: Solver) -> Option<usize> {
        match solver {
            Solver::Block => Some(0),
            Solver::Flex => Some(1),
            Solver::Grid => Some(2),
            _ => None,
        }
    }
    #[inline]
    pub(crate) fn pop_pooled_frame(
        &mut self,
        solver: Solver,
        node: NodeKey,
        kind: &QuestionKind,
    ) -> Option<Box<dyn SolverFrame>> {
        let slot = Self::pool_slot(solver)?;
        let mut frame = self.frame_pool[slot].pop()?;
        if frame.recycle(node, kind) {
            Some(frame)
        } else {
            None
        }
    }
    #[inline]
    pub(crate) fn recycle_frame(&mut self, solver: Solver, mut frame: Box<dyn SolverFrame>) {
        if let Some(slot) = Self::pool_slot(solver) {
            if self.frame_pool[slot].len() < MAX_POOLED_FRAMES && frame.prepare_for_pool() {
                self.frame_pool[slot].push(frame);
            }
        }
    }
    pub(crate) fn clear_answer(&mut self, arena: &FragmentArena) {
        self.answer_proof = None;
        if let Some(Ok(FrameAnswer::Layout(id))) = self.answer.take() {
            arena.release(id)
        }
    }
    fn retire_one(&mut self, arena: &FragmentArena) -> bool {
        self.pending_ask = None;
        if let Some(posting) = self.posting.take() {
            posting.close(arena);
        }
        if self
            .stack
            .last_mut()
            .is_some_and(|f| f.shaping.pop().is_some())
        {
            return false;
        }
        if let Some(frame) = self.stack.pop() {
            if let CacheInput::Box(_, space, _) = frame.input {
                arena.release_space(space)
            }
            return false;
        }
        if self.diff.take().is_some() {
            return false;
        }
        self.clear_answer(arena);
        if let Some(root) = self.root.take() {
            arena.release(root)
        }
        true
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "a tree can defer or refuse a write"]
pub enum WriteDisposition {
    /// The write has run: the tree holds it, and no layout is in flight.
    Applied,
    /// The write has not run. It waits, behind those queued before it: for the layout
    /// in flight to finish, for the batch that layout is applying, or, where more are
    /// queued than one call applies, for the calls that follow. `queued_writes` counts
    /// it until a call applies it.
    Queued,
    ReadOnly,
}
pub(crate) type Write<T> = Box<dyn FnOnce(&mut T)>;
/// The queued writes one call applies, and the removed boxes it forgets, at most,
/// whatever the call's budget: a queue of any length is applied a bounded part a call
/// (LLP 1186 §3.3).
const WRITES_A_CALL: usize = 64;
pub struct LayoutJob<T: LayoutTree = SimpleTree> {
    pub(crate) tree: T,
    pub(crate) registry: SolverRegistry,
    pub(crate) writes: VecDeque<Write<T>>,
    /// A batch of queued writes is part applied: its turn of the tree is begun and
    /// some of it, or of the boxes it removed, is left.
    pub(crate) applying: bool,
    pub(crate) state: JobState,
}

#[derive(Default)]
pub(crate) struct JobState {
    pub(crate) session: u64,
    pub(crate) generation: u64,
    pub(crate) serial: u64,
    pub(crate) arena: FragmentArena,
    pub(crate) caches: crate::pages::Pages<NodeCache>,
    pub(crate) leaf_memos: crate::pages::Pages<LeafMemo>,
    pub(crate) accepted_roots: Pages<(SpaceId, Solver, FragmentId)>,
    pub(crate) patched_live: crate::receipt::PatchedLive,
    /// For each node above a patched boundary, how many lie below it.
    pub(crate) patched_above: Pages<u32>,
    pub(crate) any_patched_descendant: bool,
    pub(crate) txn: crate::incremental::TxnState,
    pub(crate) bookmarks: crate::incremental::Bookmarks,
    pub(crate) pass_serial: u64,
    pub(crate) last_root_run_serial: u64,
    pub(crate) current: Option<Box<Work>>,
    pub(crate) spare_work: Option<Box<Work>>,
    pub(crate) retired: RetiredWork,
    pub(crate) reclaim_next: bool,
    pub(crate) accepted: Option<FragmentId>,
    pub(crate) last_layout_used_cold: bool,
    pub(crate) cancellations: u32,
    pub(crate) shaping: Option<Box<dyn ShapeStore>>,
    pub(crate) shaper: Option<Box<dyn Shaper>>,
    pub(crate) inline_cache: InlineCacheSlot,
}

impl<T: LayoutTree> LayoutJob<T> {
    pub(crate) fn new(
        session: u64,
        generation: u64,
        mut tree: T,
        registry: SolverRegistry,
    ) -> Self {
        if let Some(edits) = tree.mutations() {
            edits.removed_nodes();
        }
        Self {
            tree,
            registry,
            writes: VecDeque::new(),
            applying: false,
            state: JobState::new(session, generation),
        }
    }
    pub fn arena(&self) -> &FragmentArena {
        &self.state.arena
    }
    /// The tree as the writes applied so far leave it. Between two calls that apply
    /// one batch it holds the batch's oldest writes and not the rest: a prefix of the
    /// batch, a whole number of writes in the order queued, `WRITES_A_CALL` more a
    /// call. That is by design, since the job owns the tree its host reads and a
    /// write is its host's code. `queued_writes` is nonzero until the last of them is
    /// applied, no root is asked over a part-applied batch and no poll answers `Done`
    /// over one.
    pub fn tree(&self) -> &T {
        &self.tree
    }
    /// Public for tests and the corpus: no product lays out outside a turn.
    pub fn accepted_root(&self) -> Option<FragmentId> {
        self.state.accepted
    }
    /// Public for tests.
    pub fn consecutive_cancellations(&self) -> u32 {
        self.state.cancellations
    }
    /// Starts a layout of `node`. The writes queued before this call are applied first,
    /// one batch, `WRITES_A_CALL` in this call; with more queued the polls apply the
    /// rest of the batch and then ask the root, and a refusal this call would have
    /// returned is that poll's. A write that arrives while the batch is applied waits
    /// behind it and delays the root by nothing.
    /// Public for tests and the corpus: no product lays out outside a turn.
    pub fn start(
        &mut self,
        node: NodeKey,
        space: ConstraintSpace,
        solver: Solver,
    ) -> Result<(), LayoutRefusal> {
        finished!(self, "start", "batch of writes", "layout");
        if self.state.current.is_some() {
            return Err(LayoutRefusal::Busy);
        }
        let mut left = self.writes.len();
        let applied = self.apply_writes(&mut left);
        self.state.serial = self
            .state
            .serial
            .checked_add(1)
            .expect("job counter exhausted");
        let mut work = self.state.work();
        let root = Question {
            solver,
            node,
            kind: QuestionKind::Layout(space),
        };
        if applied {
            self.ask(&mut work, root, None)?;
        } else {
            let root = Some(root);
            work.batch = Some(Box::new(Batch { left, root }));
        }
        self.state.current = Some(work);
        Ok(())
    }
    /// The epoch `node` is asked at. A boundary that held below `node` left every
    /// answer cached for it, at any space, holding what the boundary replaced: the first
    /// question after that retires them all by advancing the node's own epoch.
    #[inline]
    fn retire_patched(&mut self, node: NodeKey) -> Epoch {
        if !self.state.any_patched_descendant {
            return self.tree.epoch(node);
        }
        self.retire_patched_slow(node)
    }

    #[inline(never)]
    fn retire_patched_slow(&mut self, node: NodeKey) -> Epoch {
        let patched = self.state.caches.observation(&node);
        if patched.is_some_and(|o| o.has_patched_descendant) {
            self.save_observed_for_txn(node);
            self.state
                .caches
                .observation_mut(&node)
                .unwrap()
                .has_patched_descendant = false;
            let old_epoch = self.tree.epoch(node);
            let edits = self.tree.mutations().expect("patched trees accept writes");
            if old_epoch != edits.turn() {
                if self.state.txn.active {
                    let undo = crate::incremental::TxnUndo::Epoch {
                        key: node,
                        old_epoch,
                    };
                    self.state.txn.undo.push(undo);
                }
                edits.touch_local(node);
            }
        }
        self.tree.epoch(node)
    }

    #[inline(never)]
    fn finish_inline_answer(
        &mut self,
        work: &mut Work,
        caller: Option<(NodeKey, Solver, Epoch, u64)>,
        node: NodeKey,
        solver: Solver,
        input: CacheInput,
        answer: FrameAnswer,
    ) {
        if !self.state.bookmarks.is_empty() {
            self.state.bookmarks.remove(&self.state.arena, &node);
        }
        if !self.state.txn.isolated.is_empty() {
            self.state.txn.isolated.remove(&node);
        }
        match (answer, input) {
            (FrameAnswer::Layout(id), CacheInput::Box(kind, space, epoch)) => {
                let cache = self.state.caches.cache_for(&self.state.arena, node);
                let (proof, f_prov) = cache.store_finished(
                    solver,
                    kind,
                    id,
                    space,
                    epoch,
                    !self.state.txn.active && !work.record_observations,
                );
                if work.record_observations {
                    let serial = self.drain_cold_observations(work, kind);
                    if work.stack.is_empty() {
                        self.state.last_root_run_serial = serial;
                    } else {
                        self.record_observation(caller, node, solver, input, answer, Some(serial));
                    }
                }
                if let Some(parent) = work.stack.last_mut() {
                    parent.provisional = parent.provisional.max(f_prov);
                }
                work.answer = Some(Ok(answer));
                work.answer_proof = Some(proof);
            }
            (FrameAnswer::Intrinsic(s), CacheInput::Intrinsic(k)) => {
                self.state
                    .caches
                    .cache_for(&self.state.arena, node)
                    .store_intrinsic(solver, k, s);
                if work.record_observations && !work.stack.is_empty() {
                    self.record_observation(caller, node, solver, input, answer, Some(0));
                }
                work.answer = Some(Ok(answer));
            }
            _ => panic!("solver answered a different question"),
        }
    }

    #[inline(never)]
    pub(crate) fn ask(
        &mut self,
        work: &mut Work,
        mut q: Question,
        budget: Option<&mut Budget>,
    ) -> Result<(), LayoutRefusal> {
        if !self.tree.contains(q.node) {
            return Err(LayoutRefusal::UnknownNode);
        }
        if work.stack.is_empty() && self.tree.has_unread_keywords(q.node) {
            return Err(LayoutRefusal::MisplacedFlexItemKeywords);
        }
        let writing = match &q.kind {
            QuestionKind::Layout(space) | QuestionKind::Measure(space) => space.writing,
            QuestionKind::Intrinsic(input) => input.writing,
        };
        if writing.mode.is_unsupported() {
            return Err(LayoutRefusal::UnsupportedWritingMode);
        }
        self.tree.check_subtree(q.node)?;
        // A column container and the block flow it measures at the same
        // node answer different questions, including on a cache hit.
        if q.solver == Solver::Block
            && self.tree.style(q.node).establishes_columns()
            && !work
                .stack
                .last()
                .is_some_and(|caller| caller.node == q.node)
        {
            q.solver = Solver::Columns;
        }
        let caller = work
            .stack
            .last()
            .map(|f| (f.node, f.solver_id, self.tree.epoch(f.node), f.run_serial));
        let kind = if matches!(q.kind, QuestionKind::Measure(_)) {
            CacheKind::Measure
        } else {
            CacheKind::Layout
        };
        if let QuestionKind::Layout(space) | QuestionKind::Measure(space) = &mut q.kind {
            if !(work.preserve_layout_root && work.stack.is_empty()) {
                space.layout_root = work.stack.is_empty();
            }
            if let Some(leaf) = self.registry.leaf.filter(|_| self.tree.has_leaf_storage()) {
                (leaf.apply_offer)(&self.tree, q.node, space)?;
            }
        }
        let epoch = self.retire_patched(q.node);
        let input = match &mut q.kind {
            QuestionKind::Layout(space) | QuestionKind::Measure(space) => {
                let deps = self.tree.deps(q.node);
                // The grid's row sizing reads the minimum offer even without a percentage.
                let grid_reads;
                let deps =
                    if q.solver == Solver::Grid && space.available[1] == Available::MinContent {
                        grid_reads = SubtreeDeps {
                            available_block: 1,
                            ..*deps
                        };
                        &grid_reads
                    } else {
                        deps
                    };
                let norm = space.normalize_for(deps, self.tree.hints(q.node));
                let hash = crate::space::fast_hash(&norm);
                if let Some(cache) = self.state.caches.get(&q.node) {
                    if let Some(id) = self.state.arena.lookup_space_hashed(&norm, hash) {
                        let flex_measure_hit = kind == CacheKind::Measure
                            && q.solver == Solver::Flex
                            && self.has_builtin_solver(work, Solver::Flex);
                        let hit = cache.lookup(q.solver, kind, (id, epoch)).or_else(|| {
                            flex_measure_hit
                                .then(|| cache.lookup(q.solver, CacheKind::Layout, (id, epoch)))
                                .flatten()
                        });
                        if let Some((frag_id, proof)) = hit {
                            let answer = FrameAnswer::Layout(frag_id);
                            if work.record_observations && caller.is_some() {
                                self.record_observation(
                                    caller,
                                    q.node,
                                    q.solver,
                                    CacheInput::Box(kind, id, epoch),
                                    answer,
                                    None,
                                );
                            }
                            self.state.arena.retain(frag_id);
                            work.answer = Some(Ok(answer));
                            work.answer_proof = Some(proof);
                            return Ok(());
                        }
                        self.state.arena.retain_space(id);
                        *space = norm;
                        CacheInput::Box(kind, id, epoch)
                    } else {
                        let id = self.state.arena.intern_space_hashed(norm, hash);
                        *space = norm;
                        CacheInput::Box(kind, id, epoch)
                    }
                } else {
                    let id = self.state.arena.intern_space_hashed(norm, hash);
                    *space = norm;
                    CacheInput::Box(kind, id, epoch)
                }
            }
            QuestionKind::Intrinsic(i) => {
                i.epoch = epoch;
                *i = i.normalize_for(
                    q.solver,
                    self.tree.deps(q.node),
                    self.tree.hints(q.node),
                    self.tree.style(q.node),
                    self.tree.has_measured_leaf(q.node),
                );
                if let Some(sizes) = self
                    .state
                    .caches
                    .get(&q.node)
                    .and_then(|cache| cache.intrinsic(q.solver, *i))
                {
                    let answer = FrameAnswer::Intrinsic(sizes);
                    if work.record_observations && caller.is_some() {
                        self.record_observation(
                            caller,
                            q.node,
                            q.solver,
                            CacheInput::Intrinsic(*i),
                            answer,
                            None,
                        );
                    }
                    work.answer = Some(Ok(answer));
                    return Ok(());
                }
                CacheInput::Intrinsic(*i)
            }
        };
        let leaf_source = if self.tree.has_leaf_storage()
            && matches!(q.solver, Solver::Block | Solver::Flex | Solver::Grid)
        {
            self.tree.leaf_source(q.node)
        } else {
            None
        };
        if let Some(source) = leaf_source {
            let Some(leaf) = self.registry.leaf else {
                if let CacheInput::Box(_, id, _) = input {
                    self.state.arena.release_space(id);
                }
                return Err(LayoutRefusal::UnlinkedSolver("measured leaf"));
            };
            if let Some(budget) = budget.filter(|b| b.remaining > 0) {
                budget.charge(1);
                let key = match input {
                    CacheInput::Box(_, s, e) => Some((s, e)),
                    _ => None,
                };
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
                let res = (leaf.answer)(
                    &q.kind,
                    source.map(Rc::as_ref),
                    &ctx,
                    epoch,
                    &mut self.state.leaf_memos,
                    budget,
                );
                match res {
                    Ok(answer) => {
                        self.finish_inline_answer(work, caller, q.node, q.solver, input, answer);
                        return Ok(());
                    }
                    Err(e) => {
                        if let CacheInput::Box(_, id, _) = input {
                            self.state.arena.release_space(id);
                        }
                        return Err(e);
                    }
                }
            }
            let solver = (leaf.frame)(&q.kind, source.cloned());
            work.stack.push(ActiveFrame {
                poolable: false,
                solver_id: q.solver,
                node: q.node,
                caller,
                run_serial: 0,
                input,
                solver,
                shaping: Vec::new(),
                provisional: None,
            });
            self.state.enter(&self.tree, work);
            return Ok(());
        }
        let mut prebuilt_frame = None;
        let save_root_cold = budget.is_none()
            && work.stack.is_empty()
            && self.registry.is_default()
            && self.tx_root_cold_ok(work, &q, input)
            && Work::pool_slot(q.solver).is_some();
        if self.registry.is_default() {
            if let Some(budget) = budget.filter(|b| {
                b.remaining > 0
                    && (!work.record_observations
                        || self.state.bookmarks.get(&q.node).is_none()
                        || (q.solver == Solver::Grid
                            && self.tree.style(q.node).display.is_grid_lanes()))
            }) {
                match self.try_ask_inline(work, &q, input, budget) {
                    Ok(InlineOutcome::Answered(Ok(answer))) => {
                        self.finish_inline_answer(work, caller, q.node, q.solver, input, answer);
                        return Ok(());
                    }
                    Ok(InlineOutcome::Answered(Err(e))) | Err(e) => {
                        if let CacheInput::Box(_, id, _) = input {
                            self.state.arena.release_space(id);
                        }
                        return Err(e);
                    }
                    Ok(InlineOutcome::Fallback(frame)) => {
                        prebuilt_frame = frame;
                    }
                }
            }
        }
        let (frame, poolable) = if let Some(solver) = prebuilt_frame {
            (Ok(solver), true)
        } else if let Some(answer) = self.registry.configured_frame(&q) {
            (answer, false)
        } else {
            let solver = work
                .pop_pooled_frame(q.solver, q.node, &q.kind)
                .map_or_else(|| self.registry.factory(q.solver)(q.node, &q.kind), Ok);
            (solver, true)
        };
        match frame {
            Ok(solver) => {
                if save_root_cold {
                    work.root_cold = Some(q.kind);
                }
                work.stack.push(ActiveFrame {
                    poolable,
                    solver_id: q.solver,
                    node: q.node,
                    caller,
                    run_serial: 0,
                    input,
                    solver,
                    shaping: Vec::new(),
                    provisional: None,
                });
                self.state.enter(&self.tree, work);
                Ok(())
            }
            Err(e) => {
                if let CacheInput::Box(_, id, _) = input {
                    self.state.arena.release_space(id)
                }
                Err(e)
            }
        }
    }
    /// Public for tests and the corpus: no product lays out outside a turn.
    pub fn cancel(&mut self) {
        if let Some(work) = self.state.abandoned() {
            self.state.retire(work);
            self.state.cancellations = self.state.cancellations.saturating_add(1)
        }
    }
    /// Call only for a layout- or text-affecting turn. Paint writes run independently.
    /// Public for tests.
    ///
    /// ```compile_fail
    /// #![deny(unused_must_use)]
    /// use exact_layout::{LayoutJob, LayoutTree};
    /// fn edit<T: LayoutTree>(job: &mut LayoutJob<T>) {
    ///     job.write(|_| ());
    /// }
    /// ```
    pub fn write(&mut self, edit: impl FnOnce(&mut T) + 'static) -> WriteDisposition {
        finished!(self, "write", "batch of writes", "layout");
        self.state.bookmarks.clear(&self.state.arena);
        if self.tree.mutations().is_none() {
            return WriteDisposition::ReadOnly;
        }
        self.writes.push_back(Box::new(edit));
        // A layout holds a write while it applies a batch, whatever led to it, and
        // after two cancellations while its solvers work.
        let protected = self.state.cancellations >= 2;
        if self.state.current.as_ref().is_some_and(|w| {
            w.batch.is_some() || protected && (w.posting.is_some() || w.requested == w.received)
        }) {
            return WriteDisposition::Queued;
        }
        self.cancel();
        let mut all = self.writes.len();
        // The answer is this write's own: it was the last queued, so it has run when
        // none is. Boxes it removed may be left for the calls that follow to forget.
        self.apply_writes(&mut all);
        if self.writes.is_empty() {
            WriteDisposition::Applied
        } else {
            WriteDisposition::Queued
        }
    }
    /// The writes still queued: those of a batch being applied that no call has
    /// reached, and those waiting behind it. At 0 the tree holds every write made.
    /// Public for tests.
    pub fn queued_writes(&self) -> usize {
        self.writes.len()
    }
    /// Applies the oldest queued writes, of the `batch` of them a caller counted and has
    /// still to apply: `WRITES_A_CALL` at most, and forgets as many of the boxes they
    /// removed. Whether the batch is whole, with none of it left to apply and none of
    /// its boxes to forget. A batch is one turn of the tree however many calls apply
    /// it, and a write queued behind it is not touched.
    pub(crate) fn apply_writes(&mut self, batch: &mut usize) -> bool {
        if *batch != 0 && !core::mem::replace(&mut self.applying, true) {
            self.tree
                .mutations()
                .expect("queued writes require a mutable tree")
                .begin_turn();
        }
        for _ in 0..WRITES_A_CALL.min(*batch) {
            *batch -= 1;
            let Some(edit) = self.writes.pop_front() else {
                *batch = 0;
                break;
            };
            edit(&mut self.tree)
        }
        let mut left = *batch != 0;
        if let Some(edits) = self.tree.mutations() {
            let removed = edits.removed_nodes();
            let from = removed.len().saturating_sub(WRITES_A_CALL);
            for node in removed.drain(from..) {
                self.state.caches.remove(&node);
                self.state.leaf_memos.remove(&node);
                self.state.arena.clear_natural(&node);
            }
            left |= from != 0;
        }
        if left {
            return false;
        }
        self.applying = false;
        let tree = &self.tree;
        self.state.arena.evict_column_records(|node| {
            tree.contains(node) && tree.style(node).establishes_columns()
        });
        true
    }
    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish_provisional(
        arena: &FragmentArena,
        cache: &mut NodeCache,
        solver_id: Solver,
        kind: CacheKind,
        id: FragmentId,
        space: SpaceId,
        epoch: Epoch,
        provisional: Option<EstimateRevision>,
        evict_older: bool,
    ) -> (HeightProof, Option<EstimateRevision>, FrameAnswer) {
        let (f_proof, f_prov) = arena.with(id, |f| {
            assert_eq!(f.key, (space, epoch));
            (f.proof, f.provisional)
        });
        let provisional = f_prov.or(provisional);
        let id = if provisional != f_prov {
            let cloned = arena.with(id, |f| Fragment {
                provisional,
                ..f.clone()
            });
            let stamped = arena.insert(cloned);
            arena.release(id);
            stamped
        } else {
            id
        };
        if evict_older && epoch.0 != 0 {
            cache.evict_older_epochs(epoch);
        }
        cache.store(solver_id, kind, id);
        arena.release_space(space);
        (f_proof, provisional, FrameAnswer::Layout(id))
    }

    pub fn drain_releases(&mut self, limit: usize) -> usize {
        self.state.drain_releases(limit)
    }
    fn refuse(&mut self, work: Box<Work>, error: LayoutRefusal) -> Poll {
        self.state.retire(work);
        Poll::Refused(error)
    }
    /// Accepts the layout `work` finished, whose receipt is `receipt`.
    fn accept(&mut self, mut work: Box<Work>, receipt: LayoutReceipt) -> Poll {
        let root = work.root.take().unwrap();
        self.state.last_layout_used_cold = work.used_cold;
        if let Some(old) = self.state.accepted.replace(root) {
            self.state.arena.release(old)
        }
        work.diff = None;
        self.state.recycle_work(work);
        self.state.cancellations = 0;
        Poll::Done(AcceptedLayout { root, receipt })
    }

    /// While waiting, subsequent polls issue an empty batch. An issued ticket is delivered once.
    ///
    /// A poll that answers `Done` has applied every write queued when its layout
    /// finished: where one call does not apply them all, the polls after it apply the
    /// rest of that batch and the last of them answers. A poll with no layout in
    /// flight applies what is queued.
    /// Public for tests and the corpus: no product lays out outside a turn.
    pub fn step(&mut self, budget: &mut Budget) -> Poll {
        finished!(self, "step", "batch of writes", "layout");
        while budget.remaining > 0 {
            if self
                .state
                .shaping
                .as_ref()
                .is_some_and(|s| !s.tables().checking.is_empty())
            {
                budget.charge(1);
                self.check_shape();
                continue;
            }
            let Some(w) = self.state.current.as_mut() else {
                let mut all = self.writes.len();
                let pending = all != 0 || self.applying;
                if budget.charge(1) && (!pending || self.apply_writes(&mut all)) {
                    self.drain_releases(RELEASE_PER_CHARGE);
                }
                return Poll::Yielded;
            };
            if w.batch.is_some()
                || w.posting.is_some()
                || w.received < w.requested
                || w.stack.is_empty()
                || w.diff.is_some()
            {
                let mut w = self.state.current.take().unwrap();
                if let Some(batch) = &mut w.batch {
                    budget.charge(1);
                    if self.apply_writes(&mut batch.left) {
                        match w.batch.take().and_then(|batch| batch.root) {
                            Some(root) => {
                                if let Err(e) = self.ask(&mut w, root, None) {
                                    return self.refuse(w, e);
                                }
                            }
                            None => {
                                let receipt = w.diff.as_mut().unwrap().kept();
                                return self.accept(w, receipt);
                            }
                        }
                    }
                    // One call applies one part of a queue, whatever budget it has left:
                    // the layout behind a batch goes on in the next poll, where it may
                    // finish and apply a part of the writes behind it.
                    self.state.current = Some(w);
                    return Poll::Yielded;
                }
                if w.posting.is_some() {
                    budget.charge(1);
                    if let Some(batch) = self.post(&mut w) {
                        if !batch.requests.is_empty() {
                            return self.await_post(w, batch);
                        }
                    }
                    self.state.current = Some(w);
                    continue;
                }
                if w.received < w.requested {
                    self.state.current = Some(w);
                    return Poll::NeedsShaping(ShapeBatch::default());
                }
                if w.stack.is_empty() && w.diff.is_none() {
                    let Some(Ok(FrameAnswer::Layout(root))) = w.answer.take() else {
                        unreachable!("root must answer a layout question")
                    };
                    w.root = Some(root);
                    w.diff = Some(Box::new(ReceiptDiffJob::new(
                        &self.state.arena,
                        self.state.accepted,
                        root,
                    )));
                }
                if let Some(diff) = &mut w.diff {
                    if let Some(receipt) = diff.step(budget) {
                        // The writes held behind the layout are its last batch. Where this
                        // call does not apply them all the diff keeps the receipt, and the
                        // poll that applies the last of them accepts the layout.
                        let mut left = self.writes.len();
                        if self.apply_writes(&mut left) {
                            return self.accept(w, receipt);
                        }
                        diff.keep(receipt);
                        w.batch = Some(Box::new(Batch { left, root: None }));
                        self.state.current = Some(w);
                        return Poll::Yielded;
                    }
                    self.state.current = Some(w);
                    return Poll::Yielded;
                }
                self.state.current = Some(w);
                continue;
            }
            if self.state.reclaim_next
                && (self.state.arena.has_pending_releases()
                    || !self.state.retired.borrow().is_empty())
            {
                budget.charge(1);
                self.drain_releases(RELEASE_PER_CHARGE);
                self.state.reclaim_next = false;
                continue;
            }
            if let Some(kind) = self.state.current.as_mut().unwrap().root_cold.take() {
                let mut w = self.state.current.take().unwrap();
                match self.try_root_cold(&mut w, kind, budget) {
                    Some(Ok(())) => {
                        self.state.current = Some(w);
                        continue;
                    }
                    Some(Err(e)) => return self.refuse(w, e),
                    None => self.state.current = Some(w),
                }
            }
            self.state.reclaim_next = true;
            let next = self.state.step_frame(&self.tree, budget);
            match next {
                FrameStep::Continue => {}
                FrameStep::Ask(q) => {
                    #[cfg(debug_assertions)]
                    {
                        budget.layout_work.child_questions += 1;
                    }
                    let mut w = self.state.current.take().unwrap();
                    w.clear_answer(&self.state.arena);
                    if let Err(e) = self.ask(&mut w, q, Some(budget)) {
                        return self.refuse(w, e);
                    }
                    self.state.current = Some(w);
                }
                FrameStep::Refuse(error) => {
                    let w = self.state.current.take().unwrap();
                    return self.refuse(w, error);
                }
                FrameStep::Shape(inputs) => {
                    let mut w = self.state.current.take().unwrap();
                    self.start_post(&mut w, inputs);
                    if let Some(batch) = self.post(&mut w) {
                        if !batch.requests.is_empty() {
                            return self.await_post(w, batch);
                        }
                    }
                    self.state.current = Some(w);
                }
                FrameStep::Finish(mut answer) => {
                    let state = &mut self.state;
                    let w = state.current.as_mut().unwrap();
                    w.clear_answer(&state.arena);
                    let mut frame = w.stack.pop().unwrap();
                    if !frame.shaping.is_empty() {
                        state
                            .arena
                            .retire_values(core::mem::take(&mut frame.shaping));
                    }
                    let cache = state.caches.cache_for(&state.arena, frame.node);
                    let mut provisional = frame.provisional;
                    let mut proof = None;
                    match (answer, frame.input) {
                        (FrameAnswer::Layout(id), CacheInput::Box(kind, space, epoch)) => {
                            if provisional.is_none() {
                                let (f_proof, f_prov) = cache.store_finished(
                                    frame.solver_id,
                                    kind,
                                    id,
                                    space,
                                    epoch,
                                    !state.txn.active,
                                );
                                proof = Some(f_proof);
                                provisional = f_prov;
                            } else {
                                let (f_proof, f_prov, updated) = Self::finish_provisional(
                                    &state.arena,
                                    cache,
                                    frame.solver_id,
                                    kind,
                                    id,
                                    space,
                                    epoch,
                                    provisional,
                                    !state.txn.active,
                                );
                                proof = Some(f_proof);
                                provisional = f_prov;
                                answer = updated;
                            }
                        }
                        (FrameAnswer::Intrinsic(s), CacheInput::Intrinsic(k)) => {
                            if provisional.is_none() {
                                cache.store_intrinsic(frame.solver_id, k, s)
                            }
                        }
                        _ => panic!("solver answered a different question"),
                    }
                    if let Some(parent) = w.stack.last_mut() {
                        parent.provisional = parent.provisional.max(provisional)
                    }
                    if frame.poolable {
                        w.recycle_frame(frame.solver_id, frame.solver);
                    }
                    w.answer = Some(Ok(answer));
                    w.answer_proof = proof;
                }
            }
        }
        Poll::Yielded
    }
}
impl JobState {
    pub(crate) fn work(&mut self) -> Box<Work> {
        let mut work = self.spare_work.take().unwrap_or_default();
        work.release = Some(self.retired.clone());
        work
    }
    pub(crate) fn recycle_work(&mut self, mut work: Box<Work>) {
        work.release = None;
        work.answer_proof = None;
        work.root_cold = None;
        work.preserve_layout_root = false;
        work.record_observations = false;
        work.warm_same_space = false;
        work.used_cold = false;
        work.dirty_prev.clear();
        work.cold_declined.reclaim(&self.arena);
        work.cold_obs.clear();
        work.next_run = 0;
        work.requested = 0;
        work.received = 0;
        self.spare_work = Some(work);
    }
    pub(crate) fn retire(&self, mut work: Box<Work>) {
        work.release = None;
        self.retired.borrow_mut().push_back(work)
    }
    /// The job owns the cursor throughout the call. Inlining leaves no extra unwind frame.
    #[inline(always)]
    pub(crate) fn step_frame(&mut self, tree: &dyn LayoutTree, budget: &mut Budget) -> FrameStep {
        let w = self.current.as_mut().unwrap();
        debug_assert!(
            w.resuming.get_mut().is_none(),
            "a frame stepped before what its box saved is read"
        );
        let frame = w.stack.last_mut().unwrap();
        let key = match frame.input {
            CacheInput::Box(_, s, e) => Some((s, e)),
            _ => None,
        };
        let proof = w.answer_proof;
        let mut ctx = StepContext {
            prior: w.record_observations.then_some(ChildAnswers {
                serial: frame.run_serial,
                caches: &self.caches,
            }),
            tree,
            arena: &self.arena,
            node: frame.node,
            key,
            child: w.answer,
            child_proof: proof,
            provisional: frame.provisional,
            shaping: &frame.shaping,
            inline_cache: Some(&self.inline_cache),
        };
        let remaining = budget.remaining;
        let next = frame.solver.step(&mut ctx, budget);
        if remaining == budget.remaining {
            budget.charge(1);
        }
        next
    }
    fn new(session: u64, generation: u64) -> Self {
        Self {
            session,
            generation,
            ..Default::default()
        }
    }
    pub fn drain_releases(&mut self, limit: usize) -> usize {
        let mut spent = 0;
        let mut retired = self.retired.borrow_mut();
        while spent < limit {
            let Some(work) = retired.front_mut() else {
                break;
            };
            if work.retire_one(&self.arena) {
                retired.pop_front();
            }
            spent += 1;
        }
        spent + self.arena.release_queue().drain(limit - spent)
    }
}

pub trait Job {
    fn step(&mut self, budget: &mut Budget) -> Poll;
    fn deliver_shaping(
        &mut self,
        ticket: ShapeTicket,
        result: Result<ShapedRun, ShapeFailure>,
    ) -> Result<(), Stale>;
    fn cancel(self);
}
impl<T: LayoutTree> Job for &mut LayoutJob<T> {
    fn step(&mut self, budget: &mut Budget) -> Poll {
        LayoutJob::step(self, budget)
    }
    fn deliver_shaping(
        &mut self,
        ticket: ShapeTicket,
        result: Result<ShapedRun, ShapeFailure>,
    ) -> Result<(), Stale> {
        LayoutJob::deliver_shaping(self, ticket, result)
    }
    fn cancel(self) {
        LayoutJob::cancel(self)
    }
}
