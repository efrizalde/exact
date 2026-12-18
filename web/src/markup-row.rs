//! Lower a direct list field from an app-data answer into ordinary keyed rows.
use super::{parse, text_binding, Content};
use crate::{census::Census, expr::Scope, plan::Plan};
use contract_syntax::{Component, Expr, File, Node, Span};
use exact_core_engine::DevStyleSnapshot;
use exact_plan::bytecode::{instructions, Instruction};
use exact_plan::{ArmsId, BindingsRow, Code, NodesId, Opcode, RegionKind, RegionsId, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct Readers {
    readers: BTreeMap<usize, Reader>,
    /// Sites whose Markdown text is non-constant and not a baked row reader; allowed on
    /// settled `!live` static documents (`LLP 1235` D4), refused if a live document reaches them.
    deferred_refusals: BTreeMap<usize, exact_diag::Diagnostic>,
}

struct Reader {
    live_only: bool,
    region: RegionsId,
    key: Vec<usize>,
    field: Vec<usize>,
    resource: exact_plan::StrId,
    text: Code,
}

#[derive(Default)]
pub(crate) struct Bake {
    readers: Readers,
    content: BTreeMap<usize, BTreeMap<String, Content>>,
    subjects: BTreeMap<u32, String>,
}

fn refusal(
    site: usize,
    reason: &str,
    map: &contract::SourceMap,
    app: &Path,
) -> Box<exact_diag::Diagnostic> {
    let message = format!("Row Markdown {reason}; read an ungated baked resource's list field directly or use constant Markdown");
    let mut diagnostic = crate::diagnostic::refusal(
        crate::diagnostic::STATIC,
        message,
        "Read an ungated baked resource's list field directly or use constant Markdown",
    );
    diagnostic.range = crate::provenance::range(map, site, app).ok();
    Box::new(diagnostic)
}

fn mutable_markdown_refusal(
    site: usize,
    map: &contract::SourceMap,
    app: &Path,
) -> Box<exact_diag::Diagnostic> {
    let mut diagnostic = crate::diagnostic::refusal(
        crate::diagnostic::STATIC,
        "`markup=\"markdown\"` on static web renders at build time from constant text or a static `data`/baked resource field; it cannot read mutable state",
        "Keep Markdown static. For live data use plain `text` or render typed text runs with authored styles",
    );
    diagnostic.doc = "web/AUTHORING.md#formatted-replies-and-ordered-history".into();
    diagnostic.range = crate::provenance::range(map, site, app).ok();
    Box::new(diagnostic)
}

impl Readers {
    pub(crate) fn inspect(
        plan: &Plan,
        map: &contract::SourceMap,
        app: &Path,
        replies: &mut crate::live_replies::Replies,
    ) -> Result<Self, Box<exact_diag::Diagnostic>> {
        let mut readers = BTreeMap::new();
        let mut deferred_refusals = BTreeMap::new();
        let mut authored = Authored {
            map,
            files: BTreeMap::new(),
            live: replies.live && !crate::static_pages::has_static_pages(plan),
        };
        for (site, node) in plan.nodes.iter().enumerate() {
            let Ok(Some(text)) = text_binding(plan, NodesId(site as u32)) else {
                continue;
            };
            if super::fixed_text(plan, text.expr).is_ok_and(|text| text.is_some()) {
                continue;
            }
            match inspect(plan, site, text.expr, node.arm, &mut authored) {
                Ok(reader) => {
                    readers.insert(site, reader);
                }
                Err(reason) => {
                    let slots = crate::active::access(plan, text.expr, Opcode::LoadSlot);
                    let mutable = !slots.is_disjoint(crate::active::writable(plan));
                    let in_each =
                        frames(plan, node.arm).any(|id| plan.region(id).kind == RegionKind::Each);
                    if authored.live && (!in_each || replies.editor) {
                        replies.select_reader(site, text.expr);
                        continue;
                    }
                    let diag = if !in_each
                        && reason == "text is not a row field path"
                        && slots
                            .iter()
                            .any(|&slot| !crate::bindings::fixed_slot(plan, slot))
                    {
                        *mutable_markdown_refusal(site, map, app)
                    } else {
                        *refusal(site, &reason, map, app)
                    };
                    if mutable || !crate::static_pages::has_static_pages(plan) {
                        return Err(Box::new(diag));
                    }
                    deferred_refusals.insert(site, diag);
                }
            }
        }
        Ok(Self {
            readers,
            deferred_refusals,
        })
    }

    /// Return any deferred non-constant Markdown refusal for `site` (called on live documents).
    pub(crate) fn deferred_refusal(&self, site: usize) -> Option<&exact_diag::Diagnostic> {
        self.deferred_refusals.get(&site)
    }

    pub(crate) fn check_baked(
        &mut self,
        plan: &Plan,
        replies: &mut crate::live_replies::Replies,
        map: &contract::SourceMap,
        app: &Path,
    ) -> Result<(), Box<exact_diag::Diagnostic>> {
        // Baked rows replace the entire item with [key, children]. A sibling,
        // guard or test ID still needs the original item.
        for (&site, reader) in &self.readers {
            if reader.live_only && answer(plan, reader).is_some() {
                return Err(refusal(
                    site,
                    "extended row needs a live resource",
                    map,
                    app,
                ));
            }
        }
        // Keep baked rows on the parser-free path, even with the opt-in.
        let live = replies.live && !crate::static_pages::has_static_pages(plan);
        for (site, reader) in self
            .readers
            .extract_if(.., |_, reader| answer(plan, reader).is_none())
        {
            if !live {
                return Err(refusal(site, "resource answer is not baked", map, app));
            }
            replies.select_reader(site, reader.text);
        }
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.readers.is_empty() && self.deferred_refusals.is_empty()
    }
}

struct Authored<'a> {
    map: &'a contract::SourceMap,
    files: BTreeMap<PathBuf, File>,
    live: bool,
}

