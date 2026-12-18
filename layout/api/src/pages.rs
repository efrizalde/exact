//! Sparse tables for the arena's increasing fragment ids and the tree's node keys.
//! A growing page moves at most 256 slots. Only occupied pages and their chunks are indexed.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{FragmentId, NodeKey};

pub trait PageKey {
    fn slot(&self) -> u128;
}
impl PageKey for u32 {
    #[inline(always)]
    fn slot(&self) -> u128 {
        u128::from(*self)
    }
}
impl PageKey for FragmentId {
    #[inline(always)]
    fn slot(&self) -> u128 {
        u128::from(self.0)
    }
}
impl PageKey for NodeKey {
    #[inline(always)]
    fn slot(&self) -> u128 {
        (u128::from(self.generation) << 32) | u128::from(self.index)
    }
}

impl PageKey for crate::SceneKey {
    #[inline(always)]
    fn slot(&self) -> u128 {
        (u128::from(self.1) << 64) | self.0.slot()
    }
}

const PAGES_PER_CHUNK: usize = 256;
const ABSENT: u32 = u32::MAX;

struct Page<V> {
    number: u128,
    slots: Vec<Option<V>>,
    live: usize,
}

/// A chunked table for the pages that have a live slot. Increasing page numbers
/// address a chunked directory directly from its first chunk with a live page; other
/// page numbers share a chunked 128-bit radix index and never shift or rehash.
pub struct Pages<V> {
    index: PageIndex,
    chunks: Vec<Vec<Page<V>>>,
    pages: usize,
    live: usize,
}

impl<V> Default for Pages<V> {
    fn default() -> Self {
        Self {
            index: PageIndex::default(),
            chunks: Vec::new(),
            pages: 0,
            live: 0,
        }
    }
}

/// Non-generic directory from page number to page slot, shared by every table. Its
/// dense chunks, at most `DENSE_CHUNKS`, run from chunk `dense_base` to page
/// `dense_len`; a full chunk left without a page keeps no slots (`remove`).
#[derive(Default)]
struct PageIndex {
    dense: Vec<DenseChunk>,
    dense_base: usize,
    dense_len: usize,
    sparse: Option<Box<SparseIndex>>,
}

/// The slots of up to `PAGES_PER_CHUNK` consecutive pages, `ABSENT` where a page is
/// gone and none once a full chunk has lost every page, and how many are not.
struct DenseChunk {
    slots: Vec<u32>,
    live: usize,
}

impl PageIndex {
    #[inline(always)]
    fn place(&self, slot: u128) -> Option<(usize, usize)> {
        Some((self.get(slot >> 8)?, (slot & 255) as usize))
    }
}

impl<V> Pages<V> {
    #[inline(always)]
    fn page(&self, index: usize) -> &Page<V> {
        &self.chunks[index / PAGES_PER_CHUNK][index % PAGES_PER_CHUNK]
    }

    #[inline(always)]
    fn page_mut(&mut self, index: usize) -> &mut Page<V> {
        &mut self.chunks[index / PAGES_PER_CHUNK][index % PAGES_PER_CHUNK]
    }

    #[inline(always)]
    pub fn get(&self, key: &impl PageKey) -> Option<&V> {
        let (i, at) = self.index.place(key.slot())?;
        self.page(i).slots.get(at)?.as_ref()
    }

    #[inline(always)]
    pub fn get_mut(&mut self, key: &impl PageKey) -> Option<&mut V> {
        let (i, at) = self.index.place(key.slot())?;
        self.page_mut(i).slots.get_mut(at)?.as_mut()
    }

    /// `get` as one body for each table and key: for a caller off a solver's path, which
    /// then holds a call and not the lookup.
    #[inline(never)]
    pub fn find(&self, key: &impl PageKey) -> Option<&V> {
        self.get(key)
    }

    /// `get_mut` as one body for each table and key.
    #[inline(never)]
    pub fn find_mut(&mut self, key: &impl PageKey) -> Option<&mut V> {
        self.get_mut(key)
    }

    fn entry(&mut self, slot: u128) -> &mut Option<V> {
        let number = slot >> 8;
        let i = self
            .index
            .get(number)
            .unwrap_or_else(|| self.push_page(number));
        let page = &mut self.chunks[i / PAGES_PER_CHUNK][i % PAGES_PER_CHUNK];
        let at = (slot & 255) as usize;
        if at >= page.slots.len() {
            page.slots.resize_with(at + 1, || None);
        }
        if page.slots[at].is_none() {
            page.live += 1;
            self.live += 1;
        }
        &mut page.slots[at]
    }

