//! Out-of-line helpers for vNext node inlining and binder alpha-renaming.
//! Kept `#[inline(never)]` so recursive `inline_nodes` and `rename_nodes` stay
//! within small debug-thread stack budgets (`stack_depth`).

use super::{
    expand_prepared, inline_nodes, map_attr_value, map_positional, rename_nodes, renamed_locals,
    subst_expr, Ctx, Instance, Subst,
};
use crate::ast::vnext::{EnumMatchArm, MatchPattern, OutcomeSubject, ViewMatchArm};
use crate::{Attr, Expr, File, Node, Span, SyntaxError};
use std::collections::{BTreeMap, BTreeSet};

/// Expand any non-compiled `Node::Use` inside compiled component bodies (e.g., an inline
/// conditional `<svg>` icon like `Icon` inside `ErrorState`) while preserving nested uses of
/// other compiled components and `Node::Children` (`slot`) yields untouched.
#[inline(never)]
pub(super) fn inline_non_compiled_body_uses(
    called: &mut File,
    compiled: &BTreeSet<String>,
    sites: Option<&BTreeSet<(String, Span)>>,
    capture_callers: bool,
) -> (BTreeMap<String, Vec<Instance>>, Vec<SyntaxError>) {
    let mut errors = Vec::new();
    let mut instances = BTreeMap::new();
    // Expand each body as the root without injecting the app's router slot.
    let routes = called.routes.take();
    for idx in 1..called.components.len() {
        let c = &called.components[idx];
        if !compiled.contains(&c.name)
            || Node::walk(&c.view).any(|n| matches!(n, Node::Children { .. } | Node::Slot { .. }))
            || !Node::walk(&c.view)
                .any(|n| matches!(n, Node::Use { name, .. } if !compiled.contains(name)))
        {
            continue;
        }
        let body = c.clone();
        let root = std::mem::replace(&mut called.components[0], body);
        let (sub_ex, mut sub_err) =
            expand_prepared(called, capture_callers, false, Some(compiled), sites);
        called.components[0] = root;
        let c = &mut called.components[idx];
        if sub_err.is_empty()
            && sub_ex.root.states.len() == c.states.len()
            && sub_ex.root.actions.len() == c.actions.len()
            && sub_ex.root.resources.len() == c.resources.len()
            && sub_ex.root.mutations.len() == c.mutations.len()
        {
            c.view = sub_ex.root.view;
            instances.insert(c.name.clone(), sub_ex.instances);
        } else {
            errors.append(&mut sub_err);
        }
    }
    called.routes = routes;
    (instances, errors)
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn inline_element(
    tag: &str,
    positional: &[Expr],
    attrs: &[Attr],
    children: &[Node],
    span: Span,
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'_>,
    out: &mut Vec<Node>,
) -> Result<(), SyntaxError> {
    let attrs: Vec<Attr> = attrs
        .iter()
        .map(|a| Attr {
            name: a.name.clone(),
            value: map_attr_value(a, |e| subst_expr(e, subst)),
            span: a.span,
            written: a.written,
        })
        .collect();
    let has = |name: &str| attrs.iter().any(|a| a.name == name);
    // A literal through the type ascriptions typed expansion
    // puts on a prop's argument (`expand_typed`), so both
    // expansions make the same arm.
    fn literal(mut e: &Expr) -> &Expr {
        while let Expr::Typed(inner, _, _) = e {
            e = inner;
        }
        e
    }
    // Substituting a prop can leave typed strings inside a constant template.
    // Consume the expected role directly so a dynamic expression never matches.
    fn strip_literal<'s>(e: &Expr, mut rest: &'s str) -> Option<&'s str> {
        use crate::TemplatePart;
        match literal(e) {
            Expr::Str(s, _) => rest.strip_prefix(s),
            Expr::Template(parts, _) => {
                for part in parts {
                    rest = match part {
                        TemplatePart::Text(text) => rest.strip_prefix(text)?,
                        TemplatePart::Expr(inner) => strip_literal(inner, rest)?,
                    };
                }
                Some(rest)
            }
            _ => None,
        }
    }
    // A virtualized list that is a panel waits whole
    // (`exact_runner::instance::panel_sites`); its one `for`
    // already owns its rows' state, and must stay its one child.
    let panel = ctx.tabs
        && !children.is_empty()
        && attrs
            .iter()
            .any(|a| a.name == "role" && strip_literal(&a.value, "tabpanel") == Some(""))
        && attrs
            .iter()
            .all(|a| a.name != "virtualized" || matches!(literal(&a.value), Expr::Bool(false, _)));
    let tabs = ctx.tabs;
    // Lowering supplies the root's Back binding even when it names no control.
    if std::mem::take(&mut ctx.first_root) {
        ctx.tabs = has("navigationKey") || ctx.declared_router.is_some();
    } else if has("navigationKey") {
        ctx.tabs = false;
    }
    // @ref LLP 1075.003 §9.14 — a tab panel's contents are made
    // when its tab is first selected: they are one arm, which
    // owns the state of the children used in it, as an `if`'s
    // arm does, so that state starts when the tab is built.
    let children = if panel {
        let tag = ctx.tag();
        let then = ctx.in_arm(tag, 0, None, |ctx| inline_nodes(children, subst, ctx));
        then.map(|then| {
            vec![Node::When {
                tag,
                cond: Expr::Bool(true, span),
                then,
                otherwise: Vec::new(),
                span,
            }]
        })
    } else {
        inline_nodes(children, subst, ctx)
    };
    ctx.tabs = tabs;
    out.push(Node::Element {
        tag: tag.to_owned(),
        positional: positional
            .iter()
            .map(|e| map_positional(tag, e, |e| subst_expr(e, subst)))
            .collect(),
        attrs,
        children: children?,
        span,
        instance: ctx.instance,
    });
    Ok(())
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn inline_compiled_use(
    name: &str,
    args: &[Attr],
    children: &[Node],
    span: Span,
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'_>,
    out: &mut Vec<Node>,
) -> Result<(), SyntaxError> {
    ctx.first_root = false;
    ctx.instances.push(Instance {
        component: name.to_owned(),
        parent: Some(ctx.instance),
        span: ctx.capture_callers.then_some(span),
    });
    let args = args
        .iter()
        .map(|a| Attr {
            name: a.name.clone(),
            value: subst_expr(&a.value, subst),
            span: a.span,
            written: a.written,
        })
        .collect();
    let children = if children.is_empty() {
        Vec::new()
    } else {
        inline_nodes(children, subst, ctx)?
    };
    out.push(Node::Use {
        name: name.to_owned(),
        args,
        children,
        span,
    });
    Ok(())
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn inline_let(
    name: &str,
    value: &Expr,
    body: &[Node],
    span: Span,
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'_>,
    out: &mut Vec<Node>,
) -> Result<(), SyntaxError> {
    let value = subst_expr(value, subst);
    let body = inline_nodes(body, subst, ctx)?;
    out.push(Node::Let {
        name: name.to_owned(),
        value,
        body,
        span,
    });
    Ok(())
}

#[inline(never)]
pub(super) fn inline_with_style(
    attrs: &[Attr],
    body: &[Node],
    span: Span,
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'_>,
    out: &mut Vec<Node>,
) -> Result<(), SyntaxError> {
    let attrs = attrs
        .iter()
        .map(|a| Attr {
            name: a.name.clone(),
            value: map_attr_value(a, |e| subst_expr(e, subst)),
            span: a.span,
            written: a.written,
        })
        .collect();
    let body = inline_nodes(body, subst, ctx)?;
    out.push(Node::WithStyle { attrs, body, span });
    Ok(())
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn inline_section(
    name: &str,
    attrs: &[Attr],
    when: Option<&Expr>,
    body: &[Node],
    span: Span,
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'_>,
    out: &mut Vec<Node>,
) -> Result<(), SyntaxError> {
    let attrs = attrs
        .iter()
        .map(|a| Attr {
            name: a.name.clone(),
            value: subst_expr(&a.value, subst),
            span: a.span,
            written: a.written,
        })
        .collect();
    let when = when.map(|w| subst_expr(w, subst));
    let body = inline_nodes(body, subst, ctx)?;
    out.push(Node::Section {
        name: name.to_owned(),
        attrs,
        when,
        body,
        span,
    });
    Ok(())
}

#[cfg(test)]
thread_local! {
    pub(super) static ARM_GATE_ARMS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static FORCE_ALL_ARM_GATES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn inline_match_arms(
    subject: &Expr,
    outcome: Option<&OutcomeSubject>,
    arms: &[ViewMatchArm],
    span: Span,
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'_>,
    out: &mut Vec<Node>,
) -> Result<(), SyntaxError> {
    let tag = ctx.tag();
    let subject = subst_expr(subject, subst);
    let outcome = outcome.map(|o| super::subst::subst_outcome_subject(o, subst));
    let inlined_arms = arms
        .iter()
        .enumerate()
        .map(|(i, arm)| {
            // Only an arm that can mount an instance has its gate read, so
            // only its gate, a `match` of every arm, is built.
            let build_gate = mounts(&arm.body);
            #[cfg(test)]
            let build_gate = build_gate || FORCE_ALL_ARM_GATES.with(|f| f.get());
            let gate = build_gate.then(|| arm_gate(&subject, outcome.as_deref(), arms, i, span));
            // What an arm binds has no value at the root, where a lifted
            // resource's arguments and gate are read.
            let bound = arm.pattern.bindings().iter().filter(|b| *b != "_");
            let depth = ctx.binders.len();
            ctx.binders.extend(bound.cloned());
            let body = ctx.in_arm(tag, i as u8, gate, |ctx| {
                inline_nodes(&arm.body, subst, ctx)
            });
            ctx.binders.truncate(depth);
            Ok(ViewMatchArm {
                pattern: arm.pattern.clone(),
                body: body?,
                span: arm.span,
            })
        })
        .collect::<Result<Vec<_>, SyntaxError>>()?;
    out.push(Node::MatchArms {
        tag,
        subject,
        outcome,
        arms: inlined_arms,
        span,
    });
    Ok(())
}

/// Whether `nodes` can mount a component instance: a use, or a fill whose
/// nodes the caller gives and which may hold one. Nothing under an arm
/// without either reads the arm's gate.
pub(super) fn mounts(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| {
        matches!(
            n,
            Node::Use { .. } | Node::Children { .. } | Node::Slot { .. }
        ) || n.child_lists().into_iter().any(mounts)
    })
}

/// What shows arm `shown` of a view `match`, read in the root's scope: the
/// same arms in the same order, binding nothing, true for that arm alone.
/// The first arm that matches shows, so an earlier arm's subject reads
/// false, and exhaustiveness is the view's own.
fn arm_gate(
    subject: &Expr,
    outcome: Option<&OutcomeSubject>,
    arms: &[ViewMatchArm],
    shown: usize,
    span: Span,
) -> Expr {
    #[cfg(test)]
    ARM_GATE_ARMS.with(|count| count.set(count.get() + arms.len()));
    let unbound = |pattern: &MatchPattern| match pattern {
        MatchPattern::Variant {
            qualifier,
            variant,
            bindings,
        } => MatchPattern::Variant {
            qualifier: qualifier.clone(),
            variant: variant.clone(),
            bindings: vec!["_".to_owned(); bindings.len()],
        },
        other => other.clone(),
    };
    Expr::EnumMatch {
        subject: Box::new(subject.clone()),
        outcome: outcome.map(|o| Box::new(o.clone())),
        arms: (arms.iter().enumerate())
            .map(|(i, arm)| EnumMatchArm {
                pattern: unbound(&arm.pattern),
                body: Expr::Bool(i == shown, arm.span),
                span: arm.span,
            })
            .collect(),
        span,
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn rename_match_arms(
    tag: u32,
    subject: &Expr,
    outcome: Option<&OutcomeSubject>,
    arms: &[ViewMatchArm],
    span: Span,
    map: &BTreeMap<String, String>,
    n: u32,
    discarded_slots: &BTreeSet<String>,
) -> Node {
    let binder = |name: &str| format!("{name}#view{n}");
    Node::MatchArms {
        tag,
        subject: renamed_locals(subject, map),
        outcome: outcome.map(|o| {
            Box::new(OutcomeSubject {
                name: o.name.clone(),
                is_mutation: o.is_mutation,
                gate: o.gate.as_deref().map(|g| Box::new(renamed_locals(g, map))),
            })
        }),
        arms: arms
            .iter()
            .map(|arm| {
                let mut inner = map.clone();
                let pattern = match &arm.pattern {
                    MatchPattern::Variant {
                        qualifier,
                        variant,
                        bindings,
                    } => MatchPattern::Variant {
                        qualifier: qualifier.clone(),
                        variant: variant.clone(),
                        bindings: bindings
                            .iter()
                            .map(|b| {
                                if b == "_" {
                                    b.clone()
                                } else {
                                    let fresh = binder(b);
                                    inner.insert(b.clone(), fresh.clone());
                                    fresh
                                }
                            })
                            .collect(),
                    },
                    other => other.clone(),
                };
                ViewMatchArm {
                    pattern,
                    body: rename_nodes(&arm.body, &inner, n, discarded_slots),
                    span: arm.span,
                }
            })
            .collect(),
        span,
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn rename_let(
    name: &str,
    value: &Expr,
    body: &[Node],
    span: Span,
    map: &BTreeMap<String, String>,
    n: u32,
    discarded_slots: &BTreeSet<String>,
) -> Node {
    let mut inner = map.clone();
    let fresh = format!("{name}#view{n}");
    inner.insert(name.to_owned(), fresh.clone());
    Node::Let {
        name: fresh,
        value: renamed_locals(value, map),
        body: rename_nodes(body, &inner, n, discarded_slots),
        span,
    }
}

#[inline(never)]
pub(super) fn rename_with_style(
    attrs: &[Attr],
    body: &[Node],
    span: Span,
    map: &BTreeMap<String, String>,
    n: u32,
    discarded_slots: &BTreeSet<String>,
) -> Node {
    Node::WithStyle {
        attrs: attrs
            .iter()
            .map(|a| Attr {
                name: a.name.clone(),
                value: map_attr_value(a, |e| renamed_locals(e, map)),
                span: a.span,
                written: a.written,
            })
            .collect(),
        body: rename_nodes(body, map, n, discarded_slots),
        span,
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn rename_section(
    name: &str,
    attrs: &[Attr],
    when: Option<&Expr>,
    body: &[Node],
    span: Span,
    map: &BTreeMap<String, String>,
    n: u32,
    discarded_slots: &BTreeSet<String>,
) -> Node {
    Node::Section {
        name: name.to_owned(),
        attrs: attrs
            .iter()
            .map(|a| Attr {
                name: a.name.clone(),
                value: renamed_locals(&a.value, map),
                span: a.span,
                written: a.written,
            })
            .collect(),
        when: when.map(|w| renamed_locals(w, map)),
        body: rename_nodes(body, map, n, discarded_slots),
        span,
    }
}