impl Authored<'_> {
    fn node(&mut self, file: &Path, span: Span) -> Option<(&Component, &Node)> {
        if !self.files.contains_key(file) {
            let (_, text) = self
                .map
                .compiled_sources()
                .find(|(path, _)| *path == file)?;
            let source = contract_syntax::parse_source(text, span.source_id).ok()?;
            self.files.insert(file.into(), source);
        }
        let source = self.files.get(file)?;
        source
            .components
            .iter()
            .chain(&source.members)
            .find_map(|component| {
                let node = Node::walk(&component.view).find(|node| {
                    let at = node.span();
                    (at.line, at.col) == (span.line, span.col)
                })?;
                Some((component, node))
            })
    }

    fn check(&mut self, site: usize, region: RegionsId, resource: bool) -> Result<bool, String> {
        let (node_file, (node_span, _)) =
            self.map.node(site).ok_or("text is not a row field path")?;
        let (file, (span, _)) = self
            .map
            .region(region.0 as usize)
            .ok_or("list has no authored field path")?;
        let live = self.live;
        let Some((
            component,
            Node::Each {
                list,
                var,
                key,
                body,
                ..
            },
        )) = self.node(file, span)
        else {
            return Err("list has no authored field path".into());
        };
        let name = written_root(list);
        let prop = component
            .props
            .iter()
            .chain(&component.injects)
            .any(|prop| Some(prop.name.as_str()) == name);
        if prop && !live {
            return Err("list comes from a component property".into());
        }
        if let Some(derive) = component
            .derives
            .iter()
            .find(|derive| Some(derive.name.as_str()) == name)
        {
            return Err(derive_refusal(&derive.name));
        }
        if resource && !prop && written_path(list).is_none() {
            return Err("list is not a direct resource field path".into());
        }
        if written_path(key) != Some(var) {
            return Err(KEY.into());
        }
        let (node, live_only) = match body.as_slice() {
            [node] if node.span() == node_span => (node, false),
            nodes if live && file == node_file => (live_row(nodes, var)?, true),
            [node] => (node, false),
            _ => return Err(SECOND.into()),
        };
        let Node::Element {
            tag,
            positional,
            children,
            span: text_span,
            ..
        } = node
        else {
            return Err(match node {
                Node::When { .. } => "row has a guard; put the guard outside the Markdown loop",
                Node::Match { .. } => "row has a match; put the match outside the Markdown loop",
                _ => SECOND,
            }
            .into());
        };
        if !children.is_empty() {
            return Err(SECOND.into());
        }
        if tag != "text"
            || file != node_file
            || *text_span != node_span
            || positional.first().and_then(written_path) != Some(var)
        {
            return Err("text is not a row field path".into());
        }
        Ok(live_only)
    }
}

