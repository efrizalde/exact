//! A revision built from a delta that creates, removes or moves nodes (LLP 1190 C9.2): the
//! records of the created subtrees, each changed parent with its child list, the rows the
//! delta updates and the navigation entries, against the last projection and without
//! walking it. The projection's items stay in preorder: each changed parent's run of
//! changed children is one splice of the items, and the rows after it move by its length.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::{BTreeMap, BTreeSet};
use exact_core::scene_delta::PendingChange;
use exact_core::scene_names::StagedNumbers;
use exact_scene::{Entry, Removal, Rows, Sides, Table};

/// Where an item of a splice's new run comes from.
enum Part {
    /// Held items, a moved child's whole subtree.
    Held(core::ops::Range<usize>),
    /// Adjacent created subtrees in the new preorder.
    Fresh(core::ops::Range<usize>),
}

/// One parent's run of changed children: the held items it replaces and its new parts.
struct Splice {
    at: usize,
    end: usize,
    /// The parent's depth: of two splices at one place, the deeper parent's comes first.
    depth: usize,
    parts: Vec<Part>,
    /// Each held part's range and its offset in the new run, by range.
    held: Vec<(usize, usize, usize)>,
}

/// One changed parent: its place, its new child order, and its run of changed children.
struct Run {
    x: SlotId,
    ix: usize,
    depth: usize,
    ids: Vec<SlotId>,
    /// Its splices: each gap between two children that stay, with its parts.
    splices: Vec<(usize, usize, Vec<Slot>)>,
}

/// A part of a run before its created children are projected.
enum Slot {
    Held(core::ops::Range<usize>),
    Created(SlotId),
    Fresh(core::ops::Range<usize>),
}

struct Fresh {
    id: SlotId,
    item: Item,
}

/// A structural revision's rows, held beside the last projection until it is published.
#[derive(Default)]
pub(crate) struct Built {
    numbers: StagedNumbers,
    splices: Vec<Splice>,
    fresh: Vec<Fresh>,
    /// Created nodes have distinct numbers. Project them into shared tables just as a whole walk does.
    fresh_rows: Option<Box<Sides>>,
    /// Each rebuilt held node: its place, number, record, and optional new child list.
    rebuilt: Vec<(usize, u32, Node, Option<Vec<u32>>)>,
    /// Side-row removals emitted while rebuilding held nodes, applied on install.
    rebuilt_removals: Vec<Removal>,
    /// Each removed node's place, number and record key.
    removed: Vec<(usize, u32, u64)>,
    entries: Rows<Entry>,
    /// Each node that becomes, stays or stops being a keyed node below an outlet.
    keyed: BTreeMap<u32, Option<(u64, u32)>>,
    /// Each created or removed node with a back action.
    backs: Vec<(u32, bool)>,
    /// The held records the revision carries, each with its place.
    items: Vec<(usize, Item)>,
    rows: Sides,
    removals: Vec<Removal>,
    /// Every held range a splice's run keeps, by its old place: start, end, the splice
    /// and the range's offset in that splice's run.
    held: Vec<(usize, usize, usize, usize)>,
    #[cfg(exact_native)]
    nav_updates: Vec<(u32, crate::native::NavUpdate)>,
    #[cfg(exact_native)]
    nav_unchanged: bool,
    #[cfg(exact_native)]
    dialog_updates: Vec<(u32, crate::native::DialogEntry)>,
    #[cfg(exact_native)]
    has_dialogs: bool,
    /// All menus of rebuilt and new nodes, including those unchanged on the wire.
    #[cfg(exact_native)]
    staged_menus: Option<Vec<exact_scene::ContextMenu>>,
    #[cfg(exact_native)]
    links: Option<exact_core_plan::native_tables::NativeTables>,
    #[cfg(test)]
    defects: Defects,
}

use exact_core::scene_delta::TextNode;
use exact_scene::Node;

impl Splice {
    fn new(at: usize, end: usize, depth: usize, slots: Vec<Slot>) -> Self {
        let mut parts = Vec::new();
        let mut held = Vec::new();
        let mut offset = 0;
        for slot in slots {
            match slot {
                Slot::Held(r) => {
                    held.push((r.start, r.end, offset));
                    offset += r.len();
                    parts.push(Part::Held(r));
                }
                Slot::Fresh(r) => {
                    offset += r.len();
                    if let Some(Part::Fresh(last)) = parts.last_mut() {
                        if last.end == r.start {
                            last.end = r.end;
                            continue;
                        }
                    }
                    parts.push(Part::Fresh(r));
                }
                Slot::Created(_) => unreachable!("each created child is projected"),
            }
        }
        held.sort_unstable();
        Self {
            at,
            end,
            depth,
            parts,
            held,
        }
    }
    /// How many held items the new run keeps.
    fn held(&self) -> usize {
        self.held.iter().map(|(a, b, _)| b - a).sum()
    }
    /// The new run's length.
    fn len(&self) -> usize {
        let len = |part: &Part| match part {
            Part::Held(r) | Part::Fresh(r) => r.len(),
        };
        self.parts.iter().map(len).sum()
    }
}

