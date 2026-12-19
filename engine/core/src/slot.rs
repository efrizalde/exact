//! Stable, two-level slot storage. The numeric range is a session resource limit.
use crate::{
    journal::{TxnJournal, Undo},
    CoreFault,
};
use alloc::{boxed::Box, vec::Vec};

pub const PAGE_SIZE: usize = 64;
const PAGE_COUNT: usize = 1024;
pub const SLOT_LIMIT: u32 = (PAGE_SIZE * PAGE_COUNT) as u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlotId {
    pub slot: u32,
    pub generation: u32,
}

impl SlotId {
    /// A statically mounted site's first incarnation.
    pub const fn initial(slot: u32) -> Self {
        Self {
            slot,
            generation: 0,
        }
    }

    pub(crate) fn bits(self) -> u64 {
        u64::from(self.generation) << 32 | u64::from(self.slot)
    }
}

/// Reserve one value fallibly before boxing the exact allocation.
pub(crate) fn try_box<T>(value: T) -> Result<Box<[T; 1]>, CoreFault> {
    let mut v = Vec::new();
    v.try_reserve_exact(1)?;
    v.push(value);
    Ok(v.into_boxed_slice().try_into().ok().unwrap())
}

/// Packed `Option<SlotId>` using `u32::MAX` as the empty sentinel (`slot < SLOT_LIMIT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CompactSlot {
    slot: u32,
    generation: u32,
}

impl Default for CompactSlot {
    #[inline]
    fn default() -> Self {
        Self::NONE
    }
}

impl CompactSlot {
    pub(crate) const NONE: Self = Self {
        slot: u32::MAX,
        generation: 0,
    };

    #[inline]
    pub(crate) const fn some(id: SlotId) -> Self {
        Self {
            slot: id.slot,
            generation: id.generation,
        }
    }

    #[inline]
    pub(crate) const fn from_option(id: Option<SlotId>) -> Self {
        match id {
            Some(id) => Self::some(id),
            None => Self::NONE,
        }
    }

    #[inline]
    pub(crate) const fn get(self) -> Option<SlotId> {
        if self.slot == u32::MAX {
            None
        } else {
            Some(SlotId {
                slot: self.slot,
                generation: self.generation,
            })
        }
    }

    #[inline]
    pub(crate) const fn is_some(self) -> bool {
        self.slot != u32::MAX
    }

    #[inline]
    pub(crate) const fn is_none(self) -> bool {
        self.slot == u32::MAX
    }
}

const _: () = assert!(core::mem::size_of::<CompactSlot>() == 8);

/// Fixed pages keep rows in place. The directory grows by doubling up to
/// the last page used, with one pointer per page for any row width.
pub(crate) struct Pages<T, const WIDTH: usize = PAGE_SIZE> {
    pages: Vec<Option<Box<[T; WIDTH]>>>,
    #[cfg(test)]
    pub(crate) refuse_page: bool,
}
impl<T, const WIDTH: usize> Default for Pages<T, WIDTH> {
    fn default() -> Self {
        Self {
            pages: Vec::new(),
            #[cfg(test)]
            refuse_page: false,
        }
    }
}
impl<T, const WIDTH: usize> Pages<T, WIDTH> {
    fn address(slot: u32) -> (usize, usize) {
        (slot as usize / WIDTH, slot as usize % WIDTH)
    }
    pub fn get(&self, slot: u32) -> Option<&T> {
        let (p, i) = Self::address(slot);
        self.pages.get(p)?.as_ref()?.get(i)
    }
    pub fn get_mut(&mut self, slot: u32) -> Option<&mut T> {
        let (p, i) = Self::address(slot);
        self.pages.get_mut(p)?.as_mut()?.get_mut(i)
    }
    /// Each row of a present page, with its slot.
    #[cfg(debug_assertions)]
    pub(crate) fn rows(&self) -> impl Iterator<Item = (u32, &T)> {
        (self.pages.iter().enumerate())
            .filter_map(|(p, page)| Some((p, page.as_ref()?)))
            .flat_map(|(p, rows)| {
                (rows.iter().enumerate()).map(move |(i, r)| ((p * WIDTH + i) as u32, r))
            })
    }
    pub fn discard_page(&mut self, slot: u32) -> Result<(), CoreFault> {
        self.pages
            .get_mut(Self::address(slot).0)
            .and_then(Option::take)
            .ok_or(CoreFault::OutOfBounds)?;
        Ok(())
    }
    /// Release page storage grown by a bulk turn once no entry needs to survive.
    pub(crate) fn release_if_bulk(&mut self) {
        if self.pages.len() > 2 {
            self.pages = Vec::new();
        }
    }
}
impl<T: Default, const WIDTH: usize> Pages<T, WIDTH> {
    pub fn ensure(&mut self, slot: u32) -> Result<(), CoreFault> {
        let (p, _) = Self::address(slot);
        if slot >= SLOT_LIMIT {
            return Err(CoreFault::AllocationRefused);
        }
        // The directory grows to the pages used; a page keeps its address as it grows.
        if p >= self.pages.len() {
            self.pages.try_reserve(p + 1 - self.pages.len())?;
            self.pages.resize_with(p + 1, || None);
        }
        if self.pages[p].is_none() {
            #[cfg(test)]
            if core::mem::take(&mut self.refuse_page) {
                return Err(CoreFault::AllocationRefused);
            }
            let mut page = Vec::new();
            page.try_reserve_exact(WIDTH)?;
            page.resize_with(WIDTH, T::default);
            let page = page.into_boxed_slice().try_into();
            self.pages[p] = Some(page.map_err(|_| CoreFault::OutOfBounds)?);
        }
        Ok(())
    }
}

