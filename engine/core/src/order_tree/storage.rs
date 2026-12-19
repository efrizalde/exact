//! The order and its locators share a sparse binary directory. A snapshot retains
//! one index. Writing a shared path copies its nodes into fallibly reserved slots.
use super::{Block, CoreFault};
use crate::shared::{Handle, Pool};
use alloc::vec::Vec;
use core::cell::{Cell, Ref, RefMut};
use core::ops::{Index, IndexMut};

const LOCATION: u64 = 1 << 63;

enum Node {
    Free,
    Fork { bit: u64, children: [usize; 2] },
    Block(u64, Block),
    Location(u32, u64),
}

impl Node {
    fn key(&self) -> u64 {
        match self {
            Self::Block(key, _) => *key,
            Self::Location(slot, _) => LOCATION | u64::from(*slot),
            _ => unreachable!(),
        }
    }
}

struct Slot {
    owners: Cell<usize>,
    node: Node,
}

struct Arena {
    #[cfg(debug_assertions)]
    copied: (u64, u64),
    first: Slot,
    pages: Pages,
    levels: u32,
}

// The low six bits address a slot in a page. Each directory level consumes
// four more bits. Empty subtrees own no buffer.
const WIDTH: usize = u64::BITS as usize;
const RADIX: usize = u16::BITS as usize;

#[derive(Default)]
enum Pages {
    #[default]
    Empty,
    Leaf {
        used: u64,
        slots: Vec<Slot>,
    },
    Branch {
        full: u16,
        children: Vec<Pages>,
    },
}

impl Pages {
    fn branch() -> Result<Self, CoreFault> {
        let mut children = Vec::new();
        children.try_reserve_exact(RADIX)?;
        children.resize_with(RADIX, Self::default);
        Ok(Self::Branch { full: 0, children })
    }

    fn full(&self) -> bool {
        match self {
            Self::Empty => false,
            Self::Leaf { used, slots } => used.count_ones() as usize == slots.capacity(),
            Self::Branch { full, .. } => *full == u16::MAX,
        }
    }

    fn insert(&mut self, level: u32, prefix: usize, slot: Slot) -> Result<usize, CoreFault> {
        match self {
            Self::Empty if level == 0 => {
                // The first pages hold one, two, four, ... slots. Larger
                // orders allocate at most one fixed-width page at a time.
                let mut slots = Vec::new();
                slots.try_reserve_exact(1 << prefix.min(6))?;
                slots.push(slot);
                *self = Self::Leaf { used: 1, slots };
                Ok(prefix * WIDTH)
            }
            Self::Empty => {
                let mut branch = Self::branch()?;
                let index = branch.insert(level, prefix, slot)?;
                *self = branch;
                Ok(index)
            }
            Self::Leaf { used, slots } => {
                let i = used.trailing_ones() as usize;
                if i == slots.len() {
                    slots.push(slot);
                } else {
                    slots[i] = slot;
                }
                *used |= 1 << i;
                Ok(prefix * WIDTH + i)
            }
            Self::Branch { full, children } => {
                let i = full.trailing_ones() as usize;
                let child = &mut children[i];
                let index = child.insert(level - 1, prefix * RADIX + i, slot)?;
                if child.full() {
                    *full |= 1 << i;
                }
                Ok(index)
            }
        }
    }

    fn grow(&mut self, levels: &mut u32, slot: Slot) -> Result<usize, CoreFault> {
        if !self.full() {
            return self.insert(*levels, 0, slot);
        }
        let mut branch = Self::branch()?;
        let Self::Branch { children, full } = &mut branch else {
            unreachable!()
        };
        let index = children[1].insert(*levels, 1, slot)?;
        *full = 1 | (u16::from(children[1].full()) << 1);
        children[0] = core::mem::take(self);
        *self = branch;
        *levels += 1;
        Ok(index)
    }

    fn child(index: usize, level: u32) -> usize {
        (index / WIDTH >> (4 * (level - 1))) & (RADIX - 1)
    }

