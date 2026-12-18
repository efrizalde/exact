//! Native root tab bar projection (`LLP 1059`, `LLP 1212`).
//!
//! Projects a horizontal root `role="tablist"` (without `appearance="none"`) inside a
//! tabbed `routes` application onto `Table::TabBar`, `Table::TabBarItem`, and optional
//! `Table::TabBarAccessory` rows when every visible child is a `role="tab"` carrying the
//! `LLP 1059` tab-bar shape (icon + label), preserving text-only `role="tablist"`
//! fixtures, mixed/non-tab bars, vertical rails, and `appearance="none"` hand-drawn tab
//! bars unchanged.

use super::publication::{insert, side, Sites};
use exact_core::{
    scene_delta::{columns::Value, ReaderProjection, StringProperty},
    scene_names::NodeNumbers,
    style_ir::Display,
};
use exact_scene::{Covered, TabBar, TabBarAccessory, TabBarItem, Tables};
use exact_schema::PropId;
use std::collections::{BTreeMap, BTreeSet};

impl<const SELECT: u32> Sites<SELECT> {
    pub(super) fn publish_tab_bars(
        &self,
        reader: &ReaderProjection,
        numbers: &NodeNumbers,
        tables: &mut Tables,
    ) {
        // Portable hosts draw the authored tabs. A native bar replaces them.
        #[cfg(exact_canvas_images)]
        let emit_covered = !self.portable_symbols;
        #[cfg(not(exact_canvas_images))]
        let emit_covered = true;
        publish(&self.plan, reader, numbers, tables, emit_covered);
    }
}

impl crate::native::Navigation {
    /// True when a structural delta cannot alter `chrome`, `chrome_items`, `covered`,
    /// `tab_bars`, or navigation coverage, allowing direct delta publication without cloning
    /// the whole projection.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn unchanged(
        &self,
        removed: &[(usize, u32, u64)],
        rebuilt: &[u32],
        nav_updates: &[(u32, crate::native::NavUpdate)],
        pushed: &BTreeSet<u64>,
        has_tab_routes: bool,
        sides: &exact_scene::Sides,
        scene: &exact_scene::Snapshot,
    ) -> bool {
        let watched = |name: Option<&str>| name.is_some_and(|n| self.watched_names.contains(n));
        if self.last_pushed != *pushed
            || removed.iter().any(|&(_, node, _)| {
                self.routes.contains_key(&node)
                    || watched(self.nodes.get(&node).and_then(|n| n.props.name.as_deref()))
            })
            || nav_updates.iter().any(|(node, update)| {
                update.route.is_some()
                    || self.routes.contains_key(node)
                    || self.nodes.get(node).map_or_else(
                        || watched(update.props.name.as_deref()),
                        |old| old.props != update.props,
                    )
            })
        {
            return false;
        }
        rebuilt
            .iter()
            .all(|&node| !self.touches_chrome(node, has_tab_routes, sides, scene))
    }

    pub(super) fn touches_chrome(
        &self,
        node: u32,
        has_tab_routes: bool,
        sides: &exact_scene::Sides,
        scene: &exact_scene::Snapshot,
    ) -> bool {
        let ancestor_of =
            |tip: u32| core::iter::successors(Some(tip), |&n| scene.parent(n)).any(|n| n == node);
        if self.routes.keys().any(|&r| ancestor_of(r))
            || sides
                .chrome
                .values()
                .any(|(c, _)| c.back != 0 && ancestor_of(c.back))
        {
            return true;
        }
        let (mut cur, mut in_entry) = (node, false);
        loop {
            if self
                .nodes
                .get(&cur)
                .is_some_and(|n| n.props.facts & exact_schema::bars::fact::HEADER != 0)
                || sides.covered.contains_key(&u64::from(cur))
                || sides.chrome_items.contains_key(&u64::from(cur))
            {
                return true;
            }
            if has_tab_routes && cur != node {
                in_entry |= sides.entries.values().any(|(e, _)| e.node == cur);
            }
            let Some(p) = scene.parent(cur) else {
                return has_tab_routes && !in_entry;
            };
            cur = p;
        }
    }
}