pub struct PagedColumn<T> {
    pub(crate) rows: Pages<Option<(u32, T)>>,
}
impl<T> Default for PagedColumn<T> {
    fn default() -> Self {
        Self {
            rows: Pages::default(),
        }
    }
}
impl<T> PagedColumn<T> {
    pub fn get(&self, id: SlotId) -> Option<&T> {
        self.rows
            .get(id.slot)?
            .as_ref()
            .filter(|(g, _)| *g == id.generation)
            .map(|(_, value)| value)
    }
    pub(crate) fn get_mut(&mut self, id: SlotId) -> Option<&mut T> {
        self.rows
            .get_mut(id.slot)?
            .as_mut()
            .filter(|(g, _)| *g == id.generation)
            .map(|(_, value)| value)
    }
    pub fn insert(&mut self, id: SlotId, value: T) -> Result<(), CoreFault> {
        self.rows.ensure(id.slot)?;
        let cell = self.rows.get_mut(id.slot).ok_or(CoreFault::OutOfBounds)?;
        if cell.as_ref().is_some_and(|(g, _)| *g != id.generation) {
            return Err(CoreFault::StaleSlot);
        }
        *cell = Some((id.generation, value));
        Ok(())
    }
    pub fn remove(&mut self, id: SlotId) -> Option<T> {
        self.get(id)?;
        self.rows.get_mut(id.slot)?.take().map(|(_, v)| v)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Heads {
    next: u32,
    issued: u32,
    released_mounts: u32,
    free: Option<u32>,
    first: Option<u32>,
    last: Option<u32>,
}
#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum Membership {
    #[default]
    Retired,
    Live,
    Free(Option<u32>),
    Waiting {
        epoch: u64,
        next: Option<u32>,
    },
}
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Meta {
    generation: u32,
    mount: u32,
    number: u32,
    // The released generation stack uses one cell per slot, addressed by stack depth.
    released_mount: u32,
    membership: Membership,
}

#[derive(Default)]
pub struct SlotAllocator {
    pub(crate) heads: Heads,
    pub(crate) rows: Pages<Meta>,
    acknowledged: u64,
}
impl SlotAllocator {
    pub(crate) fn mount(&self, id: SlotId) -> u32 {
        self.rows.get(id.slot).expect("live mount").mount
    }
    pub(crate) fn number(&self, id: SlotId) -> u32 {
        self.rows.get(id.slot).expect("live mount").number
    }
    pub fn contains(&self, id: SlotId) -> bool {
        self.rows.get(id.slot).is_some_and(|m| {
            m.generation == id.generation && matches!(m.membership, Membership::Live)
        })
    }
    pub fn advance_ack(&mut self, epoch: u64) {
        self.acknowledged = self.acknowledged.max(epoch);
    }
    fn write(&mut self, slot: u32, value: Meta, journal: &mut TxnJournal) -> Result<(), CoreFault> {
        if self.rows.get(slot).is_none() {
            journal.reserve_one()?;
            self.rows.ensure(slot)?;
            journal.record(Undo::MetaPage(slot));
        }
        let row = self.rows.get_mut(slot).ok_or(CoreFault::OutOfBounds)?;
        journal.before_meta(slot, *row)?;
        *row = value;
        Ok(())
    }
    pub(crate) fn allocate(&mut self, journal: &mut TxnJournal) -> Result<SlotId, CoreFault> {
        journal.before_heads(self.heads)?;
        let slot = if let Some(slot) = self.heads.free {
            let Some(Meta {
                membership: Membership::Free(next),
                ..
            }) = self.rows.get(slot)
            else {
                return Err(CoreFault::StaleSlot);
            };
            self.heads.free = *next;
            slot
        } else if let Some((slot, next)) = self.eligible() {
            self.heads.first = next;
            if next.is_none() {
                self.heads.last = None;
            }
            slot
        } else {
            let slot = self.heads.next;
            if slot >= SLOT_LIMIT {
                return Err(CoreFault::AllocationRefused);
            }
            self.heads.next += 1;
            slot
        };
        let mut meta = self.rows.get(slot).copied().unwrap_or_default();
        meta.mount = if let Some(top) = self.heads.released_mounts.checked_sub(1) {
            self.heads.released_mounts = top;
            self.rows
                .get(top)
                .ok_or(CoreFault::StaleSlot)?
                .released_mount
        } else {
            1
        };
        meta.number = if meta.generation == 0 {
            slot + 1
        } else {
            let issued = self
                .heads
                .issued
                .checked_add(1)
                .ok_or(CoreFault::IntegerOverflow)?;
            let number = SLOT_LIMIT
                .checked_add(issued)
                .ok_or(CoreFault::IntegerOverflow)?;
            self.heads.issued = issued;
            number
        };
        meta.membership = Membership::Live;
        self.write(slot, meta, journal)?;
        Ok(SlotId {
            slot,
            generation: meta.generation,
        })
    }
    // Equal-epoch entries form one contiguous segment; only its head is examined.
    fn eligible(&self) -> Option<(u32, Option<u32>)> {
        let slot = self.heads.first?;
        match self.rows.get(slot)?.membership {
            Membership::Waiting { epoch, next } if epoch <= self.acknowledged => Some((slot, next)),
            _ => None,
        }
    }
    pub(crate) fn recycle(
        &mut self,
        id: SlotId,
        journal: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        self.release(id, None, journal)
    }
    pub(crate) fn quarantine_slot(
        &mut self,
        id: SlotId,
        removal_epoch: u64,
        journal: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        self.release(id, Some(removal_epoch), journal)
    }
    fn release(
        &mut self,
        id: SlotId,
        epoch: Option<u64>,
        journal: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        if !self.contains(id) {
            return Err(CoreFault::StaleSlot);
        }
        journal.before_heads(self.heads)?;
        if let Some(next) = self.mount(id).checked_add(1) {
            let top = self.heads.released_mounts;
            let mut cell = *self.rows.get(top).ok_or(CoreFault::StaleSlot)?;
            cell.released_mount = next;
            self.write(top, cell, journal)?;
            self.heads.released_mounts += 1;
        }
        let mut meta = *self.rows.get(id.slot).ok_or(CoreFault::StaleSlot)?;
        meta.membership = Membership::Retired;
        if let Some(generation) = id.generation.checked_add(1) {
            meta.generation = generation;
            if let Some(epoch) = epoch {
                if let Some(tail) = self.heads.last {
                    let mut prev = *self.rows.get(tail).ok_or(CoreFault::StaleSlot)?;
                    let Membership::Waiting { next, .. } = &mut prev.membership else {
                        return Err(CoreFault::StaleSlot);
                    };
                    *next = Some(id.slot);
                    self.write(tail, prev, journal)?;
                } else {
                    self.heads.first = Some(id.slot);
                }
                self.heads.last = Some(id.slot);
                meta.membership = Membership::Waiting { epoch, next: None };
            } else {
                meta.membership = Membership::Free(self.heads.free);
                self.heads.free = Some(id.slot);
            }
        }
        self.write(id.slot, meta, journal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::DedupStamp;
    #[test]
    fn maximum_generation_is_permanent_retirement() {
        let mut arena = SlotAllocator::default();
        let mut journal = TxnJournal::default();
        journal.begin(DedupStamp(1));
        let first = arena.allocate(&mut journal).unwrap();
        let last = SlotId {
            generation: u32::MAX,
            ..first
        };
        arena.rows.get_mut(first.slot).unwrap().generation = u32::MAX;
        arena.quarantine_slot(last, 7, &mut journal).unwrap();
        arena.advance_ack(7);
        let next = arena.allocate(&mut journal).unwrap();
        assert_ne!(next.slot, last.slot);
        assert!(!arena.contains(last));
    }
}
