//! The document's elements as the kernel's SVG nodes (LLP 1011.001 D2):
//! each tag the compiler lowers an inline `svg` tag to, each attribute the
//! row or prop the compiler gives the same attribute (`contract/lower`'s
//! tag and attribute tables, mirrored here for the file's names), the
//! cascade of a `style` element and a `style=""` folded into the element's
//! attributes, and what a browser drops from a picture dropped with a
//! warning: scripts, animation, links and external references.

use crate::css;
use crate::xml::Event;
use crate::{Document, Error, Natural, SvgOp as Op};
use exact_kernel_style::{NodeType, PropId, PropKind, PropValue, StyleId, StyleProps, StyleValue};
use std::collections::HashMap;

/// Elements past this count are a file no picture needs (D2's bound).
pub const MAX_ELEMENTS: usize = 50_000;
/// Nesting past this depth is a file no picture needs.
pub const MAX_DEPTH: usize = 256;

/// Lower the events of a document to its ops.
pub fn lower(
    events: Vec<Event>,
    observe: &mut dyn FnMut(u32, StyleId, &StyleValue<'_>),
) -> Result<Document, Error> {
    let mut l = Lowerer {
        observe,
        ops: Vec::new(),
        next: 1,
        warnings: Vec::new(),
        sheet: css::Sheet::default(),
        style_work: css::MAX_STYLE_WORK,
        style_applied: css::MAX_STYLE_APPLIED_BYTES,
        elements: 0,
        text: false,
        fonts: Vec::new(),
        font_ids: HashMap::new(),
    };
    // The sheet applies to every element, those before it too: read the
    // whole document's `style` elements first.
    l.read_sheets(&events)?;
    let mut i = 0;
    let mut root = None;
    while i < events.len() {
        match &events[i] {
            Event::Start {
                name, attrs, line, ..
            } => {
                if root.is_some() {
                    return Err(Error::at(*line, "a second root element"));
                }
                if local(name) != "svg" {
                    return Err(Error::at(
                        *line,
                        format!("the root element is `<{name}>`, not `<svg>`"),
                    ));
                }
                let natural = Natural::read(attrs);
                let (id, _) = l.element(&events, &mut i, None, 0, 400)?;
                root = Some((id, natural));
            }
            Event::End { line, .. } => return Err(Error::at(*line, "an end tag at the root")),
            Event::Text(_) => i += 1,
        }
    }
    let Some((svg, natural)) = root else {
        return Err(Error::at(1, "no `<svg>` element"));
    };
    // The svg under a view, the shape every plan has (the kernel's root).
    let view = l.next;
    l.ops.push(Op::CreateView {
        id: view,
        node_type: NodeType::View,
    });
    l.ops.push(Op::SetChildren {
        id: view,
        children: vec![svg],
    });
    l.ops.push(Op::AttachRoot { id: view });
    Ok(Document {
        ops: l.ops,
        root: view,
        svg,
        natural,
        warnings: l.warnings,
        text: l.text,
        fonts: l.fonts,
    })
}

/// A name without its namespace prefix (`svg:path` is `path`); `None` for
/// a foreign prefix (`inkscape:`, `sodipodi:`), which a browser ignores.
fn local(name: &str) -> &str {
    match name.split_once(':') {
        Some(("svg", rest)) => rest,
        Some(_) => "",
        None => name,
    }
}

struct Lowerer<'a> {
    observe: &'a mut dyn FnMut(u32, StyleId, &StyleValue<'_>),
    ops: Vec<Op>,
    next: u32,
    warnings: Vec<String>,
    sheet: css::Sheet,
    style_work: usize,
    style_applied: usize,
    elements: usize,
    text: bool,
    fonts: Vec<Vec<(bool, String)>>,
    font_ids: HashMap<Vec<(bool, String)>, u16>,
}

