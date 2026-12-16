//! Contract vNext type-checking rules (LLP 1218.000):
//! - Typed `action(T...)` & explicit `action()` prop/event verification
//! - Bounded scalar refinements (`where lo..hi`, `where !isEmpty`)
//! - Dev-only typed holes (`?`) reporting expected type and in-scope bindings
//! - Compile-time `assert` typechecking
//! - Source-resident `preview` typechecking

use crate::{
    check_injects, component, infer, routes, uses, Ref, Scope, Shapes, Sink, Ty, TypeError, Types,
};
use contract_syntax::{Expr, File, Node, Span, Stmt, TypeExpr};
use std::collections::{BTreeMap, BTreeSet};

impl Shapes {
    /// Resolve `action(T1, T2, ...)` or `action()` into `Ty::Action(Some(Vec<Ty>))`.
    pub(crate) fn resolve_action_ty(&self, params: &[TypeExpr]) -> Result<Ty, TypeError> {
        let mut resolved = Vec::with_capacity(params.len());
        for p in params {
            resolved.push(self.resolve(p)?);
        }
        Ok(Ty::Action(Some(resolved)))
    }
}

/// Children are views over their props, checked standalone before the
/// root inlines them, so an error in a child is reported in its own terms.
pub(crate) fn check_children(file: &File, types: &mut Types, sink: &mut Sink) {
    // A child may own `state`, `derive`, `action`, and its instance's own
    // `resource`s and `mutation`s (LLP 1017 P4c; LLP 1172.013 E9), which
    // inlining lifts into the root a row per use; never a `task`: only the
    // root has a clock.
    for c in file.components.iter().skip(1) {
        let is_route_comp = types.shapes.route_components.contains(&c.name);
        let data = c
            .resources
            .iter()
            .any(|r| !contract_syntax::inline::reads_device(r));
        // A host's source has one answer for the app; a row per use would
        // ask it once for each instance.
        // A device fact's value is the same for every instance, gated or
        // not; a gated one's request row is its instance's own.
        let host = (c.resources.iter()).find(|r| {
            !contract_syntax::inline::device_fact(r) && exact_plan::host_owned_source(&r.source)
        });
        if let Some(r) = host.filter(|_| !is_route_comp) {
            let root = crate::tasks::declared_name(&file.components[0]);
            let child = crate::tasks::declared_name(c);
            sink.push(TypeError::new("type-child-resource", format!(
                    "`{}` is the host's, one answer for the app, so only the root (`{root}`) may declare a resource of it; `{}` is a child. Declare `resource {} = {}(…)` in `{root}` and pass `{}` its value as a prop",
                    r.source, child, r.name, r.source, child
                ), r.span));
        }
        if let Some(task) = c.tasks.first() {
            sink.push(TypeError::new(
                "type-child-resource", // The rule and the root lead: a root written
                // below its helpers reads as the child.
                crate::tasks::child_owns(crate::tasks::declared_name(&file.components[0]), c),
                task.span,
            ));
        }
        if is_route_comp && data {
            let state_names: BTreeSet<&str> = c.states.iter().map(|s| s.name.as_str()).collect();
            let resolved_derives = contract_syntax::inline::resolved_derives(c).unwrap_or_default();
            let state_derives: BTreeSet<&str> = resolved_derives
                .iter()
                .filter(|(_, e)| {
                    e.walk().any(
                        |n| matches!(n, Expr::Ident(id, _) if state_names.contains(id.as_str())),
                    )
                })
                .map(|(d, _)| d.name.as_str())
                .collect();
            for r in c
                .resources
                .iter()
                .filter(|r| !contract_syntax::inline::reads_device(r))
            {
                if r.keep {
                    sink.push(TypeError::new(
                        "type-route-resource-keep",
                        format!(
                            "route resource `{}` is visit-owned and cannot declare `keep`",
                            r.name
                        ),
                        r.span,
                    ));
                }
                let reads = r.request_reads();
                for expr in r
                    .args
                    .iter()
                    .chain(&r.gate)
                    .chain(r.pages.iter().map(|p| &p.next))
                {
                    if let Some(bad) = expr.walk().find_map(|n| match n {
                        Expr::Ident(id, sp)
                            if reads.contains(id)
                                && (state_names.contains(id.as_str())
                                    || state_derives.contains(id.as_str())) =>
                        {
                            Some((id.as_str(), *sp))
                        }
                        _ => None,
                    }) {
                        sink.push(TypeError::new("type-route-resource-state", format!(
                                "route resource `{}` cannot read visit-local state `{}`: pass it as a route query parameter or root state",
                                r.name, bad.0
                            ), bad.1));
                        break;
                    }
                }
            }
        }
    }
    for c in file.components.iter().skip(1) {
        let ct = component::check_component(c, types, None, sink);
        types.components.push(ct);
    }
}

