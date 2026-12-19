use crate::{
    css::{self, Cascade, Rule, Selectors},
    input::{related, Files},
    mutations::{self, ScriptAction},
};
use exact_layout::Display;
use regex::Regex;
use scraper::{ElementRef, Html};
use std::{collections::BTreeMap, sync::LazyLock};

const CHECKER: &str = "/resources/check-layout-th.js";
pub const AHEM: &str = "/fonts/ahem.css";
const HARNESS: [&str; 3] = [
    "/resources/testharness.js",
    "/resources/testharnessreport.js",
    CHECKER,
];

pub fn js_space(c: char) -> bool {
    matches!(c, '\t'..='\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}'
        | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

const LINE_END: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];

fn named_call(source: &str) -> bool {
    if !source.contains("checkLayout") {
        return false;
    }
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)(?P<comment>//[^\r\n\u{2028}\u{2029}]*|/\*.*?\*/)|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|[$_\p{ID_Start}][$\u{200c}\u{200d}\p{ID_Continue}]*|."#).unwrap()
    });
    let mut function = false;
    let mut candidate = false;
    for token in TOKENS.captures_iter(source) {
        let word = &token[0];
        if token.name("comment").is_some() || word.chars().all(js_space) {
            continue;
        }
        if candidate && word == "(" {
            return true;
        }
        candidate = word == "checkLayout" && !function;
        function = word == "function" || (word == "*" && function);
    }
    false
}

pub fn has_check(source: &str, path: &str, files: &Files) -> bool {
    static IMPORT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?m)^\s*import\s+[^;\n]+?\s+from\s+["']([^"']+)["']"#).unwrap()
    });
    let linked_call = |url: &str| {
        related(files, path, url)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .is_some_and(named_call)
    };
    let html = Html::parse_document(source);
    html.tree
        .nodes()
        .filter_map(ElementRef::wrap)
        .any(|element| {
            if element
                .value()
                .attrs()
                .any(|(name, value)| name.starts_with("on") && named_call(value))
            {
                return true;
            }
            if element.value().name() != "script" {
                return false;
            }
            if let Some(src) = element.attr("src") {
                return linked_call(src);
            }
            let script = element.text().collect::<String>();
            named_call(&script)
                || (element.attr("type") == Some("module")
                    && IMPORT
                        .captures_iter(&script)
                        .any(|capture| linked_call(capture.get(1).unwrap().as_str())))
        })
}

/// A fast exclusion only. The parsed document decides whether there is a call.
pub fn candidate(source: &str, script_names: &[&str]) -> bool {
    source.contains("checkLayout") || script_names.iter().any(|name| source.contains(name))
}

