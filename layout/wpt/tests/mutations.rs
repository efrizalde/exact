//! Bounded parser for declarative style changes and literal size edits.
//! Unrecognized statements and DOM calls fail closed.

use crate::{
    css::{Rule, Selectors},
    document::{js_space, skip_comments, Child, Document},
};
use regex::Regex;
use std::{collections::BTreeMap, sync::LazyLock};

mod grid;
pub(crate) use grid::resize::grid_load;

const MAX_ACTIONS: usize = 256;

/// Exact SHA-256 of pinned `css/css-grid/alignment/support/style-change.js`.
pub const STYLE_CHANGE_HELPER_SUFFIX: &str = "support/style-change.js";

/// A single bounded action in a WPT script sequence.
pub enum ScriptAction {
    /// Set inline CSS property `prop` (kebab-case) to `value` on element `target`.
    SetStyle {
        target: ElementRef,
        prop: String,
        value: String,
    },
    /// A class replacement whose sole cascade change is the grid's width.
    WidthClass {
        index: usize,
        class: String,
        width: String,
    },
    /// Set a `data-*` expectation attribute on element `target`.
    SetDataAttr {
        target: ElementRef,
        attr: String,
        value: String,
    },
    /// Set a physical size expectation from the window and an optional CSSOM width difference.
    SetViewportSize {
        target: ElementRef,
        axis: usize,
        deduction: Option<(String, u8)>,
    },
    /// Force a synchronous layout flush (e.g. `document.body.offsetTop;`), which
    /// commits the pending transaction and runs a real incremental relayout step.
    ForceLayout,
    /// `checkLayout(selector, done)` call.
    Check { selectors: Selectors, done: bool },
    /// A selector whose matches are known by element identity after a rename
    /// or a phase change in the style-change helper.
    CheckTargets { targets: Vec<ElementRef> },
}

/// A statically resolved reference to a DOM element inside a script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ElementRef {
    Body,
    Id(String),
    FirstClass(String),
    Index(usize),
}

impl ElementRef {
    pub fn resolve(&self, doc: &Document<'_>) -> Option<usize> {
        match self {
            Self::Index(i) => Some(*i),
            Self::FirstClass(class) => doc.elements.iter().position(|el| {
                el.attrs
                    .get("class")
                    .is_some_and(|names| names.split(crate::css::space).any(|name| name == class))
            }),
            Self::Body => doc.elements.iter().position(|el| el.name == "body"),
            Self::Id(id) => doc
                .elements
                .iter()
                .position(|el| el.attrs.get("id") == Some(id)),
        }
    }
}

pub enum GridChecks {
    SizesAndOffsets,
    Edges,
}

/// Recheck these measurements after each edit before leaving sibling text unmeasured.
pub struct GridResize {
    pub grid: usize,
    pub checks: GridChecks,
}

/// Actions in execution order, including any expanded size loop.
pub struct ParsedScript {
    pub actions: Vec<ScriptAction>,
    pub has_done_call: bool,
    pub guard: Option<String>,
    pub grid_resize: Option<GridResize>,
}

const LINE_END: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];