/// Publish `Table::TabBar`, `Table::TabBarItem`, `Table::TabBarAccessory`, and `Table::Covered`
/// for a qualifying horizontal root `role="tablist"` in a tabbed router plan.
fn publish(
    plan: &exact_plan::Plan,
    reader: &ReaderProjection,
    numbers: &NodeNumbers,
    tables: &mut Tables,
    emit_covered: bool,
) {
    tables.sides.tab_bars.clear();
    tables.sides.tab_bar_items.clear();
    tables.sides.tab_bar_accessories.clear();

    // Only project native tab bar chrome for plans declaring >= 2 `tab` routes (`LLP 1212`).
    if plan.routes.iter().filter(|r| r.tab).nth(1).is_none() {
        return;
    }

    // Collect every route entry node and find the currently presented non-modal outlet
    // (`presented_stack != 0` when tabbed, falling back to the first non-modal outlet).
    let mut route_nodes = BTreeSet::new();
    let mut presented_outlet = 0u32;
    let mut fallback_outlet = 0u32;
    for (entry, _) in tables.sides.entries.values() {
        if entry.node != 0 {
            route_nodes.insert(entry.node);
        }
        if entry.modal_group == 0 && entry.outlet != 0 {
            if entry.presented_stack != 0 && presented_outlet == 0 {
                presented_outlet = entry.outlet;
            }
            if fallback_outlet == 0 {
                fallback_outlet = entry.outlet;
            }
        }
    }
    let primary_outlet = if presented_outlet != 0 {
        presented_outlet
    } else {
        fallback_outlet
    };
    if primary_outlet == 0 {
        return;
    }

    let item_index: BTreeMap<u32, usize> = tables
        .items
        .iter()
        .enumerate()
        .map(|(i, item)| (item.node.node, i))
        .collect();

    // Walk root subtrees outside route content tracking ancestor `display: none` so a
    // `display: none` wrapper marks the projected tab bar hidden.
    let mut stack: Vec<(u32, Option<u32>, bool)> = tables
        .roots
        .iter()
        .rev()
        .map(|&r| (r, None, false))
        .collect();
    let (tablist_node, tablist_parent, tablist_ancestor_hidden, hidden, tabs, minimize) = loop {
        let Some((node_id, parent_id, ancestor_hidden)) = stack.pop() else {
            return;
        };
        if route_nodes.contains(&node_id) {
            continue;
        }
        let Some(&idx) = item_index.get(&node_id) else {
            continue;
        };
        let Some(slot) = numbers.resolve(reader, node_id) else {
            continue;
        };
        let Some(row) = reader.get(slot) else {
            continue;
        };
        let self_hidden = row.layout.is_some_and(|l| l.display == Display::None);
        let hidden = ancestor_hidden || self_hidden;
        let role = row
            .properties
            .owned(StringProperty::RoleTokens)
            .ok()
            .flatten();
        if role.as_deref().is_some_and(|r| {
            r.split_ascii_whitespace()
                .any(|t| t.eq_ignore_ascii_case("tablist"))
        }) {
            let authored_none = row.layout.is_some_and(|l| l.appearance & 0x0b == 10);
            let carried = row.properties.carried();
            let vertical = carried.as_ref().is_some_and(|c| {
                matches!(
                    c.get(PropId::AccessibilityOrientation as u16),
                    Some(Value::Str(s)) if s.with_str(|w| w.eq_ignore_ascii_case("vertical"))
                )
            });
            if !authored_none && !vertical {
                if let Some(tabs) = collect_tabs(
                    &tables.items[idx].children,
                    reader,
                    numbers,
                    &item_index,
                    tables,
                ) {
                    if tabs.len() >= 2
                        && tabs
                            .iter()
                            .all(|t| !t.symbol.is_empty() && !t.title.is_empty())
                    {
                        let minimize = match carried
                            .as_ref()
                            .and_then(|c| c.get(PropId::TabBarMinimize as u16))
                        {
                            Some(Value::Str(s)) => s.with_str(|word| match word {
                                "never" => 1,
                                "on-scroll-down" => 2,
                                "on-scroll-up" => 3,
                                _ => 0,
                            }),
                            _ => 0,
                        };
                        break (node_id, parent_id, ancestor_hidden, hidden, tabs, minimize);
                    }
                }
            }
            continue;
        }
        for &child in tables.items[idx].children.iter().rev() {
            stack.push((child, Some(node_id), hidden));
        }
    };

    let accessory = find_accessory(
        tablist_parent,
        tablist_ancestor_hidden,
        &route_nodes,
        reader,
        numbers,
        &item_index,
        tables,
    );

    let selected_index = tabs.iter().position(|t| t.selected).unwrap_or(0) as u32;

    if emit_covered {
        side(&mut tables.sides, Covered::new(tablist_node, 1));
    }
    if accessory != 0 {
        side(
            &mut tables.sides,
            TabBarAccessory::new(accessory, tablist_node),
        );
    }
    side(
        &mut tables.sides,
        TabBar::new(
            tablist_node,
            primary_outlet,
            accessory,
            u32::from(hidden),
            selected_index,
            tabs.len() as u32,
            minimize,
        ),
    );
    for (ordinal, tab) in tabs.into_iter().enumerate() {
        let flags = u32::from(tab.selected)
            | (u32::from(tab.disabled) << 1)
            | (u32::from(tab.is_search) << 2);
        let spec = encode_tab_spec(&tab.title, &tab.symbol, &tab.badge);
        insert(
            &mut tables.sides,
            TabBarItem::new(tab.node, tablist_node, ordinal as u32, flags),
            spec,
        );
    }
}

