//! Compact ordered storage for side-table rows keyed by `u64`.
//!
//! Each nonempty table starts with one sorted vector. Above 64 rows, binary search
//! first finds the chunk by its last key. A split or merge shifts chunk descriptors
//! in the outer vector but moves rows only in the affected chunks.
//!
//! Keep mutations out of the table visitors so the linker can fold identical code
//! for records with the same layout.
use alloc::{boxed::Box, string::String, vec::Vec};
use core::fmt;
use core::ops::Index;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

const CHUNK_CAP: usize = 64;
const MERGE_TRIGGER: usize = CHUNK_CAP / 3;
const MERGE_LIMIT: usize = CHUNK_CAP;

type Pair<R> = (u64, (R, String));

#[derive(Clone)]
struct Chunk<R> {
    max_key: u64,
    entries: Vec<Pair<R>>,
}

#[derive(Clone)]
struct Chunked<R> {
    len: usize,
    chunks: Vec<Chunk<R>>,
}

#[derive(Clone, Default)]
enum Repr<R> {
    #[default]
    Empty,
    Flat(Vec<Pair<R>>),
    Chunked(Box<Chunked<R>>),
}

/// Ordered side-table rows keyed by node or visit id.
pub struct Rows<R> {
    repr: Repr<R>,
    #[cfg(test)]
    work: crate::apply_work::Counter,
}

