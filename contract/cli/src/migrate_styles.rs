//! Rewrite retired syntax, scoped CSS values and type-checked record copies.
mod css;

use contract_syntax::lex_raw::{scan_raw, RawKind};
use contract_syntax::{Attr, Expr, File, Node, Span, SyntaxError, TemplatePart};
use css::Scope;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Migrate retired syntax and scoped style values in one file.
pub fn migrate_source(source: &str) -> Result<String, Vec<SyntaxError>> {
    let migrated = contract_syntax::migrate::migrate(source)?;
    if !migrated.contains("--")
        || !scan_raw(&migrated)
            .iter()
            .any(|t| t.kind == RawKind::Ident && t.text(&migrated).starts_with("--"))
    {
        return Ok(migrated);
    }
    match inline(&migrated) {
        Ok(Some(out)) => Ok(out),
        Ok(None) => Ok(migrated),
        Err(error) if migrated == source => Err(vec![error]),
        Err(error) => Err(vec![original_location(source, &migrated, error)]),
    }
}

impl crate::CompileSession {
    /// Locate child tasks in a project or one of its files. Resolve imports
    /// against the proposed (path, original, migrated) edits for this walk only.
    pub fn migration_task_warnings(
        &mut self,
        input: &Path,
        edits: impl IntoIterator<Item = (PathBuf, String, String)>,
    ) -> Vec<String> {
        let input = crate::cx::contract_key(input);
        let (root, selected) = if input.is_dir() {
            (input, None)
        } else {
            let Ok(root) = crate::app_root(&input) else {
                return Vec::new();
            };
            (root, Some(input))
        };
        let entry = root.join("app.contract");
        let selected = selected.as_deref();
        let entry = selected.filter(|_| !entry.exists()).unwrap_or(&entry);
        self.with_cx(|cx| {
            let mut originals = BTreeMap::new();
            for (path, before, after) in edits {
                let path = crate::cx::contract_key(&path);
                if before != after {
                    originals.insert(path.clone(), before);
                }
                cx.contract_overlays.insert(path, after.into());
            }
            let Some((mut components, sources)) =
                crate::sources::migration_components(cx, entry, &root)
            else {
                return Vec::new();
            };
            let Some(app) = components.next() else {
                return Vec::new();
            };
            let mut warnings = Vec::new();
            for child in components {
                for task in &child.tasks {
                    let id = task.span.source_id as usize;
                    let path = sources.path(task.span);
                    if sources.origins[id] != crate::resolve::Origin::App
                        || selected.is_some_and(|file| file != path)
                    {
                        continue;
                    }
                    let Ok(relative) = path.strip_prefix(&root) else {
                        continue;
                    };
                    let mut warning = task_warning(&app.name, &child.name, task);
                    if let Some(before) = originals.get(path) {
                        warning = original_location(before, &sources.texts[id], warning);
                    }
                    let file = relative.to_string_lossy().replace('\\', "/");
                    warnings.push(format!(
                        "{file}:{}: warning [{}] {}",
                        warning.span, warning.id, warning.message
                    ));
                }
            }
            warnings
        })
    }

    /// Migrate one file in memory, resolving record shapes under this session's import policy.
    pub fn migrate_path_source(
        &mut self,
        path: &Path,
        source: &str,
    ) -> Result<String, Vec<SyntaxError>> {
        let mut after = migrate_source(source)?;
        if !after.contains('(') {
            return Ok(after);
        }
        let Ok(mut root) = crate::app_root(path) else {
            return Ok(after);
        };
        if let Some(policy) = self.workspace_policy() {
            if !root.starts_with(policy.root()) {
                root = policy.root().to_owned();
            }
        }
        // A repaired inner copy lets the type checker validate its enclosing call.
        self.with_cx(|cx| {
            let mut tables = None;
            let mut tried_tables = false;
            while let Ok((file, _)) = crate::sources::load_in(cx, path, &after, &root) {
                let Err(errors) = crate::sources::check_source_types(&file, tables.clone()) else {
                    break;
                };
                if !tried_tables && errors.iter().any(|e| e.id == "type-strings-missing") {
                    tried_tables = true;
                    tables = crate::strings::load_in(&root, path, cx.policy.as_mut())
                        .ok()
                        .flatten();
                    if tables.is_some() {
                        continue;
                    }
                }
                let edits = errors
                    .into_iter()
                    .filter(|e| e.id == "type-legacy-record-copy" && e.span.source_id == 0)
                    .filter_map(|e| crate::edits::record_copy_replacement(&after, e.span))
                    .collect();
                if crate::edits::apply_replacements(&mut after, edits) == 0 {
                    break;
                }
            }
        });
        Ok(after)
    }
}