pub fn helpers(files: &Files) -> Vec<&str> {
    files
        .iter()
        .filter_map(|(path, bytes)| {
            if !path.starts_with("css/") || !path.ends_with(".js") {
                return None;
            }
            let source = std::str::from_utf8(bytes).ok()?;
            named_call(source).then(|| path.rsplit('/').next().unwrap())
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    Here,
    Deferred,
    Load,
    LoadAndFonts,
}

impl When {
    fn installs_load_handler(self) -> bool {
        matches!(self, Self::Load | Self::LoadAndFonts)
    }

    fn waits_for_fonts(self) -> bool {
        matches!(self, Self::Deferred | Self::LoadAndFonts)
    }
}

struct Call {
    selectors: Selectors,
    done: bool,
}

pub(crate) fn skip_comments(mut source: &str) -> Result<&str, String> {
    loop {
        source = source.trim_matches(js_space);
        if let Some(comment) = source.strip_prefix("//") {
            source = comment.split_once(LINE_END).map_or("", |(_, rest)| rest);
        } else if let Some(comment) = source.strip_prefix("/*") {
            source = comment.split_once("*/").ok_or("script comment")?.1;
        } else {
            return Ok(source);
        }
    }
}

fn script_characters(source: &str) -> Result<(), String> {
    if source
        .chars()
        .any(|c| !c.is_ascii() && !LINE_END.contains(&c))
    {
        return Err("script characters".into());
    }
    Ok(())
}

fn unwrap_mutation_script(source: &str) -> Result<(When, &str), String> {
    static WRAPPER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)^document\.fonts\.ready\.then\(\s*\(\s*\)[\t\x0B\x0C \u{A0}\u{FEFF}\p{Zs}]*=>\s*\{(.*)\}\s*\)\s*;?$")
            .unwrap()
    });
    static LOAD_LISTENER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)^window\.addEventListener\(\s*(?:'load'|"load")\s*,\s*(?:function\s*\(\s*\)|\(\s*\)[\t\x0B\x0C \u{A0}\u{FEFF}\p{Zs}]*=>)\s*\{(.*)\}\s*\)\s*;?$"#).unwrap()
    });
    static LOAD_PROPERTY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?s)^(?:window\.)?onload\s*=\s*(?:function\s*\(\s*\)|\(\s*\)[\t\x0B\x0C \u{A0}\u{FEFF}\p{Zs}]*=>)\s*\{(.*)\}\s*;?$",
        )
        .unwrap()
    });
    static SETUP_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)^setup\(\s*\{\s*explicit_done\s*:\s*true\s*,?\s*\}\s*\)\s*;?\s*(.*)$")
            .unwrap()
    });
    let mut body = skip_comments(source)?;
    for directive in [r#""use strict";"#, "'use strict';"] {
        if let Some(rest) = body.strip_prefix(directive) {
            body = skip_comments(rest)?;
            break;
        }
    }
    if let Some(caps) = SETUP_PREFIX.captures(body) {
        body = skip_comments(caps.get(1).unwrap().as_str())?;
    }
    let mut when = When::Here;
    if let Some(caps) = LOAD_LISTENER
        .captures(body)
        .or_else(|| LOAD_PROPERTY.captures(body))
    {
        body = skip_comments(caps.get(1).unwrap().as_str())?;
        when = When::Load;
    }
    if let Some(caps) = WRAPPER.captures(body) {
        body = skip_comments(caps.get(1).unwrap().as_str())?;
        when = if when == When::Load {
            When::LoadAndFonts
        } else {
            When::Deferred
        };
    }
    Ok((when, body))
}

fn parse_script(source: &str) -> Result<(When, Vec<Call>, bool), String> {
    static WRAPPER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)^document\.fonts\.ready\.then\(\s*\(\s*\)[\t\x0B\x0C \u{A0}\u{FEFF}\p{Zs}]*=>\s*(.*?)\s*\)\s*;?$")
            .unwrap()
    });
    static LOAD_LISTENER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)^window\.addEventListener\(\s*(?:'load'|"load")\s*,\s*(?:function\s*\(\s*\)|\(\s*\)[\t\x0B\x0C \u{A0}\u{FEFF}\p{Zs}]*=>)\s*\{(.*)\}\s*\)\s*;?$"#).unwrap()
    });
    static LOAD_PROPERTY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?s)^window\.onload\s*=\s*(?:function\s*\(\s*\)|\(\s*\)[\t\x0B\x0C \u{A0}\u{FEFF}\p{Zs}]*=>)\s*\{(.*)\}\s*;?$",
        )
        .unwrap()
    });
    static CALL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^\s*(?:window\.)?checkLayout\s*\(\s*(?:'([^'\\]*)'|"([^"\\]*)")\s*(?:,\s*(true|false)\s*)?\)\s*(;|$)"#).unwrap()
    });
    static SETUP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^setup\(\s*\{\s*explicit_done\s*:\s*true\s*,?\s*\}\s*\)\s*;?$").unwrap()
    });
    let mut body = skip_comments(source)?;
    for directive in [r#""use strict";"#, "'use strict';"] {
        if let Some(rest) = body.strip_prefix(directive) {
            body = skip_comments(rest)?;
            break;
        }
    }
    if SETUP.is_match(body) {
        return Ok((When::Here, vec![], true));
    }
    let mut when = When::Here;
    if let Some(captures) = LOAD_LISTENER
        .captures(body)
        .or_else(|| LOAD_PROPERTY.captures(body))
    {
        body = skip_comments(captures.get(1).unwrap().as_str())?;
        when = When::Load;
    }
    let mut expression = false;
    if let Some(captures) = WRAPPER.captures(body) {
        body = captures.get(1).unwrap().as_str().trim_matches(js_space);
        if let Some(block) = body.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            body = skip_comments(block)?;
        } else {
            expression = true;
        }
        when = if when == When::Load {
            When::LoadAndFonts
        } else {
            When::Deferred
        };
    }
    let mut calls = Vec::new();
    while !body.is_empty() {
        let captures = CALL.captures(body).ok_or("script")?;
        let selector = captures
            .get(1)
            .or_else(|| captures.get(2))
            .unwrap()
            .as_str();
        if selector.contains(LINE_END) || (expression && (!calls.is_empty() || &captures[4] == ";"))
        {
            return Err("script".into());
        }
        let done = captures.get(3).is_none_or(|value| value.as_str() == "true");
        calls.push(Call {
            selectors: Selectors::parse(selector)?,
            done,
        });
        body = skip_comments(&body[captures.get(0).unwrap().end()..])?;
    }
    if when.installs_load_handler() && calls.is_empty() {
        return Err("script".into());
    }
    Ok((when, calls, false))
}

