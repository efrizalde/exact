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

#[derive(Debug, Clone, PartialEq, Eq)]
/// The rejected key, measurement or geometry change.
pub enum IndexError {
    /// The row size is negative or nonfinite.
    InvalidHeight,
    /// The viewport or offset is invalid.
    InvalidGeometry,
    /// Two rows have the same canonical key.
    DuplicateKey,
    /// The measured key has left the collection.
    UnknownKey,
    /// The accumulated extent exceeds finite geometry.
    ExtentOverflow,
    /// The collection cannot reserve the requested positions.
    CapacityOverflow,
    /// A measurement generation cannot advance.
    GenerationExhausted,
}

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

impl RowHeight {
    fn estimated(height: f64, generation: &mut u64) -> Result<Self, IndexError> {
        *generation = next_generation(*generation)?;
        Ok(Self {
            height,
            generation: *generation,
            measured_epoch: None,
        })
    }
}

/// A position before an edit. The caller knows which old rows survive.
#[derive(Debug, Clone)]
pub struct Anchor {
    row: Option<usize>,
    prefix: f64,
    within: f64,
    pub(crate) follows_end: bool,
    /// How far past the end the port was (a rubber band under a finger or a
    /// fling): kept past the end, an end it follows included, so a
    /// correction does not pull the band back.
    beyond: f64,
    /// The offset it was taken at, unclamped: with no row to anchor, the
    /// port is kept there, past the end too (a rubber band on a list shorter
    /// than its port).
    raw: f64,
}

#[derive(Debug)]
struct Row {
    key: Rc<str>,
    size: RowHeight,
}

/// The middle stays in place across end edits. The prefix grows in reverse order.
/// Stored positions are relative to a wrapping origin so prepends never renumber keys.
#[derive(Debug)]
struct Membership {
    prefix: Entries<Row>,
    rows: Entries<Row>,
    suffix: Entries<Row>,
    positions: Positions,
    origin: usize,
}

impl Membership {
    fn new(rows: Vec<Row>, positions: Positions) -> Self {
        Self {
            prefix: Vec::new().into(),
            rows: rows.into(),
            suffix: Vec::new().into(),
            positions,
            origin: 0,
        }
    }

    fn get(&self, i: usize) -> Option<&Row> {
        let p = self.prefix.len();
        if i < p {
            self.prefix.get(p - 1 - i)
        } else if i < p + self.rows.len() {
            self.rows.get(i - p)
        } else {
            self.suffix.get(i - p - self.rows.len())
        }
    }

