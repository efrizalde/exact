//! Checked source edits (LLP 1172.020 E3, LLP 1172.025 A2a).
use crate::authored::{test_ids, Sources};
use contract_syntax::{Attr, Expr, File, Node, Span, TypeExpr, VisitSpans};
use exact_session_host::selection::{Place, SourceIdentity};
use exact_session_host::StyleChange;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::{Path, PathBuf},
};
#[path = "edit_component.rs"]
mod component;
use component::{Calls, Compiled, IdExclusions};

/// Why an edit is refused, each as its own finding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The property or value is outside the typed writer’s vocabulary.
    Type(String),
    /// The target is missing, ambiguous or uses an expression.
    Target(String),
    /// A target refusal with the authored use that supplied it.
    TargetAt(String, exact_diag::Range),
    /// The edited app would not compile.
    Compile(String),
    /// The current spelling, or the insertion point when the property is absent.
    Expectation(String, exact_diag::Range),
}

impl Refusal {
    pub fn message(&self) -> &str {
        let (Refusal::Type(m)
        | Refusal::Target(m)
        | Refusal::TargetAt(m, _)
        | Refusal::Compile(m)
        | Refusal::Expectation(m, _)) = self;
        m
    }

    pub fn diagnostic(&self) -> exact_diag::Diagnostic {
        use exact_diag::{ids, Applicability, Diagnostic, Fix};
        let id = match self {
            Self::Target(_) | Self::TargetAt(..) => ids::SESSION_NO_TARGET,
            Self::Expectation(..) => ids::SESSION_EXPECTATION,
            _ => ids::SESSION_REFUSED,
        };
        let mut diagnostic = Diagnostic::new(id, self.message())
            .lost("Nothing ran.")
            .fix(Fix::command(
                format!("Read the rule for {}", id.name),
                Applicability::None,
                ["exact", "explain", id.name],
            ));
        if let Self::Expectation(_, range) | Self::TargetAt(_, range) = self {
            diagnostic.range = Some(range.clone());
        }
        diagnostic
    }
}

pub fn no_selection(reason: impl std::fmt::Display) -> exact_diag::Diagnostic {
    use exact_diag::{ids, Applicability, Diagnostic, Fix};
    Diagnostic::new(
        ids::SESSION_NO_SELECTION,
        format!("{reason}. Run exact select <host> <test id | node n | --point x,y> and retry."),
    )
    .lost("Nothing ran.")
    .fix(Fix::command(
        "Select a mounted node",
        Applicability::None,
        [
            "exact",
            "select",
            "<host>",
            "<test id | node n | --point x,y>",
        ],
    ))
}

pub(crate) fn held(
    answer: exact_session_host::selection::Selection,
) -> Result<exact_session_host::selection::Selected, &'static str> {
    use exact_session_host::selection::{Absence, Selection};
    match answer {
        Selection::Mounted(selected) => Ok(selected),
        Selection::Absent {
            reason: Absence::Unselected,
        } => Err("No node is selected"),
        _ => Err("The held selection no longer names a mounted node"),
    }
}

pub(crate) struct SelectedSite {
    pub place: Place,
    pub revision: String,
    pub component: Option<(usize, exact_plan::ComponentUsesId)>,
    pub call: Option<SourceIdentity>,
    /// The held selection as revalidated against the sources this edit reads.
    pub held: Option<(exact_session_host::selection::Identity, Option<String>)>,
}

pub(crate) fn selected_site(
    app: &Path,
    selected: exact_session_host::selection::Selected,
    file: String,
    site: &exact_engine_api::Site,
    identity: Option<&exact_session_host::selection::Identity>,
) -> Result<(String, SelectedSite), exact_diag::Diagnostic> {
    let place = Place::at(file, site);
    if place != selected.place {
        return Err(no_selection("The selected declaration changed"));
    }
    let refused = |error| Refusal::Compile(error).diagnostic();
    let sources = Sources::read(app).map_err(refused)?;
    sources
        .verify(&selected.source_revision, &place.file)
        .map_err(refused)?;
    if let Some(identity) = identity {
        let expected = sources
            .resolve(identity)
            .map_err(|stale| refused(stale.message()))?;
        if place != expected
            || selected.node.keys.as_ref() != Some(&identity.keys)
            || selected.node.use_id != identity.use_id
        {
            return Err(refused(
                "The host returned a node outside the held authored identity; reopen the host and select again".into(),
            ));
        }
    }
    let revision = sources
        .file_revision(&place.file)
        .ok_or_else(|| no_selection("The selected declaration has no source"))?;
    let component = site.instance.as_ref().map(|call| {
        (
            selected.node.site as usize,
            exact_plan::ComponentUsesId(call.use_id),
        )
    });
    if selected.node.use_id != component.map(|(_, id)| id.0) {
        return Err(no_selection("The selected component use changed"));
    }
    let call = match (identity, site.instance.as_ref()) {
        (Some(identity), _) => identity.call.clone(),
        (None, Some(instance)) => {
            let file = instance
                .file
                .clone()
                .ok_or_else(|| no_selection("The selected caller has no source"))?;
            let revision = sources
                .file_revision(&file)
                .ok_or_else(|| no_selection("The selected caller has no source"))?;
            Some(SourceIdentity {
                place: Place {
                    file,
                    start: instance.source.start,
                    end: instance.source.end,
                },
                revision: revision.into(),
                slice: None,
            })
        }
        (None, None) => None,
    };
    let label = selected.node.test_id.unwrap_or_else(|| {
        format!(
            "node {}",
            selected.node.node.expect("the selected node was verified")
        )
    });
    Ok((
        label,
        SelectedSite {
            place,
            revision: revision.into(),
            component,
            call,
            held: None,
        },
    ))
}

