use crate::no_std_collections::HashMap;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::pages::Pages;
use crate::types::*;
use alloc::rc::Rc;
use core::{
    borrow::Borrow,
    hash::{BuildHasherDefault, Hash, Hasher},
};
use exact_layout_unit::*;

/// Fast deterministic 64-bit mixer for interned layout values (zero crypto overhead).
#[derive(Default)]
struct FastHasher(u64);

impl FastHasher {
    const K: u64 = 0x517cc1b727220a95;

    #[inline]
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(Self::K);
    }
}

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            self.mix(u64::from_ne_bytes(chunk.try_into().unwrap()));
        }
        for &b in chunks.remainder() {
            self.mix(u64::from(b));
        }
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.mix(u64::from(i));
    }
    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.mix(u64::from(i));
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.mix(u64::from(i));
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.mix(i);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.mix(i as u64);
    }
    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.mix(u64::from(i as u32));
    }
    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.mix(i as u64);
    }
}

#[derive(Default)]
struct IdentityHasher(u64);

impl Hasher for IdentityHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h = h.wrapping_mul(31).wrapping_add(u64::from(b));
        }
        self.0 = h;
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = i;
    }
}

#[inline]
pub(crate) fn fast_hash<T: Hash>(value: &T) -> u64 {
    let mut hasher = FastHasher::default();
    value.hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone, Copy, Debug, Default, Eq)]
pub struct ConstraintSpace {
    pub available: [Available; 2],
    pub fixed: [Option<(LayoutUnit, Definite)>; 2],
    pub percent_basis: [Option<LayoutUnit>; 2],
    pub ignore_own_size: [bool; 2],
    pub ignore_own_bounds: [bool; 2],
    /// Assigned by the job before interning the root layout question.
    pub layout_root: bool,
    pub new_formatting_context: bool,
    pub margin_strut: MarginStrut,
    pub bfc_offset: Option<LayoutPoint>,
    /// The cleared block edge in the shared formatting context.
    pub clearance_floor: Option<LayoutUnit>,
    pub exclusions: Option<ExclusionSpaceId>,
    pub fragmentainer: Option<Fragmentainer>,
    pub incoming_break: Option<BreakTokenId>,
    pub writing: Writing,
    pub env: EnvRevision,
}

impl ConstraintSpace {
    #[inline(always)]
    fn has_rare(&self) -> bool {
        self.margin_strut.positive.raw() != 0
            || self.margin_strut.negative.raw() != 0
            || self.bfc_offset.is_some()
            || self.clearance_floor.is_some()
            || self.exclusions.is_some()
            || self.fragmentainer.is_some()
            || self.incoming_break.is_some()
    }

    #[cold]
    #[inline(never)]
    fn eq_rare(&self, other: &Self) -> bool {
        self.margin_strut == other.margin_strut
            && self.bfc_offset == other.bfc_offset
            && self.clearance_floor == other.clearance_floor
            && self.exclusions == other.exclusions
            && self.fragmentainer == other.fragmentainer
            && self.incoming_break == other.incoming_break
    }

    #[cold]
    #[inline(never)]
    fn hash_rare<H: Hasher>(&self, state: &mut H) {
        self.margin_strut.hash(state);
        self.bfc_offset.hash(state);
        self.clearance_floor.hash(state);
        self.exclusions.hash(state);
        self.fragmentainer.hash(state);
        self.incoming_break.hash(state);
    }

    #[inline]
    pub fn normalize(&self, deps: &SubtreeDeps) -> Self {
        self.normalize_for(deps, SubtreeHints::UNPROVEN)
    }

    #[inline]
    pub fn normalize_for(&self, deps: &SubtreeDeps, hints: SubtreeHints) -> Self {
        let mut key = *self;
        if (deps.percentage[0] == 0 && deps.calc[0] == 0)
            || (hints.node_no_own_inline_basis()
                && (key.fixed[0].is_some()
                    || (hints.node_fixed_px_inline() && !key.ignore_own_size[0]))
                && key.fragmentainer.is_none()
                && key.writing.mode == WritingMode::HorizontalTb)
        {
            key.percent_basis[0] = None;
        }
        if deps.percentage[1] == 0 && deps.calc[1] == 0 {
            key.percent_basis[1] = None;
        }
        if hints.node_fixed_px_inline()
            && matches!(key.available[0], Available::Definite(_))
            && key.fixed[0].is_none()
            && !key.ignore_own_size[0]
            && key.writing.mode == WritingMode::HorizontalTb
            && key.fragmentainer.is_none()
            && key.exclusions.is_none()
        {
            key.available[0] = Available::MaxContent;
        }
        if deps.available_block == 0 {
            key.available[1] = Available::MaxContent;
        }
        if key.exclusions.is_none() && key.clearance_floor.is_none() && deps.clearance == 0 {
            key.bfc_offset = None;
        }
        key
    }
}