/// A region ends when the changes in length cancel. Only the final region
/// can resize the projection, and then it includes the shifted tail.
fn install_splices(
    items: &mut Vec<Item>,
    fresh: &mut [Fresh],
    mut splices: &[Splice],
) -> (Vec<SlotId>, impl Iterator<Item = usize>) {
    let mut placed = Vec::with_capacity(fresh.len());
    let mut regions = Vec::with_capacity(splices.len());
    while let Some(first) = splices.first() {
        let start = first.at;
        let (mut end, mut len, mut count) = (start, 0, 0);
        for s in splices {
            len += s.at - end + s.len();
            end = s.end;
            count += 1;
            if len == end - start {
                break;
            }
        }
        if len != end - start {
            len += items.len() - end;
            end = items.len();
        }
        let mut run = Vec::with_capacity(len);
        let mut cursor = start;
        for s in &splices[..count] {
            run.extend(items[cursor..s.at].iter_mut().map(core::mem::take));
            for part in &s.parts {
                match part {
                    Part::Held(r) => run.extend(items[r.clone()].iter_mut().map(core::mem::take)),
                    Part::Fresh(r) => {
                        for f in &mut fresh[r.clone()] {
                            placed.push(f.id);
                            run.push(core::mem::take(&mut f.item));
                        }
                    }
                }
            }
            cursor = s.end;
        }
        run.extend(items[cursor..end].iter_mut().map(core::mem::take));
        regions.push((start..end, run));
        splices = &splices[count..];
    }
    // A moved child can come from another region. Take all sources before
    // writing any destination, then reuse each range to index its new rows.
    for (range, run) in &mut regions {
        let end = range.start + run.len();
        if run.len() == range.len() {
            items[range.clone()].swap_with_slice(run);
        } else {
            items.splice(range.clone(), core::mem::take(run));
        }
        range.end = end;
    }
    (placed, regions.into_iter().flat_map(|(range, _)| range))
}

impl Built {
    /// Index every held range by its old place, once the splices are in order.
    fn index_held(&mut self) {
        self.held = (self.splices.iter().enumerate())
            .flat_map(|(j, s)| s.held.iter().map(move |&(a, b, o)| (a, b, j, o)))
            .collect();
        self.held.sort_unstable();
    }
    /// The splice whose run keeps the held item at `i`, and its offset in that run.
    fn holder(&self, i: usize) -> Option<(usize, usize)> {
        let at = self.held.partition_point(|&(start, ..)| start <= i);
        let &(start, end, j, offset) = self.held.get(at.checked_sub(1)?)?;
        (i < end).then_some((j, offset + i - start))
    }
    /// Whether the held item at `i` is replaced and kept by no run.
    fn drops(&self, i: usize) -> bool {
        // Splices do not overlap, and of two at one place the first is empty.
        let at = self.splices.partition_point(|s| s.at <= i);
        let within = at.checked_sub(1).is_some_and(|j| i < self.splices[j].end);
        within && self.holder(i).is_none()
    }
    /// A held item's place in the new preorder: a kept item sits in the run that keeps
    /// it, which sits before the held item at its start, after any splice at the same
    /// place that comes before it; any other keeps its own.
    fn place(&self, i: usize) -> (usize, usize, usize) {
        match self.holder(i) {
            Some((j, offset)) => (2 * self.splices[j].at, j, offset),
            None => (2 * i + 1, 0, 0),
        }
    }
    /// A run of created items is contiguous in the new preorder. A moved
    /// subtree between two such runs contributes its entire width.
    fn fresh_runs(&self, mut visit: impl FnMut((usize, usize, usize), core::ops::Range<usize>)) {
        for (j, splice) in self.splices.iter().enumerate() {
            let mut offset = 0;
            for part in &splice.parts {
                match part {
                    Part::Fresh(r) => {
                        visit((2 * splice.at, j, offset), r.clone());
                        offset += r.len();
                    }
                    Part::Held(r) => offset += r.len(),
                }
            }
        }
    }

    /// Only the rebuilt items can be out of order. Merge them at run
    /// boundaries because a fresh run contains no held item.
    fn ordered_items(&self) -> Vec<&Item> {
        let mut held: Vec<_> = self
            .items
            .iter()
            .map(|(i, item)| (self.place(*i), item))
            .collect();
        held.sort_unstable_by_key(|entry| entry.0);
        let mut held = held.into_iter().peekable();
        let mut items = Vec::with_capacity(self.items.len() + self.fresh.len());
        self.fresh_runs(|place, range| {
            while let Some((_, item)) = held.next_if(|(p, _)| *p < place) {
                items.push(item);
            }
            items.extend(self.fresh[range].iter().map(|f| &f.item));
        });
        items.extend(held.map(|(_, item)| item));
        items
    }

