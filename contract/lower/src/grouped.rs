//! A grouped list (LLP 1084): `list listStyle="inset-grouped"`. Its children are `section`s; a
//! section's leading `header` and trailing `footer` are its texts and everything between them
//! its rows. Contract checks that shape and writes the list's look as a user-agent sheet:
//! rows prepended to the author's, so a class or an attribute of the author's replaces any of
//! them. The web, macOS and Linux draw that sheet; iOS draws the platform's own list over the
//! same nodes (`GroupedListIOS.swift`). The sheet holds no number of a platform's look (LLP
//! 1115.002 D6, D8.4): each is a metric of the kernel's schema (`metrics`, a column a
//! platform), named here and read by the kernel as its value on the platform the plan runs
//! on. So one plan is UIKit's measured list where a host paints it as iOS has it (52-point
//! rows in 26-point cards) and grouped `Form` on the Mac (36-point rows in 10-point cards, at
//! most 704 points wide). What stays written here is the sheet's structure: which box is a
//! flex row, which part grows, which row is separated. A row spans its card and is
//! `border-box`, the platform's insets its padding (LLP 1084 D7), so a row as wide as its
//! card stays inside it. The separator under a row is no border but the platform's
//! decoration, which the sheet asks for (`groupedRowSeparator`) and each host draws
//! (`Kernel::grouped_separator`, the web's page sheet).

pub(crate) mod actions;
mod cell;
mod inputs;
mod lines;
mod messages;
pub(crate) use messages::folds;
mod native;
pub(crate) mod shadow;
mod title;
mod value;

use cell::{lines as cell_lines, one_line, stacks, standard, text_stack};
use inputs::{column_row, field_beside_label, field_kind, hidden, switch, text_field, Field};
use native::native_row;
pub(crate) use native::{margins_said, native_rows};
use value::{grows, sized};

use crate::{err, swipe_rows, tags, LowerError};
use contract_syntax::{Attr, Expanded, Expr, Node, Owner, Span, TemplatePart};
use exact_kernel_style::StyleId;
use std::collections::HashSet;

/// Every `(tag, arm)` that owns a lifted state, resource or mutation, each
/// lowered in its arm's scope (`arm_scopes`).
pub(crate) fn declaration_arms(ex: &Expanded) -> HashSet<(u32, u8)> {
    let mut out = HashSet::new();
    for owner in ex
        .owners
        .iter()
        .chain(ex.requests.values().map(|(owner, _)| owner))
    {
        if let Owner::Arm { tag, arm } = *owner {
            out.insert((tag, arm));
        }
    }
    out
}

/// `listStyle`'s names (D2), UIKit's three list appearances.
pub(crate) const STYLES: &[&str] = &["inset-grouped", "grouped", "plain"];

/// The colours the sheet writes that are one role on every platform (LLP
/// 1095 D2, LLP 1115 §3, LLP 1115.000 D3.1): its labels. The ones a
/// platform chooses (the ground, a card's fill, the separator, a header's
/// ink, a destructive row's, a symbol's and a checkmark's tint, which in
/// UIKit's list is `AccentColor`: the nearest `accent-color` or else the
/// platform's tint) are metrics. No row of the sheet is written (LLP
/// 1115.000 D2), so a host that draws the platform's own list reads each as
/// unsaid (`kernel/src/grouped.rs`): the values have no second copy.
const LABEL: &str = "-exact-label";
const SECONDARY: &str = "-exact-secondary-label";
const TERTIARY: &str = "-exact-tertiary-label";

/// The sizes the sheet writes are text styles (LLP 1115 D3, LLP 1115.000
/// D3.3), so its text follows the root font size as a hand-built list's
/// follows the platform's body size: a row and a header at the body style
/// (17 on iOS at the default size, 13 on the Mac, 16 on the web), a second
/// line at the subheadline (15, 11, 14). A footer's is the platform's choice
/// of style, a metric.
const BODY: &str = "-exact-body";
const SUBHEADLINE: &str = "-exact-subheadline";

use crate::metrics::grouped as metric;
use actions::{action_cell, disclosure};
use lines::{stack_lines, stack_of_lines};
use title::{title_button, title_face};

/// The style a grouped list's attributes ask for: `None` for any other
/// element, and for a `list` of its author's own rows (`listStyle="none"`).
/// `listStyle` is a literal on `list` (it decides what the node is); a list's
/// `appearance` is no projection choice and is refused, naming `listStyle`.
pub(crate) fn style(tag: &str, attrs: &[Attr]) -> Result<Option<&'static str>, LowerError> {
    if tag == "list" {
        if let Some(a) = attrs.iter().rev().find(|a| a.name == "appearance") {
            let written = match &a.value {
                Expr::Str(v, _) => format!("`appearance=\"{v}\"`"),
                _ => "`appearance`".to_string(),
            };
            return err(
                "lower-grouped-list",
                format!("{written} on a `list`: a list's rows are chosen by `listStyle`, not `appearance`; write `listStyle=\"none\"` for rows of your own drawing, or `listStyle=\"inset-grouped\"` (`\"grouped\"`, `\"plain\"`) for a grouped list"),
                a.span,
            );
        }
    }
    let Some(named) = attrs.iter().rev().find(|a| a.name == "listStyle") else {
        return Ok(None);
    };
    if tag != "list" {
        return err(
            "lower-grouped-list",
            "`listStyle` chooses a `list`'s rows: write `list listStyle=\"inset-grouped\"`, `\"grouped\"`, `\"plain\"` or `\"none\"`",
            named.span,
        );
    }
    let named_style = match &named.value {
        Expr::Str(v, _) => v.as_str(),
        _ => {
            return err(
                "lower-grouped-list",
                "`listStyle` is a literal: the sheet Contract writes for the other hosts is chosen when the view compiles",
                named.span,
            )
        }
    };
    if named_style == "none" {
        return Ok(None);
    }
    if let Some(a) = attrs
        .iter()
        .find(|a| a.name == "virtualized" && !matches!(a.value, Expr::Bool(false, _)))
    {
        return err(
            "lower-grouped-list",
            "a grouped list builds every row (a settings screen, not a feed); it is never `virtualized`",
            a.span,
        );
    }
    match STYLES.iter().find(|s| **s == named_style) {
        Some(s) => Ok(Some(s)),
        None => err(
            "lower-grouped-list",
            format!(
                "`listStyle=\"{named_style}\"` is not a list style; styles: {}, or `none` for rows of your own drawing",
                STYLES.join(", ")
            ),
            named.span,
        ),
    }
}