fn task_warning(root: &str, child: &str, task: &contract_syntax::Task) -> SyntaxError {
    let name = &task.name;
    SyntaxError {
        id: "type-child-resource",
        span: task.span,
        message: format!(
            "Move `task {name}`, its action and state from `{child}` to the root `{root}`. \
             Gate it on the condition that shows `{child}` (`task {name} when visible:`). \
             Combine visibility with any existing condition using `&&` and keep the key. \
             Pass values and actions as props. Independent timers need separate state and a root task per instance."
        ),
    }
}

fn inline(migrated: &str) -> Result<Option<String>, SyntaxError> {
    let file = contract_syntax::parse_source_partial_raw(migrated, 0)
        .map_err(|mut p| p.errors.remove(0))?;
    for style in &file.styles {
        for attr in style.attrs.iter().chain(&style.reduced_motion) {
            if property_name(&attr.name).starts_with("--") {
                return Err(manual(attr.span, "move the declaration from the reusable style to its owning element or app design"));
            }
        }
    }
    let mut editor = Editor::new(migrated, &file);
    for component in file.components.iter().chain(&file.members) {
        for node in &component.view {
            editor.node(node, &mut Vec::new())?;
        }
    }
    let mut edits = editor.edits;
    if edits.is_empty() {
        return Ok(None);
    }
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = String::with_capacity(migrated.len());
    let mut copied = 0;
    for (range, text) in edits {
        let before = migrated.get(copied..range.start).ok_or_else(|| {
            manual(
                Span::point(1, 1),
                "overlapping property edits need an explicit source edit",
            )
        })?;
        out.push_str(before);
        out.push_str(&text);
        copied = range.end;
    }
    out.push_str(&migrated[copied..]);
    contract_syntax::parse(&out)?;
    Ok(Some(out))
}

// The Slate conversion may have inserted whole lines. Retain an exact
// authored location when the token is unique or a repeated declaration
// kept its position among declarations. Otherwise label the converted site.
fn original_location(before: &str, after: &str, mut error: SyntaxError) -> SyntaxError {
    let at = error.span;
    let old = scan_raw(before);
    let new = scan_raw(after);
    if let Some(token) = new.iter().find(|t| t.line == at.line && t.col == at.col) {
        let spelling = token.text(after);
        let matches = |t: &contract_syntax::lex_raw::RawToken, text: &str| {
            t.kind == token.kind && t.text(text) == spelling
        };
        let mut candidates = old.iter().filter(|t| matches(t, before));
        let indices: Vec<_> = new.iter().filter(|t| matches(t, after)).collect();
        let original = if indices.len() == 1 && candidates.clone().count() == 1 {
            candidates.next()
        } else if token.kind == RawKind::Ident
            && (spelling.starts_with("--") || spelling == "task")
            && candidates.clone().count() == indices.len()
        {
            indices
                .iter()
                .position(|t| t.start == token.start)
                .and_then(|i| candidates.nth(i))
        } else {
            None
        };
        if let Some(t) = original {
            error.span = Span::at(t.line, t.col, t.col + (at.end_col - at.col), 0);
            return error;
        }
    }
    error.message = format!(
        "At line {}, column {} after the syntax conversion, {}",
        at.line, at.col, error.message
    );
    error.span = Span::point(1, 1);
    error
}