impl PartialEq for ConstraintSpace {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        if self.available != other.available
            || self.fixed != other.fixed
            || self.percent_basis != other.percent_basis
            || self.env != other.env
            || self.ignore_own_size != other.ignore_own_size
            || self.ignore_own_bounds != other.ignore_own_bounds
            || self.layout_root != other.layout_root
            || self.new_formatting_context != other.new_formatting_context
            || self.writing != other.writing
        {
            return false;
        }
        let rare_a = self.has_rare();
        let rare_b = other.has_rare();
        if !(rare_a | rare_b) {
            true
        } else if rare_a != rare_b {
            false
        } else {
            self.eq_rare(other)
        }
    }
}

#[inline(always)]
fn pack_available(a: Available) -> (u64, u32) {
    match a {
        Available::Definite(u) => (0, u.raw() as u32),
        Available::MinContent => (1, 0),
        Available::MaxContent => (2, 0),
    }
}

#[inline(always)]
fn pack_fixed(f: Option<(LayoutUnit, Definite)>) -> (u64, u32) {
    match f {
        None => (0, 0),
        Some((u, d)) => (1 + u64::from(d.0), u.raw() as u32),
    }
}

#[inline(always)]
fn pack_opt_unit(u: Option<LayoutUnit>) -> (u64, u32) {
    match u {
        None => (0, 0),
        Some(v) => (1, v.raw() as u32),
    }
}

