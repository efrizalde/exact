#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
#[cfg(exact_core_no_std)]
use alloc::collections::BTreeMap as HashMap;
use alloc::rc::Rc;
use core::ops::Range;
#[cfg(not(exact_core_no_std))]
use std::collections::HashMap;

#[cfg(test)]
pub(crate) mod work {
    include!("work.rs");
}
#[cfg(test)]
use work::{Entries, Positions};
#[cfg(not(test))]
type Positions = HashMap<Rc<str>, usize>;
#[cfg(not(test))]
type Entries<T> = Vec<T>;

/// A logical read of one ordered key, including a candidate examined during anchor recovery.
#[inline]
fn read_key(key: &Rc<str>) -> &Rc<str> {
    #[cfg(test)]
    work::count(1);
    key
}

fn same_order(old: &[Rc<str>], next: &[Rc<str>]) -> bool {
    old.len() == next.len() && old.iter().map(read_key).eq(next.iter())
}

/// A row remeasured within this of the height it already has keeps that
/// height: a translated row reads float32 ulps off (58 as 57.99997), and a
/// revision bumped by that would refuse the drop a gap was certified for
/// (LLP 1094 D7; list.js `MEASURE_NOISE`).
pub(crate) const MEASURE_NOISE: f64 = 0.01;

#[derive(Debug, Clone, PartialEq, Eq)]
/// The rejected key, measurement or geometry change.
pub enum IndexError {
    /// The row size is negative or nonfinite.
    InvalidHeight,
    /// The viewport or offset is invalid.
    InvalidGeometry,
    /// Two rows have the same canonical key.
    DuplicateKey(String),
    /// The measured key has left the collection.
    UnknownKey(String),
    /// The accumulated extent exceeds finite geometry.
    ExtentOverflow,
    /// The collection cannot reserve the requested positions.
    CapacityOverflow,
    /// A measurement generation cannot advance.
    GenerationExhausted,
}

impl core::fmt::Display for IndexError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidHeight => f.write_str("row height must be finite and nonnegative"),
            Self::InvalidGeometry => f.write_str("scroll geometry must be finite and nonnegative"),
            Self::DuplicateKey(key) => write!(f, "duplicate collection key: {key}"),
            Self::UnknownKey(key) => write!(f, "unknown collection key: {key}"),
            Self::ExtentOverflow => f.write_str("collection height exceeds finite geometry"),
            Self::CapacityOverflow => f.write_str("collection index capacity overflow"),
            Self::GenerationExhausted => f.write_str("collection measurement generation exhausted"),
        }
    }
}

impl core::error::Error for IndexError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// The layout epoch and row generation a measured size answers.
pub struct MeasurementToken {
    epoch: u64,
    generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct RowHeight {
    height: f64,
    generation: u64,
    measured_epoch: Option<u64>,
}

/// A position before an edit. The caller knows which old rows survive.
#[derive(Debug, Clone)]
pub struct Anchor {
    row: Option<usize>,
    prefix: f64,
    within: f64,
    follows_end: bool,
    /// How far past the end the port was (a rubber band under a finger or a
    /// fling): kept past the end, an end it follows included, so a
    /// correction does not pull the band back.
    beyond: f64,
    /// The offset it was taken at, unclamped: with no row to anchor, the
    /// port is kept there, past the end too (a rubber band on a list shorter
    /// than its port).
    raw: f64,
}

/// Incremental prepends and appends kept outside the base snapshot, with a wrapping
/// position offset so prepending shifts every stored key index in O(1).
#[derive(Debug, Clone, Default, PartialEq)]
struct Ends {
    prefix_order: Vec<Rc<str>>,
    prefix_rows: Vec<RowHeight>,
    suffix_order: Vec<Rc<str>>,
    suffix_rows: Vec<RowHeight>,
    origin: usize,
}

impl Ends {
    fn is_empty(&self) -> bool {
        self.prefix_order.is_empty() && self.suffix_order.is_empty() && self.origin == 0
    }
}

#[derive(Debug, Clone, PartialEq)]
/// The visible rows and the segments the host must mount.
pub struct Window {
    pub(crate) offset: f64,
    /// Endpoint bounds, possibly containing zero-height gaps; realize `segments`.
    pub visible: Range<usize>,
    /// The contiguous geometric band before pins and zero-height omissions.
    pub overscan: Range<usize>,
    /// Sorted, nonempty, disjoint positive-height runs plus at most two pins.
    /// Interior zero-height rows are excluded unless explicitly pinned.
    pub segments: Vec<Range<usize>>,
}

#[derive(Debug, Clone)]
/// Keyed prefix sums of estimated and measured extents for one collection.
pub struct SizeIndex {
    order: Rc<[Rc<str>]>,
    positions: Positions,
    rows: Entries<RowHeight>,
    ends: Ends,
    tree: SumTree,
    estimate: f64,
    epoch: u64,
    next_generation: u64,
    /// The list's main-axis padding after its last row (@ref LLP 1010
    /// §6.9): the scroll range runs this far past the rows' end.
    trailing: f64,
    /// And before its first row: the range starts this far before the
    /// rows' start, so a short list's end can be there.
    leading: f64,
    /// A row list's `gap`, which each row's height counts after it: the
    /// rows end that much before their heights' sum (`sizing.rs`).
    gap: f64,
    /// What the turn that armed it changed ([`SizeIndex::arm`]).
    journal: Option<Box<Journal>>,
    #[cfg(test)]
    rebuilds: usize,
}

/// How far short of a fractional end a port at its end may report, in CSS
/// pixels or points: a browser's scroll range is whole pixels, rounded from a
/// fractional extent in Chrome (a 210.72 px extent in a 140 px port scrolls to
/// 71) and floored in WebKit (it stops at 70); native geometry rounds through
/// f32 and device pixels. A port less than this from the end is at it, on
/// every host, whatever the extent; a reader a whole pixel up is not.
pub(crate) const END_SLACK: f64 = 1.0;

impl SizeIndex {
    pub(crate) fn follows_end(anchor: &Anchor) -> bool {
        anchor.follows_end
    }

