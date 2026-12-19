//! What a consumer may ask of the last revision it applied. Each answer is derived here from
//! the records, once, so no host decides it again.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;

/// Each scroller's live offset, which the platform owns while it scrolls.
pub type Offset<'a> = &'a dyn Fn(u32) -> (f32, f32);

pub(crate) fn input_read<T>(facts: Option<&Facts>, read: impl FnOnce() -> T) -> T {
    if let Some(facts) = facts {
        facts.count_input();
    }
    read()
}

// An active sheet ends authored inheritance after its own flag.
pub(crate) fn inert_at(blocked: bool, modal: impl FnOnce() -> bool) -> Option<bool> {
    if blocked {
        Some(true)
    } else if modal() {
        Some(false)
    } else {
        None
    }
}

struct StackEntry<'a>(
    &'a (Entry, String),
    #[cfg(all(test, exact_native))] Option<&'a std::cell::Cell<usize>>,
);

impl StackEntry<'_> {
    fn order(&self) -> (u32, u64) {
        let (entry, _) = self.0;
        (entry.stack_order(), entry.visit)
    }
}

impl Ord for StackEntry<'_> {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        #[cfg(all(test, exact_native))]
        if let Some(comparisons) = self.1 {
            comparisons.update(|n| n + 1);
        }
        self.order().cmp(&other.order())
    }
}

impl PartialOrd for StackEntry<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Eq for StackEntry<'_> {}

impl PartialEq for StackEntry<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.order() == other.order()
    }
}

impl Snapshot {
    pub fn item(&self, node: u32) -> Option<&Item> {
        self.items.get(&node)
    }

    /// Scene roots in structural order, including covered entries.
    pub fn roots(&self) -> &[u32] {
        &self.roots
    }

    /// The node's parent; none for a root.
    pub fn parent(&self, node: u32) -> Option<u32> {
        self.parents.get(&node).copied()
    }

    /// A node's row in a side table.
    pub fn row<R: Side>(&self, node: u32) -> Option<&(R, String)> {
        self.rows::<R>().get(&u64::from(node))
    }

    /// Every row of a side table, borrowed: [`Self::tables`] clones the whole scene.
    pub fn rows<R: Side>(&self) -> &Rows<R> {
        R::of(&self.sides)
    }

    /// The navigation entries, each with its URL, in the router's order. Out of line: each
    /// host reads it after every apply.
    #[inline(never)]
    pub fn entries(&self) -> Vec<&(Entry, String)> {
        self.ordered_entries::<false>(
            #[cfg(all(test, exact_native))]
            (None, false),
        )
    }