    fn slot(&self, index: usize, level: u32) -> &Slot {
        match self {
            Self::Leaf { slots, .. } => &slots[index % WIDTH],
            Self::Branch { children, .. } => {
                children[Self::child(index, level)].slot(index, level - 1)
            }
            Self::Empty => unreachable!(),
        }
    }

    fn slot_mut(&mut self, index: usize, level: u32) -> &mut Slot {
        match self {
            Self::Leaf { slots, .. } => &mut slots[index % WIDTH],
            Self::Branch { children, .. } => {
                children[Self::child(index, level)].slot_mut(index, level - 1)
            }
            Self::Empty => unreachable!(),
        }
    }

    fn vacate(&mut self, index: usize, level: u32) {
        let empty = match self {
            Self::Leaf { used, .. } => {
                *used &= !(1 << (index % WIDTH));
                *used == 0
            }
            Self::Branch { full, children } => {
                let i = Self::child(index, level);
                children[i].vacate(index, level - 1);
                *full &= !(1 << i);
                children.iter().all(|c| matches!(c, Self::Empty))
            }
            Self::Empty => unreachable!(),
        };
        if empty {
            *self = Self::Empty;
        }
    }

    fn trim(&mut self, levels: &mut u32) {
        while let Self::Branch { children, .. } = self {
            if children[1..].iter().any(|c| !matches!(c, Self::Empty)) {
                return;
            }
            *self = core::mem::take(&mut children[0]);
            *levels -= 1;
        }
        *levels = 0;
    }

    #[cfg(test)]
    fn bytes(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::Leaf { slots, .. } => slots.capacity() * core::mem::size_of::<Slot>(),
            Self::Branch { children, .. } => {
                children.capacity() * core::mem::size_of::<Self>()
                    + children.iter().map(Self::bytes).sum::<usize>()
            }
        }
    }
}

impl Index<usize> for Arena {
    type Output = Slot;
    fn index(&self, index: usize) -> &Slot {
        if index == 0 {
            return &self.first;
        }
        self.pages.slot(index - 1, self.levels)
    }
}
impl IndexMut<usize> for Arena {
    fn index_mut(&mut self, index: usize) -> &mut Slot {
        if index == 0 {
            return &mut self.first;
        }
        self.pages.slot_mut(index - 1, self.levels)
    }
}

impl Arena {
    fn retain(&self, index: usize) {
        let n = &self[index].owners;
        n.set(n.get().checked_add(1).expect("live directory references"));
    }

    fn release(&mut self, index: usize) {
        let slot = &mut self[index];
        let remaining = slot.owners.get() - 1;
        slot.owners.set(remaining);
        if remaining != 0 {
            return;
        }
        let node = core::mem::replace(&mut slot.node, Node::Free);
        if index != 0 {
            self.pages.vacate(index - 1, self.levels);
            self.pages.trim(&mut self.levels);
        }
        if let Node::Fork { children, .. } = node {
            for child in children {
                self.release(child);
            }
        }
    }

    fn release_step(&mut self, stack: &mut Vec<usize>, limit: usize) {
        let mut done = 0usize;
        while done < limit {
            let Some(index) = stack.pop() else {
                break;
            };
            let slot = &mut self[index];
            let remaining = slot.owners.get() - 1;
            slot.owners.set(remaining);
            if remaining != 0 {
                continue;
            }
            let node = core::mem::replace(&mut slot.node, Node::Free);
            if index != 0 {
                self.pages.vacate(index - 1, self.levels);
                self.pages.trim(&mut self.levels);
            }
            if let Node::Fork { children, .. } = node {
                stack.push(children[1]);
                stack.push(children[0]);
            }
            done += 1;
        }
    }

    fn allocate(&mut self, node: Node) -> Result<usize, CoreFault> {
        let slot = Slot {
            owners: Cell::new(1),
            node,
        };
        if self.first.owners.get() == 0 {
            self.first = slot;
            return Ok(0);
        }
        self.pages.grow(&mut self.levels, slot).map(|i| i + 1)
    }