/// A checked edit of one source file: its text before and after, and the changed lines.
#[derive(Clone, Debug)]
pub struct Edit {
    pub path: PathBuf,
    pub before: String,
    pub after: String,
    pub diff: Vec<String>,
    pub at: Span,
    cut: Range<usize>,
    pub(crate) argument_replacement: Option<String>,
    pub(crate) declaration: Option<Place>,
    entry: PathBuf,
    overlays: Vec<(PathBuf, String)>,
    sources: Sources,
}

pub(crate) struct StyleTarget<'a> {
    pub test_id: &'a str,
    pub place: Option<&'a Place>,
    pub expect: Option<&'a str>,
    pub revision: Option<&'a str>,
    pub component: Option<(usize, exact_plan::ComponentUsesId)>,
    pub call: Option<&'a SourceIdentity>,
}

impl<'a> From<&'a str> for StyleTarget<'a> {
    fn from(test_id: &'a str) -> Self {
        Self {
            test_id,
            place: None,
            expect: None,
            revision: None,
            component: None,
            call: None,
        }
    }
}

fn literal(
    property: &str,
    rows: &[exact_kernel_style::StyleId],
    value: &str,
) -> Result<String, Refusal> {
    use exact_kernel_style::StyleCodec::*;
    if value.trim().eq_ignore_ascii_case("unset") {
        return Err(Refusal::Type(format!(
            "Use --remove to delete the authored `{property}` attribute."
        )));
    }
    let numeric = rows
        .iter()
        .all(|row| matches!(row.codec(), Dimension | F32));
    let text = rows.iter().all(|row| {
        matches!(
            row.codec(),
            Dimension | F32 | ColorValue | KeywordColor | Paint | BoxShadow | TextShadow
        ) && exact_kernel_style::style::takes_text(*row)
    });
    if numeric {
        if let Ok(n) = value.parse::<f64>() {
            if n.is_finite() {
                let unsigned = value.strip_prefix('-').unwrap_or(value);
                let spelled = contract_syntax::Lexer::tokenize(unsigned, 1).is_ok_and(|tokens| {
                    tokens.first().is_some_and(|token| {
                        matches!(token.kind, contract_syntax::TokenKind::Number(_))
                            && token.span.col == 1
                            && token.span.end_col as usize == unsigned.len() + 1
                    })
                });
                return Ok(if spelled {
                    value.to_owned()
                } else {
                    n.to_string()
                });
            }
        }
    }
    if text && !value.trim().is_empty() && !value.contains(['\n', '\r']) {
        if !style_text(value, rows) {
            return Err(Refusal::Type(format!(
                "`{property}` expects a literal of its schema type ({}). Give a CSS value of that type, or use set-token on its declaration.",
                contract_lower::vocab::codec(rows[0])
            )));
        }
        return Ok(serde_json::Value::String(value.to_owned()).to_string());
    }
    let fix = if numeric {
        "give a finite number, such as 16"
    } else {
        "edit the property in Contract or change its token with set-token"
    };
    Err(Refusal::Type(format!(
        "`{property}` cannot take `{value}` through this writer. {fix}."
    )))
}

pub(crate) fn valid_offer(property: &str, value: &StyleChange) -> bool {
    use contract_lower::tags::AttrTarget;
    let StyleChange::Set(value) = value else {
        return false;
    };
    match contract_lower::style_names::lookup(property) {
        Some(AttrTarget::Styles(rows)) => literal(property, rows, value).is_ok(),
        _ => false,
    }
}

fn style_text(text: &str, rows: &[exact_kernel_style::StyleId]) -> bool {
    use exact_kernel_style::{style::roles, StyleCodec, StyleProps, StyleValue};
    if rows.iter().any(|row| {
        matches!(
            row.codec(),
            StyleCodec::ColorValue
                | StyleCodec::KeywordColor
                | StyleCodec::Paint
                | StyleCodec::BoxShadow
                | StyleCodec::TextShadow
        )
    }) && (roles::role(text).is_some()
        || text
            .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ','))
            .any(|word| roles::role(word).is_some()))
    {
        return false;
    }
    let mut style = StyleProps::default();
    let check = |value: &str| {
        let value = StyleValue::Text(value.into());
        rows.iter()
            .all(|&row| value.unsets(row) || style.set_dynamic(row, &value).is_ok())
    };
    let mut check = check;
    check(text)
        || (rows.len() > 1
            && exact_kernel_style::style::sides::values(text)
                .into_iter()
                .all(check))
}

/// Replay an already admitted edit against its recorded preimage.
pub fn apply<'a>(
    text: &str,
    test_id: &str,
    property: &str,
    value: impl Into<StyleChange<&'a str>>,
) -> Result<(String, Vec<String>), Refusal> {
    let file = parse(text)?;
    let mut targets = Targets::default();
    targets.read(Path::new("app.contract"), &file, test_id);
    // The recorded edit already passed source-graph and compiler admission.
    targets.computed.clear();
    let target = targets.only(test_id, |path| path.display().to_string())?;
    apply_to(
        text,
        file,
        target.head,
        test_id,
        property,
        value.into(),
        None,
        None,
    )
    .map(|(after, diff, _, _)| (after, diff))
}

fn parse(text: &str) -> Result<File, Refusal> {
    contract_syntax::parse(text)
        .map_err(|e| Refusal::Compile(format!("the source does not parse: {}", e.message)))
}

fn nodes(file: &File) -> impl Iterator<Item = &Node> {
    file.components
        .iter()
        .chain(&file.members)
        .flat_map(|component| Node::walk(&component.view))
}

struct Target {
    path: PathBuf,
    head: Span,
    at: Span,
    component: Option<(usize, exact_plan::ComponentUsesId)>,
    argument: Option<(String, Span)>,
}