    // The comparison counter a native test passes shares the rows' lifetime.
    #[cfg_attr(not(all(test, exact_native)), allow(clippy::needless_lifetimes))]
    pub(crate) fn ordered_entries<'a, const COUNT: bool>(
        &'a self,
        #[cfg(all(test, exact_native))] (comparisons, seed_heap): (
            Option<&'a std::cell::Cell<usize>>,
            bool,
        ),
    ) -> Vec<&'a (Entry, String)> {
        let mut entries: Vec<_> = self
            .sides
            .entries
            .values()
            .map(|row| {
                #[cfg(test)]
                if COUNT {
                    self.work.count(|work| work.entry_reads += 1);
                }
                StackEntry(
                    row,
                    #[cfg(all(test, exact_native))]
                    comparisons,
                )
            })
            .collect();
        #[cfg(not(exact_native))]
        if !entries.is_sorted() {
            entries = alloc::collections::BinaryHeap::from(entries).into_sorted_vec();
        }
        #[cfg(exact_native)]
        if let Some(split) = entries.windows(2).position(|pair| pair[0] > pair[1]) {
            let middle = split + 1;
            let (left, right) = entries.split_at(middle);
            // Unselected tab visits commonly follow a selected stack in visit order.
            // Move their ordered run before the selected suffix in one rotation.
            let prefix = left.iter().take_while(|entry| *entry <= &right[0]).count();
            let rotate = right.last() < left.get(prefix) && right.is_sorted();
            #[cfg(all(test, exact_native))]
            let rotate = rotate && !seed_heap;
            if rotate {
                entries[prefix..].rotate_left(middle - prefix);
            } else {
                entries = alloc::collections::BinaryHeap::from(entries).into_sorted_vec();
            }
        }
        entries.into_iter().map(|ordered| ordered.0).collect()
    }

    /// The applied tables, in preorder, as a fresh walk would make them.
    pub fn tables(&self) -> Tables {
        let ids = self.roots.iter().flat_map(|&r| self.preorder(r, false));
        let items = ids.map(|n| self.items[&n].clone()).collect();
        Tables { roots: self.roots.clone(), items, sides: self.sides.clone() }
    }

    /// The authored role, else the kind's.
    pub fn role(&self, node: u32) -> Option<Role> {
        let authored = self.row::<Authored>(node).and_then(|(r, _)| Role::of(r.role));
        Some(authored.unwrap_or(Kind::of(self.items.get(&node)?.node.kind)?.role()))
    }

    /// The object `host` makes for the node: its kind's tier, raised by its rows in the tables
    /// that raise one.
    pub fn tier(&self, node: u32, host: Host) -> Option<Tier> {
        let n = self.items.get(&node)?.node;
        Some(self.sides.tier(node, host, Kind::of(n.kind)?.tier(host, n.flags)))
    }

    /// The accessible name: the authored label, else, for a role named by its content, its
    /// text in reading order. Paragraphs are separated by spaces, inline runs carry their own.
    pub fn name(&self, node: u32) -> Option<String> {
        self.name_in(node, true)
    }

    /// The content name for inspection, including covered entry roots and descendants.
    pub fn content_name(&self, node: u32) -> Option<String> {
        self.name_in(node, false)
    }

    fn name_in(&self, node: u32, live: bool) -> Option<String> {
        if let Some((_, label)) = self.row::<Label>(node) {
            return Some(label.clone());
        }
        let mut name = String::new();
        if !self.role(node)?.from_content() {
            return Some(name);
        }
        let mut in_paragraph = false;
        self.walk_preorder(node, live, &mut |_| {}, &mut |item| {
            let id = item.node.node;
            if id != node
                && self.row::<Authored>(id).is_some_and(|(r, _)| r.state & state::HIDDEN != 0)
            {
                return false;
            }
            let text = item.node.kind == Kind::Text as u32;
            // The outer Text starts a paragraph even when only its leaves have strings.
            in_paragraph = in_paragraph
                && text
                && self
                    .parent(id)
                    .and_then(|p| self.item(p))
                    .is_some_and(|parent| parent.node.kind == Kind::Text as u32);
            let label = self.row::<Label>(id).map(|(_, s)| s);
            if let Some(part) =
                label.or_else(|| self.row::<Text>(id).map(|(_, s)| s)).filter(|s| !s.is_empty())
            {
                if !in_paragraph && !name.is_empty() {
                    name.push(' ');
                }
                name.push_str(part);
                in_paragraph = text;
            }
            label.is_none()
        });
        Some(name)
    }

    /// Whether authored inertness or a covered entry prevents input and accessibility.
    pub fn inert(&self, node: u32) -> bool {
        self.inert_reading(node, None, self.authored_inert != 0)
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn counted_inert(&self, node: u32, work: &core::cell::Cell<[usize; 3]>) -> bool {
        let facts = Facts { work: Some(work), ..Facts::default() };
        self.inert_reading(node, Some(&facts), self.has_authored_inert())
    }

    pub(crate) fn inert_reading(&self, node: u32, facts: Option<&Facts>, inherits: bool) -> bool {
        self.inert_reading_skipping(node, facts, inherits, self.has_coverage(), None)
    }

    fn inert_reading_skipping(
        &self,
        node: u32,
        facts: Option<&Facts>,
        mut inherits: bool,
        coverage: bool,
        skip_table_cover: Option<u32>,
    ) -> bool {
        let mut at = Some(node);
        while let Some(id) = at.filter(|_| coverage || inherits) {
            if coverage && self.covered_at(id, facts, skip_table_cover) {
                return true;
            }
            if inherits {
                let own = input_read(facts, || {
                    self.item(id).is_some_and(|i| i.node.flags & flag::AUTHOREDINERT != 0)
                });
                match inert_at(own, || self.modals.contains(&id)) {
                    Some(true) => return true,
                    Some(false) => inherits = false,
                    None => {}
                }
            }
            at = input_read(facts, || self.parent(id));
        }
        false
    }

    /// Whether a later entry or a platform cover hides this part of the scene.
    pub fn navigation_covered(&self, node: u32) -> bool {
        self.inert_reading(node, None, false)
    }

    /// Nodes where a cover starts. Retained trees can hide the subtree at its root.
    pub fn cover_roots(&self) -> impl Iterator<Item = u32> + '_ {
        let roots = self.covered.iter().copied();
        #[cfg(exact_native)]
        let roots = roots.chain(
            self.rows::<Covered>().values().filter_map(|(r, _)| (r.whole != 0).then_some(r.node)),
        );
        roots
    }

    /// Authored inertness, including inheritance across the tree up to a sheet boundary.
    pub fn authored_inert(&self, node: u32) -> bool {
        self.inert_reading_skipping(node, None, self.has_authored_inert(), false, None)
    }

    fn has_coverage(&self) -> bool {
        self.has_covered() || !self.covered.is_empty()
    }

    fn covered_at(&self, id: u32, facts: Option<&Facts>, _skip: Option<u32>) -> bool {
        #[cfg(exact_native)]
        if _skip != Some(id)
            && (facts.is_some() || self.has_covered())
            && input_read(facts, || self.row::<Covered>(id)).is_some_and(|(r, _)| r.whole != 0)
        {
            return true;
        }
        input_read(facts, || self.covered.contains(&id))
    }

    /// Whether `node` is an active tab control projected onto a native `UITabBarController`
    /// item (`Table::TabBarItem` under a visible `Table::TabBar`), or an active header bar
    /// button projected onto a native `UINavigationBar` `UIBarButtonItem` (`Table::ChromeItem`
    /// under a visible `Table::Chrome`). Skips ONLY the bar's own native-chrome cover while
    /// preserving authored `inert`, open modals, and any other cover.
    fn is_native_chrome_item(&self, id: u32, facts: Option<&Facts>) -> bool {
        #[cfg(exact_native)]
        {
            if let Some((item, _)) = input_read(facts, || self.row::<crate::TabBarItem>(id)) {
                if let Some((bar, _)) = input_read(facts, || self.row::<crate::TabBar>(item.bar)) {
                    let bar_visible = bar.hidden == 0;
                    let enabled = item.flags & (1 << 1) == 0;
                    let modal_open = !self.modals.is_empty();
                    if !bar_visible || !enabled || modal_open {
                        return false;
                    }
                    return !self.inert_reading_skipping(
                        id,
                        facts,
                        self.authored_inert != 0,
                        self.has_coverage(),
                        Some(item.bar),
                    );
                }
            }
            if let Some((item, _)) = input_read(facts, || self.row::<crate::ChromeItem>(id)) {
                if let Some((chrome, _)) =
                    input_read(facts, || self.row::<crate::Chrome>(item.route))
                {
                    let bar_visible = chrome.bar != 2 && chrome.header == item.header;
                    let enabled = item.flags & (1 << 1) == 0;
                    let readout = item.flags & (1 << 5) != 0;
                    if !bar_visible || !enabled || readout {
                        return false;
                    }
                    if !self.modals.is_empty() && !self.modals.contains(&item.route) {
                        return false;
                    }
                    return !self.inert_reading_skipping(
                        id,
                        facts,
                        self.authored_inert != 0,
                        self.has_coverage(),
                        Some(item.header),
                    );
                }
            }
        }
        let _ = (id, facts);
        false
    }

    fn authored_in_walk(&self, item: &Item, inherited: bool) -> bool {
        inert_at(item.node.flags & flag::AUTHOREDINERT != 0, || {
            inherited && self.modals.contains(&item.node.node)
        })
        .unwrap_or(inherited)
    }

    /// The subtree under `node` in preorder, without inert subtrees when `live`.
    fn preorder(&self, node: u32, live: bool) -> Vec<u32> {
        self.preorder_visiting(node, live, &mut || {})
    }

    fn preorder_visiting(&self, node: u32, live: bool, visit: &mut impl FnMut()) -> Vec<u32> {
        let mut out = Vec::new();
        self.walk_preorder(node, live, &mut |_| visit(), &mut |item| {
            out.push(item.node.node);
            true
        });
        out
    }

    // A consumer that has read a whole subtree (for example an authored label)
    // can decline its children without changing the live traversal rules.
    fn walk_preorder(
        &self,
        node: u32,
        live: bool,
        visit: &mut impl FnMut(usize),
        enter: &mut impl FnMut(&Item) -> bool,
    ) {
        if live && self.authored_inert != 0 {
            return self.preorder_live(node, visit, enter);
        }
        // Keep only later siblings on the stack. A single caption can
        // descend through its entire chain without reserving any slots.
        let mut next = Some(node);
        let mut stack = Vec::new();
        while let Some(id) = next.take().or_else(|| stack.pop()) {
            visit(stack.capacity());
            if let Some(item) =
                self.items.get(&id).filter(|_| !live || !self.covered_at(id, None, None))
            {
                if enter(item) {
                    next = item.children.first().copied();
                    stack.extend(item.children.iter().skip(1).rev());
                }
            }
        }
    }

    fn preorder_live(
        &self,
        node: u32,
        visit: &mut impl FnMut(usize),
        enter: &mut impl FnMut(&Item) -> bool,
    ) {
        let parent = self.parent(node);
        if parent.is_some_and(|id| self.navigation_covered(id)) {
            return;
        }
        let inherited = parent.is_some_and(|id| self.inert(id));
        let mut next = Some((node, inherited));
        let mut stack = Vec::new();
        while let Some((id, inherited)) = next.take().or_else(|| stack.pop()) {
            visit(stack.capacity());
            let Some(item) = self.item(id).filter(|_| !self.covered_at(id, None, None)) else {
                continue;
            };
            let inert = self.authored_in_walk(item, inherited);
            let descend = if inert { !self.modals.is_empty() } else { enter(item) };
            if descend {
                next = item.children.first().map(|&child| (child, inert));
                stack.extend(item.children.iter().skip(1).rev().map(|&child| (child, inert)));
            }
        }
    }

    /// Reading order, which is also sequential focus order: the child lists in preorder,
    /// without inert entries.
    pub fn reading_order(&self) -> Vec<u32> {
        self.roots.iter().flat_map(|&r| self.preorder(r, true)).collect()
    }

    /// Reading order with one observation per traversal step, including covered roots.
    #[doc(hidden)]
    pub fn reading_order_visiting(&self, mut visit: impl FnMut()) -> Vec<u32> {
        self.roots.iter().flat_map(|&r| self.preorder_visiting(r, true, &mut visit)).collect()
    }

    /// All nodes in structural reading order, including covered entries for inspection.
    pub fn all_reading_order(&self) -> Vec<u32> {
        self.roots.iter().flat_map(|&r| self.preorder(r, false)).collect()
    }

    /// A frame in window coordinates before live scrolling or transforms.
    pub fn window_frame(&self, node: u32) -> Option<(f32, f32, f32, f32)> {
        let n = self.item(node)?.node;
        let (mut x, mut y, mut at) = (n.x, n.y, node);
        while let Some(p) = self.parent(at) {
            let n = self.item(p)?.node;
            (x, y, at) = (x + n.x, y + n.y, p);
        }
        Some((x, y, n.width, n.height))
    }

    /// The measured first text baseline from the top of the text box, in points.
    pub fn text_baseline(&self, node: u32) -> Option<f32> {
        #[cfg(exact_typography)]
        {
            self.row::<Text>(node)?;
            let baseline = self.row::<TextStyle>(node)?.0.baseline;
            (baseline > 0.).then_some(baseline)
        }
        #[cfg(not(exact_typography))]
        {
            let _ = node;
            None
        }
    }

    /// The intersected scroll clips of ancestors, in window space at offset zero.
    /// A node clips descendants, never its own paint or a sibling's.
    pub fn scroll_clip(&self, node: u32) -> Option<(f32, f32, f32, f32)> {
        let (mut at, mut clip) = (self.parent(node), None::<(f32, f32, f32, f32)>);
        while let Some(id) = at {
            if let Some((r, _)) = self.row::<ClipRect>(id) {
                let (x, y, _, _) = self.window_frame(id)?;
                let rect = (x + r.x, y + r.y, r.width, r.height);
                clip = Some(match clip {
                    None => rect,
                    Some((a, b, w, h)) => {
                        let (left, top) = (a.max(rect.0), b.max(rect.1));
                        let right = (a + w).min(rect.0 + rect.2).max(left);
                        let bottom = (b + h).min(rect.1 + rect.3).max(top);
                        (left, top, right - left, bottom - top)
                    }
                });
            }
            at = self.parent(id);
        }
        clip
    }

    /// Input eligibility, including the covered-entry gate.
    #[cfg(exact_native)]
    fn native_pointer(&self, node: u32) -> bool {
        self.row::<Effect>(node).is_none_or(|(r, _)| r.interactive != 0)
    }
    pub fn takes_input(&self, node: u32) -> bool {
        #[cfg(exact_native)]
        if !self.native_pointer(node) {
            return false;
        }
        self.item(node).is_some_and(|i| takes(i.node.flags) && !self.inert(node))
    }

    /// Preorder with each sibling list stably sorted by the producer's stacking rank.
    pub fn paint_order(&self) -> Vec<u32> {
        let mut out = Vec::new();
        let mut stack: Vec<_> = self.roots.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            out.push(n);
            stack.extend(self.ordered_children(n).into_iter().rev());
        }
        out
    }

    fn ordered_children(&self, node: u32) -> Vec<u32> {
        let mut children = self.items[&node].children.clone();
        children.sort_by_key(|&c| self.row::<PaintOrder>(c).map_or(0, |(r, _)| r.rank));
        children
    }

    /// The topmost node that takes input whose hit region (its frame and slop) holds the
    /// point inside every ancestor's clip, given each scroller's live offset, which the
    /// platform owns while it scrolls.
    pub fn hit(&self, x: f32, y: f32, offset: Offset) -> Option<u32> {
        self.roots.iter().rev().find_map(|&r| {
            self.hit_in(
                r,
                (0., 0.),
                (x, y),
                offset,
                false,
                #[cfg(test)]
                &|| {},
            )
        })
    }

    fn hit_in(
        &self,
        id: u32,
        origin: (f32, f32),
        at: (f32, f32),
        offset: Offset,
        inherited: bool,
        #[cfg(test)] visit: &dyn Fn(),
    ) -> Option<u32> {
        #[cfg(test)]
        visit();
        let item = self.item(id).filter(|_| !self.covered_at(id, None, None))?;
        let inert = self.authored_inert != 0 && self.authored_in_walk(item, inherited);
        if inert && self.modals.is_empty() {
            return None;
        }
        let (n, s) = (&item.node, self.row::<Slop>(id).map_or(Slop::default(), |(s, _)| *s));
        let (ox, oy) = (origin.0 + n.x, origin.1 + n.y);
        let within =
            |x: f32, y: f32, w: f32, h: f32| at.0 >= x && at.0 < x + w && at.1 >= y && at.1 < y + h;
        let scrolls = n.flags & flag::SCROLLS != 0;
        // A ClipRect bounds descendants only, in the owner's box before its own offset (R16).
        let open = |(c, _): &(ClipRect, String)| within(ox + c.x, oy + c.y, c.width, c.height);
        if self.row(id).is_none_or(open) {
            let (sx, sy) = if scrolls { offset(id) } else { (0., 0.) };
            let mut hits = self.ordered_children(id).into_iter().rev().filter_map(|c| {
                self.hit_in(
                    c,
                    (ox - sx, oy - sy),
                    at,
                    offset,
                    inert,
                    #[cfg(test)]
                    visit,
                )
            });
            if let Some(hit) = hits.next() {
                return Some(hit);
            }
        }
        #[cfg(exact_native)]
        if !self.native_pointer(id) {
            return None;
        }
        let (w, h) = (n.width + s.left + s.right, n.height + s.top + s.bottom);
        (takes(n.flags) && within(ox - s.left, oy - s.top, w, h) && !inert).then_some(id)
    }

    /// The node an input names, if it is still what was shown: held at the generation the
    /// input saw, and not inert. A row rebound to another item since has another generation.
    pub fn resolve(&self, target: &Target) -> Refused<u32> {
        let node = target.node;
        let message = match self.target_refusal(target, None, None) {
            None => return Ok(node),
            Some(TargetRefusal::Ahead(held)) => format!("input against revision {} is ahead of the held {held}; resolve it after that revision applies", target.revision),
            Some(TargetRefusal::Gone) => format!("node {node} is gone; the input is dropped"),
            Some(TargetRefusal::Rebound(held)) => format!("node {node} generation {} is stale against the held {held}: it was rebound; the input is dropped", target.generation),
            #[cfg(exact_native)]
            Some(TargetRefusal::Pointer) => format!("node {node} has pointer-events none; target an eligible descendant"),
            Some(TargetRefusal::Inert) => format!("node {node} is inert; target a control outside the inert or covered subtree"),
            Some(TargetRefusal::Kind) => format!("node {node} takes no input; the input is dropped"),
        };
        Err(message)
    }

    #[doc(hidden)]
    pub fn accepts_target(&self, target: &Target) -> bool {
        self.target_refusal(target, None, None).is_none()
    }

    pub(crate) fn target_refusal(
        &self,
        target: &Target,
        facts: Option<&Facts>,
        observation: Option<Observed>,
    ) -> Option<TargetRefusal> {
        let observed_scroll = matches!(observation, Some(Observed::Scroll));
        let node = target.node;
        if !observed_scroll {
            let held = input_read(facts, || self.header.revision);
            if target.revision > held {
                return Some(TargetRefusal::Ahead(held));
            }
        }
        match input_read(facts, || self.items.get(&node)).map(|i| (i.node.generation, i.node.flags))
        {
            None => Some(TargetRefusal::Gone),
            Some((g, _)) if g != target.generation => Some(TargetRefusal::Rebound(g)),
            Some((_, flags)) if observed_scroll && flags & flag::SCROLLS == 0 => {
                Some(TargetRefusal::Kind)
            }
            #[cfg(exact_native)]
            Some(_) if !observed_scroll && !input_read(facts, || self.native_pointer(node)) => {
                Some(TargetRefusal::Pointer)
            }
            Some(_)
                if self.inert_reading(node, facts, self.authored_inert != 0)
                    && !self.is_native_chrome_item(node, facts) =>
            {
                Some(TargetRefusal::Inert)
            }
            Some((_, flags)) if !observed_scroll && !takes(flags) => Some(TargetRefusal::Kind),
            Some(_) => None,
        }
    }
}

