//! A scene transition between two immutable roots in the same arena.
use crate::no_std_collections::HashMap;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;
use alloc::collections::BinaryHeap;
pub type SceneKey = (NodeKey, u32);
fn key(f: &Fragment) -> SceneKey {
    (f.node, f.index)
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Geometry {
    pub size: LayoutSize,
    pub overflow: LayoutRect,
    pub scroll: Option<alloc::boxed::Box<ScrollGeometry>>,
    pub padding: LayoutSides,
    pub border: LayoutSides,
    pub lines: Option<LinesId>,
    pub baselines: Baselines,
}
impl From<&Fragment> for Geometry {
    fn from(f: &Fragment) -> Self {
        Self {
            size: f.size,
            overflow: f.overflow,
            scroll: f.scroll.clone(),
            padding: f.padding,
            border: f.border,
            lines: f.lines,
            baselines: f.baselines,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    pub parent: Option<SceneKey>,
    pub offset: LayoutPoint,
    pub ordinal: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneRecord {
    pub geometry: Geometry,
    pub placement: Placement,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReceiptOp {
    Insert {
        key: SceneKey,
        record: SceneRecord,
    },
    Update {
        key: SceneKey,
        geometry: Geometry,
    },
    /// Re-place a box relative to its parent's border box.
    Replace {
        key: SceneKey,
        parent: Option<SceneKey>,
        offset: LayoutPoint,
    },
    Remove {
        key: SceneKey,
    },
    Reorder {
        key: SceneKey,
        ordinal: usize,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutReceipt {
    pub base_root: Option<FragmentId>,
    pub new_root: FragmentId,
    pub ops: Vec<ReceiptOp>,
}
#[derive(Clone, Copy)]
struct Visit {
    id: FragmentId,
    place: Placement,
}
#[derive(Default)]
struct Pair {
    old: Option<Visit>,
    new: Option<Visit>,
}
#[derive(Clone, Copy)]
struct Edge {
    visit: Visit,
    old: bool,
}

// A moving window can leave a few edges on widely separated pages. Keep
// those together, then switch once to indexed lookup for a wider change.
struct Unmatched {
    table: EdgeTable,
    // Parents are allocated after their children. Expand unmatched parents first so a
    // reparented subtree can meet its other incoming edge before either side walks it.
    by_id: BinaryHeap<(FragmentId, SceneKey)>,
}

enum EdgeTable {
    Small(Vec<(SceneKey, Edge)>),
    Paged { pages: Pages<Edge>, changes: usize },
}
impl Default for Unmatched {
    fn default() -> Self {
        Self {
            table: EdgeTable::Small(Vec::new()),
            by_id: BinaryHeap::new(),
        }
    }
}
impl Unmatched {
    const LIMIT: usize = 32;

    // At the first growth of the vector, one shared page already gives
    // direct lookup. Keep the buffer for keys spread across pages.
    fn compact(entries: &[(SceneKey, Edge)], key: SceneKey) -> bool {
        use crate::pages::PageKey;
        entries.len() < Self::LIMIT
            && (entries.len() != 4
                || entries
                    .iter()
                    .any(|(k, _)| k.slot() >> 8 != key.slot() >> 8))
    }

    // A small shift can match every edge during the walk. Order only
    // the survivors, before expanding the first one or moving to pages.
    fn index(by_id: &mut BinaryHeap<(FragmentId, SceneKey)>, entries: &[(SceneKey, Edge)]) {
        if by_id.is_empty() {
            by_id.extend(entries.iter().map(|(key, edge)| (edge.visit.id, *key)));
        }
    }

    #[inline(always)]
    fn insert(&mut self, key: SceneKey, edge: Edge) {
        match &mut self.table {
            EdgeTable::Small(entries) if Self::compact(entries, key) => {
                entries.push((key, edge));
                if self.by_id.is_empty() {
                    return;
                }
            }
            EdgeTable::Small(entries) => {
                Self::index(&mut self.by_id, entries);
                let mut pages = Pages::default();
                for (k, v) in entries.drain(..) {
                    pages.insert_fresh(k, v);
                }
                pages.insert_fresh(key, edge);
                self.table = EdgeTable::Paged {
                    changes: pages.page_count(),
                    pages,
                };
            }
            EdgeTable::Paged { pages, changes } => {
                let before = pages.page_count();
                pages.insert_fresh(key, edge);
                *changes += pages.page_count() - before;
            }
        }
        self.by_id.push((edge.visit.id, key));
    }

    fn next_edge(&mut self) -> Option<Pair> {
        if let EdgeTable::Small(entries) = &self.table {
            Self::index(&mut self.by_id, entries);
        }
        // Its opposite may already have matched it. A stale heap entry
        // consumes one visit, just as expanding a live edge does.
        let (id, key) = self.by_id.pop()?;
        self.take(key, Some(id))
    }

    #[inline(always)]
    fn take(&mut self, key: SceneKey, expected: Option<FragmentId>) -> Option<Pair> {
        let matches = |edge: &Edge| expected.is_none_or(|id| edge.visit.id == id);
        let edge = match &mut self.table {
            EdgeTable::Small(entries) => {
                let i = entries.iter().position(|(k, e)| *k == key && matches(e))?;
                entries.swap_remove(i).1
            }
            EdgeTable::Paged { pages, changes } => {
                let before = pages.page_count();
                let edge = pages.remove_if(&key, matches)?;
                *changes += before - pages.page_count();
                edge
            }
        };
        Some(Pair {
            old: edge.old.then_some(edge.visit),
            new: (!edge.old).then_some(edge.visit),
        })
    }

    fn take_page_changes(&mut self) -> usize {
        match &mut self.table {
            EdgeTable::Small(_) => 0,
            EdgeTable::Paged { changes, .. } => core::mem::take(changes),
        }
    }

    fn len(&self) -> usize {
        match &self.table {
            EdgeTable::Small(entries) => entries.len(),
            EdgeTable::Paged { pages, .. } => pages.len(),
        }
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn retire(self, arena: &FragmentArena) {
        if let EdgeTable::Paged { pages, .. } = self.table {
            pages.retire(arena);
        }
    }

    #[cfg(test)]
    fn directory_chunks(&self) -> usize {
        match &self.table {
            EdgeTable::Small(_) => 0,
            EdgeTable::Paged { pages, .. } => pages.directory_chunks(),
        }
    }
}

struct Children {
    old: Option<FragmentId>,
    new: Option<FragmentId>,
    index: usize,
}
/// The boundaries patched since the fragments being compared were made: the live
/// fragment of each, and for each node above one how many lie below it. Lent by the
/// job for one comparison, so a comparison costs what it visits, not what is patched.
struct DiffOverrides<'a> {
    live: &'a PatchedLive,
    above: &'a Pages<u32>,
    consumed: &'a mut Vec<NodeKey>,
}
pub(crate) type PatchedLive = Pages<(FragmentId, Vec<NodeKey>)>;

fn boundary_patch(live: &PatchedLive, fragment: &Fragment) -> Option<FragmentId> {
    if fragment.index != 0 {
        return None;
    }
    live.get(&fragment.node).map(|entry| entry.0)
}

impl<T: LayoutTree> LayoutJob<T> {
    /// Follow a child edge during a walk of the committed layout. A boundary
    /// can publish a new subtree while its parent keeps the same placement.
    /// The job retains ownership of the returned fragment.
    pub fn published_child(&self, child: FragmentId) -> FragmentId {
        let live = &self.state.patched_live;
        if live.is_empty() {
            return child;
        }
        self.arena()
            .with(child, |f| boundary_patch(live, f))
            .unwrap_or(child)
    }
}

/// Growing the receipt moves at most a chunk. Once its length is known, each
/// remaining charge copies one chunk into the flat public receipt.
#[derive(Default)]
struct Operations {
    chunks: Vec<Vec<ReceiptOp>>,
    tail: Vec<ReceiptOp>,
    collected: Vec<ReceiptOp>,
    next: usize,
}
impl Operations {
    const CHUNK: usize = 128;

    #[inline]
    fn push(&mut self, op: ReceiptOp) {
        if self.tail.len() == Self::CHUNK {
            self.chunks.push(core::mem::replace(
                &mut self.tail,
                Vec::with_capacity(Self::CHUNK),
            ));
        }
        self.tail.push(op);
    }

    #[inline]
    fn push_direct(&mut self, op: ReceiptOp) {
        self.tail.push(op);
    }

    fn collect_one(&mut self) -> Option<Vec<ReceiptOp>> {
        if self.chunks.is_empty() {
            return Some(core::mem::take(&mut self.tail));
        }
        if self.next == 0 {
            self.collected
                .reserve_exact(self.chunks.len() * Self::CHUNK + self.tail.len());
        }
        if let Some(chunk) = self.chunks.get_mut(self.next) {
            self.collected.append(&mut core::mem::take(chunk));
            self.next += 1;
            return None;
        }
        self.collected.append(&mut self.tail);
        Some(core::mem::take(&mut self.collected))
    }
}

pub struct ReceiptDiffJob {
    arena: FragmentArena,
    base: Option<FragmentId>,
    root: FragmentId,
    ops: Operations,
    initial: Option<Pair>,
    lists: Vec<Children>,
    unmatched: Unmatched,
    finished: bool,
}
impl ReceiptDiffJob {
    pub fn new(arena: &FragmentArena, base: Option<FragmentId>, root: FragmentId) -> Self {
        if let Some(id) = base {
            arena.retain(id)
        }
        arena.retain(root);
        let visit = |id| Visit {
            id,
            place: Placement::default(),
        };
        Self {
            arena: arena.clone(),
            base,
            root,
            ops: Operations::default(),
            initial: Some(Pair {
                old: base.map(visit),
                new: Some(visit(root)),
            }),
            lists: vec![],
            unmatched: Unmatched::default(),
            finished: false,
        }
    }
    /// Compare against the current boundary replacements, borrowing them in place.
    pub(crate) async fn diff_with_patches(
        arena: &FragmentArena,
        base: Option<FragmentId>,
        root: FragmentId,
        live: &PatchedLive,
        above: &Pages<u32>,
        slices: &LayoutCheckpoints,
    ) -> (LayoutReceipt, Vec<NodeKey>) {
        let mut diff = Self::new(arena, base, root);
        let mut consumed = Vec::new();
        let mut patches = (!live.is_empty()).then_some(DiffOverrides {
            live,
            above,
            consumed: &mut consumed,
        });
        let receipt = slices
            .advance(|budget| diff.step_patched(budget, &mut patches))
            .await;
        (receipt, consumed)
    }

    fn unmatched(
        &mut self,
        k: SceneKey,
        visit: Visit,
        old: bool,
        patches: &mut Option<DiffOverrides<'_>>,
    ) {
        if let Some(mut pair) = self.unmatched.take(k, None) {
            if old {
                pair.old = Some(visit)
            } else {
                pair.new = Some(visit)
            }
            self.compare(pair, patches);
        } else {
            self.unmatched.insert(k, Edge { visit, old });
        }
    }
    fn match_entries(
        &mut self,
        old: Option<Visit>,
        new: Option<Visit>,
        patches: &mut Option<DiffOverrides<'_>>,
    ) {
        match (old, new) {
            (Some(a), Some(b)) if a.id == b.id && a.place == b.place && patches.is_none() => {}
            (Some(a), None) if self.base.is_some() => {
                self.unmatched(self.arena.with(a.id, key), a, true, patches)
            }
            (None, Some(b)) if self.base.is_some() => {
                self.unmatched(self.arena.with(b.id, key), b, false, patches)
            }
            (None, None) => {}
            _ => self.compare(Pair { old, new }, patches),
        }
    }
    fn compare(&mut self, pair: Pair, patches: &mut Option<DiffOverrides<'_>>) {
        let has_children = match (pair.old, pair.new) {
            (Some(a), Some(b)) => {
                let store = self.arena.store.borrow();
                let new = &store.fragments.get(&b.id).expect("unknown fragment").0;
                let k = key(new);
                let old = if a.id == b.id {
                    new
                } else {
                    let previous = &store.fragments.get(&a.id).expect("unknown fragment").0;
                    let old_key = key(previous);
                    if old_key != k {
                        // Each edge can immediately meet its opposite. Those
                        // comparisons have equal keys and cannot split again.
                        drop(store);
                        self.unmatched(old_key, a, true, patches);
                        self.unmatched(k, b, false, patches);
                        return;
                    }
                    previous
                };
                if a.place.parent != b.place.parent || a.place.offset != b.place.offset {
                    self.ops.push(ReceiptOp::Replace {
                        key: k,
                        parent: b.place.parent,
                        offset: b.place.offset,
                    })
                }
                if a.place.ordinal != b.place.ordinal {
                    self.ops.push(ReceiptOp::Reorder {
                        key: k,
                        ordinal: b.place.ordinal,
                    })
                }
                if a.id == b.id {
                    !new.children.is_empty()
                        && patches
                            .as_ref()
                            .is_some_and(|ov| ov.above.contains_key(&new.node))
                } else {
                    let new_geo = Geometry::from(new);
                    if new_geo != Geometry::from(old) {
                        self.ops.push(ReceiptOp::Update {
                            key: k,
                            geometry: new_geo,
                        })
                    }
                    !old.children.is_empty() || !new.children.is_empty()
                }
            }
            (_, Some(b)) => {
                let (k, geometry, ch) = self.arena.with(b.id, |f| {
                    (key(f), Geometry::from(f), !f.children.is_empty())
                });
                self.ops.push(ReceiptOp::Insert {
                    key: k,
                    record: SceneRecord {
                        geometry,
                        placement: b.place,
                    },
                });
                ch
            }
            (Some(a), None) => {
                let (k, ch) = self.arena.with(a.id, |f| (key(f), !f.children.is_empty()));
                self.ops.push(ReceiptOp::Remove { key: k });
                ch
            }
            (None, None) => unreachable!(),
        };
        if has_children {
            self.lists.push(Children {
                old: pair.old.map(|v| v.id),
                new: pair.new.map(|v| v.id),
                index: 0,
            })
        }
    }
    fn advance(&mut self, patches: &mut Option<DiffOverrides<'_>>) {
        if let Some(cursor) = self.lists.last_mut() {
            let idx = cursor.index;
            let old_id = cursor.old;
            let new_id = cursor.new;
            enum Step {
                Skip(usize),
                Visit(Option<Visit>, Option<Visit>, usize),
            }
            let step = {
                let store = self.arena.store.borrow();
                let old = old_id.map(|id| &store.fragments.get(&id).expect("unknown fragment").0);
                let new = new_id.map(|id| &store.fragments.get(&id).expect("unknown fragment").0);
                let len = old
                    .map_or(0, |f| f.children.len())
                    .max(new.map_or(0, |f| f.children.len()));
                let old_has_patch = old.is_some_and(|f| {
                    patches
                        .as_ref()
                        .is_some_and(|ov| ov.above.contains_key(&f.node))
                });
                if idx % CHUNK_SIZE == 0
                    && !old_has_patch
                    && old.zip(new).is_some_and(|(a, b)| {
                        a.children.chunk_ptr_eq(&b.children, idx / CHUNK_SIZE)
                    })
                {
                    Step::Skip(len)
                } else {
                    let child = |f: Option<&Fragment>| -> Option<Visit> {
                        let f = f?;
                        let c = f.children.get(idx)?;
                        Some(Visit {
                            id: c.fragment,
                            place: Placement {
                                parent: Some(key(f)),
                                ordinal: idx,
                                offset: c.offset,
                            },
                        })
                    };
                    let mut a = child(old);
                    let b = child(new);
                    if let (Some(visit), Some(ov)) = (&mut a, patches.as_mut()) {
                        let f = &store.fragments.get(&visit.id).expect("unknown fragment").0;
                        if let Some(live_id) = boundary_patch(ov.live, f) {
                            visit.id = live_id;
                            ov.consumed.push(f.node);
                        }
                    }
                    Step::Visit(a, b, len)
                }
            };
            match step {
                Step::Skip(len) => {
                    cursor.index += CHUNK_SIZE;
                    if cursor.index >= len {
                        self.lists.pop();
                    }
                }
                Step::Visit(a, b, len) => {
                    cursor.index += 1;
                    if cursor.index == len {
                        self.lists.pop();
                    }
                    self.match_entries(a, b, patches);
                }
            }
            return;
        }
        if let Some(pair) = self.unmatched.next_edge() {
            self.compare(pair, patches);
        }
    }
    /// Each charge admits at most 256 entries or fragment visits.
    pub fn step(&mut self, budget: &mut Budget) -> Option<LayoutReceipt> {
        self.step_patched(budget, &mut None)
    }
    /// Takes back the receipt this diff has just returned, for a job that applies the
    /// writes queued behind its layout before it accepts it: the diff holds the receipt
    /// as a list it has not finished, and `kept` returns it.
    pub(crate) fn keep(&mut self, receipt: LayoutReceipt) {
        self.arena
            .retire_values(core::mem::take(&mut self.ops.chunks));
        self.ops.tail = receipt.ops;
        self.finished = false;
    }
    /// The receipt `keep` took back.
    pub(crate) fn kept(&mut self) -> LayoutReceipt {
        self.finished = true;
        LayoutReceipt {
            base_root: self.base,
            new_root: self.root,
            ops: core::mem::take(&mut self.ops.tail),
        }
    }
    fn step_cold_batch(
        initial: &mut Option<Pair>,
        lists: &mut Vec<Children>,
        ops: &mut Operations,
        store: &crate::fragment::Storage,
        direct: bool,
    ) {
        if let Some(pair) = initial.take() {
            let b = pair.new.unwrap();
            let f = &store.fragments.get(&b.id).expect("unknown fragment").0;
            let op = ReceiptOp::Insert {
                key: key(f),
                record: SceneRecord {
                    geometry: Geometry::from(f),
                    placement: b.place,
                },
            };
            if direct {
                ops.push_direct(op);
            } else {
                ops.push(op);
            }
            if !f.children.is_empty() {
                lists.push(Children {
                    old: None,
                    new: Some(b.id),
                    index: 0,
                });
            }
        }
        let mut remaining = 256usize;
        while remaining > 0 {
            let Some(last) = lists.last() else {
                break;
            };
            let parent_id = last.new.unwrap();
            let mut idx = last.index;
            let parent = &store.fragments.get(&parent_id).expect("unknown fragment").0;
            let parent_key = key(parent);
            let len = parent.children.len();
            let mut descended_mid: Option<(FragmentId, usize)> = None;
            let mut descended: Option<FragmentId> = None;
            while remaining > 0 && idx < len {
                let (slice, in_chunk) = if let Some(all) = parent.children.single_slice() {
                    (all, idx)
                } else {
                    (
                        parent.children.chunk_slice(idx / CHUNK_SIZE),
                        idx % CHUNK_SIZE,
                    )
                };
                let base_idx = idx;
                let take = (slice.len() - in_chunk).min(remaining).min(len - idx);
                for (offset, c) in slice[in_chunk..in_chunk + take].iter().enumerate() {
                    if remaining == 0 {
                        break;
                    }
                    let cur_idx = base_idx + offset;
                    idx = cur_idx + 1;
                    remaining -= 1;
                    let f = &store
                        .fragments
                        .get(&c.fragment)
                        .expect("unknown fragment")
                        .0;
                    let f_key = key(f);
                    let op = ReceiptOp::Insert {
                        key: f_key,
                        record: SceneRecord {
                            geometry: Geometry::from(f),
                            placement: Placement {
                                parent: Some(parent_key),
                                ordinal: cur_idx,
                                offset: c.offset,
                            },
                        },
                    };
                    if direct {
                        ops.push_direct(op);
                    } else {
                        ops.push(op);
                    }
                    if !f.children.is_empty() {
                        if direct {
                            if let Some(sub) = f.children.single_slice() {
                                if sub.len() <= remaining {
                                    let mut sub_desc = None;
                                    for (si, gc) in sub.iter().enumerate() {
                                        remaining -= 1;
                                        let gf = &store
                                            .fragments
                                            .get(&gc.fragment)
                                            .expect("unknown fragment")
                                            .0;
                                        ops.push_direct(ReceiptOp::Insert {
                                            key: key(gf),
                                            record: SceneRecord {
                                                geometry: Geometry::from(gf),
                                                placement: Placement {
                                                    parent: Some(f_key),
                                                    ordinal: si,
                                                    offset: gc.offset,
                                                },
                                            },
                                        });
                                        if !gf.children.is_empty() {
                                            sub_desc = Some((si + 1, gc.fragment));
                                            break;
                                        }
                                    }
                                    if let Some((next_si, gf_id)) = sub_desc {
                                        if next_si < sub.len() {
                                            descended_mid = Some((c.fragment, next_si));
                                        }
                                        descended = Some(gf_id);
                                        break;
                                    }
                                    if remaining == 0 {
                                        break;
                                    }
                                    continue;
                                }
                            }
                        }
                        descended = Some(c.fragment);
                        break;
                    }
                }
                if descended.is_some() {
                    break;
                }
            }
            if idx == len {
                lists.pop();
            } else {
                lists.last_mut().unwrap().index = idx;
            }
            if let Some((mid_id, mid_idx)) = descended_mid {
                lists.push(Children {
                    old: None,
                    new: Some(mid_id),
                    index: mid_idx,
                });
            }
            if let Some(child_id) = descended {
                lists.push(Children {
                    old: None,
                    new: Some(child_id),
                    index: 0,
                });
            }
        }
    }
    fn step_patched(
        &mut self,
        budget: &mut Budget,
        patches: &mut Option<DiffOverrides<'_>>,
    ) -> Option<LayoutReceipt> {
        if self.finished {
            return None;
        }
        let cold = self.base.is_none() && patches.is_none();
        if cold {
            let direct = self.ops.chunks.is_empty() && budget.remaining >= 64;
            let store = self.arena.store.borrow();
            if direct && self.ops.tail.is_empty() {
                self.ops.tail.reserve(store.fragments.len());
            }
            while budget.charge(1) {
                Self::step_cold_batch(
                    &mut self.initial,
                    &mut self.lists,
                    &mut self.ops,
                    &store,
                    direct,
                );
                if self.lists.is_empty() {
                    if let Some(ops) = self.ops.collect_one() {
                        drop(store);
                        core::mem::take(&mut self.unmatched).retire(&self.arena);
                        self.finished = true;
                        return Some(LayoutReceipt {
                            base_root: self.base,
                            new_root: self.root,
                            ops,
                        });
                    }
                }
            }
            return None;
        }
        while budget.charge(1) {
            if let Some(pair) = self.initial.take() {
                self.match_entries(pair.old, pair.new, patches)
            }
            let mut work = 0;
            while work < 256 {
                if self.lists.is_empty() && self.unmatched.is_empty() {
                    break;
                }
                self.advance(patches);
                // A sparse edit can allocate or free two pages per child.
                // Account for both even when the live page count is unchanged.
                work += 1 + 3 * self.unmatched.take_page_changes();
            }
            if self.lists.is_empty() && self.unmatched.is_empty() {
                if let Some(ops) = self.ops.collect_one() {
                    // Its directory, empty of entries, goes a chunk a step too.
                    core::mem::take(&mut self.unmatched).retire(&self.arena);
                    self.finished = true;
                    return Some(LayoutReceipt {
                        base_root: self.base,
                        new_root: self.root,
                        ops,
                    });
                }
            }
        }
        None
    }
}
impl Drop for ReceiptDiffJob {
    fn drop(&mut self) {
        if !self.finished {
            self.arena.retire_values(core::mem::take(&mut self.lists));
            core::mem::take(&mut self.unmatched).retire(&self.arena);
            self.arena
                .retire_values(core::mem::take(&mut self.ops.chunks));
        }
        if let Some(id) = self.base {
            self.arena.release(id)
        }
        self.arena.release(self.root)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SceneModel {
    pub root: Option<FragmentId>,
    pub records: HashMap<SceneKey, SceneRecord>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotRequired;
pub fn apply_receipt(
    scene: &mut SceneModel,
    receipt: &LayoutReceipt,
) -> Result<(), SnapshotRequired> {
    if scene.root != receipt.base_root {
        return Err(SnapshotRequired);
    }
    // A move across unmatched ancestors may retire and insert the same key in one transition.
    for op in &receipt.ops {
        if let ReceiptOp::Remove { key } = op {
            scene.records.remove(key);
        }
    }
    for op in &receipt.ops {
        match op {
            ReceiptOp::Insert { key, record } => {
                scene.records.insert(*key, record.clone());
            }
            ReceiptOp::Update { key, geometry } => {
                scene.records.get_mut(key).unwrap().geometry = geometry.clone()
            }
            ReceiptOp::Replace {
                key,
                parent,
                offset,
            } => {
                let p = &mut scene.records.get_mut(key).unwrap().placement;
                p.parent = *parent;
                p.offset = *offset;
            }
            ReceiptOp::Reorder { key, ordinal } => {
                scene.records.get_mut(key).unwrap().placement.ordinal = *ordinal
            }
            ReceiptOp::Remove { .. } => {}
        }
    }
    scene.root = Some(receipt.new_root);
    Ok(())
}
pub fn fresh_walk(arena: &FragmentArena, root: FragmentId) -> SceneModel {
    let mut records = HashMap::new();
    let mut stack = vec![(root, Placement::default())];
    while let Some((id, placement)) = stack.pop() {
        arena.with(id, |f| {
            records.insert(
                key(f),
                SceneRecord {
                    geometry: Geometry::from(f),
                    placement,
                },
            );
            for (ordinal, c) in f.children.iter().enumerate() {
                stack.push((
                    c.fragment,
                    Placement {
                        parent: Some(key(f)),
                        offset: c.offset,
                        ordinal,
                    },
                ))
            }
        });
    }
    SceneModel {
        root: Some(root),
        records,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A leaf on a page of its own, which a table keyed by scene key indexes sparsely.
    fn fragment(arena: &FragmentArena, index: u32, children: &[FragmentId]) -> FragmentId {
        arena.insert(Fragment {
            node: NodeKey {
                index: index * 256,
                generation: 1,
            },
            children: children
                .iter()
                .map(|&fragment| PlacedChild {
                    fragment,
                    offset: LayoutPoint::default(),
                })
                .collect(),
            ..Default::default()
        })
    }

    #[test]
    fn a_one_row_shift_leaves_only_two_pending_edges() {
        let arena = FragmentArena::default();
        let mut ids: Vec<_> = (1..=1024).map(|i| fragment(&arena, i, &[])).collect();
        let old = fragment(&arena, 0, &ids);
        ids.rotate_left(1);
        let new = fragment(&arena, 0, &ids);
        let mut job = ReceiptDiffJob::new(&arena, Some(old), new);
        assert!(job.step(&mut Budget::new(1)).is_none());
        assert_eq!(job.unmatched.len(), 2);
        assert_eq!(job.unmatched.by_id.capacity(), 0);
        let receipt = job.step(&mut Budget::new(32)).unwrap();
        let mut scene = fresh_walk(&arena, old);
        apply_receipt(&mut scene, &receipt).unwrap();
        assert_eq!(scene, fresh_walk(&arena, new));
    }

    #[test]
    fn a_rotated_window_matches_sparse_keys_across_the_page_threshold() {
        for count in [32, 34] {
            let arena = FragmentArena::default();
            let mut ids: Vec<_> = (1..=count).map(|i| fragment(&arena, i, &[])).collect();
            let half = ids.len() / 2;
            let old = fragment(&arena, 0, &ids);
            ids.rotate_left(half);
            let new = fragment(&arena, 0, &ids);
            let mut job = ReceiptDiffJob::new(&arena, Some(old), new);
            let pair = job.initial.take().unwrap();
            job.match_entries(pair.old, pair.new, &mut None);
            for _ in 0..half {
                job.advance(&mut None);
            }
            // All the old and new keys differ until the two halves meet.
            assert_eq!(job.unmatched.len(), ids.len());
            assert_eq!(job.unmatched.directory_chunks() == 0, count == 32);
            let receipt = loop {
                if let Some(receipt) = job.step(&mut Budget::new(1)) {
                    break receipt;
                }
            };
            assert_eq!(receipt.ops.len(), ids.len());
            let mut scene = fresh_walk(&arena, old);
            apply_receipt(&mut scene, &receipt).unwrap();
            assert_eq!(scene, fresh_walk(&arena, new));
        }
    }

    #[test]
    fn neighboring_edges_share_one_page_at_the_first_growth() {
        let arena = FragmentArena::default();
        let mut table = Unmatched::default();
        for index in 0..5 {
            let id = arena.insert(Fragment {
                node: NodeKey {
                    index,
                    generation: 1,
                },
                ..Default::default()
            });
            let visit = Visit {
                id,
                place: Placement::default(),
            };
            table.insert(arena.with(id, key), Edge { visit, old: true });
        }
        assert_eq!(table.take_page_changes(), 1);
        table.retire(&arena);
    }

    #[test]
    fn matching_requires_the_full_key_and_ignores_stale_heap_entries() {
        let arena = FragmentArena::default();
        let id = fragment(&arena, 1, &[]);
        let stale = fragment(&arena, 2, &[]);
        let visit = Visit {
            id,
            place: Placement::default(),
        };
        let node = NodeKey {
            index: 7,
            generation: 1,
        };
        let other = NodeKey {
            generation: 2,
            ..node
        };
        let mut table = Unmatched::default();
        for i in 0..=Unmatched::LIMIT as u32 {
            table.insert((node, i), Edge { visit, old: true });
            assert!(table.take((other, i), None).is_none());
            assert!(table.take((node, i + 1), None).is_none());
            assert!(table.take((node, i), Some(stale)).is_none());
        }
        for i in 0..=Unmatched::LIMIT as u32 {
            let pair = table.take((node, i), Some(id)).unwrap();
            assert_eq!(pair.old.unwrap().id, id);
            assert!(pair.new.is_none());
        }
        table.retire(&arena);
    }

    #[test]
    fn a_diff_yields_while_indexing_many_sparse_edges() {
        let arena = FragmentArena::default();
        let ids: Vec<_> = (1..=256).map(|i| fragment(&arena, i, &[])).collect();
        let old = fragment(&arena, 0, &ids[..128]);
        let new = fragment(&arena, 0, &ids[128..]);
        let mut job = ReceiptDiffJob::new(&arena, Some(old), new);
        assert!(job.step(&mut Budget::new(1)).is_none());
        // Each visit costs one unit and creates two pages at three units each.
        assert_eq!(job.unmatched.len(), 2 * 256usize.div_ceil(7));
        let mut scene = fresh_walk(&arena, old);
        loop {
            if let Some(receipt) = job.step(&mut Budget::new(1)) {
                apply_receipt(&mut scene, &receipt).unwrap();
                break;
            }
        }
        assert_eq!(scene, fresh_walk(&arena, new));
    }

    #[test]
    fn a_stationary_parent_still_compares_live_descendants() {
        let arena = FragmentArena::default();
        let leaf = fragment(&arena, 3, &[]);
        let group = fragment(&arena, 2, &[leaf]);
        let root = fragment(&arena, 1, &[group]);
        let node = arena.with(leaf, |f| f.node);
        let replacement = arena.insert(Fragment {
            node,
            size: LayoutSize {
                width: LayoutUnit::from_raw(17),
                ..Default::default()
            },
            ..Default::default()
        });
        let mut live = PatchedLive::default();
        live.insert(node, (replacement, Vec::new()));
        let mut above = Pages::default();
        for id in [root, group] {
            above.insert(arena.with(id, |f| f.node), 1);
        }
        let mut consumed = Vec::new();
        let mut diff = ReceiptDiffJob::new(&arena, Some(root), root);
        let mut patches = Some(DiffOverrides {
            live: &live,
            above: &above,
            consumed: &mut consumed,
        });
        let receipt = diff
            .step_patched(&mut Budget::new(1), &mut patches)
            .unwrap();
        assert_eq!(consumed, [node]);
        let mut scene = fresh_walk(&arena, root);
        scene.records.get_mut(&(node, 0)).unwrap().geometry =
            arena.with(replacement, |f| Geometry::from(f));
        apply_receipt(&mut scene, &receipt).unwrap();
        assert_eq!(scene, fresh_walk(&arena, root));
    }

    #[test]
    fn a_finished_diff_hands_its_unmatched_directory_to_the_arena() {
        for leaves in [2_048, 16_384] {
            let arena = FragmentArena::default();
            let ids: Vec<_> = (2..2 + leaves).map(|i| fragment(&arena, i, &[])).collect();
            let old = fragment(&arena, 0, &[fragment(&arena, leaves + 2, &ids)]);
            let new = fragment(&arena, 0, &[fragment(&arena, leaves + 3, &ids)]);

            // A completed diff releases its sparse chunks incrementally as entries match,
            // leaving zero retained directory chunks when finished or dropped.
            let mut job = ReceiptDiffJob::new(&arena, Some(old), new);
            let mut most = 0;
            let receipt = loop {
                let receipt = job.step(&mut Budget::new(1));
                most = most.max(job.unmatched.len());
                if let Some(receipt) = receipt {
                    break receipt;
                }
            };
            assert_eq!(receipt.ops.len(), 2 + leaves as usize);
            assert!(most > 1_024, "{most} unmatched entries at once");
            assert_eq!(job.unmatched.directory_chunks(), 0);
            let mut queue = arena.release_queue();
            while !queue.is_empty() {
                assert_eq!(queue.drain(1), 1);
            }
            drop(job);
            assert!(queue.is_empty());

            // A diff dropped while its unmatched directory is populated hands every
            // live directory chunk to the arena's release queue, one chunk a step.
            let mut aborted = ReceiptDiffJob::new(&arena, Some(old), new);
            while aborted.unmatched.len() < most {
                assert!(aborted.step(&mut Budget::new(1)).is_none());
            }
            let live = aborted.unmatched.len();
            let chunks = (2 * live - 1).div_ceil(256);
            drop(aborted);
            let mut steps = 0;
            while !queue.is_empty() {
                assert_eq!(queue.drain(1), 1);
                steps += 1;
            }
            assert!(steps >= chunks, "{steps} release steps for {chunks} chunks");
            println!("{leaves} leaves: {live} live at drop, {steps} release steps");
        }
    }
}