pub fn final_check(source: &str) -> Result<Selectors, String> {
    let (When::Here, mut calls, false) = parse_script(source)? else {
        return Err("script".into());
    };
    match calls.pop() {
        Some(Call {
            selectors,
            done: true,
        }) if calls.is_empty() => Ok(selectors),
        _ => Err("script".into()),
    }
}

/// The checker's visits are bounded before they are stored: a selector that
/// matches many elements, called many times, multiplies into the visit list.
pub const MAX_VISITS: usize = 1 << 16;

pub struct Document<'a> {
    pub rules: Vec<Rule>,
    pub elements: Vec<DomNode>,
    /// One visit list per selected element of each call: its parent, then its subtree in preorder.
    pub checked: Vec<Vec<usize>>,
    /// Ordered script actions when the document uses `support/style-change.js` or inline
    /// `.style.<prop> = "..."` mutations executed via `LayoutJob::txn_set_style`.
    pub actions: Vec<ScriptAction>,
    pub grid_resize: Option<mutations::GridResize>,
    pub harness_tests: usize,
    pub calls: usize,
    pub loads_ahem: bool,
    pub inline_call: bool,
    html: &'a Html,
}

pub struct DomNode {
    pub name: String,
    pub attrs: BTreeMap<String, String>,
    pub children: Vec<Child>,
    pub parent: Option<usize>,
}

pub enum Child {
    Element(usize),
    Text(String),
}

pub fn form_control(name: &str) -> bool {
    matches!(name, "input" | "textarea" | "button")
}

pub fn default_display(name: &str) -> Option<Display> {
    Some(match name {
        "head" | "style" | "script" | "title" | "meta" | "link" => Display::None,
        "table" => Display::Table,
        "tbody" | "tr" => Display::TableRow,
        "td" => Display::TableCell,
        "caption" => Display::Block,
        _ if form_control(name) => Display::InlineBlock,
        "html" | "body" | "div" | "p" | "section" | "article" | "main" | "header" | "footer"
        | "aside" | "nav" | "hgroup" | "search" | "figure" | "figcaption" | "form" | "h1"
        | "h2" | "h3" | "h4" | "h5" | "h6" | "pre" | "fieldset" | "legend" | "hr" => Display::Block,
        "span" | "a" | "br" | "code" | "img" | "canvas" | "svg" | "container" | "item" => {
            Display::Inline
        }
        _ => return None,
    })
}

pub fn metadata(name: &str) -> bool {
    default_display(name) == Some(Display::None)
}

fn desktop_viewport(content: &str) -> bool {
    let mut width = false;
    let mut scale = false;
    for part in content.split(',') {
        let Some((key, value)) = part.split_once('=') else {
            return false;
        };
        match (key.trim_ascii(), value.trim_ascii()) {
            ("width", "device-width") if !width => width = true,
            ("initial-scale", "1") if !scale => scale = true,
            _ => return false,
        }
    }
    width && scale
}

