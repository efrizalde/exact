//! Lookup by the committed test identifier, with duplicate names in mount order.
use crate::{directory::Directory, SlotId};
use alloc::{collections::BTreeMap, rc::Rc, string::String, sync::Arc, vec::Vec};

/// A turn can prepare a rename by retaining the two roots and replacing just
/// the paths to the old name, new name and site.
#[derive(Default, Clone)]
pub struct Names {
    order: Directory<(SlotId, Option<Rc<str>>, bool)>,
    buckets: Directory<Vec<(Rc<str>, Directory<SlotId>)>>,
}

fn fingerprint(name: &str) -> u64 {
    name.bytes().fold(0xcbf29ce484222325, |hash, b| {
        (hash ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}
impl Names {
    /// Mount a site, or record whether a mounted site shows text. A site mounted under
    /// another generation of the slot is refused.
    pub fn show(&mut self, id: SlotId, text: bool) -> Result<(), crate::CoreFault> {
        match self.order.get_mut(id.slot.into()) {
            Some((site, _, shown)) if *site == id => *shown = text,
            Some(_) => return Err(crate::CoreFault::StaleBase),
            None => self.order.put(id.slot.into(), (id, None, text)),
        }
        Ok(())
    }
    /// Name a mounted site, or clear its name. The whole identity must match the site.
    pub fn rename(&mut self, id: SlotId, name: Option<String>) -> Result<(), crate::CoreFault> {
        let (site, old, _) = self
            .order
            .get_mut(id.slot.into())
            .ok_or(crate::CoreFault::StaleBase)?;
        if *site != id {
            return Err(crate::CoreFault::StaleBase);
        }
        if old.as_deref() == name.as_deref() {
            return Ok(());
        }
        if let Some(old) = old.take() {
            let key = fingerprint(&old);
            let bucket = self.buckets.get_mut(key).expect("indexed name");
            bucket.retain_mut(|(name, ids)| {
                if *name != old {
                    return true;
                }
                ids.remove(id.slot.into());
                ids.iter().next().is_some()
            });
            if bucket.is_empty() {
                self.buckets.remove(key);
            }
        }
        if let Some(name) = name {
            let key = fingerprint(&name);
            if self.buckets.get(key).is_none() {
                self.buckets.put(key, Vec::new());
            }
            let bucket = self.buckets.get_mut(key).unwrap();
            let name: Rc<str> = Rc::from(name);
            let at = bucket
                .iter()
                .position(|(n, _)| *n == name)
                .unwrap_or_else(|| {
                    bucket.push((name.clone(), Directory::default()));
                    bucket.len() - 1
                });
            bucket[at].1.put(id.slot.into(), id);
            *old = Some(name);
        }
        Ok(())
    }
    pub fn role(&self, id: SlotId) -> Option<(bool, Option<&str>)> {
        let (site, name, shown) = self.order.get(id.slot.into())?;
        (*site == id).then_some((*shown, name.as_deref()))
    }
    pub fn find(&self, name: &str) -> Option<SlotId> {
        let bucket = self.buckets.get(fingerprint(name))?;
        let (_, ids) = bucket.iter().find(|(n, _)| n.as_ref() == name)?;
        ids.iter().next().map(|(_, id)| *id)
    }
    pub fn iter(&self) -> impl Iterator<Item = (SlotId, &str, bool)> {
        self.order
            .iter()
            .filter_map(|(_, (id, name, shown))| Some((*id, name.as_deref()?, *shown)))
    }
}

/// The position a keyed collection occupies among the static sites.
#[derive(Clone, Copy)]
pub struct RegionPosition {
    pub parent: SlotId,
    pub cut: usize,
}
impl Names {
    pub fn views<'a>(
        &'a self,
        core: &'a crate::CoreSession,
        region: Option<RegionPosition>,
    ) -> impl Iterator<Item = (&'a str, Option<crate::scene_delta::Text>)> + 'a {
        let cut = region.map_or(usize::MAX, |r| r.cut);
        let named = move |before| {
            let reader = core.reader();
            self.iter()
                .filter(move |(id, _, _)| ((id.slot as usize) < cut) == before)
                .map(move |(id, name, shows)| {
                    (
                        name,
                        shows.then(|| reader.get(id).expect("mounted site").text),
                    )
                })
        };
        named(true)
            .chain(
                region
                    .into_iter()
                    .flat_map(move |r| crate::keyed::text::views(core, r.parent)),
            )
            .chain(named(false))
    }
    pub fn target(
        &self,
        core: &crate::CoreSession,
        region: Option<RegionPosition>,
        name: &str,
    ) -> Option<SlotId> {
        let static_id = self.find(name);
        let Some(r) = region else {
            return static_id;
        };
        static_id
            .filter(|id| (id.slot as usize) < r.cut)
            .or_else(|| crate::keyed::text::find(core, r.parent, name))
            .or(static_id)
    }
}

// Split by entry count so that long gaps between live host numbers cost
// no space. Cloning the directory shares each sorted run until it changes.
const NUMBER_PAGE: usize = 256;
type NumberPage<T> = Arc<Vec<(u32, T)>>;

#[derive(Clone, Debug)]
struct NumberIndex<T>(Vec<NumberPage<T>>);

impl<T> Default for NumberIndex<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: PartialEq> PartialEq for NumberIndex<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0
            .iter()
            .flat_map(|p| p.iter())
            .eq(other.0.iter().flat_map(|p| p.iter()))
    }
}

impl<T: Copy> NumberIndex<T> {
    fn page(&self, key: u32) -> usize {
        self.0.partition_point(|p| p.last().unwrap().0 < key)
    }

    // Consecutive numbers need no search. Verify the candidate because
    // earlier retirements can leave gaps anywhere in the page.
    fn position(entries: &[(u32, T)], key: u32) -> Result<usize, usize> {
        let Some(offset) = key.checked_sub(entries[0].0) else {
            return Err(0);
        };
        let i = offset as usize;
        if entries.get(i).is_some_and(|e| e.0 == key) {
            return Ok(i);
        }
        entries.binary_search_by_key(&key, |e| e.0)
    }

    fn get(&self, key: u32) -> Option<T> {
        let entries = self.0.get(self.page(key))?;
        let i = Self::position(entries, key).ok()?;
        Some(entries[i].1)
    }

    fn insert(&mut self, key: u32, value: T) -> Option<T> {
        let page = self.page(key);
        if page == self.0.len() {
            if self.0.last().is_none_or(|p| p.len() == NUMBER_PAGE) {
                self.0.push(Arc::default());
            }
            Arc::make_mut(self.0.last_mut().unwrap()).push((key, value));
            return None;
        }
        let entries = Arc::make_mut(&mut self.0[page]);
        let i = match Self::position(entries, key) {
            Ok(i) => return Some(core::mem::replace(&mut entries[i].1, value)),
            Err(i) => i,
        };
        if entries.len() < NUMBER_PAGE {
            entries.insert(i, (key, value));
        } else {
            let middle = NUMBER_PAGE / 2;
            let mut right = entries.split_off(middle);
            if i < middle {
                entries.insert(i, (key, value));
            } else {
                right.insert(i - middle, (key, value));
            }
            self.0.insert(page + 1, Arc::new(right));
        }
        None
    }

    fn remove(&mut self, key: u32) {
        let page = self.page(key);
        let Some(entries) = self.0.get_mut(page) else {
            return;
        };
        let Ok(i) = Self::position(entries, key) else {
            return;
        };
        if entries.len() == 1 {
            self.0.remove(page);
        } else {
            let entries = Arc::make_mut(entries);
            entries.remove(i);
            if entries.len() < entries.capacity() / 4 {
                entries.shrink_to(entries.len() * 2);
            }
        }
    }
}

#[derive(Default, Clone, Debug, PartialEq)]
struct ReusedNumbers {
    rebound: NumberIndex<(SlotId, u32)>,
    by_number: NumberIndex<SlotId>,
}

/// Host numbers outlive an individual callback. Each mount takes its number from the slot
/// allocator at mount time so lookups and publication order never alter replay identity. A
/// publication records numbers on a staged copy and installs them only once the host
/// revision is made.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct NodeNumbers {
    reused: Option<Arc<ReusedNumbers>>,
    scroll_offsets: Option<Arc<BTreeMap<SlotId, f64>>>,
}
impl NodeNumbers {
    fn rebound(&self, slot: u32) -> Option<(SlotId, u32)> {
        self.reused.as_ref()?.rebound.get(slot)
    }
    /// The last offset accepted through the host input boundary.
    pub fn scroll_offset(&self, id: SlotId) -> f64 {
        self.reported_scroll_offset(id).max(0.)
    }
    /// Preserve leading rubber-band movement for scroll listeners only.
    pub fn reported_scroll_offset(&self, id: SlotId) -> f64 {
        self.scroll_offsets
            .as_ref()
            .and_then(|m| m.get(&id))
            .copied()
            .unwrap_or(0.)
    }
    /// Geometry commits before an edge action and survives its refusal.
    pub fn remember_offset(&mut self, id: SlotId, offset: f64) {
        if offset != 0. {
            Arc::make_mut(self.scroll_offsets.get_or_insert_default()).insert(id, offset);
            return;
        }
        let Some(offsets) = &mut self.scroll_offsets else {
            return;
        };
        if offsets.contains_key(&id) {
            Arc::make_mut(offsets).remove(&id);
            if offsets.is_empty() {
                self.scroll_offsets = None;
            }
        }
    }
    /// Commit an offset only after motion resolves to a finite position.
    pub fn scroll(
        &mut self,
        core: &crate::CoreSession,
        id: SlotId,
        move_from: impl FnOnce(f64, f64) -> f64,
    ) -> Option<(f64, f64)> {
        let max = core.scroll_port(id)?.maximum;
        let next = move_from(self.scroll_offset(id), max);
        if !next.is_finite() {
            return None;
        }
        let offset = next.clamp(0., max);
        self.remember_offset(id, offset);
        Some((offset, max))
    }
    fn record(&mut self, id: SlotId, number: u32) -> Result<u32, crate::CoreFault> {
        if id.generation == 0 {
            return Ok(id.slot + 1);
        }
        if let Some((held, existing)) = self.rebound(id.slot) {
            if held == id {
                return Ok(existing);
            }
            if held.generation > id.generation {
                return Err(crate::CoreFault::StaleSlot);
            }
        }
        let reused = Arc::make_mut(self.reused.get_or_insert_default());
        let replaced = reused.rebound.insert(id.slot, (id, number));
        if let Some((_, old)) = replaced {
            reused.by_number.remove(old);
        }
        reused.by_number.insert(number, id);
        if let Some((previous, _)) = replaced {
            self.remember_offset(previous, 0.);
        }
        Ok(number)
    }
    pub fn number(
        &mut self,
        reader: &crate::scene_delta::ReaderProjection,
        id: SlotId,
    ) -> Result<u32, crate::CoreFault> {
        let number = reader.number(id).ok_or(crate::CoreFault::StaleSlot)?;
        self.record(id, number)
    }
    /// The number already issued to `id`, without issuing one.
    pub fn held(&self, id: SlotId) -> Option<u32> {
        if id.generation == 0 {
            return Some(id.slot + 1);
        }
        let (held, number) = self.rebound(id.slot)?;
        (held == id).then_some(number)
    }
    /// The identity a host number was issued to, mounted or not.
    pub fn id(&self, number: u32) -> Option<SlotId> {
        if number <= crate::slot::SLOT_LIMIT {
            return Some(SlotId {
                slot: number.checked_sub(1)?,
                generation: 0,
            });
        }
        self.reused.as_ref()?.by_number.get(number)
    }
    /// The number [`Self::number`] records for `id` after the numbers already `staged`,
    /// without mutating `self`: [`Self::install`] records the staged numbers once their
    /// revision is published, and a refused publication leaves the numbers as they were.
    pub fn stage(
        &self,
        reader: &crate::scene_delta::ReaderProjection,
        staged: &mut StagedNumbers,
        id: SlotId,
    ) -> Result<u32, crate::CoreFault> {
        if id.generation == 0 {
            return Ok(id.slot + 1);
        }
        if let Some(&number) = staged.by_id.get(&id) {
            return Ok(number);
        }
        if let Some((held, number)) = self.rebound(id.slot) {
            if held == id {
                return Ok(number);
            }
            if held.generation > id.generation {
                return Err(crate::CoreFault::StaleSlot);
            }
        }
        let number = reader.number(id).ok_or(crate::CoreFault::StaleSlot)?;
        staged.by_id.insert(id, number);
        staged.order.push((id, number));
        Ok(number)
    }
    /// Record the numbers [`Self::stage`] staged, in order.
    pub fn install(&mut self, staged: StagedNumbers) -> Result<(), crate::CoreFault> {
        for (id, number) in staged.order {
            let recorded = self.record(id, number)?;
            debug_assert_eq!(Some(&recorded), staged.by_id.get(&id));
        }
        Ok(())
    }
    pub fn resolve(
        &self,
        reader: &crate::scene_delta::ReaderProjection,
        number: u32,
    ) -> Option<SlotId> {
        reader.resolve(number)
    }
}