    fn size_mut(&mut self, i: usize) -> &mut RowHeight {
        let p = self.prefix.len();
        if i < p {
            &mut self.prefix[p - 1 - i].size
        } else if i < p + self.rows.len() {
            &mut self.rows[i - p].size
        } else {
            &mut self.suffix[i - p - self.rows.len()].size
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
/// The visible rows and the segments the host must mount.
pub struct Window {
    /// The contiguous geometric band before pins and zero-height omissions.
    pub overscan: Range<usize>,
    /// Sorted, nonempty, disjoint positive-height runs plus at most two pins.
    /// Interior zero-height rows are excluded unless explicitly pinned.
    pub segments: Vec<Range<usize>>,
}

#[derive(Debug)]
/// Keyed prefix sums of estimated and measured extents for one collection.
pub struct SizeIndex {
    members: Membership,
    tree: SumTree,
    estimate: f64,
    epoch: u64,
    next_generation: u64,
    /// Main-axis padding before and after the rows (LLP 1010 §6.9).
    padding: [f64; 2],
    /// What the turn that armed it changed ([`SizeIndex::arm`]).
    journal: Option<Box<Journal>>,
}

/// How far short of a fractional end a port at its end may report, in CSS
/// pixels or points: a browser's scroll range is whole pixels, rounded from a
/// fractional extent in Chrome (a 210.72 px extent in a 140 px port scrolls to
/// 71) and floored in WebKit (it stops at 70); native geometry rounds through
/// f32 and device pixels. A port less than this from the end is at it, on
/// every host, whatever the extent; a reader a whole pixel up is not.
pub(crate) const END_SLACK: f64 = 1.0;

impl SizeIndex {
    /// Zero estimates are legal, but cannot bootstrap a visible row by geometry.
    /// Choose a positive estimate for unmeasured content; measured zeroes are fine.
    pub fn new(estimated_height: f64) -> Result<Self, IndexError> {
        let estimate = valid_height(estimated_height)?;
        Ok(Self {
            members: Membership::new(Vec::new(), Default::default()),
            tree: SumTree::new(&[])?,
            estimate,
            epoch: 1,
            next_generation: 0,
            padding: [0.; 2],
            journal: None,
        })
    }

    /// Rebuild membership, retaining heights and measurement tokens for surviving keys.
    /// A deleted key gets a fresh generation if it returns.
    pub fn replace_keys(
        &mut self,
        keys: Vec<Rc<str>>,
        anchor: Option<&mut Anchor>,
    ) -> Result<(), IndexError> {
        if self.len() == keys.len()
            && keys
                .iter()
                .enumerate()
                .all(|(i, key)| self.key(i) == Some(key.as_ref()))
        {
            return Ok(());
        }
        #[cfg(not(exact_core_no_std))]
        let mut positions = HashMap::with_capacity(keys.len());
        #[cfg(exact_core_no_std)]
        let mut positions = HashMap::new();
        for (i, key) in keys.iter().enumerate() {
            if positions.insert(key.clone(), i).is_some() {
                return Err(IndexError::DuplicateKey);
            }
        }
        if let Some(anchor) = anchor {
            self.retarget_anchor(anchor, |old| {
                (old..self.len())
                    .chain((0..old).rev())
                    .find(|&i| self.key(i).is_some_and(|key| positions.contains_key(key)))
            });
        }
        let mut rows = Vec::with_capacity(keys.len());
        let mut generation = self.next_generation;
        #[cfg(test)]
        work::count(keys.len());
        for key in keys {
            let size = match self.position(&key) {
                Some(i) => self.members.get(i).unwrap().size,
                None => RowHeight::estimated(self.estimate, &mut generation)?,
            };
            rows.push(Row { key, size });
        }
        let tree = SumTree::new(&rows)?;
        let members = Membership::new(rows, positions.into());
        let old = core::mem::replace(&mut self.members, members);
        let old_tree = core::mem::replace(&mut self.tree, tree);
        if let Some(journal) = &mut self.journal {
            journal
                .undo
                .push(Undo::Membership(Box::new((old, old_tree))));
        }
        self.next_generation = generation;
        Ok(())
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
        if self.members.positions.contains_key(&*key) {
            return Err(IndexError::DuplicateKey);
        }
        let mut generation = self.next_generation;
        let size = RowHeight::estimated(self.estimate, &mut generation)?;
        self.insert(Row { key, size }, front)?;
        self.next_generation = generation;
        Ok(())
    }

    fn insert(&mut self, row: Row, front: bool) -> Result<(), IndexError> {
        let len = self.len();
        self.tree
            .push(row.size, front, self.journal.as_deref_mut())?;
        let m = &mut self.members;
        if front {
            m.origin = m.origin.wrapping_sub(1);
            m.positions.insert(row.key.clone(), m.origin);
            m.prefix.push(row);
        } else {
            m.positions
                .insert(row.key.clone(), m.origin.wrapping_add(len));
            m.suffix.push(row);
        }
        if let Some(journal) = &mut self.journal {
            journal.undo.push(Undo::Push(front));
        }
        Ok(())
    }

    /// Only a previously pushed row can be trimmed without a membership rebuild.
    pub fn pop(&mut self, front: bool) {
        let m = &mut self.members;
        let end = if front { &mut m.prefix } else { &mut m.suffix };
        let Some(row) = end.pop() else {
            return;
        };
        if front {
            m.origin = m.origin.wrapping_add(1);
        }
        m.positions.remove(&row.key);
        self.tree.pop(front);
        if let Some(journal) = &mut self.journal {
            journal.undo.push(Undo::Pop(front, row));
        }
    }

    /// Everything a membership change decides, for comparing two paths.
    #[cfg(test)]
    pub(crate) fn fingerprint(&self) -> String {
        let rows: Vec<_> = (0..self.len())
            .map(|i| self.members.get(i).unwrap())
            .collect();
        let positions: std::collections::BTreeMap<_, _> = self
            .members
            .positions
            .iter()
            .map(|(k, &v)| (k, v.wrapping_sub(self.members.origin)))
            .collect();
        format!(
            "{rows:?} {positions:?} {} {} {:?} {:?}",
            self.next_generation, self.epoch, self.tree.sums, self.tree.measured
        )
    }

    /// Number of logical rows, including unmounted rows.
    pub fn len(&self) -> usize {
        self.tree.len
    }

    pub fn key(&self, index: usize) -> Option<&str> {
        Some(&self.members.get(index)?.key)
    }

    /// The current logical position of a surviving key.
    pub fn position(&self, key: &str) -> Option<usize> {
        #[cfg(test)]
        work::count(1);
        self.members
            .positions
            .get(key)
            .map(|&p| p.wrapping_sub(self.members.origin))
    }

    /// The measured or provisional extent at this position.
    pub fn height(&self, index: usize) -> Option<f64> {
        self.members.get(index).map(|row| row.size.height)
    }

    /// Height of rows `[0, end)`, including `end == len()`; O(log N).
    pub fn prefix(&self, end: usize) -> Option<f64> {
        (end <= self.len()).then(|| self.tree.prefix(end))
    }

    pub fn total_height(&self) -> f64 {
        self.tree.total()
    }

    /// The rows and the padding after them: past every offset a port takes.
    pub(crate) fn scroll_extent(&self) -> f64 {
        self.total_height() + self.trailing()
    }

    pub(crate) fn set_padding(&mut self, leading: f64, trailing: f64) {
        self.padding = [leading, trailing].map(|v| valid_height(v).unwrap_or(0.));
    }

    pub(crate) fn leading(&self) -> f64 {
        self.padding[0]
    }

    pub(crate) fn trailing(&self) -> f64 {
        self.padding[1]
    }

    /// First row whose bottom is strictly after `offset`; zero-height prefixes
    /// are skipped in O(log N). At/past total height there is no containing row.
    pub(crate) fn row_at(&self, offset: f64) -> Result<Option<usize>, IndexError> {
        valid_geometry(offset)?;
        Ok(self.tree.find(offset, false))
    }

    pub fn measurement_token_at(&self, index: usize) -> Option<MeasurementToken> {
        self.members.get(index).map(|row| MeasurementToken {
            epoch: self.epoch,
            generation: row.size.generation,
        })
    }

    #[cfg(test)]
    pub fn is_measured_at(&self, index: usize) -> bool {
        self.members
            .get(index)
            .is_some_and(|row| row.size.measured_epoch == Some(self.epoch))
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
        let i = self.position(key).ok_or(IndexError::UnknownKey)?;
        let generation = next_generation(self.next_generation)?;
        self.next_generation = generation;
        self.note_row(i);
        let row = self.members.size_mut(i);
        row.generation = generation;
        row.measured_epoch = None;
        self.tree.set_epoch(i, 0);
        Ok(MeasurementToken {
            epoch: self.epoch,
            generation,
        })
    }

    /// Validate the height even for a stale token. A stale report changes nothing.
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
        let previous = self.members.get(i).unwrap().size;
        let same = previous.height.to_bits() == height.to_bits();
        if same && previous.measured_epoch == Some(self.epoch) {
            return Ok(true);
        }
        self.note_row(i);
        if !same {
            self.tree.set(i, height)?;
        }
        let epoch = self.epoch;
        let row = self.members.size_mut(i);
        row.height = height;
        row.measured_epoch = Some(epoch);
        self.tree.set_epoch(i, epoch);
        Ok(true)
    }

    #[cfg(test)]
    pub fn window(
        &self,
        offset: f64,
        viewport: f64,
        pins: [Option<&str>; 2],
    ) -> Result<Window, IndexError> {
        self.window_led(offset, viewport, [viewport, viewport], pins)
    }

    /// Clamp overscroll and extend the viewport by the requested lead on each side.
    /// A zero-height port can still have pins. Ignore missing pin keys.
    pub fn window_led(
        &self,
        offset: f64,
        viewport: f64,
        lead: [f64; 2],
        pins: [Option<&str>; 2],
    ) -> Result<Window, IndexError> {
        let offset = self.clamp_offset(offset, viewport)?;
        let end = (offset + viewport).min(self.total_height());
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
        Ok(Window { overscan, segments })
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
        let at = raw.min(max).max(-self.leading());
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
        if anchor.row.is_none() && anchor.beyond > 0.0 {
            return Ok((anchor.raw, 0.));
        }
        let Some(row) = anchor.row.and_then(resolve) else {
            return Ok((self.clamp_offset(anchor.raw, viewport)?, 0.));
        };
        let prefix = self.tree.prefix(row);
        let offset = (prefix + anchor.within).max(-self.leading()).min(max) + anchor.beyond;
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
        (self.scroll_extent() - viewport).max(-self.leading())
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
    valid_geometry(value).map_err(|_| IndexError::InvalidHeight)?;
    Ok(value.max(0.))
}

fn valid_geometry(value: f64) -> Result<(), IndexError> {
    (value.is_finite() && value >= 0.)
        .then_some(())
        .ok_or(IndexError::InvalidGeometry)
}

/// A turn's changes to an index, oldest first, after its scalars as armed.
#[derive(Debug)]
struct Journal {
    scalars: (u64, u64, [f64; 2]),
    undo: Vec<Undo>,
}

#[derive(Debug)]
enum Undo {
    Row(usize, RowHeight),
    Push(bool),
    Pop(bool, Row),
    Tree(Box<SumTree>),
    Membership(Box<(Membership, SumTree)>),
}

impl SizeIndex {
    /// Record changes from the first call until the turn commits or rolls back.
    pub fn arm(&mut self) {
        if self.journal.is_none() {
            self.journal = Some(Box::new(Journal {
                scalars: (self.epoch, self.next_generation, self.padding),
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
                    *self.members.size_mut(i) = row;
                }
                Undo::Push(front) => self.pop(front),
                Undo::Pop(front, row) => self.insert(row, front).expect("restored row fits"),
                Undo::Tree(tree) => self.tree = *tree,
                Undo::Membership(old) => (self.members, self.tree) = *old,
            }
        }
        (self.epoch, self.next_generation, self.padding) = journal.scalars;
    }

    fn note_row(&mut self, i: usize) {
        let row = self.members.get(i).unwrap().size;
        if let Some(journal) = &mut self.journal {
            journal.undo.push(Undo::Row(i, row));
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
