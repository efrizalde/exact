//! The kernel chooses the value and inheritance source; the compiler supplies its range.
use exact_core_engine::{CoreEngine, DataPath, DevStyleSnapshot};
use exact_engine_api::Node;
use exact_kernel_style::{row_json::row_json, PropId, RowValue, StyleId};
use exact_plan::Plan;
use exact_style_api::*;
use serde_json::Value as Json;
#[cfg(test)]
mod core_tests;
mod omitted;
mod selection;
mod table;
pub use table::SelectionTable;

/// Validate from the schema, before looking for a target.
pub fn style_property(property: &str) -> Result<StyleId, String> {
    if let Some(id) = StyleId::from_name(property) {
        return Ok(id);
    }
    let target = property.replace(['_', '-'], "");
    if PropId::ALL.into_iter().any(|p| {
        p.name()
            .replace(['_', '-'], "")
            .eq_ignore_ascii_case(&target)
    }) {
        return Err(format!(
            "`{property}` is a property, not a style; choose a schema style property"
        ));
    }
    let mut near: Vec<_> = StyleId::ALL
        .into_iter()
        .map(|p| (distance(property, p.name()), p.name()))
        .collect();
    near.sort();
    let names: Vec<_> = near.iter().take(3).map(|(_, n)| *n).collect();
    Err(format!(
        "no schema style property `{property}`; near names: {}",
        names.join(", ")
    ))
}
fn distance(a: &str, b: &str) -> usize {
    let mut prev: Vec<_> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let mut next = vec![i + 1];
        for (j, y) in b.bytes().enumerate() {
            next.push(
                (next[j] + 1)
                    .min(prev[j + 1] + 1)
                    .min(prev[j] + usize::from(x != y)),
            );
        }
        prev = next;
    }
    prev[b.len()]
}
pub trait StyleRead {
    fn style_trace(&mut self, node: Node, property: &str) -> Result<StyleTrace, String>;
    fn style_trace_from(
        &mut self,
        node: Node,
        property: &str,
        bytes: &[u8],
    ) -> Result<StyleTrace, String>;
}
impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> StyleRead
    for CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn style_trace(&mut self, node: Node, property: &str) -> Result<StyleTrace, String> {
        let bytes = self.read_development(|_, app| {
            let (source_plan, map) = contract::compile_path_mapped(&app.join("app.contract"))
                .map_err(|e| e.to_string())?;
            map.selection_table(&source_plan.encode(), app)
        })?;
        let snap = self.style_snapshot()?;
        let table = SelectionTable::read(&bytes, &snap.plan().encode())
            .map_err(|e| format!("{e}; reopen before reading origins"))?;
        read_trace(&snap, snap.plan(), node, property, &table)
    }

    fn style_trace_from(
        &mut self,
        node: Node,
        property: &str,
        bytes: &[u8],
    ) -> Result<StyleTrace, String> {
        let snap = self.style_snapshot()?;
        let table = SelectionTable::read(bytes, &snap.plan().encode())?;
        read_trace(&snap, snap.plan(), node, property, &table)
    }
}