/// A sheet row's name mark: the lowering takes marked rows out before an
/// element's classes and puts them under them (`split`), so a class, like an
/// attribute, replaces the sheet. No authored name can carry it.
pub(crate) const MARK: &str = "ua:";
const BUTTON_CONTEXT: &str = "ua:button-context";
const SEPARATED: &str = "ua:grouped-row-separator";

/// Whether the sheet asks for the platform's separator under this row: the
/// lowering sets `groupedRowSeparator`, which no author can write.
pub(crate) fn row_separator(attrs: &[Attr]) -> bool {
    attrs.iter().any(|a| a.name == SEPARATED)
}

/// Rows and their detail accessories belong to the grouped list's press
/// face, unless the author explicitly requests a native button (LLP 1104 D2).
pub(crate) fn button_context(attrs: &[Attr]) -> Option<&str> {
    attrs.iter().find_map(|a| match (&*a.name, &a.value) {
        (BUTTON_CONTEXT, Expr::Str(context, _)) => Some(context.as_str()),
        _ => None,
    })
}

fn attr(name: &str, value: Expr, span: Span) -> Attr {
    Attr {
        name: format!("{MARK}{name}"),
        value,
        span,
        written: crate::IMPLIED,
    }
}

/// Remove the grouped-row sheet from a native button's face (LLP 1069.011 D5).
pub(crate) fn unsheet(children: &[Node]) -> Option<Vec<Node>> {
    fn strip(node: &mut Node) {
        if let Node::Element { attrs, .. } = node {
            attrs.retain(|a| !a.name.starts_with(MARK));
        }
        for list in node.child_lists_mut() {
            list.iter_mut().for_each(strip);
        }
    }
    let marked = Node::walk(children).any(|node| {
        matches!(node, Node::Element { attrs, .. } if attrs.iter().any(|a| a.name.starts_with(MARK)))
    });
    marked.then(|| {
        let mut children = children.to_vec();
        children.iter_mut().for_each(strip);
        children
    })
}

/// An element's sheet rows, unmarked, and its other attributes when it has
/// any sheet rows.
pub(crate) fn split(attrs: &[Attr]) -> (Vec<Attr>, Option<Vec<Attr>>) {
    if !attrs.iter().any(|a| a.name.starts_with(MARK)) {
        return (Vec::new(), None);
    }
    let (sheet, rest): (Vec<Attr>, Vec<Attr>) = attrs
        .iter()
        .cloned()
        .partition(|a| a.name.starts_with(MARK));
    let sheet = sheet
        .into_iter()
        .filter(|a| ![BUTTON_CONTEXT, SEPARATED, actions::ACTION_MARK].contains(&a.name.as_str()))
        .map(|a| Attr {
            name: a.name[MARK.len()..].to_owned(),
            ..a
        })
        .collect();
    (sheet, Some(rest))
}
fn s(name: &str, value: &str, span: Span) -> Attr {
    attr(name, Expr::Str(value.into(), span), span)
}
fn n(name: &str, value: f64, span: Span) -> Attr {
    attr(name, Expr::Number(value, span), span)
}
/// Row `name` at the metric `metric`.
fn m(name: &str, metric_name: &str, span: Span) -> Attr {
    s(name, &metric(metric_name), span)
}
/// The metric `metric_name` as a value.
fn mv(metric_name: &str, span: Span) -> Expr {
    Expr::Str(metric(metric_name), span)
}

// A computed fit can change after launch. Already cleared sides read zero.
pub(crate) fn may_cover_viewport(roots: &[Node]) -> bool {
    let Some(Node::Element { attrs, .. }) = roots.first() else {
        return false;
    };
    attrs.iter().any(|a| match (a.name.as_str(), &a.value) {
        ("viewport-fit", Expr::Str(value, _)) => value == "cover",
        ("viewport-fit", _) => true,
        _ => false,
    })
}

/// The list's own sheet, before its author's rows; `listStyle` is always
/// written, so a host finds a grouped list by its prop.
pub(crate) fn list_rows(style: &'static str, span: Span, cover: bool, attrs: &[Attr]) -> Vec<Attr> {
    let ground = if style == "plain" {
        "ground-plain"
    } else {
        "ground"
    };
    let mut sheet = vec![
        m("background-color", ground, span),
        s("listStyle", style, span),
    ];
    if cover {
        sheet.extend(side_rows(attrs, &[], span));
    }
    split(&sheet).0
}

/// A direct projection wins. Otherwise a class choice supplies a
/// literal projection only when the two arms agree.
pub(crate) fn grouped_choice(attrs: &[Attr], a: &[Attr], b: &[Attr]) -> Result<bool, LowerError> {
    if attrs.iter().any(|attr| attr.name == "listStyle") {
        return Ok(style("list", attrs)?.is_some());
    }
    let first = style("list", a)?;
    Ok(first.is_some() && first == style("list", b)?)
}

pub(crate) fn side_rows(attrs: &[Attr], class: &[Attr], span: Span) -> Vec<Attr> {
    let mut sheet = Vec::new();
    // Leaving both sides to scroll insets gives full-width rows sideways travel.
    let rows: Vec<_> = attrs.iter().chain(class).flat_map(tags::rows).collect();
    let left = !rows.contains(&StyleId::PaddingLeft);
    let right = !rows.contains(&StyleId::PaddingRight);
    let sized = rows
        .iter()
        .any(|row| matches!(row, StyleId::Width | StyleId::MinWidth | StyleId::MaxWidth));
    if (left || right) && sized && !rows.contains(&StyleId::BoxSizing) {
        sheet.push(s("box-sizing", "border-box", span));
    }
    if left {
        sheet.push(s(
            "padding-left",
            "var(--exact-safe-area-inset-left, 0px)",
            span,
        ));
    }
    if right {
        sheet.push(s(
            "padding-right",
            "var(--exact-safe-area-inset-right, 0px)",
            span,
        ));
    }
    sheet
}

impl crate::Lowerer<'_> {
    pub(crate) fn class_with_sides(
        &self,
        attrs: &[Attr],
        class: &[Attr],
        span: Span,
    ) -> Result<Vec<Attr>, LowerError> {
        let mut rows = split(&side_rows(attrs, class, span)).0;
        for a in class
            .iter()
            .filter(|a| !attrs.iter().any(|own| own.name == a.name))
        {
            if !matches!(
                a.name.as_str(),
                "padding" | "padding-inline" | "padding-block"
            ) {
                rows.push(a.clone());
                continue;
            }
            // Derived classes allow expressions. Validate before projecting a
            // single computed length onto each side, as attribute lowering does.
            crate::shorthands::computed_list(&a.name, &a.value, &|f| {
                self.fns.get(f).map(|(_, body)| *body)
            })?;
            let values = crate::shorthands::sides(&a.name, &a.value)?;
            let names = crate::shorthands::longhands(&a.name);
            for (i, name) in names.into_iter().enumerate() {
                let value = values.as_ref().map_or(&a.value, |v| &v[i]).clone();
                rows.push(Attr {
                    name,
                    value,
                    ..a.clone()
                });
            }
        }
        Ok(rows)
    }
}