fn tag(element: ElementRef<'_>, marker: &mut Option<String>) -> Result<(), String> {
    let name = element.value().name();
    let ns = &*element.value().name.ns;
    if ns == "http://www.w3.org/2000/svg" {
        if name == "svg" {
            for (attribute, value) in element.value().attrs() {
                match attribute {
                    "id"
                    | "class"
                    | "style"
                    | "title"
                    | "width"
                    | "height"
                    | "viewbox"
                    | "viewBox"
                    | "preserveaspectratio"
                    | "preserveAspectRatio" => (),
                    "xmlns" if value == "http://www.w3.org/2000/svg" => (),
                    "dir" if matches!(value, "ltr" | "rtl") => (),
                    "lang" if matches!(value, "" | "en") => (),
                    key if key.starts_with("data-") => (),
                    _ => return Err(format!("attribute svg.{attribute}")),
                }
            }
            return Ok(());
        }
        if crate::replaced::allowed_svg_child(name) {
            return Ok(());
        }
        return Err(format!("element {name}"));
    }
    if ns != "http://www.w3.org/1999/xhtml" || default_display(name).is_none() {
        return Err(format!("element {name}"));
    }
    for (attribute, value) in element.value().attrs() {
        match (name, attribute) {
            ("br", "clear")
                if matches!(
                    value.to_ascii_lowercase().as_str(),
                    "all" | "both" | "left" | "right" | "none"
                ) =>
            {
                ()
            }
            ("br", "style") => (),
            ("br", _) => return Err("br attributes".into()),
            (_, "id" | "class" | "style" | "title") => (),
            (_, "dir") if matches!(value, "ltr" | "rtl") => (),
            (_, "lang") if matches!(value, "" | "en") => (),
            ("html", "xmlns") if value == "http://www.w3.org/1999/xhtml" => (),
            ("img", "src" | "width" | "height" | "alt")
            | ("canvas", "width" | "height")
            | ("a", "href")
            | ("body", "onload")
            | ("script", "src" | "type")
            | ("style", "media" | "type")
            | ("link", "rel" | "href" | "media" | "type")
            | ("meta", "content" | "assert") => (),
            ("meta", "name") if matches!(value, "assert" | "flags" | "description" | "author") => {
                ()
            }
            ("meta", "name")
                if value == "viewport" && element.attr("content").is_some_and(desktop_viewport) =>
            {
                ()
            }
            ("meta", "charset" | "http-equiv") => (),
            (_, key) if key.starts_with("data-") => (),
            ("div", key)
                if value.is_empty()
                    && mutations::guard_name(key)
                    && marker.as_deref().is_none_or(|old| old == key) =>
            {
                marker.get_or_insert_with(|| key.to_owned());
            }
            _ => return Err(format!("attribute {name}.{attribute}")),
        }
    }
    Ok(())
}

pub fn encoding(source: &str, html: &Html) -> Result<(), String> {
    let valid = |meta: ElementRef<'_>| {
        meta.attr("http-equiv").is_none()
            && meta
                .attr("charset")
                .is_none_or(|s| s.eq_ignore_ascii_case("utf-8"))
    };
    let meta = scraper::Selector::parse("meta").unwrap();
    if !html.select(&meta).all(valid) {
        return Err("document encoding".into());
    }
    if !source.is_ascii() && !source.starts_with('\u{feff}') {
        let selector = scraper::Selector::parse("head > meta[charset]").unwrap();
        let mut end = source.len().min(1024);
        while !source.is_char_boundary(end) {
            end -= 1;
        }
        if !Html::parse_document(&source[..end])
            .select(&selector)
            .any(valid)
        {
            return Err("document encoding".into());
        }
    }
    Ok(())
}

fn classic_script(element: ElementRef<'_>) -> bool {
    element.attr("nomodule").is_none()
        && element.attr("type").is_none_or(|t| {
            matches!(
                t.trim_matches(css::space).to_ascii_lowercase().as_str(),
                "" | "text/javascript" | "application/javascript"
            )
        })
}

