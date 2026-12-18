use std::{borrow::Cow, collections::BTreeMap, path::Path};

use exact_diag::{Diagnostic, Range};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Provenance {
    pub version: u32,
    pub inputs_sha256: String,
    /// Each element's declaration, from its first token through its last, children included.
    pub elements: BTreeMap<String, Range>,
}

pub fn why(site: &Path, element: &str) -> Result<Range, String> {
    let bytes = std::fs::read(site.join("provenance.json"))
        .map_err(|e| format!("Cannot read provenance: {e}; build this site with --dev"))?;
    let table: Provenance = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if table.version != 1 {
        return Err("Unsupported provenance version; rebuild this site with --dev".into());
    }
    table
        .elements
        .get(element)
        .cloned()
        .ok_or_else(|| format!("No emitted element at {element}; use its path from the route root"))
}

pub(crate) fn range(map: &contract::SourceMap, node: usize, app: &Path) -> Result<Range, String> {
    let (file, at) = node_span(map, node)?;
    location(map, file, at, app)
}

fn node_span(map: &contract::SourceMap, node: usize) -> Result<(&Path, [u32; 4]), String> {
    let (file, (first, last)) = map
        .node(node)
        .ok_or_else(|| format!("Node {node} has no compiler source range"))?;
    Ok((file, [first.line, first.col, last.line, last.end_col]))
}

pub(crate) fn write(
    map: &contract::SourceMap,
    action: usize,
    pc: usize,
    app: &Path,
) -> Option<Range> {
    let (file, (first, last)) = map.write(((action as u64) << 32) | pc as u64)?;
    location(
        map,
        file,
        [first.line, first.col, last.line, last.end_col],
        app,
    )
    .ok()
}

pub(crate) fn declared(
    map: &contract::SourceMap,
    name: &str,
    app: &Path,
) -> Result<Option<Range>, String> {
    map.declared(name)
        .map(|(file, s)| location(map, file, [s.line, s.col, s.line, s.end_col], app))
        .transpose()
}

pub(crate) fn binding<'a>(
    map: &'a contract::SourceMap,
    node: usize,
    binding: &exact_plan::BindingsRow,
    app: &Path,
) -> Option<(&'a str, Range)> {
    let (file, span) = map.binding_source(node, binding.kind, binding.id)?;
    let text = source(map, file).ok()?;
    let (start, end) = contract::edits::span_byte_range(text, span)?;
    Some((
        text.get(start..end)?,
        Range::in_text(display(file, app).ok()?, text, start, end),
    ))
}

pub(crate) fn command(
    map: &contract::SourceMap,
    action: exact_plan::ActionsId,
    pc: usize,
    app: &Path,
) -> Option<Range> {
    let (file, span) = map.command(action, pc)?;
    location(
        map,
        file,
        [span.line, span.col, span.line, span.end_col],
        app,
    )
    .ok()
}

/// One-based `[line, col, end_line, end_col]` of `file` as bytes, the end exclusive.
pub(crate) fn location(
    map: &contract::SourceMap,
    file: &Path,
    at: [u32; 4],
    app: &Path,
) -> Result<Range, String> {
    let text = source(map, file)?;
    let offset = |line: u32, col: u32| {
        let lines = text
            .split_inclusive('\n')
            .take(line.saturating_sub(1) as usize);
        lines.map(str::len).sum::<usize>() + col.saturating_sub(1) as usize
    };
    let (start, end) = (offset(at[0], at[1]), offset(at[2], at[3]));
    Ok(Range::in_text(display(file, app)?, text, start, end))
}

fn source<'a>(map: &'a contract::SourceMap, file: &Path) -> Result<&'a str, String> {
    map.compiled_sources()
        .find(|(path, _)| *path == file)
        .map(|(_, text)| text)
        .ok_or_else(|| {
            "The source range is outside the compiled source set; recompile the current inputs"
                .into()
        })
}