    pub fn get_or_insert_with(&mut self, key: impl PageKey, make: impl FnOnce() -> V) -> &mut V {
        let slot = key.slot();
        if let Some((i, at)) = self.index.place(slot) {
            if self.page(i).slots.get(at).is_some_and(Option::is_some) {
                return self.page_mut(i).slots[at].as_mut().unwrap();
            }
        }
        let value = make();
        self.entry(slot).insert(value)
    }
    pub fn contains_key(&self, key: &impl PageKey) -> bool {
        self.get(key).is_some()
    }
    pub fn insert(&mut self, key: impl PageKey, value: V) -> Option<V> {
        self.entry(key.slot()).replace(value)
    }
    /// Insert into a slot known to be empty (e.g., monotonic fragment ids) without
    /// zero-initializing and replacing a whole `Option<V>` on the stack.
    #[inline]
    pub(crate) fn insert_fresh(&mut self, key: impl PageKey, value: V) {
        self.insert_fresh_with(key, move || value);
    }
    /// Insert into a slot known to be empty, constructing the value directly inside
    /// the destination slot to avoid intermediate stack copies of large fragments.
    #[inline]
    pub(crate) fn insert_fresh_with(&mut self, key: impl PageKey, make: impl FnOnce() -> V) {
        let slot = key.slot();
        let number = slot >> 8;
        let i = self
            .index
            .get(number)
            .unwrap_or_else(|| self.push_page(number));
        let page = &mut self.chunks[i / PAGES_PER_CHUNK][i % PAGES_PER_CHUNK];
        let at = (slot & 255) as usize;
        if at == page.slots.len() {
            page.slots.push(Some(make()));
            page.live += 1;
            self.live += 1;
        } else {
            if at > page.slots.len() {
                page.slots.resize_with(at + 1, || None);
            }
            if page.slots[at].is_none() {
                page.live += 1;
                self.live += 1;
            }
            page.slots[at] = Some(make());
        }
    }

    pub fn remove(&mut self, key: &impl PageKey) -> Option<V> {
        self.remove_if(key, |_| true)
    }

    #[inline]
    pub(crate) fn remove_if(
        &mut self,
        key: &impl PageKey,
        predicate: impl FnOnce(&V) -> bool,
    ) -> Option<V> {
        let slot = key.slot();
        let (i, at) = self.index.place(slot)?;
        let page = &mut self.chunks[i / PAGES_PER_CHUNK][i % PAGES_PER_CHUNK];
        let value = page.slots.get_mut(at)?.take_if(|value| predicate(value))?;
        self.live -= 1;
        page.live -= 1;
        if page.live == 0 {
            self.remove_page(i, slot >> 8);
        }
        Some(value)
    }

    pub fn pop(&mut self) -> Option<V> {
        let page = self.chunks.last_mut()?.last_mut()?;
        let value = loop {
            if let Some(value) = page.slots.pop().unwrap() {
                break value;
            }
        };
        self.live -= 1;
        page.live -= 1;
        if page.live == 0 {
            let number = page.number;
            self.remove_page(self.pages - 1, number);
        }
        Some(value)
    }
    pub fn iter(&self) -> impl Iterator<Item = (u128, &V)> {
        self.chunks.iter().flatten().flat_map(|page| {
            let base = page.number * 256;
            page.slots
                .iter()
                .enumerate()
                .filter_map(move |(i, slot)| Some((base + i as u128, slot.as_ref()?)))
        })
    }
    pub(crate) fn nodes(&self) -> impl Iterator<Item = (NodeKey, &V)> {
        self.iter().map(|(bits, v)| {
            (
                NodeKey {
                    index: bits as u32,
                    generation: (bits >> 32) as u32,
                },
                v,
            )
        })
    }
    pub fn len(&self) -> usize {
        self.live
    }
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    pub(crate) fn page_count(&self) -> usize {
        self.pages
    }

    #[cfg(test)]
    pub(crate) fn directory_chunks(&self) -> usize {
        self.index.dense.len() + self.index.sparse.as_deref().map_or(0, |s| s.chunks.len())
    }
}

/// Membership marks for a turn. Sixty-four neighbouring keys share one leaf.
/// The radix tree visits at most one branch per key bit and never rehashes.
#[derive(Default)]
pub struct NodeMarks {
    chunks: Vec<Vec<Mark>>,
    entries: usize,
    count: usize,
}

const MARKS_PER_CHUNK: usize = 256;

#[derive(Clone, Copy)]
enum Mark {
    Leaf { word: u64, bits: u64 },
    Branch { bit: u64, children: [usize; 2] },
}

impl NodeMarks {
    fn mark(&self, index: usize) -> Mark {
        self.chunks[index / MARKS_PER_CHUNK][index % MARKS_PER_CHUNK]
    }

    fn write_mark(&mut self, index: usize, mark: Mark) {
        self.chunks[index / MARKS_PER_CHUNK][index % MARKS_PER_CHUNK] = mark;
    }

    fn push_mark(&mut self, mark: Mark) -> usize {
        let index = self.entries;
        if self.chunks.len() == index / MARKS_PER_CHUNK {
            let capacity = if index == 0 { 4 } else { MARKS_PER_CHUNK };
            self.chunks.push(Vec::with_capacity(capacity));
        }
        self.chunks.last_mut().unwrap().push(mark);
        self.entries += 1;
        index
    }