/// Host numbers staged for a publication and not yet recorded.
#[derive(Default)]
pub struct StagedNumbers {
    by_id: BTreeMap<SlotId, u32>,
    order: Vec<(SlotId, u32)>,
}

impl StagedNumbers {
    /// Seed a misnumbered entry in development builds for revision-oracle tests.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed_override(&mut self, id: SlotId, number: u32) {
        if self.by_id.insert(id, number).is_none() {
            self.order.push((id, number));
        } else if let Some((_, slot)) = self.order.iter_mut().find(|(k, _)| *k == id) {
            *slot = number;
        }
    }
}

/// A row in host numbering, including the closest enclosing navigation outlet.
pub struct HostRow {
    pub node: u32,
    pub generation: u32,
    pub children: Vec<u32>,
    pub row: crate::scene_delta::TextNode,
    pub outlet: Option<u32>,
    pub key: Option<u64>,
}
impl HostRow {
    pub fn update(
        node: u32,
        row: crate::scene_delta::TextNode,
        children: Vec<u32>,
    ) -> Result<Self, crate::CoreFault> {
        Ok(Self {
            node,
            generation: row.mount_generation,
            children,
            row,
            outlet: None,
            key: None,
        })
    }
}
impl NodeNumbers {
    /// Resolve a host input captured for a particular mounted generation.
    pub fn target(
        &self,
        reader: &crate::scene_delta::ReaderProjection,
        node: u32,
        generation: u32,
    ) -> Option<SlotId> {
        let id = reader.resolve(node)?;
        reader
            .get(id)
            .is_some_and(|row| row.mount_generation == generation)
            .then_some(id)
    }
    pub fn numbers(
        &mut self,
        reader: &crate::scene_delta::ReaderProjection,
        ids: impl IntoIterator<Item = SlotId>,
    ) -> Result<Vec<u32>, crate::CoreFault> {
        ids.into_iter().map(|id| self.number(reader, id)).collect()
    }
    pub fn walk<'a>(
        &'a mut self,
        reader: &'a crate::scene_delta::ReaderProjection,
        roots: &[SlotId],
        navigation: bool,
    ) -> impl Iterator<Item = Result<HostRow, crate::CoreFault>> + 'a {
        use crate::scene_delta::StringProperty;
        let mut outlets = BTreeMap::new();
        reader.preorder(roots).map(move |mounted| {
            let (row, children) = mounted?;
            let node = self.record(row.id, row.number)?;
            let mut outlet = None;
            let mut key = None;
            if navigation {
                outlet = row
                    .layout
                    .and_then(|l| l.parent)
                    .and_then(|p| outlets.get(&p))
                    .copied();
                key = row
                    .properties
                    .owned(StringProperty::NavigationKey)?
                    .and_then(|s| s.parse().ok());
                if let Some(below) = row
                    .properties
                    .string(StringProperty::NavigationBack)
                    .map(|_| node)
                    .or(outlet)
                {
                    outlets.insert(row.id, below);
                }
            }
            Ok(HostRow {
                node,
                generation: row.mount_generation,
                children: self.numbers(reader, children)?,
                row,
                outlet,
                key,
            })
        })
    }
}