/// Check child uses before the expanded root; return the boundary between
/// independent errors and errors substitution may have caused.
pub(crate) fn check_root(
    file: &File,
    types: &mut Types,
    expanded: &contract_syntax::Expanded,
    sink: &mut Sink,
) -> usize {
    let index = uses::component_index(file);
    for (c, ct) in file.components.iter().zip(&types.components).skip(1) {
        let scope = types.component_scope(c, ct);
        uses::walk_uses(&c.view, &scope, types, file, &index, true, sink);
    }
    let independent = sink.errors.len();
    let expansion = component::Expansion::checked(expanded, file, types);
    types.components[0] =
        component::check_component_expanded(&expanded.root, types, &expansion, &[], sink);
    let scope = types.component_scope(&expanded.root, &types.components[0]);
    // @ref LLP 1048.000 D2, LLP 1235 D1 — each route's `pages=` (pure expression or external source).
    for row in file.routes.iter().flat_map(|r| &r.rows) {
        for field in row.fields.iter().filter(|f| f.name == "pages") {
            sink.keep_unit(routes::pages_source(
                row,
                field,
                &mut types.components[0],
                &scope,
                &types.shapes,
            ));
        }
    }
    crate::enums::as_written(types, |types| {
        routes::check_route_guards(file, &scope, types, sink)
    });
    let root = &file.components[0];
    uses::walk_uses(&root.view, &scope, types, file, &index, true, sink);
    for b in &root.provides {
        sink.keep(infer(&b.expr, &scope, &types.shapes));
    }
    sink.keep_unit(check_injects(
        &root.view,
        &root.provides,
        &scope,
        types,
        file,
        &expanded.unexpanded,
    ));
    // Report the provider before repeated errors can fill the diagnostic limit.
    crate::held::root_derives(&expanded.root, &types.components[0], sink);
    independent
}

/// Run all Contract vNext type checks on `file`.
/// Returns immediately with zero allocations when no vNext constructs are present.
pub(crate) fn check_file(
    file: &File,
    types: &Types,
    expanded: &contract_syntax::Expanded,
    sink: &mut Sink,
) {
    let has_typed_action_prop = file.components.iter().any(|c| {
        c.props
            .iter()
            .any(|p| matches!(p.ty, Some(TypeExpr::Action(Some(_), _))))
    });
    if file.names.vnext().is_none() && !has_typed_action_prop {
        return;
    }

    // 1. Typed `action(T...)` and explicit `action()` verification.
    if has_typed_action_prop {
        check_typed_action_props(file, types, expanded, sink);
    }

    // 2. Bounded scalar refinements (`where lo..hi`, `where !isEmpty`).
    if let Some(vn) = file.names.vnext() {
        if !vn.refinements.is_empty() {
            crate::refinements::check(file, types, expanded, &vn.refinements, sink);
        }

        // 3. Compile-time `assert` typechecking (pure expressions & component scenarios).
        if !vn.asserts.is_empty() {
            check_asserts(file, types, sink);
        }
        if !vn.assert_scenarios.is_empty() {
            check_assert_scenarios(file, types, expanded, sink);
        }

        // 4. Source-resident `preview` typechecking.
        if !vn.previews.is_empty() {
            check_previews(file, types, sink);
        }

        // 5. Dev-only typed holes `?` diagnostics without cascade (`LLP 1223.003` D1).
        if !vn.holes.is_empty() {
            crate::holes::collect_and_report(file, types, expanded, &vn.holes, sink);
        }
    }
}