fn load_stylesheet(
    element: ElementRef<'_>,
    path: &str,
    files: &Files,
    rules: &mut Vec<Rule>,
) -> Result<bool, String> {
    let name = element.value().name();
    if name == "link" {
        let rel = element
            .attr("rel")
            .unwrap_or_default()
            .trim_matches(css::space);
        let rel = rel.to_ascii_lowercase();
        match rel.as_str() {
            "author" | "help" | "bookmark" | "issue" | "match" | "mismatch" => return Ok(false),
            "stylesheet" if element.attr("title").is_none() => (),
            _ => return Err("link relation".into()),
        }
    }
    if element
        .attr("media")
        .is_some_and(|s| !s.trim_matches(css::space).eq_ignore_ascii_case("all"))
        || element
            .attr("type")
            .is_some_and(|s| !s.trim_matches(css::space).eq_ignore_ascii_case("text/css"))
    {
        return Err("stylesheet media or type".into());
    }
    if name == "style" && element.attr("title").is_some() {
        // A titled sheet joins a named set, and only the first set is enabled.
        return Err("stylesheet title".into());
    }
    let source;
    let text = if name == "style" {
        source = element.text().collect::<String>();
        &source
    } else {
        let url = element.attr("href").ok_or("external stylesheet")?;
        let bytes = related(files, path, url).ok_or("external stylesheet")?;
        if url == AHEM {
            // This verified sheet defines the face read by the shaping double.
            return Ok(true);
        }
        std::str::from_utf8(bytes).map_err(|_| "stylesheet encoding")?
    };
    let (ahem, sheet) = css::sheet(text)?;
    if ahem && related(files, path, AHEM).is_none() {
        return Err("external stylesheet".into());
    }
    rules.extend(sheet);
    Ok(ahem)
}

fn redundant_body_start(html: &Html, source: &str) -> bool {
    let Some((before, after)) = source.rsplit_once("<body>") else {
        return false;
    };
    let single = Html::parse_document(&format!("{before}{after}"));
    single.errors.is_empty() && single.quirks_mode == html.quirks_mode && single.tree == html.tree
}

fn implied_row_starts(html: &Html, source: &str) -> bool {
    // HTML §13.2.6.4 inserts a row when a cell starts in a table body.
    // The second parse checks the insertion. Selectors use the original DOM.
    static ROW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(<(?:table|tbody)\b[^<>]*>[\t\n\x0c\r ]*)(<td\b)").unwrap()
    });
    if ROW.find_iter(source).count() != html.errors.len() {
        return false;
    }
    let explicit = Html::parse_document(&ROW.replace_all(source, "$1<tr>$2"));
    explicit.errors.is_empty()
        && explicit.quirks_mode == html.quirks_mode
        && explicit.tree == html.tree
}