// The normal live renderer handles the layout, condition, plain text and row actions.
// Only the one direct field at the selected site gets the Markdown reader.
fn live_row<'a>(body: &'a [Node], var: &str) -> Result<&'a Node, String> {
    let body = match body {
        [Node::Element {
            tag,
            attrs,
            children,
            ..
        }] if matches!(tag.as_str(), "column" | "row")
            && attrs.iter().all(|attr| {
                matches!(attr.name.as_str(), "gap" | "padding")
                    && matches!(attr.value, Expr::Number(..))
            }) =>
        {
            children
        }
        _ => body,
    };
    let plain_text = |node: &Node, row: Option<&str>| {
        matches!(node,
            Node::Element { tag, positional, attrs, children, .. }
            if tag == "text" && attrs.is_empty() && children.is_empty()
                && matches!(positional.as_slice(), [expr] if row.is_none()
                    || matches!(expr, Expr::Str(..)) || written_path(expr) == row)
        )
    };
    let plain_list = |node: &Node| {
        matches!(node,
            Node::Each { list, var: item, key, body, .. }
            if written_path(list) == Some(var)
                && written_path(key) == Some(item.as_str())
                && !body.is_empty()
                && body.iter().all(|child| plain_text(child, Some(item)))
        )
    };
    let row_action = |node: &Node| {
        let Node::Element {
            tag,
            attrs,
            children,
            ..
        } = node
        else {
            return false;
        };
        let mut actions = attrs
            .iter()
            .filter(|a| !matches!(a.name.as_str(), "aria-expanded" | "disabled"));
        let (Some(press), None, [label]) = (actions.next(), actions.next(), children.as_slice())
        else {
            return false;
        };
        let Expr::Call(_, args, _) = &press.value else {
            return false;
        };
        tag == "button"
            && press.name == "press"
            // A button label can also read state, including the selected row.
            && plain_text(label, None)
            && matches!(args.as_slice(), [arg] if written_path(arg) == Some(var))
    };
    // The reader belongs to one authored site, including across mutually exclusive arms.
    let mut candidates = body
        .iter()
        .flat_map(|node| match node {
            Node::When {
                then, otherwise, ..
            } => [then.as_slice(), otherwise.as_slice()],
            _ => [std::slice::from_ref(node), &[]],
        })
        .flatten()
        .filter(|node| !plain_text(node, Some(var)) && !row_action(node) && !plain_list(node));
    match (candidates.next(), candidates.next()) {
        (Some(text), None) => Ok(text),
        _ => Err(SECOND.into()),
    }
}

fn derive_refusal(name: &str) -> String {
    format!("list comes from derive {name}")
}

const KEY: &str = "key is not a row field path; use a field of the Markdown row as the key";
const SECOND: &str = "row has a second node; put it outside the Markdown loop";

fn written_path(expr: &Expr) -> Option<&str> {
    let Expr::Member(base, ..) = expr else {
        return None;
    };
    written_root(base)
}

fn written_root(mut expr: &Expr) -> Option<&str> {
    while let Expr::Member(base, _, _) = expr {
        expr = base;
    }
    match expr {
        Expr::Ident(name, _) => Some(name),
        _ => None,
    }
}