    fn unique(&mut self, index: usize) -> Result<usize, CoreFault> {
        if self[index].owners.get() == 1 {
            return Ok(index);
        }
        let copy = match &self[index].node {
            Node::Fork { bit, children } => Node::Fork {
                bit: *bit,
                children: *children,
            },
            Node::Block(key, b) => Node::Block(
                *key,
                Block {
                    parent: b.parent,
                    entries: super::copy_entries(&b.entries)?,
                },
            ),
            Node::Location(slot, leaf) => Node::Location(*slot, *leaf),
            Node::Free => unreachable!(),
        };
        #[cfg(debug_assertions)]
        {
            let entries = match &copy {
                Node::Block(_, b) => core::mem::size_of_val(b.entries.as_slice()),
                _ => 0,
            };
            self.copied.0 += 1;
            self.copied.1 += (core::mem::size_of::<Node>() + entries) as u64;
        }
        let new = self.allocate(copy)?;
        if let Node::Fork { children, .. } = self[new].node {
            for child in children {
                self.retain(child);
            }
        }
        self.release(index);
        Ok(new)
    }

    fn leaf(&self, mut index: usize, key: u64) -> usize {
        while let Node::Fork { bit, children } = self[index].node {
            index = children[usize::from(key & bit != 0)];
        }
        index
    }

    /// The leaf `key` leads to, as [`Arena::leaf`] finds it, and how many forks the way
    /// passed, each recorded in `passed`; no count where the way is longer than a walk
    /// records.
    fn walk(
        &self,
        mut index: usize,
        key: u64,
        passed: &mut [Passed; RECORDED],
    ) -> (usize, Option<usize>) {
        let mut depth = Some(0);
        loop {
            let slot = &self[index];
            let Node::Fork { bit, children } = slot.node else {
                return (index, depth);
            };
            let side = key & bit != 0;
            let place = depth.and_then(|d| Some((d, passed.get_mut(d)?)));
            depth = place.zip(u32::try_from(index).ok()).map(|((d, at), fork)| {
                *at = Passed {
                    fork,
                    bit: bit.trailing_zeros() as u8,
                    side,
                    owned: slot.owners.get() == 1,
                };
                d + 1
            });
            index = children[usize::from(side)];
        }
    }

    // Every fork above the returned link belongs to this writer.
    fn path(&mut self, root: &mut usize, key: u64, stop: u64) -> Result<Link, CoreFault> {
        let mut link = Link::Root;
        let mut index = *root;
        loop {
            // A fork this writer already owns is read once and left where it is.
            let slot = &self[index];
            let Node::Fork { bit, children } = slot.node else {
                break;
            };
            if bit <= stop {
                break;
            }
            let side = usize::from(key & bit != 0);
            let mut fork = index;
            if slot.owners.get() != 1 {
                fork = self.unique(index)?;
                link.set(root, self, fork);
            }
            link = Link::Child(fork, side);
            index = children[side];
        }
        Ok(link)
    }
}

#[derive(Clone, Copy)]
enum Link {
    Root,
    Child(usize, usize),
}

/// A fork passed on the way to a key: its place, its bit, the side taken and whether this
/// writer alone holds it.
#[derive(Clone, Copy, Default)]
struct Passed {
    fork: u32,
    bit: u8,
    side: bool,
    owned: bool,
}
/// The forks one walk records; a longer way is walked again by [`Arena::path`].
const RECORDED: usize = 32;

/// The link below every fork above `stop`, where this writer alone holds each of them:
/// what [`Arena::path`] returns, having copied none.
fn owned_link(passed: &[Passed], stop: u64) -> Option<Link> {
    let mut link = Link::Root;
    for p in passed {
        if 1u64 << p.bit <= stop {
            break;
        }
        if !p.owned {
            return None;
        }
        link = Link::Child(p.fork as usize, usize::from(p.side));
    }
    Some(link)
}

