//! A consumer's copy: the last revision it applied, never a model of its own. It applies a
//! revision whole or not at all; `read.rs` answers from what it applied.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
#[cfg(test)]
use crate::sides::decode;
use crate::sides::{decode_nodes, validate_sides, GoneSet, Pass};
#[path = "pixel_grid.rs"]
pub mod pixel_grid;
use crate::*;
#[cfg(exact_core_no_std)]
use alloc::collections::btree_map::Entry as MapEntry;
#[cfg(exact_core_no_std)]
pub(super) type IdMap<K, V> = alloc::collections::BTreeMap<K, V>;
#[cfg(not(exact_core_no_std))]
use std::collections::hash_map::Entry as MapEntry;
#[cfg(not(exact_core_no_std))]
pub(super) type IdMap<K, V> =
    std::collections::HashMap<K, V, std::hash::BuildHasherDefault<exact_schema::IdHasher>>;

/// A walk can stop where a previous walk already reached a root.
enum Ancestry {
    Leaf,
    Branch,
    SeenFrom(u32),
}

type Upserts = IdMap<u32, Ancestry>;

/// Test-only mutation seeds for W1 (refusal isolation) and W10 (excess work).
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ApplySeed {
    #[default]
    None,
    /// Reference clone path: clones every retained side table before mutating.
    CloneReference,
    CopySides,
    RebuildCoverage,
    /// Visit and reinstall all listed parent links.
    WalkUnchangedParents,
    /// Membership seed: tests each referring visit against the change's entry removals by a
    /// scan of the list, as the code before the removals were indexed did.
    ScanRemovals,
    /// Copy seed: clones only the retained text table.
    CopyTexts,
    /// Leave an outlet's top behind when its last visit leaves.
    KeepEmptyTop,
    /// Refusal seed: omits ahead-validation for `Label`, validating it mid-commit after `Text`.
    DeferLabelCheckToCommit,
}

#[cfg(not(test))]
pub(crate) type NavigationChanges = Vec<(Option<Entry>, Option<Entry>)>;
#[cfg(test)]
pub(crate) struct NavigationChanges {
    entries: Vec<(Option<Entry>, Option<Entry>)>,
    keep_empty_top: bool,
}

/// Dense node storage indexed by node id, avoiding sparse `Item`-sized hash buckets.
#[derive(Clone, Debug, Default)]
pub(crate) struct ItemStore {
    dense: Vec<Item>,
    index: IdMap<u32, u32>,
}

impl ItemStore {
    #[cfg(any(not(exact_core_no_std), test))]
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.dense.len()
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.dense.is_empty()
    }

    #[inline]
    pub(crate) fn get(&self, id: &u32) -> Option<&Item> {
        self.index.get(id).map(|&idx| &self.dense[idx as usize])
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn get_mut(&mut self, id: &u32) -> Option<&mut Item> {
        self.index.get(id).map(|&idx| &mut self.dense[idx as usize])
    }

    #[inline]
    pub(crate) fn contains_key(&self, id: &u32) -> bool {
        self.index.contains_key(id)
    }

    pub(crate) fn insert(&mut self, id: u32, item: Item) -> Option<Item> {
        match self.index.entry(id) {
            MapEntry::Occupied(e) => {
                Some(core::mem::replace(&mut self.dense[*e.get() as usize], item))
            }
            MapEntry::Vacant(e) => {
                let idx = self.dense.len() as u32;
                self.dense.push(item);
                e.insert(idx);
                None
            }
        }
    }

    pub(crate) fn reserve(&mut self, additional: usize) {
        self.dense.reserve(additional);
        #[cfg(not(exact_core_no_std))]
        self.index.reserve(additional);
    }

    pub(crate) fn remove(&mut self, id: &u32) -> Option<Item> {
        let idx = self.index.remove(id)? as usize;
        let removed = self.dense.swap_remove(idx);
        if let Some(moved) = self.dense.get(idx) {
            *self.index.get_mut(&moved.node.node).unwrap() = idx as u32;
        }
        Some(removed)
    }

    pub(crate) fn remove_many(&mut self, gone: &GoneSet) -> u32 {
        let mut inert = 0u32;
        if gone.len().saturating_mul(2) >= self.dense.len() && self.dense.len() > 32 {
            self.dense.retain(|item| {
                if gone.contains(item.node.node) {
                    inert += u32::from(item.node.flags & flag::AUTHOREDINERT != 0);
                    false
                } else {
                    true
                }
            });
            self.index.clear();
            for (idx, item) in self.dense.iter().enumerate() {
                self.index.insert(item.node.node, idx as u32);
            }
            return inert;
        }
        for &g in gone.iter() {
            if let Some(removed) = self.remove(&g) {
                inert += u32::from(removed.node.flags & flag::AUTHOREDINERT != 0);
            }
        }
        inert
    }

    pub(crate) fn replace_whole(&mut self, items: Vec<Item>) {
        self.index.clear();
        #[cfg(not(exact_core_no_std))]
        self.index.reserve(items.len());
        for (idx, item) in items.iter().enumerate() {
            self.index.insert(item.node.node, idx as u32);
        }
        self.dense = items;
    }

    pub(crate) fn maybe_shrink(&mut self) {
        if self.dense.is_empty() {
            if self.dense.capacity() > 0 {
                self.dense.shrink_to(0);
            }
        } else if self.dense.capacity() > 32
            && self.dense.len().saturating_mul(2).saturating_add(16) < self.dense.capacity()
        {
            self.dense.shrink_to(self.dense.len().saturating_add(self.dense.len() >> 2).max(16));
        }
        shrink_id_map(&mut self.index);
    }

    #[cfg(test)]
    pub(crate) fn keys(&self) -> impl Iterator<Item = &u32> + '_ {
        self.index.keys()
    }
}

impl core::ops::Index<&u32> for ItemStore {
    type Output = Item;

    #[inline]
    fn index(&self, id: &u32) -> &Self::Output {
        self.get(id).expect("no item found for node")
    }
}

#[cfg(test)]
impl PartialEq for ItemStore {
    fn eq(&self, other: &Self) -> bool {
        self.dense.len() == other.dense.len()
            && self.dense.iter().all(|item| other.get(&item.node.node) == Some(item))
    }
}