/// Convert a camelCase CSSOM `.style` property name to kebab-case CSS property name.
pub fn camel_to_kebab(name: &str) -> Option<String> {
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let mut out = String::with_capacity(name.len() + 4);
    for ch in name.chars() {
        if ch.is_ascii_uppercase() {
            out.push('-');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

/// Parse a JS string literal (`'...'` or `"..."`) with no escape sequences or line ends.
fn parse_string_lit(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start_matches(js_space);
    let quote = s.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let rest = &s[1..];
    let end = rest.find(quote)?;
    let inner = &rest[..end];
    if inner.contains('\\') || inner.contains(LINE_END) {
        return None;
    }
    Some((inner, &rest[end + 1..]))
}

/// Parse a string or integer/decimal number literal as a string value.
fn parse_scalar_lit(s: &str) -> Option<(String, &str)> {
    let s = s.trim_start_matches(js_space);
    if let Some((inner, rest)) = parse_string_lit(s) {
        return Some((inner.to_owned(), rest));
    }
    let end = s
        .bytes()
        .take_while(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.'))
        .count();
    if end == 0 {
        return None;
    }
    let num = &s[..end];
    num.parse::<f64>().ok()?;
    Some((num.to_owned(), &s[end..]))
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

fn binding_name(name: &str) -> bool {
    const RESERVED: &str = "arguments await break case catch class const continue debugger \
        default delete do else enum eval export extends false finally for function if import \
        implements in instanceof interface let new null package private protected public \
        return static super switch this throw true try typeof var void while with yield \
        document window checkLayout done setup __proto__";
    is_ident(name) && !RESERVED.split_ascii_whitespace().any(|word| word == name)
}

// Classic scripts can replace globals used by the checker and observer.
// The harness also calls named window callbacks. Loop bindings stay local.
fn global_function_name(name: &str) -> bool {
    const GLOBALS: &str = "event location top undefined Infinity NaN self parent \
        Array Math Number Set assert_equals assert_true getComputedStyle isNaN test \
        AbortController Date DOMException Error Event Function JSON Map MessageChannel \
        Node Object Promise RegExp String addEventListener clearTimeout console \
        dispatchEvent fetch isFinite navigator opener setTimeout \
        Reflect Element Boolean innerWidth innerHeight wptResult \
        add_start_callback add_test_state_callback add_result_callback add_completion_callback \
        start_callback test_state_callback result_callback completion_callback";
    binding_name(name) && !GLOBALS.split_ascii_whitespace().any(|word| word == name)
}

// Read a single immutable width difference before the expectation assignment.
// Requiring adjacent statements keeps both reads on the same layout.
fn viewport_expectation(source: &str) -> Option<(ScriptAction, &str)> {
    fn binding(s: &str) -> Option<(&str, &str, &str)> {
        let (lhs, rest) = s.split_once('=')?;
        let (kind, name) = lhs.split_once(js_space)?;
        let name = name.trim_matches(js_space);
        if !matches!(kind, "let" | "const")
            || !is_ident(name)
            || matches!(name, "window" | "document" | "checkLayout")
        {
            return None;
        }
        Some((kind, name, rest.trim_start_matches(js_space)))
    }

    let (kind, name, value) = binding(source)?;
    let (alias, lookup, measurement) = if value.starts_with("document.getElementById") {
        (name, value, None)
    } else {
        let (read, rest) = value.split_once(';')?;
        let (offset, client) = read.split_once('-')?;
        let id = offset.trim_matches(js_space).strip_suffix(".offsetWidth")?;
        let other = client.trim_matches(js_space).strip_suffix(".clientWidth")?;
        let (_, alias, lookup) = binding(rest.trim_start_matches(js_space))?;
        if kind != "const"
            || !is_ident(id)
            || matches!(id, "window" | "document" | "checkLayout")
            || other != id
            || id == name
            || id == alias
            || name == alias
        {
            return None;
        }
        (alias, lookup, Some((name, id)))
    };
    if !lookup.starts_with("document.getElementById") {
        return None;
    }
    let (target, rest) = parse_target_expr(lookup, &BTreeMap::new())?;
    let rest = rest.trim_start_matches(js_space).strip_prefix(';')?;
    let rest = rest
        .trim_start_matches(js_space)
        .strip_prefix(alias)?
        .strip_prefix(".setAttribute(")?;
    let (attr, rest) = parse_string_lit(rest)?;
    let expr = rest
        .trim_start_matches(js_space)
        .strip_prefix(',')?
        .trim_start_matches(js_space);
    let (axis, rest) = match attr {
        "data-expected-width" => (0, expr.strip_prefix("window.innerWidth")?),
        "data-expected-height" => (1, expr.strip_prefix("window.innerHeight")?),
        _ => return None,
    };
    let (term, tail) = rest.split_once(')')?;
    let term = term.trim_matches(js_space);
    let deduction = match measurement {
        None if term.is_empty() => None,
        Some((variable, id)) => {
            let term = term.strip_prefix('-')?.trim_start_matches(js_space);
            let factor = match term
                .split_once('*')
                .map(|(n, v)| (n.trim_end_matches(js_space), v.trim_start_matches(js_space)))
            {
                Some(("2", v)) if v == variable => 2,
                None if term == variable => 1,
                _ => return None,
            };
            Some((id.to_owned(), factor))
        }
        _ => return None,
    };
    let tail = tail.trim_start_matches(js_space).strip_prefix(';')?;
    Some((
        ScriptAction::SetViewportSize {
            target,
            axis,
            deduction,
        },
        tail,
    ))
}

/// Parse a target expression: `document.body`, `document.getElementById('x')`, or a known var/id.
fn parse_target_expr<'a>(
    s: &'a str,
    vars: &BTreeMap<String, ElementRef>,
) -> Option<(ElementRef, &'a str)> {
    let s = s.trim_start_matches(js_space);
    if let Some(rest) = s.strip_prefix("document.body") {
        if rest.is_empty() || !rest.chars().next().unwrap().is_ascii_alphanumeric() {
            return Some((ElementRef::Body, rest));
        }
    }
    if let Some(rest) = s.strip_prefix("document.getElementById") {
        let rest = rest.trim_start_matches(js_space).strip_prefix('(')?;
        let (id, rest) = parse_string_lit(rest)?;
        let rest = rest.trim_start_matches(js_space).strip_prefix(')')?;
        if !id.is_empty() {
            return Some((ElementRef::Id(id.to_owned()), rest));
        }
    }
    let end = s
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$')
        .count();
    if end > 0 {
        let ident = &s[..end];
        if !matches!(
            ident,
            "document" | "window" | "var" | "let" | "const" | "function" | "return"
        ) {
            let target = vars
                .get(ident)
                .cloned()
                .unwrap_or_else(|| ElementRef::Id(ident.to_owned()));
            return Some((target, &s[end..]));
        }
    }
    None
}

type MultiObj = Vec<(String, Vec<(String, String)>)>;

/// Parse an object literal `{ item1: { "data-offset-y": 30 }, ... }` into a vector of `(id, [(attr, val)])`.
fn parse_multi_object(s: &str) -> Option<(MultiObj, &str)> {
    let mut rest = skip_comments(s).ok()?.strip_prefix('{')?;
    let mut out = Vec::new();
    loop {
        rest = skip_comments(rest).ok()?;
        if let Some(tail) = rest.strip_prefix('}') {
            return Some((out, tail));
        }
        let (id, tail) = if let Some((lit, tail)) = parse_string_lit(rest) {
            (lit.to_owned(), tail)
        } else {
            let end = rest
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$')
                .count();
            if end == 0 {
                return None;
            }
            (rest[..end].to_owned(), &rest[end..])
        };
        rest = skip_comments(tail).ok()?.strip_prefix(':')?;
        rest = skip_comments(rest).ok()?.strip_prefix('{')?;
        let mut attrs = Vec::new();
        loop {
            rest = skip_comments(rest).ok()?;
            if let Some(tail) = rest.strip_prefix('}') {
                rest = tail;
                break;
            }
            let (attr, tail) = parse_string_lit(rest)?;
            if !attr.starts_with("data-") {
                return None;
            }
            rest = skip_comments(tail).ok()?.strip_prefix(':')?;
            let (val, tail) = parse_scalar_lit(rest)?;
            attrs.push((attr.to_owned(), val));
            rest = skip_comments(tail).ok()?;
            if let Some(tail) = rest.strip_prefix(',') {
                rest = tail;
            } else if let Some(tail) = rest.strip_prefix('}') {
                rest = tail;
                break;
            } else {
                return None;
            }
        }
        out.push((id, attrs));
        rest = skip_comments(rest).ok()?;
        if let Some(tail) = rest.strip_prefix(',') {
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix('}') {
            return Some((out, tail));
        } else {
            return None;
        }
    }
}

struct Input<'a>(&'a str);

impl<'a> Input<'a> {
    fn eat(&mut self, token: &str) -> bool {
        let Ok(rest) = skip_comments(self.0) else {
            return false;
        };
        let Some(tail) = rest.strip_prefix(token) else {
            return false;
        };
        self.0 = tail;
        true
    }

    fn expect(&mut self, token: &str) -> Option<()> {
        self.eat(token).then_some(())
    }

    fn word(&mut self) -> Option<&'a str> {
        let rest = skip_comments(self.0).ok()?;
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '$')
            .unwrap_or(rest.len());
        self.0 = &rest[end..];
        is_ident(&rest[..end]).then_some(&rest[..end])
    }
}

pub struct LoadHandler {
    name: String,
    pub waits_fonts: bool,
    calls_done: bool,
}

pub fn parse_script(
    source: &str,
    entry: Option<&LoadHandler>,
    allow_style_change: bool,
    doc: &Document<'_>,
) -> Result<ParsedScript, String> {
    if let Some(handler) = entry.filter(|handler| !handler.calls_done) {
        let name = &handler.name;
        if let Some(body) = extract_named_function(source, name)? {
            return parse_mutation_body(body, allow_style_change, doc).or_else(|error| {
                if allow_style_change {
                    return Err(error);
                }
                if handler.waits_fonts {
                    return grid::track_pairs(source, name, doc).ok_or(error);
                }
                if !source.trim_start().starts_with("function") {
                    return Err(error);
                }
                box_sizing_recheck(body, doc)
                    .or_else(|| grid::resize::track_edits(body, doc))
                    .ok_or(error)
            });
        }
    } else if entry.is_none() && Input(source).word() != Some("function") {
        return parse_mutation_body(source, allow_style_change, doc);
    }
    if allow_style_change || !grid::stable_targets(doc) {
        return Err("script".into());
    }
    grid::parse(source, entry, doc).ok_or_else(|| "script".into())
}

/// Extract a single parameterless named function definition `function name() { body }`
/// from `source` if present (used when `<body onload="name()">` or `document.fonts.ready.then(() => { name(); })`).
fn extract_named_function<'a>(source: &'a str, fn_name: &str) -> Result<Option<&'a str>, String> {
    let mut rest = skip_comments(source)?;
    for directive in [r#""use strict";"#, "'use strict';"] {
        if let Some(tail) = rest.strip_prefix(directive) {
            rest = skip_comments(tail)?;
            break;
        }
    }
    // Optional leading `setup({ explicit_done: true });`
    if let Some(tail) = rest.strip_prefix("setup") {
        let after = tail.trim_start_matches(js_space);
        if let Some(after) = after.strip_prefix('(') {
            let end = after.find(')').ok_or("script")?;
            rest = skip_comments(
                after[end + 1..]
                    .trim_start_matches(js_space)
                    .strip_prefix(';')
                    .unwrap_or(&after[end + 1..]),
            )?;
        }
    }
    let Some(tail) = rest.strip_prefix("function") else {
        return Ok(None);
    };
    if !tail.starts_with(js_space) {
        return Ok(None);
    }
    let tail = tail.trim_start_matches(js_space);
    let Some(tail) = tail.strip_prefix(fn_name) else {
        return Ok(None);
    };
    let Some(tail) = tail.trim_start_matches(js_space).strip_prefix('(') else {
        return Ok(None);
    };
    let tail = tail
        .trim_start_matches(js_space)
        .strip_prefix(')')
        .ok_or("script")?;
    let tail = tail.trim_start_matches(js_space);
    let body = tail.strip_prefix('{').ok_or("script")?;
    // Match balanced braces up to the closing `}` of the function.
    let mut depth = 1usize;
    let mut in_quote: Option<char> = None;
    let mut end_pos = None;
    let mut chars = body.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if let Some(q) = in_quote {
            if ch == '\\' {
                chars.next();
            } else if ch == q {
                in_quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => in_quote = Some(ch),
            '/' if chars.peek().is_some_and(|&(_, next)| next == '/') => {
                while let Some((_, c)) = chars.next() {
                    if LINE_END.contains(&c) {
                        break;
                    }
                }
            }
            '/' if chars.peek().is_some_and(|&(_, next)| next == '*') => {
                chars.next();
                while let Some((_, c)) = chars.next() {
                    if c == '*' && chars.peek().is_some_and(|&(_, next)| next == '/') {
                        chars.next();
                        break;
                    }
                }
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end_pos = Some(idx);
                    break;
                }
            }
            _ => (),
        }
    }
    let end = end_pos.ok_or("script")?;
    let trailing = skip_comments(&body[end + 1..])?;
    if !trailing.is_empty() && trailing != ";" {
        return Err("script".into());
    }
    Ok(Some(&body[..end]))
}

