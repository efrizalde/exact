//! Whether a row is the platform's standard cell, as the kernel reads one
//! (`GroupedRow`): a leading symbol and a trailing accessory at most around
//! a title, a title and a value, or a `column` of one or two texts.

use super::inputs::column_row;
use super::{accessory, hidden, symbol};
use contract_syntax::{Expr, Node};

/// A row's shown parts between a leading symbol and a trailing accessory.
fn texts(cx: Option<&crate::cx::LowerCx>, children: &[Node]) -> Vec<Node> {
    // What the kernel reads at a row's ends, or a condition between it and
    // nothing (a checkmark shown by an `if`).
    fn either(node: &Node, part: &dyn Fn(&Node) -> bool) -> bool {
        match node {
            Node::When {
                then, otherwise, ..
            } => [then, otherwise]
                .iter()
                .all(|arm| matches!(arm.as_slice(), [] | [_]) && arm.iter().all(part)),
            other => part(other),
        }
    }
    let leading = |n: &Node| symbol(cx, n).is_some_and(|s| accessory(s).is_none());
    let trailing = |n: &Node| match n {
        Node::Element { tag, children, .. } => match tag.as_str() {
            "image" => symbol(cx, n).is_some_and(|s| accessory(s).is_some()),
            // A checkbox or switch, as the kernel's toggle is.
            "input" => matches!(n, Node::Element { attrs, .. }
                if attrs.iter().any(|a| a.name == "type" && matches!(&a.value, Expr::Str(v, _) if v.eq_ignore_ascii_case("checkbox")))),
            "button" => {
                matches!(children.as_slice(), [only] if symbol(cx, only).is_some_and(|s| s == "info.circle" || s == "info.circle.fill"))
            }
            _ => false,
        },
        _ => false,
    };
    let mut rest: Vec<Node> = children.iter().filter(|c| !hidden(c)).cloned().collect();
    if rest.first().is_some_and(|first| either(first, &leading)) {
        rest.remove(0);
    }
    if rest.last().is_some_and(|last| either(last, &trailing)) {
        rest.pop();
    }
    rest
}

/// Whether `nodes` show one text or two: a cell's title and its value or
/// subtitle.
pub(super) fn lines(nodes: &[Node]) -> bool {
    text_lines(nodes).is_some_and(|(low, high)| low >= 1 && high <= 2)
}

/// Whether a row's parts are one `column` of one or two texts between its
/// ends: the subtitle cell. A `column` in any other row is the author's.
pub(super) fn text_stack(cx: Option<&crate::cx::LowerCx>, children: &[Node]) -> bool {
    matches!(texts(cx, children).as_slice(), [Node::Element { tag, children, .. }]
        if tag == "column" && lines(children))
}

/// Whether a row's parts are the standard cell's, whose texts the
/// platform's list draws: a title, a title and its value, or the subtitle
/// cell.
pub(super) fn standard(cx: Option<&crate::cx::LowerCx>, children: &[Node]) -> bool {
    lines(&texts(cx, children)) || text_stack(cx, children)
}

/// How many texts `nodes` show, fewest and most, an `if` or a `match`
/// showing one of them included; `None` when anything else is among them.
pub(super) fn text_lines(nodes: &[Node]) -> Option<(usize, usize)> {
    nodes.iter().try_fold((0, 0), |(low, high), c| match c {
        Node::Element { tag, .. } if tag == "text" && hidden(c) => Some((low, high)),
        Node::Element { tag, .. } if tag == "text" => Some((low + 1, high + 1)),
        Node::When { .. } | Node::Match { .. } | Node::MatchArms { .. } => {
            let mut min_arm = usize::MAX;
            let mut max_arm = 0usize;
            for list in c.child_lists() {
                let (a, b) = text_lines(list)?;
                min_arm = min_arm.min(a);
                max_arm = max_arm.max(b);
            }
            if min_arm == usize::MAX {
                Some((low, high))
            } else {
                Some((low + min_arm, high + max_arm))
            }
        }
        _ => None,
    })
}

/// Whether a row's part is a column of one shown text.
pub(super) fn one_line(node: &Node) -> bool {
    matches!(node, Node::Element { tag, attrs, children, .. }
        if !hidden(node) && column_row(tag, attrs) && text_lines(children) == Some((1, 1)))
}