pub(crate) enum TargetRefusal {
    Ahead(u64),
    Gone,
    Rebound(u32),
    #[cfg(exact_native)]
    Pointer,
    Inert,
    Kind,
}

pub(crate) fn takes(flags: u32) -> bool {
    flags & (flag::PRESSABLE | flag::EDITABLE) != 0 && flags & flag::DISABLED == 0
}

#[cfg(exact_scene_colours)]
impl Snapshot {
    /// A drawing reader without a platform palette stops before projecting the snapshot.
    pub fn require_literal_colours(&self, reader: &str) -> Refusal {
        let mut rows = self.sides.colour_roles.values();
        rows.find_map(|(row, _)| row.refusal(reader)).map_or(Ok(()), Err)
    }
}

#[cfg(exact_scene_admission)]
#[derive(Default)]
struct TitleChoice {
    depth: usize,
    nodes: Ids,
}

#[cfg(exact_scene_admission)]
impl TitleChoice {
    fn consider(&mut self, node: u32, depth: usize) {
        if depth > self.depth {
            self.depth = depth;
            self.nodes.clear();
        }
        if depth == self.depth {
            self.nodes.insert(node);
        }
    }

    fn resolve<'a, 's>(
        &self,
        scene: &'s Snapshot,
        order: impl FnOnce() -> &'a [u32],
    ) -> Option<&'s str> {
        let id = match self.nodes.len() {
            0 => return None,
            1 => *self.nodes.first()?,
            _ => *order().iter().rev().find(|id| self.nodes.contains(id))?,
        };
        scene.row::<DocumentTitle>(id).map(|(_, title)| title.as_str())
    }
}

