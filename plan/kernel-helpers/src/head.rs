//! The document's head: the active `head` elements' fields.
//!
//! @ref LLP 1048.003 D1
//!
//! A `head` goes anywhere in a view, and the innermost active one wins, field
//! by field: a deeper head wins over a shallower one, and at one depth the
//! later in document order wins. A head inside a route its navigation root
//! has not selected is inactive — the selection the web host's projection
//! hides and makes inert (`navigation.project`), so a covered route's title
//! is never the page's.

use exact_kernel_style::{NodeType, PropId, PropList, PropValue};

/// A node id in the tree walked by [`head_of`] and [`inactive_of`].
pub type ViewId = u32;

/// The active head's fields; `None` where no active head sets one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Head {
    /// The page or window title.
    pub title: Option<String>,
    /// A summary for search results and link previews.
    pub description: Option<String>,
    /// An image for link previews.
    pub image: Option<String>,
    /// The page's canonical URL.
    pub canonical: Option<String>,
    /// Directions to crawlers (`noindex`, `nofollow`, …).
    pub robots: Option<String>,
    /// The HTTP status the view declares (LLP 1048.000 D11): 404 or 410 for
    /// a not-found view, 503 for a view of failed data. Native hosts ignore
    /// it.
    pub status: Option<u16>,
    /// The document has unsaved changes (`head edited`, LLP 1069.010 D6):
    /// a Mac window's edited mark. A declared deviation; the web has none.
    pub edited: bool,
}

impl Head {
    /// Each text field with its `head` attribute name, in declaration
    /// order; `status` is the one number.
    pub fn fields(&self) -> [(&'static str, Option<&str>); 5] {
        [
            ("title", self.title.as_deref()),
            ("description", self.description.as_deref()),
            ("image", self.image.as_deref()),
            ("canonical", self.canonical.as_deref()),
            ("robots", self.robots.as_deref()),
        ]
    }
}

const FIELDS: [PropId; 5] = [
    PropId::HeadTitle,
    PropId::HeadDescription,
    PropId::HeadImage,
    PropId::HeadCanonical,
    PropId::HeadRobots,
];

/// A node as the head's walk reads it: its type, props and children.
pub type HeadNode<'a> = (NodeType, &'a PropList, Children<'a>);

/// A node's ordered child ids.
#[derive(Clone)]
pub enum Children<'a> {
    /// Direct slice of child ids.
    Slice(&'a [ViewId]),
    /// Owned list of child ids (e.g. mapped through an arena).
    Owned(Vec<ViewId>),
}

impl<'a> Children<'a> {
    pub fn ids(ids: &'a [ViewId]) -> Self {
        Self::Slice(ids)
    }

    pub fn owned(ids: Vec<ViewId>) -> Self {
        Self::Owned(ids)
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = ViewId> + '_ {
        let slice: &[ViewId] = match self {
            Self::Slice(s) => s,
            Self::Owned(v) => v.as_slice(),
        };
        slice.iter().copied()
    }
}

/// Whether `id` lies under a route its navigation root has not selected,
/// given tree accessors (`node`, `parent_of`, `host_block_size`).
/// `host_block_size(id)` returns `Some((width_is_known, height_is_known))` when
/// the host has placed a block on `id`, or `None` otherwise.
pub fn inactive_of<'a>(
    id: ViewId,
    node: impl Fn(ViewId) -> Option<HeadNode<'a>>,
    parent_of: impl Fn(ViewId) -> Option<ViewId>,
    host_block_definite: impl Fn(ViewId) -> Option<bool>,
) -> bool {
    inactive_with(id, false, &node, &parent_of, &host_block_definite)
}

fn inactive_with<'a>(
    id: ViewId,
    covered_shows: bool,
    node: &impl Fn(ViewId) -> Option<HeadNode<'a>>,
    parent_of: &impl Fn(ViewId) -> Option<ViewId>,
    host_block_definite: &impl Fn(ViewId) -> Option<bool>,
) -> bool {
    let mut path = vec![id];
    let mut parent = parent_of(id);
    while let Some(at_id) = parent {
        if let Some(n) = node(at_id) {
            let off = unselected(node, &n);
            if let Some(route) = off.iter().find(|off| path.contains(off)) {
                let shown =
                    covered_shows && under_a_sheet(node, host_block_definite, &n).contains(route);
                if !shown && !beside_a_pane(node, parent_of, host_block_definite, &n, *route) {
                    return true;
                }
            }
        }
        path.push(at_id);
        parent = parent_of(at_id);
    }
    false
}