/// Whether a row's part is lines stacked in the row: a shown element that
/// lays out as a column around two parts or more (a column with nothing in
/// it is a box, as a cover's placeholder is). `part` reads an `if` through.
pub(super) fn stacks(node: &Node) -> bool {
    matches!(node, Node::Element { tag, attrs, children, .. }
        if !hidden(node) && column_row(tag, attrs) && children.iter().filter(|c| !hidden(c)).count() >= 2)
}

/// Omit the sheet only where the box value is known to be present.
/// Opaque expressions keep it: they may evaluate to `none`, which clears
/// the kernel's written bit and restores the standard subtitle cell.
fn without_box(
    attrs: &[contract_syntax::Attr],
    class: super::ClassRows<'_>,
    is_box: impl Fn(exact_kernel_style::StyleMask) -> bool,
    mut fallback: Expr,
) -> Expr {
    fn absent(value: &Expr, fallback: &Expr) -> Expr {
        match value {
            Expr::None(_) => fallback.clone(),
            Expr::Ternary(cond, yes, no, _) if matches!(cond.as_ref(), Expr::Bool(..)) => absent(
                if matches!(cond.as_ref(), Expr::Bool(true, _)) {
                    yes
                } else {
                    no
                },
                fallback,
            ),
            Expr::Ternary(cond, yes, no, span) => {
                let yes = absent(yes, fallback);
                let no = absent(no, fallback);
                if yes == no {
                    yes
                } else {
                    Expr::Ternary(cond.clone(), Box::new(yes), Box::new(no), *span)
                }
            }
            Expr::Number(..) | Expr::Str(..) | Expr::Bool(..) | Expr::Some(..) => {
                Expr::None(fallback.span())
            }
            _ => fallback.clone(),
        }
    }
    let attrs = class.own(attrs);
    let classed = class
        .expand(&attrs)
        .ok()
        .flatten()
        .map(|(_, rows)| rows)
        .unwrap_or_default();
    // Resolve longhands before testing presence: an inline shorthand can
    // clear a class's corner, and a longhand can replace part of a shorthand.
    let mut seen = exact_kernel_style::StyleMask::default();
    for a in classed.iter().chain(attrs.iter()).rev() {
        let mut written = exact_kernel_style::StyleMask::default();
        for id in crate::tags::rows(a) {
            if !seen.has(id) && a.written {
                written.set(id);
            }
            seen.set(id);
        }
        if is_box(written) {
            fallback = absent(&a.value, &fallback);
        }
    }
    fallback
}

/// A grouped row takes the cell's vertical padding unless it, or its
/// subtitle column, is known to write a box.
pub(super) fn row_padding(
    cx: Option<&crate::cx::LowerCx>,
    row: &[contract_syntax::Attr],
    children: &[Node],
    class: super::ClassRows<'_>,
    span: contract_syntax::Span,
) -> Vec<contract_syntax::Attr> {
    let padding = without_box(
        row,
        class,
        |w| exact_kernel_style::grouped::authored_row_box(w, false),
        super::mv("row-padding-block", span),
    );
    if matches!(padding, Expr::None(_)) {
        return Vec::new();
    }
    let padding = match texts(cx, children).as_slice() {
        [Node::Element {
            tag,
            attrs,
            children,
            ..
        }] if tag == "column" && lines(children) => without_box(
            attrs,
            class,
            exact_kernel_style::grouped::authored_subtitle_box,
            padding,
        ),
        _ => padding,
    };
    if matches!(padding, Expr::None(_)) {
        Vec::new()
    } else {
        vec![
            super::attr("padding-top", padding.clone(), span),
            super::attr("padding-bottom", padding, span),
        ]
    }
}

/// A subtitle-shaped column keeps its text spacing, and takes the cell's
/// block padding unless it or its row is known to write a box.
pub(super) fn column(
    node: &Node,
    row: &[contract_syntax::Attr],
    class: super::ClassRows<'_>,
) -> Node {
    let Node::Element { attrs, span, .. } = node else {
        return node.clone();
    };
    let padding = without_box(
        row,
        class,
        |w| exact_kernel_style::grouped::authored_row_box(w, false),
        super::mv("lines-padding-block", *span),
    );
    let padding = without_box(
        attrs,
        class,
        exact_kernel_style::grouped::authored_subtitle_box,
        padding,
    );
    super::lines::subtitle(node, padding)
}