pub(crate) fn key(file: &Path) -> Cow<'_, str> {
    let name = file.to_string_lossy();
    if cfg!(windows) && name.contains(std::path::MAIN_SEPARATOR) {
        return name.replace(std::path::MAIN_SEPARATOR, "/").into();
    }
    name
}

fn display<'a>(file: &'a Path, app: &Path) -> Result<Cow<'a, str>, String> {
    if file.to_str().is_some_and(|s| s.starts_with("exact:")) {
        return Ok(file.to_string_lossy());
    }
    file.strip_prefix(app.parent().unwrap_or(app))
        .map(key)
        .map_err(|_| format!("Source {} lies outside the app tree", file.display()))
}

/// Each projected document uses the same compiler snapshot for every node.
pub(crate) struct NodeRanges<'a> {
    map: &'a contract::SourceMap,
    files: BTreeMap<&'a Path, Lines<'a>>,
}

impl<'a> NodeRanges<'a> {
    pub(crate) fn new(map: &'a contract::SourceMap) -> Self {
        Self {
            map,
            files: BTreeMap::new(),
        }
    }

    pub(crate) fn range(&mut self, node: usize, app: &Path) -> Result<Range, String> {
        use std::collections::btree_map::Entry;
        let (file, at) = node_span(self.map, node)?;
        let lines = match self.files.entry(file) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(Lines::new(source(self.map, file)?)),
        };
        Ok(lines.range(display(file, app)?, at))
    }
}

struct Lines<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        let starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self { text, starts }
    }

    fn range(&self, file: impl Into<String>, [line, col, end_line, end_col]: [u32; 4]) -> Range {
        let start_line = (line.saturating_sub(1) as usize).min(self.starts.len() - 1);
        let base = self.starts[start_line];
        let offset = |line: u32, col: u32| {
            self.starts
                .get(line.saturating_sub(1) as usize)
                .copied()
                .unwrap_or(self.text.len())
                + col.saturating_sub(1) as usize
        };
        // Preserve the diagnostic reader's UTF-8 clamping and character columns
        // without scanning all preceding lines for each endpoint.
        let mut range = Range::in_text(
            file,
            &self.text[base..],
            offset(line, col) - base,
            offset(end_line, end_col).saturating_sub(base),
        );
        range.start += base;
        range.end += base;
        range.line += start_line;
        range
    }
}

/// Read the same plan-bound compiler table installed by the engine's development host.
#[derive(Default)]
pub(crate) struct Selections {
    program: Option<exact_plan::Plan>,
    rows: BTreeMap<usize, serde_json::Map<String, serde_json::Value>>,
}

pub(crate) fn site_css(id: exact_kernel_style::StyleId) -> bool {
    use exact_kernel_style::StyleId::*;
    matches!(
        id,
        BoxShadow | PressHaptic | MaskImage | PositionArea | PositionTryFallbacks
    )
}

