//! The session's wake result (LLP 1172.008.001 D1, D2).
//!
//! A holder is a mounted node whose `wakelock` column says `screen`, keyed by its slot and
//! mount generation; the session is the engine's own. It contributes while it is displayed
//! on a visible route: no node of its ancestor chain, itself included, has `display: none`,
//! is a `dialog` that is not open, or is the content of a route entry that another tab
//! keeps, that a later full-screen entry covers, or that a later entry pushed onto its own
//! stack covers. A sheet, and a page pushed inside it, leave the route under the sheet
//! shown; clipping does not matter, so a row scrolled out of view still holds.
//! The result is true while one holder contributes.
//!
//! The holders are revised from the rows a revision publishes, after the turns that made
//! them have committed. A refused turn leaves no row in the delta, so it changes neither the
//! holders nor the result. A removed row withdraws, a holder is judged again only where a
//! node of its chain changed whether it is hidden or which parent it has, or where the
//! router or the open dialogs moved, and a row whose column now says `screen` is admitted
//! after that. An edit elsewhere judges no holder and copies none. A revision that is
//! published whole, or the first of a session, reads every row into a fresh set that
//! replaces the holders only when the read succeeds.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;
use exact_core::SlotId;
use exact_engine_api::Wakelock;

/// One node of a holder's ancestor chain, the holder first: its slot, whether it was hidden
/// and its parent when the holder was judged.
pub(crate) type Link = (SlotId, bool, Option<SlotId>);

/// What judging a mounted holder found.
pub(crate) struct Judged {
    pub mount: u32,
    pub eligible: bool,
    pub chain: Vec<Link>,
}

struct Holder {
    mount: u32,
    eligible: bool,
    chain: Vec<SlotId>,
}

/// A chain node: what its holders were judged with, and the holders whose chain passes it.
struct ChainNode {
    hidden: bool,
    parent: Option<SlotId>,
    holders: Vec<SlotId>,
}

/// The holders and the result committed with them. It is never copied: a revision revises
/// it in place, and one read whole builds a fresh set.
#[derive(Default)]
pub(crate) struct Holders {
    holders: BTreeMap<SlotId, Holder>,
    chain: BTreeMap<SlotId, ChainNode>,
    contributing: usize,
    state: Wakelock,
    /// The plan binds `wakelock`; a plan that binds none reads nothing here.
    bound: bool,
    /// The next revision must read every row: the session has just opened.
    cold: bool,
    /// The rows the last revision read from the delta. The delta is measured from the last
    /// published scene, so a row that returns to its published value leaves it; such a row
    /// is read again from the tree.
    seen: Vec<SlotId>,
    /// The dialogs open when the holders were last judged.
    open: Vec<String>,
    /// Holders judged since the engine was made: the work a test can count.
    visits: u64,
}

impl Holders {
    /// The holders of a session of `plan`.
    pub fn of(plan: &exact_plan::Plan) -> Self {
        let wakelock = exact_core_plan::vocab::PropId::Wakelock as u16;
        let bound = plan
            .bindings
            .iter()
            .any(|b| b.kind == exact_plan::BindingKind::Prop && b.id == wakelock);
        Self {
            bound,
            ..Self::default()
        }
    }

    pub fn state(&self) -> Wakelock {
        self.state
    }

    pub fn visits(&self) -> u64 {
        self.visits
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.holders.len()
    }

    pub fn is_cold(&self) -> bool {
        self.cold
    }

    /// A session has opened: it starts with no holders, under a later incarnation, so a
    /// delivery stamped by the one before is stale.
    pub fn open(&mut self) {
        let incarnation = self.state.incarnation + 1;
        *self = Self {
            state: Wakelock {
                incarnation,
                revision: 0,
                held: false,
            },
            bound: self.bound,
            cold: true,
            visits: self.visits,
            ..Self::default()
        };
    }

    /// The session has ended: nothing holds.
    pub fn close(&mut self) {
        self.holders.clear();
        self.chain.clear();
        self.seen.clear();
        self.contributing = 0;
        self.cold = false;
        self.commit();
    }

    /// Every mounted row that says `screen`, read whole, as a fresh set with this one's
    /// result and count; a fault reading the rows leaves this one as it is.
    pub fn rebuilt<E>(
        &self,
        rows: impl Iterator<Item = Result<(SlotId, u32), E>>,
        mut judge: impl FnMut(SlotId) -> Option<Judged>,
    ) -> Result<Self, E> {
        let mut fresh = Self {
            state: self.state,
            bound: self.bound,
            open: self.open.clone(),
            visits: self.visits,
            ..Self::default()
        };
        for row in rows {
            let (id, mount) = row?;
            fresh.observe(id, mount, true, &mut judge);
        }
        Ok(fresh)
    }