/// Verify typed `action(T...)` and explicit zero-arity `action()` props both
/// at every `Node::Use` call site and at call sites inside the declaring component.
fn check_typed_action_props(
    file: &File,
    types: &Types,
    expanded: &contract_syntax::Expanded,
    sink: &mut Sink,
) {
    // 1a. Check every `Node::Use` argument passed to a `TypeExpr::Action` prop.
    for (ci, c) in file.components.iter().enumerate() {
        let scope = if ci == 0 {
            types.component_scope(&expanded.root, &types.components[0])
        } else {
            types.component_scope(c, &types.components[ci])
        };
        walk_uses_for_typed_actions(&c.view, &scope, types, file, sink);
    }

    // 1b. Check internal calls inside each child component declaring a `TypeExpr::Action` prop.
    for (ci, c) in file.components.iter().enumerate() {
        let typed_props: BTreeMap<&str, Vec<Ty>> = c
            .props
            .iter()
            .filter_map(|p| {
                let TypeExpr::Action(Some(ps), _) = p.ty.as_ref()? else {
                    return None;
                };
                let resolved: Vec<Ty> = ps
                    .iter()
                    .map(|t| types.shapes.resolve(t).unwrap_or(Ty::Unknown))
                    .collect();
                Some((p.name.as_str(), resolved))
            })
            .collect();
        if typed_props.is_empty() {
            continue;
        }
        let scope = types.component_scope(c, &types.components[ci]);
        check_child_action_calls_in_view(&c.view, &typed_props, &scope, &types.shapes, sink);
        for action in &c.actions {
            let mut ascope = scope.clone();
            let locals: Vec<_> = action
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let ty =
                        p.ty.as_ref()
                            .and_then(|t| types.shapes.resolve(t).ok())
                            .unwrap_or(Ty::Unknown);
                    (p.name.clone(), Ref::Local(i as u32), ty)
                })
                .collect();
            ascope.push(locals);
            check_child_action_calls_in_stmts(
                &action.body,
                &typed_props,
                &ascope,
                &types.shapes,
                sink,
            );
        }
    }
}