    /// Whether the anchor holds a row's position rather than an end or a raw offset.
    pub(crate) fn keyed(anchor: &Anchor) -> bool {
        anchor.row.is_some() && !anchor.follows_end
    }

    /// Zero estimates are legal, but cannot bootstrap a visible row by geometry.
    /// Choose a positive estimate for unmeasured content; measured zeroes are fine.
    pub fn new(estimated_height: f64) -> Result<Self, IndexError> {
        let estimate = valid_height(estimated_height)?;
        Ok(Self {
            order: Rc::from([]),
            positions: Default::default(),
            rows: Vec::new().into(),
            ends: Ends::default(),
            tree: SumTree::new(&[])?,
            estimate,
            epoch: 1,
            next_generation: 0,
            trailing: 0.0,
            leading: 0.0,
            gap: 0.0,
            journal: None,
            #[cfg(test)]
            rebuilds: 0,
        })
    }

    /// [`Self::replace_keys_indexed`] of keys checked unique here.
    #[allow(
        dead_code,
        reason = "the incremental core includes this file and calls it; the runner's own callers are tests"
    )]
    pub fn replace_keys(
        &mut self,
        keys: Vec<Rc<str>>,
        anchor: Option<&mut Anchor>,
    ) -> Result<(), IndexError> {
        if self.same_order_keys(&keys) {
            return Ok(());
        }
        #[cfg(not(exact_core_no_std))]
        let mut positions = HashMap::with_capacity(keys.len());
        #[cfg(exact_core_no_std)]
        let mut positions = HashMap::new();
        for (i, key) in keys.iter().enumerate() {
            if positions.insert(key.clone(), i).is_some() {
                return Err(IndexError::DuplicateKey(key.to_string()));
            }
        }
        if let Some(anchor) = anchor {
            self.retarget_anchor(anchor, |old| {
                (old..self.len())
                    .chain((0..old).rev())
                    .find(|&i| self.key(i).is_some_and(|key| positions.contains_key(key)))
            });
        }
        self.replace_keys_indexed(keys, positions)
    }

    fn same_order_keys(&self, next: &[Rc<str>]) -> bool {
        if self.ends.is_empty() {
            return same_order(&self.order, next);
        }
        self.len() == next.len()
            && (0..self.len()).all(|i| self.shared_key(i).is_some_and(|k| *k == next[i]))
    }

    fn row(&self, i: usize) -> &RowHeight {
        let p = self.ends.prefix_rows.len();
        if i < p {
            &self.ends.prefix_rows[p - 1 - i]
        } else if i < p + self.rows.len() {
            &self.rows[i - p]
        } else {
            &self.ends.suffix_rows[i - p - self.rows.len()]
        }
    }

    fn row_mut(&mut self, i: usize) -> &mut RowHeight {
        let p = self.ends.prefix_rows.len();
        if i < p {
            &mut self.ends.prefix_rows[p - 1 - i]
        } else if i < p + self.rows.len() {
            &mut self.rows[i - p]
        } else {
            &mut self.ends.suffix_rows[i - p - self.rows.len()]
        }
    }

    fn get_row(&self, i: usize) -> Option<&RowHeight> {
        let p = self.ends.prefix_rows.len();
        if i < p {
            Some(&self.ends.prefix_rows[p - 1 - i])
        } else if i < p + self.rows.len() {
            self.rows.get(i - p)
        } else {
            self.ends.suffix_rows.get(i - p - self.rows.len())
        }
    }

    fn flatten_ends(&mut self) {
        if self.ends.is_empty() {
            return;
        }
        let len = self.len();
        let mut order = Vec::with_capacity(len);
        order.extend(self.ends.prefix_order.iter().rev().cloned());
        order.extend(self.order.iter().cloned());
        order.extend(self.ends.suffix_order.iter().cloned());
        let mut rows = Vec::with_capacity(len);
        rows.extend(self.ends.prefix_rows.iter().rev().copied());
        rows.extend_from_slice(&self.rows);
        rows.extend_from_slice(&self.ends.suffix_rows);
        let origin = self.ends.origin;
        for pos in self.positions.values_mut() {
            *pos = pos.wrapping_sub(origin);
        }
        self.order = Rc::from(order);
        self.rows = rows.into();
        self.ends = Ends::default();
    }

    /// Append one unique key without rebuilding membership.
    pub fn push_back(&mut self, key: Rc<str>) -> Result<(), IndexError> {
        self.push(key, false)
    }

    /// Prepend one unique key without renumbering.
    pub fn push_front(&mut self, key: Rc<str>) -> Result<(), IndexError> {
        self.push(key, true)
    }

    fn push(&mut self, key: Rc<str>, front: bool) -> Result<(), IndexError> {
        if self.positions.contains_key(&*key) {
            return Err(IndexError::DuplicateKey(key.to_string()));
        }
        let generation = next_generation(self.next_generation)?;
        let row = RowHeight {
            height: self.estimate,
            generation,
            measured_epoch: None,
        };
        self.tree.push(row, front, self.journal.as_deref_mut())?;
        let undo = if front {
            self.ends.origin = self.ends.origin.wrapping_sub(1);
            self.positions.insert(key.clone(), self.ends.origin);
            self.ends.prefix_order.push(key);
            self.ends.prefix_rows.push(row);
            Undo::PushFront
        } else {
            let stored = self.len().wrapping_add(self.ends.origin);
            self.positions.insert(key.clone(), stored);
            self.ends.suffix_order.push(key);
            self.ends.suffix_rows.push(row);
            Undo::PushBack
        };
        self.next_generation = generation;
        if let Some(journal) = &mut self.journal {
            journal.undo.push(undo);
        }
        Ok(())
    }

    /// Remove the last appended key in O(log N) when held in the suffix buffer.
    #[allow(
        dead_code,
        reason = "the incremental core includes this file and calls it"
    )]
    pub fn pop_back(&mut self) -> Result<bool, IndexError> {
        let Some(key) = self.ends.suffix_order.pop() else {
            return Ok(false);
        };
        let row = self.ends.suffix_rows.pop().expect("suffix row");
        self.positions.remove(&key);
        self.tree.pop_back();
        if let Some(journal) = &mut self.journal {
            journal.undo.push(Undo::PopBack(key, row));
        }
        Ok(true)
    }

    /// Remove the first prepended key in O(log N) when held in the prefix buffer.
    #[allow(
        dead_code,
        reason = "the incremental core includes this file and calls it"
    )]
    pub fn pop_front(&mut self) -> Result<bool, IndexError> {
        let Some(key) = self.ends.prefix_order.pop() else {
            return Ok(false);
        };
        let row = self.ends.prefix_rows.pop().expect("prefix row");
        self.positions.remove(&key);
        self.ends.origin = self.ends.origin.wrapping_add(1);
        self.tree.pop_front();
        if let Some(journal) = &mut self.journal {
            journal.undo.push(Undo::PopFront(key, row));
        }
        Ok(true)
    }

    /// Transactional membership rebuild from keys the caller already holds
    /// unique, with each one's position (`positions[keys[i]] == i`).
    /// Surviving keys retain heights and tokens; same-key content changes
    /// must separately call `invalidate_row`/`invalidate_all`. Deleted and
    /// later reinserted keys always receive new measurement generations.
    pub(crate) fn replace_keys_indexed(
        &mut self,
        keys: Vec<Rc<str>>,
        positions: HashMap<Rc<str>, usize>,
    ) -> Result<(), IndexError> {
        debug_assert_eq!(positions.len(), keys.len());
        if self.same_order_keys(&keys) {
            return Ok(());
        }
        let mut rows = Vec::with_capacity(keys.len());
        let mut generation = self.next_generation;
        let fresh = self.positions.is_empty();
        let origin = self.ends.origin;
        #[cfg(test)]
        work::count(keys.len());
        for key in keys.iter() {
            let row = if let Some(&stored) = self.positions.get(key).filter(|_| !fresh) {
                *self.row(stored.wrapping_sub(origin))
            } else {
                generation = next_generation(generation)?;
                RowHeight {
                    height: self.estimate,
                    generation,
                    measured_epoch: None,
                }
            };
            rows.push(row);
        }
        let tree = SumTree::new(&rows)?;
        // The rebuilt buffers already exist. Keep the old buffers until the turn commits.
        let old = (
            core::mem::replace(&mut self.order, Rc::from(keys)),
            core::mem::replace(&mut self.positions, positions.into()),
            core::mem::replace(&mut self.rows, rows.into()),
            core::mem::replace(&mut self.tree, tree),
            core::mem::take(&mut self.ends),
        );
        if let Some(journal) = &mut self.journal {
            journal.undo.push(Undo::Membership(Box::new(old)));
        }
        self.next_generation = generation;
        #[cfg(test)]
        {
            self.rebuilds += 1;
        }
        Ok(())
    }

    /// `replace_keys` of the order that keeps rows `..start` and `end..` and
    /// puts `middle` between them, with the same result. Each middle key
    /// comes with the old position it moves from when the caller knows it
    /// (the key at that position, inside `start..end`); the others are
    /// looked up. It moves the kept rows and renumbers positions in one pass
    /// (O(N) copies, no key comparisons), and compares, looks up and
    /// allocates keys only for the looked-up ones: a live insert costs its
    /// own key.
    pub(crate) fn splice_keys(
        &mut self,
        start: usize,
        end: usize,
        middle: Vec<(Rc<str>, Option<usize>)>,
    ) -> Result<(), IndexError> {
        assert!(start <= end && end <= self.len(), "splice inside the order");
        self.note_whole();
        self.flatten_ends();
        // Per old middle position, its new position if its key survives.
        let mut moved: Vec<Option<usize>> = vec![None; end - start];
        let mut fresh = alloc::collections::BTreeSet::new();
        // Middle keys new to the index, which `positions` must gain.
        let mut added = Vec::new();
        let mut generation = self.next_generation;
        let mut rows = Vec::with_capacity(self.len() - (end - start) + middle.len());
        rows.extend_from_slice(&self.rows[..start]);
        for (i, (key, from)) in middle.iter().enumerate() {
            let old = match *from {
                Some(old) => {
                    assert!(
                        (start..end).contains(&old)
                            && (Rc::ptr_eq(&self.order[old], key) || self.order[old] == *key),
                        "a moved key is the key at its old position"
                    );
                    Some(old)
                }
                None => {
                    if !fresh.insert(&**key) {
                        return Err(IndexError::DuplicateKey(key.to_string()));
                    }
                    match self.positions.get(&**key) {
                        Some(&old) if (start..end).contains(&old) => Some(old),
                        Some(_) => return Err(IndexError::DuplicateKey(key.to_string())),
                        None => None,
                    }
                }
            };
            rows.push(match old {
                Some(old) => {
                    if moved[old - start].replace(start + i).is_some() {
                        return Err(IndexError::DuplicateKey(key.to_string()));
                    }
                    self.rows[old]
                }
                None => {
                    added.push(i);
                    generation = next_generation(generation)?;
                    RowHeight {
                        height: self.estimate,
                        generation,
                        measured_epoch: None,
                    }
                }
            });
        }
        rows.extend_from_slice(&self.rows[end..]);
        self.tree.replace(&rows, &self.rows)?;
        let after = start + middle.len();
        self.positions.retain(|_, position| {
            if *position >= end {
                *position = *position - end + after;
            } else if *position >= start {
                match moved[*position - start] {
                    Some(new) => *position = new,
                    None => return false,
                }
            }
            true
        });
        for i in added {
            self.positions.insert(middle[i].0.clone(), start + i);
        }
        let mut order = Vec::with_capacity(rows.len());
        #[cfg(test)]
        work::count(start + self.len() - end);
        order.extend_from_slice(&self.order[..start]);
        order.extend(middle.into_iter().map(|(key, _)| key));
        order.extend_from_slice(&self.order[end..]);
        self.order = Rc::from(order);
        self.rows = rows.into();
        self.next_generation = generation;
        Ok(())
    }

    /// Everything a membership change decides, for comparing two paths.
    #[cfg(test)]
    pub(crate) fn fingerprint(&self) -> String {
        let keys: Vec<_> = (0..self.len())
            .map(|i| self.shared_key(i).unwrap().clone())
            .collect();
        let rows: Vec<_> = (0..self.len()).map(|i| *self.row(i)).collect();
        let origin = self.ends.origin;
        format!(
            "{:?} {:?} {:?} {} {} {:?} {:?}",
            keys,
            self.positions
                .iter()
                .map(|(k, &v)| (k, v.wrapping_sub(origin)))
                .collect::<std::collections::BTreeMap<_, _>>(),
            rows,
            self.next_generation,
            self.epoch,
            self.tree.sums,
            self.tree.measured
        )
    }

    /// Number of logical rows, including unmounted rows.
    pub fn len(&self) -> usize {
        self.ends.prefix_rows.len() + self.rows.len() + self.ends.suffix_rows.len()
    }

    /// The key at a logical position.
    pub fn key(&self, index: usize) -> Option<&str> {
        self.shared_key(index).map(|key| &**key)
    }

    /// The key at `index`, shared.
    pub(crate) fn shared_key(&self, index: usize) -> Option<&Rc<str>> {
        let p = self.ends.prefix_order.len();
        if index < p {
            Some(read_key(&self.ends.prefix_order[p - 1 - index]))
        } else if index < p + self.order.len() {
            self.order.get(index - p).map(read_key)
        } else {
            self.ends
                .suffix_order
                .get(index - p - self.order.len())
                .map(read_key)
        }
    }

    /// The current logical position of a surviving key.
    pub fn position(&self, key: &str) -> Option<usize> {
        #[cfg(test)]
        work::count(1);
        self.positions
            .get(key)
            .map(|&p| p.wrapping_sub(self.ends.origin))
    }

    /// The measured or provisional extent at this position.
    pub fn height(&self, index: usize) -> Option<f64> {
        self.get_row(index).map(|row| row.height)
    }

    /// Height of rows `[0, end)`, including `end == len()`; O(log N).
    pub fn prefix(&self, end: usize) -> Option<f64> {
        (end <= self.len()).then(|| self.tree.prefix(end))
    }

    /// Where the rows end: their heights' sum, less the gap the last one
    /// counts after it.
    pub fn total_height(&self) -> f64 {
        if self.len() == 0 {
            return self.tree.total();
        }
        (self.tree.total() - self.gap).max(0.0)
    }

    /// The gap each row's height counts after it.
    pub(crate) fn item_gap(&self) -> f64 {
        self.gap
    }

    /// A new estimate (`estimate`, the gap after a row included) and gap:
    /// the rows at `kept` (sorted positions) keep their sizes and
    /// measurements, moved by the change of gap, but for one of no extent
    /// (not displayed, so no gap around it), which stays at none; every
    /// other row takes the estimate, unmeasured. O(N).
    pub(crate) fn resize(
        &mut self,
        estimate: f64,
        gap: f64,
        kept: &[usize],
    ) -> Result<(), IndexError> {
        let estimate = valid_height(estimate)?;
        let gap = valid_height(gap)?;
        self.note_whole();
        self.flatten_ends();
        let mut rows = self.rows.clone();
        for (i, row) in rows.iter_mut().enumerate() {
            if kept.binary_search(&i).is_ok() {
                if row.height > 0.0 {
                    row.height = (row.height - self.gap + gap).max(gap);
                }
            } else {
                row.height = estimate;
                row.measured_epoch = None;
            }
        }
        self.tree = SumTree::new(&rows)?;
        self.rows = rows.into();
        self.estimate = estimate;
        self.gap = gap;
        Ok(())
    }

    /// Sufficient bound only: caller bounds every candidate leaf and padding by H.
    /// With B >= 1 power-of-two leaves, monotone nonnegative addition bounds
    /// each subtree by its leaf count * H: doubling that bound is exact in f64.
    /// The root is <= B*H, and either padded addition order is <= 4*B*H
    /// (two more exact doublings). Dividing f32::MAX by 4*B is exact too.
    /// Retained/denoised leaves are <= the current root; revived zeros use the
    /// estimate. No approximate accumulation or changed-leaf overlay is needed.
    pub(crate) fn padded_extent_definitely_fits(&self, max_value: f64) -> bool {
        max_value >= 0.0 && max_value <= (f32::MAX as f64) / (4.0 * self.tree.base as f64)
    }

    /// Predict changed leaves with the sum tree's exact addition grouping.
    /// The overlay stays empty/allocation-free until a height actually changes.
    pub(crate) fn preview_heights(&self) -> HeightPreview<'_> {
        HeightPreview {
            tree: &self.tree,
            sums: None,
        }
    }

    /// The rows and the padding after them: past every offset a port takes.
    pub(crate) fn scroll_extent(&self) -> f64 {
        self.total_height() + self.trailing
    }

    /// The padding after the last row, as the list's layout resolved it.
    pub(crate) fn set_trailing(&mut self, trailing: f64) {
        self.trailing = if trailing.is_finite() {
            trailing.max(0.0)
        } else {
            0.0
        };
    }

    pub(crate) fn trailing(&self) -> f64 {
        self.trailing
    }

    /// The padding before the first row, as the list's style resolved it.
    pub(crate) fn set_leading(&mut self, leading: f64) {
        self.leading = if leading.is_finite() {
            leading.max(0.0)
        } else {
            0.0
        };
    }

    pub(crate) fn leading(&self) -> f64 {
        self.leading
    }

    /// First row whose bottom is strictly after `offset`; zero-height prefixes
    /// are skipped in O(log N). At/past total height there is no containing row.
    pub(crate) fn row_at(&self, offset: f64) -> Result<Option<usize>, IndexError> {
        valid_geometry(offset)?;
        Ok(self.tree.find(offset, false))
    }

    pub(crate) fn measurement_token(&self, key: &str) -> Option<MeasurementToken> {
        self.position(key).map(|i| MeasurementToken {
            epoch: self.epoch,
            generation: self.row(i).generation,
        })
    }

    /// [`SizeIndex::measurement_token`] by position.
    pub fn measurement_token_at(&self, index: usize) -> Option<MeasurementToken> {
        self.get_row(index).map(|row| MeasurementToken {
            epoch: self.epoch,
            generation: row.generation,
        })
    }

    pub(crate) fn is_measured(&self, key: &str) -> bool {
        self.position(key)
            .is_some_and(|i| self.row(i).measured_epoch == Some(self.epoch))
    }

    /// [`SizeIndex::is_measured`] by position (keys are unique), without a
    /// key lookup.
    pub fn is_measured_at(&self, index: usize) -> bool {
        self.get_row(index)
            .is_some_and(|row| row.measured_epoch == Some(self.epoch))
    }

    /// Current measurements for a nonempty geometric band, in O(log N).
    pub fn range_measured(&self, range: Range<usize>) -> bool {
        !range.is_empty() && self.tree.min_epoch(range) >= self.epoch
    }

    /// O(1) invalidation for width/typography/global content changes. No row scan
    /// or height reset: existing heights remain estimates until measured again.
    pub fn invalidate_all(&mut self) -> Result<(), IndexError> {
        self.epoch = next_generation(self.epoch)?;
        Ok(())
    }

    /// O(log N) keyed invalidation for changed content or remounted row roots.
    pub fn invalidate_row(&mut self, key: &str) -> Result<MeasurementToken, IndexError> {
        let i = self
            .position(key)
            .ok_or_else(|| IndexError::UnknownKey(key.to_owned()))?;
        let generation = next_generation(self.next_generation)?;
        self.next_generation = generation;
        self.note_row(i);
        let row = self.row_mut(i);
        row.generation = generation;
        row.measured_epoch = None;
        self.tree.set_epoch(i, 0);
        Ok(MeasurementToken {
            epoch: self.epoch,
            generation,
        })
    }

    /// Add `delta` over the rows in `range` whose heights are estimates, in
    /// equal parts, none below zero: a restored position's items above it
    /// (LLP 1070 §4.2) keep the start they had. O(k log N).
    pub(crate) fn spread_estimates(
        &mut self,
        range: Range<usize>,
        delta: f64,
    ) -> Result<(), IndexError> {
        if !delta.is_finite() || delta.abs() < 0.01 {
            return Ok(());
        }
        let range = range.start.min(self.len())..range.end.min(self.len());
        let open: Vec<usize> = range
            .filter(|&i| self.row(i).measured_epoch != Some(self.epoch))
            .collect();
        if open.is_empty() {
            return Ok(());
        }
        let part = delta / open.len() as f64;
        for i in open {
            let height = (self.row(i).height + part).max(0.0);
            self.note_row(i);
            self.tree.set(i, height)?;
            self.row_mut(i).height = height;
        }
        Ok(())
    }

    /// Returns false for stale, deleted, or mismatched rows. Errors never mutate
    /// metadata; NaN/infinite/negative heights are rejected even for stale reports.
    /// Whether a remeasure at `size` is noise on row `index`'s measured
    /// height: within [`MEASURE_NOISE`] and on the same side of zero (a
    /// zero-height row is skipped by windows and revived by invalidation).
    pub(crate) fn noise_at(&self, index: usize, size: f64) -> bool {
        self.is_measured_at(index)
            && self
                .height(index)
                .is_some_and(|h| (h == 0.0) == (size == 0.0) && (h - size).abs() <= MEASURE_NOISE)
    }
    /// The height a remeasure at `size` leaves row `index`: its measured
    /// height where the remeasure is noise, else `size`.
    pub(crate) fn denoised(&self, index: usize, size: f64) -> f64 {
        if self.noise_at(index, size) {
            self.height(index).unwrap_or(size)
        } else {
            size
        }
    }
    pub(crate) fn set_measured_height(
        &mut self,
        key: &str,
        token: MeasurementToken,
        height: f64,
    ) -> Result<bool, IndexError> {
        match self.position(key) {
            Some(i) => self.set_measured_height_at(i, token, height),
            None => valid_height(height).map(|_| false),
        }
    }

    /// [`SizeIndex::set_measured_height`] by position (keys are unique).
    pub fn set_measured_height_at(
        &mut self,
        i: usize,
        token: MeasurementToken,
        height: f64,
    ) -> Result<bool, IndexError> {
        let height = valid_height(height)?;
        if self.measurement_token_at(i) != Some(token) {
            return Ok(false);
        }
        let previous = self.row(i);
        let same = previous.height.to_bits() == height.to_bits();
        if same && previous.measured_epoch == Some(self.epoch) {
            return Ok(true);
        }
        self.note_row(i);
        if !same {
            self.tree.set(i, height)?;
        }
        let epoch = self.epoch;
        let row = self.row_mut(i);
        row.height = height;
        row.measured_epoch = Some(epoch);
        self.tree.set_epoch(i, epoch);
        Ok(true)
    }

    /// Geometry is nonnegative and finite. Clamp overscroll to the logical extent;
    /// a zero-height scrollport has no window (explicit pins can remain mounted).
    /// Missing pin keys are ignored; the array makes the two-pin budget explicit.
    pub fn window(
        &self,
        offset: f64,
        viewport: f64,
        pins: [Option<&str>; 2],
    ) -> Result<Window, IndexError> {
        self.window_led(offset, viewport, [viewport, viewport], pins)
    }
    /// [`SizeIndex::window`] with its overscan `lead` before and after the
    /// viewport given, rather than one viewport each side.
    pub fn window_led(
        &self,
        offset: f64,
        viewport: f64,
        lead: [f64; 2],
        pins: [Option<&str>; 2],
    ) -> Result<Window, IndexError> {
        let offset = self.clamp_offset(offset, viewport)?;
        let end = (offset + viewport).min(self.total_height());
        let visible = self.band(offset, end);
        let overscan = self.band(
            (offset - lead[0]).max(0.0),
            (end + lead[1]).min(self.total_height()),
        );
        let mut segments = self.tree.positive_ranges(&overscan);
        for key in pins.into_iter().flatten() {
            if let Some(i) = self.position(key) {
                segments.push(i..i + 1);
            }
        }
        segments.sort_unstable_by_key(|range| range.start);
        segments.dedup_by(|next, last| {
            if next.start > last.end {
                return false;
            }
            last.end = last.end.max(next.end);
            true
        });
        Ok(Window {
            offset,
            visible,
            overscan,
            segments,
        })
    }

    /// The keys in order, shared: what an update replaces is still readable.
    pub(crate) fn order(&self) -> Rc<[Rc<str>]> {
        if self.ends.is_empty() {
            return Rc::clone(&self.order);
        }
        let mut all = Vec::with_capacity(self.len());
        all.extend(self.ends.prefix_order.iter().rev().cloned());
        all.extend(self.order.iter().cloned());
        all.extend(self.ends.suffix_order.iter().cloned());
        Rc::from(all)
    }

    /// O(log N), no key copy. `follow_end` opts into following only if the clamped
    /// offset is at the end of a nonzero scrollport within host rounding tolerance.
    /// Otherwise preserve the first visible key's top relative to the scrollport
    /// (even if it shrinks), unless the offset is at the start: there, as CSS
    /// scroll anchoring selects no anchor at a zero offset (Chrome's
    /// `ScrollAnchor`), the list stays at its start and rows inserted above
    /// show (mail F8: a mail list's newest message, a row Undo puts back).
    pub fn capture_anchor(
        &self,
        raw: f64,
        viewport: f64,
        follow_end: bool,
    ) -> Result<Anchor, IndexError> {
        let offset = self.clamp_offset(raw, viewport)?;
        // The end is judged where the port is, padding before the rows
        // included: a short list's end is in it (LLP 1010 §6.9).
        let max = self.max_offset(viewport);
        let at = raw.min(max).max(-self.leading);
        let follows_end = follow_end && viewport > 0.0 && max - at < END_SLACK;
        // An end it follows wins: a short transcript is at both edges.
        let row = if offset <= 0.0 && !follows_end {
            None
        } else {
            self.tree.find(offset, false)
        };
        let prefix = row.map_or(0., |i| self.tree.prefix(i));
        Ok(Anchor {
            row,
            prefix,
            within: (offset - prefix).max(0.),
            follows_end,
            beyond: (raw - max).max(0.0),
            raw,
        })
    }

    /// Preserve the replacement key's own screen coordinate while the old extents are available.
    pub(crate) fn retarget_anchor(
        &self,
        anchor: &mut Anchor,
        survivor: impl FnOnce(usize) -> Option<usize>,
    ) {
        let Some(old) = anchor.row.filter(|_| !anchor.follows_end) else {
            return;
        };
        if let Some(next) = survivor(old).filter(|&next| next != old) {
            let prefix = self.tree.prefix(next);
            anchor.within += anchor.prefix - prefix;
            anchor.prefix = prefix;
            anchor.row = Some(next);
        }
    }

    /// Return the restored offset and the movement of its surviving row.
    /// Clamping the port and following the end do not move a reading row.
    pub fn restore_anchor(
        &self,
        anchor: &Anchor,
        viewport: f64,
        resolve: impl FnOnce(usize) -> Option<usize>,
    ) -> Result<(f64, f64), IndexError> {
        valid_geometry(viewport)?;
        let max = self.max_offset(viewport);
        if anchor.follows_end {
            return Ok((max + anchor.beyond, 0.));
        }
        let Some(old) = anchor.row else {
            if anchor.beyond > 0.0 {
                return Ok((anchor.raw, 0.));
            }
            return Ok((self.clamp_offset(anchor.raw, viewport)?, 0.));
        };
        let Some(row) = resolve(old) else {
            return Ok((self.clamp_offset(anchor.raw, viewport)?, 0.));
        };
        let prefix = self.tree.prefix(row);
        let offset = (prefix + anchor.within).max(-self.leading).min(max) + anchor.beyond;
        Ok((offset, prefix - anchor.prefix))
    }

    pub(crate) fn band(&self, start: f64, end: f64) -> Range<usize> {
        let first = self.tree.find(start, false).unwrap_or(self.len());
        if start >= end {
            return first..first;
        }
        let last = self.tree.find(end, true).map_or(self.len(), |i| i + 1);
        first..last
    }

    /// The farthest a port of `viewport` scrolls: the rows and the padding
    /// after them, less the port (offsets count from the first row's start).
    /// A list shorter than that ends in the padding before its first row,
    /// down to `scrollTop` 0 (LLP 1010 §6.9).
    pub(crate) fn max_offset(&self, viewport: f64) -> f64 {
        (self.total_height() + self.trailing - viewport).max(-self.leading)
    }

    /// A port in the padding before the first row (a negative offset, LLP
    /// 1010 §6.9) is at the rows' start.
    fn clamp_offset(&self, offset: f64, viewport: f64) -> Result<f64, IndexError> {
        if !offset.is_finite() {
            return Err(IndexError::InvalidGeometry);
        }
        valid_geometry(viewport)?;
        Ok(offset.min(self.max_offset(viewport)).max(0.0))
    }
}

