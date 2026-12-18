//! Whether a covered navigation entry holds a scroller.
//!
//! In each outlet the top entry of the selected tab's stack takes input, and the content of
//! every other entry is covered. A scroll is judged by the live state: a navigation not yet
//! presented covers its list, or uncovers it. What coverage is read from is the router's
//! entries and the rows that carry a navigation key or a back action. Where neither has
//! moved since the last revision the published scene answers. Where one has, the live
//! scene is projected once, and what it covers is kept until one of them moves again or a
//! revision is taken, which the next change is measured from: an edit of anything else,
//! and the scroll of a list, leave it standing. Native bars and dialogs can also change
//! coverage through ordinary row edits. Their scroll and target checks share a snapshot
//! only for the same reader epoch and router state.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::BTreeSet;
use exact_core::scene_delta::{PendingItem, StringProperty as Sp, TextNode};
use exact_core::SlotId;
use exact_core_plan::vocab::{NodeType, PropId};
use exact_scene::{flag, Kind};

/// What the pending delta changes of the rows that coverage is read from: nothing, or the
/// epoch alone, where the delta does not tell and every later one may move coverage, or
/// each row made, removed or changed from what the last revision published that has a
/// navigation key below an outlet or a back action, as three numbers each.
type Moved = Vec<u64>;

const KEYED: u64 = 1;
const BACK: u64 = 2;
const REMOVED: u64 = 4;

fn number(id: SlotId) -> u64 {
    u64::from(id.generation) << 32 | u64::from(id.slot)
}

#[derive(Default)]
pub(super) struct Covered {
    /// Selected tab range, change length and contents, then covered node numbers.
    held: core::cell::Cell<Vec<u64>>,
    /// Whether the pending delta at this epoch preserves published input and coverage.
    preserved: core::cell::Cell<Option<(u64, bool)>>,
    #[cfg(exact_native)]
    input: core::cell::Cell<Option<(u64, Box<Producer>)>>,
}

impl Covered {
    /// The router has moved.
    pub fn clear(&self) {
        self.held.take();
        self.preserved.set(None);
        #[cfg(exact_native)]
        self.input.take();
    }

    /// A revision has been taken: the next change is measured from it.
    pub fn forget(&self) {
        let mut held = self.held.take();
        self.preserved.set(None);
        #[cfg(exact_native)]
        self.input.take();
        held.truncate(2);
        self.held.set(held);
    }

    /// The selected tab's orders, read once of a router.
    #[cfg(not(exact_native))]
    fn seat(&self, read: impl FnOnce() -> core::ops::Range<u32>) -> core::ops::Range<u32> {
        let mut held = self.held.take();
        if held.is_empty() {
            let seat = read();
            held.extend([seat.start, seat.end].map(u64::from));
        }
        let seat = held[0] as u32..held[1] as u32;
        self.held.set(held);
        seat
    }

    fn hold(&self, moved: &[u64], nodes: &BTreeSet<SlotId>) {
        let mut held = self.held.take();
        held.resize(2, 0);
        held.push(moved.len() as u64);
        held.extend(moved);
        let mut nodes: Vec<_> = nodes.iter().copied().map(number).collect();
        nodes.sort_unstable();
        held.extend(nodes);
        self.held.set(held);
    }

    /// What `read` finds in the covered nodes held under `moved`, or nothing.
    fn read<T>(&self, moved: &[u64], read: impl FnOnce(&[u64]) -> T) -> Option<T> {
        let held = self.held.take();
        let found = held.get(2..).and_then(|of| {
            let (&width, rest) = of.split_first()?;
            let (change, nodes) = rest.split_at(width as usize);
            (change == moved).then(|| read(nodes))
        });
        self.held.set(held);
        found
    }
}