/// The node type an element lowers to; `None` for one that is skipped
/// whole (with the subtree), with the warning to give.
fn node_type(tag: &str, nested_svg: bool) -> Result<NodeType, Option<&'static str>> {
    let name = match tag {
        "svg" if nested_svg => "SvgViewport",
        "svg" => "Svg",
        "g" | "a" | "switch" => "SvgGroup",
        "path" => "SvgPath",
        "polyline" => "SvgPolyline",
        "polygon" => "SvgPolygon",
        "circle" => "SvgCircle",
        "ellipse" => "SvgEllipse",
        "line" => "SvgLine",
        "rect" => "SvgRect",
        "text" => "SvgText",
        "tspan" => "SvgTSpan",
        "defs" => "SvgDefs",
        "linearGradient" => "SvgLinearGradient",
        "radialGradient" => "SvgRadialGradient",
        "stop" => "SvgStop",
        "use" => "SvgUse",
        "clipPath" => "SvgClipPath",
        "mask" => "SvgMask",
        "pattern" => "SvgPattern",
        "symbol" => "SvgSymbol",
        "marker" => "SvgMarker",
        "filter" => "SvgFilter",
        t if t.starts_with("fe") => "SvgFe",
        // Read elsewhere, nothing a picture draws, or another namespace's:
        // silently skipped, as a browser skips them.
        "" | "title" | "desc" | "metadata" | "style" => return Err(None),
        "script" => return Err(Some("does not run in an image")),
        "animate" | "animateTransform" | "animateMotion" | "set" | "mpath" | "discard" => {
            return Err(Some(
                "animation inside an image is ignored (LLP 1011.001 §3): the still values draw",
            ))
        }
        "image" => {
            return Err(Some(
                "is dropped from an SVG image (an external reference): the file still draws",
            ))
        }
        "foreignObject" => {
            return Err(Some(
                "`foreignObject` renders on the web only (LLP 1055.000 D13)",
            ))
        }
        "textPath" => {
            return Err(Some(
                "`textPath` in an SVG image is not read yet: its text is dropped",
            ))
        }
        "font" | "font-face" | "glyph" | "cursor" | "view" => {
            return Err(Some("has no place in a picture"))
        }
        _ => return Err(Some("is not an SVG element this host draws")),
    };
    Ok(NodeType::from_name(name).unwrap_or_else(|| panic!("the kernel has no node type {name}")))
}