fn next_generation(generation: u64) -> Result<u64, IndexError> {
    generation
        .checked_add(1)
        .ok_or(IndexError::GenerationExhausted)
}

fn valid_height(value: f64) -> Result<f64, IndexError> {
    if value.is_finite() && value >= 0.0 {
        Ok(value.max(0.0))
    } else {
        Err(IndexError::InvalidHeight)
    }
}

fn valid_geometry(value: f64) -> Result<(), IndexError> {
    if value.is_finite() && value >= 0.0 {
        Ok(())
    } else {
        Err(IndexError::InvalidGeometry)
    }
}

/// A sum tree avoids subtractive Fenwick updates leaving negative residue after
/// many measurements. Only O(log N) ancestors are recomputed from their children.
/// A turn's changes to an index, oldest first, after its scalars as armed.
#[derive(Debug, Clone)]
struct Journal {
    scalars: (f64, u64, u64, f64, f64, f64),
    #[cfg(test)]
    rebuilds: usize,
    undo: Vec<Undo>,
}

/// A row as it was, an end push/pop, or the whole index before an edit of every row.
#[derive(Debug, Clone)]
#[allow(
    dead_code,
    reason = "the incremental core constructs Push*/Pop* variants"
)]
enum Undo {
    Row(usize, RowHeight),
    PushBack,
    PushFront,
    PopBack(Rc<str>, RowHeight),
    PopFront(Rc<str>, RowHeight),
    Tree(Box<SumTree>),
    Whole(Box<SizeIndex>),
    Membership(Box<(Rc<[Rc<str>]>, Positions, Entries<RowHeight>, SumTree, Ends)>),
}