type ResolveClassRows<'a> = dyn Fn(&[Attr]) -> Result<Option<(String, Vec<Attr>)>, LowerError> + 'a;

/// Finds the rows a node's `class` gives it (`Lowerer::class_rows`),
/// and filters inherited dials before admission and cell checks.
#[derive(Clone, Copy)]
pub(crate) struct ClassRows<'a> {
    pub(crate) rows: &'a ResolveClassRows<'a>,
    pub(crate) without_inherited: &'a dyn Fn(&[Attr]) -> Option<Vec<Attr>>,
    pub(crate) cx: Option<&'a crate::cx::LowerCx>,
}

impl ClassRows<'_> {
    pub(crate) fn expand(&self, attrs: &[Attr]) -> Result<Option<(String, Vec<Attr>)>, LowerError> {
        (self.rows)(attrs)
    }

    pub(crate) fn own<'a>(&self, attrs: &'a [Attr]) -> std::borrow::Cow<'a, [Attr]> {
        match (self.without_inherited)(attrs) {
            Some(kept) => std::borrow::Cow::Owned(kept),
            None => std::borrow::Cow::Borrowed(attrs),
        }
    }
}

/// The list's children with the sheet written into them: each `section`'s
/// header, footer and rows, its rows wrapped in one `column` (the rounded
/// group the web draws; UIKit's section). `class` finds the rows a section's
/// `class` gives it.
pub(crate) fn sections(
    style: &'static str,
    children: &[Node],
    class: ClassRows<'_>,
    declaration_arms: &HashSet<(u32, u8)>,
) -> Result<Vec<Node>, LowerError> {
    children
        .iter()
        .enumerate()
        .map(|(i, child)| {
            // Only a section written first: one under control flow may
            // share its body with others, or come after nothing.
            let first = i == 0 && matches!(child, Node::Element { .. });
            over(child, &mut |node| {
                section(style, node, first, class, declaration_arms)
            })
        })
        .collect()
}

/// `node` with `f` applied to each element it is or holds through `if`,
/// `for` and `match`.
use cell::{over, stray_label, Stray};

fn is(node: &Node, name: &str) -> bool {
    matches!(node, Node::Element { tag, .. } if tag == name)
}

/// Whether a section's `display` only shows or hides it: `"block"` or
/// `"none"`, written or chosen between, or unset (the side of a class choice
/// that sets none).
fn shown_or_hidden(value: &Expr) -> bool {
    match value {
        Expr::Str(v, _) => v == "block" || v == "none",
        Expr::None(_) => true,
        Expr::Ternary(_, yes, no, _) => shown_or_hidden(yes) && shown_or_hidden(no),
        Expr::Let { body, .. } => shown_or_hidden(body),
        _ => false,
    }
}