// Both mutation forms require a single literal class. Only a named
// box-sizing handler may use a mutable loop binding.
fn class_loop<'a>(
    source: &'a str,
    doc: &Document<'_>,
    box_sizing: bool,
) -> Option<(&'a str, &'a str, &'a str)> {
    static HEADER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?-u:for\s*\(\s*(let|const)\s+([a-zA-Z_$][a-zA-Z0-9_$]*)\s+of\s+document\.querySelectorAll\s*\()").unwrap()
    });
    let header = HEADER.captures(source)?;
    if !box_sizing && &header[1] != "const" {
        return None;
    }
    let binding = header.get(2)?.as_str();
    if !binding_name(binding) {
        return None;
    }
    let (selector, tail) = parse_string_lit(&source[header[0].len()..])?;
    let class = selector.strip_prefix('.')?;
    if !class
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || (box_sizing && class.starts_with(crate::reading::BEFORE_CLASS))
        || doc.rules.iter().any(Rule::reads_style)
    {
        return None;
    }
    Some((binding, selector, tail))
}

/// An inert marker on a div, read only by a literal attribute-presence test.
pub fn guard_name(name: &str) -> bool {
    name.contains('-')
        && !name.starts_with("aria-")
        && !name.starts_with("on")
        && !name.starts_with("data-")
        && name
            .split('-')
            .all(|word| !word.is_empty() && word.bytes().all(|c| c.is_ascii_lowercase()))
}