impl Link {
    fn get(self, root: usize, arena: &Arena) -> usize {
        match self {
            Self::Root => root,
            Self::Child(at, side) => match arena[at].node {
                Node::Fork { children, .. } => children[side],
                _ => unreachable!(),
            },
        }
    }

    fn set(self, root: &mut usize, arena: &mut Arena, index: usize) {
        match self {
            Self::Root => *root = index,
            Self::Child(at, side) => match &mut arena[at].node {
                Node::Fork { children, .. } => children[side] = index,
                _ => unreachable!(),
            },
        }
    }
}

pub(super) struct Storage {
    arena: Handle<Arena>,
    root: usize,
}

/// A session shares the pool, while each promoted order owns its arena.
/// Reserving the first arena during an edit can fail like any later page.
#[derive(Clone, Default)]
pub(crate) struct OrderPool(Pool<Arena>);

impl OrderPool {
    pub(super) fn allocate(&self) -> Result<Storage, CoreFault> {
        let root = Slot {
            owners: Cell::new(1),
            node: Node::Block(0, Block::default()),
        };
        Ok(Storage {
            arena: self.0.put(Arena {
                #[cfg(debug_assertions)]
                copied: (0, 0),
                first: root,
                pages: Pages::Empty,
                levels: 0,
            })?,
            root: 0,
        })
    }
}
impl Clone for Storage {
    fn clone(&self) -> Self {
        self.arena.get().retain(self.root);
        Self {
            arena: self.arena.clone(),
            root: self.root,
        }
    }
}
impl Drop for Storage {
    fn drop(&mut self) {
        if self.root != usize::MAX {
            self.arena.borrow_mut().release(self.root);
        }
    }
}
impl Storage {
    pub(super) async fn drop_async(mut self) {
        let root = core::mem::replace(&mut self.root, usize::MAX);
        if root == usize::MAX {
            return;
        }
        let mut stack = alloc::vec![root];
        while !stack.is_empty() {
            self.arena.borrow_mut().release_step(&mut stack, 64);
            if !stack.is_empty() {
                crate::stepped::yield_checkpoint().await;
            }
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn copied(&self) -> (u64, u64) {
        self.arena.get().copied
    }

    #[cfg(test)]
    pub(super) fn pages_bytes(&self) -> usize {
        self.arena.get().pages.bytes()
    }

    pub(super) fn index(&self, key: u64) -> usize {
        self.arena.get().leaf(self.root, key)
    }
    pub(super) fn block(&self, index: usize) -> Ref<'_, Block> {
        Ref::map(self.arena.get(), |arena| {
            let Node::Block(_, b) = &arena[index].node else {
                unreachable!()
            };
            b
        })
    }

    pub(super) fn edit(&mut self, key: u64) -> Result<RefMut<'_, Block>, CoreFault> {
        let mut arena = self.arena.borrow_mut();
        let link = arena.path(&mut self.root, key, 0)?;
        let index = link.get(self.root, &arena);
        let index = arena.unique(index)?;
        link.set(&mut self.root, &mut arena, index);
        Ok(RefMut::map(arena, |a| match &mut a[index].node {
            Node::Block(k, block) if *k == key => block,
            _ => unreachable!(),
        }))
    }

    pub(super) fn location(&self, slot: u32) -> Option<u64> {
        let arena = self.arena.get();
        if let Node::Block(key, block) = &arena[self.root].node {
            return block
                .entries
                .iter()
                .any(|e| matches!(e.target, super::Target::Row(h) if h.slot == slot))
                .then_some(*key);
        }
        match arena[arena.leaf(self.root, LOCATION | u64::from(slot))].node {
            Node::Location(s, leaf) if s == slot => Some(leaf),
            _ => None,
        }
    }