fn beside_a_pane<'a>(
    node: &impl Fn(ViewId) -> Option<HeadNode<'a>>,
    parent_of: &impl Fn(ViewId) -> Option<ViewId>,
    host_block_definite: &impl Fn(ViewId) -> Option<bool>,
    root: &HeadNode<'_>,
    route: ViewId,
) -> bool {
    let Some(key) = root.1.str(PropId::NavigationKey) else {
        return false;
    };
    let key_of = |id: ViewId| node(id).and_then(|(_, p, _)| p.str(PropId::NavigationKey));
    let Some(parent_id) = parent_of(route) else {
        return false;
    };
    let Some((_, _, kids)) = node(parent_id) else {
        return false;
    };
    let mut stack = kids.iter().filter(|id| key_of(*id).is_some());
    stack.next() == Some(route)
        && host_block_definite(route).is_none()
        && stack
            .find(|id| key_of(*id) == Some(key))
            .and_then(host_block_definite)
            .is_some_and(|both| both)
}

/// The active head of the tree under `roots`, as `node` reads it.
pub fn head_of<'a>(roots: Vec<ViewId>, node: impl Fn(ViewId) -> Option<HeadNode<'a>>) -> Head {
    let mut best: [Option<(usize, &str)>; 5] = [None; 5];
    let mut status: Option<(usize, u16)> = None;
    let mut edited: Option<(usize, bool)> = None;
    let mut off = std::collections::HashSet::new();
    let mut stack: Vec<(ViewId, usize)> = roots.into_iter().rev().map(|root| (root, 0)).collect();
    while let Some((id, depth)) = stack.pop() {
        if off.contains(&id) {
            continue;
        }
        let Some(at) = node(id) else {
            continue;
        };
        let props: &'a PropList = at.1;
        if at.0 == NodeType::Head {
            for (slot, prop) in best.iter_mut().zip(FIELDS) {
                if let Some(value) = props.str(prop) {
                    if slot.is_none_or(|(at, _)| depth >= at) {
                        *slot = Some((depth, value));
                    }
                }
            }
            if let Some(&PropValue::Bool(on)) = props.get(PropId::HeadEdited) {
                if edited.is_none_or(|(at, _)| depth >= at) {
                    edited = Some((depth, on));
                }
            }
            if let Some(&PropValue::Int(code)) = props.get(PropId::HeadStatus) {
                if status.is_none_or(|(at, _)| depth >= at) {
                    status = u16::try_from(code).ok().map(|code| (depth, code));
                }
            }
            continue;
        }
        off.extend(unselected(&node, &at));
        for child in at.2.iter().rev() {
            stack.push((child, depth + 1));
        }
    }
    let [title, description, image, canonical, robots] =
        best.map(|slot| slot.map(|(_, value)| value.to_owned()));
    Head {
        title,
        description,
        image,
        canonical,
        robots,
        status: status.map(|(_, code)| code),
        edited: edited.is_some_and(|(_, on)| on),
    }
}

/// Route and panel roots hidden by a navigation root.
pub fn unselected<'a>(
    node: &impl Fn(ViewId) -> Option<HeadNode<'a>>,
    at: &HeadNode<'a>,
) -> Vec<ViewId> {
    let Some(key) =
        at.1.str(PropId::NavigationBack)
            .and(at.1.str(PropId::NavigationKey))
    else {
        return Vec::new();
    };
    let key_of = |id: ViewId| node(id).and_then(|(_, p, _)| p.str(PropId::NavigationKey));
    let routes = |ids: &Children<'_>| -> Vec<ViewId> {
        ids.iter().filter(|r| key_of(*r).is_some()).collect()
    };
    let panels = tab_panels(node, &at.2);
    let stacks: Vec<Vec<ViewId>> = if panels.is_empty() {
        vec![routes(&at.2)]
    } else {
        panels
            .iter()
            .map(|p| node(*p).map(|(_, _, c)| routes(&c)).unwrap_or_default())
            .collect()
    };
    let Some(selected) = stacks
        .iter()
        .position(|rs| rs.iter().any(|r| key_of(*r) == Some(key)))
    else {
        return Vec::new();
    };
    let mut off: Vec<ViewId> = panels
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != selected)
        .map(|(_, p)| *p)
        .collect();
    off.extend(stacks[selected].iter().filter(|r| key_of(**r) != Some(key)));
    off
}

