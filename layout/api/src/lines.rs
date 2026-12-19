//! Immutable inline output. Positions are relative to the containing fragment.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;
use core::{
    hash::{Hash, Hasher},
    ops::Range,
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LineRecord {
    pub bytes: Range<usize>,
    pub source: Range<usize>,
    pub origin: LayoutPoint,
    pub height: LayoutUnit,
    /// The baseline relative to this line's top.
    pub baseline: LayoutUnit,
    pub used: LayoutUnit,
    pub forced: bool,
    pub glyphs: Vec<LineGlyph>,
    pub text_ranges: Vec<LineTextRange>,
    pub selection_extension: Option<LineSelectionExtension>,
    /// Scrollable inline start and end in fragment coordinates.
    pub inline_extent: [LayoutUnit; 2],
    pub atomics: Vec<LineAtomic>,
}

impl LineRecord {
    pub fn bounds(&self) -> LayoutRect {
        LayoutRect {
            x: self.origin.x,
            y: self.origin.y,
            width: self.used,
            height: self.height,
        }
    }
}

/// The end of a complete text fragment can extend past its last character's
/// caret. The signed advance extends the fragment toward its visual edge.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LineSelectionExtension {
    pub source: Range<usize>,
    pub advance: LayoutUnit,
}

/// The selection interval of a source character with no painted glyph.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LineTextRange {
    pub character: char,
    pub source: Range<usize>,
    /// Inline start and placed baseline.
    pub position: LayoutPoint,
    pub width: LayoutUnit,
}