/// The nodes of the entries that are covered: each not on the selected stack, where a
/// declared tab is selected, and each that is not its outlet's top among those that are. An
/// entry not mounted keeps the outlet of the entry under it.
#[cfg(not(exact_native))]
fn covered<'a>(
    entries: impl Iterator<Item = &'a (exact_scene::Entry, String)>,
    selected: Option<&core::ops::Range<u32>>,
) -> Vec<u32> {
    let mut entries: Vec<_> = entries.map(|(entry, _)| entry).collect();
    entries.sort_by_key(|entry| entry.order);
    let on = |entry: &&&exact_scene::Entry| selected.is_none_or(|s| s.contains(&entry.order));
    let has_modal = entries.iter().filter(on).any(|e| e.modal_group != 0);
    let (mut top, mut outlet) = (alloc::collections::BTreeMap::new(), 0);
    let mut modal_top = None;
    for entry in entries.iter().filter(on) {
        if entry.node != 0 {
            outlet = entry.outlet;
        }
        if entry.modal_group != 0 {
            modal_top = Some(entry.order);
        } else {
            top.insert((outlet, entry.column), entry.order);
        }
    }
    let takes = |entry: &&&exact_scene::Entry| {
        if has_modal {
            entry.modal_group != 0 && modal_top == Some(entry.order)
        } else {
            top.get(&(entry.outlet, entry.column)) == Some(&entry.order)
        }
    };
    let shown = entries.iter().filter(|entry| entry.node != 0);
    let covered = shown.filter(|entry| !(on(entry) && takes(entry)));
    covered.map(|entry| entry.node).collect()
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Whether a covered entry holds a scroller, given its slot and its host node.
    pub(super) fn covers(&self, id: SlotId, node: u32) -> bool {
        let covered = self.judged(id, node);
        // Where a test asks, every answer is compared with a projection made for it.
        #[cfg(test)]
        if self.navigates() && self.tests.coverage.borrow().is_some() {
            let nodes = self.live_coverage().expect("a live scene");
            let session = self.session.as_ref().expect("a mounted scroller");
            let live = session.reader().ancestor(id, |at| nodes.contains(&at));
            let mut coverage = self.tests.coverage.borrow_mut();
            let (checked, found) = coverage.as_mut().unwrap();
            *checked += 1;
            if live.is_some() != covered {
                found.push(format!("node {node}: covered {covered}, live {live:?}"));
            }
        }
        covered
    }

    /// Whether the pending core delta since the published scene leaves every
    /// input-eligibility and coverage fact of the published snapshot intact.
    pub(super) fn pending_preserves_published_input(
        &self,
        session: &Session<DATA, SELECT>,
        head: u64,
    ) -> bool {
        #[cfg(test)]
        if self.tests.seed == Seed::FullProjection {
            return false;
        }
        if self.view.status.routed() || self.view.status.recovering() {
            return false;
        }
        if let Some((epoch, preserved)) = self.view.covered.preserved.get() {
            if epoch == head {
                return preserved;
            }
        }
        let Some(last) = self.view.last.as_ref() else {
            return false;
        };
        #[cfg(exact_native)]
        if self.view.sites.navigation && last.nav.is_none() {
            return false;
        }
        let core = session.style_reader();
        let guard = PendingInput {
            view: &self.view,
            core: &core,
            last,
            scene: &self.view.scene.snapshot(),
            dup_keys: last.keyed.by_key.values().any(|nodes| nodes.len() > 1),
            #[cfg(exact_native)]
            tab_routes: last.nav.is_some()
                && self.plan.routes.iter().filter(|r| r.tab).nth(1).is_some(),
        };
        let preserved = core.visit_pending(|item| guard.preserves(item).is_some()) == Some(true);
        self.view.covered.preserved.set(Some((head, preserved)));
        preserved
    }

    /// Scroll and target checks share one projection per reader epoch and router state.
    #[cfg(exact_native)]
    pub(super) fn with_input_scene<T>(
        &self,
        read: impl FnOnce(&exact_scene::Snapshot) -> T,
    ) -> Option<T> {
        let view = &self.view;
        let session = self.session.as_ref()?;
        let base = session.core().scene_base();
        if !view.status.routed()
            && !view.status.recovering()
            && view.last.is_some()
            && (base.head == base.frozen.unwrap_or(base.acknowledged)
                || self.pending_preserves_published_input(session, base.head))
        {
            return Some(read(view.scene.snapshot()));
        }
        let cache = &view.covered.input;
        let cached = cache.take();
        if let Some((held, scene)) = cached.as_ref() {
            if *held == base.head && view.last.is_some() {
                let result = read(scene.snapshot());
                cache.set(cached);
                return Some(result);
            }
        }
        let core = session.style_reader();
        let mut numbers = view.numbers.clone();
        let tables = view
            .sites
            .project::<EDITS>(&core, &view.entries, &mut numbers)
            .ok()?
            .tables;
        core.table_work()
            .count(|c| c.pending_projected += tables.items.len() as u64);
        let mut scene = Box::new(Producer::new(view.scene.session(), view.generation).ok()?);
        scene
            .walk_projection(None, alloc::borrow::Cow::Borrowed(&tables))
            .ok()?;
        let result = read(scene.snapshot());
        cache.set(Some((base.head, scene)));
        Some(result)
    }

    fn judged(&self, id: SlotId, node: u32) -> bool {
        if !self.navigates() {
            return self.view.scene.snapshot().inert(node);
        }
        if self.view.last.is_some()
            && self
                .session
                .as_ref()
                .is_some_and(|s| self.view.status.offset_only(s.core()))
        {
            return self.published_covers(id, node);
        }
        #[cfg(test)]
        if self.tests.seed == Seed::PresentedScroll {
            return self.view.scene.snapshot().inert(node);
        }
        #[cfg(exact_native)]
        if self.view.status.dirty() && (self.view.sites.dialogs || self.view.sites.navigation) {
            return self
                .with_input_scene(|scene| self.published_covers_in(scene, id, node))
                .unwrap_or(true);
        }
        let moved = match self.view.status.dirty() {
            true => self.moved(),
            false => Moved::default(),
        };
        #[cfg(test)]
        let moved = match self.tests.seed {
            Seed::BlindCoverage => Moved::default(),
            _ => moved,
        };
        if !self.view.status.routed() && moved.is_empty() {
            return self.published_covers(id, node);
        }
        #[cfg(test)]
        if self.tests.seed == Seed::RepeatedCoverage {
            self.view.covered.forget();
        }
        let session = self.session.as_ref().expect("a mounted scroller");
        let covers = |nodes: &[u64]| {
            let covered = |at| nodes.binary_search(&number(at)).is_ok();
            session.reader().ancestor(id, covered).is_some()
        };
        if let Some(covered) = self.view.covered.read(&moved, covers) {
            return covered;
        }
        // No live scene can be made, so none takes the scroll.
        let Some(nodes) = self.live_coverage() else {
            return true;
        };
        self.view.covered.hold(&moved, &nodes);
        let covered = |at| nodes.contains(&at);
        session.reader().ancestor(id, covered).is_some()
    }

    /// Whether a change may cover an entry or uncover it: the plan has a router, or in a
    /// native catalogue a bar. A product whose links select neither holds none of what
    /// answers.
    fn navigates(&self) -> bool {
        #[cfg(exact_native)]
        if SELECT & exact_core_plan::NATIVE_BAR != 0 && self.view.sites.navigation {
            return true;
        }
        ROUTES && self.plan.router.is_some()
    }

    /// The orders of the selected tab's visits, or none where the tab is not declared.
    #[cfg(not(exact_native))]
    fn seated(&self) -> Option<core::ops::Range<u32>> {
        #[cfg(test)]
        if self.tests.seed == Seed::FlatTabs {
            return None;
        }
        let session = self.session.as_ref()?;
        let seat = self.view.covered.seat(|| routing::seat(session));
        (!seat.is_empty()).then_some(seat)
    }

    /// The same, by the published scene: its own rule, but that the stack of a declared tab
    /// is the one selected. A node newly mounted while a revision is held is not yet in the
    /// published scene, so its nearest published ancestor stands for it.
    fn published_covers(&self, id: SlotId, node: u32) -> bool {
        self.published_covers_in(&self.view.scene.snapshot(), id, node)
    }

    fn published_covers_in(&self, scene: &exact_scene::Snapshot, id: SlotId, node: u32) -> bool {
        let target = if scene.item(node).is_some() {
            node
        } else if let Some(session) = self.session.as_ref() {
            let reader = session.reader();
            let mut found = node;
            reader.ancestor(id, |at| {
                if let Some(n) = self
                    .view
                    .numbers
                    .held(at)
                    .filter(|&n| scene.item(n).is_some())
                {
                    found = n;
                    return true;
                }
                false
            });
            found
        } else {
            node
        };
        #[cfg(not(exact_native))]
        if let Some(last) = &self.view.last {
            return self.covered_in(scene, last, target);
        }
        scene.inert(target)
    }

    /// Whether a covered entry holds a node of `scene`, whose projection is `last`. Where a
    /// declared tab is selected, the entries of its stack are covered by the entries over
    /// them there, and every other entry is; an entry not mounted keeps the outlet of the
    /// one under it. The scene's own rule, which numbers the visits of every tab in one
    /// order, stands for a router with none, and is asked at once where the product's links
    /// select no tab.
    #[cfg(not(exact_native))]
    fn covered_in(
        &self,
        scene: &exact_scene::Snapshot,
        last: &publication::Projection,
        node: u32,
    ) -> bool {
        let tabs = SELECT & self.links.property_mask & exact_core_plan::TABS != 0;
        #[cfg(test)]
        let tabs = tabs || self.tests.seed == Seed::ScannedRoutes;
        if !tabs {
            return scene.inert(node);
        }
        let route = self.session.as_ref().and_then(Session::route);
        let read = || {
            #[cfg(test)]
            self.tests
                .declarations_read
                .set(self.tests.declarations_read.get() + 1);
        };
        let selected = route.and_then(|(routes, value)| routes.selected(value, read));
        #[cfg(test)]
        let selected = selected.filter(|_| self.tests.seed != Seed::FlatTabs);
        let Some(selected) = selected else {
            return scene.inert(node);
        };
        let entry = |visit: u64| {
            #[cfg(test)]
            self.tests
                .entries_read
                .set(self.tests.entries_read.get() + 1);
            Some(last.tables.sides.entries.get(&visit)?.0)
        };
        let covered = |node: u32| {
            let keyed = last.keyed.nodes.get(&node);
            let held = keyed.and_then(|(visit, _)| entry(*visit));
            let Some(held) = held.filter(|held| held.node == node) else {
                return false;
            };
            let Some(mut over) = selected.over(held.order) else {
                return true;
            };
            let mut outlet = held.outlet;
            over.any(|visit| {
                if let Some(over) = entry(visit).filter(|over| over.node != 0) {
                    outlet = over.outlet;
                }
                outlet == held.outlet
            })
        };
        core::iter::successors(Some(node), |node| scene.parent(*node)).any(covered)
    }

    /// The change the pending delta makes to the rows coverage is read from.
    fn moved(&self) -> Moved {
        let session = self.session.as_ref().expect("a booted session");
        let core = session.style_reader();
        let reader = core.reader();
        let whole = || vec![reader.epoch()];
        // A refused revision is published whole: its rows have left the delta.
        let change = match self.view.status.recovering() {
            true => None,
            false => core.pending_change(),
        };
        let (Some(change), Some(last)) = (change, &self.view.last) else {
            return whole();
        };
        let back = |row: &TextNode| row.properties.string(Sp::NavigationBack);
        let outlet = |row: &TextNode| {
            let parent = row.layout.and_then(|l| l.parent);
            let outlet = |id| reader.get(id).is_some_and(|row| back(&row).is_some());
            parent.is_some_and(|p| reader.ancestor(p, outlet).is_some())
        };
        // What a row says: its key, where it has an outlet, and whether it is one itself.
        let says = |row: &TextNode| {
            let key = row.properties.owned(Sp::NavigationKey);
            let key = key.ok().flatten().and_then(|key| key.parse::<u64>().ok());
            (key.filter(|_| outlet(row)), back(row).is_some())
        };
        let said = |number: u32| {
            let key = last.keyed.nodes.get(&number).map(|(key, _)| *key);
            (key, last.keyed.backs.contains(&number))
        };
        let held = |id: SlotId| self.view.numbers.held(id).map_or((None, false), said);
        let (mut moved, mut made) = (Vec::new(), Vec::new());
        let created = change.created.iter().filter_map(|id| reader.get(*id));
        for (row, published) in (created.map(|row| (row, (None, false))))
            .chain((change.updated.iter()).map(|row| (row.clone(), held(row.id))))
        {
            let now = says(&row);
            if now != published {
                let keyed = now.0.map_or(0, |_| KEYED);
                let back = if now.1 { BACK } else { 0 };
                moved.extend([number(row.id), keyed | back, now.0.unwrap_or(0)]);
                made.extend(now.0);
            }
        }
        for id in change.removed {
            if held(id) != (None, false) {
                moved.extend([number(id), REMOVED, 0]);
            }
        }
        // Of two nodes with one key the first in order is the entry's, and an order that
        // changes may exchange them.
        let mut keys: BTreeSet<u64> = last.keyed.by_key.keys().copied().collect();
        let repeated = last.keyed.by_key.values().any(|nodes| nodes.len() > 1)
            || made.into_iter().any(|key| !keys.insert(key));
        if repeated && !change.parents.is_empty() {
            return whole();
        }
        moved
    }

    /// What the live scene covers, read from a projection of every node.
    fn live_coverage(&self) -> Option<BTreeSet<SlotId>> {
        let session = self.session.as_ref()?;
        let core = &session.style_reader();
        let mut numbers = self.view.numbers.clone();
        let projection = (self.view.sites).project::<EDITS>(core, &self.view.entries, &mut numbers);
        let tables = projection.ok()?.tables;
        core.table_work()
            .count(|c| c.pending_projected += tables.items.len() as u64);
        #[cfg(not(exact_native))]
        let nodes = covered(tables.sides.entries.values(), self.seated().as_ref());
        #[cfg(exact_native)]
        let nodes = {
            let mut producer =
                Producer::new(self.view.scene.session(), self.view.generation).ok()?;
            producer.walked(tables).ok()?;
            let scene = producer.snapshot();
            let entries = scene.entries().into_iter().map(|(entry, _)| entry.node);
            let whole = scene.rows::<exact_scene::Covered>().values();
            let whole = whole.map(|(row, _)| row.node);
            let nodes = entries.chain(whole).filter(|node| *node != 0);
            nodes.filter(|node| scene.inert(*node)).collect::<Vec<_>>()
        };
        let reader = core.reader();
        let resolve = |node: u32| numbers.resolve(&reader, node);
        Some(nodes.into_iter().filter_map(resolve).collect())
    }
}