fn under_a_sheet<'a>(
    node: &impl Fn(ViewId) -> Option<HeadNode<'a>>,
    host_block_definite: &impl Fn(ViewId) -> Option<bool>,
    at: &HeadNode<'a>,
) -> Vec<ViewId> {
    let Some(key) =
        at.1.str(PropId::NavigationBack)
            .and(at.1.str(PropId::NavigationKey))
    else {
        return Vec::new();
    };
    let routes = |ids: &Children<'_>| -> Vec<ViewId> {
        ids.iter()
            .filter(|r| node(*r).is_some_and(|(_, p, _)| p.str(PropId::NavigationKey).is_some()))
            .collect()
    };
    let panels = tab_panels(node, &at.2);
    let stacks: Vec<Vec<ViewId>> = if panels.is_empty() {
        vec![routes(&at.2)]
    } else {
        panels
            .iter()
            .map(|p| node(*p).map(|(_, _, c)| routes(&c)).unwrap_or_default())
            .collect()
    };
    stacks
        .iter()
        .find_map(|rs| {
            let top = rs.iter().position(|r| {
                node(*r).is_some_and(|(_, p, _)| p.str(PropId::NavigationKey) == Some(key))
            })?;
            let modal = node(rs[top])
                .is_some_and(|(_, p, _)| p.str(PropId::NavigationPresentation) == Some("modal"));
            if !modal || top == 0 {
                return None;
            }
            let sheet = |r: ViewId| {
                node(r)
                    .is_some_and(|(_, p, _)| p.str(PropId::NavigationPresentation) == Some("modal"))
            };
            let page = (0..top).rev().find(|i| !sheet(rs[*i])).unwrap_or(0);
            let pane = host_block_definite(rs[page]).is_some_and(|both| both);
            let list = (page > 0 && pane && host_block_definite(rs[0]).is_none()).then_some(rs[0]);
            Some(rs[page..top].iter().copied().chain(list).collect())
        })
        .unwrap_or_default()
}

/// A navigation root's tabpanels, in tab order.
pub fn tab_panels<'a>(
    node: &impl Fn(ViewId) -> Option<HeadNode<'a>>,
    children: &Children<'_>,
) -> Vec<ViewId> {
    let (mut lists, mut panels, mut stack) =
        (Vec::new(), Vec::new(), children.iter().collect::<Vec<_>>());
    stack.reverse();
    while let Some(id) = stack.pop() {
        let Some((_, props, kids)) = node(id) else {
            continue;
        };
        let role = props.str(PropId::AccessibilityRole);
        match role {
            Some("tabpanel") => panels.push((id, props.str(PropId::Id))),
            Some("tablist") => lists.push(kids.clone()),
            _ => {}
        }
        if props.str(PropId::NavigationKey).is_none() {
            stack.extend(kids.iter().rev());
        }
    }
    lists
        .iter()
        .map(|tabs| -> Vec<ViewId> {
            tabs.iter()
                .filter_map(&node)
                .filter(|(_, p, _)| p.str(PropId::AccessibilityRole) == Some("tab"))
                .filter_map(|(_, p, _)| p.str(PropId::AccessibilityControls))
                .filter_map(|name| {
                    panels
                        .iter()
                        .find(|(_, id)| *id == Some(name))
                        .map(|(p, _)| *p)
                })
                .collect()
        })
        .find(|named| !named.is_empty())
        .unwrap_or_default()
}