#[derive(Default)]
struct Targets {
    literal: Vec<Target>,
    computed: Vec<Target>,
}

impl Targets {
    fn read(&mut self, path: &Path, file: &File, id: &str) {
        for (span, attr) in test_ids(file) {
            let target = || Target {
                path: path.into(),
                head: span,
                at: attr.span,
                component: None,
                argument: None,
            };
            match &attr.value {
                Expr::Str(value, _) if value == id => self.literal.push(target()),
                Expr::Str(..) => {}
                value if may_name(value, id) => self.computed.push(target()),
                _ => {}
            }
        }
    }

    fn only(self, id: &str, name: impl Fn(&Path) -> String) -> Result<Target, Refusal> {
        let locations = |sites: &[Target]| {
            sites
                .iter()
                .map(|site| format!("{}:{}", name(&site.path), site.at))
                .collect::<Vec<_>>()
                .join(", ")
        };
        match (self.literal.len(), self.computed.is_empty()) {
            (1, true) => Ok(self.literal.into_iter().next().unwrap()),
            (2.., _) => Err(Refusal::Target(format!(
                "testId {id:?} is ambiguous at {}. Use a literal written by one element, or select the node and omit the target.",
                locations(&self.literal)
            ))),
            (_, false) => Err(Refusal::Target(format!(
                "testId {id:?} cannot be resolved: the testId at {} is not literal. Use a literal written by one element, or select the node and omit the target.",
                locations(&self.computed)
            ))),
            (0, true) => Err(Refusal::Target(format!(
                "no element of the app's source writes testId {id:?}; give a literal test id, or select the node and omit the target"
            ))),
        }
    }
}

fn may_name(value: &Expr, id: &str) -> bool {
    use contract_syntax::TemplatePart::Text;
    match value {
        Expr::Str(value, _) => value == id,
        Expr::Template(parts, _) => {
            !matches!(parts.first(), Some(Text(prefix)) if !id.starts_with(prefix))
                && !matches!(parts.last(), Some(Text(suffix)) if !id.ends_with(suffix))
        }
        Expr::Ternary(_, yes, no, _) => may_name(yes, id) || may_name(no, id),
        _ => true,
    }
}

type SourceFiles<'a> = BTreeMap<PathBuf, (&'a str, File)>;

fn apply_to(
    text: &str,
    mut file: File,
    head: Span,
    test_id: &str,
    property: &str,
    change: StyleChange<&str>,
    compiled: Option<(&Compiled<'_>, &Path)>,
    expectation: Option<(&str, &str)>,
) -> Result<(String, Vec<String>, Span, Range<usize>), Refusal> {
    use contract_lower::tags::AttrTarget;
    let Some(AttrTarget::Styles(rows)) = contract_lower::style_names::lookup(property) else {
        return Err(Refusal::Type(format!(
            "`{property}` is no style property an element authors; set one such as `gap`"
        )));
    };
    let literal = match change {
        StyleChange::Set(value) => Some(literal(property, rows, value)?),
        StyleChange::Remove => None,
    };
    let Some(Node::Element { attrs, .. }) = nodes(&file).find(|node| node.span() == head) else {
        return Err(Refusal::Target(format!(
            "testId {test_id:?} has no element at {head}"
        )));
    };
    let attr = attrs
        .iter()
        .find(|attr| attr.name == property && attr.written);
    let (at, cut, replacement) = match (attr, literal.as_deref()) {
        (Some(attr), literal) => {
            let end = file
                .names
                .extents
                .get(&attr.span)
                .copied()
                .unwrap_or_else(|| attr.value.span());
            if !matches!(attr.value, Expr::Str(..) | Expr::Number(..))
                || compiled
                    .is_some_and(|(compiled, path)| !compiled.literal(path, head, attr, rows))
            {
                let from = offset(text, Span::point(attr.span.line, attr.span.end_col));
                let to = offset(text, Span::point(end.line, end.end_col));
                let binding = text[from..to].trim_start().trim_start_matches('=').trim();
                return Err(Refusal::Target(format!(
                    "`{test_id}` binds `{property}` to {binding}. Edit its source expression or use set-token on its declaration."
                )));
            }

            let (start, last) = file.names.expression(&attr.value).ok_or_else(|| {
                Refusal::Target(format!(
                    "Cannot locate the literal for `{property}`. Edit it in Contract."
                ))
            })?;
            let spelling = byte_range(text, start, last);
            if let Some((file, expected)) = expectation {
                if text[spelling.clone()] != *expected {
                    return Err(expectation_refusal(file, text, spelling));
                }
            }
            if let Some(value) = literal {
                if last.line != start.line {
                    return Err(Refusal::Target(format!(
                        "`{test_id}` writes `{property}` across lines. Edit its literal in Contract."
                    )));
                }
                (start, spelling, value.to_owned())
            } else {
                let cut = removal_range(text, byte_range(text, attr.span, end));
                (attr.span, cut, String::new())
            }
        }
        (None, Some(value)) => {
            let last = attrs
                .iter()
                .filter(|a| a.written && a.span != head && !a.name.starts_with(':'))
                .map(|a| file.names.extents.get(&a.span).unwrap_or(&a.span))
                .map(|end| end.line)
                .max()
                .unwrap_or(head.line);
            let at = header_end(text, head, last).ok_or_else(|| {
                Refusal::Target(format!(
                    "Cannot append `{property}` to `{test_id}`'s header. Add it in Contract."
                ))
            })?;
            let cut = byte_range(text, at, at);
            if let Some((file, expected)) = expectation {
                if !expected.is_empty() {
                    return Err(expectation_refusal(file, text, cut));
                }
            }
            (at, cut, format!(" {property}={value}"))
        }
        (None, None) => {
            return Err(Refusal::Target(format!(
                "`{test_id}` does not author `{property}`. Inspect its style origin or remove a property it writes."
            )));
        }
    };

    let after = format!("{}{replacement}{}", &text[..cut.start], &text[cut.end..]);
    if !proves_edit(
        text,
        &after,
        &cut,
        &mut file,
        head,
        property,
        literal.as_deref(),
    ) {
        return Err(Refusal::Target(format!(
            "Cannot prove this edit changes only `{property}` on testId {test_id:?}. Edit its declaration in Contract."
        )));
    }
    let diff = changed_lines(text, cut.clone(), &replacement);
    Ok((after, diff, at, cut))
}

fn expectation_refusal(file: &str, text: &str, bytes: Range<usize>) -> Refusal {
    let range = exact_diag::Range::in_text(file, text, bytes.start, bytes.end);
    Refusal::Expectation(
        format!(
            "The present spelling is {:?} at {file}:{}..{}. Check the source and retry with its present spelling.",
            &text[bytes], range.start, range.end
        ),
        range,
    )
}

fn offset(text: &str, at: Span) -> usize {
    text.split_inclusive('\n')
        .take(at.line as usize - 1)
        .map(str::len)
        .sum::<usize>()
        + at.col as usize
        - 1
}

fn byte_range(text: &str, begin: Span, end: Span) -> Range<usize> {
    offset(text, begin)..offset(text, Span::point(end.line, end.end_col))
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |before| before + 1)
}

fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |after| at + after)
}

fn removal_range(text: &str, attribute: Range<usize>) -> Range<usize> {
    let first = line_start(text, attribute.start);
    let last = line_end(text, attribute.end);
    let leading = &text[first..attribute.start];
    let trailing = &text[attribute.end..last];
    if leading.trim().is_empty() {
        if trailing.trim().is_empty() {
            return first..(last + usize::from(last < text.len()));
        }
        let skip = trailing.len() - trailing.trim_start_matches([' ', '\t']).len();
        return attribute.start..attribute.end + skip;
    }
    first + leading.trim_end_matches([' ', '\t']).len()..attribute.end
}

pub(crate) fn changed_lines(text: &str, cut: Range<usize>, replacement: &str) -> Vec<String> {
    let first = line_start(text, cut.start);
    let last = if text[..cut.end].ends_with('\n') {
        cut.end
    } else {
        line_end(text, cut.end)
    };
    let after = format!(
        "{}{replacement}{}",
        &text[first..cut.start],
        &text[cut.end..last]
    );
    text[first..last]
        .split_terminator('\n')
        .map(|line| format!("-{line}"))
        .chain(after.split_terminator('\n').map(|line| format!("+{line}")))
        .collect()
}

fn header_end(text: &str, head: Span, last_line: u32) -> Option<contract_syntax::Span> {
    use contract_syntax::{Lexer, Span, TokenKind};
    let tokens = Lexer::tokenize(text, 1).ok()?;
    let mut end = head;
    for token in tokens.iter().skip_while(|token| token.span < head) {
        match token.kind {
            TokenKind::Newline if end.line >= last_line => {
                return Some(Span::point(end.line, end.end_col));
            }
            // In Slate v1 (`LLP 1248` D1), an element header with children ends with a
            // trailing `:`; insert appended attributes right before that `:` (or `{`).
            TokenKind::Punct(":" | "{") if token.span.line >= last_line => {
                if let Some(next) = tokens.iter().skip_while(|t| t.span <= token.span).next() {
                    if matches!(next.kind, TokenKind::Newline | TokenKind::Eof) {
                        return Some(Span::point(end.line, end.end_col));
                    }
                }
                end = token.span;
            }
            TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent | TokenKind::Eof => {}
            _ => end = token.span,
        }
    }
    None
}

fn element_attrs(nodes: &mut [Node], head: Span) -> Option<&mut Vec<Attr>> {
    for node in nodes {
        if node.span() == head {
            return match node {
                Node::Element { attrs, .. } => Some(attrs),
                Node::Use { args, .. } => Some(args),
                _ => None,
            };
        }
        for (children, _) in node.scoped_child_lists_mut() {
            if let Some(attrs) = element_attrs(children, head) {
                return Some(attrs);
            }
        }
    }
    None
}

fn proves_edit(
    original: &str,
    candidate: &str,
    cut: &Range<usize>,
    file: &mut File,
    head: Span,
    property: &str,
    literal: Option<&str>,
) -> bool {
    candidate
        .strip_prefix(&original[..cut.start])
        .and_then(|rest| rest.strip_suffix(&original[cut.end..]))
        .is_some()
        && same_except_property(file, candidate, head, property, literal)
}

/// Compare the parsed files after removing the intended property from the intended element.
fn same_except_property(
    before: &mut File,
    text: &str,
    head: Span,
    property: &str,
    literal: Option<&str>,
) -> bool {
    fn remove(file: &mut File, head: Span, property: &str) -> Option<(Span, Span)> {
        let attrs = file
            .components
            .iter_mut()
            .chain(&mut file.members)
            .find_map(|component| element_attrs(&mut component.view, head))?;
        let index = attrs
            .iter()
            .position(|attr| attr.written && attr.name == property)?;
        let attr = attrs.remove(index);
        file.names.expression(&attr.value)
    }

    let Ok(mut after) = contract_syntax::parse(text) else {
        return false;
    };
    match (literal, remove(&mut after, head, property)) {
        (None, None) => {}
        (Some(value), Some((first, last)))
            if text.get(byte_range(text, first, last)) == Some(value) => {}
        _ => return false,
    }
    if remove(before, head, property).is_none() && literal.is_none() {
        return false;
    }
    for file in [&mut *before, &mut after] {
        file.names = Default::default();
        file.visit_spans(&mut |span| *span = Span::default());
    }
    *before == after
}

