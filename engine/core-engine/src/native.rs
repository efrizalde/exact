//! Native scene readers consume the same published properties as the other hosts.
use super::publication::{insert, side};
use exact_core::{
    scene_delta::{columns::Value, Properties, ReaderProjection, StringProperty, Text},
    scene_names::{HostRow, NodeNumbers, PublishedRows},
    style_ir::Display,
};
use exact_core_plan::Site;
use exact_scene::{FieldHints, Kind, Sides};
use exact_schema::{
    bars::{fact, header_bar, Bar, Tree},
    NodeType, PropId,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default)]
struct NavNode {
    facts: u32,
    children: Vec<u32>,
    name: Option<String>,
    scrolls: bool,
    disabled: bool,
    symbol: Option<String>,
}

#[derive(Clone)]
struct NavRoute {
    node: u32,
    key: Option<u64>,
    back: Option<String>,
    mode: u32,
    scroll_selector: Option<String>,
}

#[derive(Clone)]
pub(super) struct NavUpdate {
    facts: u32,
    children: Option<Vec<u32>>,
    name: Option<String>,
    scrolls: bool,
    disabled: bool,
    symbol: Option<String>,
    route: Option<NavRoute>,
}

#[derive(Clone, Default)]
pub(super) struct Navigation {
    nodes: BTreeMap<u32, NavNode>,
    routes: BTreeMap<u32, NavRoute>,
    names: BTreeMap<String, BTreeSet<u32>>,
}

struct RouteTree<'a>(&'a BTreeMap<u32, NavNode>, Option<&'a str>);
impl Tree for RouteTree<'_> {
    type Node = u32;
    fn facts(&self, id: u32) -> u32 {
        let node = &self.0[&id];
        node.facts
            | if self.1.is_some() && self.1 == node.name.as_deref() {
                fact::BACK
            } else {
                0
            }
    }
    fn children(&self, id: u32) -> Vec<u32> {
        self.0[&id].children.clone()
    }
}

impl Navigation {
    pub fn extract(
        host: &HostRow,
        site: Site,
        control: &str,
        children: Option<Vec<u32>>,
    ) -> Result<NavUpdate, String> {
        let props_read = &host.row.properties;
        let role = props_read
            .owned(StringProperty::RoleTokens)
            .map_err(|e| format!("{e:?}"))?;
        let semantic_tag = props_read
            .owned(StringProperty::SemanticTag)
            .map_err(|e| format!("{e:?}"))?;
        let has_href = props_read.string(StringProperty::Href).is_some();
        let bar = props_read
            .owned(StringProperty::NavigationBar)
            .map_err(|e| format!("{e:?}"))?;
        let disabled = props_read
            .carried()
            .is_some_and(|c| matches!(c.get(PropId::Disabled as u16), Some(Value::Bool(true))));
        let symbol = props_read
            .owned(StringProperty::ImageSource)
            .map_err(|e| format!("{e:?}"))?
            .and_then(|src| {
                src.strip_prefix("symbol:")
                    .map(|rest| exact_schema::apple_symbol_name(rest).to_owned())
            });
        let has_popover = props_read
            .carried()
            .is_some_and(|c| c.get(PropId::Popover as u16).is_some());
        let opens = props_read.carried().is_some_and(|c| {
            matches!(c.get(PropId::Popovertarget as u16), Some(Value::Str(s)) if !s.with_str(str::is_empty))
                || matches!(c.get(PropId::Commandfor as u16), Some(Value::Str(s)) if !s.with_str(str::is_empty))
        });
        let node_type = NodeType::from_wire(site.node_type).expect("admitted node kind");
        let facts = fact::from_attrs(fact::BarAttrs {
            node_type: Some(node_type),
            role: role.as_deref(),
            heading_level: props_read.heading_level().map(i64::from),
            control_type: Some(control),
            semantic_tag: semantic_tag.as_deref(),
            has_href,
            has_popover,
            id: None,
            navigation_bar: bar.as_deref(),
            display_none: host.row.layout.is_some_and(|l| l.display == Display::None),
            authored_appearance_none: host.row.layout.is_some_and(|l| l.appearance & 0x0b == 10),
            disabled,
            press: site.press,
            opens,
            back: None,
        });
        let name = props_read
            .owned(StringProperty::Id)
            .map_err(|e| format!("{e:?}"))?;
        let key = props_read
            .owned(StringProperty::NavigationKey)
            .map_err(|e| format!("{e:?}"))?;
        let scroll_selector = props_read
            .owned(StringProperty::NavigationScroll)
            .map_err(|e| format!("{e:?}"))?;
        let route = if key.is_some() || bar.is_some() || scroll_selector.is_some() {
            let mode = Properties::navigation_mode(bar.as_deref().unwrap_or("auto")).map_err(
                |e| match bar.as_deref() {
                    Some(mode) if Properties::navigation_mode(mode).is_err() => {
                        format!("navigationBar `{mode}` is unknown; use auto, none or transparent")
                    }
                    _ => format!("{e:?}"),
                },
            )?;
            let back = props_read
                .owned(StringProperty::NavigationBack)
                .map_err(|e| format!("{e:?}"))?;
            Some(NavRoute {
                node: host.node,
                key: key.and_then(|s| s.parse().ok()),
                back,
                mode,
                scroll_selector,
            })
        } else {
            None
        };
        Ok(NavUpdate {
            facts,
            children,
            name,
            scrolls: matches!(node_type, NodeType::ScrollView | NodeType::List),
            disabled,
            symbol,
            route,
        })
    }

    pub fn node(&mut self, host: &HostRow, site: Site, control: &str) -> Result<(), String> {
        let update = Self::extract(host, site, control, Some(host.children.clone()))?;
        self.apply(host.node, update);
        Ok(())
    }