fn guarded_assignment<'a>(body: &'a str, binding: &str) -> Option<(Option<&'a str>, &'a str)> {
    let body = skip_comments(body).ok()?;
    let Some(rest) = body
        .strip_prefix("if")
        .and_then(|s| s.trim_start_matches(js_space).strip_prefix('('))
    else {
        return Some((None, body));
    };
    let args = rest
        .trim_start_matches(js_space)
        .strip_prefix('!')?
        .trim_start_matches(js_space)
        .strip_prefix(binding)?
        .strip_prefix(".hasAttribute(")?;
    let (name, rest) = parse_string_lit(args)?;
    let assignment = rest
        .trim_start_matches(js_space)
        .strip_prefix(')')?
        .trim_start_matches(js_space)
        .strip_prefix(')')?
        .trim_start_matches(js_space)
        .strip_prefix('{')?;
    guard_name(name).then_some((Some(name), skip_comments(assignment).ok()?))
}

// The pinned harness finishes loading on a later task. Both synchronous
// checks in a load handler register their tests before that task runs.
fn box_sizing_recheck(source: &str, doc: &Document<'_>) -> Option<ParsedScript> {
    fn check(source: &str) -> Option<(&str, &str)> {
        let args = skip_comments(source).ok()?.strip_prefix("checkLayout(")?;
        let (selector, rest) = parse_string_lit(args)?;
        Some((
            selector,
            rest.trim_start_matches(js_space).strip_prefix(");")?,
        ))
    }
    if !doc.stable_when_logging() {
        return None;
    }
    let (selector, rest) = check(source)?;
    let (binding, query, rest) = class_loop(skip_comments(rest).ok()?, doc, true)?;
    let body = rest
        .trim_start_matches(js_space)
        .strip_prefix("))")?
        .trim_start_matches(js_space)
        .strip_prefix('{')?;
    let (guard, body) = guarded_assignment(body, binding)?;
    let assignment = body
        .strip_prefix(binding)?
        .strip_prefix(".style.boxSizing")?
        .trim_start_matches(js_space)
        .strip_prefix('=')?;
    let (value, rest) = parse_string_lit(assignment)?;
    let end = rest.trim_start_matches(js_space).strip_prefix(';')?;
    let end = if guard.is_some() {
        skip_comments(end).ok()?.strip_prefix('}')?
    } else {
        end
    };
    let (again, tail) = check(skip_comments(end).ok()?.strip_prefix('}')?)?;
    if !skip_comments(tail).ok()?.is_empty() || !matches!(value, "border-box" | "content-box") {
        return None;
    }
    let selectors = Selectors::recheck(selector, query, None)?;
    let repeat = Selectors::recheck(again, query, guard)?;
    let mut targets = doc.select_indices(&Selectors::parse(query).ok()?);
    if targets.is_empty()
        || targets.len() + 2 > MAX_ACTIONS
        || targets != doc.select_indices(&selectors)
    {
        return None;
    }
    if let Some(name) = guard {
        if doc
            .elements
            .iter()
            .enumerate()
            .any(|(i, node)| node.attrs.contains_key(name) && targets.binary_search(&i).is_err())
        {
            return None;
        }
        targets.retain(|&i| !doc.elements[i].attrs.contains_key(name));
    }
    if targets.is_empty() || targets != doc.select_indices(&repeat) {
        return None;
    }
    let mut actions = vec![ScriptAction::Check {
        selectors,
        done: true,
    }];
    actions.extend(targets.into_iter().map(|index| ScriptAction::SetStyle {
        target: ElementRef::Index(index),
        prop: "box-sizing".into(),
        value: value.into(),
    }));
    actions.push(ScriptAction::Check {
        selectors: repeat,
        done: true,
    });
    Some(ParsedScript {
        actions,
        has_done_call: false,
        guard: guard.map(str::to_owned),
        grid_resize: None,
    })
}