/// Check an entry-file edit for a replay carrier.
pub fn check<'a>(
    app: &Path,
    test_id: &str,
    property: &str,
    value: impl Into<StyleChange<&'a str>>,
) -> Result<Edit, Refusal> {
    check_target(app, test_id.into(), property, value, None)
}

/// Check the sources an edit's private compiler actually reads.
pub fn check_in_capture<'a>(
    app: &Path,
    host: &str,
    test_id: &str,
    property: &str,
    value: impl Into<StyleChange<&'a str>>,
) -> Result<Edit, Refusal> {
    check_target(app, test_id.into(), property, value, Some(host))
}

pub(crate) fn check_target<'a>(
    app: &Path,
    target: StyleTarget<'_>,
    property: &str,
    value: impl Into<StyleChange<&'a str>>,
    host: Option<&str>,
) -> Result<Edit, Refusal> {
    let edit = locate_in_with(app, target, property, value, &[], None, host)?;
    edit.entry_only()?;
    compile(&edit, false, |entry, texts| {
        let mut session = contract::CompileSession::new();
        session.set_contract_overlays(texts);
        session.compile_path(entry)
    })
    .map_err(|error| compile_refusal(error, app, host))?;
    Ok(edit)
}

pub(crate) fn locate<'a>(
    app: &Path,
    target: StyleTarget<'_>,
    property: &str,
    value: impl Into<StyleChange<&'a str>>,
    in_place: bool,
) -> Result<Edit, Refusal> {
    let timing = in_place
        .then(exact_session_host::edit_timing::start)
        .flatten();
    let edit = locate_in_with(app, target, property, value, &[], None, None)?;
    if timing.is_some() {
        exact_session_host::edit_timing::finish(
            timing,
            "locate source literal",
            serde_json::json!({"source_bytes":edit.after.len()}),
        );
    }
    Ok(edit)
}

/// Resolve one authored element in the same graph the compiler loads.
pub fn locate_in<'a>(
    app: &Path,
    test_id: &str,
    property: &str,
    value: impl Into<StyleChange<&'a str>>,
    overlays: &[(PathBuf, String)],
) -> Result<Edit, Refusal> {
    locate_in_with(app, test_id.into(), property, value, overlays, None, None)
}

/// Locate a style target in a host's private source directory, optionally using an overlaid
/// design text when compiling a candidate before editing.
pub fn locate_in_capture_with_design<'a>(
    app: &Path,
    host: &str,
    test_id: &str,
    property: &str,
    value: impl Into<StyleChange<&'a str>>,
    overlays: &[(PathBuf, String)],
    design: Option<(&Path, &str)>,
) -> Result<Edit, Refusal> {
    locate_in_with(
        app,
        test_id.into(),
        property,
        value,
        overlays,
        design,
        Some(host),
    )
}

/// Locate a style target in a host's private source directory.
pub fn locate_in_capture<'a>(
    app: &Path,
    host: &str,
    test_id: &str,
    property: &str,
    value: impl Into<StyleChange<&'a str>>,
    overlays: &[(PathBuf, String)],
) -> Result<Edit, Refusal> {
    locate_in_with(
        app,
        test_id.into(),
        property,
        value,
        overlays,
        None,
        Some(host),
    )
}

/// Resolve one authored element in the same graph the compiler loads, with an optional design overlay.
pub fn locate_in_with_design<'a>(
    app: &Path,
    test_id: &str,
    property: &str,
    value: impl Into<StyleChange<&'a str>>,
    overlays: &[(PathBuf, String)],
    design: Option<(&Path, &str)>,
) -> Result<Edit, Refusal> {
    locate_in_with(app, test_id.into(), property, value, overlays, design, None)
}

/// Replay a style edit at the declaration already admitted by the session, with an optional design overlay.
pub fn locate_at_with_design<'a>(
    app: &Path,
    place: &Place,
    test_id: &str,
    property: &str,
    value: impl Into<StyleChange<&'a str>>,
    overlays: &[(PathBuf, String)],
    design: Option<(&Path, &str)>,
) -> Result<Edit, Refusal> {
    let target = StyleTarget {
        test_id,
        place: Some(place),
        expect: None,
        revision: None,
        component: None,
        call: None,
    };
    locate_in_with(app, target, property, value, overlays, design, None)
}

/// Replay a style edit at the declaration already admitted by the session.
pub fn locate_at<'a>(
    app: &Path,
    place: &Place,
    test_id: &str,
    property: &str,
    value: impl Into<StyleChange<&'a str>>,
    overlays: &[(PathBuf, String)],
) -> Result<Edit, Refusal> {
    let target = StyleTarget {
        test_id,
        place: Some(place),
        expect: None,
        revision: None,
        component: None,
        call: None,
    };
    locate_in_with(app, target, property, value, overlays, None, None)
}