    /// The revision's change: the records in the new preorder, the side rows, and the
    /// removals, nodes in held preorder first, then by table and key, as the comparison of
    /// whole projections orders them.
    #[cfg(not(exact_native))]
    pub(crate) fn change(&mut self) -> publisher::Change<'_> {
        let (items, rows, removals) = self.build_delta_parts();
        publisher::Change {
            items,
            rows,
            removals,
        }
    }

    #[cfg(exact_native)]
    pub(crate) fn stage_nav(
        &mut self,
        last: &Projection,
        pushed: &BTreeSet<u64>,
        plan: &exact_plan::Plan,
        scene: &exact_scene::Snapshot,
    ) -> bool {
        let Some(nav) = &last.nav else { return false };
        if !self.rows.entries.is_empty()
            || !self.backs.is_empty()
            || self.removals.iter().any(|r| r.table == Table::Entry as u32)
        {
            return false;
        }
        let has_tab_routes = plan.routes.iter().filter(|r| r.tab).nth(1).is_some();
        let rebuilt: Vec<u32> = self.rebuilt.iter().map(|&(_, n, ..)| n).collect();
        self.nav_unchanged = nav.unchanged(
            &self.removed,
            &rebuilt,
            &self.nav_updates,
            pushed,
            has_tab_routes,
            &last.tables.sides,
            scene,
        );
        self.nav_unchanged
    }

    /// Every changed parent is rebuilt, so checking the held paths covers
    /// inserts inside a dialog as well as edits and removals.
    #[cfg(exact_native)]
    pub(crate) fn stage_menus(&mut self, last: &Projection, scene: &exact_scene::Snapshot) -> bool {
        let dialogs = &last.dialogs;
        if self
            .removed
            .iter()
            .any(|&(_, n, _)| !dialogs.independent(scene, n, None))
        {
            return false;
        }
        let mut resolved = Vec::new();
        for (node, entry) in &self.dialog_updates {
            if !dialogs.independent(scene, *node, Some(entry)) {
                return false;
            }
            if let Some(menu) = dialogs.menu_for(scene, *node, entry) {
                side(&mut self.rows, menu);
                resolved.push(menu);
            }
        }
        self.staged_menus = Some(resolved);
        // The per-node diff ran before menu targets were resolved.
        let menus = &mut self.rows.context_menus;
        self.rebuilt_removals.retain(|r| {
            let replaced = r.table == Table::ContextMenu as u32 && menus.contains_key(&r.key);
            if replaced && menus.get(&r.key) == last.tables.sides.context_menus.get(&r.key) {
                menus.remove(&r.key);
            }
            !replaced
        });
        true
    }

    /// Direct delta parts for `walk_native` when no native chrome/composition overlays apply
    /// (`LLP 1250.003` D1: eliminates double `Tables::clone` and `placed()` full-scene maps).
    #[cfg(exact_native)]
    #[allow(clippy::type_complexity)]
    pub(crate) fn native_change(&mut self) -> (Vec<&Item>, Sides, Vec<Removal>) {
        self.build_delta_parts()
    }

    /// The native producer returns the upserts after validation. They contain
    /// every created row and rebuilt side upsert.
    #[cfg(exact_native)]
    pub(crate) fn retain_native_rows(&mut self, rows: Sides) {
        self.fresh_rows = None;
        self.rows = rows;
    }

    #[allow(clippy::type_complexity)]
    fn build_delta_parts(&mut self) -> (Vec<&Item>, Sides, Vec<Removal>) {
        #[cfg(exact_native)]
        let mut rows = core::mem::take(&mut self.rows);
        #[cfg(not(exact_native))]
        let mut rows = self.rows.clone();
        if let Some(fresh) = self.fresh_rows.as_deref_mut() {
            #[cfg(exact_native)]
            let created = core::mem::take(fresh);
            #[cfg(not(exact_native))]
            let created = fresh.clone();
            crate::carried::merge_sides(&mut rows, created);
        }
        let mut sides = core::mem::take(&mut self.removals);
        sides.extend(self.rebuilt_removals.iter().copied());
        helpers::sort_removals(&mut sides);
        let mut removals = Vec::with_capacity(self.removed.len() + sides.len());
        removals.extend(
            self.removed
                .iter()
                .map(|&(_, _, k)| Removal::new(k, Table::Node as u32)),
        );
        removals.extend(sides);
        (self.ordered_items(), rows, removals)
    }

    /// Install the revision's rows in the last projection once it is published: the host
    /// numbers, the rebuilt and removed rows, each splice, and the place of
    /// every row a splice moved.
    pub(crate) fn install(
        mut self,
        core: &exact_core::CoreSession,
        numbers: &mut NodeNumbers,
        last: &mut Projection,
        #[cfg(exact_native)] pushed: &BTreeSet<u64>,
    ) -> Result<(), String> {
        numbers.install(self.numbers).map_err(fault)?;
        let tables = &mut last.tables;
        for (i, _, record, children) in self.rebuilt {
            tables.items[i].node = record;
            if let Some(children) = children {
                tables.items[i].children = children;
            }
        }
        for r in self.rebuilt_removals {
            crate::carried::remove_table_key(&mut tables.sides, r.table, r.key);
        }
        match self.removed.as_slice() {
            [] => {}
            [(_, node, _)] => remove_rows(&mut tables.sides, *node),
            removed => {
                tables
                    .sides
                    .remove_nodes(&removed.iter().map(|&(_, n, _)| n).collect());
            }
        }
        for &(i, node, _) in &self.removed {
            let id = numbers.id(node).ok_or("a removed number names no node")?;
            debug_assert_eq!(last.rows.index(id), Some(i));
            #[cfg(test)]
            if self.defects.stale_index {
                continue;
            }
            last.rows.remove(id);
        }
        for (node, keyed) in self.keyed {
            last.keyed.put(node, keyed);
        }
        for (node, back) in self.backs {
            if back {
                last.keyed.backs.insert(node);
            } else {
                last.keyed.backs.remove(&node);
            }
        }
        crate::carried::merge_sides(&mut tables.sides, self.rows);
        if let Some(rows) = self.fresh_rows {
            crate::carried::merge_sides(&mut tables.sides, *rows);
        }
        tables.sides.entries = self.entries;
        let (placed, visits) = install_splices(&mut tables.items, &mut self.fresh, &self.splices);
        let mut placed = placed.into_iter().peekable();
        let (mut shifted, mut visited) = (0, 0);
        for i in visits {
            visited += 1;
            let n = tables.items[i].node.node;
            let id = numbers.id(n).ok_or("a published number names no node")?;
            if placed.next_if_eq(&id).is_some() {
                last.rows.insert(id, i);
            } else {
                #[cfg(test)]
                if self.defects.unshifted {
                    continue;
                }
                shifted += u64::from(last.rows.place(id, i));
            }
        }
        if placed.next().is_some() {
            return Err("a created node was not placed among the items".into());
        }
        core.table_work().count(|c| {
            c.positions_shifted += shifted;
            c.positions_visited += visited;
        });
        #[cfg(exact_native)]
        {
            if let Some(nav) = &mut last.nav {
                for &(_, node, _) in &self.removed {
                    nav.remove(node);
                }
                for (node, update) in self.nav_updates {
                    nav.apply(node, update);
                }
                if !self.nav_unchanged {
                    nav.publish(&core.reader(), numbers, &mut last.tables.sides, pushed)?;
                }
            }
            if self.has_dialogs {
                for &(_, node, _) in &self.removed {
                    last.dialogs.remove(node);
                }
                for (node, entry) in self.dialog_updates {
                    last.dialogs.apply(node, entry);
                }
                if let Some(menus) = self.staged_menus {
                    menus
                        .into_iter()
                        .for_each(|menu| side(&mut last.tables.sides, menu));
                } else {
                    last.dialogs.publish(
                        &mut last.tables,
                        self.links,
                        numbers,
                        &last.rows,
                        &core.reader(),
                    )?;
                }
            }
        }
        Ok(())
    }
}

