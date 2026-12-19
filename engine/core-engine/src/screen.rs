//! Visibility shared by the independently linked screen requests (LLP 1172.008.001 D1).
use alloc::{collections::BTreeSet, string::String};

/// What hides a node's subtree beside its own display: the route entries hidden now, read
/// once a revision, and the dialogs open.
pub(crate) struct Shown<'a> {
    routes: core::cell::OnceCell<BTreeSet<u64>>,
    open: &'a [String],
}

impl<'a> Shown<'a> {
    pub(super) fn new(open: &'a [String]) -> Self {
        Self {
            routes: core::cell::OnceCell::new(),
            open,
        }
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    crate::CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: crate::DataPath,
{
    /// Whether a node hides itself and its subtree: `display: none`, a `dialog` that is not
    /// open, or the content of a hidden route entry.
    pub(super) fn hidden(
        &self,
        row: &exact_core::scene_delta::TextNode,
        shown: &Shown<'_>,
    ) -> bool {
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
    pub(super) fn hidden_entries(&self) -> BTreeSet<u64> {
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
}