    fn leaf(&self, word: u64) -> (usize, u64, u64) {
        let mut index = 0;
        loop {
            match self.mark(index) {
                Mark::Leaf { word, bits } => return (index, word, bits),
                Mark::Branch { bit, children } => index = children[usize::from(word & bit != 0)],
            }
        }
    }

    pub fn insert(&mut self, key: NodeKey) -> bool {
        let slot = key.slot() as u64;
        let (word, bit) = (slot / 64, 1 << (slot % 64));
        let mark = Mark::Leaf { word, bits: bit };
        if self.entries == 0 {
            self.push_mark(mark);
        } else {
            let (index, found, bits) = self.leaf(word);
            if found == word {
                if bits & bit != 0 {
                    return false;
                }
                self.write_mark(
                    index,
                    Mark::Leaf {
                        word,
                        bits: bits | bit,
                    },
                );
            } else {
                self.split(word, found, mark);
            }
        }
        self.count += 1;
        true
    }

    #[inline(never)]
    fn split(&mut self, word: u64, found: u64, mark: Mark) {
        // The highest differing bit splits above each less significant branch.
        let split = 1 << (63 - (found ^ word).leading_zeros());
        let mut index = 0;
        while let Mark::Branch { bit, children } = self.mark(index) {
            if bit <= split {
                break;
            }
            index = children[usize::from(word & bit != 0)];
        }
        let old = self.push_mark(self.mark(index));
        let new = self.push_mark(mark);
        let children = if word & split == 0 {
            [new, old]
        } else {
            [old, new]
        };
        self.write_mark(
            index,
            Mark::Branch {
                bit: split,
                children,
            },
        );
    }

    pub fn contains(&self, key: &NodeKey) -> bool {
        if self.entries == 0 {
            return false;
        }
        let slot = key.slot() as u64;
        let (_, word, bits) = self.leaf(slot / 64);
        word == slot / 64 && bits & (1 << (slot % 64)) != 0
    }

    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn clear(&mut self) {
        self.count = 0;
        self.entries = 0;
        if self.chunks.capacity() > 8 {
            self.chunks = Vec::new();
        } else if let Some(first) = self.chunks.first_mut() {
            first.clear();
            self.chunks.truncate(1);
        }
    }

    #[inline(never)]
    pub fn reclaim(&mut self, arena: &crate::FragmentArena) {
        if self.chunks.len() > 8 {
            arena.retire_list(core::mem::take(&mut self.chunks));
        }
        self.clear();
    }
}

impl<V> Pages<V> {
    fn push_page(&mut self, number: u128) -> usize {
        let index = self.pages;
        if self.chunks.len() == index / PAGES_PER_CHUNK {
            let cap = if index == 0 { 4 } else { PAGES_PER_CHUNK };
            self.chunks.push(Vec::with_capacity(cap));
        }
        let slots = if self
            .chunks
            .last()
            .and_then(|c| c.last())
            .is_some_and(|prev| prev.number.checked_add(1) == Some(number) && prev.live >= 64)
        {
            Vec::with_capacity(PAGES_PER_CHUNK)
        } else {
            Vec::new()
        };
        self.chunks.last_mut().unwrap().push(Page {
            number,
            slots,
            live: 0,
        });
        self.pages += 1;
        self.index.insert(number, index);
        index
    }

    fn remove_page(&mut self, index: usize, number: u128) {
        self.index.remove(number);
        let last_index = self.pages - 1;
        let last_page = self.chunks.last_mut().unwrap().pop().unwrap();
        if self.chunks.last().unwrap().is_empty() {
            self.chunks.pop();
        }
        self.pages = last_index;
        if index != last_index {
            let moved = last_page.number;
            *self.page_mut(index) = last_page;
            self.index.update(moved, index);
        }
    }
}