fn section(
    style: &'static str,
    node: &Node,
    first: bool,
    class: ClassRows<'_>,
    declaration_arms: &HashSet<(u32, u8)>,
) -> Result<Node, LowerError> {
    let Node::Element {
        tag,
        positional,
        attrs,
        children,
        span,
        instance,
    } = node
    else {
        unreachable!("`over` passes elements")
    };
    let span = *span;
    if tag != "section" {
        return err(
            "lower-grouped-list",
            format!("a grouped list holds `section`s, not `{tag}`: put rows in a `section`"),
            span,
        );
    }
    // LLP 1116.017 D3, before the label's check: copied only when one folds.
    let fold = |c: &Node| {
        (is(c, "header") || is(c, "footer"))
            .then(|| messages::fold_label(c, declaration_arms))
            .flatten()
    };
    let folded: Option<Vec<Node>> = children.iter().any(|c| fold(c).is_some()).then(|| {
        children
            .iter()
            .map(|c| fold(c).unwrap_or_else(|| c.clone()))
            .collect()
    });
    let children = folded.as_ref().unwrap_or(children);
    let head = children.iter().take_while(|c| is(c, "header")).count();
    let tail = children[head..]
        .iter()
        .rev()
        .take_while(|c| is(c, "footer"))
        .count();
    if head > 1 || tail > 1 {
        return err(
            "lower-grouped-list",
            "a section has at most one `header` and one `footer`",
            span,
        );
    }
    let rows = &children[head..children.len() - tail];
    if let Some(stray) = rows.iter().find_map(stray_label) {
        return err(
            "lower-grouped-list",
            messages::stray_message(&stray),
            stray.span,
        );
    }
    // UIKit draws a header or footer as one text.
    for label in children[..head]
        .iter()
        .chain(&children[children.len() - tail..])
    {
        if let Node::Element {
            tag,
            children,
            span,
            ..
        } = label
        {
            if !messages::text_label(children) {
                let message = messages::label(tag, children);
                return err("lower-grouped-list", message, *span);
            }
        }
    }
    // The space around a section is the platform's: UIKit opens an inset or
    // grouped list whose first section has no header with a deeper gap and
    // leaves none beside a header or a footer, whose own padding is the
    // space; the Mac's form spaces a header and a footer by the section. A
    // plain list's sections meet.
    let plain = style == "plain";
    let mut sheet = if plain {
        vec![n("margin-top", 0.0, span), n("margin-bottom", 0.0, span)]
    } else {
        let top = match (head == 1, first) {
            (true, true) => "section-top-header-first",
            (true, false) => "section-top-header",
            (false, true) => "section-top-first",
            (false, false) => "section-top",
        };
        let bottom = if tail == 1 {
            "section-bottom-footer"
        } else {
            "section-bottom"
        };
        vec![
            m("margin-top", top, span),
            m("margin-bottom", bottom, span),
            // Where a platform's form has a widest (the Mac's, centred),
            // the section is that wide at most; no row elsewhere.
            m("width", "section-width", span),
            m("max-width", "section-max-width", span),
            m("margin-left", "section-margin-inline", span),
            m("margin-right", "section-margin-inline", span),
        ]
    };
    // `background-color="transparent"` on a section drops its card (§6.2), as
    // Signal's profile and conversation headers sit on the list's background
    // (UIKit's clear cell background). Only that literal: a coloured card or
    // a class's background would draw differently on iOS, which keeps the
    // system's card.
    let own = class.own(attrs);
    let mut cardless = false;
    for a in own.iter().filter(|a| a.name == "background-color") {
        match &a.value {
            Expr::Str(v, _) if v == "transparent" => cardless = true,
            _ => {
                return err(
                    "lower-grouped-list",
                    "a section's `background-color` is the literal `\"transparent\"`, which drops its card; the system draws the card otherwise",
                    a.span,
                )
            }
        }
    }
    if cardless {
        if let Some(c) = own.iter().find(|a| a.name == "class") {
            return err(
                "lower-grouped-list",
                "a section without its card takes no `class`: a class's background would show through",
                c.span,
            );
        }
    }
    // The platform lays a section out: UIKit's list draws its rows one
    // under another across the card, whatever the kernel would make of a
    // section laid out otherwise. What it draws of the section's own layout
    // is the space above and below it and whether it shows; its text styles
    // reach the rows as they do in any box.
    let classed = class
        .expand(&own)?
        .map(|(_, rows)| rows)
        .unwrap_or_default();
    let authored: Vec<_> = classed.iter().chain(own.iter()).cloned().collect();
    let shadows: Vec<_> = authored.iter().filter(|a| shadow::is_shadow(a)).collect();
    if cardless && !shadows.is_empty() {
        return err(
            "lower-grouped-list",
            "a section without its card takes no `box-shadow`: the shadow belongs to the card",
            shadows[0].span,
        );
    }
    let drawn = |a: &Attr, row: &StyleId| match row {
        StyleId::MarginTop | StyleId::MarginBottom => true,
        StyleId::Display => shown_or_hidden(&a.value),
        _ => !row.affects_layout() || row.affects_text() || row.inherited(),
    };
    if let Some(a) = own
        .iter()
        .chain(&classed)
        .find(|a| !tags::rows(a).iter().all(|row| drawn(a, row)))
    {
        return err(
            "lower-grouped-list",
            format!(
                "a grouped list's section is laid out by the platform, its rows one under another across the card, so its `{}` would place the rows where the native list cannot draw them; a section takes only `margin-top`, `margin-bottom` and `display=\"none\"` of its own layout: leave the rest to the list, or lay the rows out in a `column` of your own",
                a.name
            ),
            a.span,
        );
    }
    sheet.extend(
        attrs
            .iter()
            .filter(|a| a.name != "background-color")
            .filter(|a| !shadow::moves_to_card(a))
            .map(|a| {
                if !shadows.is_empty() && a.name == "transition" {
                    shadow::transition(a, false)
                } else {
                    a.clone()
                }
            }),
    );
    sheet.push(shadow::mark(false, span));
    let label = |node: &Node, footer: bool| -> Node {
        let Node::Element {
            tag,
            positional,
            attrs,
            children,
            span,
            instance,
        } = node
        else {
            unreachable!("a header or footer is an element")
        };
        let span = *span;
        let edge = match style {
            "inset-grouped" => "label-inset",
            "grouped" => "label-inset-edge",
            _ => "label-inset-plain",
        };
        let mut rows = vec![
            s("box-sizing", "border-box", span),
            m("padding-left", edge, span),
            m("padding-right", edge, span),
        ];
        rows.extend(if footer {
            [
                m("padding-top", "footer-padding-top", span),
                m("padding-bottom", "footer-padding-bottom", span),
                m("font-size", "footer-font", span),
                s("color", SECONDARY, span),
            ]
        } else {
            [
                m("padding-top", "header-padding-top", span),
                m("padding-bottom", "header-padding-bottom", span),
                m("font-size", "header-font", span),
                m("color", "header-color", span),
            ]
        });
        if !footer {
            rows.push(m("font-weight", "header-weight", span));
        }
        rows.extend(attrs.iter().cloned());
        Node::Element {
            tag: tag.clone(),
            positional: positional.clone(),
            attrs: rows,
            children: children.clone(),
            span,
            instance: *instance,
        }
    };
    // Plain rows use the list's ground, as UIKit's plain cells and AppKit's table rows do.
    let mut group = vec![if cardless {
        s("background-color", "transparent", span)
    } else if style == "plain" {
        m("background-color", "ground-plain", span)
    } else {
        m("background-color", "card-fill", span)
    }];
    // An inset card's edge where the platform draws one (the web's, on the
    // page's own ground), and a grouped card's at its top and bottom.
    if style == "inset-grouped" && !cardless {
        let edge = [
            ("border-width", "card-edge-width"),
            ("border-style", "card-edge-style"),
        ];
        group.extend(edge.map(|(row, metric)| m(row, metric, span)));
        group.push(m("border-color", "separator", span));
    }
    if style == "grouped" && !cardless {
        group.extend([
            m("border-top-width", "edge-width", span),
            m("border-bottom-width", "edge-width", span),
            s("border-top-style", "solid", span),
            s("border-bottom-style", "solid", span),
            m("border-color", "separator", span),
        ]);
    }
    // An inset list's card stands in from the list's edges. A grouped
    // list's runs edge to edge where the platform has that shape (UIKit's);
    // where it has one shape for both (the Mac's form), its inset and its
    // corners are the inset list's, and are no row elsewhere.
    let (edge, corner) = match style {
        "inset-grouped" => (Some("card-inset"), Some("card-radius")),
        "grouped" => (Some("edge-inset"), Some("edge-radius")),
        _ => (None, None),
    };
    if let Some(edge) = edge {
        group.extend([m("margin-left", edge, span), m("margin-right", edge, span)]);
    }
    // No card, no card corners to clip a header image to; their curve is the platform's (the Mac's continuous).
    if let Some(corner) = corner.filter(|_| !cardless) {
        let shape = m("corner-shape", "card-corner-shape", span);
        group.extend([m("border-radius", corner, span), shape]);
    }
    // Where a platform's separator stands between two rows and takes no
    // height from either (the Mac's), the rows are that far apart and the
    // separator is drawn in the gap; no row elsewhere, where it is drawn at
    // the foot of the row above it.
    if !cardless {
        group.push(m("row-gap", "separator-gap", span));
    }
    group.push(s("overflow", "hidden", span));
    // The card casts the shadow; the section also contains its header and footer.
    if !shadows.is_empty() {
        group.extend(shadow::card(attrs, &authored));
        group.push(shadow::mark(true, span));
    }
    let mut styled = |n: &Node| {
        Ok(swipe_rows::grouped(n, &|n, swiped| {
            row(n, !cardless, swiped, class)
        }))
    };
    let body = rows
        .iter()
        .map(|r| over(r, &mut styled))
        .collect::<Result<Vec<_>, _>>()?;
    let mut out: Vec<Node> = children[..head].iter().map(|h| label(h, false)).collect();
    out.push(Node::Element {
        tag: "column".into(),
        positional: Vec::new(),
        attrs: group,
        children: body,
        span,
        instance: *instance,
    });
    out.extend(
        children[children.len() - tail..]
            .iter()
            .map(|f| label(f, true)),
    );
    Ok(Node::Element {
        tag: tag.clone(),
        positional: positional.clone(),
        attrs: sheet,
        children: out,
        span,
        instance: *instance,
    })
}