fn manual(span: Span, reason: impl AsRef<str>) -> SyntaxError {
    SyntaxError {
        id: "migrate-scoped-property",
        message: reason.as_ref().to_owned(),
        span,
    }
}

fn property_name(name: &str) -> &str {
    name.split_once(' ').map_or(name, |(_, row)| row)
}

fn literal(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Str(s, _) => Some(s),
        Expr::Template(parts, _) => match parts.as_slice() {
            [] => Some(""),
            [TemplatePart::Text(s)] => Some(s),
            _ => None,
        },
        _ => None,
    }
}

struct Editor<'a> {
    source: &'a str,
    file: &'a File,
    lines: Vec<usize>,
    edits: Vec<(Range<usize>, String)>,
    remaining: usize,
}

impl<'a> Editor<'a> {
    fn new(source: &'a str, file: &'a File) -> Self {
        Self {
            source,
            file,
            lines: std::iter::once(0)
                .chain(source.match_indices('\n').map(|(at, _)| at + 1))
                .collect(),
            edits: Vec::new(),
            remaining: css::MAX_SUBSTITUTION_BYTES,
        }
    }

    fn range(&self, span: Span) -> Range<usize> {
        let line = self.lines[span.line as usize - 1];
        line + span.col as usize - 1..line + span.end_col as usize - 1
    }

    fn remove(&mut self, attr: &Attr) -> Result<(), SyntaxError> {
        let end = self
            .file
            .names
            .extents
            .get(&attr.span)
            .ok_or_else(|| manual(attr.span, "move this declaration onto its element"))?;
        let mut start = self.range(attr.span).start;
        let mut end = self.range(*end).end;
        let declaration = &self.source[start..end];
        if declaration.contains("//")
            && scan_raw(declaration)
                .iter()
                .any(|t| t.kind == RawKind::Comment)
        {
            return Err(manual(
                attr.span,
                "move the comment outside the declaration before inlining its value",
            ));
        }
        let leading = self.source[..start].trim_end_matches([' ', '\t']).len();
        let trailing = end + self.source[end..].len()
            - self.source[end..].trim_start_matches([' ', '\t']).len();
        if (leading == 0 || self.source[..leading].ends_with('\n'))
            && self.source[trailing..].starts_with(['\r', '\n'])
        {
            start = leading;
            end = trailing
                + if self.source[trailing..].starts_with("\r\n") {
                    2
                } else {
                    1
                };
        } else if leading > 0 && !self.source[..leading].ends_with('\n') {
            start = leading;
        }
        self.edits.push((start..end, String::new()));
        Ok(())
    }

    fn node(&mut self, node: &'a Node, scopes: &mut Vec<Scope<'a>>) -> Result<(), SyntaxError> {
        let attrs = match node {
            Node::Element { attrs, .. }
            | Node::WithStyle { attrs, .. }
            | Node::Section { attrs, .. } => attrs.as_slice(),
            Node::Use { .. } | Node::Slot { .. } | Node::Children { .. } if !scopes.is_empty() => {
                return Err(manual(
                    node.span(),
                    "pass the inherited value to this component or slot explicitly",
                ))
            }
            _ => &[],
        };
        for a in attrs {
            if !a.name.starts_with("--") && property_name(&a.name).starts_with("--") {
                return Err(manual(
                    a.span,
                    "make the state-dependent declaration explicit in each affected style",
                ));
            }
        }
        let declarations: Vec<_> = attrs.iter().filter(|a| a.name.starts_with("--")).collect();
        let local = !declarations.is_empty();
        if local {
            if !matches!(node, Node::Element { .. }) {
                return Err(manual(
                    declarations[0].span,
                    "declare the property on its owning element",
                ));
            }
            scopes.push(Scope::new());
            define(&declarations, scopes, &mut self.remaining)?;
            for declaration in declarations {
                self.remove(declaration)?;
            }
        }
        if !scopes.is_empty() {
            if matches!(node, Node::Element { tag, .. } if tag == "outlet") {
                return Err(manual(
                    node.span(),
                    "pass the inherited value into the routed component at this outlet",
                ));
            }
            for attr in attrs {
                if matches!(
                    attr.name.as_str(),
                    "class" | "style" | contract_syntax::ast::STYLE_LIST_ATTR
                ) {
                    return Err(manual(attr.span, "make the referenced style's inherited values explicit before migrating this element"));
                }
                let row = property_name(&attr.name);
                if contract_lower::tags::style(row) {
                    self.expression(&attr.value, scopes)?;
                }
            }
        }
        for child in node.children() {
            self.node(child, scopes)?;
        }
        if local {
            scopes.pop();
        }
        Ok(())
    }