struct PendingInput<'a, const SELECT: u32> {
    view: &'a state::PublicationState<SELECT>,
    core: &'a exact_core_plan::paint::Reader<'a>,
    last: &'a publication::Projection,
    scene: &'a exact_scene::Snapshot,
    dup_keys: bool,
    #[cfg(exact_native)]
    tab_routes: bool,
}

impl<'a, const SELECT: u32> PendingInput<'a, SELECT> {
    fn row_error(&self, row: &TextNode, site: exact_core_plan::Site) -> bool {
        #[cfg(feature = "development")]
        if self.view.sites.has_unsupported_colour(site.declaration) {
            return true;
        }
        #[cfg(exact_native)]
        if row.properties.string(Sp::Href).is_some_and(|h| {
            h.with_str(|s| {
                !s.is_empty()
                    && (!s.starts_with('/') || s.starts_with("//"))
                    && !valid_href_scheme(s)
            })
        }) {
            return true;
        }
        site.node_type == NodeType::Head as u8
            || (SELECT & exact_core_plan::PROPERTY_WORDS != 0
                && row.properties.role().is_none()
                && row.properties.string(Sp::RoleTokens).is_some())
    }

    // A missing site, parent or published row needs the same walk as a changed input fact.
    fn preserves(&self, item: PendingItem<'_>) -> Option<()> {
        match item {
            PendingItem::Created(row) => self.row(row, true),
            PendingItem::Updated(row) => self.row(row, false),
            PendingItem::Parent(id) => {
                self.independent(id)?;
                (!self.dup_keys).then_some(())
            }
            PendingItem::Removed(id) => {
                let node = self.independent(id)?;
                #[cfg(exact_native)]
                if let Some(nav) = &self.last.nav {
                    let name = nav.nodes.get(&node)?.props.name.as_deref();
                    if name.is_some_and(|s| nav.watched_names.contains(s))
                        || self
                            .scene
                            .parent(node)
                            .is_some_and(|p| nav.routes.contains_key(&p))
                    {
                        return None;
                    }
                }
                let flags = self.scene.item(node)?.node.flags;
                (!self.last.keyed.holds(node) && flags & flag::AUTHOREDINERT == 0).then_some(())
            }
        }
    }