#[derive(Clone, Debug)]
pub struct LineGlyph {
    pub glyph: Glyph,
    pub face: u32,
    pub source: Range<usize>,
    pub position: LayoutPoint,
}
impl LineGlyph {
    pub(crate) fn words(&self) -> [u32; 6] {
        [
            self.glyph.id,
            self.glyph.cluster,
            self.face,
            self.glyph.advance.to_bits(),
            self.glyph.x_offset.to_bits(),
            self.glyph.y_offset.to_bits(),
        ]
    }
}
impl PartialEq for LineGlyph {
    fn eq(&self, other: &Self) -> bool {
        self.words() == other.words()
            && self.source == other.source
            && self.position == other.position
    }
}
impl Eq for LineGlyph {}
impl Hash for LineGlyph {
    #[inline]
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        let [a, b, c, d, e, f] = self.words();
        let (x, y) = (self.position.x.raw() as u32, self.position.y.raw() as u32);
        for [hi, lo] in [[a, b], [c, d], [e, f], [x, y]] {
            hasher.write_u64((u64::from(hi) << 32) | u64::from(lo));
        }
        hasher.write_usize(self.source.start);
        hasher.write_usize(self.source.end);
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LineAtomic {
    pub node: NodeKey,
    pub source: Range<usize>,
    pub bounds: LayoutRect,
}

/// The hash a block's lines are interned under: each record's glyphs, then
/// its other fields, record by record, then their number. A producer adds
/// a line's glyphs as it writes them and the rest once the line is
/// complete, a bounded number of parts a call (`add_part`): no call hashes a
/// record whole, and publishing a block hashes only what its last calls left.
#[derive(Clone, Default)]
pub struct LinesHash {
    hasher: crate::no_std_collections::DefaultHasher,
    lines: usize,
    /// The glyphs of the next record already added.
    glyphs: usize,
    /// The parts after its glyphs already added (`add_part`).
    rest: usize,
}
impl LinesHash {
    /// The hash of `records`, taken whole: for a list a caller holds complete and
    /// outside a job's polls. A producer adds a bounded part at a time (`add_part`).
    /// Public for tests.
    pub fn of(records: &[LineRecord]) -> Self {
        let (mut hash, mut every) = (Self::default(), usize::MAX);
        for record in records {
            let added = hash.add_part(record, &mut every);
            debug_assert!(added);
        }
        hash
    }
    /// The glyphs of `record`, the next to be added, that are not yet, `left` of them
    /// at most: written glyphs do not change.
    pub fn add_glyphs(&mut self, record: &LineRecord, left: &mut usize) {
        let glyphs = &record.glyphs[self.glyphs..];
        let glyphs = &glyphs[..glyphs.len().min(*left)];
        for glyph in glyphs {
            glyph.hash(&mut self.hasher);
        }
        (self.glyphs, *left) = (self.glyphs + glyphs.len(), *left - glyphs.len());
    }
    /// What is left of `record`, the next to be added, `left` parts of it at most, and
    /// whether that completes it. A part is a glyph, a glyphless interval or an atomic,
    /// and the record's other fields are two: a record of any length is added a bounded
    /// part at a time, and no call adds one whole.
    pub fn add_part(&mut self, record: &LineRecord, left: &mut usize) -> bool {
        self.add_glyphs(record, left);
        if self.glyphs < record.glyphs.len() {
            return false;
        }
        let (ranges, atomics) = (&record.text_ranges, &record.atomics);
        let parts = ranges.len() + atomics.len() + 2;
        while self.rest < parts && *left > 0 {
            let h = &mut self.hasher;
            match self.rest.checked_sub(ranges.len() + 1) {
                None if self.rest == 0 => {
                    let LineRecord {
                        bytes,
                        source,
                        origin,
                        height,
                        baseline,
                        used,
                        forced,
                        glyphs,
                        ..
                    } = record;
                    glyphs.len().hash(h);
                    (bytes, source, origin, height, baseline, used, forced).hash(h);
                    ranges.len().hash(h);
                }
                None => ranges[self.rest - 1].hash(h),
                Some(0) => {
                    (&record.selection_extension, &record.inline_extent).hash(h);
                    atomics.len().hash(h);
                }
                Some(atomic) => atomics[atomic - 1].hash(h),
            }
            (self.rest, *left) = (self.rest + 1, *left - 1);
        }
        if self.rest < parts {
            return false;
        }
        (self.lines, self.glyphs, self.rest) = (self.lines + 1, 0, 0);
        true
    }
    /// The complete records added so far.
    pub fn lines(&self) -> usize {
        self.lines
    }
    /// Whether no part of any record has been added.
    pub fn is_empty(&self) -> bool {
        self.lines == 0 && self.glyphs == 0 && self.rest == 0
    }
    pub fn finish(&self) -> u64 {
        let mut hasher = self.hasher.clone();
        hasher.write_usize(self.lines);
        hasher.finish()
    }
}

/// A lookup owns the offered lines while it compares the contents of matching
/// hash buckets. IDs increase, so a removed candidate can be skipped on resume.
pub struct LineIntern {
    records: Option<Vec<LineRecord>>,
    hash: u64,
    /// The hash of lines offered without one, until the lookup has taken it.
    hashing: Option<Box<LinesHash>>,
    /// The arena the lookup began in: an id, and a place in the list of that id, are
    /// that arena's alone, and lines it gives up are that arena's to free.
    within: Option<crate::fragment::Within>,
    after: Option<LinesId>,
    candidate: Option<LinesId>,
    line: usize,
    field: usize,
}
impl LineIntern {
    pub fn new(records: Vec<LineRecord>, hash: &LinesHash) -> Self {
        debug_assert_eq!(hash.finish(), LinesHash::of(&records).finish());
        Self::with(records, hash.finish(), None)
    }

    /// A lookup of lines whose hash was not taken as they were written. Its polls take
    /// it before they compare, 256 parts a charge (`LinesHash::add_part`), so no call
    /// hashes a list whole.
    pub fn of(records: Vec<LineRecord>) -> Self {
        Self::with(records, 0, Some(Box::default()))
    }

    fn with(records: Vec<LineRecord>, hash: u64, hashing: Option<Box<LinesHash>>) -> Self {
        Self {
            records: Some(records),
            hash,
            hashing,
            within: None,
            after: None,
            candidate: None,
            line: 0,
            field: 0,
        }
    }