/// A symbol a prop or an expression names (`symbol:${name}`, a library
/// row's): a symbol, which one known only when it runs, so no accessory (a
/// row writes its chevron or checkmark literally). Its Apple name stands
/// for any.
const NAMED_SYMBOL: &str = "symbol";

/// A `symbol:` image source's Apple name, as the kernel names it; a source
/// a template writes (`symbol:${name}`) is [`NAMED_SYMBOL`].
fn symbol<'a>(cx: Option<&crate::cx::LowerCx>, node: &'a Node) -> Option<&'a str> {
    let Node::Element {
        tag, positional, ..
    } = node
    else {
        return None;
    };
    match (tag.as_str(), positional.first()) {
        ("image", Some(Expr::Str(src, _))) => {
            let role = src.strip_prefix("symbol:")?;
            // @ref LLP 1116.007 D3.1, LLP 1121 D10 — whichever way the role is spelled, or an icon.
            let role = match cx {
                Some(cx) => crate::icons::role_or_accessory(cx, role),
                None => exact_kernel_style::generated::symbol_role(role),
            }
            .unwrap_or(role);
            Some(match role {
                "forward-chevron" => "chevron.forward",
                "checkmark" => "checkmark",
                "info" => "info.circle",
                other => other.strip_prefix("sf/").unwrap_or(other),
            })
        }
        ("image", Some(Expr::Template(parts, _))) => match parts.first() {
            Some(TemplatePart::Text(text)) if text.starts_with("symbol:") => Some(NAMED_SYMBOL),
            _ => None,
        },
        _ => None,
    }
}

/// An accessory's image (D4): the chevron or the checkmark UIKit draws.
pub(crate) fn accessory(apple: &str) -> Option<&'static str> {
    match apple {
        "chevron.forward" | "chevron.right" => Some("disclosure"),
        "checkmark" => Some("checkmark"),
        _ => None,
    }
}

fn with(node: &Node, sheet: Vec<Attr>) -> Node {
    let Node::Element {
        tag,
        positional,
        attrs,
        children,
        span,
        instance,
    } = node
    else {
        return node.clone();
    };
    let mut rows = sheet;
    rows.extend(attrs.iter().cloned());
    Node::Element {
        tag: tag.clone(),
        positional: positional.clone(),
        attrs: rows,
        children: children.clone(),
        span: *span,
        instance: *instance,
    }
}

/// A field whose authored `flex` is a number alone (`flex=1`, CSS's `1 1
/// 0%`) with no `flex-basis` after it, written as its grow and shrink: the
/// row's sheet keeps the basis. `None` for any other field.
fn grown_field(node: &Node) -> Option<Node> {
    let Node::Element { attrs, .. } = node else {
        return None;
    };
    let flex = attrs.iter().rposition(|a| a.name == "flex")?;
    let grow = match &attrs[flex].value {
        Expr::Str(v, _) => v.trim().parse::<f64>().ok()?,
        v => crate::values::numeric_literal(v)?,
    };
    if attrs[flex..].iter().any(|a| a.name == "flex-basis") {
        return None;
    }
    let mut node = node.clone();
    let Node::Element { attrs, .. } = &mut node else {
        return None;
    };
    let a = attrs.remove(flex);
    let longhand = |name: &str, value: f64| Attr {
        name: name.into(),
        value: Expr::Number(value, a.span),
        ..a.clone()
    };
    attrs.splice(
        flex..flex,
        [longhand("flex-grow", grow), longhand("flex-shrink", 1.0)],
    );
    Some(node)
}

/// `yes` where the boolean attribute `name` is true, else `otherwise`; a
/// bound one chooses as it changes.
fn by_flag(attrs: &[Attr], name: &str, yes: &str, otherwise: Expr, span: Span) -> Expr {
    flagged(attrs, name, Expr::Str(yes.into(), span), otherwise, span)
}

/// [`by_flag`] between two values.
fn flagged(attrs: &[Attr], name: &str, yes: Expr, otherwise: Expr, span: Span) -> Expr {
    match attrs.iter().rev().find(|a| a.name == name) {
        Some(Attr {
            value: Expr::Bool(true, _),
            ..
        }) => yes,
        Some(Attr {
            value: Expr::Bool(false, _),
            ..
        })
        | None => otherwise,
        Some(a) => Expr::Ternary(
            Box::new(a.value.clone()),
            Box::new(yes),
            Box::new(otherwise),
            span,
        ),
    }
}

/// The sheet's request for the platform's separator under a row.
fn separator(separated: bool, span: Span) -> Option<Attr> {
    separated.then(|| Attr {
        name: SEPARATED.into(),
        value: Expr::Bool(true, span),
        span,
        written: crate::IMPLIED,
    })
}

fn s_val(value: &str, span: Span) -> Expr {
    Expr::Str(value.into(), span)
}

/// A row and its direct parts: a cell's metrics (on iOS 52 high, 16 in, the
/// text at 56 after an icon; on the Mac 36 high with 10 around its content),
/// its separator, the icon, a value or subtitle in the secondary colour, an
/// accessory's size and colour, and what a `destructive` row is: red text
/// where the platform's list shows that, the platform's push button where
/// its form shows one (the Mac's, LLP 1115.002 D6).
/// `swiped`: the row is a swipe's content, which the platform's list
/// carries as a custom row.
/// A grouped list's row: the sheet's rows, without the look of an element
/// that yields it to the row (`row_look`).
pub(crate) fn row(node: &Node, separated: bool, swiped: bool, class: ClassRows<'_>) -> Node {
    match crate::row_look::yielded(node) {
        Some(own) => styled(&own, separated, swiped, class),
        None => styled(node, separated, swiped, class),
    }
}