impl SizeIndex {
    /// Record what a turn changes from now on: rows by delta, a change of
    /// every row as the whole index. Armed again, it keeps its first record.
    pub fn arm(&mut self) {
        if self.journal.is_none() {
            let s = self;
            let scalars = (
                s.estimate,
                s.epoch,
                s.next_generation,
                s.trailing,
                s.leading,
                s.gap,
            );
            s.journal = Some(Box::new(Journal {
                scalars,
                #[cfg(test)]
                rebuilds: s.rebuilds,
                undo: Vec::new(),
            }));
        }
    }

    /// The turn stood: nothing more is recorded.
    pub fn disarm(&mut self) {
        self.journal = None;
    }

    /// The turn was refused: the index as it was armed.
    pub fn rollback(&mut self) {
        let Some(journal) = self.journal.take() else {
            return;
        };
        for undo in journal.undo.into_iter().rev() {
            match undo {
                Undo::Row(i, row) => {
                    self.tree
                        .set(i, row.height)
                        .expect("a recorded height fits");
                    self.tree.set_epoch(i, row.measured_epoch.unwrap_or(0));
                    *self.row_mut(i) = row;
                }
                Undo::PushBack => {
                    let key = self.ends.suffix_order.pop().expect("pushed back key");
                    self.ends.suffix_rows.pop();
                    self.positions.remove(&key);
                    self.tree.pop_back();
                }
                Undo::PushFront => {
                    let key = self.ends.prefix_order.pop().expect("pushed front key");
                    self.ends.prefix_rows.pop();
                    self.positions.remove(&key);
                    self.ends.origin = self.ends.origin.wrapping_add(1);
                    self.tree.pop_front();
                }
                Undo::PopBack(key, row) => {
                    self.tree.push(row, false, None).expect("restored row fits");
                    let stored = self.len().wrapping_add(self.ends.origin);
                    self.positions.insert(key.clone(), stored);
                    self.ends.suffix_order.push(key);
                    self.ends.suffix_rows.push(row);
                }
                Undo::PopFront(key, row) => {
                    self.tree.push(row, true, None).expect("restored row fits");
                    let origin = self.ends.origin.wrapping_sub(1);
                    self.ends.origin = origin;
                    self.positions.insert(key.clone(), origin);
                    self.ends.prefix_order.push(key);
                    self.ends.prefix_rows.push(row);
                }
                Undo::Tree(tree) => self.tree = *tree,
                Undo::Whole(whole) => *self = *whole,
                Undo::Membership(old) => {
                    (self.order, self.positions, self.rows, self.tree, self.ends) = *old
                }
            }
        }
        let s = self;
        (
            s.estimate,
            s.epoch,
            s.next_generation,
            s.trailing,
            s.leading,
            s.gap,
        ) = journal.scalars;
        #[cfg(test)]
        {
            s.rebuilds = journal.rebuilds;
        }
    }

    fn note_row(&mut self, i: usize) {
        let row = *self.row(i);
        if let Some(journal) = &mut self.journal {
            journal.undo.push(Undo::Row(i, row));
        }
    }

    fn note_whole(&mut self) {
        if let Some(mut journal) = self.journal.take() {
            journal.undo.push(Undo::Whole(Box::new(self.clone())));
            self.journal = Some(journal);
        }
    }
}

include!("sum_tree.rs");

#[test]
fn growing_either_end_keeps_the_membership_in_place() {
    let mut index = SizeIndex::new(44.).unwrap();
    let key = Rc::from("old");
    index.replace_keys(vec![Rc::clone(&key)], None).unwrap();
    let before = index.fingerprint();
    let owners = Rc::strong_count(&key);
    for push in [SizeIndex::push_back, SizeIndex::push_front] {
        index.arm();
        push(&mut index, Rc::from("new")).unwrap();
        assert_eq!(Rc::strong_count(&key), owners);
        index.rollback();
        assert_eq!(index.fingerprint(), before);
    }
}