fn locate_in_with<'a>(
    app: &Path,
    selection: StyleTarget<'_>,
    property: &str,
    value: impl Into<StyleChange<&'a str>>,
    overlays: &[(PathBuf, String)],
    design: Option<(&Path, &str)>,
    host: Option<&str>,
) -> Result<Edit, Refusal> {
    let StyleTarget {
        test_id,
        place,
        expect,
        revision,
        component,
        call,
    } = selection;
    let value = value.into();
    let app = app
        .canonicalize()
        .map_err(|e| Refusal::Compile(format!("{}: {e}", app.display())))?;
    let entry = app.join("app.contract");
    let overlays = overlays
        .iter()
        .map(|(path, text)| {
            (
                path.canonicalize().unwrap_or_else(|_| path.clone()),
                text.clone(),
            )
        })
        .collect::<Vec<_>>();
    let compile_error = |error| compile_refusal(error, &app, host);
    let graph = Sources::read_contracts(&app, &overlays, |error| {
        compile_error(error).message().to_owned()
    })
    .map_err(Refusal::Compile)?;
    if let Some((place, revision)) = place.zip(revision) {
        if graph.file_revision(&place.file) != Some(revision) {
            return Err(Refusal::Compile(format!(
                "{} changed since the selection was read; reopen the page before editing.",
                place.file
            )));
        }
    }
    let mut files = SourceFiles::new();
    let mut targets = Targets::default();
    let mut selected = None;
    for (name, path, before) in graph.contracts() {
        let before = before.ok_or_else(|| Refusal::Compile(format!("{name} is not UTF-8")))?;
        let file =
            parse(before).map_err(|e| Refusal::Compile(format!("{name}: {}", e.message())))?;
        if let Some(place) = place {
            if place.file == name {
                selected = declaration_at(before, &file, place).map(|head| (path.to_owned(), head));
            }
        } else {
            targets.read(path, &file, test_id);
        }
        files.insert(path.to_owned(), (before, file));
    }
    let public_name = |path: &Path| {
        graph
            .name_at(path)
            .expect("an authored source has a public name")
    };
    let compile_before = || {
        let mut session = contract::CompileSession::new();
        for (path, (text, _)) in &files {
            session.set_contract_overlay(path.clone(), *text);
        }
        if let Some((path, text)) = design {
            session.set_design_overlay(Some((path.to_path_buf(), text.into())));
        }
        session.compile_path_mapped(&entry).map_err(compile_error)
    };
    let mut before_build = None;
    let calls = std::cell::OnceCell::new();
    let calls = || calls.get_or_init(|| Calls::new(&files, || {}));
    if component.is_none() && !targets.computed.is_empty() && targets.literal.len() <= 1 {
        before_build = Some(compile_before()?);
        let (plan, map) = before_build.as_ref().unwrap();
        let compiled = Compiled { plan, map };
        let excluded = IdExclusions::new(&compiled, &files, test_id);
        targets
            .computed
            .retain(|target| !compiled.excludes_id(&target.path, target.head, test_id, &excluded));
        compiled.component_targets(calls(), &files, test_id, &excluded, &mut targets);
        if targets.literal.len() <= 1 {
            if let Some(target) = targets
                .computed
                .iter()
                .find(|target| target.component.is_some())
            {
                let text = files[&target.path].0;
                let (argument, end) = target.argument.as_ref().map_or_else(
                    || ("the component's computed testId".to_owned(), target.head),
                    |(name, end)| (format!("computed component argument `{name}`"), *end),
                );
                let range = byte_range(text, target.head, end);
                return Err(Refusal::TargetAt(
                    format!("testId {test_id:?} could come from {argument}. Edit the argument in Contract or give this use a unique literal test id."),
                    exact_diag::Range::in_text(public_name(&target.path), text, range.start, range.end),
                ));
            }
        }
    }
    let explicit = place
        .is_none()
        .then(|| targets.only(test_id, |path| public_name(path).to_owned()))
        .transpose()?;
    if let Some(component) = component.or_else(|| explicit.as_ref()?.component) {
        if before_build.is_none() {
            before_build = Some(compile_before()?);
        }
        let (plan, map) = before_build.as_ref().expect("compiled target has a map");
        if let Some(call) = call {
            let same_caller = map
                .component_use(component.1)
                .is_some_and(|(path, (head, end))| {
                    graph.name_at(path) == Some(call.place.file.as_str())
                        && graph.file_revision(&call.place.file) == Some(call.revision.as_str())
                        && files.get(path).is_some_and(|(text, _)| {
                            byte_range(text, head, end)
                                == (call.place.start as usize..call.place.end as usize)
                        })
                });
            if !same_caller {
                return Err(Refusal::Target(
                    "The selected caller changed. Select the mounted node again.".into(),
                ));
            }
        }
        // Node numbers follow every file of the graph: a node added elsewhere renumbers
        // the held one onto a sibling with the same caller.
        let same_node = place.is_none_or(|place| {
            map.node(component.0).is_some_and(|(path, (head, end))| {
                graph.name_at(path) == Some(place.file.as_str())
                    && files.get(path).is_some_and(|(text, _)| {
                        byte_range(text, head, end) == (place.start as usize..place.end as usize)
                    })
            })
        });
        if !same_node {
            return Err(Refusal::Target(
                "The selected declaration changed. Select the mounted node again.".into(),
            ));
        }
        let compiled = Compiled { plan, map };
        if let Some((path, after, diff, at, cut)) = compiled.argument_edit(
            &graph,
            &files,
            calls(),
            component,
            property,
            value.clone(),
            expect,
        )? {
            let before = files[&path].0.to_owned();
            let argument_replacement =
                Some(after[cut.start..after.len() - (before.len() - cut.end)].into());
            return Ok(Edit {
                path,
                before,
                after,
                diff,
                at,
                cut,
                entry,
                overlays,
                argument_replacement,
                declaration: None,
                sources: graph,
            });
        }
        selected = map.node(component.0).and_then(|(path, (head, _))| {
            let (_, file) = files.get(path)?;
            element_at(file, head.line as usize, head.col as usize)
                .map(|local| (path.to_owned(), local))
        });
        if selected.is_none() {
            return Err(Refusal::Target(
                "The shared node has no authored declaration. Reopen the app before editing."
                    .into(),
            ));
        }
    }
    let (path, head) = if let Some(declaration) = selected {
        declaration
    } else if let Some(place) = place {
        return Err(Refusal::Target(format!(
            "The selected range {}:{}..{} has no authored element. Select the mounted node again.",
            place.file, place.start, place.end
        )));
    } else {
        let target = explicit
            .as_ref()
            .expect("an edit has an explicit or held target");
        (target.path.clone(), target.head)
    };
    if !path.starts_with(&app) {
        return Err(Refusal::Target(format!(
            "testId {test_id:?} is declared outside this app at {}:{head}. Edit it in its owning app.",
            public_name(&path)
        )));
    }
    let (_, file) = files.get(&path).expect("located source is in the graph");
    if before_build.is_none()
        && nodes(file).any(|node| {
            matches!(node, Node::Element { attrs, span, .. } if *span == head
            && attrs.iter().any(|attr| attr.written && attr.name == property))
        })
    {
        before_build = Some(compile_before()?);
    }
    let compiled = before_build
        .as_ref()
        .map(|(plan, map)| Compiled { plan, map });
    let (before, file) = files.remove(&path).expect("located source is in the graph");
    let file_name = public_name(&path);
    let end = file.names.extents.get(&head).copied().unwrap_or(head);
    let extent = byte_range(before, head, end);
    let (after, diff, at, cut) = apply_to(
        before,
        file,
        head,
        test_id,
        property,
        value,
        compiled.as_ref().map(|compiled| (compiled, path.as_path())),
        expect.map(|spelling| (file_name, spelling)),
    )?;
    let declaration = Some(Place {
        file: file_name.into(),
        start: extent.start as u32,
        end: extent.end as u32,
    });
    Ok(Edit {
        path,
        before: before.to_owned(),
        after,
        diff,
        at,
        cut,
        argument_replacement: None,
        declaration,
        entry,
        overlays,
        sources: graph,
    })
}