    /// Whether `arena` is the one the lookup began in. The arena is held weakly: its
    /// place is not given to another while the lookup names it.
    pub(crate) fn began_in(&mut self, arena: &crate::fragment::Store) -> bool {
        let began = self
            .within
            .get_or_insert_with(|| alloc::rc::Rc::downgrade(arena));
        core::ptr::eq(began.as_ptr(), alloc::rc::Rc::as_ptr(arena))
    }

    /// Takes the hash of lines offered without one, `left` parts at most; whether it
    /// is taken.
    fn hash(&mut self, left: &mut usize) -> bool {
        let Some(hash) = &mut self.hashing else {
            return true;
        };
        let records = self.records.as_deref().expect("finished line lookup");
        while let Some(record) = records.get(hash.lines()) {
            if !hash.add_part(record, left) {
                return false;
            }
        }
        self.hash = hash.finish();
        self.hashing = None;
        true
    }

    /// The offered lines of a lookup that has not stored them: before it ends, or when
    /// it found an equal list. Their owner releases them a line at a time.
    pub fn into_records(mut self) -> Option<Vec<LineRecord>> {
        self.records.take()
    }
    pub(crate) fn take_records(&mut self) -> Option<Vec<LineRecord>> {
        self.records.take()
    }

    fn compare(&mut self, other: &[LineRecord], left: &mut usize) -> Option<bool> {
        let records = self.records.as_deref().expect("finished line lookup");
        if other.len() != records.len() {
            return Some(false);
        }
        while self.line < records.len() && *left > 0 {
            let a = &records[self.line];
            let b = &other[self.line];
            let LineRecord {
                bytes,
                source,
                origin,
                height,
                baseline,
                used,
                forced,
                glyphs,
                text_ranges,
                selection_extension,
                inline_extent,
                atomics,
            } = a;
            let glyph_end = glyphs.len();
            let range_end = glyph_end + text_ranges.len();
            let last = range_end + atomics.len();
            let i = self.field;
            let same = if i == 0 {
                bytes == &b.bytes
                    && source == &b.source
                    && origin == &b.origin
                    && height == &b.height
                    && baseline == &b.baseline
                    && used == &b.used
                    && forced == &b.forced
                    && selection_extension == &b.selection_extension
                    && inline_extent == &b.inline_extent
                    && glyphs.len() == b.glyphs.len()
                    && text_ranges.len() == b.text_ranges.len()
                    && atomics.len() == b.atomics.len()
            } else if i <= glyph_end {
                glyphs[i - 1] == b.glyphs[i - 1]
            } else if i <= range_end {
                let idx = i - glyph_end - 1;
                text_ranges[idx] == b.text_ranges[idx]
            } else {
                let idx = i - range_end - 1;
                atomics[idx] == b.atomics[idx]
            };
            *left -= 1;
            if !same {
                return Some(false);
            }
            if i == last {
                self.line += 1;
                self.field = 0;
            } else {
                self.field += 1;
            }
        }
        (self.line == records.len()).then_some(true)
    }
}

/// A lookup dropped before it ends leaves its lines to the arena it began in, which
/// frees one a step.
impl Drop for LineIntern {
    fn drop(&mut self) {
        let began = self.within.as_ref().and_then(alloc::rc::Weak::upgrade);
        if let Some((records, store)) = self.records.take().zip(began) {
            crate::FragmentArena { store }.retire_values(records);
        }
    }
}

/// An arena without an inline producer never constructs this table.
pub(crate) trait LineTable {
    fn poll(&mut self, lookup: &mut LineIntern, budget: &mut Budget) -> Option<LinesId>;
    fn records(&self, id: u32) -> Option<alloc::rc::Rc<Vec<LineRecord>>>;
    fn retain(&mut self, id: u32);
    /// The steps that free the list a line at a time, when this was its last reference
    /// and no reader holds the list still.
    fn release(&mut self, id: u32) -> Option<Box<dyn crate::fragment::Steps>>;
}

struct Entry {
    records: alloc::rc::Rc<Vec<LineRecord>>,
    hash: u64,
    references: usize,
}

#[derive(Default)]
pub(crate) struct InternedLines {
    next: u32,
    by_hash: alloc::collections::BTreeSet<(u64, LinesId)>,
    values: crate::pages::Pages<Entry>,
}
impl crate::pages::PageKey for LinesId {
    fn slot(&self) -> u128 {
        u128::from(self.0)
    }
}
impl LineTable for InternedLines {
    /// One charge a call, whatever budget the call is offered: 256 parts hashed or
    /// compared (LLP 1186 §3.1).
    fn poll(&mut self, lookup: &mut LineIntern, budget: &mut Budget) -> Option<LinesId> {
        if budget.charge(1) {
            let mut left = 256;
            if !lookup.hash(&mut left) {
                return None;
            }
            while left > 0 {
                if lookup.candidate.is_none() {
                    left -= 1;
                    let first = lookup.after.map_or(0, |id| id.0 + 1);
                    let hash = lookup.hash;
                    let range = (hash, LinesId(first))..=(hash, LinesId(u32::MAX));
                    let Some(&(_, id)) = self.by_hash.range(range).next() else {
                        let id = LinesId(self.next);
                        self.next = self.next.checked_add(1).expect("line table exhausted");
                        let records = lookup.records.take().expect("finished line lookup");
                        self.by_hash.insert((hash, id));
                        self.values.get_or_insert_with(id, || Entry {
                            records: alloc::rc::Rc::new(records),
                            hash,
                            references: 1,
                        });
                        return Some(id);
                    };
                    lookup.after = Some(id);
                    lookup.candidate = Some(id);
                    lookup.line = 0;
                    lookup.field = 0;
                }
                let id = lookup.candidate.unwrap();
                if let Some(entry) = self.values.get_mut(&id) {
                    match lookup.compare(&entry.records, &mut left) {
                        // The lookup keeps the equal list it offered.
                        Some(true) => {
                            entry.references += 1;
                            return Some(id);
                        }
                        Some(false) => (),
                        None => break,
                    }
                }
                lookup.candidate = None;
            }
        }
        None
    }
    fn records(&self, id: u32) -> Option<alloc::rc::Rc<Vec<LineRecord>>> {
        self.values
            .get(&LinesId(id))
            .map(|entry| entry.records.clone())
    }
    fn retain(&mut self, id: u32) {
        self.values
            .get_mut(&LinesId(id))
            .expect("unknown lines")
            .references += 1;
    }
    fn release(&mut self, id: u32) -> Option<Box<dyn crate::fragment::Steps>> {
        let id = LinesId(id);
        let entry = self.values.get_mut(&id).expect("unknown lines");
        entry.references -= 1;
        if entry.references != 0 {
            return None;
        }
        self.by_hash.remove(&(entry.hash, id));
        let records = self.values.remove(&id)?.records;
        // A reader that still holds the list frees it.
        let records = alloc::rc::Rc::try_unwrap(records).ok()?;
        crate::fragment::steps_of(records.into_iter())
    }
}

/// Opaque session-owned inline preparation cache stored on `JobState` behind a
/// `P9` trait object: sessions without inline formatting link none of its code
/// and pay zero heap bytes, and its lifetime is strictly acyclic with
/// `FragmentArena` (`LLP 1186.004` D3).
pub trait InlineCacheTable: core::any::Any {
    fn as_any_mut(&mut self) -> &mut dyn core::any::Any;
    fn evict_node(&mut self, node: NodeKey, arena: &FragmentArena);
    fn close(self: alloc::boxed::Box<Self>, arena: &FragmentArena);
}

#[derive(Default)]
pub struct InlineCacheSlot(core::cell::RefCell<Option<alloc::boxed::Box<dyn InlineCacheTable>>>);

impl InlineCacheSlot {
    pub fn with_if_present<T: InlineCacheTable, R>(
        &self,
        f: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        let mut slot = self.0.borrow_mut();
        let table = slot.as_mut()?.as_any_mut().downcast_mut::<T>()?;
        Some(f(table))
    }