    /// A mounted row that may have changed its column: `requests` is whether it says
    /// `screen` now. An unchanged holder is not judged again.
    pub fn observe(
        &mut self,
        id: SlotId,
        mount: u32,
        requests: bool,
        judge: impl FnOnce(SlotId) -> Option<Judged>,
    ) {
        let held = self.holders.get(&id).map(|h| h.mount);
        if requests && held == Some(mount) {
            return;
        }
        if held.is_some() {
            self.withdraw(id);
        }
        if requests {
            self.admit(id, judge);
        }
    }

    /// Rows that changed or left, each with whether it is hidden and its parent now, or
    /// none where it left. A holder that left withdraws. Every holder whose chain passes a
    /// row that left or changed either is collected before any is judged again, so judging
    /// one cannot hide another's change.
    pub fn changed(
        &mut self,
        rows: impl Iterator<Item = (SlotId, Option<(bool, Option<SlotId>)>)>,
        mut judge: impl FnMut(SlotId) -> Option<Judged>,
    ) {
        let mut stale = Vec::new();
        for (id, now) in rows {
            if now.is_none() {
                self.withdraw(id);
            }
            let Some(node) = self.chain.get(&id) else {
                continue;
            };
            if now != Some((node.hidden, node.parent)) {
                stale.extend_from_slice(&node.holders);
            }
        }
        stale.sort_unstable();
        stale.dedup();
        for id in stale {
            self.rejudge(id, &mut judge);
        }
    }

    /// A row of a holder's chain was updated.
    #[cfg(test)]
    pub fn touched(
        &mut self,
        id: SlotId,
        hidden: bool,
        parent: Option<SlotId>,
        judge: impl FnMut(SlotId) -> Option<Judged>,
    ) {
        self.changed(core::iter::once((id, Some((hidden, parent)))), judge);
    }

    /// A row has left the tree.
    #[cfg(test)]
    pub fn removed(&mut self, id: SlotId, judge: impl FnMut(SlotId) -> Option<Judged>) {
        self.changed(core::iter::once((id, None)), judge);
    }

    /// The router or the open dialogs moved: whether each holder's route or dialog is
    /// shown may have changed.
    pub fn rejudge_all(&mut self, mut judge: impl FnMut(SlotId) -> Option<Judged>) {
        let ids: Vec<SlotId> = self.holders.keys().copied().collect();
        for id in ids {
            self.rejudge(id, &mut judge);
        }
    }

    /// Whether the open dialogs differ from those the holders were judged with; they are
    /// kept only when they do.
    pub fn reopened(&mut self, open: &[String]) -> bool {
        if self.open[..] == *open {
            return false;
        }
        self.open = open.to_vec();
        true
    }

    /// Publish the result with the holders: a new revision only where it changed.
    pub fn commit(&mut self) -> bool {
        let held = self.contributing > 0;
        if held == self.state.held {
            return false;
        }
        self.state.held = held;
        self.state.revision += 1;
        true
    }

    fn rejudge(&mut self, id: SlotId, judge: &mut impl FnMut(SlotId) -> Option<Judged>) {
        if self.holders.contains_key(&id) {
            self.withdraw(id);
            self.admit(id, judge);
        }
    }

    fn withdraw(&mut self, id: SlotId) {
        let Some(holder) = self.holders.remove(&id) else {
            return;
        };
        if holder.eligible {
            self.contributing -= 1;
        }
        for at in holder.chain {
            if let Some(node) = self.chain.get_mut(&at) {
                node.holders.retain(|h| *h != id);
                if node.holders.is_empty() {
                    self.chain.remove(&at);
                }
            }
        }
    }

    fn admit(&mut self, id: SlotId, judge: impl FnOnce(SlotId) -> Option<Judged>) {
        self.visits += 1;
        // A holder that is no longer mounted holds nothing.
        let Some(judged) = judge(id) else {
            return;
        };
        if judged.eligible {
            self.contributing += 1;
        }
        let mut chain = Vec::with_capacity(judged.chain.len());
        for (at, hidden, parent) in judged.chain {
            let node = self.chain.entry(at).or_insert(ChainNode {
                hidden,
                parent,
                holders: Vec::new(),
            });
            node.hidden = hidden;
            node.parent = parent;
            node.holders.push(id);
            chain.push(at);
        }
        let holder = Holder {
            mount: judged.mount,
            eligible: judged.eligible,
            chain,
        };
        self.holders.insert(id, holder);
    }
}

