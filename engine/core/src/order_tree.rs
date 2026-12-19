//! Counted B+ tree. Occurrences address their leaf directly. Only moving an
//! entry between two blocks changes its locator.
pub use crate::splices::coalesce_splices;
mod storage;
use crate::{slot::try_box, CoreFault, SlotId};
use alloc::{boxed::Box, vec::Vec};
#[cfg(debug_assertions)]
use core::cell::Cell;
use core::cell::{Ref, RefMut};
pub(crate) use storage::OrderPool;

pub(crate) const FANOUT: usize = 32;
const MIN: usize = FANOUT / 2;
/// Up to six entries need no order arena.
const SMALL_LIMIT: usize = 6;
// Only the root may have fewer than MIN entries. Each additional level
// multiplies the minimum row count by MIN, and the count fits in a u32.
const LEVELS: usize = 1 + u32::BITS as usize / MIN.ilog2() as usize;
#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
pub struct OrderCounters {
    pub tree_steps: u64,
    /// Shared directory nodes copied before a write.
    pub node_copies: u64,
    /// Copied node storage and initialized block entries.
    pub copy_bytes: u64,
    pub nodes_split_or_merged: u64,
}
#[derive(Default, Copy, Clone)]
struct Counts {
    logical_count: u32,
    rendered_count: u32,
}
impl Counts {
    fn add(&mut self, b: Self) {
        self.logical_count += b.logical_count;
        self.rendered_count += b.rendered_count;
    }
    fn subtract(&mut self, b: Self) {
        self.logical_count -= b.logical_count;
        self.rendered_count -= b.rendered_count;
    }
}
/// A block that no entry of its parent names: the order's own links are broken.
fn orphan() -> ! {
    panic!("parent link")
}
/// A descent from the root to a row: each block with the entry taken in it, the last the
/// row's leaf, and the widths of every entry before the row. An order of 2^32 rows whose
/// blocks hold at least `MIN` entries is at most eight blocks deep.
#[derive(Default, Copy, Clone)]
struct Path {
    blocks: [(u64, usize); LEVELS],
    depth: usize,
    before: Counts,
}
#[derive(Copy, Clone, PartialEq, Eq)]
enum Target {
    Child(u64),
    Row(SlotId),
}
#[derive(Copy, Clone)]
struct Entry {
    target: Target,
    counts: Counts,
}
#[derive(Default)]
struct Block {
    parent: Option<u64>,
    entries: Vec<Entry>,
}
fn copy_entries(entries: &[Entry]) -> Result<Vec<Entry>, CoreFault> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(entries.len())?;
    copy.extend_from_slice(entries);
    Ok(copy)
}

fn split_entries(entries: &mut Vec<Entry>, at: usize) -> Result<Vec<Entry>, CoreFault> {
    let right = copy_entries(&entries[at..])?;
    entries.truncate(at);
    Ok(right)
}

impl Block {
    fn counts(&self) -> Counts {
        let mut c = Counts::default();
        for e in &self.entries {
            c.add(e.counts);
        }
        c
    }
}
#[derive(Clone)]
enum Small {
    One((SlotId, u32)),
    Slice(Box<[(SlotId, u32)]>, u32),
}
impl Small {
    fn entries(&self) -> &[(SlotId, u32)] {
        match self {
            Self::One(entry) => core::slice::from_ref(entry),
            Self::Slice(entries, _) => entries,
        }
    }
    fn rendered(&self) -> u32 {
        match self {
            Self::One((_, width)) => *width,
            Self::Slice(_, count) => *count,
        }
    }
    fn try_clone(&self) -> Result<Self, CoreFault> {
        let Self::Slice(entries, count) = self else {
            return Ok(self.clone());
        };
        let mut copy = Vec::new();
        copy.try_reserve_exact(entries.len())?;
        copy.extend_from_slice(entries);
        Ok(Self::Slice(copy.into_boxed_slice(), *count))
    }
}

#[derive(Clone)]
struct BTree {
    storage: storage::Storage,
    root: u64,
    next: u64,
    counts: Counts,
    #[cfg(debug_assertions)]
    work: Cell<OrderCounters>,
}
impl BTree {
    fn new(pool: &OrderPool) -> Result<Self, CoreFault> {
        Ok(Self {
            storage: pool.allocate()?,
            root: 0,
            next: 1,
            counts: Counts::default(),
            #[cfg(debug_assertions)]
            work: Cell::default(),
        })
    }
}