impl Lowerer<'_> {
    fn warn(&mut self, message: impl FnOnce() -> String) {
        if self.warnings.len() < css::MAX_WARNINGS {
            self.warnings.push(message());
        }
    }

    /// The sheet from every `<style>` element's text, whose bytes the
    /// tokenizer has bounded already.
    fn read_sheets(&mut self, events: &[Event]) -> Result<(), Error> {
        let mut i = 0;
        while i < events.len() {
            if let Event::Start {
                name, empty, line, ..
            } = &events[i]
            {
                if local(name) == "style" && !*empty {
                    let mut text = String::new();
                    let mut j = i + 1;
                    while let Some(Event::Text(t)) = events.get(j) {
                        text.push_str(t);
                        j += 1;
                    }
                    let mut dropped = Vec::new();
                    self.sheet
                        .parse(&text, &mut dropped)
                        .map_err(|limit| Error::at(*line, limit.to_string()))?;
                    for selector in dropped {
                        self.warn(|| {
                            format!(
                                "the stylesheet's `{selector}` is not read: an SVG image takes type, class and id selectors with no combinators"
                            )
                        });
                    }
                }
            }
            i += 1;
        }
        Ok(())
    }

    /// Skip the subtree from the start event at `*i`, leaving `*i` past it.
    fn skip(events: &[Event], i: &mut usize) {
        let mut depth = 0usize;
        loop {
            match &events[*i] {
                Event::Start { empty, .. } => {
                    *i += 1;
                    if !*empty {
                        depth += 1;
                    }
                }
                Event::End { .. } => {
                    *i += 1;
                    depth -= 1;
                }
                Event::Text(_) => *i += 1,
            }
            if depth == 0 {
                return;
            }
        }
    }

    /// Lower the element whose start event is at `*i`, leaving `*i` past
    /// its end; its node id and whether its conditions pass.
    fn element(
        &mut self,
        events: &[Event],
        i: &mut usize,
        parent: Option<&str>,
        depth: usize,
        inherited_weight: u16,
    ) -> Result<(u32, bool), Error> {
        let Event::Start {
            name,
            attrs,
            empty,
            line,
        } = &events[*i]
        else {
            unreachable!("element starts at a start event");
        };
        if depth > MAX_DEPTH {
            return Err(Error::at(
                *line,
                format!("elements nested deeper than {MAX_DEPTH}"),
            ));
        }
        self.elements += 1;
        if self.elements > MAX_ELEMENTS {
            return Err(Error::at(
                *line,
                format!("more than {MAX_ELEMENTS} elements"),
            ));
        }
        let tag = local(name).to_string();
        let nested_svg = tag == "svg" && parent.is_some();
        let node_type = match node_type(&tag, nested_svg) {
            Ok(t) => t,
            Err(why) => {
                if let Some(why) = why {
                    self.warn(|| format!("line {line}: `<{name}>` {why}"));
                }
                Self::skip(events, i);
                return Ok((0, false));
            }
        };
        // No user languages reach this loader, so `systemLanguage` cannot match.
        let conditional = matches!(
            node_type,
            NodeType::Svg
                | NodeType::SvgViewport
                | NodeType::SvgGroup
                | NodeType::SvgPath
                | NodeType::SvgPolyline
                | NodeType::SvgPolygon
                | NodeType::SvgCircle
                | NodeType::SvgEllipse
                | NodeType::SvgLine
                | NodeType::SvgRect
                | NodeType::SvgText
                | NodeType::SvgTSpan
                | NodeType::SvgDefs
                | NodeType::SvgUse
                | NodeType::SvgMask
                | NodeType::SvgPattern
                | NodeType::SvgSymbol
        );
        let excluded = conditional
            && attrs
                .iter()
                .any(|(name, _)| matches!(name.as_str(), "requiredExtensions" | "systemLanguage"));
        let id = self.next;
        self.next += 1;
        // Keep excluded subtrees as definitions so their descendants remain
        // reference targets without inheriting the ancestor's condition.
        let node_type = if excluded && parent.is_some() {
            NodeType::SvgDefs
        } else {
            node_type
        };
        self.ops.push(Op::CreateView { id, node_type });
        if excluded && parent.is_none() {
            // Nothing in this image can draw, but its natural size still applies.
            Self::skip(events, i);
            return Ok((id, false));
        }
        if tag == "text" || tag == "tspan" {
            self.text = true;
        }
        let in_text = tag == "text" || tag == "tspan";
        let is_fe = tag.starts_with("fe");
        let weight = self.attributes(id, &tag, attrs, inherited_weight, *line)?;
        if is_fe {
            self.ops.push(Op::SetProp {
                id,
                prop: PropId::from_name("fe").expect("the kernel has the fe prop"),
                value: PropValue::Str(tag.as_str().into()),
            });
        }
        let empty = *empty;
        *i += 1;
        let mut children = Vec::new();
        let mut text = String::new();
        if !empty {
            let switched = tag == "switch";
            let mut taken = false;
            loop {
                match &events[*i] {
                    Event::End { .. } => {
                        *i += 1;
                        break;
                    }
                    Event::Text(t) => {
                        if in_text {
                            text.push_str(t);
                        }
                        *i += 1;
                    }
                    Event::Start { attrs, .. } => {
                        // `switch`: the first child whose conditions pass
                        // draws (SVG 2 §5.6). Feature requirements cannot be
                        // evaluated here, so they select the fallback.
                        if switched
                            && (taken || attrs.iter().any(|(name, _)| name == "requiredFeatures"))
                        {
                            Self::skip(events, i);
                            continue;
                        }
                        if !text.is_empty() {
                            children.push(self.text_child(std::mem::take(&mut text), *line)?);
                        }
                        let (child, passes) =
                            self.element(events, i, Some(&tag), depth + 1, weight)?;
                        if child != 0 {
                            children.push(child);
                            taken |= passes;
                        }
                    }
                }
            }
        }
        if !text.is_empty() {
            if children.is_empty() {
                self.ops.push(Op::SetProp {
                    id,
                    prop: PropId::Text,
                    value: PropValue::Str(text.into()),
                });
            } else {
                children.push(self.text_child(text, *line)?);
            }
        }
        if !children.is_empty() {
            self.ops.push(Op::SetChildren { id, children });
        }
        Ok((id, !excluded))
    }

    fn text_child(&mut self, text: String, line: usize) -> Result<u32, Error> {
        self.elements += 1;
        if self.elements > MAX_ELEMENTS {
            return Err(Error::at(
                line,
                format!("more than {MAX_ELEMENTS} elements"),
            ));
        }
        let id = self.next;
        self.next += 1;
        self.ops.push(Op::CreateView {
            id,
            node_type: NodeType::SvgTSpan,
        });
        self.ops.push(Op::SetProp {
            id,
            prop: PropId::Text,
            value: PropValue::Str(text.into()),
        });
        Ok(id)
    }

    /// The element's attributes, cascaded: presentation attributes, then the
    /// sheet's matching rules, then `style=""`, each later one overriding.
    fn attributes(
        &mut self,
        id: u32,
        tag: &str,
        attrs: &[(String, String)],
        inherited_weight: u16,
        line: usize,
    ) -> Result<u16, Error> {
        let mut merged: Vec<(String, String)> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut put = |name: String, value: String| {
            if !index.is_empty() {
                if let Some(&at) = index.get(&name) {
                    merged[at].1 = value;
                } else {
                    let at = merged.len();
                    index.insert(name.clone(), at);
                    merged.push((name, value));
                }
            } else if let Some(slot) = merged.iter_mut().find(|(n, _)| *n == name) {
                slot.1 = value;
            } else {
                merged.push((name, value));
                if merged.len() == 16 {
                    index.reserve(32);
                    for (at, (k, _)) in merged.iter().enumerate() {
                        index.insert(k.clone(), at);
                    }
                }
            }
        };
        let mut style_attr = None;
        let mut class = None;
        let mut element_id = None;
        for (name, value) in attrs {
            let key = match name.as_str() {
                "xlink:href" => "href",
                n if n.starts_with("xmlns") => continue,
                "xml:space" | "xml:lang" | "xml:base" => continue,
                n => {
                    if n.contains(':') {
                        continue;
                    }
                    n
                }
            };
            match key {
                "style" => style_attr = Some(value.clone()),
                "class" => class = Some(value.clone()),
                "id" => {
                    element_id = Some(value.clone());
                    put("id".into(), value.clone());
                }
                _ => put(key.into(), value.clone()),
            }
        }
        let classes: Vec<&str> = class
            .as_deref()
            .map(|c| c.split_whitespace().collect())
            .unwrap_or_default();
        let matched = (self.sheet)
            .matching(tag, element_id.as_deref(), &classes, &mut self.style_work)
            .map_err(|limit| Error::at(line, limit.to_string()))?;
        let winners = self.sheet.winners(&matched);
        css::charge_applied(&winners, &mut self.style_applied)
            .map_err(|limit| Error::at(line, limit.to_string()))?;
        for (name, value) in winners {
            put(name.to_owned(), value.to_owned());
        }
        if let Some(style) = &style_attr {
            for (name, value) in css::declarations(style) {
                put(name, value);
            }
        }
        let mut patch = StyleProps::default();
        let mut styled = false;
        for (name, value) in merged {
            if name == "font-weight" {
                let keyword = value.trim().to_ascii_lowercase();
                if matches!(keyword.as_str(), "bolder" | "lighter") {
                    self.ops.push(Op::SetProp {
                        id,
                        prop: PropId::SvgRelativeFontWeight,
                        value: PropValue::Str(keyword.into()),
                    });
                }
            }
            let value = crate::values::presentation(&name, &value, inherited_weight);
            if name == "font-family" {
                if let Some(family) = crate::values::families(&value) {
                    let index = *self.font_ids.entry(family.clone()).or_insert_with(|| {
                        let index = (self.fonts.len() + 8) as u16;
                        self.fonts.push(family);
                        index
                    });
                    let _ = patch
                        .set_dynamic(StyleId::FontFamily, &StyleValue::Number(f64::from(index)));
                    styled = true;
                    continue;
                }
                if !StyleValue::text_unsets(&value, StyleId::FontFamily)
                    && !value.eq_ignore_ascii_case("initial")
                {
                    self.warn(|| {
                        format!(
                            "`font-family=\"{}\"` on `<{tag}>` is not a font family list",
                            clip(&StyleValue::Text(value.clone()))
                        )
                    });
                    continue;
                }
            }
            match self.attribute(
                tag,
                &name,
                &value,
                matches!(tag, "text" | "tspan"),
                tag.starts_with("fe"),
            ) {
                Attr::Prop(prop, value) => self.ops.push(Op::SetProp { id, prop, value }),
                Attr::Style(row, value) => match patch.set_dynamic(row, &value) {
                    Ok(()) => {
                        (self.observe)(id, row, &value);
                        styled = true;
                    }
                    // A unitless number where the row's grammar wants a
                    // length (`stroke-width="0.5"`): SVG's user units.
                    Err(_)
                        if matches!(&value, StyleValue::Text(t) if exact_num::parse_f64(t).is_ok_and(f64::is_finite))
                            && patch
                                .set_dynamic(
                                    row,
                                    &StyleValue::Number(
                                        exact_num::parse_f64(value_text(&value)).unwrap_or(0.0),
                                    ),
                                )
                                .is_ok() =>
                    {
                        let n = exact_num::parse_f64(value_text(&value)).unwrap();
                        (self.observe)(id, row, &StyleValue::Number(n));
                        styled = true
                    }
                    Err(_) => self.warn(|| {
                        format!(
                            "`{name}=\"{}\"` on `<{tag}>` is not a value the row takes",
                            clip(&value)
                        )
                    }),
                },
                Attr::Ignored => {}
                Attr::ExternalReference => self.warn(|| {
                    format!(
                        "`{name}` on `<{tag}>` is an external reference and is dropped from an SVG image"
                    )
                }),
                Attr::Unknown => self.warn(|| {
                    format!("`{name}` on `<{tag}>` is not an attribute this host draws")
                }),
            }
        }
        if tag == "svg" || tag == "symbol" || tag == "marker" {
            // The tag's fixed rows, as the compiler sets them: these
            // viewports clip to their box.
            for row in ["overflow_x", "overflow_y"] {
                let _ = patch.set_dynamic(
                    StyleId::from_name(row).expect("overflow rows"),
                    &StyleValue::Text("hidden".into()),
                );
            }
            styled = true;
        }
        let weight = if patch.mask.has(StyleId::FontWeight) {
            patch.font_weight
        } else {
            inherited_weight
        };
        if styled {
            self.ops.push(Op::SetStyle {
                id,
                patch: Box::new(patch),
            });
        }
        Ok(weight)
    }

    /// One attribute as the kernel takes it.
    fn attribute(&self, tag: &str, name: &str, value: &str, in_text: bool, is_fe: bool) -> Attr {
        let value = value.trim();
        // The compiler's renames: a text's positions and a primitive's own
        // numbers are props under other names, since the plain names are rows.
        let name = if in_text {
            match name {
                "x" => "textX",
                "y" => "textY",
                "dx" => "textDx",
                "dy" => "textDy",
                n => n,
            }
        } else if is_fe {
            let light = tag.ends_with("Light");
            match name {
                "dx" => "feDx",
                "dy" => "feDy",
                "scale" => "feScale",
                "radius" => "feRadius",
                "order" => "feOrder",
                "x" if light => "lightX",
                "y" if light => "lightY",
                "z" if light => "lightZ",
                n => n,
            }
        } else {
            name
        };
        if matches!(
            name,
            "requiredExtensions"
                | "requiredFeatures"
                | "systemLanguage"
                | "version"
                | "baseProfile"
                | "xml:space"
                | "lang"
                | "tabindex"
                | "role"
                | "focusable"
                | "aria-hidden"
                | "aria-label"
                | "data-name"
                | "externalResourcesRequired"
                | "class"
        ) {
            return Attr::Ignored;
        }
        if name == "href" {
            // A reference into this file; anything else is external and
            // dropped, as a browser drops it from a picture.
            return if value.starts_with('#') {
                Attr::Prop(
                    PropId::from_name("href").expect("href"),
                    PropValue::Str(value.into()),
                )
            } else if value.is_empty() {
                Attr::Ignored
            } else {
                Attr::ExternalReference
            };
        }
        if let Some(prop) = PropId::from_name(name) {
            let value = match prop.kind() {
                PropKind::Str => PropValue::Str(value.into()),
                PropKind::Float => match exact_num::parse_f64(value) {
                    Ok(n) if n.is_finite() => PropValue::Float(n),
                    _ => return Attr::Unknown,
                },
                PropKind::Int => match value.parse::<i64>() {
                    Ok(n) => PropValue::Int(n),
                    Err(_) => return Attr::Unknown,
                },
                PropKind::Bool => PropValue::Bool(value == "true"),
            };
            return Attr::Prop(prop, value);
        }
        let field = match name {
            "color" => "text_color".to_string(),
            "mask" => "svg_mask".to_string(),
            n => n.replace('-', "_"),
        };
        let Some(row) = StyleId::from_name(&field) else {
            return Attr::Unknown;
        };
        // A geometry attribute is a unitless number (`y="46"`), which the
        // row's CSS grammar would refuse; a percentage is its own value.
        let geometry = matches!(
            name,
            "x" | "y" | "rx" | "ry" | "cx" | "cy" | "r" | "width" | "height"
        );
        if geometry {
            if let Ok(n) = exact_num::parse_f64(value) {
                if n.is_finite() {
                    return Attr::Style(row, StyleValue::Number(n));
                }
            }
            if let Some(p) = value
                .strip_suffix('%')
                .and_then(|p| exact_num::parse_f64(p.trim()).ok())
            {
                return Attr::Style(row, StyleValue::Percent(p));
            }
        }
        Attr::Style(row, StyleValue::Text(value.to_string().into()))
    }
}

enum Attr {
    Prop(PropId, PropValue),
    Style(StyleId, StyleValue<'static>),
    Ignored,
    ExternalReference,
    Unknown,
}

fn value_text<'v>(value: &'v StyleValue<'_>) -> &'v str {
    match value {
        StyleValue::Text(t) => t,
        _ => "",
    }
}

fn clip(value: &StyleValue<'_>) -> String {
    let text = match value {
        StyleValue::Text(t) => t.to_string(),
        StyleValue::Number(n) => n.to_string(),
        StyleValue::Percent(p) => format!("{p}%"),
        StyleValue::Auto => "auto".into(),
        StyleValue::Vec2(a, b) => format!("{a} {b}"),
    };
    // By characters: a byte slice inside one (a CJK family name) panicked,
    // and the release profile aborts on a panic.
    match text.char_indices().nth(40) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}