fn harness_after_head(html: &Html, source: &str) -> bool {
    let Some((head, mut rest)) = source.split_once("</head>") else {
        return false;
    };
    let mut inside = head.to_owned();
    let mut outside = String::from("</head>");
    for src in HARNESS {
        let script = format!(r#"<script src="{src}"></script>"#);
        let Some((gap, tail)) = rest.split_once(&script) else {
            return false;
        };
        if !gap.chars().all(css::space) {
            return false;
        }
        inside.push_str(&script);
        outside.push_str(gap);
        rest = tail;
    }
    if !rest.trim_start_matches(css::space).starts_with("<body") {
        return false;
    }
    let valid = Html::parse_document(&(inside + &outside + rest));
    // The after-head insertion mode attaches these scripts to the head.
    // Allocation order can differ. Preorder values and arities determine
    // the full ordered tree, including text, attributes and comments.
    fn preorder(doc: &Html) -> impl Iterator<Item = (&scraper::Node, usize)> {
        doc.tree
            .root()
            .descendants()
            .map(|n| (n.value(), n.children().count()))
    }
    valid.errors.is_empty()
        && valid.quirks_mode == html.quirks_mode
        && preorder(&valid).eq(preorder(html))
}

impl<'a> Document<'a> {
    pub fn unique_id(&self, id: &str) -> Option<usize> {
        let mut matches = self
            .elements
            .iter()
            .enumerate()
            .filter(|(_, element)| element.attrs.get("id").is_some_and(|value| value == id));
        let (index, _) = matches.next()?;
        matches.next().is_none().then_some(index)
    }

    pub fn ancestors(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(self.elements[index].parent, |&parent| {
            self.elements[parent].parent
        })
    }

    /// Before checking the first node the harness replaces an existing log's
    /// contents or appends a log that can change sibling selectors.
    pub fn stable_when_logging(&self) -> bool {
        !self.rules.iter().any(Rule::reads_later_siblings)
            && !self
                .elements
                .iter()
                .any(|node| node.attrs.get("id").is_some_and(|id| id == "log"))
    }

    pub fn parse(html: &'a Html, source: &str, path: &str, files: &Files) -> Result<Self, String> {
        if html.quirks_mode != Html::new_document().quirks_mode {
            return Err("quirks mode".into());
        }
        let mut result = Self {
            rules: vec![],
            elements: vec![],
            checked: vec![],
            actions: vec![],
            grid_resize: None,
            harness_tests: 0,
            calls: 0,
            loads_ahem: false,
            inline_call: false,
            html,
        };
        let mut stack = vec![(html.root_element(), 1)];
        while let Some((element, depth)) = stack.pop() {
            if depth > 128 {
                return Err("document depth".into());
            }
            stack.extend(
                element
                    .children()
                    .filter_map(ElementRef::wrap)
                    .map(|e| (e, depth + 1)),
            );
        }
        let ordered: Vec<_> = html.root_element().descendants().collect();
        let last_layout_input = ordered.iter().rposition(|node| {
            if node.value().as_element().is_some() {
                return true;
            }
            node.value().as_text().is_some_and(|text| {
                !text.chars().all(css::space)
                    && node
                        .parent()
                        .and_then(ElementRef::wrap)
                        .is_some_and(|parent| !metadata(parent.value().name()))
            })
        });
        let mut calls = Vec::new();
        let mut load_calls = Vec::new();
        let mut scripts = 0;
        let mut setup = false;
        let mut style_change_loaded = false;
        let mut onload_fn = None;
        let mut raw_inline_scripts: Vec<(usize, bool, String)> = Vec::new();
        let mut font_sheet = false;
        let mut inline_time = None;
        let mut marker = None;
        for (index, node) in ordered.into_iter().enumerate() {
            let Some(element) = ElementRef::wrap(node) else {
                continue;
            };
            let name = element.value().name();
            tag(element, &mut marker)?;
            if let Some(value) = element.attr("onload") {
                script_characters(value)?;
                match parse_script(value) {
                    Ok((when, found, is_setup)) => {
                        if found.is_empty() || is_setup || when.installs_load_handler() {
                            return Err("script event handler".into());
                        }
                        load_calls.push((when, found));
                    }
                    Err(e) => {
                        if let Some(fn_call) = mutations::parse_onload_fn_call(value) {
                            if onload_fn.is_some() {
                                return Err("script event handler".into());
                            }
                            onload_fn = Some(fn_call);
                        } else {
                            return Err(e);
                        }
                    }
                }
            }
            match name {
                "style" | "link" => {
                    font_sheet |= load_stylesheet(element, path, files, &mut result.rules)?;
                }
                "script" if element.attr("src").is_some() => {
                    let src = element.attr("src").unwrap();
                    if src.ends_with(mutations::STYLE_CHANGE_HELPER_SUFFIX)
                        && classic_script(element)
                        && related(files, path, src).is_some()
                        && scripts == HARNESS.len()
                    {
                        style_change_loaded = true;
                        continue;
                    }
                    if !HARNESS.contains(&src)
                        || !classic_script(element)
                        || related(files, path, src).is_none()
                    {
                        return Err("external script".into());
                    }
                    if HARNESS.get(scripts) != Some(&src) {
                        return Err("script harness order".into());
                    }
                    scripts += 1;
                }
                "script" => {
                    if !classic_script(element) {
                        return Err("script type".into());
                    }
                    let source = element.text().collect::<String>();
                    script_characters(&source)?;
                    match parse_script(&source) {
                        Ok((when, found, is_setup)) => {
                            if (is_setup && scripts == 0)
                                || (!found.is_empty() && scripts != HARNESS.len())
                            {
                                return Err("script harness order".into());
                            }
                            if is_setup {
                                if setup || !calls.is_empty() || !load_calls.is_empty() {
                                    return Err("script order".into());
                                }
                                setup = true;
                            }
                            if when.installs_load_handler() {
                                load_calls.push((when, found));
                                continue;
                            }
                            if !found.is_empty() {
                                if !element
                                    .parent()
                                    .and_then(ElementRef::wrap)
                                    .is_some_and(|parent| parent.value().name() == "body")
                                    || last_layout_input.is_some_and(|last| last > index)
                                {
                                    return Err("script before document is ready".into());
                                }
                                inline_time = Some(when);
                                result.inline_call = true;
                            }
                            calls.extend(found);
                        }
                        Err(e) => {
                            let in_body = element
                                .parent()
                                .and_then(ElementRef::wrap)
                                .is_some_and(|parent| parent.value().name() == "body");
                            if scripts == HARNESS.len() {
                                raw_inline_scripts.push((index, in_body, source));
                            } else {
                                return Err(e);
                            }
                        }
                    }
                }
                _ => (),
            }
        }
        match html.errors.len() {
            0 => (),
            1 if redundant_body_start(html, source) => (),
            n if n == HARNESS.len() && harness_after_head(html, source) => (),
            _ if implied_row_starts(html, source) => (),
            _ => return Err("HTML parse error".into()),
        }
        // Try parsing bounded declarative mutation scripts when no static checkLayout matched.
        if !raw_inline_scripts.is_empty() {
            if !calls.is_empty() || !load_calls.is_empty() || raw_inline_scripts.len() != 1 {
                return Err("script".into());
            }
            result.push(html.root_element(), None);
            let (script_index, in_body, source) = raw_inline_scripts.pop().unwrap();
            let (when, parsed) = if let Some(handler) = onload_fn {
                let parsed =
                    mutations::parse_script(&source, Some(&handler), style_change_loaded, &result)?;
                let when = if handler.waits_fonts {
                    When::LoadAndFonts
                } else {
                    When::Load
                };
                (when, parsed)
            } else if let Some(parsed) = mutations::grid_load(&source, &result, style_change_loaded)
            {
                (When::Load, parsed)
            } else {
                // Check for inline `window.onload = function() { ... }` or `document.fonts.ready.then(() => { ... })` or straight-line body script.
                let (when, body_str) = unwrap_mutation_script(&source)?;
                let parsed = mutations::parse_script(body_str, None, style_change_loaded, &result)?;
                if !when.installs_load_handler()
                    && (!in_body || last_layout_input.is_some_and(|last| last > script_index))
                {
                    return Err("script before document is ready".into());
                }
                if !when.installs_load_handler() {
                    result.inline_call = true;
                }
                (when, parsed)
            };
            if marker.is_some() && marker != parsed.guard {
                return Err("script".into());
            }
            let check_count = parsed
                .actions
                .iter()
                .filter(|a| {
                    matches!(
                        a,
                        ScriptAction::Check { .. } | ScriptAction::CheckTargets { .. }
                    )
                })
                .count();
            if check_count == 0 {
                return Err("script".into());
            }
            // Verify harness completion matches testharness rules (either last checkLayout has done=true or explicit done()).
            let last_check_done = parsed
                .actions
                .iter()
                .rev()
                .find_map(|a| match a {
                    ScriptAction::Check { done, .. } => Some(*done),
                    ScriptAction::CheckTargets { .. } => Some(false),
                    _ => None,
                })
                .unwrap_or(false);
            if !last_check_done && !parsed.has_done_call {
                return Err("checkLayout sequence".into());
            }
            result.loads_ahem = font_sheet && when.waits_for_fonts();
            if scripts != HARNESS.len() {
                return Err("script harness order".into());
            }
            result.calls = check_count;
            result.actions = parsed.actions;
            result.grid_resize = parsed.grid_resize;
            return Ok(result);
        }
        if let Some(name) = marker {
            return Err(format!("attribute div.{name}"));
        }
        if onload_fn.is_some() {
            return Err("script".into());
        }
        if let Some((when, found)) = load_calls.pop() {
            if !calls.is_empty() || !load_calls.is_empty() {
                return Err("script order".into());
            }
            inline_time = Some(when);
            calls = found;
        }
        result.loads_ahem = font_sheet && inline_time.is_some_and(When::waits_for_fonts);
        if scripts != HARNESS.len() {
            return Err("script harness order".into());
        }
        if calls.last().is_none_or(|call| !call.done)
            || calls[..calls.len() - 1].iter().any(|call| call.done)
        {
            return Err("checkLayout sequence".into());
        }
        result.push(html.root_element(), None);
        let elements: Vec<_> = result
            .html
            .root_element()
            .descendants()
            .filter_map(ElementRef::wrap)
            .collect();
        assert_eq!(elements.len(), result.elements.len());
        let mut subtree = vec![1usize; result.elements.len()];
        for index in (1..subtree.len()).rev() {
            if let Some(parent) = result.elements[index].parent {
                subtree[parent] += subtree[index];
            }
        }
        result.calls = calls.len();
        let mut visits = 0usize;
        for call in calls {
            for (index, _) in elements
                .iter()
                .enumerate()
                .filter(|(_, element)| call.selectors.matches(**element))
            {
                let parent = result.elements[index].parent;
                visits += usize::from(parent.is_some()) + subtree[index];
                if visits > MAX_VISITS {
                    return Err("checker visits".into());
                }
                result.harness_tests += 1;
                result.checked.push(
                    parent
                        .into_iter()
                        .chain(index..index + subtree[index])
                        .collect(),
                );
            }
        }
        Ok(result)
    }

    fn push(&mut self, element: ElementRef<'_>, parent: Option<usize>) -> usize {
        let index = self.elements.len();
        let node = DomNode {
            name: element.value().name().into(),
            attrs: element
                .value()
                .attrs()
                .map(|(name, value)| (name.into(), value.into()))
                .collect(),
            parent,
            children: vec![],
        };
        self.elements.push(node);
        for child in element.children() {
            let child = if let Some(element) = ElementRef::wrap(child) {
                Child::Element(self.push(element, Some(index)))
            } else if let Some(text) = child.value().as_text() {
                Child::Text(text.to_string())
            } else {
                continue;
            };
            self.elements[index].children.push(child);
        }
        index
    }

    /// Recompute the cascade on both class lists. A class can also change
    /// which descendants, siblings and generated boxes a rule selects.
    pub fn grid_width_after_class_change(
        &self,
        index: usize,
        classes: &str,
        checks: &[Selectors],
    ) -> Option<String> {
        let original = self
            .html
            .root_element()
            .descendants()
            .filter_map(ElementRef::wrap);
        let mut html = self.html.clone();
        let id = original.clone().nth(index)?.id();
        let mut node = html.tree.get_mut(id)?;
        let scraper::Node::Element(element) = node.value() else {
            return None;
        };
        // Scraper memoizes the list of classes on the element.
        let mut updated = scraper::node::Element::new(element.name.clone(), vec![]);
        updated.attrs = std::mem::take(&mut element.attrs);
        let (_, names) = updated
            .attrs
            .iter_mut()
            .find(|(key, _)| key.local.as_str() == "class")?;
        *names = classes.into();
        *element = updated;
        let changed = html
            .root_element()
            .descendants()
            .filter_map(ElementRef::wrap);
        let mut width = None;
        for (i, (old, new)) in original.zip(changed).enumerate() {
            if !self
                .rules
                .iter()
                .all(|r| r.unchanged_except_width(old, new, i == index))
                || checks.iter().any(|s| s.matches(old) != s.matches(new))
            {
                return None;
            }
            if i == index {
                let intrinsic = |element| {
                    let cascade = Cascade::for_element(element, &self.rules).ok()?;
                    let value = cascade.get("width")?;
                    (cascade.get("display") == Some("grid")
                        && cascade.get("inline-size").is_none()
                        && cascade.get("block-size").is_none()
                        && matches!(value, "min-content" | "max-content" | "fit-content"))
                    .then(|| value.to_owned())
                };
                let from = intrinsic(old)?;
                let to = intrinsic(new)?;
                if from == to {
                    return None;
                }
                width = Some(to);
            }
        }
        width
    }

    pub fn cascades(&self) -> impl Iterator<Item = Result<Cascade, String>> + '_ {
        self.html
            .root_element()
            .descendants()
            .filter_map(ElementRef::wrap)
            .map(|element| Cascade::for_element(element, &self.rules))
    }

    pub fn before_cascades(&self) -> impl Iterator<Item = Result<Option<Cascade>, String>> + '_ {
        self.html
            .root_element()
            .descendants()
            .filter_map(ElementRef::wrap)
            .map(|element| Cascade::for_before(element, &self.rules))
    }

    pub fn select_indices(&self, selectors: &Selectors) -> Vec<usize> {
        self.html
            .root_element()
            .descendants()
            .filter_map(ElementRef::wrap)
            .enumerate()
            .filter(|(_, element)| selectors.matches(*element))
            .map(|(idx, _)| idx)
            .collect()
    }
}