#[inline]
pub(super) fn shrink_id_map<K: Eq + core::hash::Hash, V>(map: &mut IdMap<K, V>) {
    #[cfg(not(exact_core_no_std))]
    if map.is_empty() {
        if map.capacity() > 0 {
            map.shrink_to(0);
        }
    } else if map.capacity() > 32 && map.len().saturating_mul(2).saturating_add(16) < map.capacity()
    {
        map.shrink_to(map.len().saturating_add(map.len() >> 2).max(16));
    }
    #[cfg(exact_core_no_std)]
    let _ = map;
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// The last applied revision's header; revision 0 before the first.
    pub header: Header,
    pub(crate) roots: Vec<u32>,
    pub(crate) items: ItemStore,
    /// Each non-root node's parent.
    pub(crate) parents: IdMap<u32, u32>,
    pub(crate) sides: Sides,
    /// The content nodes of entries covered by a later entry in their outlet: inert.
    pub(crate) covered: Ids,
    pub(crate) authored_inert: u32,
    pub(crate) modals: Ids,
    /// Navigation references, outlet order and sheet membership, allocated with the first entry.
    #[cfg(all(not(exact_core_no_std), any(not(target_os = "ios"), exact_native)))]
    pub(crate) entry_index: Option<Box<crate::entry_index::EntryIndex>>,
    /// Side rows touched or copied by delta applies in the selected development build.
    #[cfg(any(test, exact_canvas_measure))]
    pub copied_side_rows: usize,
    #[cfg(test)]
    pub(crate) work: crate::apply_work::Counter,
}

impl Snapshot {
    /// Apply a revision entirely or not at all: a change whose base is the held revision, or
    /// a whole snapshot newer than it.
    pub fn apply(&mut self, r: &Revision) -> Refusal {
        self.apply_inner(
            r,
            #[cfg(test)]
            ApplySeed::None,
        )
    }

    #[cfg(test)]
    pub(crate) fn apply_seeded(&mut self, r: &Revision, seed: ApplySeed) -> Refusal {
        if seed == ApplySeed::CloneReference {
            return self.apply_reference::<true, false>(r);
        }
        self.apply_inner(r, seed)
    }

    fn apply_inner(&mut self, r: &Revision, #[cfg(test)] seed: ApplySeed) -> Refusal {
        let (h, held, whole) = (&r.header, &self.header, r.header.whole != 0);
        if h.schema != SCHEMA {
            return Err(format!("schema {} is not {SCHEMA}; rebuild the host's readers", h.schema));
        }
        if held.revision == 0 && !whole {
            return Err("a change before any whole snapshot; publish whole first".into());
        }
        if held.revision != 0 && (h.session, h.generation) != (held.session, held.generation) {
            return Err("another session or generation's revision; restart this consumer".into());
        }
        if !(whole || h.base == held.revision) || h.revision <= held.revision {
            let (n, b, at) = (h.revision, h.base, held.revision);
            return Err(format!("revision {n} on base {b} does not follow the held {at}; publish against the last acknowledged"));
        }
        if whole && !r.removals.is_empty() {
            return Err("a whole snapshot removes nothing; send removals in a change".into());
        }
        let mut removal_mask = 0u64;
        for x in &r.removals {
            if Table::of(x.table).is_none() {
                return Err(format!("removes {} from table {}, which the scene does not name; rebuild the host's readers", x.key, x.table));
            }
            removal_mask |= Header::table_bit(x.table);
        }
        let empty_delta = !whole
            && h.roots as usize == self.roots.len()
            && r.children == self.roots
            && r.size() == size_of::<Header>() + size_of_val(r.children.as_slice());
        if empty_delta {
            self.header = *h;
            return Ok(());
        }
        // A side-only change can borrow the validated roots through both passes.
        let (roots, items) = if !whole
            && r.nodes.is_empty()
            && r.removals.is_empty()
            && h.roots as usize == self.roots.len()
            && r.children == self.roots
        {
            (None, Vec::new())
        } else {
            let (roots, items) = decode_nodes(r)?;
            (Some(roots), items)
        };
        let (present_mask, entries, utf8_str) = validate_sides(r)?;
        let gone = self.removed_nodes(&r.removals)?;
        let insertions = self.generations_check(&items, |n| gone.contains(n), whole)?;
        // A whole snapshot is checked and installed against an empty scene; a refusal puts the
        // held one back.
        let held = whole.then(|| core::mem::take(self));
        #[cfg(test)]
        if let Some(held) = &held {
            self.work = held.work.clone();
            self.sides.track_work(&self.work);
        }
        let result = self.change(
            r,
            (roots, items, present_mask, entries, utf8_str, insertions),
            &gone,
            removal_mask,
            #[cfg(test)]
            seed,
        );
        if let (Err(_), Some(held)) = (&result, held) {
            *self = held;
        }
        result
    }

