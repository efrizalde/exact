//! Immutable fragments. Each allocation, cache entry and accepted root owns a reference.
use crate::no_std_collections::HashMap;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{child_list::*, space::*, types::*, LineRecord};
use alloc::{collections::VecDeque, rc::Rc};
use core::cell::RefCell;
use exact_layout_unit::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Fragment {
    pub node: NodeKey,
    /// Zero-based fragment order for this node. Inline pieces use line order.
    pub index: u32,
    pub key: (SpaceId, Epoch),
    pub size: LayoutSize,
    pub children: ChildList,
    pub lines: Option<LinesId>,
    pub overflow: LayoutRect,
    pub scroll: Option<alloc::boxed::Box<crate::ScrollGeometry>>,
    pub baselines: Baselines,
    pub padding: LayoutSides,
    pub border: LayoutSides,
    pub bfc_block_offset: Option<LayoutUnit>,
    pub self_collapsing: bool,
    pub end_margin_strut: MarginStrut,
    pub exclusions_out: Option<ExclusionSpaceId>,
    pub break_token: Option<BreakTokenId>,
    pub out_of_flow: Box<[OutOfFlow]>,
    pub proof: HeightProof,
    pub provisional: Option<EstimateRevision>,
}

impl Fragment {
    fn clamp_baselines(&mut self, writing: Writing) {
        let block = logical_size(writing, self.size)[1];
        let clamp = |baseline: LayoutUnit| baseline.clamp(LayoutUnit::ZERO, block);
        self.baselines.first = self.baselines.first.map(clamp);
        self.baselines.last = self.baselines.last.map(clamp);
    }