impl Hash for ConstraintSpace {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (ta0, va0) = pack_available(self.available[0]);
        let (ta1, va1) = pack_available(self.available[1]);
        let (tf0, vf0) = pack_fixed(self.fixed[0]);
        let (tf1, vf1) = pack_fixed(self.fixed[1]);
        let (tp0, vp0) = pack_opt_unit(self.percent_basis[0]);
        let (tp1, vp1) = pack_opt_unit(self.percent_basis[1]);
        let rare = self.has_rare();
        let flags = (ta0
            | (ta1 << 2)
            | (tf0 << 4)
            | (tf1 << 6)
            | (tp0 << 8)
            | (tp1 << 9)
            | (u64::from(self.ignore_own_size[0]) << 10)
            | (u64::from(self.ignore_own_size[1]) << 11)
            | (u64::from(self.ignore_own_bounds[0]) << 12)
            | (u64::from(self.ignore_own_bounds[1]) << 13)
            | (u64::from(self.layout_root) << 14)
            | (u64::from(self.new_formatting_context) << 15)
            | (u64::from(self.writing.mode as u8) << 16)
            | (u64::from(self.writing.direction as u8) << 18)
            | (u64::from(rare) << 19))
            ^ self.env.0.rotate_left(20);
        state.write_u64(flags);
        state.write_u64(u64::from(va0) | (u64::from(va1) << 32));
        if (tf0 | tf1) != 0 {
            state.write_u64(u64::from(vf0) | (u64::from(vf1) << 32));
        }
        if (tp0 | tp1) != 0 {
            state.write_u64(u64::from(vp0) | (u64::from(vp1) << 32));
        }
        if rare {
            self.hash_rare(state);
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExclusionRect {
    pub rect: LayoutRect,
    pub side: crate::style::FloatSide,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ExclusionSpace {
    pub rects: Box<[ExclusionRect]>,
}

/// Values by id and ids by value. A value is hashed once, when it is first
/// offered: its table key carries that hash, so the table rehashes no value
/// as it grows and a release finds its key without reading the value again.
pub(crate) struct Interner<T> {
    next: u32,
    by_value: HashMap<Keyed<T>, u32, BuildHasherDefault<IdentityHasher>>,
    values: Pages<(Keyed<T>, usize)>,
}
/// A shared value and the hash of its contents.
pub(crate) struct Keyed<T> {
    hash: u64,
    value: Rc<T>,
}
impl<T> Clone for Keyed<T> {
    fn clone(&self) -> Self {
        Self {
            hash: self.hash,
            value: self.value.clone(),
        }
    }
}
impl<T> Hash for Keyed<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash)
    }
}
impl<T: Eq> PartialEq for Keyed<T> {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
            && (Rc::ptr_eq(&self.value, &other.value) || self.value == other.value)
    }
}
impl<T: Eq> Eq for Keyed<T> {}
/// What the table is searched by: a hash and the value it was taken of. A
/// stored key and an offered value answer alike, so a value already
/// interned is found without being shared first.
trait Probe<T> {
    fn hashed(&self) -> u64;
    fn value(&self) -> &T;
}
impl<T> Probe<T> for Keyed<T> {
    fn hashed(&self) -> u64 {
        self.hash
    }
    fn value(&self) -> &T {
        &self.value
    }
}
impl<T> Probe<T> for (u64, &T) {
    fn hashed(&self) -> u64 {
        self.0
    }
    fn value(&self) -> &T {
        self.1
    }
}
impl<'a, T: 'a> Borrow<dyn Probe<T> + 'a> for Keyed<T> {
    fn borrow(&self) -> &(dyn Probe<T> + 'a) {
        self
    }
}
impl<T> Hash for dyn Probe<T> + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.hashed())
    }
}
impl<T: Eq> PartialEq for dyn Probe<T> + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.hashed() == other.hashed()
            && (core::ptr::eq(self.value(), other.value()) || self.value() == other.value())
    }
}
impl<T: Eq> Eq for dyn Probe<T> + '_ {}
impl<T> Default for Interner<T> {
    fn default() -> Self {
        Self {
            next: 0,
            by_value: HashMap::with_hasher(BuildHasherDefault::default()),
            values: Pages::default(),
        }
    }
}
impl<T: Eq + Hash> Interner<T> {
    pub fn intern(&mut self, value: T) -> u32 {
        let hash = fast_hash(&value);
        self.intern_hashed(value, hash)
    }
    /// Interns `value` under `hash`, which every value equal to it is
    /// offered under.
    pub fn intern_hashed(&mut self, value: T, hash: u64) -> u32 {
        let probe: &dyn Probe<T> = &(hash, &value);
        if let Some(&id) = self.by_value.get(probe) {
            self.retain(id);
            return id;
        }
        let key = Keyed {
            hash,
            value: Rc::new(value),
        };
        let id = self.next;
        self.next = id.checked_add(1).expect("interner exhausted");
        self.values.insert(id, (key.clone(), 1));
        self.by_value.insert(key, id);
        id
    }
    #[inline]
    pub fn get(&self, id: u32) -> Option<&T> {
        self.values.get(&id).map(|(key, _)| key.value.as_ref())
    }
    #[inline]
    pub fn retain(&mut self, id: u32) -> &T {
        let (key, refs) = self.values.get_mut(&id).expect("unknown interned value");
        *refs += 1;
        key.value.as_ref()
    }
    pub fn release(&mut self, id: u32) -> bool {
        let (_, refs) = self.values.get_mut(&id).expect("unknown interned value");
        *refs -= 1;
        if *refs > 0 {
            return false;
        }
        let (key, _) = self.values.remove(&id).unwrap();
        self.by_value.remove(&key);
        true
    }
}
#[derive(Clone, Copy)]
struct KeyedSpace {
    hash: u64,
    value: ConstraintSpace,
}
impl Hash for KeyedSpace {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash)
    }
}
impl PartialEq for KeyedSpace {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash && self.value == other.value
    }
}
impl Eq for KeyedSpace {}

const EMPTY_SPACE_SLOT: SpaceId = SpaceId(u32::MAX);
const RECENT_SPACES: usize = 64;
const RECENT_SPACES_MASK: usize = RECENT_SPACES - 1;

pub struct SpaceInterner {
    next: u32,
    by_value: HashMap<KeyedSpace, u32, BuildHasherDefault<IdentityHasher>>,
    values: Pages<(KeyedSpace, u32)>,
    recent: [(u64, SpaceId); RECENT_SPACES],
}
impl Default for SpaceInterner {
    fn default() -> Self {
        Self {
            next: 0,
            by_value: HashMap::with_hasher(BuildHasherDefault::default()),
            values: Pages::default(),
            recent: [(0, EMPTY_SPACE_SLOT); RECENT_SPACES],
        }
    }
}
impl SpaceInterner {
    #[cfg(test)]
    pub(crate) fn starting_at(next: u32) -> Self {
        Self {
            next,
            ..Self::default()
        }
    }