fn styled(node: &Node, separated: bool, swiped: bool, class: ClassRows<'_>) -> Node {
    let Node::Element {
        tag,
        attrs,
        children,
        span,
        ..
    } = node
    else {
        return node.clone();
    };
    let span = *span;
    let context = if tag == "button" {
        vec![s("button-context", "grouped-list row", span)]
    } else {
        Vec::new()
    };
    // A native button row (LLP 1069.011) is the platform's control: only
    // the rows a native button takes, and its face left alone.
    let native = attrs
        .iter()
        .rev()
        .find(|a| a.name == "appearance")
        .is_some_and(|a| matches!(&a.value, Expr::Str(v, _) if v == "auto"));
    if native {
        return with(
            node,
            [context, native_row(span, margins_said(attrs))].concat(),
        );
    }
    // A destructive row's ink is the platform's (red in UIKit's list, the
    // label's in the Mac's form, whose button says it); a disabled row is the
    // tertiary label's grey, its symbols too, as UIKit draws one
    // (`GroupedListIOS.swift`).
    let tint = |plain: Expr| -> Expr {
        let ink = flagged(
            attrs,
            "destructive",
            mv("destructive-color", span),
            plain,
            span,
        );
        by_flag(attrs, "disabled", TERTIARY, ink, span)
    };
    let label = || Expr::Str(LABEL.into(), span);
    // @ref LLP 1116.019 D6 — a `button` row that is an action cell (a title, a symbol before
    // it at most, nothing at its trailing edge) is in the platform's action ink: the tint in
    // UIKit's list, as `List { Button }` and a hand-built action cell draw it. The kernel
    // reads the same shape (`GroupedRow::action`). A row that says whether it is selected is
    // a choice, whose mark comes and goes: never one.
    let choice = attrs.iter().any(|a| a.name == "aria-selected");
    let acting = tag == "button" && !choice && action_cell(class.cx, children);
    let ink = if acting {
        mv("action-color", span)
    } else {
        label()
    };
    // A destructive `button` row's shape, where the platform's form shows
    // its push button: the button's height, its title at the button's
    // padding and no wider than its words, and `appearance`, which is how a
    // host is told the platform draws it. Elsewhere each is the row's own.
    let destructive = tag == "button" && attrs.iter().any(|a| a.name == "destructive");
    let button = |row: &str, pushed: &str, plain: Expr| -> Attr {
        attr(
            row,
            flagged(attrs, "destructive", mv(pushed, span), plain, span),
            span,
        )
    };
    let unset = || Expr::Str("unset".into(), span);
    // The row's content starts at its inset; a leading symbol stands there
    // and its text after it, where the line under the row starts too
    // (`Kernel::grouped_separator`), so an author's start padding moves all
    // three, the symbol's slot whole.
    let start = mv("row-inset", span);
    // A `column` row keeps its direction (LLP 1116 D2): its children stack
    // as written, from the text's margin, centred in the cell's height, and
    // a subtitle cell's space above and below (on iOS 15, 52 high for one
    // line). One or two texts are the subtitle cell's lines, which the kernel
    // reads as one; anything else is the author's own layout.
    if column_row(tag, attrs) {
        let stack = cell_lines(children);
        let mut rows = context;
        rows.extend([
            s("display", "flex", span),
            s("flex-direction", "column", span),
            s("justify-content", "center", span),
            m("gap", if stack { "stack-gap" } else { "row-gap" }, span),
            s("box-sizing", "border-box", span),
            m("min-height", "stack-min-height", span),
            m("padding-left", "row-inset", span),
            m("padding-right", "row-padding-end", span),
            m("padding-top", "stack-padding-block", span),
            m("padding-bottom", "stack-padding-block", span),
            s("font-size", BODY, span),
            attr("color", tint(label()), span),
            s("text-align", "start", span),
        ]);
        rows.extend(separator(separated, span));
        rows.extend(attrs.iter().cloned());
        let Node::Element {
            positional,
            instance,
            ..
        } = node
        else {
            unreachable!()
        };
        return Node::Element {
            tag: tag.clone(),
            positional: positional.clone(),
            attrs: rows,
            children: if stack {
                stack_lines(children, attrs)
            } else {
                children.clone()
            },
            span,
            instance: *instance,
        };
    }
    let stack = text_stack(class.cx, children);
    // Where the row itself is padded (`row-padding-block`), a stack's own
    // `lines-padding-block` is zero; skip it when the author wrote row padding.
    let lines = !stack
        && !attrs.iter().any(|a| {
            matches!(
                a.name.as_str(),
                "padding" | "padding-block" | "padding-top" | "padding-bottom"
            )
        });
    let row_height = mv("row-min-height", span);
    // A label beside a field: the row wraps, so where both do not fit (the accessibility text
    // sizes) the field goes under the label, as in a `Form`, rather than squeezing the label
    // to nothing.
    let field = field_beside_label(children);
    let mut sheet = vec![
        s("display", "flex", span),
        s("flex-direction", "row", span),
        s("align-items", "center", span),
        m("gap", "row-gap", span),
        if destructive {
            button("min-height", "button-min-height", row_height)
        } else {
            attr("min-height", row_height, span)
        },
    ];
    sheet.extend(cell::row_padding(class.cx, attrs, children, class, span));
    sheet.extend([
        s("font-size", BODY, span),
        attr("color", tint(ink), span),
        s("text-align", "start", span),
        // A word longer than its line breaks rather than running over the
        // value beside it, as a UILabel's does.
        s("overflow-wrap", "break-word", span),
    ]);
    // The standard cell's labels hyphenate (UIListContentConfiguration's text has a
    // hyphenationFactor of 1, iOS 27: "Guest Ander-son"). An author's own content is a custom
    // cell's, whose UILabel's factor is 0: CSS's `manual`.
    if standard(class.cx, children) {
        sheet.push(s("hyphens", "auto", span));
    }
    if field.is_some() {
        sheet.push(s("flex-wrap", "wrap", span));
    }
    // Its box: the card's width and its insets inside it. A destructive
    // row the platform's form shows as its push button (the Mac's) is that
    // button's box instead, at the row's inset and the button's padding.
    if destructive {
        sheet.extend([
            button("box-sizing", "button-box-sizing", s_val("border-box", span)),
            button("margin-left", "button-margin-inline", unset()),
            button("margin-right", "button-margin-inline", unset()),
            attr(
                "padding-left",
                flagged(
                    attrs,
                    "destructive",
                    mv("button-padding-start", span),
                    start,
                    span,
                ),
                span,
            ),
            button(
                "padding-right",
                "button-padding-end",
                mv("row-padding-end", span),
            ),
            button(
                "appearance",
                "button-appearance",
                Expr::Str("none".into(), span),
            ),
        ]);
    } else {
        sheet.extend([
            s("box-sizing", "border-box", span),
            attr("padding-left", start, span),
            m("padding-right", "row-padding-end", span),
        ]);
    }
    // A card-less section's rows draw no separator (§6.2).
    sheet.extend(separator(separated, span));
    sheet.extend(actions::mark(tag == "button", acting, span));
    // The title grows to push a value to the far edge; a push button's is
    // as wide as its words.
    let title_grow = || {
        let grows = Expr::Number(1.0, span);
        if destructive {
            flagged(
                attrs,
                "destructive",
                mv("button-title-grow", span),
                grows,
                span,
            )
        } else {
            grows
        }
    };
    let mut texts = Count::Known(0);
    // Positions among the shown parts: a part written `display="none"` is
    // not the leading or the trailing one (D4).
    let shown: Vec<&Node> = children.iter().filter(|c| !hidden(c)).collect();
    let last = shown.len().saturating_sub(1);
    let mut at_shown = 0;
    let titled = title_button(class.cx, children);
    let mut parts = Vec::with_capacity(children.len());
    let mut counts = Vec::with_capacity(children.len());
    for (k, child) in children.iter().enumerate() {
        let i = if hidden(child) {
            usize::MAX
        } else {
            at_shown += 1;
            at_shown - 1
        };
        let at = Place {
            i,
            last,
            stack,
            row_attrs: attrs,
            class,
            lines,
            field,
            titled: titled == Some(k),
            tint: &tint,
            grow: &title_grow,
        };
        let before = texts.clone();
        parts.push(part(child, at, &mut texts));
        counts.push((before, texts.clone()));
    }
    let parts = value::boxed(children, parts, &counts, swiped, lines, title_grow(), span);
    let Node::Element {
        tag,
        positional,
        span,
        instance,
        ..
    } = node
    else {
        unreachable!()
    };
    let mut rows = context;
    rows.extend(sheet);
    rows.extend(attrs.iter().cloned());
    Node::Element {
        tag: tag.clone(),
        positional: positional.clone(),
        attrs: rows,
        children: parts.iter().map(|n| disclosure(class.cx, n)).collect(),
        span: *span,
        instance: *instance,
    }
}