impl<const SELECT: u32> Sites<SELECT> {
    #[cfg(exact_native)]
    pub(super) fn has_press(&self, core: &exact_core::CoreSession, slot: SlotId) -> bool {
        self.site(core, slot).is_some_and(|(_, site)| site.press)
    }

    pub(super) fn guards_back(
        &self,
        core: &exact_core::CoreSession,
        slot: SlotId,
        allow_pop: bool,
    ) -> bool {
        self.site(core, slot).is_some_and(|(_, site)| {
            site.press && (!self.uikit || !allow_pop || !site.plain_back(&self.plan))
        })
    }

    #[cfg(exact_tier2_text)]
    pub(super) fn with_text_ancestors(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        mut updates: Vec<TextNode>,
    ) -> Vec<TextNode> {
        let reader = core.reader();
        let mut extras: Vec<TextNode> = Vec::new();
        for row in &updates {
            let mut cur = row.layout.and_then(|l| l.parent);
            while let Some(pid) = cur {
                if !self.site(core, pid).is_some_and(|(k, _)| k == Kind::Text) {
                    break;
                }
                let Some(prow) = reader.get(pid) else { break };
                cur = prow.layout.and_then(|l| l.parent);
                if !updates.iter().any(|u| u.id == pid) && !extras.iter().any(|u| u.id == pid) {
                    extras.push(prow);
                }
            }
        }
        updates.extend(extras);
        updates
    }

