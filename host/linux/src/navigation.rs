//! Visibility of the applied scene. A newer router value can be waiting on the frame clock.
use crate::paint::Palette;
use exact_core_engine::TerminalCompanion;
use exact_scene::{PaintOrder, Snapshot};
use std::collections::BTreeSet;
use std::ops::Range;

#[derive(Default)]
pub(crate) struct Navigation {
    hidden: BTreeSet<u32>,
    transparent: BTreeSet<u32>,
    pub expand: Vec<(u32, i32)>,
    pub visit: u64,
    pub back: bool,
    pub panels: Vec<(u32, u32)>,
}

impl Navigation {
    pub fn read(
        scene: &Snapshot,
        companion: &TerminalCompanion,
        selected: Option<Range<u32>>,
        palette: Palette,
    ) -> Self {
        let mut result = Self::default();
        let mut stack = Vec::new();
        for (entry, _) in scene.entries() {
            // Native entries number visits within the selected tab. Other
            // scenes number them across all tabs in declaration order.
            #[cfg(exact_native)]
            let inactive = selected.is_some() && entry.stack().is_none();
            #[cfg(not(exact_native))]
            let inactive = selected
                .as_ref()
                .is_some_and(|range| !range.contains(&entry.stack_order()));
            if inactive {
                if entry.node != 0 {
                    result.hidden.insert(entry.node);
                }
            } else {
                stack.push(*entry);
            }
        }
        result.visit = stack.last().map_or(0, |entry| entry.visit);
        if selected.is_some() {
            result.hidden.extend(Snapshot::covered_entry_roots(stack));
        } else {
            result.hidden.extend(scene.cover_roots());
        }

        // An inactive panel can still cover the editor before any of its
        // routes mount. Multiple tabs can also share one visible panel.
        if selected.is_some() {
            let mut panels = std::collections::BTreeMap::<&str, bool>::new();
            for (&node, meta) in &companion.nodes {
                if scene.role(node) != Some(exact_scene::Role::Tab) {
                    continue;
                }
                if let Some(name) = meta.controls.as_deref() {
                    let active = scene
                        .row::<exact_scene::Authored>(node)
                        .is_some_and(|(a, _)| a.state & exact_scene::state::SELECTED != 0);
                    *panels.entry(name).or_default() |= active;
                }
            }
            for (&node, meta) in &companion.nodes {
                if scene.role(node) == Some(exact_scene::Role::Tabpanel)
                    && meta.id.as_deref().and_then(|id| panels.get(id)) == Some(&false)
                {
                    result.hidden.insert(node);
                }
            }
        }

        // A route may name a scroll view for its own header. Look up both
        // in that route, as another visit can have the same authored id.
        for (&node, meta) in &companion.nodes {
            let Some(nav) = &meta.navigation else {
                continue;
            };
            let Some(route) = scene.item(node) else {
                continue;
            };
            let Some(&header) = route.children.iter().find(|n| {
                companion
                    .nodes
                    .get(n)
                    .is_some_and(|m| m.semantic_tag.as_deref() == Some("header"))
            }) else {
                continue;
            };
            match nav.bar.as_str() {
                "none" => {
                    result.hidden.insert(header);
                    if let Some(name) = nav.scroll.as_deref() {
                        if let Some(&scroll) = route.children.iter().find(|n| {
                            companion
                                .nodes
                                .get(n)
                                .is_some_and(|m| m.id.as_deref() == Some(name))
                        }) {
                            if let Some(h) = scene.item(header) {
                                result.expand.push((scroll, h.node.height.round() as i32));
                            }
                        }
                    }
                }
                "transparent" => {
                    result.transparent.insert(header);
                }
                _ => {}
            }
        }

        // A full, opaque panel at a higher paint rank replaces the lower
        // siblings for picking and accessibility as well as drawing.
        for (order, _) in scene.rows::<PaintOrder>().values() {
            if order.rank <= 1 {
                continue;
            }
            let node = order.node;
            let Some(parent) = scene.parent(node).and_then(|id| scene.item(id)) else {
                continue;
            };
            let Some(n) = scene.item(node).map(|item| &item.node) else {
                continue;
            };
            if companion
                .nodes
                .get(&node)
                .is_some_and(|meta| meta.pointer_ignored || meta.opacity < 1.)
                || n.x > 0.
                || n.y > 0.
                || n.x + n.width < parent.node.width
                || n.y + n.height < parent.node.height
            {
                continue;
            }
            let local = palette.at(scene, companion, Some(node));
            let Some(p) = local.box_paint(scene, node) else {
                continue;
            };
            if p.background_light & 255 != 255
                || p.top_left_x > 0.
                || p.top_right_x > 0.
                || p.bottom_left_x > 0.
                || p.bottom_right_x > 0.
            {
                continue;
            }
            result.panels.push((node, n.generation));
            for &child in &parent.children {
                if scene.row::<PaintOrder>(child).map_or(0, |(p, _)| p.rank) < order.rank {
                    result.hidden.insert(child);
                }
            }
        }
        result
    }

    pub fn transparent(&self, node: u32) -> bool {
        self.transparent.contains(&node)
    }

    pub fn covered(&self, scene: &Snapshot, node: u32) -> bool {
        if self.hidden.is_empty() {
            return false;
        }
        let mut at = Some(node);
        while let Some(id) = at {
            if self.hidden.contains(&id) {
                return true;
            }
            at = scene.parent(id);
        }
        false
    }
}