#[derive(Clone)]
enum Repr {
    Small(Small, OrderPool),
    Tree(Box<[BTree; 1]>),
}

#[derive(Clone)]
pub struct CountedOrderTree {
    repr: Repr,
}
impl Default for CountedOrderTree {
    fn default() -> Self {
        Self::new(OrderPool::default())
    }
}

const _: () = assert!(core::mem::size_of::<CountedOrderTree>() <= 32);

impl CountedOrderTree {
    pub(crate) fn new(pool: OrderPool) -> Self {
        Self {
            repr: Repr::Small(Small::Slice(Box::default(), 0), pool),
        }
    }

    #[cfg(test)]
    pub(crate) fn arena_pages_bytes(&self) -> usize {
        match &self.repr {
            Repr::Tree(t) => t[0].storage.pages_bytes(),
            Repr::Small(..) => 0,
        }
    }
    pub(crate) async fn drop_async(self) {
        if let Repr::Tree(t) = self.repr {
            let [tree] = *t;
            tree.storage.drop_async().await;
        }
    }
    pub fn len(&self) -> u32 {
        match &self.repr {
            Repr::Small(small, _) => small.entries().len() as u32,
            Repr::Tree(t) => t[0].counts.logical_count,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn rendered_len(&self) -> u32 {
        match &self.repr {
            Repr::Small(small, _) => small.rendered(),
            Repr::Tree(t) => t[0].counts.rendered_count,
        }
    }
    pub fn counters(&self) -> OrderCounters {
        match &self.repr {
            Repr::Tree(t) => t[0].counters(),
            Repr::Small(..) => OrderCounters::default(),
        }
    }
    pub fn rank_rendered(&self, id: SlotId) -> Result<u32, CoreFault> {
        match &self.repr {
            Repr::Small(small, _) => {
                let mut before = 0u32;
                for &(slot, w) in small.entries() {
                    if slot == id {
                        return Ok(before);
                    }
                    before += w;
                }
                Err(CoreFault::StaleBase)
            }
            Repr::Tree(t) => t[0].rank_rendered(id),
        }
    }
    pub fn rank_logical(&self, id: SlotId) -> Result<u32, CoreFault> {
        match &self.repr {
            Repr::Small(small, _) => small
                .entries()
                .iter()
                .position(|&(slot, _)| slot == id)
                .map(|i| i as u32)
                .ok_or(CoreFault::StaleBase),
            Repr::Tree(t) => t[0].rank_logical(id),
        }
    }
    pub fn select_rendered(&self, mut n: u32) -> Result<(SlotId, u32), CoreFault> {
        match &self.repr {
            Repr::Small(small, _) => {
                if n >= small.rendered() {
                    return Err(CoreFault::OutOfBounds);
                }
                for &(slot, w) in small.entries() {
                    if n < w {
                        return Ok((slot, n));
                    }
                    n -= w;
                }
                Err(CoreFault::OutOfBounds)
            }
            Repr::Tree(t) => t[0].select_rendered(n),
        }
    }
    pub fn select_logical(&self, n: u32) -> Result<SlotId, CoreFault> {
        match &self.repr {
            Repr::Small(small, _) => small
                .entries()
                .get(n as usize)
                .map(|&(slot, _)| slot)
                .ok_or(CoreFault::OutOfBounds),
            Repr::Tree(t) => t[0].select_logical(n),
        }
    }
    /// Static siblings, conditionals and repeated sites all contribute through
    /// the same counted parent. A hidden occurrence emits no child operation.
    pub fn insert_contribution(
        &mut self,
        logical: u32,
        handle: SlotId,
        children: Vec<SlotId>,
    ) -> Result<Option<crate::splices::SpliceEdit>, CoreFault> {
        let width = u32::try_from(children.len()).map_err(|_| CoreFault::IntegerOverflow)?;
        let index = self.insert_at(logical, handle, width)?;
        Ok((width != 0).then_some(crate::splices::SpliceEdit::Replace {
            index,
            remove: 0,
            insert: children,
        }))
    }
    pub fn remove_contribution(
        &mut self,
        handle: SlotId,
    ) -> Result<Option<crate::splices::SpliceEdit>, CoreFault> {
        let (index, remove) = self.remove(handle)?;
        Ok(
            (remove != 0).then_some(crate::splices::SpliceEdit::Replace {
                index,
                remove,
                insert: Vec::new(),
            }),
        )
    }
    pub fn move_contribution(
        &mut self,
        handle: SlotId,
        dest: u32,
    ) -> Result<Option<crate::splices::SpliceEdit>, CoreFault> {
        let (index, dest_after_removal, count) = self.move_to_post_removal(handle, dest)?;
        Ok((count != 0 && index != dest_after_removal).then_some(
            crate::splices::SpliceEdit::Move {
                index,
                count,
                dest_after_removal,
            },
        ))
    }
    /// Returns the rendered insertion index in the pre-insert sequence.
    pub fn insert_at(
        &mut self,
        index: u32,
        handle: SlotId,
        rendered_width: u32,
    ) -> Result<u32, CoreFault> {
        self.change(|tree| tree.insert_in_turn(index, handle, rendered_width))
    }
    pub(crate) fn insert_in_turn(
        &mut self,
        index: u32,
        handle: SlotId,
        rendered_width: u32,
    ) -> Result<u32, CoreFault> {
        match &mut self.repr {
            Repr::Tree(t) => t[0].insert_in_turn(index, handle, rendered_width),
            Repr::Small(small, pool) => {
                let entries = small.entries();
                if entries.iter().any(|&(s, _)| s.slot == handle.slot) {
                    return Err(CoreFault::StaleBase);
                }
                let Some(next_rendered) = small.rendered().checked_add(rendered_width) else {
                    return Err(CoreFault::IntegerOverflow);
                };
                let pos = index as usize;
                if pos > entries.len() {
                    return Err(CoreFault::OutOfBounds);
                }
                if entries.is_empty() {
                    *small = Small::One((handle, rendered_width));
                    Ok(0)
                } else if entries.len() < SMALL_LIMIT {
                    let mut next = Vec::new();
                    next.try_reserve_exact(entries.len() + 1)?;
                    next.extend_from_slice(&entries[..pos]);
                    next.push((handle, rendered_width));
                    next.extend_from_slice(&entries[pos..]);
                    let before = entries[..pos].iter().map(|&(_, w)| w).sum();
                    *small = Small::Slice(next.into_boxed_slice(), next_rendered);
                    Ok(before)
                } else {
                    let mut tree = BTree::new(pool)?;
                    for &(slot, w) in entries.iter() {
                        tree.insert_in_turn(tree.len(), slot, w)?;
                    }
                    let before = tree.insert_in_turn(index, handle, rendered_width)?;
                    self.repr = Repr::Tree(try_box(tree)?);
                    Ok(before)
                }
            }
        }
    }
    /// Returns the rendered start and width before removal.
    pub fn remove(&mut self, h: SlotId) -> Result<(u32, u32), CoreFault> {
        self.change(|tree| tree.remove_in_turn(h))
    }
    pub(crate) fn remove_in_turn(&mut self, h: SlotId) -> Result<(u32, u32), CoreFault> {
        match &mut self.repr {
            Repr::Small(small, _) => {
                let entries = small.entries();
                let pos = entries
                    .iter()
                    .position(|&(s, _)| s == h)
                    .ok_or(CoreFault::StaleBase)?;
                let before: u32 = entries[..pos].iter().map(|&(_, w)| w).sum();
                let width = entries[pos].1;
                if entries.len() == 1 {
                    *small = Small::Slice(Box::default(), 0);
                } else if entries.len() == 2 {
                    *small = Small::One(entries[1 - pos]);
                } else {
                    let mut next = Vec::new();
                    next.try_reserve_exact(entries.len() - 1)?;
                    next.extend_from_slice(&entries[..pos]);
                    next.extend_from_slice(&entries[pos + 1..]);
                    *small = Small::Slice(next.into_boxed_slice(), small.rendered() - width);
                }
                Ok((before, width))
            }
            Repr::Tree(t) => {
                let (before, removed) = t[0].remove_run(&[h])?;
                Ok((before, removed.rendered_count))
            }
        }
    }
    /// Remove the adjacent prefix of these unit-width rows in one leaf.
    pub(crate) fn remove_rows(&mut self, rows: &[SlotId]) -> Result<(u32, usize), CoreFault> {
        if let Repr::Tree(t) = &mut self.repr {
            let (before, removed) = t[0].remove_run(rows)?;
            debug_assert_eq!(removed.rendered_count, removed.logical_count);
            Ok((before, removed.logical_count as usize))
        } else {
            let (before, width) = self.remove_in_turn(rows[0])?;
            debug_assert_eq!(width, 1);
            Ok((before, 1))
        }
    }
    pub fn move_to_post_removal(
        &mut self,
        h: SlotId,
        dest: u32,
    ) -> Result<(u32, u32, u32), CoreFault> {
        self.change(|tree| tree.move_in_turn(h, dest))
    }
    pub(crate) fn move_in_turn(
        &mut self,
        h: SlotId,
        dest: u32,
    ) -> Result<(u32, u32, u32), CoreFault> {
        if dest >= self.len() {
            return Err(CoreFault::OutOfBounds);
        }
        let (from, width) = self.remove_in_turn(h)?;
        let to = self.insert_in_turn(dest, h, width)?;
        Ok((from, to, width))
    }
    pub(crate) fn try_clone(&self) -> Result<Self, CoreFault> {
        let repr = match &self.repr {
            Repr::Small(small, pool) => Repr::Small(small.try_clone()?, pool.clone()),
            Repr::Tree(t) => Repr::Tree(try_box(t[0].clone())?),
        };
        Ok(Self { repr })
    }
    fn change<T>(
        &mut self,
        edit: impl FnOnce(&mut Self) -> Result<T, CoreFault>,
    ) -> Result<T, CoreFault> {
        let mut candidate = self.try_clone()?;
        let result = edit(&mut candidate)?;
        *self = candidate;
        Ok(result)
    }
    pub fn iter(&self) -> OrderCursor<'_> {
        match &self.repr {
            Repr::Small(small, _) => OrderCursor {
                kind: CursorKind::Slice(small.entries()),
            },
            Repr::Tree(t) => {
                let mut blocks = [0; LEVELS];
                blocks[0] = t[0].block_index(t[0].root);
                OrderCursor {
                    kind: CursorKind::Tree(TreeCursor {
                        tree: &t[0],
                        blocks,
                        positions: [0; LEVELS],
                        depth: 1,
                        remaining: t[0].len() as usize,
                    }),
                }
            }
        }
    }
}

impl BTree {
    fn len(&self) -> u32 {
        self.counts.logical_count
    }
    fn rendered_len(&self) -> u32 {
        self.counts.rendered_count
    }
    fn counters(&self) -> OrderCounters {
        #[cfg(debug_assertions)]
        {
            let mut work = self.work.get();
            (work.node_copies, work.copy_bytes) = self.storage.copied();
            work
        }
        #[cfg(not(debug_assertions))]
        {
            Default::default()
        }
    }
    fn block_index(&self, id: u64) -> usize {
        #[cfg(debug_assertions)]
        {
            let mut work = self.work.get();
            work.tree_steps += 1;
            self.work.set(work);
        }
        self.storage.index(id)
    }
    fn block(&self, id: u64) -> Ref<'_, Block> {
        self.storage.block(self.block_index(id))
    }
    fn edit(&mut self, id: u64) -> Result<RefMut<'_, Block>, CoreFault> {
        self.storage.edit(id)
    }
    fn locate(
        &self,
        handle: SlotId,
        mut visit: impl FnMut(u64, usize),
    ) -> Result<Counts, CoreFault> {
        let leaf = if self.storage.single() {
            self.root
        } else {
            self.storage
                .location(handle.slot)
                .ok_or(CoreFault::StaleBase)?
        };
        let (mut id, mut target) = (leaf, Target::Row(handle));
        let mut before = Counts::default();
        // Each block on the way up is read once: the entry that leads down and the
        // widths before it.
        loop {
            let b = self.block(id);
            let i = match b.entries.iter().position(|e| e.target == target) {
                Some(i) => i,
                None if id == leaf => return Err(CoreFault::StaleBase),
                None => orphan(),
            };
            visit(id, i);
            for e in &b.entries[..i] {
                before.add(e.counts);
            }
            let Some(parent) = b.parent else {
                return Ok(before);
            };
            target = Target::Child(id);
            id = parent;
        }
    }
    fn child_index(&self, parent: u64, id: u64) -> usize {
        let child = |e: &Entry| e.target == Target::Child(id);
        let at = self.block(parent).entries.iter().position(child);
        at.unwrap_or_else(|| orphan())
    }
    pub fn rank_rendered(&self, id: SlotId) -> Result<u32, CoreFault> {
        Ok(self.locate(id, |_, _| {})?.rendered_count)
    }
    pub fn rank_logical(&self, id: SlotId) -> Result<u32, CoreFault> {
        Ok(self.locate(id, |_, _| {})?.logical_count)
    }
    /// The blocks from the root to the row at logical index `n`, each with the entry
    /// taken in it, and the widths of every entry before that row. `None` beyond the
    /// order's length, or where the order is deeper than a path records.
    fn path_to(&self, mut n: u32) -> Option<Path> {
        let mut path = Path::default();
        let mut id = self.root;
        loop {
            let block = self.block(id);
            let mut taken = None;
            for (i, e) in block.entries.iter().enumerate() {
                if n < e.counts.logical_count {
                    taken = Some((i, e.target));
                    break;
                }
                n -= e.counts.logical_count;
                path.before.add(e.counts);
            }
            let (i, target) = taken?;
            *path.blocks.get_mut(path.depth)? = (id, i);
            path.depth += 1;
            match target {
                Target::Child(child) => id = child,
                Target::Row(_) => return Some(path),
            }
        }
    }
    fn select(&self, mut n: u32, rendered: bool) -> Result<(SlotId, u32), CoreFault> {
        let len = if rendered {
            self.rendered_len()
        } else {
            self.len()
        };
        if n >= len {
            return Err(CoreFault::OutOfBounds);
        }
        let mut id = self.root;
        'descend: loop {
            let block = self.block(id);
            for entry in &block.entries {
                let width = if rendered {
                    entry.counts.rendered_count
                } else {
                    entry.counts.logical_count
                };
                if n >= width {
                    n -= width;
                    continue;
                }
                match entry.target {
                    Target::Child(child) => {
                        id = child;
                        continue 'descend;
                    }
                    Target::Row(row) => return Ok((row, n)),
                }
            }
            return Err(CoreFault::OutOfBounds);
        }
    }
    pub fn select_rendered(&self, n: u32) -> Result<(SlotId, u32), CoreFault> {
        self.select(n, true)
    }
    pub fn select_logical(&self, n: u32) -> Result<SlotId, CoreFault> {
        Ok(self.select(n, false)?.0)
    }
    fn allocate(&mut self, b: Block) -> Result<u64, CoreFault> {
        let id = self.next;
        self.storage.put_block(id, b)?;
        self.next += 1;
        Ok(id)
    }
    fn adopt(&mut self, id: u64, entries: &[Entry]) -> Result<(), CoreFault> {
        for e in entries {
            match e.target {
                Target::Row(h) => self.storage.locate(h.slot, id)?,
                Target::Child(c) => self.edit(c)?.parent = Some(id),
            }
        }
        Ok(())
    }
    fn child(&self, id: u64) -> Entry {
        Entry {
            target: Target::Child(id),
            counts: self.block(id).counts(),
        }
    }
    fn rebalance(&mut self, mut id: u64) -> Result<(), CoreFault> {
        loop {
            let b = self.block(id);
            let (len, parent, first) = (b.entries.len(), b.parent, b.entries.first().copied());
            drop(b);
            if len > FANOUT {
                let right = split_entries(&mut self.edit(id)?.entries, MIN)?;
                let left = copy_entries(&self.block(id).entries)?;
                if parent.is_none() && matches!(first.map(|e| e.target), Some(Target::Row(_))) {
                    self.adopt(id, &left)?;
                }
                self.edit(id)?.entries = left;
                let sibling = self.allocate(Block {
                    parent,
                    entries: Vec::new(),
                })?;
                self.adopt(sibling, &right)?;
                self.edit(sibling)?.entries = right;
                let (left, right) = (self.child(id), self.child(sibling));
                id = if let Some(p) = parent {
                    let i = self.child_index(p, id);
                    let mut parent = self.edit(p)?;
                    parent.entries.try_reserve(1)?;
                    parent.entries[i] = left;
                    parent.entries.insert(i + 1, right);
                    p
                } else {
                    let p = self.allocate(Block {
                        parent: None,
                        entries: copy_entries(&[left, right])?,
                    })?;
                    self.edit(id)?.parent = Some(p);
                    self.edit(sibling)?.parent = Some(p);
                    self.root = p;
                    p
                };
                self.structural_change();
            } else if let Some(p) = parent {
                let i = self.child_index(p, id);
                if len < MIN {
                    let a = i.saturating_sub(1);
                    let (Target::Child(left), Target::Child(right)) = (
                        self.block(p).entries[a].target,
                        self.block(p).entries[a + 1].target,
                    ) else {
                        unreachable!()
                    };
                    let mut merged = core::mem::take(&mut self.edit(left)?.entries);
                    let boundary = merged.len();
                    {
                        let mut right = self.edit(right)?;
                        merged.try_reserve(right.entries.len())?;
                        merged.append(&mut right.entries);
                    }
                    if merged.len() <= FANOUT {
                        self.adopt(left, &merged[boundary..])?;
                        self.edit(left)?.entries = merged;
                        self.storage.remove(right)?;
                        self.edit(p)?.entries.remove(a + 1);
                        self.structural_change();
                    } else {
                        let middle = merged.len() / 2;
                        let r = split_entries(&mut merged, middle)?;
                        // Only entries crossing the old boundary change leaf or parent.
                        if middle < boundary {
                            self.adopt(right, &r[..boundary - middle])?;
                        } else {
                            self.adopt(left, &merged[boundary..])?;
                        }
                        self.edit(left)?.entries = merged;
                        self.edit(right)?.entries = r;
                        self.edit(p)?.entries[a + 1] = self.child(right);
                    }
                    self.edit(p)?.entries[a] = self.child(left);
                } else {
                    self.edit(p)?.entries[i] = self.child(id);
                }
                id = p;
            } else {
                if let (
                    1,
                    Some(Entry {
                        target: Target::Child(child),
                        ..
                    }),
                ) = (len, first)
                {
                    let leaf = self
                        .block(child)
                        .entries
                        .first()
                        .is_some_and(|e| matches!(e.target, Target::Row(_)));
                    if leaf {
                        self.storage.keep_block(child);
                    } else {
                        self.storage.remove(id)?;
                    }
                    self.root = child;
                    self.edit(child)?.parent = None;
                }
                let counts = self.block(self.root).counts();
                self.counts = counts;
                return Ok(());
            }
        }
    }
    fn structural_change(&self) {
        #[cfg(debug_assertions)]
        {
            let mut work = self.work.get();
            work.nodes_split_or_merged += 1;
            self.work.set(work);
        }
    }
    fn insert_in_turn(
        &mut self,
        index: u32,
        handle: SlotId,
        rendered_width: u32,
    ) -> Result<u32, CoreFault> {
        // A row already placed is refused before anything else. An order of several blocks
        // learns it where it places the row's locator, which changes nothing for a slot that
        // has one; an order of one block, and an insertion refused for another reason, read
        // the slot's place first, so each refusal is the one it was.
        let grows = self.len().checked_add(1).is_some()
            && self.rendered_len().checked_add(rendered_width).is_some();
        let single = self.storage.single();
        let placed_by_locator = !single && grows && index <= self.len();
        if !placed_by_locator && self.storage.location(handle.slot).is_some() {
            return Err(CoreFault::StaleBase);
        }
        if !grows {
            return Err(CoreFault::IntegerOverflow);
        }
        if index > self.len() {
            return Err(CoreFault::OutOfBounds);
        }
        let end = index == self.len();
        let (path, leaf, pos) = if single {
            (Path::default(), self.root, index as usize)
        } else {
            let path = self
                .path_to(index - u32::from(end))
                .ok_or(CoreFault::OutOfBounds)?;
            let (leaf, pos) = path.blocks[path.depth - 1];
            (path, leaf, pos + usize::from(end))
        };
        let counts = Counts {
            logical_count: 1,
            rendered_count: rendered_width,
        };
        if placed_by_locator && !self.storage.locate_new(handle.slot, leaf)? {
            return Err(CoreFault::StaleBase);
        }
        let mut block = self.edit(leaf)?;
        block.entries.try_reserve(1)?;
        let target = Target::Row(handle);
        block.entries.insert(pos, Entry { target, counts });
        let fits = block.entries.len() <= FANOUT;
        // At a single leaf the logical index is the entry offset. A keyed
        // append often leaves just the zero-width marker after that offset.
        let suffix = if single && !end {
            block.entries[pos + 1..]
                .iter()
                .map(|e| e.counts.rendered_count)
                .sum()
        } else {
            0
        };
        drop(block);
        if !fits {
            self.rebalance(leaf)?;
            return self.rank_rendered(handle);
        }
        // No block splits, so each block above the leaf counts the row under the child it
        // already holds, as rebalancing recounts it, and no entry changes its block.
        let above = path.blocks.iter().take(path.depth.saturating_sub(1));
        for &(block, i) in above.rev() {
            let mut block = self.edit(block)?;
            let entry = block.entries.get_mut(i).ok_or(CoreFault::StaleBase)?;
            entry.counts.add(counts);
        }
        let rendered = if single || end {
            self.rendered_len() - suffix
        } else {
            path.before.rendered_count
        };
        self.counts.add(counts);
        Ok(rendered)
    }
    fn remove_run(&mut self, rows: &[SlotId]) -> Result<(u32, Counts), CoreFault> {
        let mut path = [(0, 0); LEVELS];
        let mut depth = 0;
        let before = self.locate(rows[0], |block, at| {
            path[depth] = (block, at);
            depth += 1;
        })?;
        let (leaf, index) = path[0];
        let mut block = self.edit(leaf)?;
        let count = 1 + block.entries[index + 1..]
            .iter()
            .zip(&rows[1..])
            .take_while(|(entry, id)| entry.target == Target::Row(**id))
            .count();
        let mut removed = Counts::default();
        for entry in block.entries.drain(index..index + count) {
            removed.add(entry.counts);
        }
        let underfull = block.entries.len() < MIN;
        drop(block);
        if leaf != self.root {
            for id in &rows[..count] {
                self.storage.forget_slot(id.slot)?;
            }
            if underfull {
                self.rebalance(leaf)?;
                return Ok((before.rendered_count, removed));
            }
        }
        // The same children occupy the same entries up to the root.
        for &(parent, i) in &path[1..depth] {
            self.edit(parent)?.entries[i].counts.subtract(removed);
        }
        self.counts.subtract(removed);
        Ok((before.rendered_count, removed))
    }
}