    /// The revision `change` makes against `last`, or `None` for a change only a walk can
    /// publish, which the take then builds from the whole projection and counts: a node
    /// moved to another parent; a changed parent inside another parent's run (moved or
    /// removed with it); two runs that overlap, or at one place unless the first is an
    /// insertion at the end of a deeper parent's children; a created subtree holding a
    /// node the delta did not create; a back action added to or removed from a node that
    /// stays. New host numbers are staged in the order the walk issues them.
    pub(crate) fn structure(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        numbers: &NodeNumbers,
        last: &Projection,
        change: PendingChange,
        entries: &Rows<Entry>,
    ) -> Result<Option<Built>, String> {
        let reader = core.reader();
        let held = &last.tables.items;
        let dedup = |mut v: Vec<SlotId>| {
            v.sort_unstable();
            v.dedup();
            v
        };
        let (created, removed) = (dedup(change.created), dedup(change.removed));
        let is_created = |id: &SlotId| created.binary_search(id).is_ok();
        let is_removed = |id: &SlotId| removed.binary_search(id).is_ok();
        let at = |id: SlotId| {
            last.rows
                .index(id)
                .ok_or("a changed node was never published")
        };
        let id_of = |n: u32| numbers.id(n).ok_or("a published number names no node");
        // The end of a held subtree: one past its last descendant.
        let end = |n: u32| -> Result<usize, String> {
            let mut i = at(id_of(n)?)?;
            while let Some(&c) = held[i].children.last() {
                i = at(id_of(c)?)?;
            }
            Ok(i + 1)
        };
        let depth = |mut x: SlotId| {
            let mut d = 0;
            while let Some(id) = reader.get(x).and_then(|r| r.layout?.parent) {
                d += 1;
                x = id;
            }
            d
        };
        let mut staged = StagedNumbers::default();
        let mut built = Built {
            fresh: Vec::with_capacity(created.len()),
            rebuilt: Vec::with_capacity(change.updated.len() + change.parents.len()),
            removed: Vec::with_capacity(removed.len()),
            entries: entries.clone(),
            #[cfg(exact_native)]
            has_dialogs: SELECT & exact_core_plan::PROPERTY_WORDS != 0 && self.dialogs,
            #[cfg(exact_native)]
            links: self.native.copied(),
            #[cfg(test)]
            defects: self.defects,
            ..Built::default()
        };
        // A child holding another changed parent must stay outside its parent's splices.
        let mut holds_change = BTreeSet::new();
        if change.parents.len() > 1 {
            for &parent in &change.parents {
                let mut next = Some(parent);
                while let Some(id) = next {
                    if !holds_change.insert(id) {
                        break;
                    }
                    next = reader.get(id).and_then(|r| r.layout?.parent);
                }
            }
        }
        // Each changed parent's run, found with provisional numbers: a number staged for a
        // created node never equals a held one, and the held ones are the numbers' values.
        let mut provisional = StagedNumbers::default();
        let mut runs: Vec<Run> = Vec::with_capacity(change.parents.len());
        for &x in &change.parents {
            let ix = at(x)?;
            let order = reader.child_order(x);
            let ids: Vec<SlotId> = (0..order.len()).filter_map(|i| order.get(i)).collect();
            let new = ids
                .iter()
                .map(|&c| numbers.stage(&reader, &mut provisional, c))
                .collect::<Result<Vec<u32>, _>>()
                .map_err(fault)?;
            let old = &held[ix].children;
            let k = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
            let rest = old.len().min(new.len()) - k;
            let m = (old.iter().rev().zip(new.iter().rev()))
                .take(rest)
                .take_while(|(a, b)| a == b)
                .count();
            let gone = &old[k..old.len() - m];
            let came = &ids[k..ids.len() - m];
            let came_numbers = &new[k..new.len() - m];
            let mut splices = Vec::new();
            if !(gone.is_empty() && came.is_empty()) {
                let (places, cuts) = if came.iter().all(is_created) {
                    for &g in gone {
                        if !is_removed(&id_of(g)?) {
                            return Ok(None);
                        }
                    }
                    (Vec::new(), alloc::vec![(came.len(), gone.len())])
                } else {
                    let was: BTreeMap<u32, usize> =
                        gone.iter().enumerate().map(|(i, &g)| (g, i)).collect();
                    let places: Vec<Option<usize>> =
                        came_numbers.iter().map(|n| was.get(n).copied()).collect();
                    let weight = |i: usize| {
                        if holds_change.contains(&came[i]) {
                            came.len() as u64 + 1
                        } else {
                            1
                        }
                    };
                    #[allow(unused_mut)]
                    let mut stays = heaviest_increasing(&places, weight, gone.len());
                    #[cfg(test)]
                    if self.defects.one_splice {
                        stays.fill(false);
                    }
                    let mut cuts: Vec<(usize, usize)> = places
                        .iter()
                        .enumerate()
                        .filter(|&(i, _)| stays[i])
                        .map(|(i, p)| (i, p.expect("a child that stays was held")))
                        .collect();
                    cuts.push((came.len(), gone.len()));
                    (places, cuts)
                };
                let (mut c0, mut g0) = (0, 0);
                for (c1, g1) in cuts {
                    let (gap, segment) = (&gone[g0..g1], c0..c1);
                    (c0, g0) = (c1 + 1, g1 + 1);
                    if gap.is_empty() && segment.is_empty() {
                        continue;
                    }
                    let (at_, end_) = match (gap.first(), gap.last()) {
                        (Some(&first), Some(&last_)) => (at(id_of(first)?)?, end(last_)?),
                        _ if segment.start > 0 || k > 0 => {
                            let before = if segment.start == 0 {
                                old[k - 1]
                            } else {
                                came_numbers[segment.start - 1]
                            };
                            let e = end(before)?;
                            (e, e)
                        }
                        _ => (ix + 1, ix + 1),
                    };
                    let mut parts = Vec::with_capacity(segment.len());
                    for i in segment {
                        let (c, n) = (came[i], came_numbers[i]);
                        if is_created(&c) {
                            parts.push(Slot::Created(c));
                        } else if places.get(i).copied().flatten().is_some() {
                            parts.push(Slot::Held(at(c)?..end(n)?));
                        } else {
                            return Ok(None);
                        }
                    }
                    splices.push((at_, end_, parts));
                }
            }
            runs.push(Run {
                x,
                ix,
                depth: if change.parents.len() > 1 {
                    depth(x)
                } else {
                    0
                },
                ids,
                splices,
            });
        }
        let mut spans: Vec<(usize, core::cmp::Reverse<usize>, usize)> = (runs.iter())
            .flat_map(|r| (r.splices.iter()).map(|&(a, e, _)| (a, core::cmp::Reverse(r.depth), e)))
            .collect();
        spans.sort_unstable();
        // Of two runs at one place, the first must be an insertion at the end of a deeper
        // parent's children, whose subtree ends where the other run begins; any other pair
        // at one place, or overlapping, only a walk orders.
        let unordered = |w: &[(usize, core::cmp::Reverse<usize>, usize)]| {
            w[0].2 > w[1].0 || (w[0].0 == w[1].0 && (w[0].2 != w[0].0 || w[0].1 >= w[1].1))
        };
        if spans.windows(2).any(unordered) {
            return Ok(None);
        }
        // A changed parent inside another parent's run is moved or removed with it, and its
        // own run's place is in the moved items: only a walk places it.
        for r in &runs {
            let i = spans.partition_point(|&(a, ..)| a <= r.ix);
            if i > 0 && r.ix < spans[i - 1].2 {
                return Ok(None);
            }
        }
        // Stage the numbers as the walk issues them, a node's children when it is visited in
        // the new preorder: no changed parent is in a run, so a parent's place is its held
        // index, and a created child's is its run's, after every held item before the run.
        type Event = ((usize, usize, usize), usize, Option<(usize, usize)>);
        let mut events: Vec<Event> = Vec::new();
        for (r, run) in runs.iter().enumerate() {
            events.push(((2 * run.ix + 1, 0, 0), r, None));
            for (si, (at_, _, parts)) in run.splices.iter().enumerate() {
                for (j, p) in parts.iter().enumerate() {
                    if matches!(p, Slot::Created(_)) {
                        events.push(((2 * at_, usize::MAX - run.depth, j + 1), r, Some((si, j))));
                    }
                }
            }
        }
        events.sort_unstable();
        #[cfg(test)]
        if self.defects.misnumbered {
            let reused = events.iter().filter_map(|(_, r, part)| {
                let (si, j) = (*part)?;
                match runs[*r].splices[si].2[j] {
                    Slot::Created(c) if c.generation > 0 => Some(c),
                    _ => None,
                }
            });
            seed_misnumbered(&reader, &mut staged, reused)?;
        }
        // Stage retirements before new keys and back actions can reuse their numbers.
        for &r in &removed {
            let i = at(r)?;
            let node = held[i].node.node;
            built.removed.push((i, node, held[i].node.key()));
            if last.keyed.nodes.contains_key(&node) {
                built.keyed.insert(node, None);
            }
            if last.keyed.backs.contains(&node) {
                built.backs.push((node, false));
            }
        }
        let mut parents: Vec<(SlotId, Vec<u32>)> = Vec::with_capacity(runs.len());
        for (_, r, part) in events {
            let run = &mut runs[r];
            let Some((si, j)) = part else {
                let new = run
                    .ids
                    .iter()
                    .map(|&c| numbers.stage(&reader, &mut staged, c))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(fault)?;
                parents.push((run.x, new));
                continue;
            };
            let parts = &mut run.splices[si].2;
            let Slot::Created(c) = parts[j] else {
                unreachable!("an event names a created child")
            };
            let n = numbers.stage(&reader, &mut staged, c).map_err(fault)?;
            match self.created(core, numbers, &mut staged, &created, c, n, &mut built)? {
                Some(f) => parts[j] = Slot::Fresh(f),
                None => return Ok(None),
            }
        }
        for run in runs {
            for (at_, end_, slots) in run.splices {
                built.splices.push(Splice::new(at_, end_, run.depth, slots));
            }
        }
        built
            .splices
            .sort_by_key(|s| (s.at, core::cmp::Reverse(s.depth)));
        built.index_held();
        // Every held item a splice drops is a removed node, and every removed node is one.
        let replaced: usize = built.splices.iter().map(|s| s.end - s.at).sum();
        let dropped = replaced - built.splices.iter().map(Splice::held).sum::<usize>();
        if dropped != removed.len() || built.removed.iter().any(|&(i, ..)| !built.drops(i)) {
            return Ok(None);
        }
        built.removed.sort_unstable();
        let mut rows = last.rows.changes(change.updated).map_err(fault)?;
        rows.sort_unstable_by_key(|(_, row)| row.id);
        let updated = rows.len();
        for &(x, _) in &parents {
            if rows[..updated]
                .binary_search_by_key(&x, |(_, row)| row.id)
                .is_err()
            {
                let row = reader.get(x).ok_or("a changed parent is not mounted")?;
                rows.push((at(x)?, row));
            }
        }
        #[cfg(test)]
        if self.rebuild_siblings {
            for &(x, _) in &parents {
                let order = reader.child_order(x);
                for c in (0..order.len()).filter_map(|i| order.get(i)) {
                    if let (false, Some(row), Ok(i)) = (is_created(&c), reader.get(c), at(c)) {
                        if !rows.iter().any(|(_, r)| r.id == c) {
                            rows.push((i, row));
                        }
                    }
                }
            }
        }
        if rows.len() != updated {
            rows.sort_unstable_by_key(|(_, row)| row.id);
        }
        parents.sort_unstable_by_key(|(id, _)| *id);
        let mut parents = parents.into_iter().peekable();
        let mut scratch_sides = Sides::default();
        for (i, row) in rows {
            let id = row.id;
            let node = numbers.stage(&reader, &mut staged, id).map_err(fault)?;
            // A back action added to or removed from a node that stays moves the outlet of
            // every keyed node below it: only a walk finds them.
            if row
                .properties
                .string(StringProperty::NavigationBack)
                .is_some()
                != last.keyed.backs.contains(&node)
            {
                return Ok(None);
            }
            let key = key_of(&row);
            if key.is_some() || last.keyed.nodes.contains_key(&node) {
                let outlet = match last.keyed.nodes.get(&node) {
                    Some(&(_, outlet)) => Some(outlet),
                    None => outlet(&reader, numbers, &mut staged, &row)?,
                };
                built.keyed.insert(node, key.zip(outlet));
            }
            let children = parents
                .next_if(|(parent, _)| *parent == id)
                .map(|(_, children)| children);
            self.rebuild(
                core,
                last,
                i,
                node,
                row,
                children,
                &mut scratch_sides,
                &mut built,
            )?;
        }
        #[cfg(test)]
        if self.defects.drop_fresh_side {
            built.fresh_rows = None;
        }
        built.numbers = staged;
        self.entries(core, last, numbers, &mut built)?;
        Ok(Some(built))
    }

