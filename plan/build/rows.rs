pub(super) fn write(w: &mut String) {
    w.push_str(
        r#"
mod rows {
    use super::BindingsRow;
    use alloc::{borrow::Cow, boxed::Box, vec, vec::Vec};

    pub trait Row: Copy {
        const WIDTH: usize;
        fn read(bytes: &[u8]) -> Self;
    }

    #[derive(Clone)]
    enum Storage<R> {
        Owned(Vec<R>),
        Encoded(Cow<'static, [u8]>),
        Indexed(Box<Dictionary<R>>),
    }

    // Keep the extra pointers out of small plans and tables of nodes.
    #[derive(Clone)]
    struct Dictionary<R> {
        values: Box<[R]>,
        ids: Box<[u16]>,
    }

    /// Fixed-width rows, materialized or read from validated plan bytes.
    #[derive(Clone)]
    pub struct Rows<R> {
        storage: Storage<R>,
    }

    impl<R> Default for Rows<R> {
        fn default() -> Self {
            Self { storage: Storage::Owned(Vec::new()) }
        }
    }

    // Build the dictionary directly. Allocating the full table first can
    // leave its dirty pages in the allocator even after it is freed.
    pub(super) struct Bindings {
        limit: usize,
        values: Vec<BindingsRow>,
        ids: Vec<u16>,
        slots: Vec<u16>,
    }

    impl Bindings {
        pub(super) fn new(count: usize) -> Self {
            if count < 4096 {
                return Self {
                    limit: 0,
                    values: Vec::with_capacity(count),
                    ids: Vec::new(),
                    slots: Vec::new(),
                };
            }
            // At most half a row plus two bytes per id. Reserve u16::MAX
            // for an empty slot in the temporary lookup table.
            let limit = (count / 2).min(u16::MAX as usize);
            Self {
                limit,
                values: Vec::with_capacity(limit),
                ids: Vec::with_capacity(count),
                slots: vec![u16::MAX; 4 * limit.next_power_of_two()],
            }
        }

        pub(super) fn push(&mut self, row: BindingsRow) {
            if !self.slots.is_empty() {
                if let Some(id) = self.intern(row) {
                    self.ids.push(id);
                    return;
                }
                // Fall back once, preserving every id already handed out.
                let mut flat = Vec::with_capacity(self.ids.capacity());
                flat.extend(self.ids.iter().map(|&id| self.values[id as usize]));
                self.values = flat;
                self.ids = Vec::new();
                self.slots = Vec::new();
            }
            self.values.push(row);
        }

        fn intern(&mut self, row: BindingsRow) -> Option<u16> {
            let key = row.expr.offset
                ^ row.expr.len.rotate_left(16)
                ^ u32::from(row.id).rotate_left(8);
            let hash = key.wrapping_mul(0x9e37_79b9) >> (32 - self.slots.len().ilog2());
            let mask = self.slots.len() - 1;
            // Bound work on colliding input. Only full row equality permits reuse.
            for probe in 0..32 {
                let slot = &mut self.slots[(hash as usize + probe) & mask];
                if *slot == u16::MAX {
                    if self.values.len() == self.limit {
                        return None;
                    }
                    *slot = self.values.len() as u16;
                    self.values.push(row);
                    return Some(*slot);
                }
                if self.values[*slot as usize] == row {
                    return Some(*slot);
                }
            }
            None
        }

        pub(super) fn finish(self) -> Rows<BindingsRow> {
            let storage = if self.slots.is_empty() {
                Storage::Owned(self.values)
            } else {
                Storage::Indexed(Box::new(Dictionary {
                    values: self.values.into_boxed_slice(),
                    ids: self.ids.into_boxed_slice(),
                }))
            };
            Rows { storage }
        }
    }

    impl Rows<BindingsRow> {
        /// Size and index for a parallel table of facts that depend only on
        /// a binding's contents. Slots are dense in first occurrence order.
        pub fn fact_slots(&self) -> (usize, impl Fn(super::BindingsId) -> usize + '_) {
            let (len, ids) = match &self.storage {
                Storage::Indexed(table) => (table.values.len(), Some(&table.ids)),
                _ => (self.len(), None),
            };
            (len, move |id| {
                let i = id.0 as usize;
                ids.map_or(i, |ids| ids[i] as usize)
            })
        }

        /// Visit each dictionary entry once, or every row for a flat table.
        #[inline]
        pub fn unique_iter(&self) -> RowsIter<'_, BindingsRow> {
            match &self.storage {
                Storage::Indexed(table) => RowsIter::Owned(table.values.iter()),
                _ => self.iter(),
            }
        }

        // Each dictionary entry is checked at its first wire position.
        // Equal rows have identical references under the same admission mask.
        pub(super) fn validation_rows(&self) -> impl Iterator<Item = (usize, BindingsRow)> + '_ {
            let mut next = 0;
            self.iter().enumerate().filter(move |&(i, _)| {
                let Storage::Indexed(table) = &self.storage else { return true };
                if (table.ids[i] as usize) < next {
                    return false;
                }
                next += 1;
                true
            })
        }
    }

    impl<R: Row> Rows<R> {
        // Only the validating decoder may lend bytes to a table.
        pub(super) fn lent(bytes: &'static [u8]) -> Self {
            Self { storage: Storage::Encoded(Cow::Borrowed(bytes)) }
        }

        pub(super) fn copied(bytes: &[u8]) -> Self {
            Self { storage: Storage::Encoded(Cow::Owned(bytes.to_vec())) }
        }

        /// Number of rows.
        #[inline]
        pub fn len(&self) -> usize {
            match &self.storage {
                Storage::Owned(rows) => rows.len(),
                Storage::Encoded(bytes) => bytes.len() / R::WIDTH,
                Storage::Indexed(table) => table.ids.len(),
            }
        }

        /// Whether the table has no rows.
        #[inline]
        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }

        /// Read one row by index.
        #[inline]
        pub fn get(&self, i: usize) -> Option<R> {
            match &self.storage {
                Storage::Owned(rows) => rows.get(i).copied(),
                Storage::Indexed(table) => Some(table.values[*table.ids.get(i)? as usize]),
                Storage::Encoded(bytes) => {
                    let start = i.checked_mul(R::WIDTH)?;
                    bytes.get(start..start.checked_add(R::WIDTH)?).map(R::read)
                }
            }
        }

        /// Read rows in table order.
        #[inline]
        pub fn iter(&self) -> RowsIter<'_, R> {
            match &self.storage {
                Storage::Owned(rows) => RowsIter::Owned(rows.iter()),
                Storage::Encoded(bytes) => RowsIter::Lent(bytes.chunks_exact(R::WIDTH)),
                Storage::Indexed(table) => RowsIter::Indexed(&table.values, table.ids.iter()),
            }
        }

        /// Materialize one row per id on first mutation.
        pub fn to_mut(&mut self) -> &mut Vec<R> {
            if !matches!(self.storage, Storage::Owned(_)) {
                let mut rows = Vec::with_capacity(self.len());
                rows.extend(self.iter());
                self.storage = Storage::Owned(rows);
            }
            match &mut self.storage {
                Storage::Owned(rows) => rows,
                _ => unreachable!(),
            }
        }

        #[doc(hidden)]
        pub fn is_lent(&self) -> bool {
            matches!(self.storage, Storage::Encoded(Cow::Borrowed(_)))
        }
    }

    /// [`Rows::iter`]: rows by value, encoded rows are read from their bytes in turn.
    pub enum RowsIter<'a, R> {
        Owned(core::slice::Iter<'a, R>),
        Lent(core::slice::ChunksExact<'a, u8>),
        Indexed(&'a [R], core::slice::Iter<'a, u16>),
    }

    impl<R: Row> Iterator for RowsIter<'_, R> {
        type Item = R;
        #[inline]
        fn next(&mut self) -> Option<R> {
            match self {
                RowsIter::Owned(rows) => rows.next().copied(),
                RowsIter::Lent(rows) => rows.next().map(R::read),
                RowsIter::Indexed(rows, ids) => ids.next().map(|&id| rows[id as usize]),
            }
        }
        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            match self {
                RowsIter::Owned(rows) => rows.size_hint(),
                RowsIter::Lent(rows) => rows.size_hint(),
                RowsIter::Indexed(_, ids) => ids.size_hint(),
            }
        }
    }

    impl<R: Row> DoubleEndedIterator for RowsIter<'_, R> {
        #[inline]
        fn next_back(&mut self) -> Option<R> {
            match self {
                RowsIter::Owned(rows) => rows.next_back().copied(),
                RowsIter::Lent(rows) => rows.next_back().map(R::read),
                RowsIter::Indexed(rows, ids) => ids.next_back().map(|&id| rows[id as usize]),
            }
        }
    }

    impl<R: Row> ExactSizeIterator for RowsIter<'_, R> {}

    impl<R: Row + core::fmt::Debug> core::fmt::Debug for Rows<R> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.debug_list().entries(self.iter()).finish()
        }
    }

    impl<R: Row + PartialEq> PartialEq for Rows<R> {
        fn eq(&self, other: &Self) -> bool {
            self.len() == other.len() && self.iter().eq(other.iter())
        }
    }
}
pub use rows::{Rows, RowsIter};
"#,
    );
}