    /// Check a decoded revision against what is held, then commit it: nothing held changes
    /// before every check has passed, and the commit moves the revision's rows in place.
    fn change(
        &mut self,
        r: &Revision,
        (new_roots, items, present_mask, entries, utf8_str, insertions): (
            Option<Vec<u32>>,
            Vec<Item>,
            u64,
            Rows<Entry>,
            Option<&str>,
            usize,
        ),
        gone: &GoneSet,
        removal_mask: u64,
        #[cfg(test)] seed: ApplySeed,
    ) -> Refusal {
        let h = &r.header;
        #[cfg(test)]
        let walk_all = seed == ApplySeed::WalkUnchangedParents;
        #[cfg(not(test))]
        let walk_all = false;
        let roots = new_roots.as_deref().unwrap_or(&self.roots);
        let active_mask = present_mask | removal_mask;
        let single_in_place = !walk_all
            && gone.is_empty()
            && roots == self.roots
            && items.len() == 1
            && self
                .items
                .get(&items[0].node.node)
                .is_some_and(|held| held.children == items[0].children);
        let mut upserts = Upserts::default();
        let parents = if single_in_place {
            IdMap::default()
        } else {
            #[cfg(not(exact_core_no_std))]
            if !items.is_empty() {
                upserts.reserve(items.len());
            }
            for i in &items {
                let path = if i.children.is_empty() { Ancestry::Leaf } else { Ancestry::Branch };
                if upserts.insert(i.node.node, path).is_some() {
                    return Err(format!("node {} has two records in one revision", i.node.node));
                }
            }
            let mut check = |walk| tree(self, roots, &items, &mut upserts, gone, walk);
            match check(walk_all) {
                Ok(parents) => parents,
                // A refusal names what a walk of every listed node names.
                Err(e) => return Err(check(true).err().unwrap_or(e)),
            }
        };
        let after =
            |n: u32| upserts.contains_key(&n) || (self.items.contains_key(&n) && !gone.contains(n));
        #[cfg(any(test, exact_canvas_measure))]
        let mut touched = 0usize;
        #[cfg(test)]
        let _copied = (seed == ApplySeed::CopySides).then(|| self.sides.clone());
        #[cfg(test)]
        let _texts = (seed == ApplySeed::CopyTexts).then(|| self.sides.texts.clone());
        let pass =
            |held: &mut Sides,
             commit: bool,
             #[cfg(any(test, exact_canvas_measure))] touched: &mut usize| {
                if active_mask == 0 {
                    return Ok(());
                }
                let mut pass = Pass {
                    held,
                    revision: r,
                    utf8_str,
                    removals: &r.removals,
                    removal_mask,
                    active_mask,
                    gone,
                    after: &after,
                    commit,
                    result: Ok(()),
                    #[cfg(any(test, exact_canvas_measure))]
                    touched,
                    #[cfg(test)]
                    defer_label: seed == ApplySeed::DeferLabelCheckToCommit,
                };
                each_side(&mut pass);
                pass.result
            };
        pass(
            &mut self.sides,
            false,
            #[cfg(any(test, exact_canvas_measure))]
            &mut touched,
        )?;
        if let Some(visit) = self.unbound_entry(
            &entries,
            &r.removals,
            removal_mask,
            gone,
            &upserts,
            &after,
            #[cfg(any(test, exact_canvas_measure))]
            &mut touched,
            #[cfg(test)]
            seed,
        ) {
            return Err(format!("entry {visit} names a node with no record; publish it"));
        }
        let entry_changes = self.navigation_changes(&entries, &r.removals, removal_mask);
        #[cfg(test)]
        let entry_changes =
            NavigationChanges { keep_empty_top: seed == ApplySeed::KeepEmptyTop, ..entry_changes };
        let _removed_reads = self.sides.remove_gone(gone);
        #[cfg(any(test, exact_canvas_measure))]
        {
            touched += _removed_reads;
        }
        pass(
            &mut self.sides,
            true,
            #[cfg(any(test, exact_canvas_measure))]
            &mut touched,
        )?;
        self.update_navigation(entry_changes);
        // A new generation may reuse the same parent link. Retire its old record in full.
        if !gone.is_empty() {
            self.authored_inert -= self.items.remove_many(gone);
            if gone.len().saturating_mul(2) >= self.parents.len() && self.parents.len() > 32 {
                self.parents.retain(|k, _| !gone.contains(*k) || upserts.contains_key(k));
            } else {
                for &g in gone.iter() {
                    if !upserts.contains_key(&g) {
                        self.parents.remove(&g);
                    }
                }
            }
        }
        if self.items.is_empty() && !items.is_empty() {
            self.authored_inert =
                items.iter().filter(|item| item.node.flags & flag::AUTHOREDINERT != 0).count()
                    as u32;
            self.items.replace_whole(items);
        } else {
            if insertions > 16 {
                self.items.reserve(insertions);
            }
            for item in items {
                self.put_item(item);
            }
        }
        #[cfg(test)]
        self.work.count(|work| work.parent_writes += parents.len());
        #[cfg(not(exact_core_no_std))]
        if insertions > 16 {
            self.parents.reserve(parents.len().min(insertions));
        }
        for (node, parent) in parents {
            if let Some(parent) = parent {
                self.parents.insert(node, parent);
            } else {
                self.parents.remove(&node);
            }
        }
        if !gone.is_empty() {
            self.items.maybe_shrink();
            shrink_id_map(&mut self.parents);
        }
        if let Some(roots) = new_roots {
            self.roots = roots;
        }
        self.header = *h;
        #[cfg(test)]
        if seed == ApplySeed::RebuildCoverage {
            self.cover_reference();
        }
        // Only a change's work is counted; a whole snapshot installs everything.
        #[cfg(any(test, exact_canvas_measure))]
        if h.whole == 0 {
            self.copied_side_rows += touched;
            #[cfg(test)]
            self.work.count(|work| work.side_rows += touched);
        }
        Ok(())
    }

    /// Smallest visit id of any post-apply `Entry` whose nonzero `node` or `outlet` has no node.
    #[allow(clippy::too_many_arguments)]
    fn unbound_entry(
        &self,
        new_entries: &Rows<Entry>,
        removals: &[Removal],
        removal_mask: u64,
        gone: &GoneSet,
        ids: &Upserts,
        after: &dyn Fn(u32) -> bool,
        #[cfg(any(test, exact_canvas_measure))] touched: &mut usize,
        #[cfg(test)] seed: ApplySeed,
    ) -> Option<u64> {
        let mut first = None::<u64>;
        let mut note = |visit: u64| first = Some(first.map_or(visit, |best| best.min(visit)));
        for (&visit, (e, _)) in new_entries {
            #[cfg(test)]
            self.work.count(|work| work.entry_reads += 1);
            #[cfg(any(test, exact_canvas_measure))]
            {
                *touched += 1;
            }
            if [e.node, e.outlet].iter().any(|&n| n != 0 && !after(n)) {
                note(visit);
                break;
            }
        }
        if self.sides.entries.is_empty() || gone.is_empty() {
            return first;
        }
        // The entries this change removes. A held entry that names a removed node must be among
        // them or sent again. They are indexed once, in the entry table's own map type, so each
        // test is one search and links no B-tree code the table does not already link.
        let mut removed = Rows::<Entry>::new();
        if removal_mask & Header::table_bit(Table::Entry as u32) != 0 {
            for r in removals {
                if r.table == Table::Entry as u32 {
                    removed.insert(r.key, Default::default());
                }
            }
        }
        #[cfg(test)]
        let scanned: Vec<u64> = removed.keys().copied().collect();
        let kept = |visit: &u64| {
            #[cfg(test)]
            if seed == ApplySeed::ScanRemovals {
                let at = scanned.iter().position(|v| v == visit);
                self.work.count(|work| work.removal_probes += at.map_or(scanned.len(), |i| i + 1));
                return at.is_none() && !new_entries.contains_key(visit);
            }
            #[cfg(test)]
            self.work.count(|work| work.removal_probes += 1);
            !removed.contains_key(visit) && !new_entries.contains_key(visit)
        };
        #[cfg(all(not(exact_core_no_std), any(not(target_os = "ios"), exact_native)))]
        if let Some(index) = &self.entry_index {
            for g in gone.iter().filter(|g| !ids.contains_key(g)) {
                for visit in index.referring(*g) {
                    #[cfg(test)]
                    self.work.count(|work| work.entry_reads += 1);
                    #[cfg(any(test, exact_canvas_measure))]
                    {
                        *touched += 1;
                    }
                    if kept(&visit) {
                        note(visit);
                        break;
                    }
                }
            }
        }
        // Portable Entry rows are also accepted in the core iOS / no_std catalogue.
        #[cfg(any(exact_core_no_std, all(target_os = "ios", not(exact_native))))]
        if let Some(visit) = self.held_unbound(gone, ids, kept) {
            note(visit);
        }
        first
    }

    /// The core iOS / no_std catalogue keeps no entry index, so it finds a held entry that names a
    /// removed node, and is neither removed nor sent again, by reading every held entry.
    #[cfg(any(test, exact_core_no_std, all(target_os = "ios", not(exact_native))))]
    fn held_unbound(
        &self,
        gone: &GoneSet,
        ids: &Upserts,
        kept: impl Fn(&u64) -> bool,
    ) -> Option<u64> {
        let (&visit, _) = self.sides.entries.iter().find(|&(visit, (entry, _))| {
            #[cfg(test)]
            self.work.count(|work| work.entry_reads += 1);
            [entry.node, entry.outlet]
                .iter()
                .any(|n| *n != 0 && gone.contains(*n) && !ids.contains_key(n))
                && kept(visit)
        })?;
        Some(visit)
    }

    pub(crate) fn navigation_changes(
        &self,
        incoming: &Rows<Entry>,
        removals: &[Removal],
        removal_mask: u64,
    ) -> NavigationChanges {
        let changes = navigation_changes(&self.sides.entries, incoming, removals, removal_mask);
        #[cfg(test)]
        let changes = NavigationChanges { entries: changes, keep_empty_top: false };
        changes
    }

    pub(crate) fn update_navigation(&mut self, changes: NavigationChanges) {
        #[cfg(test)]
        let NavigationChanges { entries: changes, keep_empty_top: _keep_empty_top } = changes;
        if changes.is_empty() {
            return;
        }
        if self.sides.entries.is_empty() {
            self.clear_navigation();
            return;
        }
        #[cfg(all(not(exact_core_no_std), any(not(target_os = "ios"), exact_native)))]
        self.entry_index.get_or_insert_with(Default::default).update(
            changes,
            &self.sides.entries,
            &mut self.covered,
            &mut self.modals,
            #[cfg(test)]
            _keep_empty_top,
        );
        #[cfg(any(exact_core_no_std, all(target_os = "ios", not(exact_native))))]
        self.cover_reference();
    }

    fn clear_navigation(&mut self) {
        #[cfg(all(not(exact_core_no_std), any(not(target_os = "ios"), exact_native)))]
        {
            self.entry_index = None;
        }
        self.covered.clear();
        self.modals.clear();
    }

    /// Whether this revision carries any authored inert flags.
    #[inline]
    pub fn has_authored_inert(&self) -> bool {
        self.authored_inert != 0
    }

    /// Whether this revision carries any platform-covered side rows.
    #[inline]
    pub fn has_covered(&self) -> bool {
        #[cfg(exact_native)]
        {
            !Covered::of(&self.sides).is_empty()
        }
        #[cfg(not(exact_native))]
        {
            false
        }
    }

    pub(crate) fn put_item(&mut self, item: Item) {
        let inert = item.node.flags & flag::AUTHOREDINERT != 0;
        let previous = self.items.insert(item.node.node, item);
        let was_inert = previous.is_some_and(|item| item.node.flags & flag::AUTHOREDINERT != 0);
        self.authored_inert = self.authored_inert - u32::from(was_inert) + u32::from(inert);
    }

    #[cfg(test)]
    pub(crate) fn remove_item(&mut self, id: &u32) -> Option<Item> {
        let previous = self.items.remove(id);
        self.authored_inert -= u32::from(
            previous.as_ref().is_some_and(|item| item.node.flags & flag::AUTHOREDINERT != 0),
        );
        previous
    }

    /// Advance a Canvas-only publication. The producer keeps the held root
    /// identities and sends no scene mutations with the drawing rows.
    #[cfg(exact_apple_canvas)]
    pub fn advance_drawing(&mut self, r: &Revision) -> Refusal {
        let h = &r.header;
        check_header(&self.header, h)?;
        let roots = h.roots as usize;
        if h.whole != 0
            || h.tables != 0
            || h.roots != self.header.roots
            || r.children.len() != roots
            || r.size() != size_of::<Header>() + size_of::<u32>() * roots
        {
            return Err(
                "a drawing-only publication changes the scene; apply its scene rows first".into()
            );
        }
        self.header = *h;
        Ok(())
    }

    /// The nodes a change removes, each held at the generation it names.
    fn removed_nodes(&self, removals: &[Removal]) -> Refused<GoneSet> {
        let mut nodes = Vec::with_capacity(removals.len());
        let mut seen: Option<IdMap<u32, ()>> = None;
        for r in removals.iter().filter(|r| r.table == Table::Node as u32) {
            let (node, generation) = (r.key as u32, (r.key >> 32) as u32);
            // Preserve wire order for the first refusal. Only an out-of-order
            // removal needs an index to detect nonadjacent duplicates.
            if seen.is_none() && nodes.last().is_some_and(|&last| node < last) {
                seen = Some(nodes.iter().map(|&id| (id, ())).collect());
            }
            let duplicate = match &mut seen {
                Some(set) => set.insert(node, ()).is_some(),
                None => nodes.last() == Some(&node),
            };
            let held = self.items.get(&node).is_some_and(|i| i.node.generation == generation);
            if !held || duplicate {
                return Err(format!("removes node {node} generation {generation}, which is not held; republish whole"));
            }
            nodes.push(node);
        }
        if seen.is_some() {
            nodes.sort_unstable();
        }
        Ok(GoneSet::from_sorted(nodes))
    }

    #[cfg(test)]
    fn removed(&self, removals: &[Removal]) -> Refused<Ids> {
        let mut gone = Ids::new();
        for r in removals.iter().filter(|r| r.table == Table::Node as u32) {
            let (node, generation) = (r.key as u32, (r.key >> 32) as u32);
            let held = self.items.get(&node).is_some_and(|i| i.node.generation == generation);
            if !held || !gone.insert(node) {
                return Err(format!("removes node {node} generation {generation}, which is not held; republish whole"));
            }
        }
        Ok(gone)
    }

    /// A node's generation never goes back. A greater one replaces the held node: a whole
    /// snapshot replaces everything, and a change removes the old node in the same revision.
    fn generations_check(
        &self,
        items: &[Item],
        is_gone: impl Fn(u32) -> bool,
        whole: bool,
    ) -> Refused<usize> {
        let mut insertions = items.len();
        for item in items {
            let n = &item.node;
            let Some(held) = self.items.get(&n.node).map(|i| i.node.generation) else {
                continue;
            };
            let (at, removed) = (n.generation, is_gone(n.node));
            insertions -= usize::from(!removed);
            if at < held || (removed && at == held) {
                return Err(format!("node {} generation {at} is stale against the held {held}; publish from the settled kernel", n.node));
            }
            if at > held && !removed && !whole {
                return Err(format!("node {} generation {at} replaces the held {held} without removing it; remove the old node in the same change", n.node));
            }
        }
        Ok(insertions)
    }

    #[cfg(test)]
    fn generations(&self, items: &[Item], gone: &Ids, whole: bool) -> Refusal {
        self.generations_check(items, |n| gone.contains(&n), whole).map(|_| ())
    }

    /// Covered content roots for a proposed set of retained entries. Predictive Back
    /// uses the same outlet, tab and modal rules as an applied revision.
    pub fn covered_entry_roots(entries: impl IntoIterator<Item = Entry>) -> Ids {
        let mut scene = Self::default();
        for entry in entries {
            scene.sides.entries.insert(entry.visit, (entry, String::new()));
        }
        scene.cover();
        scene.covered
    }

    /// In each outlet only the top entry takes input; the content of the others is covered.
    /// When the selected top has no outlet yet, its previous content stays inert until placement.
    pub(crate) fn cover(&mut self) {
        self.clear_navigation();
        if self.sides.entries.is_empty() {
            return;
        }
        #[cfg(all(not(exact_core_no_std), any(not(target_os = "ios"), exact_native)))]
        self.entry_index.get_or_insert_with(Default::default).update(
            self.sides.entries.values().map(|&(entry, _)| (None, Some(entry))),
            &self.sides.entries,
            &mut self.covered,
            &mut self.modals,
            #[cfg(test)]
            false,
        );
        #[cfg(any(exact_core_no_std, all(target_os = "ios", not(exact_native))))]
        self.cover_reference();
    }

    #[cfg(any(test, exact_core_no_std, all(target_os = "ios", not(exact_native))))]
    fn cover_reference(&mut self) {
        self.modals.clear();
        self.collect_coverage::<true>(true);
    }

    #[cfg(any(test, exact_core_no_std, all(target_os = "ios", not(exact_native))))]
    fn collect_coverage<const COUNT: bool>(&mut self, track_sheets: bool) {
        self.covered.clear();
        let (mut top, mut outlet_col) = (alloc::collections::BTreeMap::new(), (0u32, 0u32));
        let mut modal_top = None::<(u32, u32)>;
        #[cfg(exact_native)]
        let tabbed = self.sides.entries.values().any(|(entry, _)| {
            #[cfg(test)]
            if COUNT {
                self.work.count(|work| work.entry_reads += 1);
            }
            entry.stack().is_some()
        });
        #[cfg(exact_native)]
        let mut pending = false;
        for (e, _) in self.ordered_entries::<COUNT>(
            #[cfg(all(test, exact_native))]
            (None, false),
        ) {
            #[cfg(test)]
            if COUNT {
                self.work.count(|work| work.entry_reads += 1);
            }
            #[cfg(exact_native)]
            if tabbed {
                if e.stack().is_none() {
                    continue;
                }
                pending = e.outlet == 0;
            }
            let order = e.stack_order();
            if e.modal_group != 0 {
                let candidate = (e.modal_group, order);
                if modal_top.is_none_or(|top| candidate > top) {
                    modal_top = Some(candidate);
                }
            }
            outlet_col = coverage_partition(outlet_col, e);
            top.insert(outlet_col, order);
        }
        for (entry, _) in self.sides.entries.values() {
            #[cfg(test)]
            if COUNT {
                self.work.count(|work| work.entry_reads += 1);
            }
            if entry.node == 0 {
                continue;
            }
            let order = entry.stack_order();
            let covered = if let Some((top_group, top_order)) = modal_top {
                !(entry.modal_group == top_group && order == top_order)
            } else {
                top.get(&(entry.outlet, entry.column & 3)) != Some(&order)
            };
            #[cfg(exact_native)]
            let covered = covered || pending || (tabbed && entry.stack().is_none());
            if covered {
                self.covered.insert(entry.node);
            } else if track_sheets
                && (entry.modal_group != 0 || entry.presentation == Presentation::Sheet as u32)
            {
                self.modals.insert(entry.node);
            }
        }
    }
}