impl<R> Default for Rows<R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R> Rows<R> {
    pub fn new() -> Self {
        Self {
            repr: Repr::Empty,
            #[cfg(test)]
            work: crate::apply_work::Counter::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn set_work(&mut self, work: crate::apply_work::Counter) {
        self.work = work;
    }

    #[cfg(test)]
    pub(crate) fn count(&self, update: impl FnOnce(&mut crate::apply_work::Work)) {
        self.work.count(update);
    }

    #[inline]
    pub fn len(&self) -> usize {
        match &self.repr {
            Repr::Empty => 0,
            Repr::Flat(v) => v.len(),
            Repr::Chunked(c) => c.len,
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        matches!(self.repr, Repr::Empty)
    }

    #[inline]
    pub fn clear(&mut self) {
        self.repr = Repr::Empty;
    }

    #[inline]
    pub fn get(&self, key: &u64) -> Option<&(R, String)> {
        let k = *key;
        match &self.repr {
            Repr::Empty => None,
            Repr::Flat(v) => v.binary_search_by_key(&k, |p| p.0).ok().map(|i| &v[i].1),
            Repr::Chunked(c) => {
                let ci = c.chunks.partition_point(|ch| ch.max_key < k);
                let ch = c.chunks.get(ci)?;
                ch.entries.binary_search_by_key(&k, |p| p.0).ok().map(|i| &ch.entries[i].1)
            }
        }
    }

    #[inline]
    pub fn get_mut(&mut self, key: &u64) -> Option<&mut (R, String)> {
        let k = *key;
        match &mut self.repr {
            Repr::Empty => None,
            Repr::Flat(v) => v.binary_search_by_key(&k, |p| p.0).ok().map(|i| &mut v[i].1),
            Repr::Chunked(c) => {
                let ci = c.chunks.partition_point(|ch| ch.max_key < k);
                let ch = c.chunks.get_mut(ci)?;
                ch.entries.binary_search_by_key(&k, |p| p.0).ok().map(|i| &mut ch.entries[i].1)
            }
        }
    }

    #[inline]
    pub fn contains_key(&self, key: &u64) -> bool {
        self.get(key).is_some()
    }

    #[inline(never)]
    pub fn insert(&mut self, key: u64, value: (R, String)) -> Option<(R, String)> {
        match &mut self.repr {
            Repr::Empty => {
                self.repr = Repr::Flat(vec![(key, value)]);
                return None;
            }
            Repr::Flat(v) => {
                let last = v.last().unwrap().0;
                let at = if key > last {
                    v.len()
                } else {
                    match v.binary_search_by_key(&key, |p| p.0) {
                        Ok(i) => return Some(core::mem::replace(&mut v[i].1, value)),
                        Err(i) => i,
                    }
                };
                if v.len() < CHUNK_CAP {
                    v.insert(at, (key, value));
                    return None;
                }
                let mut chunks = Vec::with_capacity(4);
                chunks.push(Chunk { max_key: last, entries: core::mem::take(v) });
                self.repr = Repr::Chunked(Box::new(Chunked { len: CHUNK_CAP, chunks }));
            }
            Repr::Chunked(_) => {}
        }
        let Repr::Chunked(c) = &mut self.repr else { unreachable!() };
        let tail = c.chunks.last_mut().unwrap();
        if key > tail.max_key {
            if tail.entries.len() < CHUNK_CAP {
                tail.entries.push((key, value));
                tail.max_key = key;
            } else {
                let mut entries = Vec::with_capacity(4);
                entries.push((key, value));
                c.chunks.push(Chunk { max_key: key, entries });
            }
        } else {
            let ci = c.chunks.partition_point(|ch| ch.max_key < key);
            let ch = &mut c.chunks[ci];
            let at = match ch.entries.binary_search_by_key(&key, |p| p.0) {
                Ok(i) => return Some(core::mem::replace(&mut ch.entries[i].1, value)),
                Err(i) => i,
            };
            if ch.entries.len() < CHUNK_CAP {
                ch.entries.insert(at, (key, value));
            } else {
                let mut right = ch.entries.split_off(CHUNK_CAP / 2);
                if at <= ch.entries.len() {
                    ch.entries.insert(at, (key, value));
                } else {
                    right.insert(at - ch.entries.len(), (key, value));
                }
                let max_key = ch.max_key;
                ch.max_key = ch.entries.last().unwrap().0;
                c.chunks.insert(ci + 1, Chunk { max_key, entries: right });
            }
        }
        c.len += 1;
        None
    }

    fn last_key(&self) -> Option<u64> {
        match &self.repr {
            Repr::Empty => None,
            Repr::Flat(v) => v.last().map(|p| p.0),
            Repr::Chunked(c) => c.chunks.last().map(|ch| ch.max_key),
        }
    }

    pub fn pop_last(&mut self) -> Option<Pair<R>> {
        let key = self.last_key()?;
        self.remove(&key).map(|value| (key, value))
    }

    /// Update an existing row in place reusing its `String` capacity, or insert a new row.
    #[inline(never)]
    pub(crate) fn upsert_text(&mut self, key: u64, row: R, text: &str) {
        let tail = self.last_key();
        if let Some(slot) = tail.filter(|last| key <= *last).and_then(|_| self.get_mut(&key)) {
            slot.0 = row;
            slot.1.clear();
            slot.1.push_str(text);
            if text.is_empty()
                || (slot.1.capacity() > 256 && slot.1.capacity() > text.len().saturating_mul(4))
            {
                slot.1.shrink_to_fit();
            }
        } else {
            self.insert(key, (row, text.into()));
        }
    }

    /// Populate an empty table from an exact-length iterator of strictly ascending keys,
    /// allocating tightly packed chunks once without intermediate growth or searches.
    #[inline(never)]
    pub(crate) fn populate_sorted<I>(&mut self, iter: I)
    where
        I: ExactSizeIterator<Item = (u64, (R, String))>,
    {
        debug_assert!(self.is_empty());
        let total = iter.len();
        if total == 0 {
            return;
        }
        if total <= CHUNK_CAP {
            let mut v = Vec::with_capacity(total);
            v.extend(iter);
            self.repr = Repr::Flat(v);
            return;
        }
        let num_chunks = total.div_ceil(CHUNK_CAP);
        let mut chunks = Vec::with_capacity(num_chunks);
        let mut it = iter;
        let mut remaining = total;
        while remaining > 0 {
            let take = remaining.min(CHUNK_CAP);
            let mut entries = Vec::with_capacity(take);
            for _ in 0..take {
                entries.push(it.next().unwrap());
            }
            let max_key = entries.last().unwrap().0;
            chunks.push(Chunk { max_key, entries });
            remaining -= take;
        }
        self.repr = Repr::Chunked(Box::new(Chunked { len: total, chunks }));
    }

    /// Skip equal slices when the chunk boundaries agree. Otherwise let the
    /// caller merge the two iterators across chunk boundaries.
    pub(crate) fn diff_aligned<E>(
        old: &Self,
        new: &Self,
        mut on_diff: impl FnMut(RowDiff<'_, R>) -> Result<(), E>,
    ) -> Result<bool, E>
    where
        R: PartialEq,
    {
        if let (Repr::Chunked(oc), Repr::Chunked(nc)) = (&old.repr, &new.repr) {
            if oc.chunks.len() == nc.chunks.len()
                && oc
                    .chunks
                    .iter()
                    .zip(&nc.chunks)
                    .all(|(a, b)| a.max_key == b.max_key && a.entries.len() == b.entries.len())
            {
                for (a, b) in oc.chunks.iter().zip(&nc.chunks) {
                    if a.entries == b.entries {
                        continue;
                    }
                    merge_slice_diff(&a.entries, &b.entries, &mut on_diff)?;
                }
                return Ok(true);
            }
        } else if let (Repr::Flat(ov), Repr::Flat(nv)) = (&old.repr, &new.repr) {
            if ov == nv {
                return Ok(true);
            }
            merge_slice_diff(ov, nv, &mut on_diff)?;
            return Ok(true);
        }
        Ok(false)
    }

    #[inline(never)]
    pub fn remove(&mut self, key: &u64) -> Option<(R, String)> {
        let k = *key;
        match &mut self.repr {
            Repr::Empty => None,
            Repr::Flat(v) => {
                let i = v.binary_search_by_key(&k, |p| p.0).ok()?;
                let (_, val) = v.remove(i);
                if v.is_empty() {
                    self.repr = Repr::Empty;
                } else if v.capacity() > 16 && v.len().saturating_mul(4) <= v.capacity() {
                    v.shrink_to(v.len().max(4));
                }
                Some(val)
            }
            Repr::Chunked(c) => {
                let ci = c.chunks.partition_point(|ch| ch.max_key < k);
                let ch = c.chunks.get_mut(ci)?;
                let i = ch.entries.binary_search_by_key(&k, |p| p.0).ok()?;
                let (_, val) = ch.entries.remove(i);
                c.len -= 1;
                if ch.entries.is_empty() {
                    c.chunks.remove(ci);
                } else {
                    if i == ch.entries.len() {
                        ch.max_key = ch.entries.last().unwrap().0;
                    }
                    rebalance_chunk(&mut c.chunks, ci);
                }
                self.normalize_chunked();
                Some(val)
            }
        }
    }

    /// Trim the boundary chunks and drop any whole chunks in `first..=last`.
    #[inline(never)]
    pub(crate) fn remove_range(&mut self, first: u64, last: u64) {
        if first > last {
            return;
        }
        match &mut self.repr {
            Repr::Empty => {}
            Repr::Flat(v) => {
                let lo = v.partition_point(|p| p.0 < first);
                let hi = v.partition_point(|p| p.0 <= last);
                if lo < hi {
                    v.drain(lo..hi);
                    if v.is_empty() {
                        self.repr = Repr::Empty;
                    } else if v.capacity() > 16 && v.len().saturating_mul(4) <= v.capacity() {
                        v.shrink_to(v.len().max(4));
                    }
                }
            }
            Repr::Chunked(c) => {
                let start_ci = c.chunks.partition_point(|ch| ch.max_key < first);
                if start_ci >= c.chunks.len() {
                    return;
                }
                let mut end_ci = start_ci;
                while end_ci < c.chunks.len() && c.chunks[end_ci].entries[0].0 <= last {
                    end_ci += 1;
                }
                if start_ci == end_ci {
                    return;
                }
                let mut removed = 0usize;
                let mut drop_start = start_ci;
                let mut drop_end = end_ci;
                if start_ci + 1 == end_ci {
                    let ch = &mut c.chunks[start_ci];
                    let lo = ch.entries.partition_point(|p| p.0 < first);
                    let hi = ch.entries.partition_point(|p| p.0 <= last);
                    if lo < hi {
                        removed += hi - lo;
                        ch.entries.drain(lo..hi);
                        if ch.entries.is_empty() {
                            c.chunks.remove(start_ci);
                        } else {
                            ch.max_key = ch.entries.last().unwrap().0;
                            rebalance_chunk(&mut c.chunks, start_ci);
                        }
                    }
                } else {
                    // Trim start boundary chunk if it keeps a prefix below `first`.
                    let first_ch = &mut c.chunks[start_ci];
                    let lo = first_ch.entries.partition_point(|p| p.0 < first);
                    if lo > 0 {
                        removed += first_ch.entries.len() - lo;
                        first_ch.entries.truncate(lo);
                        first_ch.max_key = first_ch.entries.last().unwrap().0;
                        drop_start = start_ci + 1;
                    }
                    // Trim end boundary chunk if it keeps a suffix above `last`.
                    let last_ci = end_ci - 1;
                    let last_ch = &mut c.chunks[last_ci];
                    let hi = last_ch.entries.partition_point(|p| p.0 <= last);
                    if hi < last_ch.entries.len() {
                        removed += hi;
                        last_ch.entries.drain(..hi);
                        drop_end = last_ci;
                    }
                    for ch in &c.chunks[drop_start..drop_end] {
                        removed += ch.entries.len();
                    }
                    if drop_start < drop_end {
                        c.chunks.drain(drop_start..drop_end);
                    }
                    if drop_start > 0 && drop_start - 1 < c.chunks.len() {
                        rebalance_chunk(&mut c.chunks, drop_start - 1);
                    }
                    if drop_start < c.chunks.len() {
                        rebalance_chunk(&mut c.chunks, drop_start);
                    }
                }
                c.len -= removed;
                self.normalize_chunked();
            }
        }
    }

    #[inline(never)]
    pub fn retain<F>(&mut self, mut f: F)
    where
        F: FnMut(&u64, &mut (R, String)) -> bool,
    {
        match &mut self.repr {
            Repr::Empty => {}
            Repr::Flat(v) => {
                v.retain_mut(|(k, val)| f(k, val));
                if v.is_empty() {
                    self.repr = Repr::Empty;
                } else if v.capacity() > 16 && v.len().saturating_mul(4) <= v.capacity() {
                    v.shrink_to(v.len().max(4));
                }
            }
            Repr::Chunked(c) => {
                let mut new_len = 0usize;
                c.chunks.retain_mut(|ch| {
                    ch.entries.retain_mut(|(k, val)| f(k, val));
                    if let Some(last) = ch.entries.last() {
                        ch.max_key = last.0;
                        if ch.entries.capacity() > 16
                            && ch.entries.len().saturating_mul(4) <= ch.entries.capacity()
                        {
                            ch.entries.shrink_to(ch.entries.len().max(8));
                        }
                        new_len += ch.entries.len();
                        true
                    } else {
                        false
                    }
                });
                c.len = new_len;
                let mut i = 0;
                while i + 1 < c.chunks.len() {
                    if c.chunks[i].entries.len() <= MERGE_TRIGGER
                        && c.chunks[i].entries.len() + c.chunks[i + 1].entries.len() <= MERGE_LIMIT
                    {
                        let next = c.chunks.remove(i + 1);
                        c.chunks[i].entries.extend(next.entries);
                        c.chunks[i].max_key = next.max_key;
                    } else {
                        i += 1;
                    }
                }
                self.normalize_chunked();
            }
        }
    }

    fn normalize_chunked(&mut self) {
        let state = match &mut self.repr {
            Repr::Chunked(c) => {
                if c.len == 0 || c.chunks.is_empty() {
                    0
                } else if c.chunks.len() == 1 {
                    1
                } else {
                    if c.chunks.capacity() > 8
                        && c.chunks.len().saturating_mul(4) <= c.chunks.capacity()
                    {
                        c.chunks.shrink_to(c.chunks.len().max(4));
                    }
                    2
                }
            }
            _ => 2,
        };
        if state == 0 {
            self.repr = Repr::Empty;
        } else if state == 1 {
            if let Repr::Chunked(mut c) = core::mem::take(&mut self.repr) {
                let mut entries = c.chunks.pop().unwrap().entries;
                if entries.capacity() > 16 && entries.len().saturating_mul(4) <= entries.capacity()
                {
                    entries.shrink_to(entries.len().max(4));
                }
                self.repr = Repr::Flat(entries);
            }
        }
    }

    pub fn entry(&mut self, key: u64) -> Entry<'_, R> {
        if self.contains_key(&key) {
            Entry::Occupied(OccupiedEntry { rows: self, key })
        } else {
            Entry::Vacant(VacantEntry { rows: self, key })
        }
    }

    #[inline]
    pub fn iter(&self) -> Iter<'_, R> {
        match &self.repr {
            Repr::Empty => Iter { chunks: &[], cur: [].iter(), len: 0 },
            Repr::Flat(v) => Iter { chunks: &[], cur: v.iter(), len: v.len() },
            Repr::Chunked(c) => {
                let (first, rest) = c.chunks.split_first().unwrap();
                Iter { chunks: rest, cur: first.entries.iter(), len: c.len }
            }
        }
    }

    #[inline]
    pub fn iter_mut(&mut self) -> IterMut<'_, R> {
        match &mut self.repr {
            Repr::Empty => IterMut { chunks: &mut [], cur: [].iter_mut(), len: 0 },
            Repr::Flat(v) => {
                let len = v.len();
                IterMut { chunks: &mut [], cur: v.iter_mut(), len }
            }
            Repr::Chunked(c) => {
                let len = c.len;
                let (first, rest) = c.chunks.split_first_mut().unwrap();
                IterMut { chunks: rest, cur: first.entries.iter_mut(), len }
            }
        }
    }

    #[inline]
    pub fn keys(&self) -> impl ExactSizeIterator<Item = &u64> {
        self.iter().map(|(key, _)| key)
    }

    #[inline]
    pub fn values(&self) -> impl ExactSizeIterator<Item = &(R, String)> {
        self.iter().map(|(_, value)| value)
    }

    #[inline]
    pub fn values_mut(&mut self) -> impl ExactSizeIterator<Item = &mut (R, String)> {
        self.iter_mut().map(|(_, value)| value)
    }

    #[inline]
    pub fn into_values(self) -> impl ExactSizeIterator<Item = (R, String)> {
        self.into_iter().map(|(_, value)| value)
    }
}

pub(crate) enum RowDiff<'a, R> {
    Removed(u64),
    Upsert(&'a (R, String)),
}

fn merge_slice_diff<R: PartialEq, E>(
    old: &[Pair<R>],
    new: &[Pair<R>],
    on_diff: &mut impl FnMut(RowDiff<'_, R>) -> Result<(), E>,
) -> Result<(), E> {
    let (mut oi, mut ni) = (0usize, 0usize);
    while oi < old.len() && ni < new.len() {
        let (ok, ref ov) = old[oi];
        let (nk, ref nv) = new[ni];
        if ok < nk {
            on_diff(RowDiff::Removed(ok))?;
            oi += 1;
        } else if nk < ok {
            on_diff(RowDiff::Upsert(nv))?;
            ni += 1;
        } else {
            if ov != nv {
                on_diff(RowDiff::Upsert(nv))?;
            }
            oi += 1;
            ni += 1;
        }
    }
    for &(ok, _) in &old[oi..] {
        on_diff(RowDiff::Removed(ok))?;
    }
    for (_, nv) in &new[ni..] {
        on_diff(RowDiff::Upsert(nv))?;
    }
    Ok(())
}

fn rebalance_chunk<R>(chunks: &mut Vec<Chunk<R>>, ci: usize) {
    if ci >= chunks.len() {
        return;
    }
    if chunks[ci].entries.len() <= MERGE_TRIGGER {
        if ci + 1 < chunks.len()
            && chunks[ci].entries.len() + chunks[ci + 1].entries.len() <= MERGE_LIMIT
        {
            let right = chunks.remove(ci + 1);
            chunks[ci].entries.extend(right.entries);
            chunks[ci].max_key = right.max_key;
            return;
        }
        if ci > 0 && chunks[ci - 1].entries.len() + chunks[ci].entries.len() <= MERGE_LIMIT {
            let cur = chunks.remove(ci);
            chunks[ci - 1].entries.extend(cur.entries);
            chunks[ci - 1].max_key = cur.max_key;
            return;
        }
    }
    let ch = &mut chunks[ci];
    if ch.entries.capacity() > 16 && ch.entries.len().saturating_mul(4) <= ch.entries.capacity() {
        ch.entries.shrink_to(ch.entries.len().max(8));
    }
}

pub enum Entry<'a, R> {
    Occupied(OccupiedEntry<'a, R>),
    Vacant(VacantEntry<'a, R>),
}

pub struct OccupiedEntry<'a, R> {
    rows: &'a mut Rows<R>,
    key: u64,
}

pub struct VacantEntry<'a, R> {
    rows: &'a mut Rows<R>,
    key: u64,
}

impl<'a, R> Entry<'a, R> {
    pub fn or_insert(self, default: (R, String)) -> &'a mut (R, String) {
        self.or_insert_with(|| default)
    }