    pub fn apply(&mut self, node: u32, update: NavUpdate) {
        let old_name = self.nodes.get(&node).and_then(|n| n.name.clone());
        if old_name != update.name {
            if let Some(old) = old_name {
                if let Some(set) = self.names.get_mut(&old) {
                    set.remove(&node);
                    if set.is_empty() {
                        self.names.remove(&old);
                    }
                }
            }
            if let Some(name) = &update.name {
                self.names.entry(name.clone()).or_default().insert(node);
            }
        }
        let children = match update.children {
            Some(children) => children,
            None => self
                .nodes
                .get(&node)
                .map_or_else(Vec::new, |n| n.children.clone()),
        };
        self.nodes.insert(
            node,
            NavNode {
                facts: update.facts,
                children,
                name: update.name,
                scrolls: update.scrolls,
                disabled: update.disabled,
                symbol: update.symbol,
            },
        );
        match update.route {
            Some(route) => {
                self.routes.insert(node, route);
            }
            None => {
                self.routes.remove(&node);
            }
        }
    }

    pub fn remove(&mut self, node: u32) {
        self.routes.remove(&node);
        if let Some(old) = self.nodes.remove(&node) {
            if let Some(name) = old.name {
                if let Some(set) = self.names.get_mut(&name) {
                    set.remove(&node);
                    if set.is_empty() {
                        self.names.remove(&name);
                    }
                }
            }
        }
    }

    pub fn publish(
        &self,
        reader: &ReaderProjection,
        numbers: &NodeNumbers,
        sides: &mut Sides,
        pushed: &BTreeSet<u64>,
    ) -> Result<(), String> {
        sides.chrome.clear();
        sides.chrome_items.clear();
        sides.covered.clear();
        for r in self.routes.values() {
            let mut scroll = 0;
            if let Some(name) = &r.scroll_selector {
                if let Some(candidates) = self.names.get(name) {
                    let target = numbers.resolve(reader, r.node);
                    let mut found = candidates.iter().copied().filter(|&cand| {
                        let mut cur = numbers.resolve(reader, cand);
                        while let Some(id) = cur {
                            if Some(id) == target {
                                return true;
                            }
                            cur = reader
                                .get(id)
                                .and_then(|row| row.layout)
                                .and_then(|l| l.parent);
                        }
                        false
                    });
                    if let Some(id) = found.next() {
                        if found.next().is_some() {
                            return Err(format!(
                                "navigationScroll `{name}` names multiple nodes in its route; give exactly one scroll node that id"
                            ));
                        }
                        if !self.nodes[&id].scrolls {
                            return Err(format!(
                                "navigationScroll `{name}` is not a scroll node; name a scroll"
                            ));
                        }
                        scroll = id;
                    }
                }
            }
            // Resolve the nearest enclosing `navigationBack` selector along this route's own
            // ancestor chain (e.g. its outlet `<main navigationBack="back">`) without leaking
            // selectors across unrelated outlets.
            let ancestor_back = if r.back.as_deref().is_some_and(|s| !s.is_empty()) {
                None
            } else {
                let mut found = None;
                let mut cur = numbers
                    .resolve(reader, r.node)
                    .and_then(|slot| reader.get(slot))
                    .and_then(|row| row.layout)
                    .and_then(|l| l.parent);
                while let Some(slot) = cur {
                    let Some(row) = reader.get(slot) else {
                        break;
                    };
                    if let Ok(Some(back)) = row.properties.owned(StringProperty::NavigationBack) {
                        if !back.is_empty() {
                            found = Some(back);
                            break;
                        }
                    }
                    cur = row.layout.and_then(|l| l.parent);
                }
                found
            };
            let route_back = r
                .back
                .as_deref()
                .filter(|s| !s.is_empty())
                .or(ancestor_back.as_deref());
            let tree = RouteTree(&self.nodes, route_back);
            let pushed = r.key.is_some_and(|k| pushed.contains(&k));
            let shape = header_bar(&tree, r.node, pushed);
            let bar = Bar::of(r.mode == 1, shape.is_some(), pushed, true) as u32;
            let header = shape.as_ref().map_or(0, |s| s.header);
            let large = shape.as_ref().is_some_and(|s| s.level == 1);
            let heading = shape.as_ref().and_then(|s| s.heading);
            let subtitle = shape.as_ref().and_then(|s| s.subtitle).unwrap_or(0);
            let title_weight = heading
                .and_then(|h| numbers.resolve(reader, h))
                .and_then(|slot| reader.get(slot)?.layout)
                .filter(|l| l.text.own_weight())
                .map_or(0, |l| u32::from(l.text.start.weight));
            let title = heading
                .and_then(|h| sides.texts.get(&u64::from(h)))
                .map(|(_, s)| exact_text::whitespace::collapse_normal(s))
                .filter(|collapsed| !collapsed.is_empty())
                .map_or_else(String::new, |collapsed| collapsed.into_owned());
            if header != 0 && bar != Bar::Hidden as u32 {
                side(sides, exact_scene::Covered::new(header, 1));
                if let Some(shape) = &shape {
                    // A field keeps its own value, traits and input target. The bar row
                    // identifies the one header whose cover the native editor can cross.
                    if let Some(id) = shape.search {
                        let disabled = self.nodes[&id].disabled;
                        let results = self.search_results(reader, numbers, id, r.node, header);
                        insert(
                            sides,
                            exact_scene::ChromeItem::new(
                                id,
                                r.node,
                                header,
                                0,
                                (u32::from(disabled) << 1) | (u32::from(results.is_some()) << 2),
                                results.unwrap_or(0),
                            ),
                            encode_chrome_spec("", "", ""),
                        );
                    }
                    let mut emit_items = |ids: &[u32], trailing: bool| {
                        for (ordinal, &item_id) in ids.iter().enumerate() {
                            let Some(nav_node) = self.nodes.get(&item_id) else {
                                continue;
                            };
                            if nav_node.facts
                                & (fact::PRESS | fact::OPENS | fact::DISABLED | fact::LINK)
                                == 0
                            {
                                continue;
                            }
                            let (item_title, item_symbol, item_label) =
                                self.chrome_item_spec(item_id, sides);
                            if item_title.is_empty()
                                && item_symbol.is_empty()
                                && item_label.is_empty()
                            {
                                continue;
                            }
                            let flags = u32::from(trailing) | (u32::from(nav_node.disabled) << 1);
                            let spec = encode_chrome_spec(&item_title, &item_symbol, &item_label);
                            insert(
                                sides,
                                exact_scene::ChromeItem::new(
                                    item_id,
                                    r.node,
                                    header,
                                    ordinal as u32,
                                    flags,
                                    0,
                                ),
                                spec,
                            );
                        }
                    };
                    emit_items(&shape.leading, false);
                    emit_items(&shape.trailing, true);
                }
            }
            let back = route_back.map_or(0, |name| self.find_back_control(r.node, name));
            insert(
                sides,
                exact_scene::Chrome::new(
                    r.node,
                    bar,
                    r.mode,
                    large.into(),
                    scroll,
                    header,
                    back,
                    title_weight,
                    subtitle,
                ),
                title,
            );
        }
        Ok(())
    }