fn declaration_at(text: &str, file: &File, place: &Place) -> Option<Span> {
    let start = place.start as usize;
    let prefix = text.get(..start)?;
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let col = start - line_start(text, start) + 1;
    element_at(file, line, col)
}

fn element_at(file: &File, line: usize, col: usize) -> Option<Span> {
    nodes(file).find_map(|node| {
        let span = node.span();
        (matches!(node, Node::Element { .. })
            && span.line as usize == line
            && span.col as usize == col)
            .then_some(span)
    })
}

pub(crate) fn replay_at(
    text: &str,
    place: &Place,
    test_id: &str,
    property: &str,
    value: &StyleChange,
) -> Result<String, Refusal> {
    let file = parse(text)?;
    let head = declaration_at(text, &file, place).ok_or_else(|| {
        Refusal::Target(
            "The recorded declaration moved before replay. Reopen on the recorded source.".into(),
        )
    })?;
    apply_to(
        text,
        file,
        head,
        test_id,
        property,
        value.into(),
        None,
        None,
    )
    .map(|(after, _, _, _)| after)
}

impl Edit {
    pub(crate) fn relative<'a>(&self, path: &'a Path) -> Option<&'a Path> {
        path.strip_prefix(self.entry.parent().unwrap()).ok()
    }

    pub(crate) fn compile_range(
        &self,
        error: &contract::CompileError,
    ) -> Option<exact_diag::Range> {
        let file = error.file.as_deref()?;
        let name = self.sources.name_at(file)?;
        let text = if file == self.path {
            &self.after
        } else {
            self.sources.text(name)?
        };
        let span = error.span;
        if span.line == 0 || span.col == 0 || span.end_col == 0 {
            return None;
        }
        let [start, end] = crate::authored::Shift::range(text, span);
        Some(exact_diag::Range::in_text(
            name,
            text,
            start as usize,
            end as usize,
        ))
    }

    pub(crate) fn place(&self) -> crate::api::EditPlace {
        let file = self.relative(&self.path).expect("an edit stays in the app");
        crate::api::EditPlace {
            file: file.to_string_lossy().into_owned(),
            start: self.cut.start,
            end: self.cut.end,
            was: self.before[self.cut.clone()].into(),
        }
    }

    /// Require the entry file on hosts whose replay stores a single source preimage.
    pub fn entry_only(&self) -> Result<(), Refusal> {
        if self.path == self.entry {
            Ok(())
        } else {
            Err(Refusal::Target(format!(
                "The source target is stale. The declaration is in {}. This host replays edits to app.contract. Edit the named file in Contract and reopen.",
                self.relative(&self.path).expect("an edit stays in the app").display()
            )))
        }
    }
}

fn compile<T>(
    edit: &Edit,
    mapped: bool,
    compiler: impl FnOnce(&Path, Vec<(PathBuf, String)>) -> Result<T, contract::CompileError>,
) -> Result<T, contract::CompileError> {
    let timing = exact_session_host::edit_timing::start();
    let mut texts = edit.overlays.clone();
    texts.retain(|(path, _)| *path != edit.path);
    texts.push((edit.path.clone(), edit.after.clone()));
    let compiled = compiler(&edit.entry, texts);
    if timing.is_some() {
        exact_session_host::edit_timing::finish(
            timing,
            if mapped {
                "compile source"
            } else {
                "compile edit preflight"
            },
            serde_json::json!({"accepted":compiled.is_ok(),"source_bytes":edit.after.len()}),
        );
    }
    compiled
}

/// Compile the candidate at the app's original entry, with the selected file overlaid
/// and an optional staged `.forma` design overlay.
pub fn mapped_with_design(
    edit: &Edit,
    design: Option<(&Path, &str)>,
) -> Result<exact_session_host::CompiledStyle, contract::CompileError> {
    compile(edit, true, |entry, texts| {
        let mut session = contract::CompileSession::new();
        session.set_contract_overlays(texts);
        if let Some((path, text)) = design {
            session.set_design_overlay(Some((path.to_path_buf(), text.into())));
        }
        mapped_source_in(&mut session, entry, edit.path.clone())
    })
}

/// Compile the candidate at the app's original entry, with the selected file overlaid.
pub fn mapped(edit: &Edit) -> Result<exact_session_host::CompiledStyle, contract::CompileError> {
    mapped_with_design(edit, None)
}