enum SizeStep<'a> {
    Read,
    Write {
        first_child: bool,
        prop: &'a str,
        value: &'a str,
    },
}

impl<'a> SizeStep<'a> {
    fn parse(statement: &'a str) -> Option<Self> {
        let statement = statement.trim_end_matches(js_space);
        if matches!(statement, "offsetWidth" | "offsetHeight") {
            return Some(Self::Read);
        }
        let child = statement.strip_prefix("firstElementChild.");
        let write = child.unwrap_or(statement).strip_prefix("style.")?;
        let (prop, rhs) = write.split_once('=')?;
        let prop = prop.trim_end_matches(js_space);
        let (value, end) = parse_string_lit(rhs)?;
        if !end.is_empty() || !matches!(prop, "width" | "height") {
            return None;
        }
        if value != "max-content" {
            let n = value.strip_suffix("px")?;
            if n.len() > 10 || !n.bytes().all(|b| b.is_ascii_digit()) || n.parse::<u32>().is_err() {
                return None;
            }
        }
        Some(Self::Write {
            first_child: child.is_some(),
            prop,
            value,
        })
    }

    fn action(&self, doc: &Document<'_>, index: usize) -> Option<ScriptAction> {
        let Self::Write {
            first_child,
            prop,
            value,
        } = *self
        else {
            return Some(ScriptAction::ForceLayout);
        };
        let target = if first_child {
            doc.elements[index]
                .children
                .iter()
                .find_map(|node| match node {
                    Child::Element(id) => Some(*id),
                    Child::Text(_) => None,
                })?
        } else {
            index
        };
        // Appending an ordinary override cannot replace an inline !important.
        if doc.elements[target]
            .attrs
            .get("style")
            .is_some_and(|s| s.contains('!'))
        {
            return None;
        }
        Some(ScriptAction::SetStyle {
            target: ElementRef::Index(target),
            prop: prop.into(),
            value: value.into(),
        })
    }
}