/// A row's part at `i` of `last + 1`: a leading icon, a trailing
/// accessory, the title and its value, a subtitle stack. An `if` is read
/// through, so a checkmark shown by a condition is styled as one.
#[derive(Clone, Copy)]
struct Place<'a> {
    i: usize,
    last: usize,
    /// Whether a `column` here is the row's text stack (`text_stack`).
    stack: bool,
    row_attrs: &'a [Attr],
    class: ClassRows<'a>,
    /// Whether a stack of lines here takes the cell's margins (`stacks`).
    lines: bool,
    /// The field beside the row's label, if it is such a row.
    field: Option<Field>,
    /// Whether this part is the button that holds the row's title (D4).
    titled: bool,
    /// The row's ink over a colour: its destructive or disabled one.
    tint: &'a dyn Fn(Expr) -> Expr,
    /// The title's `flex-grow`.
    grow: &'a dyn Fn() -> Expr,
}

/// How many texts come before a part: known, or chosen by one `if`'s
/// condition (then, otherwise). Deeper choices count the fewer.
#[derive(Clone)]
enum Count {
    Known(usize),
    Cond(Expr, usize, usize),
}

impl Count {
    fn low(&self) -> usize {
        match self {
            Count::Known(n) => *n,
            Count::Cond(_, a, b) => *a.min(b),
        }
    }
}