    pub(super) fn put_block(&mut self, id: u64, b: Block) -> Result<(), CoreFault> {
        if id >= LOCATION {
            return Err(CoreFault::IntegerOverflow);
        }
        self.put(Node::Block(id, b))
    }
    pub(super) fn locate(&mut self, slot: u32, leaf: u64) -> Result<(), CoreFault> {
        self.put(Node::Location(slot, leaf))
    }
    /// Locate a slot that has no locator; `false`, with nothing changed, for one that has.
    pub(super) fn locate_new(&mut self, slot: u32, leaf: u64) -> Result<bool, CoreFault> {
        self.place(Node::Location(slot, leaf), false)
    }
    /// Whether the whole order is one block, whose rows need no locators.
    #[inline]
    pub(super) fn single(&self) -> bool {
        matches!(self.arena.get()[self.root].node, Node::Block(..))
    }
    fn put(&mut self, node: Node) -> Result<(), CoreFault> {
        self.place(node, true).map(drop)
    }
    /// Put `node` under its key. Where `replace` is unset and the key is held, nothing
    /// changes and `false` is returned.
    fn place(&mut self, node: Node, replace: bool) -> Result<bool, CoreFault> {
        let mut arena = self.arena.borrow_mut();
        let key = node.key();
        // One walk finds the key's place and the forks above it. Where this writer holds
        // each of those alone, as it does from its second write of a turn, none is copied
        // and the link is the walk's; otherwise the path is copied by a second walk.
        let mut passed = [Passed::default(); RECORDED];
        let (leaf, depth) = arena.walk(self.root, key, &mut passed);
        let old_key = arena[leaf].node.key();
        let split = if key == old_key {
            0
        } else {
            1 << (63 - (key ^ old_key).leading_zeros())
        };
        if split == 0 && !replace {
            return Ok(false);
        }
        let link = match depth.and_then(|depth| owned_link(passed.get(..depth)?, split)) {
            Some(link) => link,
            None => arena.path(&mut self.root, key, split)?,
        };
        let old = link.get(self.root, &arena);
        if split == 0 && arena[old].owners.get() == 1 {
            arena[old].node = node;
            return Ok(true);
        }
        let new = arena.allocate(node)?;
        let replacement = if split == 0 {
            arena.release(old);
            new
        } else {
            let children = if key & split == 0 {
                [new, old]
            } else {
                [old, new]
            };
            match arena.allocate(Node::Fork {
                bit: split,
                children,
            }) {
                Ok(i) => i,
                Err(e) => {
                    arena.release(new);
                    return Err(e);
                }
            }
        };
        link.set(&mut self.root, &mut arena, replacement);
        Ok(true)
    }

    // Once a leaf is the entire order again it needs no locators.
    pub(super) fn keep_block(&mut self, id: u64) {
        let mut arena = self.arena.borrow_mut();
        let block = arena.leaf(self.root, id);
        arena.retain(block);
        arena.release(self.root);
        self.root = block;
    }

    pub(super) fn forget_slot(&mut self, slot: u32) -> Result<(), CoreFault> {
        self.remove(LOCATION | u64::from(slot))
    }