/// Check that each live node has one listing and reaches a root. Return changed
/// links, including promotions to roots. Keep out of line when linking both scene crates.
#[inline(never)]
fn tree(
    scene: &Snapshot,
    roots: &[u32],
    items: &[Item],
    upserts: &mut Upserts,
    gone: &GoneSet,
    walk_all: bool,
) -> Refused<IdMap<u32, Option<u32>>> {
    let (held_items, held_parents, held_roots) = (&scene.items, &scene.parents, &scene.roots);
    // A frame or flag edit leaves every edge in the validated tree intact.
    if !walk_all
        && gone.is_empty()
        && roots == held_roots
        && items
            .iter()
            .all(|i| held_items.get(&i.node.node).is_some_and(|h| h.children == i.children))
    {
        return Ok(IdMap::default());
    }
    // A root is a listing without a parent. A child of an unchanged parent
    // keeps its listing even when it also appears in an incoming list.
    #[derive(Default)]
    enum Listing {
        #[default]
        Missing,
        One(Option<u32>),
        Multiple,
    }
    impl Listing {
        fn add(&mut self, parent: Option<u32>) {
            *self = match self {
                Self::Missing => Self::One(parent),
                _ => Self::Multiple,
            };
        }
    }
    #[derive(Default)]
    struct Links {
        before: Listing,
        after: Listing,
        removed: bool,
    }
    let mut links = IdMap::<u32, Links>::default();
    #[cfg(not(exact_core_no_std))]
    links.reserve(items.len() + gone.len());
    for &c in held_roots {
        links.entry(c).or_default().before = Listing::One(None);
    }
    for &c in roots {
        links.entry(c).or_default().after.add(None);
    }
    for &p in gone.iter() {
        links.entry(p).or_default().removed = true;
        if !upserts.contains_key(&p) {
            for &c in &held_items[&p].children {
                links.entry(c).or_default().before = Listing::One(Some(p));
            }
        }
    }
    for item in items {
        let p = item.node.node;
        links.entry(p).or_default();
        let mut old = held_items.get(&p).map_or(&[][..], |i| i.children.as_slice());
        let mut new = item.children.as_slice();
        // Equal ends keep their held links. If one of those children occurs
        // elsewhere in the change, that link still counts as a listing.
        if !walk_all {
            let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
            old = &old[prefix..];
            new = &new[prefix..];
            let suffix = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
            old = &old[..old.len() - suffix];
            new = &new[..new.len() - suffix];
        }
        for &c in old {
            links.entry(c).or_default().before = Listing::One(Some(p));
        }
        for &c in new {
            links.entry(c).or_default().after.add(Some(p));
        }
    }
    #[cfg(test)]
    scene.work.count(|sample| sample.listings += links.len());
    let mut parents = IdMap::default();
    #[cfg(not(exact_core_no_std))]
    if walk_all || held_items.is_empty() || items.len() > 16 {
        parents.reserve(items.len());
    }
    let mut starts = Vec::new();
    let mut reparented = walk_all;
    let mut first = None;
    for (c, mut link) in links {
        let old_parent = match link.before {
            Listing::One(p) if !walk_all => p,
            _ => {
                #[cfg(test)]
                scene.work.count(|sample| sample.parent_reads += 1);
                held_parents.get(&c).copied()
            }
        };
        if matches!(link.before, Listing::Missing) && old_parent.is_some() {
            link.after.add(old_parent);
        }
        let incoming = upserts.get(&c);
        let held = incoming.is_none() && !link.removed && held_items.contains_key(&c);
        let fix = match (incoming.is_some() || held, link.after) {
            (true, Listing::Multiple) => {
                "is listed more than once; publish its old parent and list it once"
            }
            (true, Listing::One(p)) if held && old_parent != p => {
                "moved to another parent without its record; publish every moved node"
            }
            (true, Listing::One(p)) => {
                if walk_all || old_parent != p {
                    reparented |= old_parent.is_some() && p.is_some();
                    parents.insert(c, p);
                    if walk_all || (p.is_some() && matches!(incoming, Some(Ancestry::Branch))) {
                        starts.push(c);
                    }
                }
                continue;
            }
            (false, Listing::Missing) => continue,
            (true, Listing::Missing) => "has no parent and is not a root; publish every moved node",
            (false, _) => "is listed but has no record; publish it or its parent",
        };
        if first.is_none_or(|(id, _)| c < id) {
            first = Some((c, fix));
        }
    }
    if let Some((c, fix)) = first {
        return Err(format!("node {c} {fix}"));
    }
    // A cycle can use held links only if a held node gained a different parent.
    reparented |= held_roots.iter().any(|r| parents.contains_key(r));
    let parent = |n| {
        #[cfg(test)]
        scene.work.count(|sample| sample.parent_reads += 1);
        match parents.get(&n) {
            Some(p) => p.as_ref(),
            None if reparented => held_parents.get(&n),
            None => None,
        }
    };
    // Every new cycle crosses a changed edge with a non-leaf child. The held
    // tree was valid, so even a cycle through held links revisits an upsert.
    if walk_all {
        starts.sort_unstable();
        for path in upserts.values_mut() {
            *path = Ancestry::Branch;
        }
    }
    for c in starts {
        let mut at = c;
        loop {
            if let Some(path) = upserts.get_mut(&at) {
                if let Ancestry::SeenFrom(start) = path {
                    if *start == c {
                        return Err(format!("node {c} is its own ancestor; publish one tree"));
                    }
                    break;
                }
                *path = Ancestry::SeenFrom(c);
            }
            let Some(&p) = parent(at) else { break };
            at = p;
        }
    }
    Ok(parents)
}

