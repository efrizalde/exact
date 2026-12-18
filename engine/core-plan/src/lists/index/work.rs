// Test-only observation of logical entries read or copied in a size index.
use std::{
    cell::Cell,
    ops::{Deref, DerefMut, Index, IndexMut},
    slice::SliceIndex,
};

#[cfg(test)]
thread_local! {
    static ENTRIES: Cell<u64> = const { Cell::new(0) };
}

pub(crate) fn count(n: usize) {
    ENTRIES.with(|v| v.set(v.get() + n as u64));
}
pub(crate) fn entries() -> u64 {
    ENTRIES.with(Cell::get)
}

#[derive(Debug, PartialEq)]
pub(super) struct Entries<T>(Vec<T>);

impl<T> From<Vec<T>> for Entries<T> {
    fn from(v: Vec<T>) -> Self {
        Self(v)
    }
}
impl<T: Clone> Clone for Entries<T> {
    fn clone(&self) -> Self {
        count(self.len());
        Self(self.0.clone())
    }
}
impl<T> Deref for Entries<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}
impl<T> DerefMut for Entries<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        &mut self.0
    }
}
impl<T> Entries<T> {
    pub(super) fn get(&self, i: usize) -> Option<&T> {
        let entry = self.0.get(i);
        count(usize::from(entry.is_some()));
        entry
    }
}
impl<T, I: SliceIndex<[T]>> Index<I> for Entries<T> {
    type Output = I::Output;
    fn index(&self, i: I) -> &Self::Output {
        let read = &self.0[i];
        count(std::mem::size_of_val(read) / size_of::<T>());
        read
    }
}
impl<T, I: SliceIndex<[T]>> IndexMut<I> for Entries<T> {
    fn index_mut(&mut self, i: I) -> &mut Self::Output {
        &mut self.0[i]
    }
}

/// The position table's entries are copied by a full index clone.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Positions(super::HashMap<super::Rc<str>, usize>);

impl From<super::HashMap<super::Rc<str>, usize>> for Positions {
    fn from(map: super::HashMap<super::Rc<str>, usize>) -> Self {
        Self(map)
    }
}
impl Clone for Positions {
    fn clone(&self) -> Self {
        count(self.len());
        Self(self.0.clone())
    }
}
impl Deref for Positions {
    type Target = super::HashMap<super::Rc<str>, usize>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl DerefMut for Positions {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
include!("work_tests.rs");