#[cfg(exact_scene_admission)]
impl Snapshot {
    fn title_scope(&self, node: u32, at_root: impl Fn(u32) -> bool) -> Option<(u32, usize)> {
        if self.authored_inert(node) {
            return None;
        }
        let mut depth = 0;
        let mut id = node;
        loop {
            if at_root(id) {
                return Some((id, depth));
            }
            if self.covered.contains(&id) {
                return None;
            }
            let parent = self.parent(id);
            // A bar replaces the header's views, leaving its metadata on the route.
            #[cfg(exact_native)]
            if self.has_covered() && self.row::<Covered>(id).is_some_and(|(r, _)| r.whole != 0) {
                let (chrome, _) = self.row::<Chrome>(parent?)?;
                if chrome.header != id || chrome.bar != exact_schema::bars::Bar::Header as u32 {
                    return None;
                }
            }
            let Some(next) = parent else { return Some((id, depth)) };
            id = next;
            depth += 1;
        }
    }

    /// The deepest active title, with later structural document order winning a tie.
    pub fn document_title<'a>(&self, order: impl FnOnce() -> &'a [u32]) -> Option<&str> {
        let mut choice = TitleChoice::default();
        for (row, _) in self.sides.titles.values() {
            if let Some((_, depth)) = self.title_scope(row.node, |_| false) {
                choice.consider(row.node, depth);
            }
        }
        choice.resolve(self, order)
    }

    /// Resolve metadata within each mounted visit, including pages below the top.
    /// Emit an absent title too so a retained item can return to its native default.
    pub fn visit_titles<'a, 's>(
        &'s self,
        order: impl Fn() -> &'a [u32],
        mut emit: impl FnMut(u64, Option<&'s str>),
    ) {
        let mut visits: BTreeMap<_, _> = self
            .sides
            .entries
            .values()
            .filter(|(entry, _)| entry.node != 0)
            .map(|(entry, _)| (entry.node, (entry.visit, TitleChoice::default())))
            .collect();
        for (row, _) in self.sides.titles.values() {
            let Some((root, depth)) = self.title_scope(row.node, |id| visits.contains_key(&id))
            else {
                continue;
            };
            if let Some((_, choice)) = visits.get_mut(&root) {
                choice.consider(row.node, depth);
            }
        }
        for (visit, choice) in visits.values() {
            emit(*visit, choice.resolve(self, &order));
        }
    }
}