    fn independent(&self, id: SlotId) -> Option<u32> {
        let node = self.view.numbers.held(id)?;
        if self.scene.item(node)?.node.kind == Kind::Head as u32 {
            return None;
        }
        #[cfg(exact_native)]
        if self.last.nav.as_ref().is_some_and(|nav| {
            nav.touches_chrome(node, self.tab_routes, &self.last.tables.sides, self.scene)
        }) || (self.view.sites.dialogs
            && (self.last.dialogs.has_dialog_binding(node)
                || self.last.dialogs.in_dialog(self.scene, node)))
        {
            return None;
        }
        Some(node)
    }

    fn row(&self, row: &TextNode, created: bool) -> Option<()> {
        let sites = &self.view.sites;
        let (kind, site) = sites.site(self.core, row.id)?;
        let p = &row.properties;
        if publication::navigates(row) || self.row_error(row, site) {
            return None;
        }
        #[cfg(exact_native)]
        if sites.dialogs && row_touches_dialogs(p) {
            return None;
        }
        let carried = SELECT & exact_core_plan::CARRIED != 0;
        let inert = carried && p.flag(PropId::Inert as u16) == Some(true);
        let parent = row.layout.and_then(|l| l.parent);
        if created {
            // The parent splice checks where the new subtree attaches.
            #[cfg(exact_native)]
            if let Some(nav) = &self.last.nav {
                if p.string(Sp::NavigationBar).is_some()
                    || p.string(Sp::NavigationScroll).is_some()
                    || p.string(Sp::SemanticTag).is_some_and(|s| s == "header")
                    || p.string(Sp::Id)
                        .is_some_and(|id| id.with_str(|s| nav.watched_names.contains(s)))
                {
                    return None;
                }
            }
            return (!inert && parent.is_some()).then_some(());
        }
        let node = self.independent(row.id)?;
        let published = &self.scene.item(node)?.node;
        let hidden = kind == Kind::Box && site.node_type == NodeType::Text as u8;
        let disabled = carried && p.flag(PropId::Disabled as u16) == Some(true);
        if self.last.keyed.holds(node)
            || parent.map(|p| self.view.numbers.held(p)) != self.scene.parent(node).map(Some)
            || (inert || hidden) != (published.flags & flag::AUTHOREDINERT != 0)
            || disabled != (published.flags & flag::DISABLED != 0)
        {
            return None;
        }
        if site.node_type == NodeType::Control as u8 {
            let (current, _) =
                publication::Sites::<SELECT>::kind(&sites.plan, site, Some(row), sites.hidden_text)
                    .ok()?;
            if current as u32 != published.kind {
                return None;
            }
        }
        #[cfg(exact_native)]
        {
            let published_href = self
                .scene
                .row::<exact_scene::Href>(node)
                .map_or("", |(_, href)| href.as_str());
            let same_href = p.string(Sp::Href).map_or_else(
                || published_href.is_empty(),
                |href| href.with_str(|s| s == published_href),
            );
            let interactive = self
                .core
                .reader_extended(row.id)
                .and_then(|e| e.interactive)
                .unwrap_or(true);
            let effect = self.scene.row::<exact_scene::Effect>(node);
            if !same_href || interactive != effect.is_none_or(|(r, _)| r.interactive != 0) {
                return None;
            }
            #[cfg(target_os = "ios")]
            if SELECT & exact_core_plan::PROPERTY_WORDS != 0
                && kind == Kind::Text
                && site.press
                && (p.role() == Some(exact_scene::Role::Button as u32)
                    && parent
                        .and_then(|id| sites.site(self.core, id))
                        .is_some_and(|(k, _)| k == Kind::Text))
                    != (published.flags & flag::PRESSABLE != 0)
            {
                return None;
            }
            if let Some(nav) = &self.last.nav {
                let update =
                    crate::native::Navigation::extract(node, row, site, &sites.plan, None).ok()?;
                if update.route.is_some() || nav.nodes.get(&node)?.props != update.props {
                    return None;
                }
            }
        }
        Some(())
    }
}

#[cfg(exact_native)]
fn row_touches_dialogs(p: &exact_core::scene_delta::Properties) -> bool {
    p.string(Sp::SemanticTag).is_some_and(|s| s == "dialog")
        || p.string(Sp::RoleTokens)
            .is_some_and(|s| s.with_str(exact_core_plan::native_tables::is_alertdialog_role))
        || p.string(Sp::Id).is_some()
        || crate::native::has_dialog_prop(p)
}

#[cfg(exact_native)]
pub(crate) fn valid_href_scheme(href: &str) -> bool {
    href.split_once(':').is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme.chars().enumerate().all(|(i, c)| {
                c.is_ascii_alphabetic() || (i > 0 && (c.is_ascii_digit() || "+-.".contains(c)))
            })
    })
}