    pub fn or_insert_with<F: FnOnce() -> (R, String)>(self, default: F) -> &'a mut (R, String) {
        match self {
            Self::Occupied(e) => e.rows.get_mut(&e.key).unwrap(),
            Self::Vacant(e) => {
                e.rows.insert(e.key, default());
                e.rows.get_mut(&e.key).unwrap()
            }
        }
    }
}

impl<'a, R: Default> Entry<'a, R> {
    pub fn or_default(self) -> &'a mut (R, String) {
        self.or_insert_with(Default::default)
    }
}

impl<R: Clone> Clone for Rows<R> {
    fn clone(&self) -> Self {
        #[cfg(test)]
        self.work.count(|work| work.record_copies += self.len());
        Self {
            repr: self.repr.clone(),
            #[cfg(test)]
            work: self.work.clone(),
        }
    }
}

impl<R: PartialEq> PartialEq for Rows<R> {
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        match (&self.repr, &other.repr) {
            (Repr::Empty, Repr::Empty) => true,
            (Repr::Flat(a), Repr::Flat(b)) => a == b,
            _ => self.iter().eq(other.iter()),
        }
    }
}

impl<R: Eq> Eq for Rows<R> {}

impl<R: fmt::Debug> fmt::Debug for Rows<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<R> Index<&u64> for Rows<R> {
    type Output = (R, String);