impl Snapshot {
    /// The published entry for a visit.
    pub fn entry(&self, visit: u64) -> Option<&Entry> {
        self.sides.entries.get(&visit).map(|(entry, _)| entry)
    }

    /// Whether the published field has an enabled single-line submit handler.
    pub fn field_accepts_submit(&self, node: u32) -> bool {
        self.item(node).is_some_and(|item| item.node.flags & flag::FIELDSUBMIT != 0)
    }
}

#[cfg(all(test, exact_native))]
mod authored_inert_tests {
    use super::*;

    #[cfg(exact_scene_admission)]
    fn nested_titles() -> Snapshot {
        let mut scene = Snapshot::default();
        scene.roots.push(1);
        for (id, children) in
            [(1, vec![2, 3]), (2, vec![]), (3, vec![4, 5]), (4, vec![]), (5, vec![])]
        {
            let node = Node { node: id, ..Node::default() };
            scene.put_item(Item { node, children });
        }
        scene.parents.extend([(2, 1), (3, 1), (4, 3), (5, 3)]);
        scene
    }

    #[cfg(exact_scene_admission)]
    #[test]
    fn history_titles_belong_to_the_nearest_visit_even_when_covered() {
        let mut scene = nested_titles();
        for (visit, node) in [(11, 1), (12, 3)] {
            let entry = Entry { visit, node, ..Entry::default() };
            scene.sides.entries.insert(visit, (entry, String::new()));
        }
        for (id, title) in [(2, "Root"), (4, "Detail"), (5, "Earlier")] {
            scene.sides.titles.insert(id.into(), (DocumentTitle::new(id), title.into()));
        }
        let unique = || panic!("distinct visits do not need reading order");
        scene.covered.insert(1);
        assert_eq!(scene.document_title(unique), None);
        let mut titles = BTreeMap::new();
        scene.visit_titles(
            || &[1, 2, 3, 5, 4],
            |visit, title| {
                titles.insert(visit, title);
            },
        );
        assert_eq!(titles, BTreeMap::from([(11, Some("Root")), (12, Some("Detail"))]));
        scene.sides.titles.remove(&2);
        scene.sides.titles.remove(&5);
        scene.sides.titles.get_mut(&4).unwrap().1 = "Renamed".into();
        let mut titles = BTreeMap::new();
        scene.visit_titles(unique, |visit, title| {
            titles.insert(visit, title);
        });
        assert_eq!(titles, BTreeMap::from([(11, None), (12, Some("Renamed"))]));
    }