    #[cfg(exact_native)]
    fn stage_native_host(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        node: u32,
        host: &HostRow,
        nav_children: Option<&[u32]>,
        built: &mut Built,
    ) -> Result<(), String> {
        if self.navigation {
            let (_, site) = self.site(core, host.row.id).ok_or("missing mounted site")?;
            let update = crate::native::Navigation::extract(
                node,
                &host.row,
                site,
                &self.plan,
                nav_children.map(<[u32]>::to_vec),
            )?;
            built.nav_updates.push((node, update));
        }
        if SELECT & exact_core_plan::PROPERTY_WORDS != 0 && self.dialogs {
            let entry = crate::native::Dialogs::entry(
                host,
                self.has_press(core, host.row.id),
                self.native.copied(),
            )?;
            built.dialog_updates.push((node, entry));
        }
        Ok(())
    }

    /// The created subtree under `id`, numbered `n`, in preorder: the indices of its items
    /// in `built.fresh`, or `None` where it holds a node the delta did not create.
    #[allow(clippy::too_many_arguments)]
    fn created(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        numbers: &NodeNumbers,
        staged: &mut StagedNumbers,
        created: &[SlotId],
        id: SlotId,
        n: u32,
        built: &mut Built,
    ) -> Result<Option<core::ops::Range<usize>>, String> {
        let reader = core.reader();
        let start = built.fresh.len();
        let mut pending = alloc::vec![(id, n)];
        let mut ids = Vec::new();
        while let Some((id, node)) = pending.pop() {
            if created.binary_search(&id).is_err() {
                return Ok(None);
            }
            let row = reader.get(id).ok_or("a created node is not mounted")?;
            let order = reader.child_order(id);
            let children = if order.len() == 0 {
                Vec::new()
            } else {
                ids.clear();
                ids.extend((0..order.len()).filter_map(|i| order.get(i)));
                #[cfg(test)]
                if self.defects.misnumbered {
                    seed_misnumbered(
                        &reader,
                        staged,
                        ids.iter().copied().filter(|c| c.generation > 0),
                    )?;
                }
                let children = ids
                    .iter()
                    .map(|&c| numbers.stage(&reader, staged, c))
                    .collect::<Result<Vec<u32>, _>>()
                    .map_err(fault)?;
                pending.extend(ids.iter().copied().zip(children.iter().copied()).rev());
                children
            };
            if row
                .properties
                .string(StringProperty::NavigationBack)
                .is_some()
            {
                built.backs.push((node, true));
            }
            if let Some(key) = key_of(&row) {
                if let Some(outlet) = outlet(&reader, numbers, staged, &row)? {
                    built.keyed.insert(node, Some((key, outlet)));
                }
            }
            let host = HostRow {
                node,
                generation: row.mount_generation,
                children,
                row,
                outlet: None,
                key: None,
            };
            #[cfg(exact_native)]
            self.stage_native_host(core, node, &host, Some(&host.children), built)?;
            let sides = built.fresh_rows.get_or_insert_with(Box::default);
            let item = self.row(core, host, sides)?;
            core.table_work().count(|c| c.sites_projected += 1);
            built.fresh.push(Fresh { id, item });
        }
        Ok(Some(start..built.fresh.len()))
    }