    fn index(&self, key: &u64) -> &Self::Output {
        self.get(key).expect("no entry found for key")
    }
}

impl<R> Extend<Pair<R>> for Rows<R> {
    fn extend<T: IntoIterator<Item = Pair<R>>>(&mut self, iter: T) {
        for (k, v) in iter {
            self.insert(k, v);
        }
    }
}

impl<R> FromIterator<Pair<R>> for Rows<R> {
    fn from_iter<T: IntoIterator<Item = Pair<R>>>(iter: T) -> Self {
        let mut rows = Self::new();
        rows.extend(iter);
        rows
    }
}

pub struct Iter<'a, R> {
    chunks: &'a [Chunk<R>],
    cur: core::slice::Iter<'a, Pair<R>>,
    len: usize,
}

impl<'a, R> Iterator for Iter<'a, R> {
    type Item = (&'a u64, &'a (R, String));

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((k, v)) = self.cur.next() {
                self.len -= 1;
                return Some((k, v));
            }
            let (first, rest) = self.chunks.split_first()?;
            self.chunks = rest;
            self.cur = first.entries.iter();
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<R> ExactSizeIterator for Iter<'_, R> {}

pub struct IterMut<'a, R> {
    chunks: &'a mut [Chunk<R>],
    cur: core::slice::IterMut<'a, Pair<R>>,
    len: usize,
}