    #[cfg(exact_scene_admission)]
    #[test]
    fn a_projected_header_keeps_its_title_only_on_an_active_route() {
        let mut scene = nested_titles();
        for (id, title) in [(2, "Fallback"), (4, "Earlier"), (5, "Document")] {
            scene.sides.titles.insert(id.into(), (DocumentTitle::new(id), title.into()));
        }
        let unique = || panic!("only a tie should need document order");
        scene.sides.covered.insert(3, (Covered::new(3, 1), String::new()));
        assert_eq!(scene.document_title(unique), Some("Fallback"));
        use exact_schema::bars::Bar;
        for bar in [Bar::Back, Bar::Hidden, Bar::Header] {
            scene
                .sides
                .chrome
                .insert(1, (Chrome::new(1, bar as u32, 0, 0, 0, 3, 0, 0, 0, 0), String::new()));
            if bar != Bar::Header {
                assert_eq!(scene.document_title(unique), Some("Fallback"));
            }
        }
        assert!(scene.inert(5));
        assert_eq!(scene.reading_order(), [1, 2]);
        assert_eq!(scene.document_title(|| &[1, 2, 3, 4, 5]), Some("Document"));
        scene.sides.titles.remove(&4);
        assert_eq!(scene.document_title(unique), Some("Document"));
        scene.covered.insert(1);
        assert_eq!(scene.document_title(unique), None);
        scene.covered.clear();
        let node = Node { node: 3, flags: flag::AUTHOREDINERT, ..Node::default() };
        scene.put_item(Item { node, children: vec![4, 5] });
        assert_eq!(scene.document_title(unique), Some("Fallback"));
    }