fn part(child: &Node, at: Place<'_>, texts: &mut Count) -> Node {
    let Place {
        i,
        last,
        stack,
        row_attrs,
        class,
        lines,
        field,
        titled,
        tint,
        grow: title_grow,
    } = at;
    if let Node::When {
        tag,
        cond,
        then,
        otherwise,
        span,
    } = child
    {
        let start = Count::Known(texts.low());
        *texts = start.clone();
        let then: Vec<Node> = then.iter().map(|c| part(c, at, texts)).collect();
        let after_then = std::mem::replace(texts, start);
        let otherwise: Vec<Node> = otherwise.iter().map(|c| part(c, at, texts)).collect();
        *texts = match (after_then, texts.clone()) {
            (Count::Known(a), Count::Known(b)) if a == b => Count::Known(a),
            (Count::Known(a), Count::Known(b)) => Count::Cond(cond.clone(), a, b),
            (a, b) => Count::Known(a.low().min(b.low())),
        };
        return Node::When {
            tag: *tag,
            cond: cond.clone(),
            then,
            otherwise,
            span: *span,
        };
    }
    if let Node::Match {
        tag,
        subject,
        some,
        none,
        span,
    } = child
    {
        // A `match` has no condition to choose by: its arms count the
        // fewer, and a symbol in first place there is not a leading one.
        let at = Place {
            i: if i == 0 { usize::MAX } else { i },
            ..at
        };
        let start = Count::Known(texts.low());
        *texts = start.clone();
        let arm: Vec<Node> = some.1.iter().map(|c| part(c, at, texts)).collect();
        let after_some = std::mem::replace(texts, start);
        let none: Vec<Node> = none.iter().map(|c| part(c, at, texts)).collect();
        *texts = Count::Known(after_some.low().min(texts.low()));
        return Node::Match {
            tag: *tag,
            subject: subject.clone(),
            some: (some.0.clone(), arm),
            none,
            span: *span,
        };
    }
    let Node::Element { tag, span: at, .. } = child else {
        return child.clone();
    };
    let at = *at;
    match (tag.as_str(), symbol(class.cx, child)) {
        // LLP 1116.021 D4: the button that holds the title is the title.
        _ if titled => {
            *texts = Count::Known(1);
            title_face(child)
        }
        // The leading symbol: at the row's inset, in UIKit's cell and the
        // Mac's form alike, its text after it. Its tint is the platform's too.
        ("image", Some(name)) if i == 0 && accessory(name).is_none() => with(
            child,
            vec![
                m("width", "symbol-width", at),
                m("height", "symbol-height", at),
                s("object-fit", "contain", at),
                m("margin-right", "symbol-gap", at),
                n("flex-shrink", 0.0, at),
                m("color", "symbol-tint", at),
                attr("-exact-tint-color", tint(mv("symbol-tint", at)), at),
            ],
        ),
        ("image", Some(name)) if i == last && accessory(name).is_some() => {
            let check = accessory(name) == Some("checkmark");
            let (width, height) = if check {
                ("checkmark-width", "checkmark-height")
            } else {
                ("chevron-width", "chevron-height")
            };
            with(
                child,
                vec![
                    m("width", width, at),
                    m("height", height, at),
                    s("object-fit", "contain", at),
                    m("font-weight", "accessory-weight", at),
                    n("flex-shrink", 0.0, at),
                    // A checkmark's ink is the platform's: the tint in
                    // UIKit's cell, the label's in the Mac's form. A
                    // symbol is drawn in its `color` (LLP 1081 stage 2),
                    // which a custom row's chevron or checkmark shows.
                    if check {
                        m("color", "checkmark-tint", at)
                    } else {
                        s("color", TERTIARY, at)
                    },
                ],
            )
        }
        // Not shown, not counted, as the kernel reads it (D4).
        ("text", _) if hidden(child) => child.clone(),
        ("text", _) => {
            // The first text is the title: it grows, in the row's colour;
            // a later one is the value, in the secondary colour.
            let grow = |title: bool| {
                if title {
                    title_grow()
                } else {
                    Expr::Number(0.0, at)
                }
            };
            let colour = |title: bool| {
                if title {
                    tint(Expr::Str(LABEL.into(), at))
                } else {
                    Expr::Str(SECONDARY.into(), at)
                }
            };
            let choose = |c: &Expr, a: Expr, b: Expr| {
                Expr::Ternary(Box::new(c.clone()), Box::new(a), Box::new(b), at)
            };
            // Beside a field the title keeps its words' width, and the row
            // wraps instead (`field_beside_label`).
            let squeeze = || field.is_none().then(|| n("min-width", 0.0, at));
            let (sheet, next) = match texts.clone() {
                Count::Known(count) => (
                    if count == 0 {
                        [Some(attr("flex-grow", grow(true), at)), squeeze()]
                            .into_iter()
                            .flatten()
                            .collect()
                    } else {
                        vec![attr("color", colour(false), at)]
                    },
                    Count::Known(count + 1),
                ),
                Count::Cond(c, a, b) => (
                    [
                        Some(attr(
                            "flex-grow",
                            choose(&c, grow(a == 0), grow(b == 0)),
                            at,
                        )),
                        squeeze(),
                        Some(attr(
                            "color",
                            choose(&c, colour(a == 0), colour(b == 0)),
                            at,
                        )),
                    ]
                    .into_iter()
                    .flatten()
                    .collect(),
                    Count::Cond(c, a + 1, b + 1),
                ),
            };
            *texts = next;
            with(child, sheet)
        }
        ("button", _)
            if i == last
                && matches!(child, Node::Element { children, .. }
            if matches!(children.as_slice(), [only] if symbol(class.cx, only).is_some_and(|s| s == "info.circle" || s == "info.circle.fill"))) =>
        {
            with(
                child,
                vec![s("button-context", "grouped-list detail accessory", at)],
            )
        }
        // A control beside the title, where the platform's form draws it
        // its own way (the Mac's: the small switch, a field's text at the
        // far edge); no row elsewhere.
        ("input", _) if i == last && switch(child) => {
            with(child, vec![m("-exact-control-size", "switch-size", at)])
        }
        // A text field beside its label is 8rem at the far edge, so the
        // fields of a section line up and the label, the author's `flex=1`
        // one too, keeps the rest; 8rem and a short label fit on one line up
        // to the largest size before the accessibility ones, and past it the
        // row wraps the field under the label. A date, time or menu keeps its
        // own width. Under the label either is as narrow as the line. An
        // author's `flex=1` on the field (the number-field recipe writes it)
        // grows it from the same basis: CSS's `1 1 0%` let the label squeeze
        // it to "…" at the accessibility sizes instead of wrapping.
        ("input", _) if texts.low() >= 1 && text_field(child) => with(
            &grown_field(child).unwrap_or_else(|| child.clone()),
            vec![
                m("text-align", "field-align", at),
                n("flex-grow", 0.0, at),
                n("flex-shrink", 1.0, at),
                s("flex-basis", "8rem", at),
                n("min-width", 0.0, at),
            ],
        ),
        // An author's `flex=1` on a menu or date grows it from its own width, as on a text
        // field: from CSS's 0% basis the row never wrapped it under its label, and at the
        // accessibility sizes it took a sliver its title broke into letters in.
        ("input" | "select", _) if texts.low() >= 1 && field_kind(child) == Some(Field::Picker) => {
            with(
                &grown_field(child).unwrap_or_else(|| child.clone()),
                vec![n("min-width", 0.0, at)],
            )
        }
        ("column", _) if stack => cell::column(child, row_attrs, class),
        // A column around the title's one text is the title, as a stack of lines is: a text
        // after it is the value at the far edge, not a second title sharing the row's room.
        _ if !stack && matches!(texts, Count::Known(0)) && one_line(child) => {
            *texts = Count::Known(1);
            if sized(child) {
                child.clone()
            } else {
                with(
                    child,
                    vec![attr("flex-grow", title_grow(), at), n("min-width", 0.0, at)],
                )
            }
        }
        _ if !stack && stacks(child) => {
            let mut margins = if lines {
                vec![
                    m("margin-top", "lines-padding-block", at),
                    m("margin-bottom", "lines-padding-block", at),
                ]
            } else {
                Vec::new()
            };
            // LLP 1116.020 D5: a stack before any text is the title, and grows as a title
            // does, so a text after it is the value at the far edge (`RowText` straight in a
            // section drew it mid-row). A stack its author sized is laid out as written:
            // three `flex=1` columns of figures keep CSS's `min-width: auto`, and a first one
            // given `min-width: 0` here was squeezed under its caption's width at the largest
            // text size.
            if matches!(texts, Count::Known(0)) {
                if !sized(child) {
                    margins.extend([attr("flex-grow", title_grow(), at), n("min-width", 0.0, at)]);
                }
                *texts = Count::Known(1);
            }
            // A control's lines are its label, in its own colour.
            match tag.as_str() {
                "button" | "link" => with(child, margins),
                _ => stack_of_lines(child, margins),
            }
        }
        // The row's one part, a box the author laid its content out in (a button's face in a
        // `row`), fills the cell, as a hand-built cell pins its stack to its content view's
        // edges. As wide as its content, a bar in it was a share of its label's width.
        ("row" | "column" | "view", _) if i == 0 && last == 0 && !sized(child) => with(
            child,
            vec![attr("flex-grow", title_grow(), at), n("min-width", 0.0, at)],
        ),
        // A box its author grows (`flex=1`) before any text is the title, the text after it
        // the value: as a second title, water-tracker's "Goal met" squeezed its bar.
        ("row" | "column" | "view", _) if matches!(texts, Count::Known(0)) && grows(child) => {
            *texts = Count::Known(1);
            child.clone()
        }
        _ => child.clone(),
    }
}