/// Length-prefixed UTF-8 encoding (`<tlen>:<title><slen>:<symbol><blen>:<badge>`) matching
/// `encode_chrome_spec` so arbitrary authored text (including `U+0000`) round-trips intact.
fn encode_tab_spec(title: &str, symbol: &str, badge: &str) -> String {
    format!(
        "{}:{title}{}:{symbol}{}:{badge}",
        title.len(),
        symbol.len(),
        badge.len()
    )
}

struct TabSpec {
    node: u32,
    title: String,
    symbol: String,
    badge: String,
    selected: bool,
    disabled: bool,
    is_search: bool,
}

/// Collect visible `role="tab"` children. Returns `None` if any visible child is not a
/// `role="tab"`, refusing partial projection that would drop authored non-tab controls (`LLP 1059`).
fn collect_tabs(
    children: &[u32],
    reader: &ReaderProjection,
    numbers: &NodeNumbers,
    item_index: &BTreeMap<u32, usize>,
    tables: &Tables,
) -> Option<Vec<TabSpec>> {
    let mut out = Vec::new();
    for &cid in children {
        let row = reader.get(numbers.resolve(reader, cid)?)?;
        if row.layout.is_some_and(|l| l.display == Display::None) {
            continue;
        }
        let role = row
            .properties
            .owned(StringProperty::RoleTokens)
            .ok()
            .flatten();
        if !role.as_deref().is_some_and(|r| {
            r.split_ascii_whitespace()
                .any(|t| t.eq_ignore_ascii_case("tab"))
        }) {
            return None;
        }
        let carried = row.properties.carried();
        let prop = |id: PropId| carried.as_ref().and_then(|c| c.get(id as u16));
        let selected = matches!(prop(PropId::AccessibilitySelected), Some(Value::Bool(true)));
        let disabled = matches!(prop(PropId::Disabled), Some(Value::Bool(true)));
        let is_search = prop(PropId::Rel).is_some_and(|v| {
            matches!(v, Value::Str(s) if s.with_str(|w| {
                w.split_ascii_whitespace().any(|t| t.eq_ignore_ascii_case("search"))
            }))
        });

        let (title, symbol, badge) = extract_tab_parts(cid, reader, numbers, item_index, tables);
        out.push(TabSpec {
            node: cid,
            title,
            symbol,
            badge,
            selected,
            disabled,
            is_search,
        });
    }
    Some(out)
}

