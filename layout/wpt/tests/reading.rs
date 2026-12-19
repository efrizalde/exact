//! The converter's reading of a document, written back out as HTML.
//!
//! The same elements, attributes, text and scripts stand in the same places, so
//! the checker selects and visits the same nodes at the same moment. Each
//! element's `style` attribute holds the computed style the converter handed
//! the engine, and no author sheet remains: a sheet keeps only its import of
//! the pinned Ahem face, and a stylesheet link other than that face loses its
//! `href`. The browser replays this beside the original, and a file whose
//! checked boxes differ between the two is refused.

use crate::{
    css,
    document::{Child, Document, AHEM},
};
use std::fmt::Write;

pub const BEFORE_CLASS: &str = "exact-before-";
const VOID: [&str; 6] = ["br", "hr", "img", "input", "link", "meta"];

/// The URL path the reading of `path` is served at, beside the original so
/// that relative references resolve the same.
pub fn path(path: &str) -> String {
    format!("{path}.exact-reading.html")
}

fn escape(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
    out
}

#[derive(Default)]
pub struct Styles {
    pub elements: Vec<String>,
    pub before: Vec<Option<String>>,
}

impl Styles {
    // Only the target's font-size is rewritten by the script. Any other
    // changed declaration (including a resolved calc) would stay frozen
    // at its initial value in the browser reading.
    pub fn replays_resize(&self, updated: &Self, i: usize, direct: bool) -> bool {
        fn other_declarations(css: &str) -> impl Iterator<Item = &str> {
            css.split(';')
                .filter(|decl| !decl.starts_with("font-size:"))
        }
        self.before[i] == updated.before[i]
            && (self.elements[i] == updated.elements[i]
                || (direct
                    && other_declarations(&self.elements[i])
                        .eq(other_declarations(&updated.elements[i]))))
    }
}

pub fn html(doc: &Document<'_>, styles: &Styles) -> String {
    let mut out = String::from("<!DOCTYPE html>");
    let mut extra_style = String::new();
    for (idx, bs) in styles.before.iter().enumerate() {
        if let Some(css) = bs {
            write!(
                extra_style,
                ".{BEFORE_CLASS}{idx}::before{{content:'';{css}}}"
            )
            .unwrap();
        }
    }
    for action in &doc.actions {
        if let crate::mutations::ScriptAction::WidthClass {
            index,
            class,
            width,
        } = action
        {
            // The original width is inline. Only the replacement class overrides it.
            let id = &doc.elements[*index].attrs["id"];
            write!(extra_style, "#{id}.{class}{{width:{width}!important}}").unwrap();
        }
    }
    element(doc, styles, &extra_style, 0, &mut out);
    out
}

fn text_of(doc: &Document<'_>, index: usize) -> String {
    doc.elements[index]
        .children
        .iter()
        .filter_map(|child| match child {
            Child::Text(text) => Some(text.as_str()),
            Child::Element(_) => None,
        })
        .collect()
}

fn element(doc: &Document<'_>, styles: &Styles, extra_style: &str, index: usize, out: &mut String) {
    let node = &doc.elements[index];
    let name = node.name.as_str();
    let stylesheet_link = name == "link"
        && node.attrs.get("rel").is_some_and(|rel| {
            rel.trim_matches(css::space)
                .eq_ignore_ascii_case("stylesheet")
        });
    write!(out, "<{name}").unwrap();
    let has_before = styles.before[index].is_some();
    let mut wrote_class = false;
    for (attribute, value) in &node.attrs {
        if attribute == "style" || (stylesheet_link && attribute == "href" && value != AHEM) {
            continue;
        }
        let attr_out = if name == "svg" && attribute == "viewbox" {
            "viewBox"
        } else {
            attribute.as_str()
        };
        if has_before && attribute == "class" {
            wrote_class = true;
            write!(
                out,
                " class=\"{} {BEFORE_CLASS}{index}\"",
                escape(value, true)
            )
            .unwrap();
        } else {
            write!(out, " {attr_out}=\"{}\"", escape(value, true)).unwrap();
        }
    }
    if has_before && !wrote_class {
        write!(out, " class=\"{BEFORE_CLASS}{index}\"").unwrap();
    }
    if !styles.elements[index].is_empty() {
        write!(out, " style=\"{}\"", escape(&styles.elements[index], true)).unwrap();
    }
    out.push('>');
    if VOID.contains(&name) {
        return;
    }
    match name {
        "style" => {
            // The converter's admission refuses every other import.
            if css::sheet(&text_of(doc, index)).is_ok_and(|(ahem, _)| ahem) {
                write!(out, "@import url({AHEM});").unwrap();
            }
        }
        "script" => out.push_str(&text_of(doc, index)),
        _ => {
            if name == "head" && !extra_style.is_empty() {
                write!(out, "<style>{extra_style}</style>").unwrap();
            }
            if name == "pre"
                && matches!(node.children.first(), Some(Child::Text(text)) if text.starts_with('\n'))
            {
                // The parser drops one newline directly after the start tag.
                out.push('\n');
            }
            for child in &node.children {
                match child {
                    Child::Element(child) => element(doc, styles, extra_style, *child, out),
                    Child::Text(text) => out.push_str(&escape(text, false)),
                }
            }
        }
    }
    write!(out, "</{name}>").unwrap();
}