/// Compile mapped source against held `.contract` overlays and an optional `.forma` design overlay.
pub fn mapped_source_with_design(
    entry: &Path,
    path: PathBuf,
    texts: Vec<(PathBuf, String)>,
    design: Option<(&Path, &str)>,
) -> Result<exact_session_host::CompiledStyle, contract::CompileError> {
    let mut session = contract::CompileSession::new();
    session.set_contract_overlays(texts);
    if let Some((design_path, design_text)) = design {
        session.set_design_overlay(Some((design_path.to_path_buf(), design_text.into())));
    }
    mapped_source_in(&mut session, entry, path)
}

/// Compile mapped source against the publication's held source overlays.
pub fn mapped_source(
    entry: &Path,
    path: PathBuf,
    texts: Vec<(PathBuf, String)>,
) -> Result<exact_session_host::CompiledStyle, contract::CompileError> {
    mapped_source_with_design(entry, path, texts, None)
}

/// Compile mapped source inside an explicit [`contract::CompileSession`] (which may hold a
/// staged design overlay in addition to `.contract` overlays).
pub fn mapped_source_in(
    session: &mut contract::CompileSession,
    entry: &Path,
    path: PathBuf,
) -> Result<exact_session_host::CompiledStyle, contract::CompileError> {
    let plan = session
        .compile_path_mapped_with_omissions(entry, true)
        .map_err(|errors| {
            errors
                .into_iter()
                .next()
                .expect("compiler refused with a diagnostic")
        })?;
    Ok(exact_session_host::CompiledStyle::new(path, plan))
}

/// The authored value addressed by a token edit in the restored design.
pub fn restored_token_value(design: &str, name: &str) -> Option<String> {
    let names = exact_forma::EditNames::parse(design, &contract_lower::forma_vocab()).ok()?;
    let declaration = names.resolve(name).ok()?;
    let parsed = exact_forma::parse(design).ok()?;
    if declaration.is_dial() {
        parsed
            .dials
            .into_iter()
            .find(|dial| dial.name == declaration.name)
            .map(|dial| dial.value.value)
    } else {
        parsed
            .tokens
            .into_iter()
            .find(|token| token.name == declaration.name)
            .map(|token| token.value.value)
    }
}

/// Keep the compiler's repair. Only an unreadable input in a private copy
/// gets the carrier's recovery instruction.
pub fn compile_refusal(error: contract::CompileError, app: &Path, host: Option<&str>) -> Refusal {
    let message = &error.message;
    let input = match error.id.as_str() {
        "contract-use-unreadable" | "contract-unreadable" => {
            // An import has its range at the `use`; the read diagnostic names the target.
            let (prefix, reason) = message.rsplit_once(": ").unwrap_or(("", message));
            let target = error
                .related
                .iter()
                .find_map(|related| related.file.as_deref());
            let path = prefix
                .rsplit_once(": /")
                .map_or(prefix, |(_, path)| &prefix[prefix.len() - path.len() - 1..]);
            let path = Path::new(path);
            if let Some(target) = target {
                Some((target, reason))
            } else if path.is_absolute() {
                Some((path, reason))
            } else {
                error.file.as_deref().map(|path| (path, message.as_str()))
            }
        }
        "forma-unreadable" => error.file.as_deref().map(|path| {
            let reason = message
                .rsplit_once("`: ")
                .map_or("cannot read the design", |(_, why)| why);
            (path, reason)
        }),
        "lower-font-unreadable" => message.split_once('`').and_then(|(_, quoted)| {
            let (path, reason) = quoted.split_once('`')?;
            Some((
                Path::new(path),
                reason
                    .trim_start()
                    .strip_prefix("is unreadable: ")
                    .unwrap_or("cannot read the font"),
            ))
        }),
        _ => None,
    };
    if let Some((path, reason)) = input {
        return input_refusal(app, host, path, reason);
    }
    // Value and type ids also cover companion rules and compiler-supplied
    // repairs. The diagnostic has no structured property or repair field.
    Refusal::Compile(format!("the edited app does not compile: {message}"))
}

/// Name the input whose actual read failed, including reads needed to prepare an edit.
pub fn input_refusal(app: &Path, host: Option<&str>, path: &Path, reason: &str) -> Refusal {
    let root = app.canonicalize().unwrap_or_else(|_| app.to_owned());
    let relative = if path.is_absolute() {
        path.strip_prefix(app)
            .or_else(|_| path.strip_prefix(&root))
            .ok()
    } else {
        Some(path)
    };
    if let (Some(host), Some(relative)) = (host, relative) {
        let relative = if relative.as_os_str().is_empty() {
            Path::new(".")
        } else {
            relative
        };
        return Refusal::Compile(format!(
            "captured compiler input {}: {reason}; restore it or close and reopen the {host} host",
            relative.display()
        ));
    }
    let outside;
    let relative = match relative {
        Some(relative) => relative,
        None => {
            let shared = root
                .components()
                .zip(path.components())
                .take_while(|(from, to)| from == to)
                .count();
            outside = root
                .components()
                .skip(shared)
                .map(|_| "..")
                .collect::<PathBuf>()
                .join(path.components().skip(shared).collect::<PathBuf>());
            &outside
        }
    };
    Refusal::Compile(format!(
        "the edited app does not compile: {}: {reason}. Restore the named source file or make it readable.",
        relative.display()
    ))
}

#[path = "edit_stage.rs"]
mod stage_file;
pub(crate) use stage_file::{stage, stage_text_for, Staged, WriteError};

/// Publish the checked bytes atomically. One writer can stage beside a source at a time.
pub(crate) fn commit(edit: &Edit) -> Result<(), String> {
    stage(edit)?.commit().map_err(Into::into)
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