    /// One held node's record rebuilt, with its new child list where its children changed:
    /// published when it differs, with its children, and each side row that differs.
    #[allow(clippy::too_many_arguments)]
    fn rebuild(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        last: &Projection,
        i: usize,
        node: u32,
        row: TextNode,
        children: Option<Vec<u32>>,
        fresh: &mut Sides,
        built: &mut Built,
    ) -> Result<(), String> {
        let held = &last.tables.items[i];
        // The record reads only whether the node has children.
        let read = children
            .as_deref()
            .unwrap_or(&held.children)
            .iter()
            .take(1)
            .copied()
            .collect();
        let host = HostRow::update(node, row, read).map_err(fault)?;
        #[cfg(exact_native)]
        self.stage_native_host(core, node, &host, children.as_deref(), built)?;
        let record = self.row(core, host, fresh)?.node;
        self.keep_paint_order(node, &last.tables.sides, fresh);
        core.table_work().count(|c| {
            c.sites_projected += 1;
            c.entries_compared += 1;
        });
        let moved = children.as_ref().is_some_and(|c| *c != held.children);
        if record != held.node || moved {
            let listed = children.clone().unwrap_or_else(|| held.children.clone());
            core.table_work()
                .count(|c| c.bytes_copied += 4 * listed.len() as u64);
            built.items.push((
                i,
                Item {
                    node: record,
                    children: listed,
                },
            ));
        }
        let compared = crate::carried::diff_node_sides(
            u64::from(node),
            self.stacking,
            &last.tables.sides,
            fresh,
            true,
            &mut built.rows,
            &mut built.rebuilt_removals,
        );
        core.table_work().count(|c| c.entries_compared += compared);
        built.rebuilt.push((i, node, record, children));
        Ok(())
    }

    /// The navigation entries, each visit's naming the first keyed node in the new preorder
    /// whose key is the visit's, against the held ones.
    fn entries(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        last: &Projection,
        numbers: &NodeNumbers,
        built: &mut Built,
    ) -> Result<(), String> {
        if built.entries.is_empty() && last.tables.sides.entries.is_empty() {
            return Ok(());
        }
        let mut fresh = BTreeMap::new();
        if !built.fresh.is_empty() && built.keyed.values().any(Option::is_some) {
            built.fresh_runs(|(at, j, offset), range| {
                for (i, row) in built.fresh[range].iter().enumerate() {
                    let n = row.item.node.node;
                    if self.back_guards || built.keyed.contains_key(&n) {
                        fresh.insert(n, ((at, j, offset + i), row.id));
                    }
                }
            });
        }
        let mut entries = core::mem::take(&mut built.entries);
        let place = |node: u32| -> Result<(usize, usize, usize), String> {
            if let Some(&(p, _)) = fresh.get(&node) {
                return Ok(p);
            }
            let id = numbers.id(node).ok_or("a keyed number names no node")?;
            let i = last
                .rows
                .index(id)
                .ok_or("a keyed node was never published")?;
            Ok(built.place(i))
        };
        // The changed keyed nodes by key, once: each visit reads only its own.
        let mut changed_by_key = BTreeMap::<u64, Vec<(u32, u32)>>::new();
        for (&n, k) in &built.keyed {
            if let Some((key, outlet)) = *k {
                changed_by_key.entry(key).or_default().push((n, outlet));
            }
        }
        let mut inspected = 0;
        for (&visit, (row, _)) in &mut entries {
            let lookup_key = if visit & exact_route::PLACEHOLDER_VISIT_BIT != 0 {
                exact_route::PLACEHOLDER_VISIT_BIT
            } else {
                visit
            };
            let held = last.keyed.by_key.get(&lookup_key).into_iter().flatten();
            let staying = held.filter(|n| !built.keyed.contains_key(n));
            let changed = changed_by_key
                .get(&lookup_key)
                .into_iter()
                .flatten()
                .copied();
            let mut first: Option<((usize, usize, usize), u32, u32)> = None;
            for (node, outlet) in staying.map(|&n| (n, last.keyed.nodes[&n].1)).chain(changed) {
                inspected += 1;
                let p = place(node)?;
                if first.is_none_or(|(q, ..)| p < q) {
                    first = Some((p, node, outlet));
                }
            }
            (row.node, row.outlet) = first.map_or((0, 0), |(_, n, o)| (n, o));
        }
        built.entries = entries;
        if self.back_guards && !built.entries.is_empty() {
            apply_back_guards(
                &core.reader(),
                |n| fresh.get(&n).map(|&(_, id)| id).or_else(|| numbers.id(n)),
                |slot, allow_pop| self.guards_back(core, slot, allow_pop),
                &mut built.entries,
            );
        }
        let held = &last.tables.sides.entries;
        let mut compared = 0;
        for (key, row) in &built.entries {
            compared += 1;
            if held.get(key) != Some(row) {
                built.rows.entries.insert(*key, row.clone());
            }
        }
        for key in held.keys().filter(|k| !built.entries.contains_key(k)) {
            compared += 1;
            let table = <Entry as exact_scene::Side>::TABLE as u32;
            built.removals.push(Removal::new(*key, table));
        }
        core.table_work().count(|c| {
            c.entries_compared += compared;
            c.keys_compared += inspected;
        });
        Ok(())
    }
}