fn extract_tab_parts(
    tab_node: u32,
    reader: &ReaderProjection,
    numbers: &NodeNumbers,
    item_index: &BTreeMap<u32, usize>,
    tables: &Tables,
) -> (String, String, String) {
    let mut title = String::new();
    let mut symbol = String::new();
    let mut badge = String::new();

    if let Some(&tab_idx) = item_index.get(&tab_node) {
        for &cid in &tables.items[tab_idx].children {
            let Some(&cidx) = item_index.get(&cid) else {
                continue;
            };
            let child_item = &tables.items[cidx];
            if let Some(slot) = numbers.resolve(reader, cid) {
                if let Some(crow) = reader.get(slot) {
                    if crow.layout.is_some_and(|l| l.display == Display::None) {
                        continue;
                    }
                    if let Some(src) = crow
                        .properties
                        .owned(StringProperty::ImageSource)
                        .ok()
                        .flatten()
                    {
                        if symbol.is_empty() {
                            if let Some(rest) = src.strip_prefix("symbol:") {
                                symbol = exact_schema::apple_symbol_name(rest).to_owned();
                            } else if exact_core_plan::native_tables::bundled_tab_icon(&src) {
                                symbol = src.to_owned();
                            }
                        }
                        continue;
                    }
                }
            }
            if let Some((_, text)) = tables.sides.texts.get(&u64::from(cid)) {
                let trimmed = text.trim();
                if !trimmed.is_empty() && title.is_empty() {
                    title = trimmed.to_owned();
                }
                continue;
            }
            if !child_item.children.is_empty() && badge.is_empty() {
                if let Some(b) = first_descendant_text(cid, reader, numbers, item_index, tables) {
                    badge = b;
                }
            }
        }
    }
    if title.is_empty() {
        if let Some((_, label)) = tables.sides.labels.get(&u64::from(tab_node)) {
            title = label.trim().to_owned();
        }
    }
    (title, symbol, badge)
}

fn first_descendant_text(
    root: u32,
    reader: &ReaderProjection,
    numbers: &NodeNumbers,
    item_index: &BTreeMap<u32, usize>,
    tables: &Tables,
) -> Option<String> {
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if numbers
            .resolve(reader, id)
            .and_then(|slot| reader.get(slot))
            .is_some_and(|row| row.layout.is_some_and(|l| l.display == Display::None))
        {
            continue;
        }
        if let Some((_, text)) = tables.sides.texts.get(&u64::from(id)) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
        if let Some(&idx) = item_index.get(&id) {
            stack.extend(tables.items[idx].children.iter().rev().copied());
        }
    }
    None
}

fn find_accessory(
    tablist_parent: Option<u32>,
    tablist_ancestor_hidden: bool,
    route_nodes: &BTreeSet<u32>,
    reader: &ReaderProjection,
    numbers: &NodeNumbers,
    item_index: &BTreeMap<u32, usize>,
    tables: &Tables,
) -> u32 {
    let is_accessory = |node_id: u32| -> bool {
        let Some(slot) = numbers.resolve(reader, node_id) else {
            return false;
        };
        let Some(row) = reader.get(slot) else {
            return false;
        };
        if row.layout.is_some_and(|l| l.display == Display::None) {
            return false;
        }
        row.properties.carried().is_some_and(|c| {
            matches!(
                c.get(PropId::ToolbarPlacement as u16),
                Some(Value::Str(s)) if s.with_str(|w| w == "tab-accessory")
            )
        })
    };

    if !tablist_ancestor_hidden {
        if let Some(pid) = tablist_parent {
            if let Some(&pidx) = item_index.get(&pid) {
                for &sib in &tables.items[pidx].children {
                    if is_accessory(sib) {
                        return sib;
                    }
                }
            }
        }
    }

    let mut stack: Vec<(u32, bool)> = tables.roots.iter().rev().map(|&r| (r, false)).collect();
    while let Some((node_id, ancestor_hidden)) = stack.pop() {
        if route_nodes.contains(&node_id) {
            continue;
        }
        let self_hidden = numbers
            .resolve(reader, node_id)
            .and_then(|slot| reader.get(slot))
            .is_some_and(|row| row.layout.is_some_and(|l| l.display == Display::None));
        if ancestor_hidden || self_hidden {
            continue;
        }
        if is_accessory(node_id) {
            return node_id;
        }
        if let Some(&idx) = item_index.get(&node_id) {
            for &cid in tables.items[idx].children.iter().rev() {
                stack.push((cid, false));
            }
        }
    }
    0
}