    // An unresolved relation still declares placement. Its controller may
    // already be active when the app first mounts the result list.
    fn search_results(
        &self,
        reader: &ReaderProjection,
        numbers: &NodeNumbers,
        field: u32,
        route: u32,
        header: u32,
    ) -> Option<u32> {
        let row = reader.get(numbers.resolve(reader, field)?)?;
        let props = row.properties.carried()?;
        if !matches!(props.get(PropId::SearchResultsPlacement as u16), Some(Value::Str(s)) if *s == "detail")
        {
            return None;
        }
        let Some(Value::Str(name)) = props.get(PropId::AccessibilityControls as u16) else {
            return Some(0);
        };
        Some(name.with_str(|name| {
            let mut matches = self.nodes[&route].children.iter().copied().filter(|&id| {
                id != header
                    && !name.is_empty()
                    && !self.routes.contains_key(&id)
                    && self.nodes.get(&id).and_then(|n| n.name.as_deref()) == Some(name)
            });
            match (matches.next(), matches.next()) {
                (Some(id), None) if self.nodes[&id].facts & fact::HIDDEN == 0 => id,
                _ => 0,
            }
        }))
    }

    fn find_back_control(&self, route: u32, back_name: &str) -> u32 {
        if !self.names.contains_key(back_name) {
            return 0;
        }
        let mut stack = vec![route];
        while let Some(cur) = stack.pop() {
            let Some(node) = self.nodes.get(&cur) else {
                continue;
            };
            if cur != route && (self.routes.contains_key(&cur) || node.facts & fact::HIDDEN != 0) {
                continue;
            }
            if node.facts & fact::PRESS != 0 && node.name.as_deref() == Some(back_name) {
                return cur;
            }
            stack.extend(node.children.iter().rev().copied());
        }
        0
    }

    fn chrome_item_spec(&self, node: u32, sides: &Sides) -> (String, String, String) {
        let label = sides
            .labels
            .get(&u64::from(node))
            .map(|(_, s)| exact_text::whitespace::collapse_normal(s).into_owned())
            .unwrap_or_default();
        let mut texts: Vec<String> = Vec::new();
        let mut symbol = String::new();
        let mut stack = vec![node];
        while let Some(cur) = stack.pop() {
            if let Some(nav_node) = self.nodes.get(&cur) {
                if nav_node.facts & (fact::HIDDEN | fact::LAYER) != 0 {
                    continue;
                }
                if symbol.is_empty() {
                    if let Some(sym) = &nav_node.symbol {
                        if !sym.is_empty() {
                            symbol = sym.clone();
                        }
                    }
                }
                if let Some((_, text)) = sides.texts.get(&u64::from(cur)) {
                    let collapsed = exact_text::whitespace::collapse_normal(text);
                    if !collapsed.is_empty() {
                        texts.push(collapsed.into_owned());
                    }
                }
                for &child in nav_node.children.iter().rev() {
                    stack.push(child);
                }
            }
        }
        (texts.join(" "), symbol, label)
    }
}

fn drop_policy(props: &Properties) -> Option<(String, String)> {
    let columns = props.carried()?;
    let Some(Value::Str(kind)) = columns.get(PropId::DropAccept as u16) else {
        return None;
    };
    let rejected = match columns.get(PropId::DropReject as u16) {
        Some(Value::Str(ids)) => ids.try_string().ok()?,
        None => String::new(),
        _ => return None,
    };
    Some((kind.try_string().ok()?, rejected))
}

pub(super) fn publish_drop(node: u32, props: &Properties, sides: &mut Sides, preview: [u32; 3]) {
    let (mut kind, rejected) = match drop_policy(props) {
        Some(policy) => policy,
        None if preview != [0; 3] => Default::default(),
        None => return,
    };
    let [enter, over, leave] = preview;
    let row = exact_scene::DropTarget::new(node, kind.len() as u32, enter, over, leave);
    kind.push_str(&rejected);
    insert(sides, row, kind);
}