#[cfg(test)]
fn seed_misnumbered(
    reader: &exact_core::scene_delta::ReaderProjection,
    staged: &mut StagedNumbers,
    slots: impl Iterator<Item = SlotId>,
) -> Result<(), String> {
    let reused: Vec<SlotId> = slots.collect();
    for (&c, &other) in reused.iter().zip(reused.iter().rev()) {
        if c != other {
            staged.seed_override(c, reader.number(other).ok_or("missing created number")?);
        }
    }
    Ok(())
}

/// A disabled Back or a handler with work to do must intercept before a native pop.
fn entry_back_guarded(
    reader: &exact_core::scene_delta::ReaderProjection,
    slot_of: &impl Fn(u32) -> Option<SlotId>,
    guards: &impl Fn(SlotId, bool) -> bool,
    node: u32,
    outlet: u32,
) -> bool {
    if node == 0 || outlet == 0 {
        return false;
    }
    let Some(outlet_row) = slot_of(outlet).and_then(|s| reader.get(s)) else {
        return false;
    };
    let Ok(Some(back_id)) = outlet_row.properties.owned(StringProperty::NavigationBack) else {
        return false;
    };
    if back_id.is_empty() {
        return false;
    }
    let Some(entry_slot) = slot_of(node) else {
        return false;
    };
    let mut stack = alloc::vec![entry_slot];
    while let Some(slot) = stack.pop() {
        let Some(row) = reader.get(slot) else {
            continue;
        };
        if row
            .properties
            .string(StringProperty::Id)
            .is_some_and(|id| id == back_id.as_str())
            && guards(
                slot,
                row.properties.flag(PropId::Disabled as u16) == Some(true),
            )
        {
            return true;
        }
        let order = reader.child_order(slot);
        stack.extend((0..order.len()).filter_map(|i| order.get(i)));
    }
    false
}

/// Update `Entry::back_guarded` on every entry when `back_guards` is enabled.
pub(crate) fn apply_back_guards(
    reader: &exact_core::scene_delta::ReaderProjection,
    slot_of: impl Fn(u32) -> Option<SlotId>,
    intercepts: impl Fn(SlotId, bool) -> bool,
    entries: &mut exact_scene::Rows<exact_scene::Entry>,
) {
    for (&visit, (entry, _)) in entries.iter_mut() {
        if visit & exact_route::PLACEHOLDER_VISIT_BIT != 0 {
            continue;
        }
        // Only a push has a predecessor for the gesture. Sheet and inspector
        // dismissal can remove several visits in one turn.
        let single = entry.stack_order() > 0 && entry.modal_group == 0 && entry.column != 3;
        let guards = |slot, disabled: bool| intercepts(slot, single && !disabled);
        let guarded = entry_back_guarded(reader, &slot_of, &guards, entry.node, entry.outlet);
        *entry = entry.with_back_guarded(guarded);
    }
}

/// A row's navigation key, as the walk reads it (including `navigationSplit="placeholder"`
/// sentinels per `LLP 1212.003` D1).
fn key_of(row: &TextNode) -> Option<u64> {
    row.properties
        .string(StringProperty::NavigationKey)
        .and_then(|key| key.with_str(|s| s.parse().ok()))
        .or_else(|| super::is_split_placeholder(row).then_some(exact_route::PLACEHOLDER_VISIT_BIT))
}

/// The number of the nearest strict ancestor of `row` with a back action.
fn outlet(
    reader: &exact_core::scene_delta::ReaderProjection,
    numbers: &NodeNumbers,
    staged: &mut StagedNumbers,
    row: &TextNode,
) -> Result<Option<u32>, String> {
    let mut parent = row.layout.and_then(|l| l.parent);
    while let Some(id) = parent {
        let above = reader.get(id).ok_or("an ancestor is not mounted")?;
        if above
            .properties
            .string(StringProperty::NavigationBack)
            .is_some()
        {
            return numbers.stage(reader, staged, id).map(Some).map_err(fault);
        }
        parent = above.layout.and_then(|l| l.parent);
    }
    Ok(None)
}

/// For each entry, whether it lies on the heaviest strictly increasing run of the present
/// values below `n`, by a prefix-maximum tree over the values.
fn heaviest_increasing(
    values: &[Option<usize>],
    weight: impl Fn(usize) -> u64,
    n: usize,
) -> Vec<bool> {
    let mut tree: Vec<(u64, usize)> = vec![(0, usize::MAX); n + 1];
    let mut before = vec![usize::MAX; values.len()];
    let mut best = (0, usize::MAX);
    for (i, v) in values.iter().enumerate() {
        let Some(v) = *v else {
            continue;
        };
        let (mut q, mut j) = ((0, usize::MAX), v);
        while j > 0 {
            if tree[j].0 > q.0 {
                q = tree[j];
            }
            j &= j - 1;
        }
        let w = q.0 + weight(i);
        before[i] = q.1;
        if w > best.0 {
            best = (w, i);
        }
        let mut j = v + 1;
        while j <= n {
            if w > tree[j].0 {
                tree[j] = (w, i);
            }
            j += j & j.wrapping_neg();
        }
    }
    let mut on = vec![false; values.len()];
    let mut i = best.1;
    while i != usize::MAX {
        on[i] = true;
        i = before[i];
    }
    on
}

#[cfg(test)]
#[path = "structure_tests.rs"]
mod tests;