/// The entry rows whose references or coverage a change alters, as (held, incoming) pairs.
/// Out of line for the same reason as [`tree`].
#[inline(never)]
fn navigation_changes(
    held: &Rows<Entry>,
    incoming: &Rows<Entry>,
    removals: &[Removal],
    removal_mask: u64,
) -> Vec<(Option<Entry>, Option<Entry>)> {
    let mut changes = Vec::new();
    if held.is_empty() && incoming.is_empty() {
        return changes;
    }
    for (&visit, &(new, _)) in incoming {
        #[cfg(test)]
        held.count(|sample| sample.entry_reads += 1);
        let old = held.get(&visit).map(|row| row.0);
        if old.map(entry_shape) != Some(entry_shape(new)) {
            changes.push((old, Some(new)));
        }
    }
    if removal_mask & Header::table_bit(Table::Entry as u32) != 0 {
        for removal in removals.iter().filter(|r| r.table == Table::Entry as u32) {
            #[cfg(test)]
            held.count(|sample| sample.entry_reads += 1);
            if !incoming.contains_key(&removal.key) {
                if let Some(&(old, _)) = held.get(&removal.key) {
                    changes.push((Some(old), None));
                }
            }
        }
    }
    changes
}

/// Fields that affect entry references or coverage. URL, route and Back guard can change alone.
fn entry_shape(entry: Entry) -> (u32, u32, u32, u32, u32, bool, bool) {
    #[cfg(exact_native)]
    let selected = entry.stack().is_some();
    #[cfg(not(exact_native))]
    let selected = false;
    (
        entry.stack_order(),
        entry.node,
        entry.outlet,
        entry.column & 3,
        entry.modal_group,
        entry.presentation == Presentation::Sheet as u32,
        selected,
    )
}