/// `node` with `f` applied to each element it is or holds through `if`,
/// `for`, `match`, `let`, and `with style`.
pub(super) fn over(
    node: &Node,
    f: &mut dyn FnMut(&Node) -> Result<Node, crate::LowerError>,
) -> Result<Node, crate::LowerError> {
    let all = |nodes: &[Node], f: &mut dyn FnMut(&Node) -> Result<Node, crate::LowerError>| {
        nodes
            .iter()
            .map(|n| over(n, f))
            .collect::<Result<Vec<_>, _>>()
    };
    Ok(match node {
        Node::Element { .. } => f(node)?,
        Node::When {
            tag,
            cond,
            then,
            otherwise,
            span,
        } => Node::When {
            tag: *tag,
            cond: cond.clone(),
            then: all(then, f)?,
            otherwise: all(otherwise, f)?,
            span: *span,
        },
        Node::Each {
            tag,
            var,
            index,
            list,
            key,
            body,
            span,
        } => Node::Each {
            tag: *tag,
            var: var.clone(),
            index: index.clone(),
            list: list.clone(),
            key: key.clone(),
            body: all(body, f)?,
            span: *span,
        },
        Node::Match {
            tag,
            subject,
            some,
            none,
            span,
        } => Node::Match {
            tag: *tag,
            subject: subject.clone(),
            some: (some.0.clone(), all(&some.1, f)?),
            none: all(none, f)?,
            span: *span,
        },
        Node::MatchArms {
            tag,
            subject,
            outcome,
            arms,
            span,
        } => Node::MatchArms {
            tag: *tag,
            subject: subject.clone(),
            outcome: outcome.clone(),
            arms: arms
                .iter()
                .map(|arm| {
                    Ok(contract_syntax::ast::vnext::ViewMatchArm {
                        pattern: arm.pattern.clone(),
                        body: all(&arm.body, f)?,
                        span: arm.span,
                    })
                })
                .collect::<Result<Vec<_>, crate::LowerError>>()?,
            span: *span,
        },
        Node::Let {
            name,
            value,
            body,
            span,
        } => Node::Let {
            name: name.clone(),
            value: value.clone(),
            body: all(body, f)?,
            span: *span,
        },
        Node::WithStyle { attrs, body, span } => Node::WithStyle {
            attrs: attrs.clone(),
            body: all(body, f)?,
            span: *span,
        },
        Node::Use { .. }
        | Node::Children { .. }
        | Node::Empty(_)
        | Node::Section { .. }
        | Node::Slot { .. }
        | Node::Hole(_) => node.clone(),
    })
}

/// A `header` or `footer` where a row would be: in the rows, or below control
/// flow (`if`, `for`, `match`, `let`, `with style`, whichever it is).
pub(super) struct Stray {
    pub(super) tag: String,
    pub(super) span: contract_syntax::Span,
    pub(super) flow: Option<&'static str>,
}

/// Whether `node` is or holds a `header` or `footer` among the rows.
pub(super) fn stray_label(node: &Node) -> Option<Stray> {
    let flow = |flow, found: Option<Stray>| {
        found.map(|s| Stray {
            flow: s.flow.or(Some(flow)),
            ..s
        })
    };
    match node {
        Node::Element { tag, span, .. } if tag == "header" || tag == "footer" => Some(Stray {
            tag: tag.clone(),
            span: *span,
            flow: None,
        }),
        Node::Element { .. }
        | Node::Use { .. }
        | Node::Children { .. }
        | Node::Empty(_)
        | Node::Section { .. }
        | Node::Slot { .. }
        | Node::Hole(_) => None,
        Node::When {
            then, otherwise, ..
        } => flow("if", then.iter().chain(otherwise).find_map(stray_label)),
        Node::Each { body, .. } => flow("for", body.iter().find_map(stray_label)),
        Node::Match { some, none, .. } => {
            flow("match", some.1.iter().chain(none).find_map(stray_label))
        }
        Node::MatchArms { arms, .. } => flow(
            "match",
            arms.iter().flat_map(|a| &a.body).find_map(stray_label),
        ),
        Node::Let { body, .. } => flow("let", body.iter().find_map(stray_label)),
        Node::WithStyle { body, .. } => flow("with style", body.iter().find_map(stray_label)),
    }
}
