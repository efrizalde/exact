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
#[inline(always)]
fn frag(store: &crate::fragment::Storage, id: FragmentId) -> &Fragment {
    &store.fragments.get(&id).expect("unknown fragment").0
}

#[inline(always)]
fn resolve_old<'a>(
    store: &'a crate::fragment::Storage,
    patches: &mut Option<DiffOverrides<'_>>,
    mut fid: FragmentId,
) -> (FragmentId, &'a Fragment) {
    let mut f = frag(store, fid);
    if let Some(ov) = patches.as_mut() {
        if let Some(live_id) = boundary_patch(ov.live, f) {
            ov.consumed.push(f.node);
            fid = live_id;
            f = frag(store, fid);
        }
    }
    (fid, f)
}

#[inline(always)]
fn child_slice(list: &ChildList, idx: usize) -> (&[PlacedChild], usize) {
    if let Some(all) = list.single_slice() {
        (all, idx)
    } else {
        (list.chunk_slice(idx / CHUNK_SIZE), idx % CHUNK_SIZE)
    }
}

#[inline]
fn geometry_eq(a: &Fragment, b: &Fragment) -> bool {
    a.size == b.size
        && a.overflow == b.overflow
        && a.padding == b.padding
        && a.border == b.border
        && a.lines == b.lines
        && a.baselines == b.baselines
        && a.scroll == b.scroll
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
    old_count: usize,
    new_count: usize,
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
            old_count: 0,
            new_count: 0,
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
        self.old_count += usize::from(edge.old);
        self.new_count += usize::from(!edge.old);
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
        self.old_count -= usize::from(edge.old);
        self.new_count -= usize::from(!edge.old);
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
    fn push(&mut self, direct: bool, op: ReceiptOp) {
        if !direct && self.tail.len() == Self::CHUNK {
            self.chunks.push(core::mem::replace(
                &mut self.tail,
                Vec::with_capacity(Self::CHUNK),
            ));
        }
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
    old_lists: usize,
    new_lists: usize,
    unmatched: Unmatched,
    finished: bool,
}
impl ReceiptDiffJob {
    #[inline(always)]
    fn push_list(&mut self, children: Children) {
        self.old_lists += usize::from(children.old.is_some());
        self.new_lists += usize::from(children.new.is_some());
        self.lists.push(children);
    }

    #[inline(always)]
    fn pop_list(&mut self) {
        if let Some(children) = self.lists.pop() {
            self.old_lists -= usize::from(children.old.is_some());
            self.new_lists -= usize::from(children.new.is_some());
        }
    }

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
            old_lists: 0,
            new_lists: 0,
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

    #[inline(always)]
    fn advance_list(&mut self, idx: usize, len: usize) {
        if idx >= len {
            self.pop_list();
        } else {
            self.lists.last_mut().unwrap().index = idx;
        }
    }

    #[inline(always)]
    fn emit_insert(&mut self, direct: bool, f: &Fragment, placement: Placement) {
        let record = SceneRecord {
            geometry: Geometry::from(f),
            placement,
        };
        self.ops.push(
            direct,
            ReceiptOp::Insert {
                key: key(f),
                record,
            },
        );
    }

    fn unmatched(
        &mut self,
        k: SceneKey,
        visit: Visit,
        old: bool,
        store: &crate::fragment::Storage,
        patches: &mut Option<DiffOverrides<'_>>,
        direct: bool,
    ) {
        if let Some(mut pair) = self.unmatched.take(k, None) {
            if old {
                pair.old = Some(visit);
            } else {
                pair.new = Some(visit);
            }
            self.compare(pair, store, patches, direct);
        } else {
            self.unmatched.insert(k, Edge { visit, old });
        }
    }

    fn compare(
        &mut self,
        pair: Pair,
        store: &crate::fragment::Storage,
        patches: &mut Option<DiffOverrides<'_>>,
        direct: bool,
    ) {
        let has_children = match (pair.old, pair.new) {
            (Some(a), Some(b)) => {
                if a.id == b.id && a.place == b.place && patches.is_none() {
                    return;
                }
                let new = frag(store, b.id);
                let k = key(new);
                let old = if a.id == b.id {
                    new
                } else {
                    let prev = frag(store, a.id);
                    let old_key = key(prev);
                    if old_key != k {
                        self.unmatched(old_key, a, true, store, patches, direct);
                        self.unmatched(k, b, false, store, patches, direct);
                        return;
                    }
                    prev
                };
                if a.place.parent != b.place.parent || a.place.offset != b.place.offset {
                    let op = ReceiptOp::Replace {
                        key: k,
                        parent: b.place.parent,
                        offset: b.place.offset,
                    };
                    self.ops.push(direct, op);
                }
                if a.place.ordinal != b.place.ordinal {
                    let op = ReceiptOp::Reorder {
                        key: k,
                        ordinal: b.place.ordinal,
                    };
                    self.ops.push(direct, op);
                }
                if a.id == b.id {
                    !new.children.is_empty()
                        && patches
                            .as_ref()
                            .is_some_and(|ov| ov.above.contains_key(&new.node))
                } else {
                    if !geometry_eq(old, new) {
                        let op = ReceiptOp::Update {
                            key: k,
                            geometry: Geometry::from(new),
                        };
                        self.ops.push(direct, op);
                    }
                    !old.children.is_empty() || !new.children.is_empty()
                }
            }
            (None, Some(b)) => {
                let f = frag(store, b.id);
                self.emit_insert(direct, f, b.place);
                !f.children.is_empty()
            }
            (Some(a), None) => {
                let f = frag(store, a.id);
                self.ops.push(direct, ReceiptOp::Remove { key: key(f) });
                !f.children.is_empty()
            }
            (None, None) => unreachable!(),
        };
        if has_children {
            self.push_list(Children {
                old: pair.old.map(|v| v.id),
                new: pair.new.map(|v| v.id),
                index: 0,
            });
        }
    }

    fn step_one_sided(
        &mut self,
        parent_id: FragmentId,
        mut idx: usize,
        is_old: bool,
        store: &crate::fragment::Storage,
        patches: &mut Option<DiffOverrides<'_>>,
        direct: bool,
        work: &mut usize,
        limit: usize,
    ) {
        let parent = frag(store, parent_id);
        let parent_key = key(parent);
        let len = parent.children.len();
        let pure = if is_old {
            self.new_lists == 0 && self.unmatched.new_count == 0
        } else {
            self.old_lists == 0 && self.unmatched.old_count == 0
        };
        let mut descended = None;
        let mut deferred = None;
        while *work < limit && idx < len {
            let (slice, start) = child_slice(&parent.children, idx);
            let run = (slice.len() - start).min(len - idx).min(limit - *work);
            let base_idx = idx;
            for (k, ch) in slice[start..start + run].iter().enumerate() {
                let cur_idx = base_idx + k;
                idx = cur_idx + 1;
                *work += 1;
                let (fid, f) = if is_old {
                    resolve_old(store, patches, ch.fragment)
                } else {
                    (ch.fragment, frag(store, ch.fragment))
                };
                let place = Placement {
                    parent: Some(parent_key),
                    ordinal: cur_idx,
                    offset: ch.offset,
                };
                if !pure {
                    deferred = Some((key(f), Visit { id: fid, place }));
                    break;
                }
                if is_old {
                    self.ops.push(direct, ReceiptOp::Remove { key: key(f) });
                } else {
                    self.emit_insert(direct, f, place);
                }
                if !f.children.is_empty() {
                    descended = Some(Children {
                        old: is_old.then_some(fid),
                        new: (!is_old).then_some(fid),
                        index: 0,
                    });
                    break;
                }
            }
            if descended.is_some() || deferred.is_some() {
                break;
            }
        }
        self.advance_list(idx, len);
        if let Some(child) = descended {
            self.push_list(child);
        } else if let Some((fk, v)) = deferred {
            self.unmatched(fk, v, is_old, store, patches, direct);
            *work += 3 * self.unmatched.take_page_changes();
        }
    }

    fn step_diff_batch(
        &mut self,
        store: &crate::fragment::Storage,
        patches: &mut Option<DiffOverrides<'_>>,
        direct: bool,
        limit: usize,
    ) {
        if let Some(pair) = self.initial.take() {
            self.compare(pair, store, patches, direct);
        }
        let mut work = 0usize;
        while work < limit {
            let Some(last) = self.lists.last() else {
                if self.unmatched.is_empty() {
                    break;
                }
                if let Some(pair) = self.unmatched.next_edge() {
                    self.compare(pair, store, patches, direct);
                }
                work += 1 + 3 * self.unmatched.take_page_changes();
                continue;
            };
            let (old_id, new_id, mut idx) = (last.old, last.new, last.index);
            let (Some(oid), Some(nid)) = (old_id, new_id) else {
                let (pid, is_old) = match (old_id, new_id) {
                    (Some(oid), None) => (oid, true),
                    (None, Some(nid)) => (nid, false),
                    _ => unreachable!(),
                };
                self.step_one_sided(pid, idx, is_old, store, patches, direct, &mut work, limit);
                continue;
            };
            let (old_p, new_p) = (frag(store, oid), frag(store, nid));
            let (old_key, new_key) = (key(old_p), key(new_p));
            let (old_len, new_len) = (old_p.children.len(), new_p.children.len());
            let len = old_len.max(new_len);
            let same_parent = old_key == new_key;
            let old_has_patch = patches
                .as_ref()
                .is_some_and(|ov| ov.above.contains_key(&old_p.node));
            let (mut descended, mut split, mut tail) = (None, None, None);
            while work < limit && idx < len {
                if idx % CHUNK_SIZE == 0
                    && !old_has_patch
                    && old_p
                        .children
                        .chunk_ptr_eq(&new_p.children, idx / CHUNK_SIZE)
                {
                    idx += CHUNK_SIZE;
                    work += 1;
                    continue;
                }
                if idx >= old_len || idx >= new_len {
                    let is_old = idx < old_len;
                    let cur_idx = idx;
                    idx += 1;
                    work += 1;
                    let (ch, pkey) = if is_old {
                        (*old_p.children.get(cur_idx).unwrap(), old_key)
                    } else {
                        (*new_p.children.get(cur_idx).unwrap(), new_key)
                    };
                    let (fid, f) = if is_old {
                        resolve_old(store, patches, ch.fragment)
                    } else {
                        (ch.fragment, frag(store, ch.fragment))
                    };
                    let place = Placement {
                        parent: Some(pkey),
                        ordinal: cur_idx,
                        offset: ch.offset,
                    };
                    tail = Some((key(f), Visit { id: fid, place }, is_old));
                    break;
                }
                let (oslice, o_in) = child_slice(&old_p.children, idx);
                let (nslice, n_in) = child_slice(&new_p.children, idx);
                let run = (oslice.len() - o_in)
                    .min(nslice.len() - n_in)
                    .min(old_len - idx)
                    .min(new_len - idx)
                    .min(limit - work);
                let base_idx = idx;
                for k in 0..run {
                    let cur_idx = base_idx + k;
                    idx = cur_idx + 1;
                    work += 1;
                    let (oc, nc) = (oslice[o_in + k], nslice[n_in + k]);
                    let old_fid = if patches.is_some() {
                        resolve_old(store, patches, oc.fragment).0
                    } else {
                        oc.fragment
                    };
                    if old_fid == nc.fragment
                        && oc.offset == nc.offset
                        && same_parent
                        && patches.is_none()
                    {
                        continue;
                    }
                    let nf = frag(store, nc.fragment);
                    let nk = key(nf);
                    let of = if old_fid == nc.fragment {
                        nf
                    } else {
                        frag(store, old_fid)
                    };
                    let ok = key(of);
                    if ok == nk {
                        if !same_parent || oc.offset != nc.offset {
                            let op = ReceiptOp::Replace {
                                key: nk,
                                parent: Some(new_key),
                                offset: nc.offset,
                            };
                            self.ops.push(direct, op);
                        }
                        let go_down = if old_fid == nc.fragment {
                            !nf.children.is_empty()
                                && patches
                                    .as_ref()
                                    .is_some_and(|ov| ov.above.contains_key(&nf.node))
                        } else {
                            if !geometry_eq(of, nf) {
                                let op = ReceiptOp::Update {
                                    key: nk,
                                    geometry: Geometry::from(nf),
                                };
                                self.ops.push(direct, op);
                            }
                            !of.children.is_empty() || !nf.children.is_empty()
                        };
                        if go_down {
                            descended = Some(Children {
                                old: Some(old_fid),
                                new: Some(nc.fragment),
                                index: 0,
                            });
                            break;
                        }
                    } else {
                        let mk = |parent, offset, id| Visit {
                            id,
                            place: Placement {
                                parent: Some(parent),
                                ordinal: cur_idx,
                                offset,
                            },
                        };
                        split = Some((
                            ok,
                            mk(old_key, oc.offset, old_fid),
                            nk,
                            mk(new_key, nc.offset, nc.fragment),
                        ));
                        break;
                    }
                }
                if descended.is_some() || split.is_some() {
                    break;
                }
            }
            self.advance_list(idx, len);
            if let Some(child) = descended {
                self.push_list(child);
            } else if let Some((ok, ov, nk, nv)) = split {
                self.unmatched(ok, ov, true, store, patches, direct);
                self.unmatched(nk, nv, false, store, patches, direct);
                work += 3 * self.unmatched.take_page_changes();
            } else if let Some((k, v, is_old)) = tail {
                self.unmatched(k, v, is_old, store, patches, direct);
                work += 3 * self.unmatched.take_page_changes();
            }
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
    fn step_patched(
        &mut self,
        budget: &mut Budget,
        patches: &mut Option<DiffOverrides<'_>>,
    ) -> Option<LayoutReceipt> {
        if self.finished {
            return None;
        }
        let arena = self.arena.clone();
        let store = arena.store.borrow();
        // One charge per arena slot covers both walks, including page changes.
        // A later one-unit slice must never have to grow an oversized tail.
        let direct = self.ops.chunks.is_empty()
            && budget.remaining >= 64
            && budget.remaining as usize >= store.fragments.len();
        if self.base.is_none() && patches.is_none() && direct && self.ops.tail.is_empty() {
            self.ops.tail.reserve(store.fragments.len());
        }
        while budget.charge(1) {
            self.step_diff_batch(&store, patches, direct, 256);
            if self.lists.is_empty() && self.unmatched.is_empty() {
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
            {
                let store = arena.store.borrow();
                job.compare(pair, &store, &mut None, false);
                for _ in 0..half {
                    job.step_diff_batch(&store, &mut None, false, 1);
                }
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