    pub(super) fn remove(&mut self, key: u64) -> Result<(), CoreFault> {
        let mut arena = self.arena.borrow_mut();
        let mut link = Link::Root;
        loop {
            let at = link.get(self.root, &arena);
            let Node::Fork { bit, children } = arena[at].node else {
                unreachable!()
            };
            let side = usize::from(key & bit != 0);
            if !matches!(arena[children[side]].node, Node::Fork { .. }) {
                debug_assert_eq!(arena[children[side]].node.key(), key);
                let sibling = children[1 - side];
                arena.retain(sibling);
                link.set(&mut self.root, &mut arena, sibling);
                arena.release(at);
                return Ok(());
            }
            let unique = arena.unique(at)?;
            link.set(&mut self.root, &mut arena, unique);
            link = Link::Child(unique, side);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::CountedOrderTree;
    use crate::SlotId;

    #[test]
    fn a_rebalance_keeps_the_locators_of_rows_that_stay_in_their_leaf() {
        fn locator(order: &CountedOrderTree, id: SlotId) -> (u64, usize) {
            let super::super::Repr::Tree(tree) = &order.repr else {
                panic!("expected an order with multiple leaves");
            };
            let storage = &tree[0].storage;
            let key = super::LOCATION | u64::from(id.slot);
            let index = storage.arena.get().leaf(storage.root, key);
            (storage.location(id.slot).unwrap(), index)
        }

        // Borrow from the right, borrow from the left, then merge two of three leaves.
        for (n, prepend, remove) in [(48, 0, 0), (33, 15, 32), (49, 0, 0)] {
            let mut order = CountedOrderTree::default();
            for i in 0..n + prepend {
                let at = if i < n { i } else { 0 };
                order.insert_in_turn(at, SlotId::initial(i), i % 3).unwrap();
            }
            if prepend != 0 {
                order.remove_in_turn(SlotId::initial(31)).unwrap();
            }
            let before = order.clone();
            let removed = SlotId::initial(remove);
            order.remove_in_turn(removed).unwrap();
            let mut moved = 0;
            let mut width = 0;
            for (rank, id) in before.iter().filter(|&id| id != removed).enumerate() {
                assert_eq!(order.select_logical(rank as u32), Ok(id));
                assert_eq!(order.rank_rendered(id), Ok(width));
                width += id.slot % 3;
                let (leaf, index) = locator(&before, id);
                let (now, current) = locator(&order, id);
                if leaf == now {
                    assert_eq!(index, current, "rewrote the locator for {id:?}");
                } else {
                    moved += 1;
                }
            }
            assert!(moved > 0);
            assert!(before.rank_logical(removed).is_ok());
            assert_eq!(
                order.rank_logical(removed),
                Err(super::CoreFault::StaleBase)
            );
        }
    }

    #[test]
    fn dropping_a_prepared_order_returns_its_pages() {
        for n in [1, 128] {
            let mut kept = CountedOrderTree::default();
            for slot in 0..n {
                kept.insert_in_turn(slot, SlotId::initial(slot), 1).unwrap();
            }
            let reserved = || kept.arena_pages_bytes();
            let before = reserved();
            {
                let mut prepared = kept.clone();
                for slot in n..2048 {
                    prepared
                        .insert_in_turn(slot, SlotId::initial(slot), 1)
                        .unwrap();
                }
            }
            assert_eq!(reserved(), before, "discarded paths kept their reservation");
            assert_eq!(kept.select_logical(0), Ok(SlotId::initial(0)));
        }
    }

    /// A row already placed in an order of several blocks is refused by the walk that
    /// would place its locator, with nothing changed, at whichever generation and
    /// wherever it is offered; beyond the order's end it is still the refusal given.
    #[test]
    fn a_placed_slot_is_refused_with_nothing_changed() {
        use crate::CoreFault;
        let mut tree = CountedOrderTree::default();
        for slot in 0..500 {
            tree.insert_in_turn(slot, SlotId::initial(slot), 1).unwrap();
        }
        let reserved = tree.arena_pages_bytes();
        let again = SlotId {
            slot: 7,
            generation: 9,
        };
        for at in [0, 250, 500, 900] {
            for id in [SlotId::initial(7), again] {
                assert_eq!(tree.insert_in_turn(at, id, 1), Err(CoreFault::StaleBase));
            }
        }
        let beyond = tree.insert_in_turn(900, SlotId::initial(5_000), 1);
        assert_eq!(beyond, Err(CoreFault::OutOfBounds));
        assert_eq!(tree.len(), 500);
        assert_eq!(tree.arena_pages_bytes(), reserved);
        for slot in [0, 7, 250, 499] {
            assert_eq!(tree.rank_logical(SlotId::initial(slot)), Ok(slot));
            assert_eq!(tree.select_logical(slot), Ok(SlotId::initial(slot)));
        }
        assert_eq!(tree.rank_logical(again), Err(CoreFault::StaleBase));
    }
}