fn style_range(table: &SelectionTable, kind: u8, id: u64) -> Option<StyleRange> {
    let s = table.get(kind, id)?;
    let ([start, end], [line, col, end_line, end_col]) = (s.range, s.position);
    Some(StyleRange {
        file: s.path.clone(),
        start,
        end,
        line,
        col,
        end_line,
        end_col,
    })
}
pub fn read_trace(
    snapshot: &DevStyleSnapshot,
    plan: &Plan,
    mut node: Node,
    property: &str,
    table: &SelectionTable,
) -> Result<StyleTrace, String> {
    let row = style_property(property)?;
    let mut trace = Vec::new();
    loop {
        let n = snapshot
            .node(node)
            .ok_or_else(|| format!("no node {node} is mounted"))?;
        let source = n.source_of(row).map(|v| snapshot.map_back(v));
        let owner = if n.starts(row) {
            DefaultOwner::Platform
        } else {
            DefaultOwner::Css
        };
        let computed = n.computed(row);
        let px = matches!(
            computed,
            RowValue::Dimension(exact_kernel_style::Dimension::Points(_))
        ) || matches!(row, StyleId::RowGap | StyleId::ColumnGap);
        let mut encoded = String::new();
        row_json(row, computed, &mut encoded);
        let mut value = match encoded.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            Some(inner) if !inner.contains('\\') => inner.to_owned(),
            _ if encoded.parse::<u64>().is_ok() => encoded,
            _ => match serde_json::from_str::<Json>(&encoded).map_err(|e| e.to_string())? {
                Json::String(s) => s,
                other => other.to_string(),
            },
        };
        if px && value.parse::<f64>().is_ok() {
            value.push_str("px");
        }
        if row == StyleId::TextColor && value.len() == 7 && value.starts_with('#') {
            value.push_str("ff");
        }
        let site = snapshot.site_of(node).map(|s| s.0);
        let key = site.map(|s| ((s as u64) << 32) | row as u64);
        let mut selection = match key {
            Some(k) => selection::resolve(snapshot, node, k, table)?,
            None => None,
        };
        let origin = if source != Some(node) {
            let mut origin = match source {
                Some(from) => StyleOrigin::Inherited {
                    node: from,
                    property: property.into(),
                },
                None => StyleOrigin::Default { owner },
            };
            if source.is_none() {
                if let Some(record) = key.and_then(|k| table.omitted(k).transpose()).transpose()? {
                    origin = StyleOrigin::Omitted {
                        record,
                        default: Box::new(origin),
                    };
                }
            }
            origin
        } else {
            let token = snapshot.row_token(node, row);
            let mut origin = match key {
                Some(k) => {
                    if let Some(range) = style_range(table, 3, k) {
                        StyleOrigin::Authored { range }
                    } else if let Some(declaration) = style_range(table, 4, k) {
                        let applying = style_range(table, 7, k).ok_or(
                            "a shared style has no applying range; rebuild development sites",
                        )?;
                        StyleOrigin::Shared {
                            declaration,
                            applying,
                        }
                    } else if let Some(range) = style_range(table, 5, k) {
                        StyleOrigin::ComponentDefault { range }
                    } else {
                        return Err(format!(
                            "style property `{property}` has no origin; rebuild development sites"
                        ));
                    }
                }
                None => StyleOrigin::Default { owner },
            };
            if let Some((sel, w)) = selection.as_ref().and_then(|s| Some((s, s.winner?))) {
                let range = sel.candidates[w].clone();
                origin = match sel.inputs.first() {
                    Some(SelectionInput::Condition { .. }) => StyleOrigin::Shared {
                        declaration: range,
                        applying: style_range(table, 0, site.unwrap() as u64)
                            .ok_or("missing applying declaration")?,
                    },
                    _ => StyleOrigin::Authored { range },
                };
            }
            if let Some((names, text)) = token {
                let name = names.first().cloned().unwrap_or(text);
                if let Some(index) = plan.theme.iter().position(|t| plan.str(t.name) == name) {
                    let tuple = snapshot.tuple_at(node) as usize;
                    let dark = n.color_scheme_dark().unwrap_or(snapshot.viewport_dark());
                    let links = if let Some((cands, winner, tok_links)) =
                        table.token_selection_ref(index, tuple, dark)
                    {
                        if cands.get(winner) != tok_links.first() {
                            return Err("losing declaration claimed as token winner; rebuild development sites".into());
                        }
                        let modes = snapshot
                            .modes_of_view(node)
                            .ok_or("missing effective mode")?;
                        selection = Some(SelectedDeclaration {
                            candidates: cands.to_vec(),
                            winner: Some(winner),
                            inputs: modes
                                .into_iter()
                                .map(|(axis, value)| SelectionInput::Mode { axis, value })
                                .collect(),
                        });
                        tok_links.to_vec()
                    } else {
                        (0..)
                            .map_while(|i| style_range(table, 6, ((index as u64) << 32) | i))
                            .collect()
                    };
                    if links.is_empty() {
                        return Err(format!(
                            "token `{name}` has no source range; rebuild development sites"
                        ));
                    }
                    origin = StyleOrigin::Token {
                        name,
                        binding: Box::new(origin),
                        links,
                    };
                }
            }
            origin
        };
        trace.push(StyleValue {
            selection,
            node,
            property: property.into(),
            value,
            origin,
        });
        let Some(from) = source.filter(|&from| from != node) else {
            return Ok(trace);
        };
        node = from;
    }
}