fn walk_uses_for_typed_actions(
    nodes: &[Node],
    scope: &Scope,
    types: &Types,
    file: &File,
    sink: &mut Sink,
) {
    for n in nodes {
        match n {
            Node::Use {
                name,
                args,
                children,
                ..
            } => {
                walk_uses_for_typed_actions(children, scope, types, file, sink);
                let Some(target_c) = file.components.iter().find(|c| &c.name == name) else {
                    continue;
                };
                for p in &target_c.props {
                    let Some(TypeExpr::Action(Some(expected_exprs), _)) = &p.ty else {
                        continue;
                    };
                    let Some(arg) = args.iter().find(|a| a.name == p.name) else {
                        continue;
                    };
                    let Ok(Ty::Action(Some(expected))) =
                        types.shapes.resolve_action_ty(expected_exprs)
                    else {
                        continue;
                    };
                    let Ok(actual_ty) = infer(&arg.value, scope, &types.shapes) else {
                        continue;
                    };
                    let Ty::Action(actual_opt) = actual_ty else {
                        sink.push(TypeError::new(
                            "type-action-signature",
                            format!(
                                "prop `{}` expects `{}`, given `{actual_ty}`",
                                p.name,
                                Ty::Action(Some(expected))
                            ),
                            arg.span,
                        ));
                        continue;
                    };
                    // Legacy bare `action` prop (`Ty::Action(None)`) is an untyped wildcard.
                    let Some(actual) = actual_opt else {
                        continue;
                    };
                    if actual.len() != expected.len()
                        || !expected
                            .iter()
                            .zip(&actual)
                            .all(|(e, a)| e.unify(a).is_some())
                    {
                        sink.push(TypeError::new(
                            "type-action-signature",
                            format!(
                                "prop `{}` expects `{}`, given `{}`",
                                p.name,
                                Ty::Action(Some(expected)),
                                Ty::Action(Some(actual))
                            ),
                            arg.span,
                        ));
                    }
                }
            }
            Node::Element { children, .. } => {
                walk_uses_for_typed_actions(children, scope, types, file, sink);
            }
            Node::When {
                then, otherwise, ..
            } => {
                walk_uses_for_typed_actions(then, scope, types, file, sink);
                walk_uses_for_typed_actions(otherwise, scope, types, file, sink);
            }
            Node::Each {
                var,
                index,
                list,
                body,
                ..
            } => {
                let mut inner = scope.clone();
                let item_ty = infer(list, scope, &types.shapes)
                    .ok()
                    .and_then(|t| match t {
                        Ty::List(inner) | Ty::BoundedList(inner, _) => Some(*inner),
                        _ => None,
                    })
                    .unwrap_or(Ty::Unknown);
                let mut bindings = vec![(var.clone(), Ref::Local(0), item_ty)];
                if let Some(idx) = index {
                    bindings.push((idx.clone(), Ref::Local(1), Ty::Number));
                }
                inner.push(bindings);
                walk_uses_for_typed_actions(body, &inner, types, file, sink);
            }
            Node::Match {
                subject,
                some,
                none,
                ..
            } => {
                let mut inner = scope.clone();
                let val_ty = infer(subject, scope, &types.shapes)
                    .ok()
                    .and_then(|t| match t {
                        Ty::Option(inner) => Some(*inner),
                        _ => None,
                    })
                    .unwrap_or(Ty::Unknown);
                inner.push(vec![(some.0.clone(), Ref::Local(0), val_ty)]);
                walk_uses_for_typed_actions(&some.1, &inner, types, file, sink);
                walk_uses_for_typed_actions(none, scope, types, file, sink);
            }
            Node::MatchArms {
                subject,
                outcome,
                arms,
                ..
            } => {
                let kind =
                    crate::match_arms::classify(subject, outcome.as_deref(), scope, &types.shapes)
                        .unwrap_or(crate::match_arms::MatchKind::Unknown);
                for arm in arms {
                    let mut inner = scope.clone();
                    let binds =
                        crate::match_arms::arm_bindings_lenient(&kind, &arm.pattern, &types.shapes);
                    if !binds.is_empty() {
                        inner.push(
                            binds
                                .into_iter()
                                .enumerate()
                                .map(|(i, (b, t))| (b, Ref::Local(i as u32), t))
                                .collect(),
                        );
                    }
                    walk_uses_for_typed_actions(&arm.body, &inner, types, file, sink);
                }
            }
            Node::Let {
                name, value, body, ..
            } => {
                let ty = infer(value, scope, &types.shapes).unwrap_or(Ty::Unknown);
                let mut inner = scope.clone();
                inner.push(vec![(name.clone(), Ref::Local(0), ty)]);
                walk_uses_for_typed_actions(body, &inner, types, file, sink);
            }
            Node::WithStyle { body, .. } | Node::Section { body, .. } => {
                walk_uses_for_typed_actions(body, scope, types, file, sink);
            }
            Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {}
        }
    }
}