// The four coordinates are in viewport and destination space respectively.
// Only the last field can contain arbitrary bytes of UTF-8, including newlines.
pub(super) fn local_drop(
    props: &Properties,
    wire: &str,
    event: exact_plan::EventKind,
) -> Option<exact_plan::Value> {
    use exact_plan::{EventKind, Value};
    let mut fields = wire.splitn(6, '\n');
    let kind = fields.next()?;
    if !kind.starts_with("x-exact/") || kind.len() == 8 {
        return None;
    }
    let mut coordinate = || {
        fields
            .next()?
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(Value::Number)
    };
    let (x, y, dx, dy) = (coordinate()?, coordinate()?, coordinate()?, coordinate()?);
    let data = fields.next()?;
    // A leave closes a preview even if the item just became ineligible.
    if event != EventKind::Dragleave {
        if let Some((accepted, rejected)) = drop_policy(props) {
            if kind != accepted {
                return None;
            }
            if !rejected.is_empty() {
                let encoded = exact_route::encode_uri_component(data);
                if rejected.split_terminator('\n').any(|id| id == encoded) {
                    return None;
                }
            }
        } else if event == EventKind::Drop {
            return None;
        }
    }
    let items = if event == EventKind::Drop {
        vec![Value::record(vec![
            Value::Number(0.),
            Value::str(kind),
            Value::str(data),
        ])]
    } else {
        Vec::new()
    };
    Some(Value::record(vec![
        dx,
        dy,
        Value::list(vec![]),
        Value::Bool(false),
        Value::Bool(false),
        Value::Bool(false),
        Value::Bool(false),
        x,
        y,
        Value::list(vec![Value::str(kind)]),
        Value::list(items),
    ]))
}

// Each native side owns one string. Byte boundaries keep fields independent
// even when a combining character starts the next representation.
pub(super) fn publish_drag_offer(
    node: u32,
    props: &Properties,
    sides: &mut Sides,
    plan: &exact_core_plan::PlanRef,
    site: Site,
) -> Result<(), String> {
    if props.flag(PropId::Draggable as u16) != Some(true) {
        return Ok(());
    }
    let Some(columns) = props.carried() else {
        return Ok(());
    };
    let mut payload = String::new();
    let mut append = |prop: PropId| {
        if let Some(Value::Str(text)) = columns.get(prop as u16) {
            text.with_str(|s| payload.push_str(s));
        }
        u32::try_from(payload.len()).map_err(|_| "link transfer exceeds scene capacity")
    };
    let plain_end = append(PropId::TransferText)?;
    let html_end = append(PropId::TransferHtml)?;
    let type_end = append(PropId::TransferType)?;
    let data_end = append(PropId::TransferData)?;
    let files = columns.get(PropId::TransferFiles as u16).is_some();
    // An empty picture list still constrains which images HTML may use.
    let pictures = columns.get(PropId::TransferPictures as u16).is_some();
    let assets_end = append(if files {
        PropId::TransferFiles
    } else {
        PropId::TransferPictures
    })?;
    if files {
        append(PropId::TransferNames)?;
        let assets = &payload[data_end as usize..assets_end as usize];
        let names = &payload[assets_end as usize..];
        if assets.is_empty() || assets.lines().count() != names.lines().count() {
            return Ok(());
        }
    }
    if html_end > 0 || files {
        let (mut start, mut end) = (0, 0);
        if site.declaration != exact_core_plan::lists::VIEW {
            let declaration = plan.node(exact_plan::NodesId(site.declaration));
            for id in declaration.handlers.iter() {
                match plan.handler(id).event {
                    exact_plan::EventKind::Dragstart => start = 1,
                    exact_plan::EventKind::Dragend => end = 1,
                    _ => {}
                }
            }
        }
        let pixels = |key: PropId| match columns.get(key as u16) {
            Some(Value::Float(bits)) => Some(f64::from_bits(*bits) as f32),
            Some(Value::Int(value)) => Some(*value as f32),
            _ => None,
        };
        let (shape, inset, radius) = match (pixels(PropId::LiftInset), pixels(PropId::LiftRadius)) {
            (Some(i), Some(r)) if i.is_finite() && r.is_finite() && r >= 0. => (1, i, r),
            _ => (0, 0., 0.),
        };
        let ground = match columns.get(PropId::LiftBackground as u16) {
            Some(Value::Str(text)) => text.with_str(|s| match s {
                "transparent" => 1,
                "-exact-background" => 2,
                "-exact-grouped-background" => 3,
                "-exact-secondary-grouped-background" => 4,
                "-exact-tertiary-grouped-background" => 5,
                _ => 0,
            }),
            _ => 0,
        };
        insert(
            sides,
            exact_scene::DragOffer::new(
                node,
                plain_end,
                html_end,
                type_end,
                data_end,
                assets_end,
                u32::from(pictures),
                start,
                end,
                shape,
                inset,
                radius,
                ground,
            ),
            payload,
        );
    }
    Ok(())
}

/// Length-prefixed UTF-8 encoding (`<tlen>:<title><slen>:<symbol><llen>:<label>`) so
/// arbitrary authored text (including `U+0000`) round-trips unambiguously across the scene wire.
fn encode_chrome_spec(title: &str, symbol: &str, label: &str) -> String {
    format!(
        "{}:{}{}:{}{}:{}",
        title.len(),
        title,
        symbol.len(),
        symbol,
        label.len(),
        label
    )
}
/// Native dialog rows depend on the whole subtree, including text changed by an edit.
pub(super) fn needs_dialogs(plan: &exact_plan::Plan) -> bool {
    exact_core_plan::needs_dialogs(plan)
}

type NativeTables = exact_core_plan::native_tables::NativeTables;

/// The dialog facts a node contributes: whether it is a dialog's root, its id where an
/// authored close command can name it, and its authored part columns.
#[derive(Clone)]
pub(super) struct DialogEntry {
    root: Option<DialogRoot>,
    id: Option<String>,
    part: Option<(Properties, bool)>,
}

/// The dialogs a projection holds, kept by node so a revision updates the rows it changes.
#[derive(Clone, Default)]
pub(super) struct Dialogs {
    #[cfg(test)]
    pub refuse_rebuild: bool,
    roots: BTreeMap<u32, DialogRoot>,
    ids: BTreeMap<u32, String>,
    /// Each authored id's nodes; a close command resolves to the first.
    targets: BTreeMap<String, BTreeSet<u32>>,
    parts: BTreeMap<u32, (Properties, bool)>,
}

