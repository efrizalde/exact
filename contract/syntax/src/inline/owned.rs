//! Component-owned requests (LLP 1172.013 E9, LLP 1191 S4b).
//!
//! A child's data `resource`s and `mutation`s are lifted into the root, a
//! row of each for each use, renamed apart as its states are (`feed#3`), so
//! two uses of one component never share a request, an answer or a pending
//! send. A resource whose use sits under `if` arms or view `match` arms is
//! gated on what shows them: hiding an arm unmounts the instance and lets
//! its request go, and a reply to a request let go lands nowhere; showing
//! the arm again asks afresh. A mutation is lifted only where its use is never unmounted,
//! outside every region arm, so the session owns its sends as it owns the
//! root's. Every other placement is refused by name.
//!
//! Boot settlement asks a resource before the states of instances outside
//! every region start (they may read what it settles): the states a
//! component-owned resource reads start with the root's instead
//! ([`early_states`]).

use super::*;
use crate::ast::BinOp;

/// The root's name for each of `c`'s owned requests at use `n`: its data
/// resources and its mutations.
pub(super) fn names(c: &Component, n: u32) -> BTreeMap<String, String> {
    c.resources
        .iter()
        .filter(|r| !reads_device(r))
        .map(|r| &r.name)
        .chain(c.mutations.iter().map(|m| &m.name))
        .map(|name| (name.clone(), lifted(name, n)))
        .collect()
}

/// What shows the current site, read in the root's scope: `Some(None)`
/// outside every region arm, `Some(Some(gate))` under `if` and view `match`
/// arms only, and `None` under a row, an optional `match` arm or a tab
/// panel.
fn placement(ctx: &Ctx<'_>, span: crate::Span) -> Option<Option<Expr>> {
    ctx.gates
        .iter()
        .try_fold(None, |shown: Option<Expr>, gate| {
            let gate = gate.clone()?;
            Some(Some(match shown {
                None => gate,
                Some(outer) => Expr::Binary(BinOp::And, Box::new(outer), Box::new(gate), span),
            }))
        })
}