fn check_child_action_calls_in_view(
    nodes: &[Node],
    typed_props: &BTreeMap<&str, Vec<Ty>>,
    scope: &Scope,
    shapes: &Shapes,
    sink: &mut Sink,
) {
    for n in nodes {
        match n {
            Node::Element {
                tag,
                attrs,
                children,
                ..
            } => {
                let control = contract_syntax::payload_control(tag, attrs);
                for a in attrs {
                    check_handler_expr(
                        &a.name,
                        control,
                        &a.value,
                        typed_props,
                        scope,
                        shapes,
                        sink,
                    );
                }
                check_child_action_calls_in_view(children, typed_props, scope, shapes, sink);
            }
            Node::Use { children, .. } => {
                check_child_action_calls_in_view(children, typed_props, scope, shapes, sink);
            }
            Node::When {
                then, otherwise, ..
            } => {
                check_child_action_calls_in_view(then, typed_props, scope, shapes, sink);
                check_child_action_calls_in_view(otherwise, typed_props, scope, shapes, sink);
            }
            Node::Each {
                var,
                index,
                list,
                body,
                ..
            } => {
                let mut inner = scope.clone();
                let item_ty = infer(list, scope, shapes)
                    .ok()
                    .and_then(|t| match t {
                        Ty::List(i) | Ty::BoundedList(i, _) => Some(*i),
                        _ => None,
                    })
                    .unwrap_or(Ty::Unknown);
                let mut binds = vec![(var.clone(), Ref::Local(0), item_ty)];
                if let Some(idx) = index {
                    binds.push((idx.clone(), Ref::Local(1), Ty::Number));
                }
                inner.push(binds);
                check_child_action_calls_in_view(body, typed_props, &inner, shapes, sink);
            }
            Node::Match {
                subject,
                some,
                none,
                ..
            } => {
                let mut inner = scope.clone();
                let val_ty = infer(subject, scope, shapes)
                    .ok()
                    .and_then(|t| match t {
                        Ty::Option(i) => Some(*i),
                        _ => None,
                    })
                    .unwrap_or(Ty::Unknown);
                inner.push(vec![(some.0.clone(), Ref::Local(0), val_ty)]);
                check_child_action_calls_in_view(&some.1, typed_props, &inner, shapes, sink);
                check_child_action_calls_in_view(none, typed_props, scope, shapes, sink);
            }
            Node::MatchArms {
                subject,
                outcome,
                arms,
                ..
            } => {
                let kind = crate::match_arms::classify(subject, outcome.as_deref(), scope, shapes)
                    .unwrap_or(crate::match_arms::MatchKind::Unknown);
                for arm in arms {
                    let mut inner = scope.clone();
                    let binds =
                        crate::match_arms::arm_bindings_lenient(&kind, &arm.pattern, shapes);
                    if !binds.is_empty() {
                        inner.push(
                            binds
                                .into_iter()
                                .enumerate()
                                .map(|(i, (b, t))| (b, Ref::Local(i as u32), t))
                                .collect(),
                        );
                    }
                    check_child_action_calls_in_view(&arm.body, typed_props, &inner, shapes, sink);
                }
            }
            Node::Let {
                name, value, body, ..
            } => {
                let ty = infer(value, scope, shapes).unwrap_or(Ty::Unknown);
                let mut inner = scope.clone();
                inner.push(vec![(name.clone(), Ref::Local(0), ty)]);
                check_child_action_calls_in_view(body, typed_props, &inner, shapes, sink);
            }
            Node::WithStyle { body, .. } | Node::Section { body, .. } => {
                check_child_action_calls_in_view(body, typed_props, scope, shapes, sink);
            }
            Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {}
        }
    }
}

fn check_handler_expr(
    attr: &str,
    control: Option<&str>,
    expr: &Expr,
    typed_props: &BTreeMap<&str, Vec<Ty>>,
    scope: &Scope,
    shapes: &Shapes,
    sink: &mut Sink,
) {
    if !crate::payload::is_handler(attr, expr) {
        return;
    }
    let (name, args, span): (&str, &[Expr], Span) = match expr {
        Expr::Ident(n, sp) => (n.as_str(), &[], *sp),
        Expr::Call(n, args, sp) => (n.as_str(), args.as_slice(), *sp),
        _ => return,
    };
    let Some(expected) = typed_props.get(name) else {
        return;
    };
    let checked_attr = contract_syntax::typed_event(attr, control);
    if !crate::payload::handler_accepts(checked_attr, args.len(), expected) {
        sink.push(TypeError::new(
            "type-action-signature",
            format!(
                "`{name}` is declared `{}`, but `{attr}=` calls it with {} explicit argument(s)",
                Ty::Action(Some(expected.clone())),
                args.len()
            ),
            span,
        ));
        return;
    }
    for (i, (arg, want)) in args.iter().zip(expected).enumerate() {
        if let Ok(got) = infer(arg, scope, shapes) {
            if want.unify(&got).is_none() {
                sink.push(TypeError::new(
                    "type-action-signature",
                    format!(
                        "argument {} of `{name}` expects `{want}`, given `{got}`",
                        i + 1
                    ),
                    arg.span(),
                ));
            }
        }
    }
}