    #[inline]
    pub fn lookup_hashed(&self, value: &ConstraintSpace, hash: u64) -> Option<SpaceId> {
        let (h, id) = self.recent[(hash as usize) & RECENT_SPACES_MASK];
        if h == hash && id != EMPTY_SPACE_SLOT {
            if let Some((key, _)) = self.values.get(&id.0) {
                if key.value == *value {
                    return Some(id);
                }
            }
        }
        let key = KeyedSpace {
            hash,
            value: *value,
        };
        self.by_value.get(&key).copied().map(SpaceId)
    }
    pub fn intern(&mut self, value: &ConstraintSpace, deps: &SubtreeDeps) -> SpaceId {
        self.intern_for(value, deps, SubtreeHints::UNPROVEN)
    }
    pub fn intern_for(
        &mut self,
        value: &ConstraintSpace,
        deps: &SubtreeDeps,
        hints: SubtreeHints,
    ) -> SpaceId {
        let norm = value.normalize_for(deps, hints);
        let hash = fast_hash(&norm);
        self.intern_hashed(norm, hash)
    }
    #[inline]
    pub fn intern_hashed(&mut self, value: ConstraintSpace, hash: u64) -> SpaceId {
        let slot = (hash as usize) & RECENT_SPACES_MASK;
        let (h, id) = self.recent[slot];
        if h == hash && id != EMPTY_SPACE_SLOT {
            if let Some((key, refs)) = self.values.get_mut(&id.0) {
                if key.value == value {
                    *refs += 1;
                    return id;
                }
            }
        }
        self.intern_hashed_slow(value, hash, slot)
    }
    #[cold]
    #[inline(never)]
    fn intern_hashed_slow(&mut self, value: ConstraintSpace, hash: u64, slot: usize) -> SpaceId {
        let key = KeyedSpace { hash, value };
        if let Some(&id) = self.by_value.get(&key) {
            self.values.get_mut(&id).expect("unknown space").1 += 1;
            let sid = SpaceId(id);
            self.recent[slot] = (hash, sid);
            return sid;
        }
        let id = self.next;
        self.next = id.checked_add(1).expect("interner exhausted");
        self.values.insert_fresh(id, (key, 1));
        self.by_value.insert(key, id);
        let sid = SpaceId(id);
        self.recent[slot] = (hash, sid);
        sid
    }
    #[inline]
    pub fn get(&self, id: SpaceId) -> Option<&ConstraintSpace> {
        self.values.get(&id.0).map(|(key, _)| &key.value)
    }
    #[inline]
    pub fn retain(&mut self, id: SpaceId) -> &ConstraintSpace {
        let (key, refs) = self.values.get_mut(&id.0).expect("unknown space");
        *refs += 1;
        &key.value
    }
    #[inline]
    pub fn release(&mut self, id: SpaceId) -> bool {
        let (_, refs) = self.values.get_mut(&id.0).expect("unknown space");
        *refs -= 1;
        if *refs > 0 {
            return false;
        }
        let (key, _) = self.values.remove(&id.0).unwrap();
        let slot = (key.hash as usize) & RECENT_SPACES_MASK;
        if self.recent[slot].1 == id {
            self.recent[slot] = (0, EMPTY_SPACE_SLOT);
        }
        self.by_value.remove(&key);
        true
    }
    #[inline]
    pub fn release_edges(
        &mut self,
        id: SpaceId,
    ) -> (Option<ExclusionSpaceId>, Option<BreakTokenId>) {
        let (key, refs) = self.values.get_mut(&id.0).expect("unknown space");
        let edges = (key.value.exclusions, key.value.incoming_break);
        *refs -= 1;
        if *refs == 0 {
            let (key, _) = self.values.remove(&id.0).unwrap();
            let slot = (key.hash as usize) & RECENT_SPACES_MASK;
            if self.recent[slot].1 == id {
                self.recent[slot] = (0, EMPTY_SPACE_SLOT);
            }
            self.by_value.remove(&key);
        }
        edges
    }
}
#[derive(Default)]
pub struct ExclusionSpaceInterner(Interner<ExclusionSpace>);
impl ExclusionSpaceInterner {
    pub fn intern(&mut self, value: ExclusionSpace) -> Option<ExclusionSpaceId> {
        (!value.rects.is_empty()).then(|| ExclusionSpaceId(self.0.intern(value)))
    }
    pub fn get(&self, id: ExclusionSpaceId) -> Option<&ExclusionSpace> {
        self.0.get(id.0)
    }
    pub fn retain(&mut self, id: ExclusionSpaceId) {
        self.0.retain(id.0);
    }
    pub fn release(&mut self, id: ExclusionSpaceId) -> bool {
        self.0.release(id.0)
    }
}