    fn expression(&mut self, e: &Expr, scopes: &[Scope<'_>]) -> Result<(), SyntaxError> {
        if let Some(text) = literal(e) {
            let span = e.span();
            let value = css::resolve(text, scopes, false, &mut self.remaining)
                .map_err(|why| manual(span, why))?;
            if value.changed {
                self.edits.push((
                    self.range(span),
                    serde_json::to_string(&value.text).expect("string is JSON"),
                ));
            }
            return Ok(());
        }
        match e {
            Expr::Ternary(_, yes, no, _) | Expr::Match { some: yes, none: no, .. } => {
                self.expression(yes, scopes)?;
                self.expression(no, scopes)?;
            }
            Expr::EnumMatch { arms, .. } => {
                for arm in arms { self.expression(&arm.body, scopes)?; }
            }
            Expr::Number(..) | Expr::Bool(..) | Expr::None(_) => {}
            _ => return Err(manual(e.span(), "make the computed style's possible CSS values explicit before replacing inherited properties")),
        }
        Ok(())
    }
}

fn define<'a>(
    attrs: &[&'a Attr],
    scopes: &mut [Scope<'a>],
    remaining: &mut usize,
) -> Result<(), SyntaxError> {
    let mut pending = BTreeMap::new();
    for a in attrs {
        let text = match (literal(&a.value), &a.value) {
            (Some(text), _) => text.to_owned(),
            (_, Expr::Number(value, _)) => value.to_string(),
            _ => {
                return Err(manual(
                    a.span,
                    format!("pass the computed value of {} explicitly", a.name),
                ))
            }
        };
        let value =
            css::resolve(&text, &[], false, remaining).map_err(|why| manual(a.span, why))?;
        pending.insert(a.name.as_str(), (a.span, text, value.reads));
    }
    // A declaration inherits its parent's computed value. A declaration on
    // this element shadows it even when the new declaration is later in source.
    let mut dependents = BTreeMap::<String, Vec<&str>>::new();
    let names: BTreeSet<_> = pending.keys().copied().collect();
    let mut ready = Vec::new();
    for (&name, (_, _, reads)) in &mut pending {
        reads.retain(|read| names.contains(read.as_str()));
        for read in &*reads {
            dependents.entry(read.clone()).or_default().push(name);
        }
        if reads.is_empty() {
            ready.push(name);
        }
    }
    while let Some(name) = ready.pop() {
        let (span, text, _) = pending.remove(name).unwrap();
        let value =
            css::resolve(&text, scopes, true, remaining).map_err(|why| manual(span, why))?;
        scopes.last_mut().unwrap().insert(name, value);
        for user in dependents.remove(name).unwrap_or_default() {
            let (_, _, reads) = pending.get_mut(user).unwrap();
            reads.remove(name);
            if reads.is_empty() {
                ready.push(user);
            }
        }
    }
    if let Some((name, (span, _, _))) = pending.first_key_value() {
        return Err(manual(
            *span,
            format!("{name} depends on a property cycle; resolve its value before migration"),
        ));
    }
    Ok(())
}