fn check_child_action_calls_in_stmts(
    stmts: &[Stmt],
    typed_props: &BTreeMap<&str, Vec<Ty>>,
    scope: &Scope,
    shapes: &Shapes,
    sink: &mut Sink,
) {
    for stmt in stmts {
        match stmt {
            Stmt::Command { name, args, span } => {
                if let Some(expected) = typed_props.get(name.as_str()) {
                    if args.len() != expected.len() {
                        sink.push(TypeError::new(
                            "type-action-signature",
                            format!(
                                "`{name}` is declared `{}`, but called with {} argument(s)",
                                Ty::Action(Some(expected.clone())),
                                args.len()
                            ),
                            *span,
                        ));
                    } else {
                        for (i, (arg, want)) in args.iter().zip(expected).enumerate() {
                            if let Ok(got) = infer(arg, scope, shapes) {
                                if want.unify(&got).is_none() {
                                    sink.push(TypeError::new("type-action-signature", format!(
                                            "argument {} of `{name}` expects `{want}`, given `{got}`",
                                            i + 1
                                        ), arg.span()));
                                }
                            }
                        }
                    }
                }
            }
            Stmt::If {
                then, otherwise, ..
            } => {
                check_child_action_calls_in_stmts(then, typed_props, scope, shapes, sink);
                check_child_action_calls_in_stmts(otherwise, typed_props, scope, shapes, sink);
            }
            Stmt::Match { some, none, .. } => {
                check_child_action_calls_in_stmts(&some.1, typed_props, scope, shapes, sink);
                check_child_action_calls_in_stmts(none, typed_props, scope, shapes, sink);
            }
            Stmt::MatchArms { arms, .. } => {
                for arm in arms {
                    check_child_action_calls_in_stmts(&arm.body, typed_props, scope, shapes, sink);
                }
            }
            Stmt::Call { body, .. } => {
                check_child_action_calls_in_stmts(body, typed_props, scope, shapes, sink);
            }
            Stmt::Let { .. }
            | Stmt::Assign { .. }
            | Stmt::Send { .. }
            | Stmt::Refresh { .. }
            | Stmt::More { .. }
            | Stmt::Retry { .. } => {}
        }
    }
}

/// Typecheck top-level pure `assert` declarations.
fn check_asserts(file: &File, types: &Types, sink: &mut Sink) {
    let scope = Scope::default();
    for a in file.asserts() {
        let tl = match infer(&a.lhs, &scope, &types.shapes) {
            Ok(t) => t,
            Err(e) => {
                sink.push(e);
                continue;
            }
        };
        if let Some(rhs) = &a.rhs {
            let tr = match infer(rhs, &scope, &types.shapes) {
                Ok(t) => t,
                Err(e) => {
                    sink.push(e);
                    continue;
                }
            };
            if tl.unify(&tr).is_none() {
                sink.push(TypeError::new(
                    "type-assert-mismatch",
                    format!("cannot assert `{tl}` === `{tr}`: sides have different types"),
                    a.span,
                ));
            }
        } else if tl != Ty::Bool && tl != Ty::Unknown {
            sink.push(TypeError::new(
                "type-assert-mismatch",
                format!("`assert` expects a `bool`, given `{tl}`"),
                a.span,
            ));
        }
    }
}