#[derive(Clone)]
struct DialogRoot {
    id: Option<Text>,
    label: Option<String>,
    kind: u32,
    commanded: bool,
    closes: u32,
    detents: String,
    grabber: u32,
    popover: bool,
}

#[path = "native_menus.rs"]
mod menus;
use menus::POPOVER_ERR;

const UIKIT_BAR_MENUS: bool = cfg!(all(
    not(exact_host_appkit),
    any(not(exact_core_product), exact_bar_menus)
));

impl Dialogs {
    pub fn entry(
        host: &HostRow,
        pressed: bool,
        links: Option<NativeTables>,
    ) -> Result<DialogEntry, String> {
        let props = &host.row.properties;
        let alert = props
            .string(StringProperty::RoleTokens)
            .is_some_and(|s| s.with_str(exact_core_plan::native_tables::is_alertdialog_role));
        let has_popover = props
            .carried()
            .is_some_and(|c| c.get(PropId::Popover as u16).is_some());
        let commanded = props
            .string(StringProperty::SemanticTag)
            .is_some_and(|s| s == "dialog")
            || has_popover;
        let mut entry = DialogEntry {
            root: None,
            id: None,
            part: None,
        };
        if alert || commanded {
            let label = props
                .owned(StringProperty::Label)
                .map_err(|e| format!("{e:?}"))?;
            let (closes, detents, grabber) = links
                .and_then(|l| l.dialog)
                .map_or_else(|| Ok((1, String::new(), 0)), |read| read(props))?;
            let kind = if alert {
                if closes == 2 {
                    2
                } else {
                    0
                }
            } else if has_popover {
                3
            } else {
                1
            };
            entry.root = Some(DialogRoot {
                id: props.string(StringProperty::Id),
                label,
                kind,
                commanded,
                closes,
                detents,
                grabber,
                popover: has_popover,
            });
        }
        if links.is_some_and(|l| l.dialog_part.is_some())
            || props.carried().is_some_and(|c| {
                c.get(PropId::ContextPopover as u16).is_some()
                    || c.get(PropId::Popover as u16).is_some()
            })
        {
            entry.id = props
                .owned(StringProperty::Id)
                .map_err(|e| format!("{e:?}"))?;
            if props.carried().is_some() {
                entry.part = Some((props.clone(), pressed));
            }
        }
        Ok(entry)
    }

    pub fn visit(
        &mut self,
        host: &HostRow,
        pressed: bool,
        links: Option<NativeTables>,
    ) -> Result<(), String> {
        let entry = Self::entry(host, pressed, links)?;
        self.apply(host.node, entry);
        Ok(())
    }

    /// The node's held facts replaced by its entry.
    pub fn apply(&mut self, node: u32, entry: DialogEntry) {
        self.remove(node);
        if let Some(root) = entry.root {
            self.roots.insert(node, root);
        }
        if let Some(id) = entry.id {
            self.targets.entry(id.clone()).or_default().insert(node);
            self.ids.insert(node, id);
        }
        if let Some(part) = entry.part {
            self.parts.insert(node, part);
        }
    }

    pub fn remove(&mut self, node: u32) {
        self.roots.remove(&node);
        self.parts.remove(&node);
        if let Some(id) = self.ids.remove(&node) {
            if let Some(nodes) = self.targets.get_mut(&id) {
                nodes.remove(&node);
                if nodes.is_empty() {
                    self.targets.remove(&id);
                }
            }
        }
    }

    fn context_menu(&self, node: u32, props: &Properties) -> Option<exact_scene::ContextMenu> {
        let columns = props.carried()?;
        let Value::Str(id) = columns.get(PropId::ContextPopover as u16)? else {
            return None;
        };
        let target = id.with_str(|id| self.targets.get(id)?.first().copied())?;
        Some(exact_scene::ContextMenu::new(node, target))
    }

    /// A dialog's title and parts read its entire subtree. Outside it, a changed
    /// id can retarget a command or menu on a node absent from the delta.
    pub fn independent(
        &self,
        scene: &exact_scene::Snapshot,
        node: u32,
        next: Option<&DialogEntry>,
    ) -> bool {
        if UIKIT_BAR_MENUS
            && next
                .and_then(|e| e.part.as_ref())
                .and_then(|(p, _)| menus::context_id(p))
                .is_some_and(|id| {
                    self.parts
                        .get(&node)
                        .and_then(|(p, _)| menus::context_id(p))
                        != Some(id)
                })
        {
            return false;
        }
        if self.ids.get(&node) != next.and_then(|e| e.id.as_ref())
            || next.is_some_and(|e| e.root.is_some())
            || std::iter::successors(Some(node), |&n| scene.parent(n))
                .any(|n| self.roots.contains_key(&n))
        {
            return false;
        }
        !next
            .and_then(|e| e.part.as_ref())
            .and_then(|(props, _)| props.carried())
            .is_some_and(|cols| {
                [PropId::Commandfor, PropId::Command, PropId::Popovertarget]
                    .iter()
                    .any(|p| cols.get(*p as u16).is_some())
            })
    }

    pub fn menu_for(
        &self,
        scene: &exact_scene::Snapshot,
        node: u32,
        entry: &DialogEntry,
    ) -> Option<exact_scene::ContextMenu> {
        if UIKIT_BAR_MENUS {
            menus::context_id(&entry.part.as_ref()?.0)?;
            return scene.row::<exact_scene::ContextMenu>(node).map(|(m, _)| *m);
        }
        self.context_menu(node, &entry.part.as_ref()?.0)
    }

