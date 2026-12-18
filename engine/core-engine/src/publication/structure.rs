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

#[test]
fn created_rows_do_not_reserve_a_set_of_side_tables_per_node() {
    use core::mem::size_of;
    let payload = size_of::<(SlotId, Item)>();
    let reserved = size_of::<Fresh>();
    assert!(
        reserved <= payload,
        "a fresh node reserves {reserved} bytes for {payload} bytes of identity and item"
    );
}

/// A structural revision's rows, held beside the last projection until it is published.
#[cfg_attr(test, derive(Default))]
pub(crate) struct Built {
    numbers: StagedNumbers,
    splices: Vec<Splice>,
    fresh: Vec<Fresh>,
    /// Created nodes have distinct numbers. Project them into shared tables just as a whole walk does.
    fresh_rows: Option<Box<Sides>>,
    /// Each rebuilt held node: its place, number, record, new child list and side rows.
    rebuilt: Vec<(usize, u32, Node, Option<Vec<u32>>, Sides)>,
    /// Each removed node's place, number and record key.
    removed: Vec<(usize, u32, u64)>,
    entries: Rows<Entry>,
    /// Each node that becomes, stays or stops being a keyed node below an outlet.
    keyed: alloc::collections::BTreeMap<u32, Option<(u64, u32)>>,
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

#[cfg(all(test, exact_native))]
#[test]
fn structural_rows_keep_their_storage_through_native_publication() {
    let mut built = Built::default();
    let fresh = built.fresh_rows.get_or_insert_with(Box::default);
    fresh.texts.insert(2, (Default::default(), "Inbox".into()));
    let address = fresh.texts[&2].1.as_ptr();
    built
        .rows
        .labels
        .insert(1, (Default::default(), "Unread".into()));
    let (_, rows, _) = built.native_change();
    assert_eq!(rows.labels[&1].1, "Unread");
    assert_eq!(rows.texts[&2].1.as_ptr(), address, "copied the new text");
    let copy = rows.clone();
    assert_ne!(copy.texts[&2].1.as_ptr(), address);
    built.retain_native_rows(rows);
    assert_eq!(built.fresh_rows.unwrap().texts[&2].1.as_ptr(), address);
}

#[test]
fn structural_rows_move_whole_tables_into_empty_destinations() {
    let mut rows = Sides::default();
    for n in 1..=64 {
        rows.texts.insert(n, (Default::default(), "Subject".into()));
    }
    rows.labels.insert(1, (Default::default(), "Unread".into()));
    let mut held = Sides::default();
    held.labels.insert(1, (Default::default(), "Read".into()));
    held.labels.insert(2, (Default::default(), "Draft".into()));
    let addresses = |s: &Sides| {
        s.texts
            .values()
            .map(core::ptr::from_ref)
            .collect::<Vec<_>>()
    };
    let original = addresses(&rows);
    assert_ne!(addresses(&rows.clone()), original);
    crate::carried::merge_sides(&mut held, rows);
    assert_eq!(held.labels[&1].1, "Unread");
    assert_eq!(held.labels[&2].1, "Draft");
    assert_eq!(addresses(&held), original, "rebuilt the text table");
}

#[test]
fn splice_keeps_adjacent_created_subtrees_together() {
    for width in [8, 360, 8_000] {
        let splice = Splice::new(
            3,
            9,
            1,
            vec![
                Slot::Fresh(0..width),
                Slot::Fresh(width..width + 1),
                Slot::Held(6..8),
                Slot::Fresh(width + 1..width + 4),
            ],
        );
        assert_eq!(splice.len(), width + 6);
        assert_eq!(splice.held, [(6, 8, width + 1)]);
        assert_eq!(splice.parts.len(), 3, "expanded {width} created nodes");
    }
}

#[test]
fn splice_merges_edits_with_created_runs_in_preorder() {
    let item = |node| Item {
        node: Node {
            node,
            ..Node::default()
        },
        ..Item::default()
    };
    let mut built = Built::default();
    built.fresh = (20..28)
        .map(|n| Fresh {
            id: SlotId::initial(n),
            item: item(n),
        })
        .collect();
    built.items = [12, 3, 10, 1, 6, 7].map(|i| (i, item(i as u32))).into();
    // An insertion at the end of a deeper parent shares the next run's start.
    built.splices = vec![
        Splice::new(3, 3, 2, vec![Slot::Fresh(0..2)]),
        Splice::new(
            3,
            9,
            1,
            vec![
                Slot::Fresh(2..4),
                Slot::Held(6..8),
                Slot::Fresh(4..7),
                Slot::Held(3..4),
            ],
        ),
        Splice::new(11, 11, 1, vec![Slot::Fresh(7..8)]),
    ];
    built.index_held();
    let order = |b: &Built| {
        b.ordered_items()
            .iter()
            .map(|i| i.node.node)
            .collect::<Vec<_>>()
    };
    let expected = [1, 20, 21, 22, 23, 6, 7, 24, 25, 26, 3, 10, 27, 12];
    assert_eq!(order(&built), expected);
    built.held.clear();
    assert_ne!(order(&built), expected, "ignored the moved subtrees");
}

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
        self.parts
            .iter()
            .map(|part| match part {
                Part::Held(r) | Part::Fresh(r) => r.len(),
            })
            .sum()
    }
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
            replaces: Vec::new(),
        }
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
        self.removals.retain(|r| {
            if r.table != Table::ContextMenu as u32 || !menus.contains_key(&r.key) {
                return true;
            }
            if menus.get(&r.key) == last.tables.sides.context_menus.get(&r.key) {
                menus.remove(&r.key);
            }
            false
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
    /// every created row. Upserts for rebuilt nodes agree with their full rows.
    #[cfg(exact_native)]
    pub(crate) fn retain_native_rows(&mut self, rows: Sides) {
        if let Some(fresh) = self.fresh_rows.as_deref_mut() {
            *fresh = rows;
        }
    }

    #[allow(clippy::type_complexity)]
    fn build_delta_parts(&mut self) -> (Vec<&Item>, Sides, Vec<Removal>) {
        let mut rows = core::mem::take(&mut self.rows);
        if let Some(fresh) = self.fresh_rows.as_deref_mut() {
            #[cfg(exact_native)]
            let created = core::mem::take(fresh);
            #[cfg(not(exact_native))]
            let created = fresh.clone();
            crate::carried::merge_sides(&mut rows, created);
        }
        let mut sides = core::mem::take(&mut self.removals);
        helpers::sort_removals(&mut sides);
        let node = Table::Node as u32;
        let mut removals = Vec::with_capacity(self.removed.len() + sides.len());
        removals.extend(
            self.removed
                .iter()
                .map(|&(_, _, key)| Removal::new(key, node)),
        );
        removals.extend(sides);
        (self.ordered_items(), rows, removals)
    }

    /// Install the revision's rows in the last projection once it is published: the host
    /// numbers, the rebuilt and removed rows, each splice, and the place of
    /// every row a splice moved.
    pub(crate) fn install(
        self,
        core: &exact_core::CoreSession,
        numbers: &mut NodeNumbers,
        last: &mut Projection,
        #[cfg(exact_native)] pushed: &BTreeSet<u64>,
    ) -> Result<(), String> {
        numbers.install(self.numbers).map_err(fault)?;
        let tables = &mut last.tables;
        for (i, node, record, children, fresh) in self.rebuilt {
            tables.items[i].node = record;
            if let Some(children) = children {
                tables.items[i].children = children;
            }
            remove_rows(&mut tables.sides, node);
            crate::carried::merge_sides(&mut tables.sides, fresh);
        }
        match self.removed.as_slice() {
            [] => {}
            [(_, node, _)] => remove_rows(&mut tables.sides, *node),
            removed => {
                let gone = removed.iter().map(|&(_, node, _)| node).collect();
                tables.sides.remove_nodes(&gone);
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
        tables.sides.entries = self.entries;
        for (node, keyed) in self.keyed {
            last.keyed.put(node, keyed);
        }
        for (node, back) in self.backs {
            match back {
                true => last.keyed.backs.insert(node),
                false => last.keyed.backs.remove(&node),
            };
        }
        if let Some(rows) = self.fresh_rows {
            crate::carried::merge_sides(&mut tables.sides, *rows);
        }
        let mut fresh = self.fresh;
        let mut placed = Vec::with_capacity(fresh.len());
        // A child moved within its parent can leave one splice for another: every splice
        // takes its items before any splice moves them.
        let mut taken = Vec::with_capacity(self.splices.len());
        for s in &self.splices {
            let mut run = Vec::with_capacity(s.len());
            for p in &s.parts {
                match p {
                    Part::Held(r) => {
                        run.extend(r.clone().map(|j| core::mem::take(&mut tables.items[j])))
                    }
                    Part::Fresh(r) => {
                        for f in &mut fresh[r.clone()] {
                            placed.push(f.id);
                            run.push(core::mem::take(&mut f.item));
                        }
                    }
                }
            }
            taken.push(run);
        }
        // Each splice's held range and the length of its new run, in order. The runs from
        // one that changes the length to the next place where the length is as it was are
        // one region, installed by one splice, so an item moves once however many runs one
        // parent's children split into.
        let mut runs = Vec::with_capacity(self.splices.len());
        let mut regions = Vec::new();
        let (mut region, mut start, mut cursor, mut shift) = (Vec::new(), 0, 0, 0isize);
        for (s, run) in self.splices.iter().zip(taken) {
            runs.push((s.at, s.end, run.len()));
            if shift == 0 {
                (start, cursor) = (s.at, s.at);
            }
            region.extend(tables.items[cursor..s.at].iter_mut().map(core::mem::take));
            shift += run.len() as isize - (s.end - s.at) as isize;
            cursor = s.end;
            region.extend(run);
            if shift == 0 {
                regions.push((start, cursor, core::mem::take(&mut region)));
            }
        }
        if shift != 0 {
            let end = tables.items.len();
            region.extend(tables.items[cursor..].iter_mut().map(core::mem::take));
            regions.push((start, end, region));
        }
        let mut moved = 0;
        for (a, b, region) in regions.into_iter().rev() {
            moved += region.len() as u64;
            tables.items.splice(a..b, region);
        }
        // The places to visit: each run, and the held rows after a run while the runs
        // before them change the length; rows between runs that keep it are not read.
        let mut visits = Vec::with_capacity(2 * runs.len());
        let mut shift = 0isize;
        for (k, &(at, end, len)) in runs.iter().enumerate() {
            let start = at.wrapping_add_signed(shift);
            visits.push(start..start + len);
            shift += len as isize - (end - at) as isize;
            let next = runs
                .get(k + 1)
                .map_or(tables.items.len(), |r| r.0.wrapping_add_signed(shift));
            if shift != 0 {
                visits.push(end.wrapping_add_signed(shift)..next);
            }
        }
        // The visits follow the same splice order as the runs we just assembled.
        let mut placed = placed.into_iter().peekable();
        let (mut shifted, mut visited) = (0, 0);
        for i in visits.into_iter().flatten() {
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
            // The places read, or the items moved where a splice moves more.
            c.positions_visited += visited.max(moved);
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
                nav.publish(&core.reader(), numbers, &mut last.tables.sides, pushed)?;
            }
            if self.has_dialogs {
                for &(_, node, _) in &self.removed {
                    last.dialogs.remove(node);
                }
                for (node, entry) in self.dialog_updates {
                    last.dialogs.apply(node, entry);
                }
                if let Some(menus) = self.staged_menus {
                    for menu in menus {
                        side(&mut last.tables.sides, menu);
                    }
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
        let mut extras = Vec::new();
        for row in &updates {
            let mut cur = row.layout.and_then(|l| l.parent);
            while let Some(pid) = cur {
                if self.site(core, pid).is_some_and(|(k, _)| k == Kind::Text) {
                    if !updates.iter().any(|u| u.id == pid)
                        && !extras
                            .iter()
                            .any(|u: &exact_core::scene_delta::TextNode| u.id == pid)
                    {
                        if let Some(prow) = reader.get(pid) {
                            extras.push(prow);
                        }
                    }
                    cur = reader.get(pid).and_then(|r| r.layout?.parent);
                } else {
                    break;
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
        let created: BTreeSet<SlotId> = change.created.iter().copied().collect();
        let removed: BTreeSet<SlotId> = change.removed.iter().copied().collect();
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
        let depth = |x: SlotId| {
            let mut d = 0;
            let mut up = reader.get(x).and_then(|r| r.layout).and_then(|l| l.parent);
            while let Some(id) = up {
                d += 1;
                up = reader.get(id).and_then(|r| r.layout).and_then(|l| l.parent);
            }
            d
        };
        let mut staged = StagedNumbers::default();
        let mut built = Built {
            numbers: StagedNumbers::default(),
            splices: Vec::new(),
            fresh: Vec::new(),
            fresh_rows: None,
            rebuilt: Vec::new(),
            removed: Vec::new(),
            entries: entries.clone(),
            keyed: Default::default(),
            backs: Vec::new(),
            items: Vec::new(),
            rows: Sides::default(),
            removals: Vec::new(),
            held: Vec::new(),
            #[cfg(exact_native)]
            nav_updates: Vec::new(),
            #[cfg(exact_native)]
            dialog_updates: Vec::new(),
            #[cfg(exact_native)]
            has_dialogs: SELECT & exact_core_plan::PROPERTY_WORDS != 0 && self.dialogs,
            #[cfg(exact_native)]
            staged_menus: None,
            #[cfg(exact_native)]
            links: self.native.copied(),
            #[cfg(test)]
            defects: self.defects,
        };
        // Every node holding a changed parent: its ancestors, by slot, and the parent.
        let mut holds_change = BTreeSet::new();
        for &x in &change.parents {
            let mut up = reader.get(x).and_then(|r| r.layout).and_then(|l| l.parent);
            while let Some(id) = up {
                if !holds_change.insert(id) {
                    break;
                }
                up = reader.get(id).and_then(|r| r.layout).and_then(|l| l.parent);
            }
        }
        holds_change.extend(change.parents.iter().copied());
        // Each changed parent's run, found with provisional numbers: a number staged for a
        // created node never equals a held one, and the held ones are the numbers' values.
        let mut provisional = StagedNumbers::default();
        let mut runs: Vec<Run> = Vec::new();
        for &x in &change.parents {
            let ix = at(x)?;
            let order = reader.child_order(x);
            let ids: Vec<SlotId> = (0..order.len()).filter_map(|i| order.get(i)).collect();
            let new = (ids.iter())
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
            let (gone, came) = (&old[k..old.len() - m], ids[k..ids.len() - m].to_vec());
            let came_numbers = &new[k..new.len() - m];
            let mut run = Run {
                x,
                ix,
                depth: depth(x),
                ids,
                splices: Vec::new(),
            };
            if gone.is_empty() && came.is_empty() {
                runs.push(run);
                continue;
            }
            // The children on the heaviest increasing run of their old places stay where
            // they are, and each gap between two that stay is one splice, so a child that
            // stays, and what changes inside it, is outside every splice of its parent. A
            // child holding another changed parent outweighs all its siblings, since moving
            // it walks.
            let was: BTreeMap<u32, usize> = gone.iter().enumerate().map(|(i, &g)| (g, i)).collect();
            let places: Vec<Option<usize>> =
                came_numbers.iter().map(|n| was.get(n).copied()).collect();
            let heavy = 1 + came.len() as u64;
            let weight = |i: usize| match holds_change.contains(&came[i]) {
                true => heavy,
                false => 1,
            };
            #[allow(unused_mut)]
            let mut stays = heaviest_increasing(&places, weight, gone.len());
            #[cfg(test)]
            if self.defects.one_splice {
                stays.fill(false);
            }
            let mut cuts: Vec<(usize, usize)> = (places.iter().enumerate())
                .filter(|&(i, _)| stays[i])
                .map(|(i, p)| (i, p.expect("a child that stays was held")))
                .collect();
            cuts.push((came.len(), gone.len()));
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
                        // After the child before the gap, which stays or is unchanged.
                        let before = match segment.start {
                            0 => old[k - 1],
                            s => came_numbers[s - 1],
                        };
                        let e = end(before)?;
                        (e, e)
                    }
                    _ => (ix + 1, ix + 1),
                };
                let mut parts = Vec::new();
                for i in segment {
                    let (c, n) = (came[i], came_numbers[i]);
                    if created.contains(&c) {
                        parts.push(Slot::Created(c));
                    } else if was.contains_key(&n) {
                        parts.push(Slot::Held(at(c)?..end(n)?));
                    } else {
                        return Ok(None);
                    }
                }
                run.splices.push((at_, end_, parts));
            }
            let moved: BTreeSet<u32> = came_numbers.iter().copied().collect();
            for &g in gone {
                if !moved.contains(&g) && !removed.contains(&id_of(g)?) {
                    return Ok(None);
                }
            }
            runs.push(run);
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
                        let first = usize::MAX - run.depth;
                        events.push(((2 * at_, first, j + 1), r, Some((si, j))));
                    }
                }
            }
        }
        events.sort_unstable();
        #[cfg(test)]
        if self.defects.misnumbered {
            let reused: Vec<SlotId> = events
                .iter()
                .filter_map(|(_, r, part)| {
                    let (si, j) = (*part)?;
                    match runs[*r].splices[si].2[j] {
                        Slot::Created(c) if c.generation > 0 => Some(c),
                        _ => None,
                    }
                })
                .collect();
            for (&c, &other) in reused.iter().zip(reused.iter().rev()) {
                if c != other {
                    let wrong = reader.number(other).ok_or("missing created number")?;
                    staged.seed_override(c, wrong);
                }
            }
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
        let mut parents = alloc::collections::BTreeMap::new();
        for (_, r, part) in events {
            let run = &mut runs[r];
            let Some((si, j)) = part else {
                let new = (run.ids.iter())
                    .map(|&c| numbers.stage(&reader, &mut staged, c))
                    .collect::<Result<Vec<u32>, _>>()
                    .map_err(fault)?;
                parents.insert(run.x, new);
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
        let changes = last.rows.changes(change.updated).map_err(fault)?;
        let mut rows: alloc::collections::BTreeMap<SlotId, (usize, TextNode)> = (changes
            .into_iter())
        .map(|(i, row)| (row.id, (i, row)))
        .collect();
        for (&x, _) in &parents {
            if !rows.contains_key(&x) {
                let row = reader.get(x).ok_or("a changed parent is not mounted")?;
                rows.insert(x, (at(x)?, row));
            }
        }
        #[cfg(test)]
        if self.rebuild_siblings {
            for &x in parents.keys() {
                let order = reader.child_order(x);
                for c in (0..order.len()).filter_map(|i| order.get(i)) {
                    if let (false, Some(row), Ok(i)) = (created.contains(&c), reader.get(c), at(c))
                    {
                        rows.entry(c).or_insert((i, row));
                    }
                }
            }
        }
        for (id, (i, row)) in rows {
            let node = numbers.stage(&reader, &mut staged, id).map_err(fault)?;
            // A back action added to or removed from a node that stays moves the outlet of
            // every keyed node below it: only a walk finds them.
            let back = row
                .properties
                .string(StringProperty::NavigationBack)
                .is_some();
            if back != last.keyed.backs.contains(&node) {
                return Ok(None);
            }
            let key = key_of(&row)?;
            if key.is_some() || last.keyed.nodes.contains_key(&node) {
                let outlet = match last.keyed.nodes.get(&node) {
                    Some(&(_, outlet)) => Some(outlet),
                    None => outlet(&reader, numbers, &mut staged, &row)?,
                };
                built.keyed.insert(node, key.zip(outlet));
            }
            let children = parents.remove(&id);
            self.rebuild(core, last, i, node, row, children, &mut built)?;
        }
        #[cfg(test)]
        if self.defects.drop_fresh_side {
            built.fresh_rows = None;
        }
        built.numbers = staged;
        self.entries(core, last, numbers, &mut built)?;
        Ok(Some(built))
    }

    /// The created subtree under `id`, numbered `n`, in preorder: the indices of its items
    /// in `built.fresh`, or `None` where it holds a node the delta did not create.
    #[allow(clippy::too_many_arguments)]
    fn created(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        numbers: &NodeNumbers,
        staged: &mut StagedNumbers,
        created: &BTreeSet<SlotId>,
        id: SlotId,
        n: u32,
        built: &mut Built,
    ) -> Result<Option<core::ops::Range<usize>>, String> {
        let reader = core.reader();
        let start = built.fresh.len();
        let mut pending = vec![(id, n)];
        while let Some((id, node)) = pending.pop() {
            if !created.contains(&id) {
                return Ok(None);
            }
            let row = reader.get(id).ok_or("a created node is not mounted")?;
            let order = reader.child_order(id);
            let ids: Vec<SlotId> = (0..order.len()).filter_map(|i| order.get(i)).collect();
            #[cfg(test)]
            if self.defects.misnumbered {
                let reused: Vec<SlotId> =
                    ids.iter().copied().filter(|c| c.generation > 0).collect();
                for (&c, &other) in reused.iter().zip(reused.iter().rev()) {
                    if c != other {
                        let wrong = reader.number(other).ok_or("missing created number")?;
                        staged.seed_override(c, wrong);
                    }
                }
            }
            let children = (ids.iter())
                .map(|&c| numbers.stage(&reader, staged, c))
                .collect::<Result<Vec<u32>, _>>()
                .map_err(fault)?;
            pending.extend(ids.into_iter().zip(children.iter().copied()).rev());
            if row
                .properties
                .string(StringProperty::NavigationBack)
                .is_some()
            {
                built.backs.push((node, true));
            }
            if let Some(key) = key_of(&row)? {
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
            if self.navigation {
                let (_, site) = self.site(core, host.row.id).ok_or("missing mounted site")?;
                let update = crate::native::Navigation::extract(
                    &host,
                    site,
                    &self.plan,
                    Some(host.children.clone()),
                )?;
                built.nav_updates.push((node, update));
            }
            #[cfg(exact_native)]
            if SELECT & exact_core_plan::PROPERTY_WORDS != 0 && self.dialogs {
                let entry = crate::native::Dialogs::entry(
                    &host,
                    self.has_press(core, host.row.id),
                    self.native.copied(),
                )?;
                built.dialog_updates.push((node, entry));
            }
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
        built: &mut Built,
    ) -> Result<(), String> {
        let held = &last.tables.items[i];
        // The record reads only whether the node has children.
        let stand_in = || held.children.first().map_or(Vec::new(), |&c| vec![c]);
        let read = children.clone().unwrap_or_else(stand_in);
        let host = HostRow::update(node, row, read).map_err(fault)?;
        #[cfg(exact_native)]
        if self.navigation {
            let (_, site) = self.site(core, host.row.id).ok_or("missing mounted site")?;
            let update =
                crate::native::Navigation::extract(&host, site, &self.plan, children.clone())?;
            built.nav_updates.push((node, update));
        }
        #[cfg(exact_native)]
        if SELECT & exact_core_plan::PROPERTY_WORDS != 0 && self.dialogs {
            let entry = crate::native::Dialogs::entry(
                &host,
                self.has_press(core, host.row.id),
                self.native.copied(),
            )?;
            built.dialog_updates.push((node, entry));
        }
        let mut fresh = Sides::default();
        let record = self.row(core, host, &mut fresh)?.node;
        self.keep_paint_order(node, &last.tables.sides, &mut fresh);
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
            &fresh,
            &mut built.rows,
            &mut built.removals,
        );
        core.table_work().count(|c| c.entries_compared += compared);
        built.rebuilt.push((i, node, record, children, fresh));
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
        built.fresh_runs(|(at, j, offset), range| {
            for (i, row) in built.fresh[range].iter().enumerate() {
                fresh.insert(row.item.node.node, (at, j, offset + i));
            }
        });
        let place = |node: u32| -> Result<(usize, usize, usize), String> {
            if let Some(&p) = fresh.get(&node) {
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
        let mut changed_by_key = alloc::collections::BTreeMap::<u64, Vec<(u32, u32)>>::new();
        for (&n, k) in &built.keyed {
            if let Some((key, outlet)) = *k {
                changed_by_key.entry(key).or_default().push((n, outlet));
            }
        }
        let mut inspected = 0;
        let mut filled = Vec::new();
        for (&visit, (row, _)) in &built.entries {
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
            let (node, outlet) = first.map_or((0, 0), |(_, n, o)| (n, o));
            if (row.node, row.outlet) != (node, outlet) {
                filled.push((visit, node, outlet));
            }
        }
        for (visit, node, outlet) in filled {
            let row = &mut built.entries.get_mut(&visit).expect("a filled entry").0;
            (row.node, row.outlet) = (node, outlet);
        }
        if self.back_guards && !built.entries.is_empty() {
            let fresh_slots: alloc::collections::BTreeMap<u32, SlotId> = built
                .fresh
                .iter()
                .map(|f| (f.item.node.node, f.id))
                .collect();
            let reader = core.reader();
            apply_back_guards(
                &reader,
                |n| fresh_slots.get(&n).copied().or_else(|| numbers.id(n)),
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
    let Some(outlet_slot) = slot_of(outlet) else {
        return false;
    };
    let Some(outlet_row) = reader.get(outlet_slot) else {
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
        for i in 0..order.len() {
            if let Some(child) = order.get(i) {
                stack.push(child);
            }
        }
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
fn key_of(row: &TextNode) -> Result<Option<u64>, String> {
    let key = row.properties.owned(StringProperty::NavigationKey);
    if let Some(id) = key.map_err(fault)?.and_then(|s| s.parse().ok()) {
        return Ok(Some(id));
    }
    Ok(super::is_split_placeholder(row).then_some(exact_route::PLACEHOLDER_VISIT_BIT))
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