/// Typecheck build-time pure component state-transition `assert` scenarios (`LLP 1223.002` D2).
fn check_assert_scenarios(
    file: &File,
    types: &Types,
    expanded: &contract_syntax::Expanded,
    sink: &mut Sink,
) {
    let top_scope = Scope::default();
    for sc in file.assert_scenarios() {
        let Some(ci) = file.components.iter().position(|c| c.name == sc.component) else {
            sink.push(TypeError::new(
                "type-unknown-component",
                file.unknown_component_message(&sc.component),
                sc.span,
            ));
            continue;
        };
        let comp = &file.components[ci];
        let ct = &types.components[ci];

        // Check passed prop arguments in pure top-level scope.
        let mut provided: BTreeSet<&str> = BTreeSet::new();
        for arg in &sc.args {
            provided.insert(arg.name.as_str());
            let Some(pi) = comp.props.iter().position(|p| p.name == arg.name) else {
                sink.push(TypeError::new(
                    "type-unknown-prop",
                    format!("component `{}` has no prop `{}`", comp.name, arg.name),
                    arg.span,
                ));
                continue;
            };
            match infer(&arg.value, &top_scope, &types.shapes) {
                Ok(got) => {
                    let expected = &ct.props[pi];
                    if !matches!(expected, Ty::Action(_)) && got.unify(expected).is_none() {
                        sink.push(TypeError::new(
                            "type-mismatch",
                            format!(
                                "prop `{}.{}` expects `{expected}`, got `{got}`",
                                comp.name, arg.name
                            ),
                            arg.span,
                        ));
                    }
                }
                Err(e) => sink.push(e),
            }
        }
        // Check required non-action, non-default props are supplied.
        for (pi, p) in comp.props.iter().enumerate() {
            if provided.contains(p.name.as_str()) {
                continue;
            }
            if matches!(ct.props.get(pi), Some(Ty::Action(_))) {
                continue; // Omitted `action(...)` props receive `noop` stubs (`LLP 1223.002` D2).
            }
            if file.prop_default(&comp.name, &p.name).is_some() {
                continue;
            }
            sink.push(TypeError::new(
                "type-missing-prop",
                format!(
                    "`assert {}` is missing required prop `{}`",
                    comp.name, p.name
                ),
                sc.span,
            ));
        }

        let comp_scope = if ci == 0 {
            types.component_scope(&expanded.root, &types.components[0])
        } else {
            types.component_scope(comp, ct)
        };

        for step in &sc.steps {
            match step {
                contract_syntax::ast::vnext::AssertStep::Do { action, args, span } => {
                    let Some(ai) = comp.actions.iter().position(|a| a.name == *action) else {
                        sink.push(TypeError::new(
                            "type-unknown-action",
                            format!("component `{}` has no action `{action}`", comp.name),
                            *span,
                        ));
                        continue;
                    };
                    let expected_params = ct.actions.get(ai).map(Vec::as_slice).unwrap_or(&[]);
                    if args.len() != expected_params.len() {
                        sink.push(TypeError::new(
                            "type-action-arity",
                            format!(
                                "action `{}.{action}` expects {} argument(s), got {}",
                                comp.name,
                                expected_params.len(),
                                args.len()
                            ),
                            *span,
                        ));
                        continue;
                    }
                    for (arg, expected) in args.iter().zip(expected_params) {
                        match infer(arg, &top_scope, &types.shapes) {
                            Ok(got) => {
                                if got.unify(expected).is_none() {
                                    sink.push(TypeError::new("type-mismatch", format!(
                                            "argument to `{}.{action}` expects `{expected}`, got `{got}`",
                                            comp.name
                                        ), arg.span()));
                                }
                            }
                            Err(e) => sink.push(e),
                        }
                    }
                }
                contract_syntax::ast::vnext::AssertStep::Expect { lhs, rhs, span } => {
                    let tl = match infer(lhs, &comp_scope, &types.shapes) {
                        Ok(t) => t,
                        Err(e) => {
                            sink.push(e);
                            continue;
                        }
                    };
                    if let Some(r) = rhs {
                        let tr = match infer(r, &comp_scope, &types.shapes) {
                            Ok(t) => t,
                            Err(e) => {
                                sink.push(e);
                                continue;
                            }
                        };
                        if tl.unify(&tr).is_none() {
                            sink.push(TypeError::new(
                                "type-assert-mismatch",
                                format!(
                                    "cannot expect `{tl}` === `{tr}`: sides have different types"
                                ),
                                *span,
                            ));
                        }
                    } else if tl != Ty::Bool && tl != Ty::Unknown {
                        sink.push(TypeError::new(
                            "type-assert-mismatch",
                            format!("`expect` expects a `bool`, given `{tl}`"),
                            *span,
                        ));
                    }
                }
            }
        }
    }
}

/// Typecheck top-level `preview "..." (...)` blocks against declared components and props.
fn check_previews(file: &File, types: &Types, sink: &mut Sink) {
    let scope = Scope::default();
    for p in file.previews() {
        for opt in &p.options {
            sink.keep(infer(&opt.value, &scope, &types.shapes));
        }
        for prov in &p.provides {
            sink.keep(infer(&prov.expr, &scope, &types.shapes));
        }
        check_preview_nodes(&p.body, &scope, types, file, sink);
    }
}