impl<'a, R> Iterator for IterMut<'a, R> {
    type Item = (&'a u64, &'a mut (R, String));

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((k, v)) = self.cur.next() {
                self.len -= 1;
                return Some((k, v));
            }
            let chunks = core::mem::take(&mut self.chunks);
            let (first, rest) = chunks.split_first_mut()?;
            self.chunks = rest;
            self.cur = first.entries.iter_mut();
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<R> ExactSizeIterator for IterMut<'_, R> {}

pub struct IntoIter<R> {
    chunks: alloc::vec::IntoIter<Chunk<R>>,
    cur: alloc::vec::IntoIter<Pair<R>>,
    len: usize,
}

impl<R> Iterator for IntoIter<R> {
    type Item = Pair<R>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(pair) = self.cur.next() {
                self.len -= 1;
                return Some(pair);
            }
            self.cur = self.chunks.next()?.entries.into_iter();
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<R> ExactSizeIterator for IntoIter<R> {}

impl<R> IntoIterator for Rows<R> {
    type Item = Pair<R>;
    type IntoIter = IntoIter<R>;

    fn into_iter(self) -> Self::IntoIter {
        match self.repr {
            Repr::Empty => {
                IntoIter { chunks: Vec::new().into_iter(), cur: Vec::new().into_iter(), len: 0 }
            }
            Repr::Flat(v) => {
                let len = v.len();
                IntoIter { chunks: Vec::new().into_iter(), cur: v.into_iter(), len }
            }
            Repr::Chunked(c) => {
                IntoIter { chunks: c.chunks.into_iter(), cur: Vec::new().into_iter(), len: c.len }
            }
        }
    }
}

impl<'a, R> IntoIterator for &'a Rows<R> {
    type Item = (&'a u64, &'a (R, String));
    type IntoIter = Iter<'a, R>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, R> IntoIterator for &'a mut Rows<R> {
    type Item = (&'a u64, &'a mut (R, String));
    type IntoIter = IterMut<'a, R>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<R: Serialize> Serialize for Rows<R> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.iter())
    }
}

impl<'de, R: Deserialize<'de>> Deserialize<'de> for Rows<R> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RowsVisitor<R>(core::marker::PhantomData<R>);
        impl<'de, R: Deserialize<'de>> Visitor<'de> for RowsVisitor<R> {
            type Value = Rows<R>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map of side-table rows")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut rows = Rows::new();
                while let Some((k, v)) = map.next_entry()? {
                    rows.insert(k, v);
                }
                Ok(rows)
            }
        }
        deserializer.deserialize_map(RowsVisitor(core::marker::PhantomData))
    }
}