pub mod navigation;

const PUBLISHED_CHUNK: usize = 256;

/// Where each published row is among the published items. A host frame is in its parent's
/// space, so a row is published again only when its own record changes.
#[derive(Default, Clone)]
pub struct PublishedRows {
    chunks: Vec<Vec<Option<(u32, usize)>>>,
    overflow: BTreeMap<u64, usize>,
}
impl PublishedRows {
    pub fn insert(&mut self, id: SlotId, index: usize) {
        let c = (id.slot as usize) / PUBLISHED_CHUNK;
        let at = (id.slot as usize) % PUBLISHED_CHUNK;
        if c >= self.chunks.len() {
            self.chunks.resize_with(c + 1, Vec::new);
        }
        let chunk = &mut self.chunks[c];
        if at >= chunk.len() {
            chunk.resize(at + 1, None);
        }
        match chunk[at] {
            None => {
                if !self.overflow.is_empty() {
                    self.overflow.remove(&id.bits());
                }
                chunk[at] = Some((id.generation, index));
            }
            Some((g, _)) if g == id.generation => {
                chunk[at] = Some((id.generation, index));
            }
            Some(_) => {
                self.overflow.insert(id.bits(), index);
            }
        }
    }
    /// Where the row is among the published items.
    #[inline]
    pub fn index(&self, id: SlotId) -> Option<usize> {
        let c = (id.slot as usize) / PUBLISHED_CHUNK;
        let at = (id.slot as usize) % PUBLISHED_CHUNK;
        if let Some(Some((g, ix))) = self.chunks.get(c).and_then(|v| v.get(at)).copied() {
            if g == id.generation {
                return Some(ix);
            }
        }
        if self.overflow.is_empty() {
            return None;
        }
        self.overflow.get(&id.bits()).copied()
    }
    /// Move a published row to `index`; returns whether it was elsewhere.
    #[inline]
    pub fn place(&mut self, id: SlotId, index: usize) -> bool {
        let c = (id.slot as usize) / PUBLISHED_CHUNK;
        let at = (id.slot as usize) % PUBLISHED_CHUNK;
        if let Some(Some((g, ix))) = self.chunks.get_mut(c).and_then(|v| v.get_mut(at)) {
            if *g == id.generation {
                return core::mem::replace(ix, index) != index;
            }
        }
        if !self.overflow.is_empty() {
            return self
                .overflow
                .get_mut(&id.bits())
                .is_some_and(|at| core::mem::replace(at, index) != index);
        }
        false
    }
    /// Every published row, by slot, with its place. For a check that compares the whole
    /// index, surplus rows included.
    #[doc(hidden)]
    pub fn image(&self) -> Vec<(u64, usize)> {
        let mut rows = Vec::new();
        for (c, chunk) in self.chunks.iter().enumerate() {
            let base = (c * PUBLISHED_CHUNK) as u32;
            for (at, entry) in chunk.iter().enumerate() {
                if let Some((generation, ix)) = *entry {
                    rows.push((
                        SlotId {
                            slot: base + at as u32,
                            generation,
                        }
                        .bits(),
                        ix,
                    ));
                }
            }
        }
        rows.extend(self.overflow.iter().map(|(&k, &ix)| (k, ix)));
        rows.sort_unstable();
        rows
    }
    /// Forget a row no longer published.
    #[inline]
    pub fn remove(&mut self, id: SlotId) {
        let c = (id.slot as usize) / PUBLISHED_CHUNK;
        let at = (id.slot as usize) % PUBLISHED_CHUNK;
        if let Some(slot) = self.chunks.get_mut(c).and_then(|v| v.get_mut(at)) {
            if slot.is_some_and(|(g, _)| g == id.generation) {
                *slot = None;
                return;
            }
        }
        if !self.overflow.is_empty() {
            self.overflow.remove(&id.bits());
        }
    }
    /// Each updated row with its place.
    pub fn changes(
        &self,
        updates: Vec<crate::scene_delta::TextNode>,
    ) -> Result<Vec<(usize, crate::scene_delta::TextNode)>, crate::CoreFault> {
        (updates.into_iter())
            .map(|row| Ok((self.index(row.id).ok_or(crate::CoreFault::StaleSlot)?, row)))
            .collect()
    }
}