/// Lift `c`'s owned requests for use `n`. Return `None` when placement
/// rules refuse the use, so its body cannot read an unbound request.
/// `subst` maps the child's names to expressions at this use. `owned`
/// comes from [`names`]. A `routed` use mounts once per route visit.
#[allow(clippy::too_many_arguments)]
pub(super) fn lift(
    c: &Component,
    n: u32,
    owned: &BTreeMap<String, String>,
    subst: &BTreeMap<String, Expr>,
    value_names: &BTreeSet<String>,
    span: crate::Span,
    routed: bool,
    ctx: &mut Ctx<'_>,
) -> Option<Vec<Action>> {
    let name = &c.name;
    if let (Some(m), true) = (c.mutations.first(), routed) {
        ctx.refuse(
            "syntax-child-request-place",
            format!(
                "`{name}` is mounted per route visit and owns mutation `{}`; a screen is unmounted when its route leaves the stack, while a send may be out: declare the mutation in the root and pass `{name}` the action that sends it",
                m.name
            ),
            span,
        );
        return None;
    }
    let Some(shown) = placement(ctx, span) else {
        ctx.refuse(
            "syntax-child-request-place",
            format!(
                "`{name}` owns a request (a `resource` or `mutation`), and this use sits in a `for` row, an optional `match` arm or a tab panel, whose instances no root row can own yet: use `{name}` outside them or under an `if` or a view `match` arm, or declare the request in the root and pass its value and the actions that send it as props"
            ),
            span,
        );
        return None;
    };
    if let (Some(m), Some(_)) = (c.mutations.first(), &shown) {
        ctx.refuse(
            "syntax-child-request-place",
            format!(
                "`{name}` owns mutation `{}`, and this use sits under an `if` or a `match` arm, which unmounts it while a send may be out: use `{name}` outside every `if`, `for` and `match`, or declare the mutation in the root and pass `{name}` the action that sends it",
                m.name
            ),
            span,
        );
        return None;
    }
    // A state an arm instance owns, and a name a `match` arm binds, has no
    // value at the root, where a resource's arguments and gate are read.
    let mut framed: BTreeSet<String> = ctx
        .extra_states
        .iter()
        .filter(|(_, owner, _)| matches!(owner, Owner::Arm { .. }))
        .map(|(b, _, _)| b.name.clone())
        .chain(ctx.binders.iter().cloned())
        .collect();
    if shown.is_some() {
        framed.extend(c.states.iter().map(|s| lifted(&s.name, n)));
    }
    let mut renamed = Subst::new(subst, ctx.records).with_value_only(value_names);
    for r in c.resources.iter().filter(|r| owned.contains_key(&r.name)) {
        if r.each.is_some() {
            ctx.refuse(
                "syntax-child-request-place",
                format!(
                    "`{name}`'s resource `{}` is a list resource (`for … in`); a component owns one request per instance: render `{name}` in a `for` over the list instead, or declare the list resource in the root",
                    r.name
                ),
                r.span,
            );
            continue;
        }
        let (args, pages) = super::subst::subst_request(r, &mut renamed);
        let own = r.gate.as_ref().map(|g| subst_expr(g, &mut renamed));
        let gate = match (shown.clone(), own) {
            (Some(s), Some(g)) => Some(Expr::Binary(BinOp::And, Box::new(s), Box::new(g), span)),
            (s, g) => s.or(g),
        };
        let lifted = ResourceDecl {
            name: owned[&r.name].clone(),
            args,
            pages,
            gate,
            ..r.clone()
        };
        let read = lifted
            .request_reads()
            .into_iter()
            .find(|id| framed.contains(id));
        if let Some(state) = read {
            let state = state.split('#').next().unwrap_or(&state).to_string();
            ctx.refuse(
                "syntax-child-request-state",
                format!(
                    "`{name}`'s resource `{}` reads `{state}`, which this use's arm owns or binds and the root cannot read: pass the value as a prop from a component outside the arm, or use `{name}` outside every region",
                    r.name
                ),
                r.span,
            );
            continue;
        }
        ctx.owned.push(OwnedRow {
            name: owned[&r.name].clone(),
            component: name.clone(),
            span,
            shown: shown.clone(),
        });
        ctx.extra_resources.push(lifted);
    }
    let mut wrappers = Vec::new();
    for m in &c.mutations {
        let refreshes = (m.refreshes.iter())
            .map(|(r, at)| {
                let device = || hoisted(name, r);
                let root = owned.get(r).cloned().unwrap_or_else(device);
                (root, *at)
            })
            .collect();
        // A lifted action takes its captured props before the argument
        // supplied by the scheduler. A wrapper supplies those props.
        let mut continuation = |(a, at): &(String, crate::Span), failed: bool| match subst.get(a) {
            Some(Expr::Call(f, held, _)) if !held.is_empty() => {
                let kind = if failed { "failedWrapper" } else { "then" };
                let wrapper = lifted(&format!("@{kind}:{}", m.name), n);
                let mut args = held.clone();
                let mut params = Vec::new();
                if failed {
                    params.push(Param {
                        name: "@error".into(),
                        ty: Some(crate::TypeExpr::Named("Failure".into(), *at)),
                        span: *at,
                    });
                    args.push(Expr::Ident("@error".into(), *at));
                }
                wrappers.push(Action {
                    name: wrapper.clone(),
                    params,
                    requires: Vec::new(),
                    body: vec![Stmt::Call {
                        action: format!("{}{f}", calls::MARK),
                        args,
                        body: Vec::new(),
                        authored: usize::from(failed),
                        curried: 0,
                        binding: None,
                        span: *at,
                    }],
                    span: *at,
                });
                (wrapper, *at)
            }
            Some(Expr::Call(f, _, _)) => (f.clone(), *at),
            _ => (a.clone(), *at),
        };
        ctx.extra_mutations.push(MutationDecl {
            name: owned[&m.name].clone(),
            refreshes,
            then: m.then.as_ref().map(|a| continuation(a, false)),
            failed: m.failed.as_ref().map(|a| continuation(a, true)),
            ..m.clone()
        });
    }
    Some(wrappers)
}