    /// The dialog, part, context-menu, and command invocation rows, replacing those the tables held.
    pub fn publish(
        &self,
        tables: &mut exact_scene::Tables,
        links: Option<NativeTables>,
        numbers: &NodeNumbers,
        rows: &PublishedRows,
        reader: &ReaderProjection,
    ) -> Result<(), String> {
        use exact_scene::{Dialog, DialogPart, Invocation};
        #[cfg(test)]
        assert!(!self.refuse_rebuild, "rebuilt unrelated dialogs");
        tables.sides.dialogs.clear();
        tables.sides.dialogparts.clear();
        tables.sides.invocations.clear();
        tables.sides.context_menus.clear();
        let popovers_presented = cfg!(exact_host_appkit);
        // The projection has already placed every row, including rows shifted by splices.
        let item_at = |node| {
            numbers
                .id(node)
                .and_then(|id| rows.index(id))
                .and_then(|at| tables.items.get(at))
                .filter(|item| item.node.node == node)
                .ok_or_else(|| format!("dialog node {node} has no matching published row"))
        };
        let menus = if popovers_presented {
            menus::Menus::default()
        } else {
            self.menus(reader, &tables.sides, item_at)?
        };
        let popover_close_of = |props: &Properties| -> Option<u32> {
            let columns = props.carried()?;
            let has_commandfor = columns.get(PropId::Commandfor as u16).is_some();
            let action_is_hide = matches!(
                columns.get(PropId::Popovertargetaction as u16),
                Some(Value::Str(action))
                    if action.with_str(exact_core_plan::native_tables::is_popover_hide_action)
            );
            let Value::Str(target_name) = columns.get(PropId::Popovertarget as u16)? else {
                return None;
            };
            let target = target_name.with_str(|id| {
                self.targets
                    .get(id)
                    .and_then(|nodes| nodes.first().copied())
            })?;
            let target_ok = self
                .roots
                .get(&target)
                .is_some_and(|r| r.popover && (popovers_presented || r.kind != 3));
            exact_core_plan::native_tables::uikit_admits_popover_close(
                has_commandfor,
                action_is_hide,
                target_ok,
            )
            .then_some(target)
        };
        let popover_target_cmd = |props: &Properties| -> Option<(u32, &'static str)> {
            let columns = props.carried()?;
            if columns.get(PropId::Commandfor as u16).is_some() {
                return None;
            }
            let Value::Str(target_name) = columns.get(PropId::Popovertarget as u16)? else {
                return None;
            };
            let target = target_name.with_str(|id| {
                self.targets
                    .get(id)
                    .and_then(|nodes| nodes.first().copied())
            })?;
            let action = match columns.get(PropId::Popovertargetaction as u16) {
                Some(Value::Str(a)) => a.with_str(|s| match s.to_ascii_lowercase().as_str() {
                    "show" => "show-popover",
                    "hide" => "hide-popover",
                    _ => "toggle-popover",
                }),
                _ => "toggle-popover",
            };
            Some((target, action))
        };
        for (&node, (props, _)) in &self.parts {
            let context = if UIKIT_BAR_MENUS {
                menus.resolve(reader, self, node, props)?
            } else {
                self.context_menu(node, props)
            };
            if let Some(menu) = context {
                side(&mut tables.sides, menu);
            }
            let has_popovertarget = props
                .carried()
                .is_some_and(|c| c.get(PropId::Popovertarget as u16).is_some());
            if UIKIT_BAR_MENUS {
                if let Some(&menu) = menus.openers.get(&node) {
                    side(
                        &mut tables.sides,
                        Invocation::new(node, menu, exact_scene::native_command("toggle-popover")?),
                    );
                    continue;
                }
                if menus.actions.contains(&node) {
                    continue;
                }
            }
            let popover_close = popover_close_of(props);
            if !popovers_presented && has_popovertarget && popover_close.is_none() {
                return Err(POPOVER_ERR.into());
            }
            if !popovers_presented {
                if let Some(columns) = props.carried() {
                    if let Some(Value::Str(cmd)) = columns.get(PropId::Command as u16) {
                        if cmd.with_str(exact_core_plan::native_tables::is_popover_command) {
                            return Err(POPOVER_ERR.into());
                        }
                    }
                }
            }
            if let Some(target) = popover_close {
                let cmd_name =
                    if popovers_presented && self.roots.get(&target).is_some_and(|r| r.kind == 3) {
                        "hide-popover"
                    } else {
                        "close"
                    };
                side(
                    &mut tables.sides,
                    Invocation::new(node, target, exact_scene::native_command(cmd_name)?),
                );
            } else if popovers_presented && has_popovertarget {
                if let Some((target, cmd_name)) = popover_target_cmd(props) {
                    side(
                        &mut tables.sides,
                        Invocation::new(node, target, exact_scene::native_command(cmd_name)?),
                    );
                }
            } else if let Some((cmd, id)) = command_of(props) {
                let command = match cmd {
                    Some(text) => text.with_str(|s| {
                        if !popovers_presented
                            && exact_core_plan::native_tables::is_popover_command(s)
                        {
                            Err(POPOVER_ERR.into())
                        } else {
                            exact_scene::native_command(s)
                        }
                    })?,
                    None => exact_scene::native_command("")?,
                };
                let target = id.with_str(|id| {
                    self.targets
                        .get(id)
                        .and_then(|nodes| nodes.first().copied())
                        .ok_or_else(|| {
                            format!(
                                "commandfor `{id}` has no target; give the dialog or popover that id"
                            )
                        })
                })?;
                side(&mut tables.sides, Invocation::new(node, target, command));
            }
        }
        for (&node, root) in &self.roots {
            let mut lines = Vec::new();
            let mut stack: Vec<_> = item_at(node)?.children.iter().copied().rev().collect();
            while let Some(child) = stack.pop() {
                if self.roots.contains_key(&child) {
                    continue;
                }
                let item = item_at(child)?;
                let authored = self.parts.get(&child);
                let (part, destructive) = authored
                    .zip(links.and_then(|l| l.dialog_part))
                    .map_or(Ok((None, false)), |((props, _), read)| read(props))?;
                if item.node.kind == Kind::Button as u32 {
                    let closes = if root.popover {
                        authored.and_then(|(props, _)| popover_close_of(props)) == Some(node)
                    } else {
                        authored
                            .and_then(|(props, _)| close_id(props))
                            .is_some_and(|id| root.id.as_ref() == Some(&id))
                    };
                    let style = if destructive {
                        2
                    } else {
                        u32::from(closes && !authored.is_some_and(|(_, pressed)| *pressed))
                    };
                    side(&mut tables.sides, DialogPart::new(child, node, 4, style));
                    continue;
                }
                let mut fallback = None;
                if item.node.kind == Kind::Text as u32 {
                    if let Some((_, text)) = tables
                        .sides
                        .texts
                        .get(&u64::from(child))
                        .filter(|(_, s)| !s.is_empty())
                    {
                        fallback = Some(if root.label.is_none() && lines.is_empty() {
                            1
                        } else {
                            2
                        });
                        lines.push(text.clone());
                    }
                }
                if let Some(part) = part.or(fallback) {
                    side(&mut tables.sides, DialogPart::new(child, node, part, 0));
                }
                stack.extend(item.children.iter().copied().rev());
            }
            let has_detents = root.kind == 1 && !root.detents.is_empty();
            let text = if has_detents {
                root.detents.clone()
            } else {
                exact_schema::confirmation::alert_text(root.label.as_deref(), &lines)
                    .0
                    .unwrap_or_default()
            };
            insert(
                &mut tables.sides,
                Dialog::new(
                    node,
                    root.kind,
                    u32::from(root.commanded),
                    root.closes,
                    u32::from(has_detents),
                    root.grabber,
                ),
                text,
            );
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "native_dialog_tests.rs"]
mod dialog_tests;

fn command_of(props: &Properties) -> Option<(Option<Text>, Text)> {
    let columns = props.carried()?;
    let Value::Str(id) = columns.get(PropId::Commandfor as u16)? else {
        return None;
    };
    let cmd = match columns.get(PropId::Command as u16) {
        Some(Value::Str(command)) => Some(command.clone()),
        _ => None,
    };
    Some((cmd, id.clone()))
}

fn close_id(props: &Properties) -> Option<Text> {
    let columns = props.carried()?;
    match (
        columns.get(PropId::Command as u16)?,
        columns.get(PropId::Commandfor as u16)?,
    ) {
        (Value::Str(command), Value::Str(id)) if *command == "close" => Some(id.clone()),
        _ => None,
    }
}

pub(super) fn field(
    sides: &mut Sides,
    node: u32,
    kind: Kind,
    site: Site,
    control: Option<&str>,
    source: &exact_core::scene_delta::TextNode,
    linked: Option<exact_core_plan::native_tables::NativeTables>,
    plan: &exact_plan::Plan,
) -> Result<(), String> {
    use exact_scene::{field_capitalization, field_content, field_keyboard, field_returnkey};
    if kind == Kind::Field {
        let raw_ty = control.unwrap_or("text").to_ascii_lowercase();
        let is_textarea = source
            .properties
            .string(StringProperty::SemanticTag)
            .is_some_and(|tag| tag == "textarea");
        let ty = if is_textarea { "text" } else { raw_ty.as_str() };
        let special = matches!(ty, "email" | "url" | "password");
        let keyboard = if ty == "password" { "text" } else { ty };
        let keyboard_id = field_keyboard(keyboard).or_else(|_| field_keyboard("text"))?;
        let content = match ty {
            "email" => "email",
            "password" => "current-password",
            _ => "on",
        };
        let mut row = FieldHints {
            node,
            capitalization: field_capitalization(if special { "none" } else { "sentences" })?,
            keyboard: keyboard_id,
            returnkey: field_returnkey(if ty == "search" { "search" } else { "done" })?,
            content: field_content(content)?,
            correction_off: special.into(),
            secure: u32::from(ty == "password"),
            selection_change: u32::from(
                is_textarea
                    && plan
                        .node(exact_plan::NodesId(site.declaration))
                        .handlers
                        .iter()
                        .any(|id| plan.handler(id).event == exact_plan::EventKind::Selectionchange),
            ),
            content_sizing: u32::from(is_textarea && site.content_sizing),
            coloured: site.placeholder_colour.is_some().into(),
            light: site.placeholder_colour.unwrap_or_default()[0],
            dark: site.placeholder_colour.unwrap_or_default()[1],
            ..FieldHints::default()
        };
        if let Some(read) = linked.and_then(|rows| rows.field) {
            read(&source.properties, ty, &mut row)?;
        }
        let placeholder = source
            .properties
            .owned(StringProperty::Placeholder)
            .map_err(|e| format!("{e:?}"))?
            .unwrap_or_default();
        insert(sides, row, placeholder);
    }
    Ok(())
}

pub(super) fn press_feedback(
    sides: &mut Sides,
    node: u32,
    flags: u32,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
) {
    if flags & (exact_scene::flag::PRESSABLE | exact_scene::flag::EDITABLE) != 0 {
        if let Some(cue) = paint.map(|p| p.press_haptic).filter(|&cue| cue != 0) {
            side(sides, exact_scene::PressCue::new(node, cue));
        }
    }
}

pub(super) fn present<const SELECT: u32>(
    sides: &mut Sides,
    [w, h]: [f32; 2],
    node: u32,
    kind: Kind,
    row: &exact_core::scene_delta::TextNode,
    style: Option<&exact_core::style_ir::ComputedStyle>,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
    presentation: exact_core_plan::presentation::Presentation,
) -> Result<(), String> {
    if let Some(enabled) = presentation.selection {
        side(sides, exact_scene::TextSelection::new(node, enabled.into()));
    }
    // AppKit has no gesture presenter. Its box keeps the authored transform.
    if !cfg!(exact_host_appkit)
        && (SELECT & exact_core_plan::CARRIED != 0 || presentation.depth != 0)
    {
        record_gesture(sides, node, row, style, paint, presentation);
    }
    if SELECT & exact_core_plan::STYLED != 0 && kind.flags() & exact_scene::flag::SCROLLS != 0 {
        if let Some(edge) = crate::carried::scroll_edge_row(node, paint) {
            side(sides, edge);
        }
    }
    if let Some(radius) = paint.and_then(|p| p.foreground_blur) {
        side(sides, exact_scene::ForegroundBlur::new(node, radius));
    }
    if let Some(fill) = paint.and_then(|p| p.gradient.as_ref()) {
        if w > 0. && h > 0. {
            let [(x, y), (u, v)] =
                exact_schema::gradient::line([w, h], fill.axis.map(f32::from_bits), fill.corner);
            let [light, dark] = fill.ramps.each_ref().map(|stops| {
                let mut ramp = exact_scene::GradientRamp {
                    count: stops.len() as u32,
                    ..Default::default()
                };
                for (dest, [pos, c]) in ramp.stops.iter_mut().zip(stops.iter().copied()) {
                    *dest = exact_scene::GradientStop::new(f32::from_bits(pos), c);
                }
                ramp
            });
            side(
                sides,
                exact_scene::LinearGradient::new(node, x / w, y / h, u / w, v / h, light, dark),
            );
        }
    }
    if let Some((shadow, wire)) = crate::carried::box_shadow_row(node, paint) {
        insert(sides, shadow, wire);
    }
    if presentation.depth != 0 || !sides.gestures.contains_key(&u64::from(node)) {
        if let Some(tr) = crate::carried::transform_row(node, paint, presentation) {
            side(sides, tr);
        }
    }
    if let Some(press) = crate::carried::press_feedback_row(node, paint) {
        side(sides, press);
    }
    if let Some((animation, wire)) = crate::carried::keyframe_anim_row(node, paint)? {
        insert(sides, animation, wire);
    }
    Ok(())
}

fn record_gesture(
    sides: &mut Sides,
    node: u32,
    row: &exact_core::scene_delta::TextNode,
    style: Option<&exact_core::style_ir::ComputedStyle>,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
    presentation: exact_core_plan::presentation::Presentation,
) {
    let spec = if presentation.depth != 0 {
        if presentation.photo {
            "photo-transform()".to_owned()
        } else {
            String::new()
        }
    } else {
        let Some(columns) = row.properties.carried() else {
            return;
        };
        let Some(Value::Str(raw)) = columns.get(PropId::Dataset as u16) else {
            return;
        };
        let Some(spec) = raw
            .try_string()
            .ok()
            .and_then(|text| exact_core_plan::presentation::gesture_spec(&text))
        else {
            return;
        };
        spec
    };
    let mut mask = 0u32;
    let (tx, ty) = match paint.and_then(|p| p.translate) {
        Some([x, y]) => {
            mask |= 1 << 0;
            (x, y)
        }
        None => (0.0, 0.0),
    };
    let scale = match paint.and_then(|p| p.scale) {
        Some(s) => {
            mask |= 1 << 1;
            s
        }
        None => 1.0,
    };
    let rotate = paint
        .and_then(|p| p.rotation)
        .map(exact_core_plan::paint::Rotation::transform)
        .and_then(exact_core_plan::presentation::planar_degrees)
        .map_or(0., |angle| {
            mask |= 1 << 2;
            angle
        });
    let opacity = match paint.and_then(|p| p.opacity) {
        Some(o) => {
            mask |= 1 << 3;
            o
        }
        None => 1.0,
    };
    let height = match style.map(|s| s.height) {
        Some(exact_core::style_ir::StyleValue::Length(raw)) => {
            mask |= 1 << 4;
            raw as f32 / 64.0
        }
        Some(exact_core::style_ir::StyleValue::Points(bits)) => {
            mask |= 1 << 4;
            f32::from_bits(bits)
        }
        _ => 0.0,
    };
    insert(
        sides,
        exact_scene::Gesture::new(
            node,
            mask,
            tx,
            ty,
            scale,
            rotate,
            opacity,
            height,
            presentation.depth,
        ),
        spec,
    );
}

#[cfg(exact_scene_admission)]
pub(super) fn record_colour_scope(
    sides: &mut Sides,
    node: u32,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
) {
    use exact_core_plan::paint::ScopeColor;
    use exact_scene::{ColourScope, ScopeAccent, ScopeScheme};
    let Some(paint) = paint else {
        return;
    };
    let scheme = match paint.color_scheme {
        Some(1) => ScopeScheme::Light,
        Some(2) => ScopeScheme::Dark,
        _ => ScopeScheme::Inherit,
    };
    let resolve = |color| match color {
        Some(ScopeColor::Auto) => (ScopeAccent::Auto, 0, 0),
        Some(ScopeColor::Pair([l, d])) => (ScopeAccent::Rgba, l, d),
        Some(ScopeColor::Inherit) | None => (ScopeAccent::Inherit, 0, 0),
    };
    let (accent, light, dark) = resolve(paint.accent_color);
    let (caret, caret_light, caret_dark) = resolve(paint.caret_color);
    if scheme != ScopeScheme::Inherit
        || accent != ScopeAccent::Inherit
        || caret != ScopeAccent::Inherit
    {
        side(
            sides,
            ColourScope::new(
                node,
                scheme as u32,
                accent as u32,
                light,
                dark,
                caret as u32,
                caret_light,
                caret_dark,
            ),
        );
    }
}

#[cfg(all(test, not(exact_host_appkit)))]
#[path = "native_menu_tests.rs"]
mod menu_tests;