fn inspect(
    plan: &Plan,
    site: usize,
    text: Code,
    arm: Option<ArmsId>,
    authored: &mut Authored<'_>,
) -> Result<Reader, String> {
    let (first, field) = path(plan, text).ok_or("text is not a row field path")?;
    if first.op != Opcode::LoadItem || field.is_empty() {
        return Err("text is not a row field path".into());
    }
    let depth = first.args[0];
    let region = frames(plan, arm)
        .nth(depth as usize)
        .filter(|&id| plan.region(id).kind == RegionKind::Each)
        .ok_or("text is not a row field path")?;
    let loop_row = plan.region(region);
    if crate::list_window::contains_node(plan, &plan.node(NodesId(site as u32))) {
        return Err("list is windowed".into());
    }
    let route_stacks = crate::regions::stack_views(plan);
    if frames(plan, arm).any(|id| {
        id != region
            && plan.region(id).kind == RegionKind::Each
            && !route_stacks.contains(&(id.0 as usize))
            && crate::route_scroll::entry_tabs(plan, id).is_none()
    }) {
        return Err("list is nested in another loop".into());
    }
    let code = loop_row.subject;
    let Some((base, list)) = list_path(plan, code, authored.live) else {
        return Err(if ops(plan, code).any(|op| op.op == Opcode::Filter) {
            "list passes through a filter"
        } else {
            "list uses a call"
        }
        .into());
    };
    let mut live_only = authored.check(site, region, base.op == Opcode::LoadResource)?;
    let node = plan.node(NodesId(site as u32));
    if !node.handlers.is_empty() {
        return Err("row has a handler; attach the handler outside the Markdown loop".into());
    }
    for id in node.bindings.iter() {
        let binding = plan.binding(id);
        if source_binding(true, &binding)
            || crate::expr::constant(plan, binding.expr, &Scope::default()).is_some()
        {
            continue;
        }
        if authored.live
            && binding.kind == exact_plan::BindingKind::Prop
            && binding.id == exact_kernel_style::PropId::TestId as u16
        {
            live_only = true;
        } else {
            return Err(
                "row has a bound property; give the Markdown text constant properties".into(),
            );
        }
    }
    let (item, key) = path(plan, loop_row.key).ok_or(KEY)?;
    if item.op != Opcode::LoadItem || item.args[0] != 0 || key.is_empty() {
        return Err(KEY.into());
    }
    let index = base.args[0] as usize;
    match base.op {
        Opcode::LoadSlot => Err("list comes from state".into()),
        Opcode::LoadDerive => Err(derive_refusal(plan.str(plan.derives[index].name))),
        Opcode::LoadBound => Err("list comes from a match binding".into()),
        Opcode::LoadResource if !authored.live && !plan.resources[index].gate.is_empty() => {
            Err("resource has a gate".into())
        }
        Opcode::LoadResource if !list.is_empty() => Ok(Reader {
            live_only: live_only || !plan.resources[index].gate.is_empty(),
            region,
            key,
            field,
            resource: plan.resources[index].name,
            text,
        }),
        _ => Err("list is not a direct resource field path".into()),
    }
}

fn frames<'a>(plan: &'a Plan, arm: Option<ArmsId>) -> impl Iterator<Item = RegionsId> + 'a {
    std::iter::successors(arm, |&id| plan.region(plan.arm(id).region).arm)
        .map(|id| plan.arm(id).region)
}

fn ops<'a>(plan: &'a Plan, code: Code) -> impl Iterator<Item = Instruction> + 'a {
    instructions(plan.code(code)).map(|op| op.expect("validated plan code"))
}

fn path(plan: &Plan, code: Code) -> Option<(Instruction, Vec<usize>)> {
    let mut steps = ops(plan, code).peekable();
    let base = steps.next()?;
    let fields = fields(&mut steps);
    (steps.next()?.op == Opcode::Return && steps.next().is_none()).then_some((base, fields))
}

fn fields(steps: &mut std::iter::Peekable<impl Iterator<Item = Instruction>>) -> Vec<usize> {
    let mut path = vec![];
    while steps.peek().is_some_and(|op| op.op == Opcode::Field) {
        path.push(steps.next().unwrap().args[0] as usize);
    }
    path
}

// A forwarded list has one compiler-generated derive per component boundary.
// Follow only direct field projections through these captures.
fn list_path(plan: &Plan, code: Code, forward: bool) -> Option<(Instruction, Vec<usize>)> {
    let (mut base, mut fields) = path(plan, code)?;
    while forward && base.op == Opcode::LoadDerive {
        let derive = &plan.derives[base.args[0] as usize];
        if !plan.str(derive.name).starts_with("@argument:") {
            break;
        }
        let (parent, mut prefix) = path(plan, derive.body)?;
        prefix.extend(fields);
        (base, fields) = (parent, prefix);
    }
    Some((base, fields))
}