struct TreeCursor<'a> {
    tree: &'a BTree,
    blocks: [usize; LEVELS],
    positions: [u8; LEVELS],
    depth: usize,
    remaining: usize,
}

impl TreeCursor<'_> {
    fn next(&mut self) -> Option<SlotId> {
        while self.depth > 0 {
            let level = self.depth - 1;
            let block = self.tree.storage.block(self.blocks[level]);
            let Some(entry) = block.entries.get(usize::from(self.positions[level])) else {
                self.depth -= 1;
                continue;
            };
            self.positions[level] += 1;
            match entry.target {
                Target::Row(h) => {
                    self.remaining -= 1;
                    return Some(h);
                }
                Target::Child(id) => {
                    self.blocks[self.depth] = self.tree.block_index(id);
                    self.positions[self.depth] = 0;
                    self.depth += 1;
                }
            }
        }
        None
    }
}

enum CursorKind<'a> {
    Slice(&'a [(SlotId, u32)]),
    Tree(TreeCursor<'a>),
}

pub struct OrderCursor<'a> {
    kind: CursorKind<'a>,
}
impl Iterator for OrderCursor<'_> {
    type Item = SlotId;
    fn next(&mut self) -> Option<SlotId> {
        match &mut self.kind {
            CursorKind::Slice(slice) => {
                let (&(slot, _), rest) = slice.split_first()?;
                *slice = rest;
                Some(slot)
            }
            CursorKind::Tree(cursor) => cursor.next(),
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = match &self.kind {
            CursorKind::Slice(slice) => slice.len(),
            CursorKind::Tree(cursor) => cursor.remaining,
        };
        (rem, Some(rem))
    }
}
impl ExactSizeIterator for OrderCursor<'_> {}

#[test]
fn a_removal_span_stops_at_a_stale_generation_or_a_marker() {
    let mut order = CountedOrderTree::default();
    let ids = (0..8).map(SlotId::initial).collect::<Vec<_>>();
    for (i, &id) in ids.iter().enumerate() {
        order
            .insert_in_turn(i as u32, id, u32::from(i != 4))
            .unwrap();
    }
    let stale = SlotId {
        generation: ids[2].generation + 1,
        ..ids[2]
    };
    assert_eq!(order.remove_rows(&[ids[1], stale]), Ok((1, 1)));
    assert_eq!(order.remove_rows(&[stale]), Err(CoreFault::StaleBase));
    assert_eq!(order.remove_rows(&[ids[2], ids[3], ids[5]]), Ok((1, 2)));
    assert_eq!(order.select_logical(1), Ok(ids[4]));
    assert_eq!(order.select_rendered(1), Ok((ids[5], 0)));
}