impl ResourceDecl {
    /// Free value names in the request, gate, list and continuation, excluding their local binders.
    pub fn request_reads(&self) -> BTreeSet<String> {
        use super::routes::collect_expr_idents;
        let mut free = BTreeSet::new();
        let mut bound = BTreeSet::new();
        if let Some(gate) = &self.gate {
            collect_expr_idents(gate, &mut bound, &mut free);
        }
        if let Some(each) = &self.each {
            collect_expr_idents(&each.list, &mut bound, &mut free);
            bound.insert(each.item.clone());
            if let Some(key) = &each.key {
                collect_expr_idents(key, &mut bound, &mut free);
            }
        } else if let Some(pages) = &self.pages {
            bound.insert(pages.page.clone());
            bound.extend(pages.prev.iter().cloned());
            collect_expr_idents(&pages.next, &mut bound, &mut free);
            bound.clear();
            bound.insert(pages.cursor.clone());
        }
        for arg in &self.args {
            collect_expr_idents(arg, &mut bound, &mut free);
        }
        free
    }
}

/// The states of instances outside every region that a component-owned
/// resource's arguments or gate read, and the states those start from:
/// they start with the root's own, before boot settlement asks the
/// resource. One that starts from what only settlement gives (a resource,
/// a derive, a mutation's answer) is refused: the resource would be asked
/// before it has a value.
pub(super) fn early_states(
    root: &Component,
    owners: &[Owner],
    owned: &[OwnedRow],
    errors: &mut Vec<SyntaxError>,
) -> BTreeSet<usize> {
    let mut early = BTreeSet::new();
    if owned.is_empty() {
        return early;
    }
    let index: BTreeMap<&str, usize> = (root.states.iter().enumerate())
        .map(|(i, s)| (s.name.as_str(), i))
        .collect();
    let settled: BTreeSet<&str> = (root.resources.iter().map(|r| r.name.as_str()))
        .chain(root.derives.iter().map(|d| d.name.as_str()))
        .chain(root.mutations.iter().map(|m| m.name.as_str()))
        .collect();
    // The names an expression reads free: a callback's parameter, a `let`
    // or a `match` binding that shadows a root name reads its own value.
    let reads = |e: &Expr| -> Vec<String> {
        let mut free = BTreeSet::new();
        super::routes::collect_expr_idents(e, &mut BTreeSet::new(), &mut free);
        free.into_iter().collect()
    };
    let mut work: Vec<(usize, &str)> = Vec::new();
    for row in owned {
        let Some(r) = root.resources.iter().find(|r| r.name == row.name) else {
            continue;
        };
        for id in r.request_reads() {
            if let Some(&i) = index.get(id.as_str()) {
                work.push((i, &row.name));
            }
        }
    }
    let shown = |n: &str| n.split('#').next().unwrap_or(n).to_string();
    while let Some((i, resource)) = work.pop() {
        if owners.get(i) != Some(&Owner::Instance) || !early.insert(i) {
            continue;
        }
        let state = &root.states[i];
        for id in reads(&state.expr) {
            if settled.contains(id.as_str()) {
                let (resource, st, read) = (shown(resource), shown(&state.name), shown(&id));
                if !errors.iter().any(|e| e.span == state.span) {
                    errors.push(SyntaxError {
                        id: "syntax-child-request-state",
                        message: format!(
                            "resource `{resource}` reads state `{st}` when its component mounts, before anything settles, and `{st}` starts from `{read}`, which has no value until then: start `{st}` from a prop or a value that reads no resource, derive or mutation, or pass `{resource}`'s argument as a prop"
                        ),
                        span: state.span,
                    });
                }
            } else if let Some(&j) = index.get(id.as_str()) {
                work.push((j, resource));
            }
        }
    }
    early
}