fn check_preview_nodes(nodes: &[Node], scope: &Scope, types: &Types, file: &File, sink: &mut Sink) {
    for n in nodes {
        match n {
            Node::Use {
                name,
                args,
                children,
                span,
            } => {
                check_preview_nodes(children, scope, types, file, sink);
                let Some(ci) = file.components.iter().position(|c| &c.name == name) else {
                    sink.push(TypeError::new(
                        "type-preview-unknown-component",
                        file.unknown_component_message(name),
                        *span,
                    ));
                    continue;
                };
                let target_c = &file.components[ci];
                let target_t = &types.components[ci];
                for (i, prop) in target_c.props.iter().enumerate() {
                    let Some(arg) = args.iter().find(|a| a.name == prop.name) else {
                        if file.prop_default(&target_c.name, &prop.name).is_some()
                            || matches!(target_t.props[i], Ty::Action(_))
                        {
                            continue;
                        }
                        sink.push(TypeError::new(
                            "type-preview-prop",
                            format!(
                                "preview of `{name}` is missing required prop `{}`",
                                prop.name
                            ),
                            *span,
                        ));
                        continue;
                    };
                    if matches!(target_t.props[i], Ty::Action(_)) {
                        continue;
                    }
                    match infer(&arg.value, scope, &types.shapes) {
                        Ok(got) => {
                            if !crate::checks::accepts_expr(
                                &target_t.props[i],
                                &arg.value,
                                &got,
                                scope,
                                &types.shapes,
                            ) {
                                sink.push(TypeError::new(
                                    "type-preview-prop",
                                    format!(
                                        "preview prop `{}` expects `{}`, given `{got}`",
                                        prop.name, target_t.props[i]
                                    ),
                                    arg.span,
                                ));
                            }
                        }
                        Err(e) => sink.push(e),
                    }
                }
            }
            Node::Element {
                positional,
                attrs,
                children,
                ..
            } => {
                for e in positional {
                    sink.keep(infer(e, scope, &types.shapes));
                }
                for a in attrs {
                    sink.keep(infer(&a.value, scope, &types.shapes));
                }
                check_preview_nodes(children, scope, types, file, sink);
            }
            Node::When {
                cond,
                then,
                otherwise,
                ..
            } => {
                sink.keep(infer(cond, scope, &types.shapes));
                check_preview_nodes(then, scope, types, file, sink);
                check_preview_nodes(otherwise, scope, types, file, sink);
            }
            Node::Each { list, body, .. } => {
                sink.keep(infer(list, scope, &types.shapes));
                check_preview_nodes(body, scope, types, file, sink);
            }
            Node::Match {
                subject,
                some,
                none,
                ..
            } => {
                sink.keep(infer(subject, scope, &types.shapes));
                check_preview_nodes(&some.1, scope, types, file, sink);
                check_preview_nodes(none, scope, types, file, sink);
            }
            Node::MatchArms { subject, arms, .. } => {
                sink.keep(infer(subject, scope, &types.shapes));
                for arm in arms {
                    check_preview_nodes(&arm.body, scope, types, file, sink);
                }
            }
            Node::Let {
                name, value, body, ..
            } => {
                let ty = sink.keep(infer(value, scope, &types.shapes));
                let mut inner = scope.clone();
                inner.push(vec![(name.clone(), Ref::Local(0), ty)]);
                check_preview_nodes(body, &inner, types, file, sink);
            }
            Node::WithStyle { attrs, body, .. } => {
                for a in attrs {
                    sink.keep(infer(&a.value, scope, &types.shapes));
                }
                check_preview_nodes(body, scope, types, file, sink);
            }
            Node::Section {
                attrs, when, body, ..
            } => {
                for a in attrs {
                    sink.keep(infer(&a.value, scope, &types.shapes));
                }
                if let Some(w) = when {
                    sink.keep(infer(w, scope, &types.shapes));
                }
                check_preview_nodes(body, scope, types, file, sink);
            }
            Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {}
        }
    }
}