    /// The child's contribution to its parent's overflow (CSS Overflow 3 §2.2).
    pub fn overflow_for_parent(&self, style: &crate::BoxStyle) -> LayoutRect {
        use crate::Overflow;
        let [inline, block] = style.overflow;
        let [x, y] = if style.writing.mode == WritingMode::HorizontalTb {
            [inline, block]
        } else {
            [block, inline]
        };
        let mut rect = self.overflow;
        if x != Overflow::Visible {
            rect.x = LayoutUnit::ZERO;
            rect.width = self.size.width;
        }
        if y != Overflow::Visible {
            rect.y = LayoutUnit::ZERO;
            rect.height = self.size.height;
        }
        rect
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct IntrinsicInput {
    pub writing: Writing,
    pub epoch: Epoch,
    pub env: EnvRevision,
    pub percent_basis: [Option<LayoutUnit>; 2],
    pub orthogonal_flow: bool,
    /// Insets and margins can change the count of automatic repeats
    /// without changing the containing block for percentage padding.
    pub stretch_fit: [Option<LayoutUnit>; 2],
    pub definite_block: Option<LayoutUnit>,
    /// Ask for inline content with the box's preferred inline size ignored.
    /// A positioned caller transfers the preferred ratio after this measurement.
    pub ignore_preferred_inline_size: bool,
    /// Measure the inline content before applying the box's inline min/max.
    pub ignore_inline_bounds: bool,
}
impl IntrinsicInput {
    /// Strip fields that `node` and its subtree cannot read when computing intrinsic sizes.
    #[inline]
    pub fn normalize_for(
        &self,
        solver: crate::Solver,
        deps: &SubtreeDeps,
        hints: SubtreeHints,
        style: &crate::BoxStyle,
        has_leaf: bool,
    ) -> Self {
        let mut key = *self;
        if !deps.reads_basis(0, self.orthogonal_flow)
            || (hints.node_no_own_inline_basis() && key.writing.mode == WritingMode::HorizontalTb)
        {
            key.percent_basis[0] = None;
        }
        if !deps.reads_basis(1, self.orthogonal_flow) {
            key.percent_basis[1] = None;
        }
        if hints.intrinsic_depends_on_block == 0
            && deps.percentage[1] == 0
            && deps.calc[1] == 0
            && deps.available_block == 0
        {
            key.definite_block = None;
        }
        if !has_leaf
            && style.leaf_sizing == crate::LeafSizing::Intrinsic
            && matches!(
                solver,
                crate::Solver::Block | crate::Solver::Flex | crate::Solver::Grid
            )
            && style.size[0] == crate::LengthValue::Auto
            && style.aspect_ratio.is_none()
        {
            key.ignore_preferred_inline_size = false;
        }
        if !has_leaf
            && style.leaf_sizing == crate::LeafSizing::Intrinsic
            && style.min_size[0] == crate::LengthValue::Auto
            && style.max_size[0] == crate::LengthValue::Auto
            && style.aspect_ratio.is_none()
        {
            key.ignore_inline_bounds = false;
        }
        key
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MinMaxSizes {
    pub min_content: LayoutUnit,
    pub max_content: LayoutUnit,
}

pub const NO_LEAF_UNIT: i32 = i32::MIN;

/// Cached host-leaf measurements for a node whose `natural_block_is_final()` holds.
/// Non-owning epoch-keyed hint cleared on edit, rollback, or node removal.
#[derive(Clone, Copy, Debug)]
pub struct LeafMemo {
    pub epoch: Epoch,
    pub env: EnvRevision,
    pub min_w: i32,
    pub max_w: i32,
    pub invariant_from: i32,
    pub nat_h: i32,
    pub nat_baseline: i32,
    pub nat_block_cap: i32,
    pub last_w: i32,
    pub last_h: i32,
    pub last_baseline: i32,
    pub last_block_cap: i32,
}

impl LeafMemo {
    #[inline]
    pub fn empty(epoch: Epoch, env: EnvRevision) -> Self {
        Self {
            epoch,
            env,
            min_w: NO_LEAF_UNIT,
            max_w: NO_LEAF_UNIT,
            invariant_from: NO_LEAF_UNIT,
            nat_h: 0,
            nat_baseline: NO_LEAF_UNIT,
            nat_block_cap: NO_LEAF_UNIT,
            last_w: NO_LEAF_UNIT,
            last_h: 0,
            last_baseline: NO_LEAF_UNIT,
            last_block_cap: NO_LEAF_UNIT,
        }
    }
}

/// Queued work that frees one value a step. A list is boxed behind this one method, so
/// a queue of them holds no other code for a list's type.
pub(crate) trait Steps {
    /// Frees one value; whether there was one.
    fn step(&mut self) -> bool;
}
impl<I: Iterator> Steps for I {
    fn step(&mut self) -> bool {
        self.next().is_some()
    }
}

enum Release {
    Items(Box<dyn Steps>),
    Fragment(FragmentId),
    Children(crate::child_list::Released),
    Directory(Vec<Rc<crate::child_list::Chunk>>),
    Space(SpaceId),
    Exclusions(ExclusionSpaceId),
    Break(BreakTokenId),
    Lines(LinesId),
    Chunk(Rc<crate::child_list::Chunk>, usize),
}
/// The releases the queue's first list holds, and each chunk after it: more than the
/// queue of an ordinary turn, so that only a bulk turn's queue spills.
const QUEUED: usize = 4096;

/// Release work in the order it was queued. The first `QUEUED` are one list, which a
/// drain reads; what is queued while that list is full goes after it in chunks of
/// `QUEUED`, each of which becomes the list in its turn. Queueing a release so moves at
/// most a list of `QUEUED`, and a turn that queues one for each of its boxes grows the
/// queue a chunk at a time (LLP 1186 §3.3).
struct Pending {
    first: VecDeque<Release>,
    spilled: alloc::collections::LinkedList<VecDeque<Release>>,
    /// The releases in `spilled`.
    after: usize,
    /// The length `first` may reach: `QUEUED`, or nothing while a chunk comes after it.
    room: usize,
}
impl Default for Pending {
    fn default() -> Self {
        Self {
            first: VecDeque::new(),
            spilled: Default::default(),
            after: 0,
            room: QUEUED,
        }
    }
}
impl Pending {
    #[inline]
    fn push_back(&mut self, work: Release) {
        if self.first.len() < self.room {
            self.first.push_back(work)
        } else {
            self.spill(work)
        }
    }
    #[inline(never)]
    fn spill(&mut self, work: Release) {
        let full = |chunk: &VecDeque<Release>| chunk.len() == QUEUED;
        if self.spilled.back().is_none_or(full) {
            self.spilled.push_back(VecDeque::with_capacity(QUEUED));
        }
        self.spilled.back_mut().unwrap().push_back(work);
        (self.after, self.room) = (self.after + 1, 0);
    }
    #[inline]
    fn pop_front(&mut self) -> Option<Release> {
        match self.first.pop_front() {
            None if self.after != 0 => self.refill(),
            work => work,
        }
    }
    #[inline(never)]
    fn refill(&mut self) -> Option<Release> {
        self.first = self.spilled.pop_front()?;
        self.after -= self.first.len();
        if self.after == 0 {
            self.room = QUEUED;
        }
        self.first.pop_front()
    }
    fn is_empty(&self) -> bool {
        self.first.is_empty() && self.after == 0
    }
    fn len(&self) -> usize {
        self.first.len() + self.after
    }
}

#[derive(Default)]
pub(crate) struct Storage {
    next: u32,
    pub(crate) fragments: crate::pages::Pages<(Fragment, u32)>,
    pending: Pending,
    spaces: SpaceInterner,
    exclusions: ExclusionSpaceInterner,
    lines: Option<Box<dyn crate::lines::LineTable>>,
    breaks: Interner<Vec<u8>>,
    /// Column records by container; none in an arena that never held one.
    /// Behind a trait object made only where a record is set, so an arena
    /// that never holds one links none of the table's code.
    columns: Option<Box<dyn ColumnTable>>,
    /// Saved incremental records for Grid Lanes containers; none unless used.
    pub(crate) lanes: Option<Box<dyn crate::lanes::LanesTable>>,
    /// Cached subtree natural-size predicates, keyed by tree `natural_gen`.
    natural_flags: crate::pages::Pages<(u64, u8)>,
}

/// The column records of an arena.
trait ColumnTable {
    fn get(&self, node: NodeKey) -> Option<Rc<ColumnRecord>>;
    fn put(&mut self, node: NodeKey, record: Option<ColumnRecord>) -> Option<Rc<ColumnRecord>>;
    fn containers(&self) -> Vec<NodeKey>;
    /// Takes a record out: the steps that free it, a reference or a column a step.
    fn retire(&mut self, store: &Store) -> Option<Box<dyn Steps>>;
}

impl ColumnTable for HashMap<NodeKey, Rc<ColumnRecord>> {
    fn get(&self, node: NodeKey) -> Option<Rc<ColumnRecord>> {
        HashMap::get(self, &node).cloned()
    }
    fn put(&mut self, node: NodeKey, record: Option<ColumnRecord>) -> Option<Rc<ColumnRecord>> {
        match record {
            Some(record) => self.insert(node, Rc::new(record)),
            None => self.remove(&node),
        }
    }
    fn containers(&self) -> Vec<NodeKey> {
        self.keys().copied().collect()
    }
    fn retire(&mut self, store: &Store) -> Option<Box<dyn Steps>> {
        let node = *self.keys().next()?;
        let record = Rc::unwrap_or_clone(self.remove(&node)?);
        let pieces = record.columns.into_iter().flat_map(|column| {
            let pieces = column.pieces.into_iter();
            pieces.map(|piece| Some(piece.fragment)).chain([None])
        });
        // The queue the steps wait in is the arena's own.
        let store = Rc::downgrade(store);
        let held = pieces.chain([Some(record.content)]);
        Some(Box::new(held.map(move |id| {
            if let Some((id, store)) = id.zip(store.upgrade()) {
                FragmentArena { store }.release(id);
            }
        })))
    }
}

/// What a multi-column container's last layout cut, kept so the next
/// layout of the same container can take back the columns an edit left
/// alone. A cache, never a source of truth: a solver takes a column back
/// only where every box with a piece in it is unchanged. The record holds a
/// reference to its content and to every piece, is bound to its container
/// and arena, and goes when the container is removed or stops establishing
/// columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnRecord {
    pub node: NodeKey,
    /// The unbroken column content the columns were cut from.
    pub content: FragmentId,
    pub column_width: LayoutUnit,
    pub block_size: LayoutUnit,
    pub columns: Vec<RecordedColumn>,
}

/// One recorded column: its pieces, offset from the column's top, the
/// solver's encoding of where the next column resumes, and the band of the
/// unbroken content its cut read, from `start` to `reach` inclusive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedColumn {
    pub pieces: Vec<PlacedChild>,
    pub next: Option<Vec<u8>>,
    pub start: LayoutUnit,
    pub reach: LayoutUnit,
}

impl ColumnRecord {
    fn ids(&self) -> impl Iterator<Item = FragmentId> + '_ {
        core::iter::once(self.content).chain(
            self.columns
                .iter()
                .flat_map(|column| column.pieces.iter().map(|p| p.fragment)),
        )
    }
}
impl Storage {
    fn retain(&mut self, id: FragmentId) {
        self.fragments.get_mut(&id).expect("unknown fragment").1 += 1
    }
    fn release_space(&mut self, id: SpaceId) {
        let (exclusions, token) = self.spaces.release_edges(id);
        if let Some(e) = exclusions {
            self.pending.push_back(Release::Exclusions(e));
        }
        if let Some(t) = token {
            self.pending.push_back(Release::Break(t));
        }
    }
    fn retain_space_inner(&mut self, id: SpaceId) {
        let space = self.spaces.retain(id);
        let (exclusions, token) = (space.exclusions, space.incoming_break);
        if let Some(e) = exclusions {
            self.exclusions.retain(e);
        }
        if let Some(t) = token {
            self.breaks.retain(t.0);
        }
    }
    fn retain_space_edges(&mut self, id: SpaceId) {
        let space = self.spaces.get(id).expect("unknown space");
        let (exclusions, token) = (space.exclusions, space.incoming_break);
        if let Some(e) = exclusions {
            self.exclusions.retain(e);
        }
        if let Some(t) = token {
            self.breaks.retain(t.0);
        }
    }
    /// The last reference frees the list a line a step: the table, which only an arena
    /// that held lines has, hands back the steps.
    fn release_lines(&mut self, id: LinesId) {
        if let Some(steps) = self.lines.as_mut().unwrap().release(id.0) {
            self.pending.push_back(Release::Items(steps));
        }
    }
    /// A step frees one value; a list of at most eight is freed here.
    fn retire_values<T: 'static>(&mut self, values: impl Iterator<Item = T> + 'static) {
        if let Some(steps) = steps_of(values) {
            self.pending.push_back(Release::Items(steps));
        }
    }
    fn release_one(&mut self, work: Release) {
        match work {
            Release::Items(_) => unreachable!("drained outside the arena borrow"),
            Release::Space(id) => self.release_space(id),
            Release::Exclusions(e) => {
                self.exclusions.release(e);
            }
            Release::Break(t) => {
                self.breaks.release(t.0);
            }
            Release::Lines(l) => self.release_lines(l),
            Release::Directory(mut directory) => {
                directory.pop();
                if !directory.is_empty() {
                    self.pending.push_back(Release::Directory(directory))
                }
            }
            Release::Fragment(id) => {
                let (_, refs) = self.fragments.get_mut(&id).expect("unknown fragment");
                *refs -= 1;
                if *refs != 0 {
                    return;
                }
                let (f, _) = self.fragments.remove(&id).unwrap();
                self.pending.push_back(Release::Space(f.key.0));
                if let Some(e) = f.exclusions_out {
                    self.pending.push_back(Release::Exclusions(e));
                }
                if let Some(t) = f.break_token {
                    self.pending.push_back(Release::Break(t));
                }
                if let Some(l) = f.lines {
                    self.pending.push_back(Release::Lines(l));
                }
                if let Some(inline) = f.children.inline_slice() {
                    for child in inline {
                        self.pending.push_back(Release::Fragment(child.fragment));
                    }
                } else if !f.children.is_empty() {
                    self.pending
                        .push_back(Release::Children(f.children.released()))
                }
            }
            Release::Children(mut children) => {
                if let Some(chunk) = children.take_last_chunk() {
                    if chunk.release() {
                        self.pending.push_back(Release::Chunk(chunk, 0))
                    }
                    if !children.is_empty() {
                        self.pending.push_back(Release::Children(children))
                    } else if let Some(directory) = children.take_directory() {
                        if !directory.is_empty() {
                            self.pending.push_back(Release::Directory(directory))
                        }
                    }
                }
            }
            Release::Chunk(chunk, i) => {
                let id = chunk[i].fragment;
                if i + 1 < chunk.len() {
                    self.pending.push_back(Release::Chunk(chunk, i + 1))
                }
                self.release_one(Release::Fragment(id));
            }
        }
    }
}
pub(crate) type Store = Rc<RefCell<Storage>>;
/// An arena as a lookup of lines names it.
pub(crate) type Within = alloc::rc::Weak<RefCell<Storage>>;
#[derive(Clone)]
pub struct FragmentArena {
    pub(crate) store: Store,
}
impl Default for FragmentArena {
    fn default() -> Self {
        let mut store = Storage::default();
        // Space zero is the session's permanent unconstrained space.
        store
            .spaces
            .intern(&ConstraintSpace::default(), &SubtreeDeps::default());
        Self {
            store: Rc::new(RefCell::new(store)),
        }
    }
}
impl FragmentArena {
    pub fn insert(&self, mut f: Fragment) -> FragmentId {
        f.children.hold(self);
        f.children.give();
        let mut s = self.store.borrow_mut();
        if f.scroll.is_some() {
            f.clamp_baselines(s.spaces.get(f.key.0).expect("unknown space").writing);
        }
        s.retain_space_inner(f.key.0);
        if let Some(e) = f.exclusions_out {
            s.exclusions.retain(e)
        }
        if let Some(l) = f.lines {
            s.lines.as_mut().unwrap().retain(l.0)
        }
        if let Some(t) = f.break_token {
            s.breaks.retain(t.0);
        }
        let id = FragmentId(s.next);
        s.next = s.next.checked_add(1).expect("fragment arena exhausted");
        s.fragments.insert_fresh(id, (f, 1));
        id
    }
    /// Interns `space` (normalized against `deps` and `hints`), stamps `f.key = (space_id, epoch)`,
    /// and inserts `f` in a single arena borrow without a separate retain/release pair.
    #[inline]
    pub fn insert_in_space(
        &self,
        space: &ConstraintSpace,
        deps: &crate::SubtreeDeps,
        hints: crate::SubtreeHints,
        epoch: Epoch,
        mut f: Fragment,
    ) -> FragmentId {
        f.children.hold(self);
        f.children.give();
        if f.scroll.is_some() {
            f.clamp_baselines(space.writing);
        }
        let norm = space.normalize_for(deps, hints);
        let hash = crate::space::fast_hash(&norm);
        let mut s = self.store.borrow_mut();
        let space_id = s.spaces.intern_hashed(norm, hash);
        if let Some(e) = norm.exclusions {
            s.exclusions.retain(e);
        }
        if let Some(t) = norm.incoming_break {
            s.breaks.retain(t.0);
        }
        f.key = (space_id, epoch);
        if let Some(e) = f.exclusions_out {
            s.exclusions.retain(e);
        }
        if let Some(l) = f.lines {
            s.lines.as_mut().unwrap().retain(l.0);
        }
        if let Some(t) = f.break_token {
            s.breaks.retain(t.0);
        }
        let id = FragmentId(s.next);
        s.next = s.next.checked_add(1).expect("fragment arena exhausted");
        s.fragments.insert_fresh(id, (f, 1));
        id
    }
    /// Interns `space` (normalized against `deps` and `hints`) and constructs a simple leaf
    /// fragment directly inside the arena page without copying a full `Fragment`
    /// across the stack.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn insert_leaf_in_space(
        &self,
        space: &ConstraintSpace,
        deps: &crate::SubtreeDeps,
        hints: crate::SubtreeHints,
        epoch: Epoch,
        node: NodeKey,
        size: LayoutSize,
        padding: LayoutSides,
        border: LayoutSides,
        baselines: Baselines,
        bfc_block_offset: Option<LayoutUnit>,
        proof: HeightProof,
    ) -> FragmentId {
        let norm = space.normalize_for(deps, hints);
        let hash = crate::space::fast_hash(&norm);
        let mut s = self.store.borrow_mut();
        let space_id = s.spaces.intern_hashed(norm, hash);
        if let Some(e) = norm.exclusions {
            s.exclusions.retain(e);
        }
        if let Some(t) = norm.incoming_break {
            s.breaks.retain(t.0);
        }
        let id = FragmentId(s.next);
        s.next = s.next.checked_add(1).expect("fragment arena exhausted");
        let overflow = LayoutRect {
            x: LayoutUnit::ZERO,
            y: LayoutUnit::ZERO,
            width: size.width,
            height: size.height,
        };
        s.fragments.insert_fresh_with(id, || {
            (
                Fragment {
                    node,
                    key: (space_id, epoch),
                    size,
                    overflow,
                    padding,
                    border,
                    baselines,
                    bfc_block_offset,
                    proof,
                    ..Default::default()
                },
                1,
            )
        });
        id
    }
    pub fn get(&self, id: FragmentId) -> Rc<Fragment> {
        Rc::new(
            self.store
                .borrow()
                .fragments
                .get(&id)
                .expect("unknown fragment")
                .0
                .clone(),
        )
    }
    /// Reads a fragment by reference without cloning.
    /// The closure must not mutate the arena.
    #[inline]
    pub fn with<R>(&self, id: FragmentId, f: impl FnOnce(&Fragment) -> R) -> R {
        let store = self.store.borrow();
        let frag = &store.fragments.get(&id).expect("unknown fragment").0;
        f(frag)
    }
    /// If `parent` has a non-provisional child fragment at `index` for `node`,
    /// returns `(child_id, epoch)`.
    #[inline]
    pub fn prev_child_at(
        &self,
        parent: FragmentId,
        index: usize,
        node: NodeKey,
    ) -> Option<(FragmentId, Epoch)> {
        let s = self.store.borrow();
        let cid = s.fragments.get(&parent)?.0.children.get(index)?.fragment;
        let cf = &s.fragments.get(&cid)?.0;
        (cf.node == node && cf.provisional.is_none()).then_some((cid, cf.key.1))
    }
    /// If `parent` has a clean, non-provisional child fragment at `index` matching
    /// `(node, epoch, space.normalize_for(deps, hints))`, retains and returns its `FragmentId`.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn reuse_child_if_matches(
        &self,
        parent: FragmentId,
        index: usize,
        node: NodeKey,
        epoch: Epoch,
        space: &ConstraintSpace,
        deps: &crate::SubtreeDeps,
        hints: crate::SubtreeHints,
    ) -> Option<FragmentId> {
        let norm = space.normalize_for(deps, hints);
        let mut guard = self.store.borrow_mut();
        let s = &mut *guard;
        let cid = s.fragments.get(&parent)?.0.children.get(index)?.fragment;
        let (cf, refs) = s.fragments.get_mut(&cid)?;
        if cf.node == node
            && cf.key.1 == epoch
            && cf.provisional.is_none()
            && s.spaces.get(cf.key.0) == Some(&norm)
        {
            *refs += 1;
            Some(cid)
        } else {
            None
        }
    }
    /// Reads two fragments under a single arena borrow.
    #[inline]
    pub(crate) fn with_pair<R>(
        &self,
        a: FragmentId,
        b: FragmentId,
        f: impl FnOnce(&Fragment, &Fragment) -> R,
    ) -> R {
        let store = self.store.borrow();
        let fa = &store.fragments.get(&a).expect("unknown fragment").0;
        let fb = &store.fragments.get(&b).expect("unknown fragment").0;
        f(fa, fb)
    }
    /// Each fragment held with its references, and the fragments each distinct child
    /// list holds one reference to: for a check that every reference has an owner.
    pub(crate) fn references(&self) -> (Vec<(FragmentId, usize)>, Vec<FragmentId>, usize) {
        let s = self.store.borrow();
        let mut counts: Vec<_> = s
            .fragments
            .iter()
            .map(|(slot, (_, n))| (FragmentId(slot as u32), *n as usize))
            .collect();
        counts.sort();
        let mut lists = crate::no_std_collections::HashSet::new();
        let mut held = Vec::new();
        for (_, (fragment, _)) in s.fragments.iter() {
            if let Some(inline) = fragment.children.inline_slice() {
                held.extend(inline.iter().map(|child| child.fragment));
            } else {
                for chunk in fragment.children.chunks() {
                    if lists.insert(chunk.as_ptr()) {
                        held.extend(chunk.iter().map(|child| child.fragment));
                    }
                }
            }
        }
        (counts, held, s.pending.len())
    }
    /// How many fragments the arena holds: what a session retains. Public for tests.
    pub fn fragment_count(&self) -> usize {
        self.store.borrow().fragments.len()
    }
    pub fn contains(&self, id: FragmentId) -> bool {
        self.store.borrow().fragments.get(&id).is_some()
    }
    #[inline]
    pub fn retain(&self, id: FragmentId) {
        self.store.borrow_mut().retain(id)
    }
    #[inline]
    pub fn release(&self, id: FragmentId) {
        let mut s = self.store.borrow_mut();
        let refs = &mut s.fragments.get_mut(&id).expect("unknown fragment").1;
        if *refs > 1 {
            *refs -= 1
        } else {
            s.pending.push_back(Release::Fragment(id))
        }
    }
    /// Release records containing owned allocations alongside the fragment edges: a
    /// step takes one from the iterator and drops it. An iterator that yields at most
    /// eight is drained here.
    pub fn retire_values<T: 'static>(
        &self,
        values: impl IntoIterator<Item = T, IntoIter: Iterator + 'static>,
    ) {
        if let Some(steps) = steps_of(values.into_iter()) {
            self.queue(steps);
        }
    }
    /// `retire_values` for a list its holder owns: one of more than eight is queued to
    /// be freed a value a step, and a shorter one is dropped as any list is, by the
    /// code its holder already has for it.
    pub fn retire_list<T: 'static>(&self, list: Vec<T>) {
        if list.len() > 8 {
            self.queue(Box::new(list.into_iter()));
        }
    }
    /// Owns `chunk`: one that held no references takes one for each of its children.
    pub(crate) fn own(&self, chunk: &crate::child_list::Chunk) {
        if chunk.retain(&self.store) {
            let mut s = self.store.borrow_mut();
            for child in chunk.iter() {
                s.retain(child.fragment)
            }
        }
    }
    /// Owns `chunk` no longer.
    pub(crate) fn disown(&self, chunk: Rc<crate::child_list::Chunk>) {
        if chunk.release() {
            self.later(Release::Chunk(chunk, 0))
        }
    }
    /// Releases a list that owns its chunks, a chunk a step.
    pub(crate) fn retire_children(&self, list: crate::child_list::Released) {
        self.later(Release::Children(list))
    }
    pub(crate) fn retire_steps(&self, steps: impl Steps + 'static) {
        self.queue(Box::new(steps));
    }
    fn queue(&self, steps: Box<dyn Steps>) {
        self.later(Release::Items(steps))
    }
    /// One body for every list: a caller holds only the call.
    #[inline(never)]
    fn later(&self, work: Release) {
        self.store.borrow_mut().pending.push_back(work);
    }
    /// Public for tests.
    pub fn release_queue(&self) -> ReleaseQueue {
        ReleaseQueue(self.clone())
    }
    #[inline]
    pub(crate) fn has_pending_releases(&self) -> bool {
        !self.store.borrow().pending.is_empty()
    }
    /// Public for tests.
    pub fn intern_space(&self, v: &ConstraintSpace, deps: &SubtreeDeps) -> SpaceId {
        self.intern_space_for(v, deps, SubtreeHints::UNPROVEN)
    }
    pub fn intern_space_for(
        &self,
        v: &ConstraintSpace,
        deps: &SubtreeDeps,
        hints: SubtreeHints,
    ) -> SpaceId {
        let mut s = self.store.borrow_mut();
        let id = s.spaces.intern_for(v, deps, hints);
        s.retain_space_edges(id);
        id
    }
    #[inline]
    pub(crate) fn lookup_space_hashed(&self, norm: &ConstraintSpace, hash: u64) -> Option<SpaceId> {
        self.store.borrow().spaces.lookup_hashed(norm, hash)
    }
    #[inline]
    pub(crate) fn intern_space_hashed(&self, norm: ConstraintSpace, hash: u64) -> SpaceId {
        let mut s = self.store.borrow_mut();
        let (exclusions, token) = (norm.exclusions, norm.incoming_break);
        let id = s.spaces.intern_hashed(norm, hash);
        if let Some(e) = exclusions {
            s.exclusions.retain(e);
        }
        if let Some(t) = token {
            s.breaks.retain(t.0);
        }
        id
    }
    pub fn space(&self, id: SpaceId) -> ConstraintSpace {
        *self.store.borrow().spaces.get(id).expect("unknown space")
    }
    /// Public for tests.
    pub fn release_space(&self, id: SpaceId) {
        self.store.borrow_mut().release_space(id)
    }
    pub(crate) fn retain_space(&self, id: SpaceId) {
        self.store.borrow_mut().retain_space_inner(id);
    }
    pub fn intern_exclusions(&self, v: ExclusionSpace) -> Option<ExclusionSpaceId> {
        self.store.borrow_mut().exclusions.intern(v)
    }
    pub fn exclusions(&self, id: ExclusionSpaceId) -> ExclusionSpace {
        self.store
            .borrow()
            .exclusions
            .get(id)
            .expect("unknown exclusions")
            .clone()
    }
    pub fn release_exclusions(&self, id: ExclusionSpaceId) {
        self.store.borrow_mut().exclusions.release(id);
    }
    /// One poll of a lookup of lines: the lookup takes its hash where it was offered
    /// without one, then compares, and answers with the list's id once it is interned.
    /// A poll takes one charge whatever budget it is offered, 256 parts hashed or
    /// compared, so the arena has no call that interns a list whole. The polls of one
    /// lookup are all this arena's (LLP 1186 §3.1).
    pub fn poll_lines(
        &self,
        lookup: &mut crate::LineIntern,
        budget: &mut crate::Budget,
    ) -> Option<LinesId> {
        let began_here = lookup.began_in(&self.store);
        debug_assert!(
            began_here,
            "a lookup of lines polled in another arena than it began in"
        );
        let mut store = self.store.borrow_mut();
        let id = store
            .lines
            .get_or_insert_with(|| Box::<crate::lines::InternedLines>::default())
            .poll(lookup, budget)?;
        // An equal list was held already: the offered one goes a line a step.
        if let Some(offered) = lookup.take_records() {
            store.retire_values(offered.into_iter());
        }
        Some(id)
    }
    pub fn lines(&self, id: LinesId) -> Rc<Vec<LineRecord>> {
        self.store
            .borrow()
            .lines
            .as_ref()
            .and_then(|table| table.records(id.0))
            .expect("unknown lines")
    }
    pub fn with_lines<R>(&self, id: LinesId, read: impl FnOnce(&[LineRecord]) -> R) -> R {
        read(&self.lines(id))
    }
    pub fn release_lines(&self, id: LinesId) {
        self.store.borrow_mut().release_lines(id);
    }
    /// Public for tests.
    pub fn intern_break(&self, bytes: Vec<u8>) -> BreakTokenId {
        BreakTokenId(self.store.borrow_mut().breaks.intern(bytes))
    }
    pub(crate) fn break_token(&self, id: BreakTokenId) -> Vec<u8> {
        self.store
            .borrow()
            .breaks
            .get(id.0)
            .expect("unknown break")
            .clone()
    }
    /// The record of `node`'s last column cut, if any.
    pub fn column_record(&self, node: NodeKey) -> Option<Rc<ColumnRecord>> {
        self.store.borrow().columns.as_ref()?.get(node)
    }
    /// Replaces `node`'s column record, holding its fragments and releasing
    /// those of the record it replaces. `None` removes the record. A record
    /// for another container, or naming a fragment this arena does not hold
    /// or a content fragment of another node, is refused whole and changes
    /// nothing.
    pub fn set_column_record(&self, node: NodeKey, record: Option<ColumnRecord>) -> bool {
        if let Some(record) = &record {
            let store = self.store.borrow();
            let held = record.ids().all(|id| store.fragments.get(&id).is_some());
            if record.node != node
                || !held
                || store
                    .fragments
                    .get(&record.content)
                    .expect("held column content")
                    .0
                    .node
                    != node
            {
                return false;
            }
        }
        if let Some(record) = &record {
            for id in record.ids() {
                self.retain(id);
            }
        }
        let old = {
            let mut store = self.store.borrow_mut();
            match record {
                Some(record) => store
                    .columns
                    .get_or_insert_with(|| Box::new(HashMap::<NodeKey, Rc<ColumnRecord>>::new()))
                    .put(node, Some(record)),
                None => store
                    .columns
                    .as_mut()
                    .and_then(|table| table.put(node, None)),
            }
        };
        if let Some(old) = old {
            for id in old.ids() {
                self.release(id);
            }
        }
        true
    }
    /// Takes out one container's record and queues the release of what it holds;
    /// whether there was one.
    pub(crate) fn retire_column_record(&self) -> bool {
        let mut store = self.store.borrow_mut();
        if let Some(steps) = store
            .columns
            .as_mut()
            .and_then(|table| table.retire(&self.store))
        {
            store.pending.push_back(Release::Items(steps));
            return true;
        }
        store.lanes.as_mut().is_some_and(|table| table.pop_one())
    }
    /// Reads a cached natural-size predicate bit for `node` at tree generation `gen`.
    #[inline]
    pub fn natural_flag(&self, node: NodeKey, gen: u64, slot: u8) -> Option<bool> {
        let store = self.store.borrow();
        let &(entry_gen, bits) = store.natural_flags.get(&node)?;
        if entry_gen != gen {
            return None;
        }
        let known = 1u8 << (slot * 2);
        ((bits & known) != 0).then_some((bits & (known << 1)) != 0)
    }
    /// Stores a cached natural-size predicate bit for `node` at tree generation `gen`.
    #[inline]
    pub fn set_natural_flag(&self, node: NodeKey, gen: u64, slot: u8, value: bool) {
        let mut store = self.store.borrow_mut();
        let known = 1u8 << (slot * 2);
        let val = if value { known << 1 } else { 0 };
        let entry = store.natural_flags.get_or_insert_with(node, || (gen, 0));
        if entry.0 != gen {
            *entry = (gen, known | val);
        } else {
            entry.1 = (entry.1 & !(known << 1)) | known | val;
        }
    }
    #[inline]
    pub(crate) fn clear_natural(&self, node: &NodeKey) {
        self.store.borrow_mut().natural_flags.remove(node);
    }
    #[inline]
    pub(crate) fn retire_natural_flag(&self) -> bool {
        self.store.borrow_mut().natural_flags.pop().is_some()
    }
    /// Removes the records of every container `keep` refuses; nothing to
    /// visit in an arena that never held a record.
    pub(crate) fn evict_column_records(&self, keep: impl Fn(NodeKey) -> bool) {
        self.evict_lanes_records(&keep);
        let gone: Vec<NodeKey> = match &self.store.borrow().columns {
            Some(table) => table
                .containers()
                .into_iter()
                .filter(|&node| !keep(node))
                .collect(),
            None => return,
        };
        for node in gone {
            let old = self
                .store
                .borrow_mut()
                .columns
                .as_mut()
                .and_then(|t| t.put(node, None));
            if let Some(old) = old {
                for id in old.ids() {
                    self.release(id);
                }
            }
        }
    }
}
/// The steps that free a list a value at a time, or none for a list of at most eight,
/// which is freed here.
pub(crate) fn steps_of<T: 'static>(
    values: impl Iterator<Item = T> + 'static,
) -> Option<Box<dyn Steps>> {
    if values.size_hint().1.is_none_or(|most| most > 8) {
        return Some(Box::new(values));
    }
    values.for_each(drop);
    None
}
pub const RELEASE_PER_CHARGE: usize = 256;
pub struct ReleaseQueue(FragmentArena);
impl ReleaseQueue {
    pub fn is_empty(&self) -> bool {
        self.0.store.borrow().pending.is_empty()
    }
    pub fn drain(&mut self, limit: usize) -> usize {
        let mut storage = self.0.store.borrow_mut();
        for i in 0..limit {
            let Some(work) = storage.pending.pop_front() else {
                return i;
            };
            if let Release::Items(mut items) = work {
                drop(storage);
                let more = items.step();
                storage = self.0.store.borrow_mut();
                if more {
                    storage.pending.push_back(Release::Items(items));
                }
            } else {
                storage.release_one(work);
            }
        }
        limit
    }
}

#[path = "fragment_cache.rs"]
mod cache;
pub(crate) use cache::CompactIntrinsicKey;
pub use cache::{CacheKind, NodeCache};
