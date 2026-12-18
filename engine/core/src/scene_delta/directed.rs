use crate::{
    shared::{Handle, Pool},
    slot::SLOT_LIMIT,
    CoreFault,
};
#[cfg(debug_assertions)]
use alloc::rc::Rc;
#[cfg(debug_assertions)]
use core::cell::Cell;

const DIRECTED_WORDS: usize = 64;
const DIRECTED_PAGE_SLOTS: u32 = (DIRECTED_WORDS * 64) as u32;
const DIRECTED_PAGES: usize = (SLOT_LIMIT / DIRECTED_PAGE_SLOTS) as usize;
const _: () = assert!(SLOT_LIMIT % DIRECTED_PAGE_SLOTS == 0);

#[derive(Clone)]
struct DirectedPage {
    words: [u64; DIRECTED_WORDS],
    count: u16,
}

impl Default for DirectedPage {
    fn default() -> Self {
        Self {
            words: [0; DIRECTED_WORDS],
            count: 0,
        }
    }
}

#[derive(Clone, Default)]
struct DirectedDir([Option<Handle<DirectedPage>>; DIRECTED_PAGES]);

/// Persistent paged bitmap of directed (non-root) slots backed by fallible [`Pool`]s.
/// Cloning retains only the directory handle (zero heap allocations).
#[derive(Clone, Default)]
pub(super) struct DirectedSet {
    pages: Pool<DirectedPage>,
    dir: Pool<DirectedDir>,
    #[cfg(debug_assertions)]
    row_reads: Rc<Cell<u64>>,
    root: Option<Handle<DirectedDir>>,
}

impl DirectedSet {
    #[cfg(debug_assertions)]
    pub(super) fn row_reads(&self) -> u64 {
        self.row_reads.get()
    }

    #[cfg(debug_assertions)]
    pub(super) fn reclaims(&self) -> u64 {
        self.pages.reclaims() + self.dir.reclaims()
    }

    #[inline]
    pub(super) fn contains(&self, slot: u32) -> bool {
        let Some(root) = &self.root else {
            return false;
        };
        let p = (slot / DIRECTED_PAGE_SLOTS) as usize;
        let bit = (slot % DIRECTED_PAGE_SLOTS) as usize;
        let found = root.read(|d| {
            d.0.get(p).and_then(Option::as_ref).is_some_and(|page| {
                page.read(|pg| (pg.words[bit / 64] & (1u64 << (bit % 64))) != 0)
            })
        });
        #[cfg(debug_assertions)]
        if found {
            self.row_reads.set(self.row_reads.get().saturating_add(1));
        }
        found
    }

    /// The caller checked that membership changes.
    pub(super) fn set(&mut self, slot: u32, present: bool) -> Result<(), CoreFault> {
        if slot >= SLOT_LIMIT {
            return Err(CoreFault::OutOfBounds);
        }
        let p = (slot / DIRECTED_PAGE_SLOTS) as usize;
        let bit = (slot % DIRECTED_PAGE_SLOTS) as usize;
        let w = bit / 64;
        let mask = 1u64 << (bit % 64);
        // Borrow through the directory. Retaining its handle would make even a
        // private page look shared for the duration of the edit.
        let next_page = {
            let dir = self.root.as_ref().map(Handle::get);
            let page = dir.as_ref().and_then(|d| d.0[p].as_ref());
            debug_assert_ne!(
                page.is_some_and(|h| h.read(|pg| pg.words[w] & mask != 0)),
                present
            );
            let update = |pg: &mut DirectedPage| {
                if present {
                    pg.words[w] |= mask;
                    pg.count += 1;
                } else {
                    pg.words[w] &= !mask;
                    pg.count -= 1;
                }
            };
            match page {
                Some(h) if !present && h.read(|pg| pg.count == 1) => None,
                Some(h) if self.root.as_ref().is_some_and(Handle::sole) && h.sole() => {
                    h.write(update);
                    return Ok(());
                }
                _ => {
                    let mut next = page.map(|h| h.read(Clone::clone)).unwrap_or_default();
                    update(&mut next);
                    Some(self.pages.put(next)?)
                }
            }
        };
        match &self.root {
            Some(root) if root.sole() => {
                root.write(|d| d.0[p] = next_page);
            }
            Some(root) => {
                let mut copy = root.read(Clone::clone);
                copy.0[p] = next_page;
                self.root = Some(self.dir.put(copy)?);
            }
            None => {
                let mut dir = DirectedDir::default();
                dir.0[p] = next_page;
                self.root = Some(self.dir.put(dir)?);
            }
        }
        Ok(())
    }

    pub(super) fn rank(&self, slot: u32) -> u32 {
        let Some(root) = &self.root else {
            return 0;
        };
        let p = (slot / DIRECTED_PAGE_SLOTS) as usize;
        let bit = (slot % DIRECTED_PAGE_SLOTS) as usize;
        root.read(|d| {
            let mut total = 0u32;
            for page in d.0.iter().take(p).flatten() {
                total += page.read(|pg| u32::from(pg.count));
            }
            if let Some(Some(page)) = d.0.get(p) {
                total += page.read(|pg| {
                    let w = bit / 64;
                    let mut n = 0u32;
                    for &word in &pg.words[..w] {
                        n += word.count_ones();
                    }
                    let b = bit % 64;
                    if b != 0 {
                        n += (pg.words[w] & ((1u64 << b) - 1)).count_ones();
                    }
                    n
                });
            }
            total
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_change_to_a_shared_page_copies_it() {
        let mut set = DirectedSet::default();
        for slot in [0, 63, 64, 4095, 4096, SLOT_LIMIT - 1] {
            set.set(slot, true).unwrap();
        }
        assert_eq!(set.pages.allocated_slots(), 3);
        let held = set.clone();
        set.set(63, false).unwrap();
        set.set(128, true).unwrap();
        set.set(4095, false).unwrap();
        assert_eq!(set.pages.allocated_slots(), 4);
        assert_eq!(set.rank(4096), 3);
        assert_eq!(held.rank(4096), 4);
        assert_eq!(set.rank(SLOT_LIMIT), 5);
        assert!(held.contains(63) && !set.contains(63));
        assert!(!held.contains(128) && set.contains(128));
    }
}