pub(crate) fn sites(
    plan: &crate::plan::Plan,
    map: &contract::SourceMap,
    app: &Path,
    session_selection: bool,
) -> Result<(Vec<serde_json::Value>, Selections), String> {
    let encoded = plan.encode();
    let bytes = map.selection_table(&encoded, app)?;
    let table = exact_style::SelectionTable::read(&bytes, &encoded)?;
    let mut document = serde_json::Value::Null;
    for (i, token) in plan.theme.iter().enumerate() {
        let links: Vec<_> = (0..)
            .map_while(|n| table.get(6, ((i as u64) << 32) | n))
            .map(style_range)
            .collect();
        document["tokens"][plan.str(token.name)] = links.into();
    }
    if crate::mode::retained(plan) {
        let count = exact_plan_kernel_helpers::bridge::tuples(plan);
        for (id, token) in plan.theme.iter().enumerate() {
            let tuples = (0..count)
                .filter_map(|n| {
                    let light = table.token_selection(id, n as usize, false)?;
                    let dark = table.token_selection(id, n as usize, true)?;
                    let words = crate::mode::words(plan, n).join(" ");
                    Some((words, serde_json::json!([light, dark])))
                })
                .collect::<serde_json::Map<_, _>>();
            if !tuples.is_empty() {
                document["modes"][plan.str(token.name)] = tuples.into();
            }
        }
    }
    let mut programs = Selections {
        program: table.selection_program()?,
        rows: BTreeMap::new(),
    };
    let mut sites = plan
        .nodes
        .iter()
        .enumerate()
        .map(|(id, node)| {
            if !plan.baked_site(&node) {
                return Ok(serde_json::Value::Null);
            }
            let at = table
                .get(0, id as u64)
                .ok_or("A node has no development site; rebuild the mapped plan")?;
            let mut site = serde_json::json!({"file":at.path,"position":at.position,
            "origins":style_origins(&table,map,id),
            "site":{"source":{"file":0,"start":at.range[0],"end":at.range[1]},"tokens":[]}});
            if session_selection {
                site["site"]["declaration"] = serde_json::json!(id);
            }
            let css = node
                .bindings
                .iter()
                .map(|id| plan.binding(id))
                .filter(|b| b.kind == exact_plan::BindingKind::Style)
                .filter_map(|b| exact_kernel_style::StyleId::from_bit(b.id.into()))
                .filter(|&id| site_css(id))
                .map(|id| (id.name(), crate::projection::styles::css_name(id)))
                .collect::<BTreeMap<_, _>>();
            if !css.is_empty() {
                site["style_css"] = serde_json::json!(css);
            }
            Ok(site)
        })
        .collect::<Result<Vec<_>, String>>()?;
    for key in map.selection_keys() {
        let id = (key >> 32) as usize;
        let Some(site) = sites.get_mut(id).filter(|site| !site.is_null()) else {
            continue;
        };
        let style = exact_kernel_style::StyleId::from_bit(key as u32)
            .ok_or("Unknown style in the selection table. Rebuild the mapped plan")?;
        let record = table.selection(key).ok_or("missing style selection")?;
        site["selections"][style.name()] = serde_json::json!({"candidates":record["candidates"]});
        programs
            .rows
            .entry(id)
            .or_default()
            .insert(style.name().into(), record.clone());
    }
    // Document metadata follows the node ordinals through publication and live edits.
    if session_selection && !plan.component_uses.is_empty() {
        let uses = (0..plan.component_uses.len())
            .map(|id| {
                let at = table
                    .component_use(exact_plan::ComponentUsesId(id as u32))
                    .ok_or("A component use has no source range; rebuild the mapped plan")?;
                Ok::<_, String>(serde_json::json!([at.path, at.range[0], at.range[1]]))
            })
            .collect::<Result<Vec<_>, _>>()?;
        document["uses"] = uses.into();
    }
    if !document.is_null() {
        sites.push(document);
    }
    Ok((sites, programs))
}

/// An input's name within the app directory, which holds every static input.
pub(crate) fn input<'a>(app: &Path, path: &'a Path) -> Result<&'a Path, Box<Diagnostic>> {
    path.strip_prefix(app).map_err(|_| {
        crate::diagnostic::refusal(
            crate::diagnostic::INPUT,
            format!(
                "Static input `{}` is outside the app directory",
                path.display()
            ),
            "Keep this static app's sources inside its directory",
        )
        .into()
    })
}

/// Required inputs come from the source list. Absent watch paths in `consulted`
/// (such as missing package designs or uninstalled dependency manifests) supplied
/// no bytes to the build.
pub(crate) fn consulted_input<'a>(
    app: &Path,
    path: &'a Path,
) -> Result<Option<&'a Path>, Box<Diagnostic>> {
    let name = input(app, path)?;
    if matches!(path.try_exists(), Ok(false)) {
        return Ok(None);
    }
    Ok(Some(name))
}