fn answer(plan: &Plan, reader: &Reader) -> Option<(exact_plan::StrId, Vec<usize>)> {
    let (base, fields) = list_path(plan, plan.region(reader.region).subject, true)?;
    if base.op != Opcode::LoadDerive {
        return None;
    }
    let derive = &plan.derives[base.args[0] as usize];
    (derive.name == reader.resource).then_some((derive.name, fields))
}

fn field<'a>(mut value: &'a Value, fields: &[usize]) -> Result<&'a Value, String> {
    for &index in fields {
        let Value::Record(record) = value else {
            return Err("Baked row Markdown needs the declared record".into());
        };
        value = record
            .get(index)
            .ok_or("Baked row Markdown needs the declared field")?;
    }
    Ok(value)
}

impl Bake {
    pub(crate) fn prepare(
        plan: &Plan,
        runner: &DevStyleSnapshot,
        readers: Readers,
    ) -> Result<Self, String> {
        let mut baked = Self {
            readers,
            ..Self::default()
        };
        for (&site, reader) in &baked.readers.readers {
            let (name, list) = answer(plan, reader).ok_or("Row Markdown needs its baked answer")?;
            let value = runner
                .derive(plan.str(name))
                .ok_or("Row Markdown needs its baked value")?;
            let Value::List(items) = field(&value, &list)? else {
                return Err("Row Markdown needs its declared list".into());
            };
            let mut rows = Vec::with_capacity(items.len());
            let contents = baked.content.entry(site).or_default();
            for item in items.iter() {
                let source = field(item, &reader.field)?
                    .as_str()
                    .ok_or("Row Markdown needs a text field")?;
                if !contents.contains_key(source) {
                    contents.insert(source.into(), parse(source)?);
                }
                let mut key = String::new();
                exact_data_seam::encoding::value_json(field(item, &reader.key)?, &mut key);
                let children = contents[source].data(site);
                rows.push(format!("[{key},{children}]"));
            }
            baked
                .subjects
                .insert(reader.region.0, format!("[{}]", rows.join(",")));
        }
        Ok(baked)
    }

    pub(crate) fn deferred_refusal(&self, site: usize) -> Option<&exact_diag::Diagnostic> {
        self.readers.deferred_refusal(site)
    }

    pub(crate) fn content(&self, site: usize, text: &str) -> Result<Option<&Content>, String> {
        if !self.readers.readers.contains_key(&site) {
            return Ok(None);
        }
        self.content
            .get(&site)
            .and_then(|contents| contents.get(text))
            .map(Some)
            .ok_or_else(|| "Row Markdown does not match its baked answer".into())
    }
}

pub(crate) fn source_binding(reader: bool, binding: &BindingsRow) -> bool {
    reader
        && binding.kind == exact_plan::BindingKind::Prop
        && binding.id == exact_kernel_style::PropId::Text as u16
}

pub(crate) fn children(plan: &Plan, census: &Census, site: usize, scope: &Scope) -> Option<String> {
    census.row_markup.as_ref()?.readers.readers.get(&site)?;
    let item = scope
        .row_item(plan, 0)
        .expect("reader has its checked row frame");
    Some(format!("children:{item}[1]"))
}

pub(crate) fn subject(census: &mut Census, region: u32) -> Option<String> {
    census.row_markup.as_ref()?.subjects.get(&region)?;
    census.row_tables.insert(region);
    Some(format!("rowMarkdown{region}"))
}

pub(crate) fn tables(census: &mut Census) -> String {
    let selected = std::mem::take(&mut census.row_tables);
    let Some(bake) = &census.row_markup else {
        return String::new();
    };
    selected
        .into_iter()
        .map(|region| {
            let rows = crate::sanitize::escape_inline_script(&bake.subjects[&region]);
            format!("const rowMarkdown{region}={rows};")
        })
        .collect()
}

pub(crate) fn finish(census: &mut Census, page: &mut crate::projection::Page) {
    let data = tables(census);
    if !data.is_empty() {
        let start = crate::expr::SCRIPT_START.len();
        page.activation.insert_str(start, &data);
        page.shift_activation_view(data.len());
        if let Some(script) = &mut page.edit_activation {
            script.insert_str(start, &data);
        }
    }
}
