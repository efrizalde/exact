//! Mounted automatic popovers. Each window owns one stack (LLP 1231.000 D27).
use crate::TerminalCompanion;
use exact_scene::{flag, Snapshot};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Popover {
    pub site: u32,
    pub target: Option<String>,
    pub hide: bool,
    pub right: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Occurrence {
    pub node: u32,
    pub generation: u32,
    visit: u64,
    surface: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub opener: Occurrence,
    pub root: Occurrence,
    pub right: bool,
    pub hide: bool,
    name: String,
    site: u32,
    pub parent: Option<u32>,
    label: String,
}

#[derive(Default)]
pub struct Menus {
    pub stack: Vec<Binding>,
    pub serial: u64,
}

fn ancestors(scene: &Snapshot, node: u32) -> impl Iterator<Item = u32> + '_ {
    std::iter::successors(Some(node), |&n| scene.parent(n))
}

impl TerminalCompanion {
    pub fn menu_root(&self, node: u32) -> bool {
        self.nodes
            .get(&node)
            .and_then(|m| m.popover.as_ref())
            .is_some_and(|p| p.target.is_none())
    }

    pub fn mounted(&self, scene: &Snapshot, node: u32) -> Option<Occurrence> {
        let n = scene.item(node)?.node;
        let entries = scene.entries();
        let visit = ancestors(scene, node)
            .find_map(|id| {
                entries
                    .iter()
                    .find(|(e, _)| e.node == id)
                    .map(|(e, _)| e.visit)
            })
            .unwrap_or_default();
        let surface = ancestors(scene, node).find(|id| {
            self.nodes
                .get(id)
                .is_some_and(|m| m.semantic_tag.as_deref() == Some("dialog"))
        });
        let modal = surface.and_then(|id| self.nodes.get(&id)?.id.as_ref());
        if modal != self.open_modals.last()
            || (surface.is_some() && modal.is_none())
            || scene.authored_inert(node)
        {
            return None;
        }
        Some(Occurrence {
            node,
            generation: n.generation,
            visit,
            surface,
        })
    }

    /// A repeated id in another mounted visit is independent. Within the
    /// same surface ambiguity disables the action, even for a hidden root.
    pub fn resolve_id(
        &self,
        scene: &Snapshot,
        from: Occurrence,
        id: &str,
        covered: impl Fn(u32) -> bool,
    ) -> Option<Occurrence> {
        if id.is_empty() {
            return None;
        }
        let mut candidates = self.nodes.iter().filter_map(|(&n, m)| {
            if m.id.as_deref() != Some(id) || covered(n) {
                return None;
            }
            let to = self.mounted(scene, n)?;
            (from.visit == to.visit && from.surface == to.surface).then_some(to)
        });
        let first = candidates.next()?;
        candidates.next().is_none().then_some(first)
    }

    pub fn menu_binding(
        &self,
        scene: &Snapshot,
        node: u32,
        covered: impl Fn(u32) -> bool,
    ) -> Option<Binding> {
        let meta = self.nodes.get(&node)?;
        let p = meta.popover.as_ref()?;
        let name = p.target.as_ref()?;
        if covered(node) || scene.item(node)?.node.flags & flag::DISABLED != 0 {
            return None;
        }
        let opener = self.mounted(scene, node)?;
        let root = self.resolve_id(scene, opener, name, &covered)?;
        if !self.menu_root(root.node) {
            return None;
        }
        let right = self.nodes[&root.node].popover.as_ref()?.right;
        let parent = ancestors(scene, node).find(|&n| self.menu_root(n));
        Some(Binding {
            opener,
            root,
            right,
            hide: p.hide,
            name: name.clone(),
            site: p.site,
            parent,
            label: scene.name(node).unwrap_or_default(),
        })
    }
}

impl Menus {
    pub fn hidden(&self, scene: &Snapshot, companion: &TerminalCompanion, node: u32) -> bool {
        ancestors(scene, node)
            .any(|n| companion.menu_root(n) && !self.stack.iter().any(|b| b.root.node == n))
    }

    pub fn refresh(
        &mut self,
        scene: &Snapshot,
        companion: &TerminalCompanion,
        covered: impl Fn(u32) -> bool,
    ) {
        if let Some(depth) = self.stack.iter().position(|b| {
            companion
                .menu_binding(scene, b.opener.node, &covered)
                .as_ref()
                != Some(b)
        }) {
            self.dismiss(depth);
        }
    }

    pub fn dismiss(&mut self, depth: usize) {
        if depth < self.stack.len() {
            self.stack.truncate(depth);
            self.serial += 1;
        }
    }

    pub fn activate(&mut self, binding: Binding) {
        let depth = match binding.parent {
            None => 0,
            Some(parent) => {
                let Some(i) = self.stack.iter().position(|b| b.root.node == parent) else {
                    return;
                };
                i + 1
            }
        };
        let open = self.stack.iter().position(|b| b.root == binding.root);
        if binding.hide {
            if let Some(i) = open.filter(|i| *i < depth) {
                self.dismiss(i);
            }
        } else if open == Some(depth) && self.stack[depth].opener == binding.opener {
            self.dismiss(depth);
        } else if open.is_none_or(|i| i >= depth) {
            self.stack.truncate(depth);
            self.stack.push(binding);
            self.serial += 1;
        }
    }
}

impl Binding {
    /// Try the opposite side before shifting the menu inside the window.
    pub fn place(
        &self,
        [x, y, w, h]: [i32; 4],
        [width, height]: [i32; 2],
        (vw, vh): (u32, u32),
    ) -> (i32, i32) {
        let xmax = (vw as i32 - width).max(0);
        let ymax = (vh as i32 - height).max(0);
        let side = |start: i32, length: i32, size: i32, max: i32| {
            let after = start + length;
            let before = start - size;
            if after <= max || after - max <= -before {
                after
            } else {
                before
            }
        };
        let (left, top) = if self.right {
            (side(x, w, width, xmax), y)
        } else {
            (x, side(y, h, height, ymax))
        };
        (left.clamp(0, xmax), top.clamp(0, ymax))
    }
}