/// A table's pages, freed from the last: a step drops one page.
struct PageChunks<V> {
    chunks: Vec<Vec<Page<V>>>,
    remaining: usize,
}
impl<V> Iterator for PageChunks<V> {
    type Item = Page<V>;
    fn next(&mut self) -> Option<Page<V>> {
        loop {
            if let Some(page) = self.chunks.last_mut()?.pop() {
                self.remaining -= 1;
                return Some(page);
            }
            self.chunks.pop();
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

/// A table's pages, freed from the last: a step drops one slot.
struct Slots<V>(Vec<Vec<Page<V>>>);
impl<V> Iterator for Slots<V> {
    type Item = ();
    fn next(&mut self) -> Option<()> {
        loop {
            let Some(chunk) = self.0.last_mut() else {
                return None;
            };
            let Some(page) = chunk.last_mut() else {
                self.0.pop();
                continue;
            };
            if page.slots.pop().is_some() {
                return Some(());
            }
            chunk.pop();
        }
    }
}

impl<V: 'static> Pages<V> {
    /// Each release advances one owned slot, or frees a whole page of plain values.
    pub fn retire(self, arena: &crate::FragmentArena) {
        self.index.retire(arena);
        if self.pages == 0 {
            return;
        }
        if !core::mem::needs_drop::<V>() {
            arena.retire_values(PageChunks {
                chunks: self.chunks,
                remaining: self.pages,
            });
        } else {
            arena.retire_steps(Slots(self.chunks));
        }
    }
}

/// The most chunks the dense directory holds: a new one past them moves the first
/// one's pages to the sparse index.
const DENSE_CHUNKS: usize = 64;

impl PageIndex {
    #[inline(always)]
    fn get(&self, number: u128) -> Option<usize> {
        if (number >> 64) == 0 {
            let n = number as usize;
            if n < self.dense_len {
                if self.dense_base == 0 && n < PAGES_PER_CHUNK {
                    let slot = self.dense[0].slots[n];
                    return (slot != ABSENT).then_some(slot as usize);
                }
                let first = self.dense_base * PAGES_PER_CHUNK;
                if n >= first {
                    let i = n - first;
                    let slots = &self.dense[i / PAGES_PER_CHUNK].slots;
                    let slot = slots.get(i % PAGES_PER_CHUNK).copied().unwrap_or(ABSENT);
                    return (slot != ABSENT).then_some(slot as usize);
                }
            }
        }
        self.get_sparse(number)
    }

    #[inline(never)]
    fn get_sparse(&self, number: u128) -> Option<usize> {
        self.sparse.as_deref().and_then(|s| s.get(number))
    }

    /// Where the dense chunks hold `number`, counted from their first chunk.
    #[inline]
    fn dense_position(&self, number: u128) -> Option<usize> {
        let first = (self.dense_base * PAGES_PER_CHUNK) as u128;
        let held = first <= number && number < self.dense_len as u128;
        held.then(|| (number - first) as usize)
    }

    #[inline(never)]
    fn insert(&mut self, number: u128, slot: usize) {
        let slot = u32::try_from(slot).expect("page index fits in u32");
        if let Some(i) = self.dense_position(number) {
            let chunk = &mut self.dense[i / PAGES_PER_CHUNK];
            if chunk.slots.is_empty() {
                chunk.slots = vec![ABSENT; PAGES_PER_CHUNK];
            }
            chunk.live += usize::from(chunk.slots[i % PAGES_PER_CHUNK] == ABSENT);
            chunk.slots[i % PAGES_PER_CHUNK] = slot;
            return;
        }
        if number == self.dense_len as u128 {
            let i = self.dense_len - self.dense_base * PAGES_PER_CHUNK;
            if self.dense.len() == i / PAGES_PER_CHUNK {
                if self.dense.len() == DENSE_CHUNKS {
                    self.demote_first();
                }
                let cap = if self.dense_len == 0 {
                    4
                } else {
                    PAGES_PER_CHUNK
                };
                let slots = Vec::with_capacity(cap);
                self.dense.push(DenseChunk { slots, live: 0 });
            }
            let chunk = self.dense.last_mut().unwrap();
            chunk.slots.push(slot);
            chunk.live += 1;
            self.dense_len += 1;
            return;
        }
        self.sparse
            .get_or_insert_with(Box::default)
            .insert(number, slot);
    }

    #[inline(never)]
    fn update(&mut self, number: u128, slot: usize) {
        let slot = u32::try_from(slot).expect("page index fits in u32");
        if let Some(i) = self.dense_position(number) {
            self.dense[i / PAGES_PER_CHUNK].slots[i % PAGES_PER_CHUNK] = slot;
        } else {
            self.sparse
                .as_deref_mut()
                .expect("page in sparse index")
                .update(number, slot);
        }
    }

    /// A page number below the first dense chunk is never written there again: the
    /// sparse index takes it. A full chunk left without a page gives up its slots here,
    /// so pages that stay do not hold the chunks after them, and no removal moves a
    /// page; a page put back in such a chunk takes 256 slots again (`insert`).
    #[inline(never)]
    fn remove(&mut self, number: u128) {
        let Some(i) = self.dense_position(number) else {
            if let Some(sparse) = self.sparse.as_deref_mut() {
                sparse.remove(number);
                if sparse.root == ABSENT {
                    self.sparse = None;
                }
            }
            return;
        };
        let chunk = &mut self.dense[i / PAGES_PER_CHUNK];
        let slot = &mut chunk.slots[i % PAGES_PER_CHUNK];
        chunk.live -= usize::from(*slot != ABSENT);
        *slot = ABSENT;
        if chunk.live == 0 && chunk.slots.len() == PAGES_PER_CHUNK {
            chunk.slots = Vec::new();
        }
        self.drop_empty_front();
    }

    /// Moves the first dense chunk's pages to the sparse index, at most
    /// `PAGES_PER_CHUNK` of them, and drops the leading chunks left without a page:
    /// what a 65th chunk does, once for each chunk.
    fn demote_first(&mut self) {
        let first = self.dense_base * PAGES_PER_CHUNK;
        let front = self.dense.remove(0);
        self.dense_base += 1;
        let sparse = self.sparse.get_or_insert_with(Box::default);
        for (at, &slot) in front.slots.iter().enumerate() {
            if slot != ABSENT {
                sparse.insert((first + at) as u128, slot);
            }
        }
        self.drop_empty_front();
    }

    fn drop_empty_front(&mut self) {
        let drop_n = self.dense.iter().take_while(|c| c.slots.is_empty()).count();
        if drop_n != 0 {
            self.dense.drain(..drop_n);
            self.dense_base += drop_n;
        }
    }

    #[inline(never)]
    fn retire(self, arena: &crate::FragmentArena) {
        arena.retire_values(self.dense);
        if let Some(sparse) = self.sparse {
            arena.retire_list(sparse.chunks);
        }
    }
}

#[derive(Clone, Copy)]
enum DirNode {
    Leaf {
        number: u128,
        slot: u32,
        parent: u32,
    },
    Branch {
        mask: u128,
        parent: u32,
        children: [u32; 2],
    },
}

impl DirNode {
    fn parent(self) -> u32 {
        match self {
            DirNode::Leaf { parent, .. } | DirNode::Branch { parent, .. } => parent,
        }
    }
}

struct SparseIndex {
    chunks: Vec<Vec<DirNode>>,
    entries: u32,
    root: u32,
}

impl Default for SparseIndex {
    fn default() -> Self {
        Self {
            chunks: Vec::new(),
            entries: 0,
            root: ABSENT,
        }
    }
}

impl SparseIndex {
    fn node(&self, index: u32) -> DirNode {
        let i = index as usize;
        self.chunks[i / PAGES_PER_CHUNK][i % PAGES_PER_CHUNK]
    }

    fn write(&mut self, index: u32, node: DirNode) {
        let i = index as usize;
        self.chunks[i / PAGES_PER_CHUNK][i % PAGES_PER_CHUNK] = node;
    }

    fn set_parent(&mut self, index: u32, new_parent: u32) {
        let updated = match self.node(index) {
            DirNode::Leaf { number, slot, .. } => DirNode::Leaf {
                number,
                slot,
                parent: new_parent,
            },
            DirNode::Branch { mask, children, .. } => DirNode::Branch {
                mask,
                parent: new_parent,
                children,
            },
        };
        self.write(index, updated);
    }

    fn alloc(&mut self, node: DirNode) -> u32 {
        let index = self.entries;
        let i = index as usize;
        if self.chunks.len() == i / PAGES_PER_CHUNK {
            let cap = if i == 0 { 4 } else { PAGES_PER_CHUNK };
            self.chunks.push(Vec::with_capacity(cap));
        }
        self.chunks.last_mut().unwrap().push(node);
        self.entries += 1;
        index
    }

    /// Reclaim a removed node in O(1) by moving the last node into its slot and
    /// releasing empty tail chunks.
    fn free_node(&mut self, dead: u32) {
        self.entries -= 1;
        let last = self.entries;
        let moved = self.chunks.last_mut().unwrap().pop().unwrap();
        if self.chunks.last().unwrap().is_empty() {
            self.chunks.pop();
            let cap = self.chunks.capacity();
            if cap > 8 && self.chunks.len() * 4 <= cap {
                self.chunks.shrink_to(cap / 2);
            }
        }
        if dead == last {
            return;
        }
        self.write(dead, moved);
        let parent = moved.parent();
        if parent == ABSENT {
            debug_assert_eq!(self.root, last);
            self.root = dead;
        } else if let DirNode::Branch {
            mask,
            parent: gp,
            mut children,
        } = self.node(parent)
        {
            if children[0] == last {
                children[0] = dead;
            } else {
                debug_assert_eq!(children[1], last);
                children[1] = dead;
            }
            self.write(
                parent,
                DirNode::Branch {
                    mask,
                    parent: gp,
                    children,
                },
            );
        }
        if let DirNode::Branch { children, .. } = moved {
            self.set_parent(children[0], dead);
            self.set_parent(children[1], dead);
        }
    }

    // A sparse lookup stops at a leaf even for an absent page.
    #[inline]
    fn leaf(&self, number: u128) -> (u32, u128, u32) {
        let mut cur = self.root;
        loop {
            match self.node(cur) {
                DirNode::Leaf {
                    number: found,
                    slot,
                    ..
                } => {
                    return (cur, found, slot);
                }
                DirNode::Branch { mask, children, .. } => {
                    cur = if number & mask == 0 {
                        children[0]
                    } else {
                        children[1]
                    };
                }
            }
        }
    }

    #[inline(never)]
    fn get(&self, number: u128) -> Option<usize> {
        if self.root == ABSENT {
            return None;
        }
        let (_, found, slot) = self.leaf(number);
        (found == number).then_some(slot as usize)
    }

    fn update(&mut self, number: u128, new_slot: u32) {
        let (i, found, _) = self.leaf(number);
        debug_assert_eq!(found, number);
        let i = i as usize;
        let DirNode::Leaf { slot, .. } = &mut self.chunks[i / PAGES_PER_CHUNK][i % PAGES_PER_CHUNK]
        else {
            unreachable!()
        };
        *slot = new_slot;
    }

    fn insert(&mut self, number: u128, slot: u32) {
        let leaf = DirNode::Leaf {
            number,
            slot,
            parent: ABSENT,
        };
        if self.root == ABSENT {
            self.root = self.alloc(leaf);
            return;
        }
        let (_, found, _) = self.leaf(number);
        debug_assert_ne!(found, number);
        let split = 1u128 << (127 - (found ^ number).leading_zeros());
        let mut parent: Option<(u32, usize)> = None;
        let mut cur = self.root;
        while let DirNode::Branch { mask, children, .. } = self.node(cur) {
            if mask < split {
                break;
            }
            let side = usize::from(number & mask != 0);
            parent = Some((cur, side));
            cur = children[side];
        }
        let new_leaf = self.alloc(leaf);
        let side = usize::from(number & split != 0);
        let children = if side == 0 {
            [new_leaf, cur]
        } else {
            [cur, new_leaf]
        };
        let branch_parent = parent.map_or(ABSENT, |(p, _)| p);
        let branch = self.alloc(DirNode::Branch {
            mask: split,
            parent: branch_parent,
            children,
        });
        self.set_parent(new_leaf, branch);
        self.set_parent(cur, branch);
        if let Some((p, p_side)) = parent {
            if let DirNode::Branch {
                mask,
                parent: gp,
                mut children,
            } = self.node(p)
            {
                children[p_side] = branch;
                self.write(
                    p,
                    DirNode::Branch {
                        mask,
                        parent: gp,
                        children,
                    },
                );
            }
        } else {
            self.root = branch;
        }
    }

    fn remove(&mut self, number: u128) {
        let mut cur = self.root;
        if cur == ABSENT {
            return;
        }
        let mut parent: Option<(u32, usize)> = None;
        let mut grand: Option<(u32, usize)> = None;
        loop {
            match self.node(cur) {
                DirNode::Leaf { number: found, .. } => {
                    if found != number {
                        return;
                    }
                    let Some((p, side)) = parent else {
                        self.root = ABSENT;
                        self.free_node(cur);
                        return;
                    };
                    let DirNode::Branch { children, .. } = self.node(p) else {
                        unreachable!();
                    };
                    let sibling = children[1 - side];
                    let new_parent = grand.map_or(ABSENT, |(g, _)| g);
                    self.set_parent(sibling, new_parent);
                    if let Some((g, g_side)) = grand {
                        if let DirNode::Branch {
                            mask,
                            parent: ggp,
                            mut children,
                        } = self.node(g)
                        {
                            children[g_side] = sibling;
                            self.write(
                                g,
                                DirNode::Branch {
                                    mask,
                                    parent: ggp,
                                    children,
                                },
                            );
                        }
                    } else {
                        self.root = sibling;
                    }
                    // Free the higher index first so moving `entries - 1` never relocates
                    // the lower dead index.
                    self.free_node(cur.max(p));
                    self.free_node(cur.min(p));
                    return;
                }
                DirNode::Branch { mask, children, .. } => {
                    let side = usize::from(number & mask != 0);
                    grand = parent;
                    parent = Some((cur, side));
                    cur = children[side];
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_branches_route_every_bit_after_relocation() {
        assert!(core::mem::size_of::<DirNode>() <= 32);
        let mut tree = SparseIndex::default();
        tree.insert(0, 7);
        for bit in (0..128).rev() {
            tree.insert(1 << bit, bit);
        }
        for bit in 0..128 {
            let number = 1 << bit;
            assert_eq!(tree.get(number), Some(bit as usize));
            assert_eq!(tree.get(!number), None);
            tree.update(number, 128 + bit);
            assert_eq!(tree.get(number), Some(128 + bit as usize));
            tree.remove(number);
            assert_eq!(tree.get(number), None);
            assert_eq!(tree.get(0), Some(7));
        }
    }

    #[test]
    fn sparse_and_dense_pages_insert_remove_pop_and_reinsert() {
        let mut pages: Pages<u64> = Pages::default();
        // Dense sequential pages.
        for i in 0..600u32 {
            let key = NodeKey {
                index: i,
                generation: 0,
            };
            assert_eq!(pages.insert(key, u64::from(i)), None);
        }
        assert_eq!(pages.len(), 600);
        // Remove middle dense page completely (256..512).
        for i in 256..512u32 {
            let key = NodeKey {
                index: i,
                generation: 0,
            };
            assert_eq!(pages.remove(&key), Some(u64::from(i)));
        }
        // Sparse out-of-order generations (distinct pages, reverse and scrambled).
        for g in (1..=1000u32).rev() {
            let key = NodeKey {
                index: g % 7,
                generation: g.wrapping_mul(2654435761) | 1,
            };
            pages.insert(key, u64::from(g));
        }
        assert_eq!(pages.len(), 600 - 256 + 1000);
        for g in 1..=1000u32 {
            let key = NodeKey {
                index: g % 7,
                generation: g.wrapping_mul(2654435761) | 1,
            };
            assert_eq!(pages.get(&key), Some(&u64::from(g)));
        }
        // Remove half the sparse keys and verify remaining dense + sparse keys.
        for g in (1..=1000u32).step_by(2) {
            let key = NodeKey {
                index: g % 7,
                generation: g.wrapping_mul(2654435761) | 1,
            };
            assert_eq!(pages.remove(&key), Some(u64::from(g)));
            assert_eq!(pages.get(&key), None);
        }
        for i in (0..256u32).chain(512..600u32) {
            let key = NodeKey {
                index: i,
                generation: 0,
            };
            assert_eq!(pages.get(&key), Some(&u64::from(i)));
        }
        for g in (2..=1000u32).step_by(2) {
            let key = NodeKey {
                index: g % 7,
                generation: g.wrapping_mul(2654435761) | 1,
            };
            assert_eq!(pages.get(&key), Some(&u64::from(g)));
        }
        // Drain via pop().
        let expected = pages.len();
        let mut popped = 0;
        while pages.pop().is_some() {
            popped += 1;
        }
        assert_eq!(popped, expected);
        assert!(pages.is_empty());
        assert_eq!(pages.iter().count(), 0);
        // Re-insert into previously drained dense & sparse slots.
        let k1 = NodeKey {
            index: 300,
            generation: 0,
        };
        let k2 = NodeKey {
            index: 1,
            generation: 99,
        };
        assert_eq!(pages.insert(k1, 11), None);
        assert_eq!(pages.insert(k2, 22), None);
        assert_eq!(pages.get(&k1), Some(&11));
        assert_eq!(pages.get(&k2), Some(&22));
    }

    /// One slot on each page, at the page's first key.
    fn page_key(page: usize) -> NodeKey {
        NodeKey {
            index: u32::try_from(page * 256).unwrap(),
            generation: 0,
        }
    }

    #[test]
    fn increasing_pages_keep_only_the_dense_chunks_that_hold_a_page() {
        const WINDOW: usize = 300;
        for chunks in [8, 64] {
            let mut pages: Pages<usize> = Pages::default();
            let mut most = 0;
            for page in 0..chunks * PAGES_PER_CHUNK {
                assert_eq!(pages.insert(page_key(page), page), None);
                if let Some(gone) = page.checked_sub(WINDOW) {
                    assert_eq!(pages.remove(&page_key(gone)), Some(gone));
                    assert_eq!(pages.get(&page_key(gone)), None);
                }
                let first = page.saturating_sub(WINDOW - 1);
                assert_eq!(pages.index.dense_base, first / PAGES_PER_CHUNK);
                most = most.max(pages.index.dense.len());
            }
            let end = chunks * PAGES_PER_CHUNK;
            for page in end - WINDOW..end {
                assert_eq!(pages.get(&page_key(page)), Some(&page));
            }
            assert_eq!(pages.len(), WINDOW);
            assert_eq!(most, 3, "{chunks} chunks of increasing pages");
            assert!(pages.index.sparse.is_none());

            // Emptied, the dense chunks keep the last one, partly filled, and go on.
            let end = end + 10;
            for page in end - 10..end {
                assert_eq!(pages.insert(page_key(page), page), None);
            }
            for page in end - WINDOW - 10..end {
                assert_eq!(pages.remove(&page_key(page)), Some(page));
            }
            assert!(pages.is_empty());
            assert_eq!(pages.index.dense.len(), 1);
            assert_eq!(pages.insert(page_key(end), end), None);
            assert_eq!(pages.get(&page_key(end)), Some(&end));
            assert!(pages.index.sparse.is_none());

            // A page below the first dense chunk comes back through the sparse index.
            assert_eq!(pages.insert(page_key(5), 5), None);
            assert_eq!(pages.get(&page_key(5)), Some(&5));
            assert!(pages.index.sparse.is_some());
            assert_eq!(pages.remove(&page_key(5)), Some(5));
            assert_eq!(pages.remove(&page_key(end)), Some(end));
            assert!(pages.is_empty());
        }
    }

    #[test]
    fn a_page_that_stays_does_not_keep_the_emptied_chunks_after_it() {
        const WINDOW: usize = 300;
        for chunks in [8, 64] {
            let mut pages: Pages<usize> = Pages::default();
            let mut most = 0;
            for page in 0..chunks * PAGES_PER_CHUNK {
                assert_eq!(pages.insert(page_key(page), page), None);
                if let Some(gone) = page.checked_sub(WINDOW).filter(|&gone| gone != 0) {
                    assert_eq!(pages.remove(&page_key(gone)), Some(gone));
                    assert!(pages.index.sparse.is_none(), "removing {gone} moved pages");
                }
                let held = pages.index.dense.iter().filter(|c| !c.slots.is_empty());
                most = most.max(held.count());
            }
            assert_eq!(most, 4, "{chunks} chunks behind a page that stays");
            assert_eq!(pages.len(), WINDOW + 1);
            assert_eq!(pages.get(&page_key(0)), Some(&0));
            let end = chunks * PAGES_PER_CHUNK;
            for page in end - WINDOW..end {
                assert_eq!(pages.get(&page_key(page)), Some(&page));
            }
            // A page put back in an emptied chunk takes its slots again.
            assert_eq!(pages.get(&page_key(PAGES_PER_CHUNK)), None);
            assert_eq!(pages.insert(page_key(PAGES_PER_CHUNK), 1), None);
            assert_eq!(pages.get(&page_key(PAGES_PER_CHUNK)), Some(&1));
            assert_eq!(pages.remove(&page_key(PAGES_PER_CHUNK)), Some(1));
            assert_eq!(pages.remove(&page_key(0)), Some(0));
            assert_eq!(pages.get(&page_key(0)), None);
            let first = (end - WINDOW) / PAGES_PER_CHUNK;
            assert_eq!(pages.index.dense_base, first, "{chunks} chunks");
            assert!(pages.index.sparse.is_none());
        }
    }

    #[test]
    fn pages_that_stay_in_every_chunk_hold_at_most_the_dense_chunk_limit() {
        for chunks in [72, 576] {
            let mut pages: Pages<usize> = Pages::default();
            let mut most = 0;
            for page in 0..chunks * PAGES_PER_CHUNK {
                assert_eq!(pages.insert(page_key(page), page), None);
                if let Some(gone) = page
                    .checked_sub(1)
                    .filter(|gone| gone % PAGES_PER_CHUNK != 0)
                {
                    assert_eq!(pages.remove(&page_key(gone)), Some(gone));
                }
                most = most.max(pages.index.dense.len());
            }
            assert_eq!(most, DENSE_CHUNKS, "{chunks} chunks of pages that stay");
            for chunk in 0..chunks {
                let page = chunk * PAGES_PER_CHUNK;
                assert_eq!(pages.get(&page_key(page)), Some(&page));
            }
            assert_eq!(pages.len(), chunks + 1);
        }
    }

    #[test]
    fn a_removed_out_of_order_page_lets_increasing_pages_go_on_densely() {
        let mut pages: Pages<usize> = Pages::default();
        assert_eq!(pages.insert(page_key(0), 0), None);
        assert_eq!(pages.insert(page_key(1_000), 1_000), None);
        assert_eq!(pages.remove(&page_key(1_000)), Some(1_000));
        for page in 1..=600 {
            assert_eq!(pages.insert(page_key(page), page), None);
        }
        assert_eq!(pages.index.dense_len, 601);
        assert_eq!(pages.index.dense.len(), 3);
        for page in 0..=600 {
            assert_eq!(pages.get(&page_key(page)), Some(&page));
        }
        assert_eq!(pages.get(&page_key(1_000)), None);
    }

    #[test]
    fn demoted_dense_chunks_release_directory_storage_when_drained() {
        const TOTAL: usize = 256 * PAGES_PER_CHUNK; // 65,536 pages (256 chunks > 64 dense limit)

        // Full drain in ascending order: both dense and sparse directories release all chunks.
        let mut pages: Pages<usize> = Pages::default();
        for page in 0..TOTAL {
            assert_eq!(pages.insert(page_key(page), page), None);
        }
        assert_eq!(pages.index.dense.len(), DENSE_CHUNKS);
        assert!(pages.index.sparse.as_deref().unwrap().chunks.len() > 64);
        for page in 0..TOTAL {
            assert_eq!(pages.remove(&page_key(page)), Some(page));
        }
        assert!(pages.is_empty());
        assert_eq!(pages.index.dense.len(), 0);
        assert!(pages.index.sparse.is_none());

        // Drain leaving page 0 live (demoted into sparse): dense releases all chunks and
        // sparse compacts down to a single live entry and one chunk.
        let mut pages: Pages<usize> = Pages::default();
        for page in 0..TOTAL {
            assert_eq!(pages.insert(page_key(page), page), None);
        }
        for page in 1..TOTAL {
            assert_eq!(pages.remove(&page_key(page)), Some(page));
        }
        assert_eq!(pages.len(), 1);
        assert_eq!(pages.get(&page_key(0)), Some(&0));
        assert_eq!(pages.index.dense.len(), 0);
        let sparse = pages
            .index
            .sparse
            .as_deref()
            .expect("page 0 stays in sparse");
        assert_eq!(sparse.entries, 1);
        assert_eq!(sparse.chunks.len(), 1);
        assert!(sparse.chunks.capacity() <= 8);

        // Removing the last live page drops the sparse directory completely.
        assert_eq!(pages.remove(&page_key(0)), Some(0));
        assert!(pages.is_empty());
        assert_eq!(pages.index.dense.len(), 0);
        assert!(pages.index.sparse.is_none());

        // Drain in descending order as well.
        let mut pages: Pages<usize> = Pages::default();
        for page in 0..TOTAL {
            assert_eq!(pages.insert(page_key(page), page), None);
        }
        for page in (0..TOTAL).rev() {
            assert_eq!(pages.remove(&page_key(page)), Some(page));
        }
        assert!(pages.is_empty());
        assert_eq!(pages.index.dense.len(), 0);
        assert!(pages.index.sparse.is_none());
    }
}