#[allow(dead_code, reason = "only used by the reference and no_std coverage path")]
fn coverage_partition(previous: (u32, u32), entry: &Entry) -> (u32, u32) {
    if entry.node != 0 || cfg!(exact_native) {
        (entry.outlet, entry.column & 3)
    } else {
        previous
    }
}

/// `Snapshot::apply`'s header checks, repeated for the selected product: a shared function
/// changed the code linked into products that present no canvas.
#[cfg(exact_apple_canvas)]
fn check_header(held: &Header, h: &Header) -> Refusal {
    let whole = h.whole != 0;
    if h.schema != SCHEMA {
        return Err(format!("schema {} is not {SCHEMA}; rebuild the host's readers", h.schema));
    }
    if held.revision == 0 && !whole {
        return Err("a change before any whole snapshot; publish whole first".into());
    }
    if held.revision != 0 && (h.session, h.generation) != (held.session, held.generation) {
        return Err("another session or generation's revision; restart this consumer".into());
    }
    if !(whole || h.base == held.revision) || h.revision <= held.revision {
        let (n, b, at) = (h.revision, h.base, held.revision);
        return Err(format!("revision {n} on base {b} does not follow the held {at}; publish against the last acknowledged"));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn a_retained_modal_seed_disagrees_after_the_sheet_closes() {
    let mut scene = Snapshot::default();
    scene.put_item(Item {
        node: Node { node: 1, flags: flag::AUTHOREDINERT, ..Node::default() },
        children: vec![2],
    });
    scene.put_item(Item { node: Node { node: 2, ..Node::default() }, children: vec![] });
    scene.parents.insert(2, 1);
    scene
        .sides
        .entries
        .insert(1, (Entry::new(1, 2, 1, 0, Presentation::Sheet as u32, 0, 0, 0), String::new()));
    scene.cover();
    assert!(!scene.inert(2), "open modal escapes");
    scene.sides.entries.clear();
    let mut seeded = scene.clone();
    seeded.collect_coverage::<false>(true);
    scene.cover();
    assert!(scene.inert(2), "closed modal inherits");
    assert_ne!(seeded.inert(2), scene.inert(2), "retained modal seed");
}

#[cfg(all(
    test,
    exact_scene_colours,
    not(any(exact_native, exact_typography, exact_scene_images, exact_vectors))
))]
#[path = "apply_bench_tests.rs"]
mod apply_bench;
#[cfg(test)]
#[path = "apply_growth_tests.rs"]
mod apply_growth_tests;
#[cfg(test)]
#[path = "apply_refusal_tests.rs"]
mod apply_refusal_tests;
#[cfg(test)]
#[path = "apply_tests.rs"]
mod apply_tests;
#[cfg(test)]
#[path = "snapshot_reference_tests.rs"]
mod snapshot_reference;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_effect_only_apply_copies_no_retained_rows() {
        for rows in [8u32, 64] {
            let children: Vec<u32> = (2..=rows + 1).collect();
            let mut items = vec![Item {
                node: Node { node: 1, generation: 1, ..Node::default() },
                children: children.clone(),
            }];
            let mut sides = Sides::default();
            for &id in &children {
                items.push(Item {
                    node: Node {
                        node: id,
                        kind: Kind::Text as u32,
                        generation: 1,
                        ..Node::default()
                    },
                    children: Vec::new(),
                });
                sides.texts.insert(
                    u64::from(id),
                    (Text { node: id, ..Text::default() }, "Retained".into()),
                );
            }
            let tables = Tables { roots: vec![1], items, sides };
            let mut producer = Producer::new(1, 1).unwrap();
            let initial = producer.walked(tables).unwrap().unwrap();
            let h = initial.header;
            producer
                .acknowledge(&Acknowledgement::new(h.session, h.revision, h.generation))
                .unwrap();
            let mut consumer = Snapshot::default();
            consumer.apply(&initial).unwrap();
            assert_eq!(consumer.sides.texts.len(), rows as usize);
            let effect = producer.effect_revision().unwrap();
            for seed_clone in [false, true] {
                let mut held = consumer.clone();
                let start = std::time::Instant::now();
                let seed = if seed_clone { ApplySeed::CloneReference } else { ApplySeed::None };
                held.reset_work();
                held.apply_seeded(&effect, seed).unwrap();
                let copied = held.work.finish().side_rows;
                println!(
                    "{rows} retained rows, clone seed {seed_clone}: {copied} copies in {:?}",
                    start.elapsed()
                );
                assert_eq!(copied == 0, !seed_clone);
                assert_eq!(held.header, effect.header);
                assert_eq!(held.sides.texts, consumer.sides.texts);
            }
        }
    }

    #[test]
    fn split_column_resize_delta_updates_coverage_and_matches_reference() {
        let header = |revision, whole| Header {
            schema: SCHEMA,
            session: 1,
            generation: 1,
            revision,
            base: revision - 1,
            whole,
            ..Header::default()
        };
        let items = [
            apply_tests::node_item(1, 1, 0., 0, vec![2, 3]),
            apply_tests::node_item(2, 1, 0., flag::PRESSABLE, vec![]),
            apply_tests::node_item(3, 1, 0., flag::PRESSABLE, vec![]),
        ];
        let refs: Vec<&Item> = items.iter().collect();
        let entry = |visit, node, order, column| {
            #[allow(unused_mut)]
            let mut e = Entry::new(visit, node, 1, order, Presentation::Push as u32, 0, 0, column);
            #[cfg(exact_native)]
            {
                e.presented_stack = 1;
            }
            e
        };
        // Compact width: both visits in column 0 -> node 2 is covered, node 3 takes input.
        let mut compact = Sides::default();
        compact.entries.insert(1, (entry(1, 2, 0, 0), "/".into()));
        compact.entries.insert(2, (entry(2, 3, 1, 0), "/folders/1".into()));
        let whole = encode(header(1, 1), &[1], &refs, &compact, vec![]).unwrap();
        let mut live = Snapshot::default();
        let mut reference = Snapshot::default();
        live.apply(&whole).unwrap();
        reference.apply_seeded(&whole, ApplySeed::CloneReference).unwrap();
        assert!(live.inert(2) && !live.takes_input(2));
        assert!(!live.inert(3) && live.takes_input(3));
        apply_tests::assert_snapshot_eq(&live, &reference, false, "compact whole");

        // Widen across split threshold: delta changes only visit 2's column (0 -> 1).
        let mut wide = Sides::default();
        wide.entries.insert(2, (entry(2, 3, 1, 1), "/folders/1".into()));
        let widen = encode(header(2, 0), &[1], &[], &wide, vec![]).unwrap();
        live.apply(&widen).unwrap();
        reference.apply_seeded(&widen, ApplySeed::CloneReference).unwrap();
        assert!(!live.inert(2) && live.takes_input(2), "column 0 must uncover on widen");
        assert!(!live.inert(3) && live.takes_input(3), "column 1 must take input");
        apply_tests::assert_snapshot_eq(&live, &reference, false, "widened delta");
        apply_tests::assert_entry_refs_consistent(&live, "widened delta");

        // Collapse back to compact: delta changes only visit 2's column (1 -> 0).
        let mut collapse_sides = Sides::default();
        collapse_sides.entries.insert(2, (entry(2, 3, 1, 0), "/folders/1".into()));
        let collapse = encode(header(3, 0), &[1], &[], &collapse_sides, vec![]).unwrap();
        live.apply(&collapse).unwrap();
        reference.apply_seeded(&collapse, ApplySeed::CloneReference).unwrap();
        assert!(live.inert(2) && !live.takes_input(2), "column 0 must re-cover on collapse");
        assert!(!live.inert(3) && live.takes_input(3));
        apply_tests::assert_snapshot_eq(&live, &reference, false, "collapsed delta");
        apply_tests::assert_entry_refs_consistent(&live, "collapsed delta");
    }

    #[test]
    fn modal_group_covers_all_split_columns_and_keeps_descendant_and_fullscreen_in_modals() {
        let header = |revision, whole| Header {
            schema: SCHEMA,
            session: 1,
            generation: 1,
            revision,
            base: revision - 1,
            whole,
            ..Header::default()
        };
        let items = [
            apply_tests::node_item(1, 1, 0., flag::AUTHOREDINERT, vec![2, 3, 4, 5, 6, 7, 8]),
            apply_tests::node_item(2, 1, 0., flag::PRESSABLE, vec![]),
            apply_tests::node_item(3, 1, 0., flag::PRESSABLE, vec![]),
            apply_tests::node_item(4, 1, 0., flag::PRESSABLE, vec![]),
            apply_tests::node_item(5, 1, 0., flag::PRESSABLE, vec![]),
            apply_tests::node_item(6, 1, 0., flag::PRESSABLE, vec![]),
            apply_tests::node_item(7, 1, 0., flag::PRESSABLE, vec![]),
            apply_tests::node_item(8, 1, 0., flag::PRESSABLE, vec![]),
        ];
        let refs: Vec<&Item> = items.iter().collect();
        let entry = |visit, node, order, pres, modal_group, column| {
            #[allow(unused_mut)]
            let mut e = Entry::new(visit, node, 1, order, pres as u32, 0, modal_group, column);
            #[cfg(exact_native)]
            {
                e.presented_stack = 1;
            }
            e
        };
        let mut sides = Sides::default();
        sides.entries.insert(1, (entry(1, 2, 0, Presentation::Push, 0, 0), "/".into()));
        sides.entries.insert(2, (entry(2, 3, 0, Presentation::Push, 0, 1), "/detail".into()));
        // Push a modal sheet (modal_group=3) over the 2-column split.
        sides.entries.insert(3, (entry(3, 4, 0, Presentation::Sheet, 3, 0), "/sheet".into()));
        #[cfg(exact_native)]
        {
            sides.covered.insert(6, (Covered::new(6, 1), String::new()));
            sides.tab_bars.insert(6, (TabBar::new(6, 1, 0, 0, 0, 1, 0), String::new()));
            sides.tab_bar_items.insert(7, (TabBarItem::new(7, 6, 0, 0), "Home\0house\0".into()));
        }
        let rev1 = encode(header(1, 1), &[1], &refs, &sides, vec![]).unwrap();
        let mut live = Snapshot::default();
        let mut reference = Snapshot::default();
        live.apply(&rev1).unwrap();
        reference.apply_seeded(&rev1, ApplySeed::CloneReference).unwrap();
        assert!(live.navigation_covered(2), "split col 0 covered by modal");
        assert!(live.navigation_covered(3), "split col 1 covered by modal");
        assert!(!live.inert(4) && live.takes_input(4), "sheet root escapes authored inert");
        #[cfg(exact_native)]
        assert!(
            !live.accepts_target(&Target::new(1, 7, 1)),
            "background tab bar blocked while modal root open"
        );
        apply_tests::assert_snapshot_eq(&live, &reference, false, "modal root over split");

        // Push a child route (/sheet/step2, presentation=Push, modal_group=3) inside the modal.
        let mut push_child = Sides::default();
        push_child
            .entries
            .insert(4, (entry(4, 5, 1, Presentation::Push, 3, 0), "/sheet/step2".into()));
        let rev2 = encode(header(2, 0), &[1], &[], &push_child, vec![]).unwrap();
        live.apply(&rev2).unwrap();
        reference.apply_seeded(&rev2, ApplySeed::CloneReference).unwrap();
        assert!(live.navigation_covered(2) && live.navigation_covered(3));
        assert!(live.navigation_covered(4), "sheet root covered by modal descendant");
        assert!(!live.inert(5) && live.takes_input(5), "pushed modal descendant escapes inert");
        assert!(live.modals.contains(&5), "modal descendant kept in Snapshot::modals");
        #[cfg(exact_native)]
        assert!(
            !live.accepts_target(&Target::new(2, 7, 1)),
            "background tab bar stays blocked on pushed modal descendant"
        );
        apply_tests::assert_snapshot_eq(&live, &reference, false, "modal child pushed");
        apply_tests::assert_entry_refs_consistent(&live, "modal child pushed");

        // Stack a second modal group (modal_group=5, order=0) on top of modal_group=3 (order=1):
        // the newer modal group must cover the older modal descendant even though its order resets to 0.
        let mut stacked_sides = Sides::default();
        stacked_sides
            .entries
            .insert(5, (entry(5, 8, 0, Presentation::FullScreen, 5, 0), "/full".into()));
        let rev3 = encode(header(3, 0), &[1], &[], &stacked_sides, vec![]).unwrap();
        live.apply(&rev3).unwrap();
        reference.apply_seeded(&rev3, ApplySeed::CloneReference).unwrap();
        assert!(live.navigation_covered(2) && live.navigation_covered(3));
        assert!(live.navigation_covered(4) && live.navigation_covered(5), "older modal covered");
        assert!(!live.inert(8) && live.modals.contains(&8), "stacked FullScreen enters modals");
        assert!(!live.modals.contains(&5), "older modal leaves modals");
        #[cfg(exact_native)]
        assert!(!live.accepts_target(&Target::new(3, 7, 1)));
        apply_tests::assert_snapshot_eq(&live, &reference, false, "stacked fullscreen modal");
        apply_tests::assert_entry_refs_consistent(&live, "stacked fullscreen modal");

        // Dismiss the stacked FullScreen modal: modal_group=3 descendant uncovers and takes input.
        let rev4 = encode(
            header(4, 0),
            &[1],
            &[],
            &Sides::default(),
            vec![Removal::new(5, Table::Entry as u32)],
        )
        .unwrap();
        live.apply(&rev4).unwrap();
        reference.apply_seeded(&rev4, ApplySeed::CloneReference).unwrap();
        assert!(
            live.navigation_covered(2) && live.navigation_covered(3) && live.navigation_covered(4)
        );
        assert!(!live.inert(5) && live.modals.contains(&5), "older modal descendant restored");
        apply_tests::assert_snapshot_eq(&live, &reference, false, "stacked modal dismissed");
        apply_tests::assert_entry_refs_consistent(&live, "stacked modal dismissed");

        // Dismiss remaining modal entries: both split columns uncover and TabBarItem accepts again.
        let rev5 = encode(
            header(5, 0),
            &[1],
            &[],
            &Sides::default(),
            vec![Removal::new(3, Table::Entry as u32), Removal::new(4, Table::Entry as u32)],
        )
        .unwrap();
        live.apply(&rev5).unwrap();
        reference.apply_seeded(&rev5, ApplySeed::CloneReference).unwrap();
        assert!(!live.navigation_covered(2) && !live.navigation_covered(3));
        assert!(live.modals.is_empty());
        apply_tests::assert_snapshot_eq(&live, &reference, false, "all modals dismissed");
        apply_tests::assert_entry_refs_consistent(&live, "all modals dismissed");
    }
}