pub(crate) fn read_input(path: &Path, name: &str) -> Result<Vec<u8>, Box<Diagnostic>> {
    std::fs::read(path).map_err(|e| {
        crate::diagnostic::refusal(
            crate::diagnostic::IO,
            format!("Cannot read input {name}: {e}"),
            "Restore the named input",
        )
        .into()
    })
}

#[cfg(test)]
#[path = "provenance_tests.rs"]
mod tests;

fn style_range(s: &contract::DevelopmentLocation) -> serde_json::Value {
    serde_json::json!({"file":s.path,"start":s.range[0],"end":s.range[1],"line":s.position[0],"col":s.position[1],"end_line":s.position[2],"end_col":s.position[3]})
}

fn style_origins(
    table: &exact_style::SelectionTable,
    map: &contract::SourceMap,
    site: usize,
) -> serde_json::Value {
    use serde_json::json;
    let mut origins = json!({"bindings": {}, "tokens": {}});
    for row in map.style_rows(site) {
        let key = ((site as u64) << 32) | row as u64;
        match table.omitted(key) {
            Ok(Some(record)) => {
                origins["omitted"][row.name()] = json!({"record":record});
            }
            Err(refused) => {
                origins["omitted"][row.name()] = json!({"refused":refused});
            }
            Ok(None) => {}
        }
        let origin = if let Some(s) = table.get(3, key) {
            json!({"kind":"authored","range":style_range(s)})
        } else if let Some(s) = table.get(4, key) {
            json!({"kind":"shared","declaration":style_range(s),"applying":style_range(table.get(7,key).expect("a shared binding has an applying site"))})
        } else if let Some(s) = table.get(5, key) {
            json!({"kind":"component_default","range":style_range(s)})
        } else {
            continue;
        };
        origins["bindings"][row.name()] = origin;
    }
    origins
}

/// Read a compiler decision through the page's expression emitter.
pub(crate) fn selection_expression(
    page: &crate::plan::Plan,
    selections: &Selections,
    id: usize,
    scope: &crate::expr::Scope,
) -> Result<Option<String>, String> {
    let Some(records) = selections.rows.get(&id) else {
        return Ok(None);
    };
    let plan = selections
        .program
        .as_ref()
        .ok_or("missing selection program")?;
    let mut projected = crate::plan::Plan::new(plan);
    projected.facts.app_module = page.facts.app_module.clone();
    let lower = |code: &serde_json::Value| {
        let pair: [u32; 2] = serde_json::from_value(code.clone()).map_err(|e| e.to_string())?;
        crate::expr::lower(
            &projected,
            exact_plan::Code {
                offset: pair[0],
                len: pair[1],
            },
            scope,
        )
    };
    let mut rows = vec![];
    for (property, record) in records {
        let winner = lower(&record["winner"])?;
        let mut inputs = vec![];
        for i in record["inputs"]
            .as_array()
            .ok_or("missing selection inputs")?
        {
            let value = lower(&i["code"])?;
            let pair: [u32; 2] =
                serde_json::from_value(i["code"].clone()).map_err(|e| e.to_string())?;
            let reads = exact_style::SelectionTable::selection_reads(
                plan,
                exact_plan::Code {
                    offset: pair[0],
                    len: pair[1],
                },
            )?;
            inputs.push(format!(
                "{{kind:{},name:{},value:{value},reads:{}}}",
                serde_json::json!(if i["name"].is_null() {
                    "condition"
                } else {
                    "state"
                }),
                i["name"],
                serde_json::json!(reads)
            ));
        }
        let guards = record["guards"]
            .as_array()
            .ok_or("missing declaration guards; rebuild development sites")?
            .iter()
            .map(&lower)
            .collect::<Result<Vec<_>, _>>()?;
        rows.push(format!(
            "{}:{{winner:{winner},inputs:[{}],guards:[{}]}}",
            serde_json::json!(property),
            inputs.join(","),
            guards.join(",")
        ));
    }
    Ok(Some(format!("JSON.stringify({{{}}})", rows.join(","))))
}