/// What the turns since the last revision changed, read before the revision takes it.
pub(crate) enum WakeChange {
    /// The plan binds no `wakelock`.
    Unbound,
    Ended,
    Whole,
    Rows {
        change: exact_core::scene_delta::PendingChange,
        routed: bool,
    },
}

/// Whether a row's wake column says `screen`. Its grammar is checked where the column is
/// written, so any other word is `none` or unset.
pub(crate) fn requests(row: &exact_core::scene_delta::TextNode) -> bool {
    use exact_core::scene_delta::columns::Value;
    let column = exact_core_plan::vocab::PropId::Wakelock as u16;
    row.properties
        .carried()
        .is_some_and(|set| matches!(set.get(column), Some(Value::Str(word)) if *word == "screen"))
}

/// What hides a node's subtree beside its own display: the route entries hidden now, read
/// once a revision, and the dialogs open.
pub(crate) struct Shown<'a> {
    routes: core::cell::OnceCell<BTreeSet<u64>>,
    open: &'a [String],
}

impl<'a> Shown<'a> {
    pub(crate) fn new(open: &'a [String]) -> Self {
        let routes = core::cell::OnceCell::new();
        Self { routes, open }
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    crate::CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: crate::DataPath,
{
    /// The committed wake result, stamped with the session's incarnation and revision.
    pub fn wakelock(&self) -> Wakelock {
        self.wake.state()
    }

    /// Holders judged since the engine was made.
    pub fn wake_visits(&self) -> u64 {
        self.wake.visits()
    }

    pub(crate) fn wake_change(&self) -> WakeChange {
        if !self.wake.bound {
            return WakeChange::Unbound;
        }
        let Some(session) = &self.session else {
            return WakeChange::Ended;
        };
        if self.wake.is_cold() || self.view.status.recovering() {
            return WakeChange::Whole;
        }
        match session.core().pending_change() {
            Some(change) => WakeChange::Rows {
                change,
                routed: ROUTES && self.view.status.routed(),
            },
            None => WakeChange::Whole,
        }
    }

    /// Revise the holders and commit them with the result. A fault reading the tree keeps
    /// both as they were.
    pub(crate) fn refresh_wake(&mut self, change: WakeChange) {
        if matches!(change, WakeChange::Unbound) {
            return;
        }
        let mut wake = core::mem::take(&mut self.wake);
        self.revise_wake(&mut wake, change);
        wake.commit();
        self.wake = wake;
    }

    fn revise_wake(&self, wake: &mut Holders, change: WakeChange) {
        let Some(session) = &self.session else {
            wake.close();
            return;
        };
        let reader = session.reader();
        let open = session.open_modals().unwrap_or(&[]);
        let moved = wake.reopened(open);
        let shown = Shown::new(open);
        let judge = |id| self.judge_wake(&reader, &shown, id);
        let now = |id| {
            let row = reader.get(id)?;
            Some((self.hidden(&row, &shown), row.layout.and_then(|l| l.parent)))
        };
        match change {
            WakeChange::Unbound => {}
            WakeChange::Ended => wake.close(),
            WakeChange::Whole => {
                let rows = reader.preorder(&self.view.sites.roots).filter_map(|row| {
                    row.map(|(row, _)| requests(&row).then_some((row.id, row.mount_generation)))
                        .transpose()
                });
                if let Ok(fresh) = wake.rebuilt(rows, judge) {
                    *wake = fresh;
                }
            }
            WakeChange::Rows { change, routed } => {
                let changed: Vec<SlotId> = (change.created.iter().copied())
                    .chain(change.updated.iter().map(|row| row.id))
                    .collect();
                let seen = core::mem::take(&mut wake.seen);
                // A pending record can carry its properties without the layout the turn
                // settled, so each row is read as the reader holds it now.
                let rows = seen.iter().chain(&changed).copied();
                let left = change.removed.iter().map(|&id| (id, None));
                wake.changed(left.chain(rows.clone().map(|id| (id, now(id)))), judge);
                for id in rows {
                    if let Some(row) = reader.get(id) {
                        wake.observe(id, row.mount_generation, requests(&row), judge);
                    }
                }
                wake.seen = changed;
                if routed || moved {
                    wake.rejudge_all(judge);
                }
            }
        }
    }

    /// Whether a node hides itself and its subtree: `display: none`, a `dialog` that is not
    /// open, or the content of a hidden route entry.
    fn hidden(&self, row: &exact_core::scene_delta::TextNode, shown: &Shown<'_>) -> bool {
        use exact_core::scene_delta::StringProperty;
        if row
            .layout
            .is_some_and(|l| l.display == exact_core::style_ir::Display::None)
        {
            return true;
        }
        let props = &row.properties;
        if props
            .string(StringProperty::SemanticTag)
            .is_some_and(|tag| tag == "dialog")
        {
            let id = props.owned(StringProperty::Id).ok().flatten();
            if !id.is_some_and(|id| shown.open.contains(&id)) {
                return true;
            }
        }
        if !ROUTES || self.plan.router.is_none() {
            return false;
        }
        let Ok(Some(key)) = props.owned(StringProperty::NavigationKey) else {
            return false;
        };
        key.parse::<u64>().is_ok_and(|visit| {
            shown
                .routes
                .get_or_init(|| self.hidden_entries())
                .contains(&visit)
        })
    }

    /// The visits whose content is hidden: each off the selected tab, where a tab is
    /// declared; each under a later full-screen entry; and each under a later entry pushed
    /// onto its own stack (its modal group) in its outlet and column. A sheet, and a page
    /// pushed inside it, leave the entries under the sheet shown. The order is the router's,
    /// tab by tab: an entry's own order is local to its stack on a native host.
    fn hidden_entries(&self) -> BTreeSet<u64> {
        use exact_scene::Presentation;
        let mut hidden = BTreeSet::new();
        let Some(session) = &self.session else {
            return hidden;
        };
        let Some((routes, value)) = session.route() else {
            return hidden;
        };
        let Some(router) = routes.router(value) else {
            return hidden;
        };
        // The router supplies the visits. Only the scene projection assigns outlets.
        // A synchronous question can arrive before the changed scene is taken.
        let pending;
        let projection = match &self.view.last {
            Some(last) if !self.view.status.dirty() => last,
            _ => {
                let mut numbers = self.view.numbers.clone();
                let Ok(live) = self.view.sites.project::<EDITS>(
                    &session.style_reader(),
                    &self.view.entries,
                    &mut numbers,
                ) else {
                    return hidden;
                };
                pending = live;
                &pending
            }
        };
        let tabbed = (routes.table.routes.iter()).any(|r| r.tab && r.name == router.tab);
        let mut pushed = BTreeSet::new();
        let mut fullscreen = false;
        for tab in router.tabs.iter().rev() {
            if tabbed && tab.name != router.tab {
                hidden.extend(tab.stack.iter().map(|visit| visit.id));
                continue;
            }
            for visit in tab.stack.iter().rev() {
                let Some((entry, _)) = projection.tables.sides.entries.get(&visit.id) else {
                    continue;
                };
                let stack = (entry.outlet, entry.column, entry.modal_group);
                if fullscreen || pushed.contains(&stack) {
                    hidden.insert(visit.id);
                }
                if entry.presentation == Presentation::FullScreen as u32 {
                    fullscreen = true;
                } else if entry.presentation == Presentation::Push as u32 {
                    pushed.insert(stack);
                }
            }
        }
        hidden
    }

    /// Whether a holder is displayed on a visible route, and the chain that decides it.
    pub(crate) fn judge_wake(
        &self,
        reader: &exact_core::scene_delta::ReaderProjection,
        shown: &Shown<'_>,
        id: SlotId,
    ) -> Option<Judged> {
        let row = reader.get(id)?;
        // A node the layout has not placed is not displayed.
        let mut eligible = row.layout.is_some();
        let mut chain = Vec::new();
        let mut at = Some(id);
        while let Some(slot) = at {
            let Some(node) = reader.get(slot) else {
                break;
            };
            let parent = node.layout.and_then(|l| l.parent);
            let hidden = self.hidden(&node, shown);
            eligible &= !hidden;
            chain.push((slot, hidden, parent));
            at = parent;
        }
        Some(Judged {
            mount: row.mount_generation,
            eligible,
            chain,
        })
    }
}

#[cfg(test)]
#[path = "wake_tests.rs"]
mod tests;
