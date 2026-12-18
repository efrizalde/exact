//! The occurrences that read each cell. The index is persistent: a turn stages the readers
//! it leaves beside those that stand, copying only the paths it writes, and installing them
//! is a move, which allocates nothing.
use alloc::rc::Rc;
use exact_core::Ordered;

#[derive(Clone, Default)]
pub(in crate::state) struct Readers(
    Ordered<usize, Ordered<Rc<str>, ()>>,
    #[cfg(test)] core::cell::Cell<usize>,
);

impl Readers {
    /// The identities that read `cell`.
    pub fn ids(&self, cell: usize) -> impl Iterator<Item = &str> {
        let ids = self
            .0
            .get(&cell)
            .into_iter()
            .flat_map(|ids| ids.keys().map(|id| &**id));
        #[cfg(test)]
        let ids = ids.inspect(|_| self.1.set(self.1.get() + 1));
        ids
    }

    #[cfg(test)]
    pub(super) fn visited(&self) -> usize {
        self.1.get()
    }

    pub fn contains(&self, cell: usize) -> bool {
        self.0.contains_key(&cell)
    }

    pub fn count(&self, cell: usize) -> usize {
        self.0.get(&cell).map_or(0, |ids| ids.len())
    }

    /// Every cell some occurrence reads, in order.
    pub fn cells(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.keys().copied()
    }

    /// Make `id` a reader of `cell`, or not.
    pub fn change(&mut self, cell: usize, id: &str, reads: bool) {
        let mut ids = self.0.get(&cell).cloned().unwrap_or_default();
        let changed = if reads {
            ids.insert(Rc::from(id), ())
        } else {
            ids.remove(id)
        };
        if !changed {
            return;
        }
        if ids.is_empty() {
            self.0.remove(&cell);
        } else {
            self.0.insert(cell, ids);
        }
    }

    pub fn add(&mut self, cell: usize, id: &str) {
        self.change(cell, id, true);
    }
}