/// A class query has a static result. Size writes cannot change its membership,
/// so we can expand in document order without executing a script.
fn size_loop<'a>(
    source: &'a str,
    doc: &Document<'_>,
    actions: &mut Vec<ScriptAction>,
) -> Option<(&'a str, &'a str)> {
    let (binding, selector, tail) = class_loop(source, doc, false)?;
    let indices = doc.select_indices(&Selectors::parse(selector).ok()?);
    if indices.is_empty() {
        return None;
    }
    let tail = tail.trim_start_matches(js_space).strip_prefix(')')?;
    let tail = tail.trim_start_matches(js_space).strip_prefix(')')?;
    let mut body = skip_comments(tail).ok()?;
    let braced = body.starts_with('{');
    if braced {
        body = skip_comments(&body[1..]).ok()?;
    }
    // Reserve a slot for the final check before expanding any steps.
    let limit = MAX_ACTIONS.checked_sub(actions.len() + 1)? / indices.len();
    let mut steps = Vec::new();
    loop {
        if steps.len() >= limit {
            return None;
        }
        let (statement, rest) = body
            .strip_prefix(binding)?
            .strip_prefix('.')?
            .split_once(';')?;
        steps.push(SizeStep::parse(statement)?);
        body = skip_comments(rest).ok()?;
        if !braced {
            break;
        }
        if let Some(rest) = body.strip_prefix('}') {
            body = skip_comments(rest).ok()?;
            break;
        }
    }
    for index in indices {
        for step in &steps {
            actions.push(step.action(doc, index)?);
        }
    }
    Some((selector, body))
}

