//! Compact ordered storage for side-table rows keyed by `u64`.
//!
//! Each nonempty table starts with one sorted vector. Above 64 rows, binary search
//! first finds the chunk by its last key. A split or merge shifts chunk descriptors
//! in the outer vector but moves rows only in the affected chunks.
//!
//! Keep mutations out of the table visitors so the linker can fold identical code
//! for records with the same layout.
use crate::sides::{in_runs_cursor, GoneSet};
use alloc::{boxed::Box, string::String, sync::Arc, vec::Vec};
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
    entries: Arc<Vec<Pair<R>>>,
}

impl<R> Chunk<R> {
    #[inline]
    fn new(max_key: u64, entries: Vec<Pair<R>>) -> Self {
        Self { max_key, entries: Arc::new(entries) }
    }

    #[inline]
    fn entries_mut(&mut self) -> &mut Vec<Pair<R>>
    where
        R: Clone,
    {
        Arc::make_mut(&mut self.entries)
    }
}

fn shrink_entries<R>(v: &mut Vec<Pair<R>>) {
    if v.capacity() > 16 && v.len().saturating_mul(2) < v.capacity() {
        v.shrink_to(v.len().max(4));
    }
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
    pub fn get_mut(&mut self, key: &u64) -> Option<&mut (R, String)>
    where
        R: Clone,
    {
        let k = *key;
        match &mut self.repr {
            Repr::Empty => None,
            Repr::Flat(v) => v.binary_search_by_key(&k, |p| p.0).ok().map(|i| &mut v[i].1),
            Repr::Chunked(c) => {
                let ci = c.chunks.partition_point(|ch| ch.max_key < k);
                let ch = c.chunks.get_mut(ci)?;
                let i = ch.entries.binary_search_by_key(&k, |p| p.0).ok()?;
                Some(&mut ch.entries_mut()[i].1)
            }
        }
    }

    #[inline]
    pub fn contains_key(&self, key: &u64) -> bool {
        self.get(key).is_some()
    }

    #[inline(never)]
    pub fn insert(&mut self, key: u64, value: (R, String)) -> Option<(R, String)>
    where
        R: Clone,
    {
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
                chunks.push(Chunk::new(last, core::mem::take(v)));
                self.repr = Repr::Chunked(Box::new(Chunked { len: CHUNK_CAP, chunks }));
            }
            Repr::Chunked(_) => {}
        }
        let Repr::Chunked(c) = &mut self.repr else { unreachable!() };
        let tail = c.chunks.last_mut().unwrap();
        if key > tail.max_key {
            if tail.entries.len() < CHUNK_CAP {
                tail.entries_mut().push((key, value));
                tail.max_key = key;
            } else {
                let mut entries = Vec::with_capacity(4);
                entries.push((key, value));
                c.chunks.push(Chunk::new(key, entries));
            }
        } else {
            let ci = c.chunks.partition_point(|ch| ch.max_key < key);
            let ch = &mut c.chunks[ci];
            let at = match ch.entries.binary_search_by_key(&key, |p| p.0) {
                Ok(i) => return Some(core::mem::replace(&mut ch.entries_mut()[i].1, value)),
                Err(i) => i,
            };
            if ch.entries.len() < CHUNK_CAP {
                ch.entries_mut().insert(at, (key, value));
            } else {
                let max_key = ch.max_key;
                let entries = ch.entries_mut();
                let mut right = entries.split_off(CHUNK_CAP / 2);
                if at <= entries.len() {
                    entries.insert(at, (key, value));
                } else {
                    right.insert(at - entries.len(), (key, value));
                }
                let left_max = entries.last().unwrap().0;
                ch.max_key = left_max;
                c.chunks.insert(ci + 1, Chunk::new(max_key, right));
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

    pub fn pop_last(&mut self) -> Option<Pair<R>>
    where
        R: Clone,
    {
        let key = self.last_key()?;
        self.remove(&key).map(|value| (key, value))
    }

    fn replace_text(slot: &mut (R, String), row: R, text: &str) {
        slot.0 = row;
        slot.1.clear();
        slot.1.push_str(text);
        if text.is_empty()
            || (slot.1.capacity() > 256 && slot.1.capacity() > text.len().saturating_mul(4))
        {
            slot.1.shrink_to_fit();
        }
    }

    /// Update an existing row in place reusing its `String` capacity, or insert a new row.
    #[inline(never)]
    pub(crate) fn upsert_text(&mut self, key: u64, row: R, text: &str)
    where
        R: Clone,
    {
        let tail = self.last_key();
        if let Some(slot) = tail.filter(|last| key <= *last).and_then(|_| self.get_mut(&key)) {
            Self::replace_text(slot, row, text);
        } else {
            self.insert(key, (row, text.into()));
        }
    }

    /// Bulk-insert strictly ascending rows, reusing existing string buffers on key collision.
    #[inline(never)]
    pub(crate) fn extend_sorted_text<'a, I>(&mut self, iter: I)
    where
        R: Clone,
        I: ExactSizeIterator<Item = (u64, R, &'a str)>,
    {
        let mut incoming = iter.peekable();
        let total = incoming.len();
        let Some(&(first, _, _)) = incoming.peek() else { return };
        if self.last_key().is_none_or(|last| first > last) {
            self.append_sorted_iter(total, incoming.map(|(k, r, s)| (k, (r, s.into()))));
            return;
        }
        // Merging moves every held row. Keep sparse patches in their own chunks.
        if total < 16 || total < self.len() / 4 {
            for (k, r, s) in incoming {
                self.upsert_text(k, r, s);
            }
            return;
        }
        let old = Rows {
            repr: core::mem::take(&mut self.repr),
            #[cfg(test)]
            work: crate::apply_work::Counter::default(),
        };
        let mut chunks: Vec<Chunk<R>> = Vec::new();
        let mut cur: Vec<Pair<R>> = Vec::with_capacity(CHUNK_CAP);
        let mut count = 0usize;
        let mut push = |pair: Pair<R>| {
            if cur.len() == CHUNK_CAP {
                let max_key = cur.last().unwrap().0;
                chunks.push(Chunk::new(
                    max_key,
                    core::mem::replace(&mut cur, Vec::with_capacity(CHUNK_CAP)),
                ));
            }
            cur.push(pair);
            count += 1;
        };
        let mut held = old.into_iter().peekable();
        for (key, row, text) in incoming {
            while held.peek().is_some_and(|p| p.0 < key) {
                push(held.next().unwrap());
            }
            if let Some((_, mut slot)) = held.next_if(|p| p.0 == key) {
                Self::replace_text(&mut slot, row, text);
                push((key, slot));
            } else {
                push((key, (row, text.into())));
            }
        }
        held.for_each(push);
        shrink_entries(&mut cur);
        if chunks.is_empty() {
            self.repr = Repr::Flat(cur);
        } else {
            chunks.push(Chunk::new(cur.last().unwrap().0, cur));
            self.repr = Repr::Chunked(Box::new(Chunked { len: count, chunks }));
        }
    }

    fn append_sorted_iter<I>(&mut self, mut remaining: usize, mut iter: I)
    where
        R: Clone,
        I: Iterator<Item = Pair<R>>,
    {
        if self.is_empty() {
            if remaining <= CHUNK_CAP {
                self.repr = Repr::Flat(iter.collect());
                return;
            }
            let chunks = Vec::with_capacity(remaining.div_ceil(CHUNK_CAP));
            self.repr = Repr::Chunked(Box::new(Chunked { len: 0, chunks }));
        }
        if let Repr::Flat(v) = &mut self.repr {
            if v.len() + remaining <= CHUNK_CAP {
                v.reserve_exact(remaining);
                v.extend(iter);
                return;
            }
            let (old_len, last) = (v.len(), v.last().unwrap().0);
            let mut chunks = Vec::with_capacity(1 + remaining.div_ceil(CHUNK_CAP));
            chunks.push(Chunk::new(last, core::mem::take(v)));
            self.repr = Repr::Chunked(Box::new(Chunked { len: old_len, chunks }));
        }
        let Repr::Chunked(c) = &mut self.repr else { unreachable!() };
        if let Some(tail) = c.chunks.last_mut() {
            let take = remaining.min(CHUNK_CAP.saturating_sub(tail.entries.len()));
            if take > 0 {
                let entries = tail.entries_mut();
                entries.reserve_exact(take);
                for _ in 0..take {
                    entries.push(iter.next().unwrap());
                }
                tail.max_key = entries.last().unwrap().0;
                c.len += take;
                remaining -= take;
            }
        }
        c.chunks.reserve(remaining.div_ceil(CHUNK_CAP));
        while remaining > 0 {
            let take = remaining.min(CHUNK_CAP);
            let mut entries = Vec::with_capacity(take);
            for _ in 0..take {
                entries.push(iter.next().unwrap());
            }
            let max_key = entries.last().unwrap().0;
            c.chunks.push(Chunk::new(max_key, entries));
            c.len += take;
            remaining -= take;
        }
    }

    fn chunk_count(&self) -> usize {
        match &self.repr {
            Repr::Empty => 0,
            Repr::Flat(_) => 1,
            Repr::Chunked(c) => c.chunks.len(),
        }
    }

    fn chunk(&self, index: usize) -> &[Pair<R>] {
        match &self.repr {
            Repr::Empty => unreachable!(),
            Repr::Flat(v) => v,
            Repr::Chunked(c) => &c.chunks[index].entries,
        }
    }

    /// Skip shared chunks unless a replacement generation needs their rows again.
    /// Dispatch the emitter separately so tables with the same layout and
    /// equality operation can share the merge loop.
    #[inline(never)]
    pub(crate) fn diff_chunks<E>(
        old: &Self,
        new: &Self,
        wiped: &[(u32, u32)],
        count_utf8: bool,
        on_diff: &mut dyn FnMut(RowDiff<'_, R>) -> Result<(), E>,
    ) -> Result<(), E>
    where
        R: PartialEq,
    {
        let (oc_len, nc_len) = (old.chunk_count(), new.chunk_count());
        let utf8_len = |s: &[Pair<R>]| -> usize {
            if count_utf8 {
                s.iter().map(|(_, (_, t))| t.len()).sum()
            } else {
                0
            }
        };
        let (mut wi, mut oi_c, mut oi_e, mut ni_c, mut ni_e) = (0, 0, 0, 0, 0);

        while oi_c < oc_len && ni_c < nc_len {
            let (os, ns) = (old.chunk(oi_c), new.chunk(ni_c));
            if oi_e == 0 && ni_e == 0 {
                let (of, ol) = (os[0].0, os[os.len() - 1].0);
                let (nf, nl) = (ns[0].0, ns[ns.len() - 1].0);
                let min_k = of.min(nf);
                while wi < wiped.len() && u64::from(wiped[wi].1) < min_k {
                    wi += 1;
                }
                if ol < nf {
                    if !(wi < wiped.len()
                        && u64::from(wiped[wi].0) <= of
                        && ol <= u64::from(wiped[wi].1))
                    {
                        emit_old_slice_removals(os, wiped, &mut wi, on_diff)?;
                    }
                    oi_c += 1;
                    continue;
                }
                if nl < of {
                    let mut end = ni_c + 1;
                    let (mut rows, mut bytes) = (ns.len(), utf8_len(ns));
                    while end < nc_len {
                        let s = new.chunk(end);
                        if s[s.len() - 1].0 < of {
                            rows += s.len();
                            bytes += utf8_len(s);
                            end += 1;
                        } else {
                            break;
                        }
                    }
                    on_diff(RowDiff::Reserve(rows, bytes))?;
                    for ci in ni_c..end {
                        for (_, nv) in new.chunk(ci) {
                            on_diff(RowDiff::Upsert(nv))?;
                        }
                    }
                    ni_c = end;
                    continue;
                }
                if core::ptr::eq(os, ns) && !(wi < wiped.len() && u64::from(wiped[wi].0) <= ol) {
                    oi_c += 1;
                    ni_c += 1;
                    continue;
                }
            }
            while oi_e < os.len() && ni_e < ns.len() {
                let (ok, ov) = (os[oi_e].0, &os[oi_e].1);
                let (nk, nv) = (ns[ni_e].0, &ns[ni_e].1);
                if ok < nk {
                    if !in_runs_cursor(wiped, &mut wi, ok) {
                        on_diff(RowDiff::Removed(ok))?;
                    }
                    oi_e += 1;
                } else if nk < ok {
                    on_diff(RowDiff::Upsert(nv))?;
                    ni_e += 1;
                } else {
                    if in_runs_cursor(wiped, &mut wi, nk) || ov != nv {
                        on_diff(RowDiff::Upsert(nv))?;
                    }
                    oi_e += 1;
                    ni_e += 1;
                }
            }
            if oi_e == os.len() {
                oi_c += 1;
                oi_e = 0;
            }
            if ni_e == ns.len() {
                ni_c += 1;
                ni_e = 0;
            }
        }
        if oi_c < oc_len {
            if oi_e > 0 {
                emit_old_slice_removals(&old.chunk(oi_c)[oi_e..], wiped, &mut wi, on_diff)?;
                oi_c += 1;
            }
            for ci in oi_c..oc_len {
                let os = old.chunk(ci);
                let (of, ol) = (os[0].0, os[os.len() - 1].0);
                while wi < wiped.len() && u64::from(wiped[wi].1) < of {
                    wi += 1;
                }
                if !(wi < wiped.len()
                    && u64::from(wiped[wi].0) <= of
                    && ol <= u64::from(wiped[wi].1))
                {
                    emit_old_slice_removals(os, wiped, &mut wi, on_diff)?;
                }
            }
        }
        if ni_c < nc_len {
            let tail0 = &new.chunk(ni_c)[ni_e..];
            let (mut rows, mut bytes) = (tail0.len(), utf8_len(tail0));
            for ci in (ni_c + 1)..nc_len {
                let s = new.chunk(ci);
                rows += s.len();
                bytes += utf8_len(s);
            }
            on_diff(RowDiff::Reserve(rows, bytes))?;
            for (_, nv) in tail0 {
                on_diff(RowDiff::Upsert(nv))?;
            }
            for ci in (ni_c + 1)..nc_len {
                for (_, nv) in new.chunk(ci) {
                    on_diff(RowDiff::Upsert(nv))?;
                }
            }
        }
        Ok(())
    }

    #[inline(never)]
    pub fn remove(&mut self, key: &u64) -> Option<(R, String)>
    where
        R: Clone,
    {
        let k = *key;
        match &mut self.repr {
            Repr::Empty => None,
            Repr::Flat(v) => {
                let i = v.binary_search_by_key(&k, |p| p.0).ok()?;
                let (_, val) = v.remove(i);
                if v.is_empty() {
                    self.repr = Repr::Empty;
                } else {
                    shrink_entries(v);
                }
                Some(val)
            }
            Repr::Chunked(c) => {
                let ci = c.chunks.partition_point(|ch| ch.max_key < k);
                let ch = c.chunks.get_mut(ci)?;
                let i = ch.entries.binary_search_by_key(&k, |p| p.0).ok()?;
                let (_, val) = ch.entries_mut().remove(i);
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
    pub(crate) fn remove_range(&mut self, first: u64, last: u64)
    where
        R: Clone,
    {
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
                    } else {
                        shrink_entries(v);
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
                        let entries = ch.entries_mut();
                        entries.drain(lo..hi);
                        if entries.is_empty() {
                            c.chunks.remove(start_ci);
                        } else {
                            ch.max_key = entries.last().unwrap().0;
                            rebalance_chunk(&mut c.chunks, start_ci);
                        }
                    }
                } else {
                    // Trim start boundary chunk if it keeps a prefix below `first`.
                    let first_ch = &mut c.chunks[start_ci];
                    let lo = first_ch.entries.partition_point(|p| p.0 < first);
                    if lo > 0 {
                        removed += first_ch.entries.len() - lo;
                        let entries = first_ch.entries_mut();
                        entries.truncate(lo);
                        first_ch.max_key = entries.last().unwrap().0;
                        drop_start = start_ci + 1;
                    }
                    // Trim end boundary chunk if it keeps a suffix above `last`.
                    let last_ci = end_ci - 1;
                    let last_ch = &mut c.chunks[last_ci];
                    let hi = last_ch.entries.partition_point(|p| p.0 <= last);
                    if hi < last_ch.entries.len() {
                        removed += hi;
                        last_ch.entries_mut().drain(..hi);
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

    /// Drop fully covered chunks and filter only the boundaries of each run.
    #[inline(never)]
    pub(crate) fn remove_runs(&mut self, gone: &GoneSet)
    where
        R: Clone,
    {
        let runs = gone.runs();
        if runs.is_empty() {
            return;
        }
        if runs.len() == 1 {
            self.remove_range(u64::from(runs[0].0), u64::from(runs[0].1));
            return;
        }
        // Distant keys can span the entire table. Probe them individually
        // when that visits fewer chunks than a scan.
        if gone.len() < self.chunk_count() {
            for &id in gone.iter() {
                self.remove(&u64::from(id));
            }
            return;
        }
        #[cfg(test)]
        let work = self.work.clone();
        let first_all = u64::from(runs[0].0);
        let last_all = u64::from(runs[runs.len() - 1].1);
        match &mut self.repr {
            Repr::Empty => {}
            Repr::Flat(v) => {
                if v[v.len() - 1].0 < first_all || v[0].0 > last_all {
                    return;
                }
                let mut ri = 0usize;
                #[cfg(test)]
                work.count(|w| w.retirement_searches += v.len());
                v.retain(|(k, _)| !in_runs_cursor(runs, &mut ri, *k));
                if v.is_empty() {
                    self.repr = Repr::Empty;
                } else {
                    shrink_entries(v);
                }
            }
            Repr::Chunked(c) => {
                if c.chunks[c.chunks.len() - 1].max_key < first_all
                    || c.chunks[0].entries[0].0 > last_all
                {
                    return;
                }
                let start_ci = c.chunks.partition_point(|ch| ch.max_key < first_all);
                let mut removed = 0usize;
                let mut ri = 0usize;
                let mut write = start_ci;
                let len = c.chunks.len();
                let mut read = start_ci;
                while read < len {
                    let ch_first = c.chunks[read].entries[0].0;
                    let ch_last = c.chunks[read].max_key;
                    while ri < runs.len() && u64::from(runs[ri].1) < ch_first {
                        ri += 1;
                    }
                    if ri >= runs.len() {
                        break;
                    }
                    if ch_last < u64::from(runs[ri].0) {
                        if write != read {
                            c.chunks.swap(write, read);
                        }
                        write += 1;
                        read += 1;
                        continue;
                    }
                    if u64::from(runs[ri].0) <= ch_first && ch_last <= u64::from(runs[ri].1) {
                        removed += c.chunks[read].entries.len();
                        read += 1;
                        continue;
                    }
                    let ch = &mut c.chunks[read];
                    let before = ch.entries.len();
                    let entries = ch.entries_mut();
                    #[cfg(test)]
                    work.count(|w| w.retirement_searches += before);
                    entries.retain(|(k, _)| !in_runs_cursor(runs, &mut ri, *k));
                    removed += before - entries.len();
                    if let Some(last) = entries.last() {
                        let last_key = last.0;
                        shrink_entries(entries);
                        ch.max_key = last_key;
                        if write != read {
                            c.chunks.swap(write, read);
                        }
                        write += 1;
                    }
                    read += 1;
                }
                if write < read {
                    c.chunks.drain(write..read);
                }
                if removed == 0 {
                    return;
                }
                c.len -= removed;
                compact_chunks(&mut c.chunks);
                self.normalize_chunked();
            }
        }
    }

    #[inline(never)]
    pub fn retain<F>(&mut self, mut f: F)
    where
        R: Clone,
        F: FnMut(&u64, &mut (R, String)) -> bool,
    {
        match &mut self.repr {
            Repr::Empty => {}
            Repr::Flat(v) => {
                v.retain_mut(|(k, val)| f(k, val));
                if v.is_empty() {
                    self.repr = Repr::Empty;
                } else {
                    shrink_entries(v);
                }
            }
            Repr::Chunked(c) => {
                let mut new_len = 0usize;
                c.chunks.retain_mut(|ch| {
                    let entries = ch.entries_mut();
                    entries.retain_mut(|(k, val)| f(k, val));
                    if let Some(last) = entries.last() {
                        let last_key = last.0;
                        shrink_entries(entries);
                        new_len += entries.len();
                        ch.max_key = last_key;
                        true
                    } else {
                        false
                    }
                });
                c.len = new_len;
                compact_chunks(&mut c.chunks);
                self.normalize_chunked();
            }
        }
    }

    fn normalize_chunked(&mut self)
    where
        R: Clone,
    {
        let Repr::Chunked(c) = &mut self.repr else { return };
        if c.len == 0 {
            self.clear();
        } else if c.len <= CHUNK_CAP {
            let mut entries = if c.chunks.len() == 1 {
                Arc::unwrap_or_clone(c.chunks.pop().unwrap().entries)
            } else {
                let mut flat = Vec::with_capacity(c.len);
                for ch in c.chunks.drain(..) {
                    match Arc::try_unwrap(ch.entries) {
                        Ok(v) => flat.extend(v),
                        Err(arc) => flat.extend(arc.iter().cloned()),
                    }
                }
                flat
            };
            shrink_entries(&mut entries);
            self.repr = Repr::Flat(entries);
        } else if c.chunks.capacity() > 8 && c.chunks.len() * 2 < c.chunks.capacity() {
            c.chunks.shrink_to(c.chunks.len().max(4));
        }
    }

    pub fn entry(&mut self, key: u64) -> Entry<'_, R>
    where
        R: Clone,
    {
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
    pub fn iter_mut(&mut self) -> IterMut<'_, R>
    where
        R: Clone,
    {
        match &mut self.repr {
            Repr::Empty => IterMut { chunks: &mut [], cur: [].iter_mut(), len: 0 },
            Repr::Flat(v) => {
                let len = v.len();
                IterMut { chunks: &mut [], cur: v.iter_mut(), len }
            }
            Repr::Chunked(c) => {
                let len = c.len;
                let (first, rest) = c.chunks.split_first_mut().unwrap();
                IterMut { chunks: rest, cur: first.entries_mut().iter_mut(), len }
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
    pub fn values_mut(&mut self) -> impl ExactSizeIterator<Item = &mut (R, String)>
    where
        R: Clone,
    {
        self.iter_mut().map(|(_, value)| value)
    }

    #[inline]
    pub fn into_values(self) -> impl ExactSizeIterator<Item = (R, String)>
    where
        R: Clone,
    {
        self.into_iter().map(|(_, value)| value)
    }
}

pub(crate) enum RowDiff<'a, R> {
    Reserve(usize, usize),
    Removed(u64),
    Upsert(&'a (R, String)),
}

fn emit_old_slice_removals<R, E>(
    old: &[Pair<R>],
    runs: &[(u32, u32)],
    wi: &mut usize,
    on_diff: &mut dyn FnMut(RowDiff<'_, R>) -> Result<(), E>,
) -> Result<(), E> {
    if runs.is_empty() {
        for &(ok, _) in old {
            on_diff(RowDiff::Removed(ok))?;
        }
        return Ok(());
    }
    for &(ok, _) in old {
        if !in_runs_cursor(runs, wi, ok) {
            on_diff(RowDiff::Removed(ok))?;
        }
    }
    Ok(())
}

fn compact_chunks<R: Clone>(chunks: &mut Vec<Chunk<R>>) {
    chunks.dedup_by(|right, left| {
        if left.entries.len() + right.entries.len() > MERGE_LIMIT {
            return false;
        }
        let dst = left.entries_mut();
        match Arc::get_mut(&mut right.entries) {
            Some(src) => dst.append(src),
            None => dst.extend(right.entries.iter().cloned()),
        }
        left.max_key = right.max_key;
        true
    });
}

fn rebalance_chunk<R: Clone>(chunks: &mut Vec<Chunk<R>>, ci: usize) {
    if ci >= chunks.len() {
        return;
    }
    if chunks[ci].entries.len() <= MERGE_TRIGGER {
        if ci + 1 < chunks.len()
            && chunks[ci].entries.len() + chunks[ci + 1].entries.len() <= MERGE_LIMIT
        {
            let right = chunks.remove(ci + 1);
            let dst = chunks[ci].entries_mut();
            match Arc::try_unwrap(right.entries) {
                Ok(v) => dst.extend(v),
                Err(arc) => dst.extend(arc.iter().cloned()),
            }
            chunks[ci].max_key = right.max_key;
            return;
        }
        if ci > 0 && chunks[ci - 1].entries.len() + chunks[ci].entries.len() <= MERGE_LIMIT {
            let cur = chunks.remove(ci);
            let dst = chunks[ci - 1].entries_mut();
            match Arc::try_unwrap(cur.entries) {
                Ok(v) => dst.extend(v),
                Err(arc) => dst.extend(arc.iter().cloned()),
            }
            chunks[ci - 1].max_key = cur.max_key;
            return;
        }
    }
    if let Some(entries) = Arc::get_mut(&mut chunks[ci].entries) {
        shrink_entries(entries);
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

impl<'a, R: Clone> Entry<'a, R> {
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

impl<'a, R: Clone + Default> Entry<'a, R> {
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
            (Repr::Chunked(a), Repr::Chunked(b))
                if a.chunks.len() == b.chunks.len()
                    && a.chunks.iter().zip(&b.chunks).all(|(ca, cb)| {
                        ca.max_key == cb.max_key && ca.entries.len() == cb.entries.len()
                    }) =>
            {
                a.chunks.iter().zip(&b.chunks).all(|(ca, cb)| {
                    Arc::ptr_eq(&ca.entries, &cb.entries) || *ca.entries == *cb.entries
                })
            }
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

impl<R: Clone> Extend<Pair<R>> for Rows<R> {
    fn extend<T: IntoIterator<Item = Pair<R>>>(&mut self, iter: T) {
        for (k, v) in iter {
            self.insert(k, v);
        }
    }
}

impl<R: Clone> FromIterator<Pair<R>> for Rows<R> {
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

impl<'a, R: Clone> Iterator for IterMut<'a, R> {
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
            self.cur = first.entries_mut().iter_mut();
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<R: Clone> ExactSizeIterator for IterMut<'_, R> {}

pub struct IntoIter<R> {
    chunks: alloc::vec::IntoIter<Chunk<R>>,
    cur: alloc::vec::IntoIter<Pair<R>>,
    len: usize,
}

impl<R: Clone> Iterator for IntoIter<R> {
    type Item = Pair<R>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(pair) = self.cur.next() {
                self.len -= 1;
                return Some(pair);
            }
            let ch = self.chunks.next()?;
            let vec = Arc::unwrap_or_clone(ch.entries);
            self.cur = vec.into_iter();
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<R: Clone> ExactSizeIterator for IntoIter<R> {}

impl<R: Clone> IntoIterator for Rows<R> {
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

impl<'a, R: Clone> IntoIterator for &'a mut Rows<R> {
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

impl<'de, R: Clone + Deserialize<'de>> Deserialize<'de> for Rows<R> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RowsVisitor<R>(core::marker::PhantomData<R>);
        impl<'de, R: Clone + Deserialize<'de>> Visitor<'de> for RowsVisitor<R> {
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