    pub fn with_or_init<T: InlineCacheTable, R>(
        &self,
        init: impl FnOnce() -> T,
        f: impl FnOnce(&mut T) -> R,
    ) -> R {
        let mut slot = self.0.borrow_mut();
        let entry = slot.get_or_insert_with(|| alloc::boxed::Box::new(init()));
        let table = entry
            .as_any_mut()
            .downcast_mut::<T>()
            .expect("mismatched inline cache table type");
        f(table)
    }

    pub(crate) fn evict_node(&mut self, node: NodeKey, arena: &FragmentArena) {
        if let Some(table) = self.0.get_mut().as_mut() {
            table.evict_node(node, arena);
        }
    }

    pub(crate) fn close(&mut self, arena: &FragmentArena) {
        if let Some(table) = self.0.get_mut().take() {
            table.close(arena);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suspended_comparison_survives_collisions_and_eviction() {
        fn lookup(last: bool) -> LineIntern {
            let mut records = vec![LineRecord::default(); 513];
            records.last_mut().unwrap().forced = last;
            let hash = LinesHash::of(&records);
            let mut lookup = LineIntern::new(records, &hash);
            lookup.hash = 1;
            lookup
        }
        fn finish(table: &mut InternedLines, lookup: &mut LineIntern) -> LinesId {
            loop {
                if let Some(id) = table.poll(lookup, &mut Budget::new(1)) {
                    return id;
                }
            }
        }
        let mut table = InternedLines::default();
        let first = finish(&mut table, &mut lookup(false));
        let mut different = lookup(true);
        assert!(table.poll(&mut different, &mut Budget::new(1)).is_none());
        let second = finish(&mut table, &mut different);
        assert_ne!(first, second);
        let mut equal = lookup(true);
        assert!(table.poll(&mut equal, &mut Budget::new(1)).is_none());
        table.release(first.0);
        assert_eq!(finish(&mut table, &mut equal), second);
        table.release(second.0);
        table.release(second.0);
        assert!(table.records(second.0).is_none());
    }

    /// Lines offered without a hash are found under the hash taken as they were
    /// written, and the lookup takes it 256 parts a charge: a line of 1,000 glyphs, one
    /// of 300 glyphless intervals and 300 atomics and an empty one are 1,606 parts,
    /// six polls of a unit more than the lookup offered with its hash takes. Seeded
    /// by that lookup, whose hash its caller took whole.
    #[test]
    fn a_lookup_takes_its_hash_a_bounded_part_a_poll() {
        let interval = LineTextRange {
            character: ' ',
            source: 0..1,
            position: LayoutPoint::default(),
            width: LayoutUnit::ZERO,
        };
        let atomic = LineAtomic {
            node: NodeKey::default(),
            source: 0..1,
            bounds: LayoutRect::default(),
        };
        let glyph = LineGlyph {
            glyph: Glyph {
                id: 1,
                advance: 2.,
                x_offset: 0.,
                y_offset: 0.,
                cluster: 0,
            },
            face: 0,
            source: 0..1,
            position: LayoutPoint::default(),
        };
        let mut records = vec![LineRecord::default(); 3];
        records[0].glyphs = vec![glyph; 1_000];
        records[1].text_ranges = vec![interval; 300];
        records[1].atomics = vec![atomic; 300];
        let polls = |table: &mut InternedLines, mut lookup: LineIntern| {
            let mut polls = 0;
            loop {
                polls += 1;
                if let Some(id) = table.poll(&mut lookup, &mut Budget::new(1)) {
                    return (id, polls);
                }
            }
        };
        let mut table = InternedLines::default();
        let written = LineIntern::new(records.clone(), &LinesHash::of(&records));
        let (first, _) = polls(&mut table, written);
        let whole = LineIntern::new(records.clone(), &LinesHash::of(&records));
        let (again, hashed) = polls(&mut table, whole);
        let (found, unhashed) = polls(&mut table, LineIntern::of(records));
        assert_eq!((again, found), (first, first));
        assert_eq!((hashed, unhashed), (7, 13));
    }
}
