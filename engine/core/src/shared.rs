//! A session creates each pool before opening its first turn. New shared values
//! use fallible page allocation; cloning an existing handle only retains it.
use crate::{slot::Pages, CoreFault};
use alloc::rc::Rc;
use core::cell::{Cell, RefCell};

enum Entry<T> {
    Free(Option<u32>),
    Live { count: Cell<u32>, value: T },
}
impl<T> Default for Entry<T> {
    fn default() -> Self {
        Self::Free(None)
    }
}
pub(crate) struct Storage<T> {
    #[cfg(debug_assertions)]
    reclaims: u64,
    // A small scene holds only a few directory nodes in each pool. A
    // shared node can hold sixteen links, so its first page dominates.
    pages: Pages<Entry<T>, 16>,
    next: u32,
    free: Option<u32>,
    /// The entries that hold a value.
    live: u32,
}
impl<T> Storage<T> {
    #[inline(always)]
    fn held(&self, slot: u32) -> (&Cell<u32>, &T) {
        let Some(Entry::Live { count, value }) = self.pages.get(slot) else {
            unreachable!("owned pool entry")
        };
        (count, value)
    }
    #[inline(always)]
    pub(crate) fn value(&self, handle: &Handle<T>) -> &T {
        self.held(handle.slot).1
    }
}
/// The bytes of entries an emptied pool keeps for the next turn.
const RETAINED: usize = 64 * 1024;
pub(crate) struct Pool<T>(Rc<RefCell<Storage<T>>>);
impl<T> Clone for Pool<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T> Default for Pool<T> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Storage {
            #[cfg(debug_assertions)]
            reclaims: 0,
            pages: Pages::default(),
            next: 0,
            free: None,
            live: 0,
        })))
    }
}
impl<T> Pool<T> {
    #[cfg(debug_assertions)]
    pub(crate) fn reclaims(&self) -> u64 {
        self.0.borrow().reclaims
    }
    #[cfg(test)]
    pub(crate) fn allocated_slots(&self) -> u32 {
        self.0.borrow().next
    }
    /// Refuse the next page this pool asks for.
    #[cfg(test)]
    pub(crate) fn refuse_page(&self) {
        self.0.borrow_mut().pages.refuse_page = true;
    }
    /// Give back what a bulk turn grew an emptied pool to: once no value is held, the
    /// pool keeps what an ordinary turn uses, as a turn's scratch lists do. The pending
    /// delta's records of a list's first revision are released when it is acknowledged,
    /// and nothing reads their pages again.
    pub fn give_back(&self) -> bool {
        let mut storage = self.0.borrow_mut();
        if storage.live == 0 && storage.next as usize * core::mem::size_of::<Entry<T>>() > RETAINED
        {
            storage.pages = Pages::default();
            storage.next = 0;
            storage.free = None;
            return true;
        }
        false
    }
    #[inline(always)]
    pub(crate) fn with_storage<R>(&self, f: impl FnOnce(&Storage<T>) -> R) -> R {
        f(&self.0.borrow())
    }
    pub fn put(&self, value: T) -> Result<Handle<T>, CoreFault> {
        let mut storage = self.0.borrow_mut();
        let slot = storage.free.unwrap_or(storage.next);
        if storage.free.is_none() {
            storage.pages.ensure(slot)?;
            storage.next += 1;
        }
        let entry = storage.pages.get_mut(slot).expect("reserved pool entry");
        let Entry::Free(next) = *entry else {
            unreachable!("free pool entry")
        };
        *entry = Entry::Live {
            count: Cell::new(1),
            value,
        };
        storage.free = next;
        storage.live += 1;
        Ok(Handle {
            pool: self.clone(),
            slot,
        })
    }
    /// Scan up to `window` recent handles (plus `handles[0]` when `check_first`) under
    /// one pool borrow, returning a retained handle to the first matching entry.
    pub fn find_recent(
        &self,
        handles: &[Handle<T>],
        window: usize,
        check_first: bool,
        mut matches: impl FnMut(&T) -> bool,
    ) -> Option<Handle<T>> {
        let storage = self.0.borrow();
        let start = handles.len().saturating_sub(window);
        let first = handles[..start].first().filter(|_| check_first);
        first
            .into_iter()
            .chain(handles[start..].iter().rev())
            .find(|h| Rc::ptr_eq(&h.pool.0, &self.0) && matches(storage.value(h)))
            .cloned()
    }
}
pub(crate) struct Handle<T> {
    pool: Pool<T>,
    slot: u32,
}
impl<T> Handle<T> {
    /// The handle's count and value, read. Callers only read or retain from this pool
    /// while it is borrowed.
    #[inline(always)]
    fn held<R>(&self, f: impl FnOnce(&Cell<u32>, &T) -> R) -> R {
        let storage = self.pool.0.borrow();
        let (count, value) = storage.held(self.slot);
        f(count, value)
    }
    pub fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.held(|_, value| f(value))
    }
    /// The value, read where it is for as long as the borrow is held: as under `read`,
    /// its holder only reads or retains from this pool meanwhile.
    pub fn get(&self) -> core::cell::Ref<'_, T> {
        core::cell::Ref::map(self.pool.0.borrow(), |storage| storage.held(self.slot).1)
    }
    pub fn identical(&self, other: &Self) -> bool {
        self.slot == other.slot && Rc::ptr_eq(&self.pool.0, &other.pool.0)
    }
    /// Whether this is the value's only handle.
    pub fn sole(&self) -> bool {
        self.held(|count, _| count.get() == 1)
    }
    /// Take the value out of the pool if this is its only handle; otherwise drop this handle.
    pub(crate) fn take_sole(self) -> Option<T> {
        if self.sole() {
            return self.release();
        }
        None
    }
    // A successful take leaves a free entry for the consumed handle's Drop.
    fn release(&self) -> Option<T> {
        let mut storage = self.pool.0.borrow_mut();
        let next = storage.free;
        let entry = storage.pages.get_mut(self.slot).expect("owned pool entry");
        let Entry::Live { count, .. } = entry else {
            return None;
        };
        let owners = count.get();
        if owners == u32::MAX {
            return None;
        }
        if owners != 1 {
            count.set(owners - 1);
            return None;
        }
        let Entry::Live { value, .. } = core::mem::replace(entry, Entry::Free(next)) else {
            unreachable!("live pool entry")
        };
        storage.free = Some(self.slot);
        storage.live -= 1;
        #[cfg(debug_assertions)]
        {
            storage.reclaims += 1;
        }
        Some(value)
    }
    /// Hold an exclusive borrow of the pool. Shared arenas use this to edit
    /// their private paths while snapshots still hold other paths.
    pub(crate) fn borrow_mut(&self) -> core::cell::RefMut<'_, T> {
        core::cell::RefMut::map(self.pool.0.borrow_mut(), |storage| {
            let Some(Entry::Live { value, .. }) = storage.pages.get_mut(self.slot) else {
                unreachable!("owned pool entry")
            };
            value
        })
    }
    /// Change a private value in place. The closure cannot borrow this pool.
    pub fn write<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.borrow_mut())
    }
}
impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        self.held(|count, _| count.set(count.get().saturating_add(1)));
        Self {
            pool: self.pool.clone(),
            slot: self.slot,
        }
    }
}
impl<T> Drop for Handle<T> {
    fn drop(&mut self) {
        // A branch may release children from this same pool, so the value is dropped once
        // the pool is no longer held for writing.
        drop(self.release());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slot::SLOT_LIMIT;

    #[test]
    fn shared_pages_start_small_and_keep_the_full_slot_range() {
        let pool = Pool::default();
        let first = pool.put(0u32).unwrap();
        let mut held = alloc::vec::Vec::new();
        pool.refuse_page();
        loop {
            match pool.put(pool.allocated_slots()) {
                Err(CoreFault::AllocationRefused) => break,
                result => held.push(result.unwrap()),
            }
        }
        let boundary = pool.allocated_slots();
        assert!(boundary <= 16, "first shared page has {boundary} entries");
        assert_eq!(first.read(|&v| v), 0);
        for n in boundary..SLOT_LIMIT {
            held.push(pool.put(n).unwrap());
        }
        assert_eq!(held.len(), (SLOT_LIMIT - 1) as usize);
        assert_eq!(pool.put(0).err(), Some(CoreFault::AllocationRefused));
        assert_eq!(first.read(|&v| v), 0);
        for (n, handle) in (1..SLOT_LIMIT).zip(&held) {
            assert_eq!(handle.read(|&v| v), n);
        }
        assert_eq!(first.clone().take_sole(), None);
        assert_eq!(first.take_sole(), Some(0));
        let reused = pool.put(7).unwrap();
        assert_eq!(reused.slot, 0);
        assert_eq!(pool.put(8).err(), Some(CoreFault::AllocationRefused));
        assert_eq!(reused.take_sole(), Some(7));
    }
}