/// Parse a bounded sequence of style mutations, forced layouts and checks.
fn parse_mutation_body(
    source: &str,
    allow_style_change: bool,
    doc: &Document<'_>,
) -> Result<ParsedScript, String> {
    let source = skip_comments(source)?;
    let mut body = source;
    if let Some((assignment, tail)) = viewport_expectation(body) {
        let selectors = crate::document::final_check(tail)?;
        // The converter matches checker and stylesheet selectors against the original DOM.
        // In the browser, setAttribute can change either set of matches.
        if selectors.reads_attributes()
            || doc.rules.iter().any(Rule::reads_attributes)
            || !doc.stable_when_logging()
        {
            return Err("script".into());
        }
        return Ok(ParsedScript {
            actions: vec![
                assignment,
                ScriptAction::Check {
                    selectors,
                    done: true,
                },
            ],
            has_done_call: false,
            guard: None,
            grid_resize: None,
        });
    }
    let mut vars: BTreeMap<String, ElementRef> = BTreeMap::new();
    let mut obj_vars: BTreeMap<String, MultiObj> = BTreeMap::new();
    let mut actions = Vec::new();
    let mut has_done_call = false;

    while !body.is_empty() {
        if actions.len() >= MAX_ACTIONS {
            return Err("script".into());
        }
        // `var/let/const x = ...;`
        let decl_rest = body
            .strip_prefix("var")
            .or_else(|| body.strip_prefix("let"))
            .or_else(|| body.strip_prefix("const"))
            .filter(|r| r.starts_with(js_space));
        if let Some(after_kw) = decl_rest {
            let after_kw = after_kw.trim_start_matches(js_space);
            let id_len = after_kw
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$')
                .count();
            if id_len == 0 {
                return Err("script".into());
            }
            let var_name = &after_kw[..id_len];
            let after_eq = after_kw[id_len..]
                .trim_start_matches(js_space)
                .strip_prefix('=')
                .ok_or("script")?;
            let after_eq = skip_comments(after_eq)?;
            if after_eq.starts_with('{') && allow_style_change {
                let (obj, tail) = parse_multi_object(after_eq).ok_or("script")?;
                obj_vars.insert(var_name.to_owned(), obj);
                let tail = skip_comments(tail)?;
                body = skip_comments(tail.strip_prefix(';').unwrap_or(tail))?;
                continue;
            }
            let (target, tail) = parse_target_expr(after_eq, &vars).ok_or("script")?;
            vars.insert(var_name.to_owned(), target);
            let tail = skip_comments(tail)?;
            body = skip_comments(tail.strip_prefix(';').unwrap_or(tail))?;
            continue;
        }

        // `done();`
        if let Some(tail) = body.strip_prefix("done") {
            let tail = tail.trim_start_matches(js_space);
            if let Some(tail) = tail
                .strip_prefix('(')
                .and_then(|s| s.trim_start_matches(js_space).strip_prefix(')'))
            {
                has_done_call = true;
                let tail = skip_comments(tail)?;
                body = skip_comments(tail.strip_prefix(';').unwrap_or(tail))?;
                continue;
            }
        }

        let mut loop_class = None;
        if body.starts_with("for") && body[3..].starts_with(['(', ' ', '\n', '\t', '\r']) {
            let prefix = skip_comments(source.strip_suffix(body).ok_or("script")?)?;
            if !matches!(
                prefix,
                "" | "document.body.offsetHeight;" | "document.body.offsetWidth;"
            ) {
                return Err("script".into());
            }
            let (class, rest) = size_loop(body, doc, &mut actions).ok_or("script")?;
            loop_class = Some(class);
            body = rest;
        }

        // `[window.]checkLayout('sel'[, true|false]);`
        let check_tail = body
            .strip_prefix("window.")
            .unwrap_or(body)
            .strip_prefix("checkLayout")
            .filter(|r| {
                let t = r.trim_start_matches(js_space);
                t.starts_with('(')
            });
        if let Some(tail) = check_tail {
            let tail = tail.trim_start_matches(js_space).strip_prefix('(').unwrap();
            let (selector, tail) = parse_string_lit(tail).ok_or("script")?;
            let tail = tail.trim_start_matches(js_space);
            let (done, tail) = if let Some(after_comma) = tail.strip_prefix(',') {
                let after_comma = after_comma.trim_start_matches(js_space);
                if let Some(rest) = after_comma.strip_prefix("true") {
                    (true, rest)
                } else if let Some(rest) = after_comma.strip_prefix("false") {
                    (false, rest)
                } else {
                    return Err("script".into());
                }
            } else {
                (true, tail)
            };
            let tail = tail
                .trim_start_matches(js_space)
                .strip_prefix(')')
                .ok_or("script")?;
            let tail = skip_comments(tail)?;
            body = skip_comments(tail.strip_prefix(';').unwrap_or(tail))?;
            if loop_class.is_some_and(|class| class != selector || !done || !body.is_empty()) {
                return Err("script".into());
            }
            actions.push(ScriptAction::Check {
                selectors: Selectors::parse(selector)?,
                done,
            });
            continue;
        }
        if loop_class.is_some() {
            return Err("script".into());
        }

        // `evaluateStyleChange(element, phase, expectedProperty, expectedResult);`
        if allow_style_change {
            if let Some(tail) = body.strip_prefix("evaluateStyleChangeMultiple") {
                if let Some(tail) = tail.trim_start_matches(js_space).strip_prefix('(') {
                    let (_phase, tail) = parse_string_lit(tail).ok_or("script")?;
                    let tail = skip_comments(tail)?.strip_prefix(',').ok_or("script")?;
                    let tail = skip_comments(tail)?;
                    let (obj, tail) = if tail.starts_with('{') {
                        parse_multi_object(tail).ok_or("script")?
                    } else {
                        let id_len = tail
                            .bytes()
                            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$')
                            .count();
                        let name = &tail[..id_len];
                        let obj = obj_vars.get(name).cloned().ok_or("script")?;
                        (obj, &tail[id_len..])
                    };
                    let tail = skip_comments(tail)?.strip_prefix(')').ok_or("script")?;
                    let mut targets = Vec::new();
                    for (id, attrs) in obj {
                        let target = ElementRef::Id(id);
                        for (attr, value) in attrs {
                            actions.push(ScriptAction::SetDataAttr {
                                target: target.clone(),
                                attr,
                                value,
                            });
                        }
                        targets.push(target);
                    }
                    actions.push(ScriptAction::CheckTargets { targets });
                    let tail = skip_comments(tail)?;
                    body = skip_comments(tail.strip_prefix(';').unwrap_or(tail))?;
                    continue;
                }
            }
            if let Some(tail) = body.strip_prefix("evaluateStyleChange") {
                if let Some(tail) = tail.trim_start_matches(js_space).strip_prefix('(') {
                    let (target, tail) = parse_target_expr(tail, &vars).ok_or("script")?;
                    let tail = skip_comments(tail)?.strip_prefix(',').ok_or("script")?;
                    let (_phase, tail) = parse_string_lit(tail).ok_or("script")?;
                    let tail = skip_comments(tail)?.strip_prefix(',').ok_or("script")?;
                    let (attr, tail) = parse_string_lit(tail).ok_or("script")?;
                    if !attr.starts_with("data-") {
                        return Err("script".into());
                    }
                    let tail = skip_comments(tail)?.strip_prefix(',').ok_or("script")?;
                    let (val, tail) = parse_scalar_lit(tail).ok_or("script")?;
                    let tail = skip_comments(tail)?.strip_prefix(')').ok_or("script")?;
                    actions.push(ScriptAction::SetDataAttr {
                        target: target.clone(),
                        attr: attr.to_owned(),
                        value: val,
                    });
                    actions.push(ScriptAction::CheckTargets {
                        targets: vec![target],
                    });
                    let tail = skip_comments(tail)?;
                    body = skip_comments(tail.strip_prefix(';').unwrap_or(tail))?;
                    continue;
                }
            }
        }

        // Reassignment to an existing variable: `container = document.getElementById('...');`
        let ident_len = body
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$')
            .count();
        if ident_len > 0 {
            let lhs = &body[..ident_len];
            let after_lhs = body[ident_len..].trim_start_matches(js_space);
            if after_lhs.starts_with('=') && !after_lhs.starts_with("==") && vars.contains_key(lhs)
            {
                let rhs = skip_comments(&after_lhs[1..])?;
                let (target, tail) = parse_target_expr(rhs, &vars).ok_or("script")?;
                vars.insert(lhs.to_owned(), target);
                let tail = skip_comments(tail)?;
                body = skip_comments(tail.strip_prefix(';').unwrap_or(tail))?;
                continue;
            }
        }

        // Target-based statements:
        //   <target>.offsetTop | offsetLeft | offsetWidth | offsetHeight;
        //   <target>.style.<prop> = "<val>";
        //   <target>.setAttribute("data-...", "...");
        let (target, tail) = parse_target_expr(body, &vars).ok_or("script")?;
        let tail = tail.trim_start_matches(js_space);
        let dot = tail.strip_prefix('.').ok_or("script")?;
        if let Some(after_style) = dot.strip_prefix("style.") {
            let prop_len = after_style
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric())
                .count();
            let camel = &after_style[..prop_len];
            let prop = camel_to_kebab(camel).ok_or("script")?;
            let after_eq = after_style[prop_len..]
                .trim_start_matches(js_space)
                .strip_prefix('=')
                .ok_or("script")?;
            let (val, rest) = parse_string_lit(after_eq).ok_or("script")?;
            actions.push(ScriptAction::SetStyle {
                target,
                prop,
                value: val.to_owned(),
            });
            let rest = skip_comments(rest)?;
            body = skip_comments(rest.strip_prefix(';').unwrap_or(rest))?;
            continue;
        }
        if let Some(after_set) = dot.strip_prefix("setAttribute") {
            let after_set = after_set
                .trim_start_matches(js_space)
                .strip_prefix('(')
                .ok_or("script")?;
            let (attr, after_attr) = parse_string_lit(after_set).ok_or("script")?;
            if !attr.starts_with("data-") {
                return Err("script".into());
            }
            let after_comma = skip_comments(after_attr)?
                .strip_prefix(',')
                .ok_or("script")?;
            let (val, rest) = parse_scalar_lit(after_comma).ok_or("script")?;
            let rest = skip_comments(rest)?.strip_prefix(')').ok_or("script")?;
            actions.push(ScriptAction::SetDataAttr {
                target,
                attr: attr.to_owned(),
                value: val,
            });
            let rest = skip_comments(rest)?;
            body = skip_comments(rest.strip_prefix(';').unwrap_or(rest))?;
            continue;
        }
        // Forced synchronous layout read (`offsetTop`, `offsetLeft`, `offsetWidth`, `offsetHeight`).
        let prop_len = dot
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric())
            .count();
        let prop = &dot[..prop_len];
        if matches!(
            prop,
            "offsetTop" | "offsetLeft" | "offsetWidth" | "offsetHeight"
        ) {
            let rest = dot[prop_len..].trim_start_matches(js_space);
            if rest.is_empty() || rest.starts_with(';') {
                actions.push(ScriptAction::ForceLayout);
                body = skip_comments(rest.strip_prefix(';').unwrap_or(rest))?;
                continue;
            }
        }
        return Err("script".into());
    }

    if actions.is_empty() || actions.len() > MAX_ACTIONS {
        return Err("script".into());
    }
    Ok(ParsedScript {
        actions,
        has_done_call,
        guard: None,
        grid_resize: None,
    })
}

/// A fonts-ready callback can complete the harness after its helper returns.
pub fn parse_onload_fn_call(attr: &str) -> Option<LoadHandler> {
    let mut input = Input(attr);
    let waits_fonts = input.eat("document.fonts.ready.then");
    if waits_fonts {
        input.expect("(")?;
        input.expect("(")?;
        input.expect(")")?;
        input.0 = input
            .0
            .trim_start_matches(|c| js_space(c) && !LINE_END.contains(&c))
            .strip_prefix("=>")?;
    }
    let block = waits_fonts && input.eat("{");
    let name = input.word()?;
    if !global_function_name(name) {
        return None;
    }
    input.expect("(")?;
    input.expect(")")?;
    let separator = (block || !waits_fonts) && input.eat(";");
    let calls_done = block && separator && input.eat("done");
    if calls_done {
        input.expect("(")?;
        input.expect(")")?;
        input.eat(";");
    }
    if block {
        input.expect("}")?;
    }
    if waits_fonts {
        input.expect(")")?;
        input.eat(";");
    }
    skip_comments(input.0)
        .ok()?
        .is_empty()
        .then(|| LoadHandler {
            name: name.to_owned(),
            waits_fonts,
            calls_done,
        })
}
