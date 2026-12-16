//! Check workspace references in both authored plans and distributed packages.
use super::*;
use exact_plan::{bytecode, EventKind, Opcode, Stdlib, StrId};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub layout: Layout,
    pub window: Window,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Window {
    pub width: i32,
    pub height: i32,
    pub min_width: i32,
    pub min_height: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Layout {
    pub panes: Vec<String>,
    pub dividers: Vec<String>,
    pub rows: String,
    pub document_field: String,
    pub document_title: String,
    pub unsaved_indicator: Option<String>,
}

// Range controls expose a string value even when bound to a numeric width.
fn range_slot(body: &[u8]) -> Option<u32> {
    let mut code = bytecode::instructions(body);
    let load = code.next()?.ok()?;
    let cast = code.next()?.ok()?;
    let end = code.next()?.ok()?;
    (load.op == Opcode::LoadSlot
        && cast.op == Opcode::Call
        && cast.args[0] == Stdlib::ToString as u64
        && end.op == Opcode::Return
        && code.next().is_none())
    .then_some(load.args[0] as u32)
}

impl Workspace {
    pub(super) fn read(json: &serde_json::Value) -> Result<Option<Self>, String> {
        let Some(layout) = json.pointer("/host/linux/workspace") else {
            return Ok(None);
        };
        let window = match json.pointer("/host/linux/window") {
            Some(window) => serde_json::from_value(window.clone())
                .map_err(|e| format!("host.linux.window: {e}"))?,
            None => Window {
                width: 1160,
                height: 760,
                min_width: 820,
                min_height: 540,
            },
        };
        Ok(Some(Self {
            layout: serde_json::from_value(layout.clone())
                .map_err(|e| format!("host.linux.workspace: {e}"))?,
            window,
        }))
    }

    pub fn validate(&self, p: &Plan) -> Result<(), String> {
        let window = &self.window;
        if !(320..=window.width).contains(&window.min_width)
            || !(360..=window.height).contains(&window.min_height)
            || i64::from(window.width) * i64::from(window.height) > 16_777_216
        {
            return Err("Invalid Linux workspace size or minimum dimensions".into());
        }
        let layout = &self.layout;
        if layout.panes.len() < 2 || layout.panes.len() != layout.dividers.len() + 1 {
            return Err("Use one divider between each pair of Linux workspace panes".into());
        }
        let mut sites = BTreeMap::new();
        for node in p.nodes.iter() {
            let literal = |prop| {
                let b = node.bindings.iter().map(|i| p.binding(i)).find(|b| {
                    b.kind == BindingKind::Prop && PropId::from_wire(b.id) == Some(prop)
                })?;
                Some(p.str(StrId(exact_core_plan::direct(p.code(b.expr), Opcode::Str)?)))
            };
            if let Some(id) = literal(PropId::TestId) {
                sites
                    .entry(id)
                    .and_modify(|found| *found = None)
                    .or_insert(Some((node, literal(PropId::Type))));
            }
        }
        let mut used = BTreeSet::new();
        let mut previous = None;
        for id in layout
            .panes
            .iter()
            .chain(&layout.dividers)
            .chain([&layout.rows, &layout.document_field, &layout.document_title])
            .chain(&layout.unsaved_indicator)
        {
            if id.trim().is_empty() || id.contains(char::is_control) || !used.insert(id) {
                return Err("Linux workspace testId values must be distinct and nonempty".into());
            }
            let Some(Some((node, ty))) = sites.get(id.as_str()) else {
                return Err(format!(
                    "Expected one literal testId {id:?} in the Linux workspace"
                ));
            };
            let kind = NodeType::from_wire(node.node_type);
            let valid = if layout.panes.contains(id) {
                let ordered = previous
                    .is_none_or(|(parent, order)| node.parent == parent && node.order > order);
                previous = Some((node.parent, node.order));
                kind == Some(NodeType::View) && ordered
            } else if layout.dividers.contains(id) {
                kind == Some(NodeType::Control) && *ty == Some("range")
            } else if id == &layout.rows {
                kind == Some(NodeType::ScrollView)
            } else if layout.unsaved_indicator.as_ref() == Some(id) {
                true
            } else {
                kind == Some(NodeType::TextInput) && *ty != Some("password")
            };
            if !valid {
                return Err(format!("Invalid Linux workspace binding {id:?}. Use ordered sibling panes, bound range dividers, a scroller and text editors."));
            }
        }
        let mut widths = BTreeSet::new();
        for (pane, divider) in layout.panes.iter().zip(&layout.dividers) {
            let (column, _) = sites[pane.as_str()].unwrap();
            let (range, _) = sites[divider.as_str()].unwrap();
            let width = column
                .bindings
                .iter()
                .map(|i| p.binding(i))
                .find(|b| {
                    b.kind == BindingKind::Style
                        && StyleId::from_bit(b.id.into()) == Some(StyleId::Width)
                })
                .and_then(|b| exact_core_plan::direct(p.code(b.expr), Opcode::LoadSlot));
            let value = range
                .bindings
                .iter()
                .map(|i| p.binding(i))
                .find(|b| {
                    b.kind == BindingKind::Prop && PropId::from_wire(b.id) == Some(PropId::Value)
                })
                .and_then(|b| range_slot(p.code(b.expr)));
            let writes = range
                .handlers
                .iter()
                .map(|i| p.handler(i))
                .filter(|h| h.event == EventKind::Input)
                .flat_map(|h| p.action(h.action).writes.iter())
                .map(|i| p.write(i).slot.0);
            if width != value || !width.is_some_and(|slot| widths.insert(slot) && writes.eq([slot]))
            {
                return Err(format!("Bind {divider:?} to the width of {pane:?} using a separate state variable for each pane"));
            }
        }
        Ok(())
    }
}