    #[test]
    fn removing_unrelated_inert_keeps_covered_header_out_of_both_preorders() {
        let mut scene = Snapshot::default();
        scene.roots.push(1);
        for (id, children) in [(1, vec![2, 4]), (2, vec![3]), (3, vec![]), (4, vec![])] {
            let node = Node { node: id, ..Node::default() };
            scene.put_item(Item { node, children });
        }
        scene.parents.extend([(2, 1), (3, 2), (4, 1)]);
        scene.sides.covered.insert(2, (Covered::new(2, 1), String::new()));
        let mut results = Vec::new();
        for flags in [flag::AUTHOREDINERT, 0] {
            let node = Node { node: 4, flags, ..Node::default() };
            scene.put_item(Item { node, children: vec![] });
            let expected = if flags == 0 { vec![1, 4] } else { vec![1] };
            assert!(scene.inert(2) && scene.inert(3));
            let ordinary = scene.reading_order();
            let counted = scene.preorder_visiting(1, true, &mut || {});
            results.push((expected, ordinary, counted));
        }
        assert!(
            results
                .iter()
                .all(|(expected, ordinary, counted)| expected == ordinary && expected == counted),
            "{results:?}"
        );
    }
}

#[cfg(test)]
#[path = "authored_inert_work.rs"]
mod authored_inert_work;

#[cfg(all(test, exact_native))]
#[test]
fn nearly_ordered_tab_entries_take_linear_comparisons() {
    for visits in [8u64, 64] {
        let mut snapshot = Snapshot::default();
        for visit in 1..=visits {
            let order = if visit == 2 { (1 << 31) | 1 } else { 0 };
            let presented_stack = u32::from(visit <= 2);
            let entry = Entry { visit, order, presented_stack, ..Entry::default() };
            snapshot.sides.entries.insert(visit, (entry, String::new()));
        }
        for seed_heap in [false, true] {
            let comparisons = std::cell::Cell::new(0);
            let start = std::time::Instant::now();
            let entries = snapshot.ordered_entries::<false>((Some(&comparisons), seed_heap));
            println!(
                "{visits} visits, heap seed {seed_heap}: {} comparisons in {:?}",
                comparisons.get(),
                start.elapsed()
            );
            assert!(entries
                .iter()
                .map(|(e, _)| e.visit)
                .eq([1].into_iter().chain(3..=visits).chain([2])));
            assert_eq!(comparisons.get() < 2 * visits as usize, !seed_heap);
        }
    }
}
