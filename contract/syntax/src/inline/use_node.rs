//! Component use expansion has its own frame, separate from each view site.

use super::*;
use std::borrow::Cow;

#[cold]
fn refuse_missing_injects<'a>(
    c: &'a Component,
    span: crate::Span,
    ctx: &mut Ctx<'a>,
    missing: Vec<usize>,
) {
    let (at, absent) = ctx
        .missing_injects
        .entry((span, c.name.as_str()))
        .or_insert_with(|| {
            let at = ctx.errors.len();
            ctx.errors.push(SyntaxError {
                id: "syntax-missing-provide",
                message: String::new(),
                span,
            });
            (at, BTreeSet::new())
        });
    let previous = absent.len();
    absent.extend(missing);
    if previous == absent.len() {
        return;
    }
    let list = |suffix: &str| {
        absent
            .iter()
            .map(|&i| format!("`{}{suffix}`", c.injects[i].name))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let names = list("");
    let bindings = list(" = …");
    if previous > 0 {
        ctx.errors[*at].message = format!(
            "`{}` injects {names}. Each is missing on at least one path to this use. \
             Supply {bindings} in a `provide` section on every path.",
            c.name
        );
        return;
    }
    let them = if absent.len() == 1 { "it" } else { "them" };
    ctx.errors[*at].message = format!(
        "`{}` injects {names}, and no component above this use provides {them}: \
         in this component or one that uses it, write a `provide` section with \
         {bindings} indented under it",
        c.name,
    );
}

/// The component's names that a read takes as a value: its states, derives,
/// resources, mutations, and props and injects that are not actions.
fn value_names(c: &Component) -> BTreeSet<String> {
    c.states
        .iter()
        .chain(&c.derives)
        .map(|b| b.name.clone())
        .chain(c.resources.iter().map(|r| r.name.clone()))
        .chain(c.mutations.iter().map(|m| m.name.clone()))
        .chain(
            c.props
                .iter()
                .chain(&c.injects)
                .filter(|p| !p.ty.as_ref().is_some_and(is_action))
                .map(|p| p.name.clone()),
        )
        .collect()
}

/// Refuse a use of `name`, which `ctx.path` holds at `at`.
#[cold]
fn refuse_recursion(ctx: &mut Ctx<'_>, name: &str, at: usize, span: crate::Span) {
    let via = match &ctx.path[at + 1..] {
        [] => String::new(),
        names => format!(
            " (through {})",
            names
                .iter()
                .map(|n| format!("`{n}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    ctx.refuse(
        "syntax-inline-depth",
        format!("component `{name}` uses itself{via}: a component cannot recurse (LLP 1017.002); draw a tree's levels as rows of a `for` over its flattened list"),
        span,
    );
}

/// A component use, ready to inline: what [`prepare_use`] made of it.
struct Prepared<'a> {
    /// The callee's view, renamed apart for this use.
    view: Cow<'a, [Node]>,
    /// What the callee's names read at this use.
    subst: BTreeMap<String, Expr>,
    /// Lifted route-component resource identifiers for `pending`/`failed`/`refresh`.
    resources: BTreeMap<String, String>,
    value_only: BTreeSet<String>,
    fill: Option<Rc<Fill>>,
    instance: u32,
    /// The callee's `provide` bindings, in this use's scope.
    provides: Vec<(String, Expr)>,
}

/// Inline a component use. The stack holds this frame once for each use
/// being expanded, under every view site below it, so all the work done
/// before the callee's view is inlined is in [`prepare_use`], whose frame
/// (13 KiB in a debug build) is gone by then.
#[inline(never)]
pub(super) fn inline_use(
    node: &Node,
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'_>,
) -> Result<Vec<Node>, SyntaxError> {
    let Node::Use { name, .. } = node else {
        unreachable!("inline_use only receives uses")
    };
    let Some(prepared) = prepare_use(node, subst, ctx) else {
        return Ok(Vec::new());
    };
    let outer_fill = std::mem::replace(&mut ctx.fill, prepared.fill);
    let outer_instance = std::mem::replace(&mut ctx.instance, prepared.instance);
    // The child's `provide` section covers its whole view, after
    // the fill took the use site's (LLP 1035.005.000 D9).
    let outer_provides = ctx.provides.len();
    ctx.provides.extend(prepared.provides);
    ctx.depth += 1;
    ctx.path.push(name.clone());
    let records = ctx.records;
    let mut child = Subst::new(&prepared.subst, records)
        .with_value_only(&prepared.value_only)
        .with_resources(&prepared.resources);
    let body = inline_nodes(&prepared.view, &mut child, ctx);
    ctx.path.pop();
    ctx.depth -= 1;
    ctx.provides.truncate(outer_provides);
    ctx.fill = outer_fill;
    ctx.instance = outer_instance;
    let mut body = body?;
    if let Some(visit) = ctx
        .route_entry
        .as_ref()
        .filter(|visit| visit.parent_instance == ctx.instance && visit.depth == ctx.gates.len())
    {
        let root_has_nav_key = matches!(
            ctx.file.components.first().and_then(|c| c.view.first()),
            Some(Node::Element { attrs, .. }) if attrs.iter().any(|a| a.name == "navigationKey")
        );
        if root_has_nav_key && body.len() == 1 {
            if let Some(Node::Element { attrs, span, .. }) = body.first_mut() {
                if !attrs.iter().any(|a| a.name == "navigationKey") {
                    let sp = *span;
                    attrs.insert(
                        0,
                        Attr {
                            name: "navigationKey".into(),
                            value: Expr::Template(
                                vec![crate::ast::TemplatePart::Expr(Expr::Member(
                                    Box::new(Expr::Ident(visit.entry.clone(), sp)),
                                    "id".into(),
                                    sp,
                                ))],
                                sp,
                            ),
                            span: sp,
                            written: false,
                        },
                    );
                }
            }
        }
    }
    Ok(body)
}

pub(super) fn fill_prop_defaults(file: &File, c: &Component, args: &mut Vec<Attr>) {
    if file.vnext().is_none_or(|v| v.prop_defaults.is_empty()) {
        return;
    }
    for p in &c.props {
        if args.iter().any(|a| a.name == p.name) {
            continue;
        }
        if let Some(def) = file.prop_default(&c.name, &p.name) {
            args.push(Attr {
                name: p.name.clone(),
                value: def.clone(),
                span: p.span,
                written: false,
            });
        }
    }
}

#[cold]
#[inline(never)]
fn refuse_missing_props(c: &Component, args: &[Attr], span: crate::Span, ctx: &mut Ctx<'_>) {
    let mut effective = args.to_vec();
    fill_prop_defaults(ctx.file, c, &mut effective);
    ctx.refuse(
        "syntax-missing-prop",
        c.missing_props_message(&effective),
        span,
    );
}

#[inline(never)]
fn split_slot_children(children: &[Node]) -> (Vec<Node>, BTreeMap<String, Vec<Node>>) {
    let mut default_nodes = Vec::new();
    let mut named: BTreeMap<String, Vec<Node>> = BTreeMap::new();
    for ch in children {
        if let Node::Section { name, body, .. } = ch {
            named
                .entry(name.clone())
                .or_default()
                .extend_from_slice(body);
        } else {
            default_nodes.push(ch.clone());
        }
    }
    (default_nodes, named)
}

/// Check a use, lift the callee's declarations into the root, and rename
/// its view apart: `None` when the use is refused.
#[inline(never)]
fn prepare_use<'a>(
    node: &Node,
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'a>,
) -> Option<Prepared<'a>> {
    let Node::Use {
        name,
        args,
        children,
        span,
    } = node
    else {
        unreachable!("prepare_use only receives uses")
    };
    if ctx.depth > 32 {
        ctx.refuse(
            "syntax-inline-depth",
            format!("component `{name}` nests too deeply (a cycle?)"),
            *span,
        );
        return None;
    }
    let Some(c) = ctx
        .component_index
        .get(name.as_str())
        .map(|&idx| &ctx.file.components[idx])
    else {
        let message = ctx.file.unknown_component_message(name);
        ctx.refuse("syntax-unknown-component", message, *span);
        return None;
    };
    // A use of a component already being inlined above it never ends; with
    // two such uses, expansion doubled for 32 levels before the depth bound.
    if let Some(at) = ctx.path.iter().position(|c| c == name) {
        refuse_recursion(ctx, name, at, *span);
        return None;
    }
    // Renaming walks the child's authored tree while the caller's inline
    // frames remain live. Refuse an over-deep expansion before that walk.
    let Some(rename) = needs_rename(
        &c.view,
        ctx.file,
        &ctx.component_index,
        ctx.discarded_slots,
        ctx.site_depth,
    ) else {
        ctx.refuse(
            "syntax-inline-depth",
            "inlined views nest more than 256 sites deep",
            *span,
        );
        return None;
    };
    let mut child_subst: BTreeMap<String, Expr> = BTreeMap::new();
    if c.props.iter().any(|p| {
        !args.iter().any(|a| a.name == p.name) && ctx.file.prop_default(&c.name, &p.name).is_none()
    }) {
        refuse_missing_props(c, args, *span, ctx);
    }
    for p in &c.props {
        let value = if let Some(a) = args.iter().find(|a| a.name == p.name) {
            // The argument is an expression in the parent's scope: substitute the parent's own substitutions first.
            subst_expr(&a.value, subst)
        } else if let Some(def) = ctx.file.prop_default(&c.name, &p.name) {
            def.clone()
        } else {
            child_subst.insert(p.name.clone(), absent(*span));
            continue;
        };
        // A `none` or `[]` in it is typed by the prop's declaration,
        // not left `?` for the child's reads to trip on.
        let value = match &p.ty {
            Some(ty)
                if untyped_leaf(&value)
                    || ty.contains_enum()
                    || (ctx.typed_props && !is_action(ty)) =>
            {
                let span = value.span();
                Expr::Typed(Box::new(value), ty.clone(), span)
            }
            _ => value,
        };
        child_subst.insert(p.name.clone(), value);
    }
    let mut missing = Vec::new();
    for (index, p) in c.injects.iter().enumerate() {
        let Some((_, e)) = ctx.provides.iter().rev().find(|(n, _)| n == &p.name) else {
            missing.push(index);
            child_subst.insert(p.name.clone(), absent(*span));
            continue;
        };
        let e = match &p.ty {
            Some(ty) if ctx.typed_props && !is_action(ty) => {
                Expr::Typed(Box::new(e.clone()), ty.clone(), e.span())
            }
            _ => e.clone(),
        };
        child_subst.insert(p.name.clone(), e);
    }
    if !missing.is_empty() {
        refuse_missing_injects(c, *span, ctx, missing);
    }
    // The child's own `state`, `derive`, and `action` (LLP 1017 P4c):
    // renamed apart with this use's number and lifted into the
    // root — a derive as an expression substituted at each read.
    *ctx.counter += 1;
    let n = *ctx.counter;
    let owner = ctx.arms.last().copied().unwrap_or(Owner::Instance);
    let instance = ctx.instances.len() as u32;
    ctx.instances.push(Instance {
        component: name.clone(),
        parent: Some(ctx.instance),
        span: ctx.capture_callers.then_some(*span),
    });
    for prop in c
        .props
        .iter()
        .chain(&c.injects)
        .filter(|p| !p.ty.as_ref().is_some_and(is_action))
    {
        let expr = &child_subst[&prop.name];
        if !matches!(
            expr,
            Expr::Ident(..) | Expr::Number(..) | Expr::Str(..) | Expr::Bool(..) | Expr::None(..)
        ) {
            ctx.thunks.push(Thunk {
                name: format!("@argument:{}#{n}", prop.name),
                expr: expr.clone(),
                owner,
                instance,
                span: prop.span,
            });
        }
    }
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for st in &c.states {
        names.insert(st.name.clone(), lifted(&st.name, n));
    }
    for a in &c.actions {
        names.insert(a.name.clone(), lifted(&a.name, n));
    }
    for st in &c.states {
        child_subst.insert(st.name.clone(), Expr::Ident(names[&st.name].clone(), *span));
    }
    // Its device facts read the root's one resource for them.
    for r in c.resources.iter().filter(|r| super::reads_device(r)) {
        child_subst.insert(
            r.name.clone(),
            Expr::Ident(super::hoisted(&c.name, &r.name), *span),
        );
    }
    let value_names = value_names(c);
    // Closure-convert child props/injects into hidden action
    // parameters. A handler evaluates these curried arguments
    // at its exact node site, so intervening `if`/`match`
    // frames and arbitrarily nested rows cannot change what the
    // lifted action reads.
    let captures: Vec<(Param, Expr, String)> = c
        .props
        .iter()
        .chain(&c.injects)
        .filter(|prop| !prop.ty.as_ref().is_some_and(is_action))
        .enumerate()
        .map(|(i, prop)| {
            let hidden = format!("@capture:{n}:{i}");
            (
                Param {
                    name: hidden.clone(),
                    ty: prop.ty.clone(),
                    span: prop.span,
                },
                child_subst[&prop.name].clone(),
                prop.name.clone(),
            )
        })
        .collect();
    // An action prop or injected action an action calls (LLP
    // 1089 D7): the action it names and the arguments it was
    // curried with, captured as the props above are (they are
    // the parent's), and where it was bound.
    let mut captures = captures;
    let mut called: BTreeMap<String, (String, Vec<Expr>, crate::Span)> = BTreeMap::new();
    for (pi, prop) in c.props.iter().chain(&c.injects).enumerate() {
        let is_action = prop.ty.as_ref().is_some_and(|ty| {
            matches!(ty, TypeExpr::Action(Some(_), _))
                || ((matches!(ty, TypeExpr::Action(None, _))
                    || matches!(ty, TypeExpr::Named(name, _) if name == "action"))
                    && !ctx.file.shapes.iter().any(|s| s.name == "action"))
        });
        let used = is_action
            && !crate::HOST_COMMANDS.contains(&prop.name.as_str())
            && c.actions.iter().any(|a| commands(&a.body, &prop.name));
        let Some(value) = child_subst.get(&prop.name).filter(|_| used) else {
            continue;
        };
        let (target, curried) = match value {
            Expr::Ident(target, _) => (target.clone(), Vec::new()),
            Expr::Call(target, curried, _) => (target.clone(), curried.clone()),
            other => {
                ctx.refuse(
                                "syntax-call-target",
                                format!("`{}` is called by an action, so it must name an action, as `{}=act` or `{}=act(args)` does", prop.name, prop.name, prop.name),
                                other.span(),
                            );
                // Keep the call marked; an unknown command here would only
                // repeat this binding's refusal in the child's body.
                ("?".into(), Vec::new())
            }
        };
        let binding = args.iter().find(|a| a.name == prop.name);
        let written = match binding.map(|a| &a.value) {
            Some(Expr::Call(_, args, _)) => args.as_slice(),
            _ => &[],
        };
        // Substitution prepends the arguments the action prop's value carries.
        // Record only arguments written at this use whose span survived substitution.
        let inherited = curried.len().saturating_sub(written.len());
        let mut held = Vec::new();
        for (j, arg) in curried.into_iter().enumerate() {
            let hidden = format!("@capture:{n}:a{pi}:{j}");
            let written = j.checked_sub(inherited).and_then(|i| written.get(i));
            if written.is_some_and(|e| e.span() == arg.span()) {
                ctx.curried_args
                    .insert(hidden.clone(), (arg.clone(), owner));
            }
            held.push(Expr::Ident(hidden.clone(), prop.span));
            captures.push((
                Param {
                    name: hidden,
                    ty: None,
                    span: prop.span,
                },
                arg,
                String::new(),
            ));
        }
        called.insert(
            prop.name.clone(),
            (target, held, binding.map_or(value.span(), |a| a.span)),
        );
    }
    // Resolve derives in the child's own scope before substituting
    // parent expressions for props. That distinction is what
    // keeps a parent `a` passed through a prop from being mistaken
    // for the child's derive `a`.
    // A resolved derive reads no other derive by name, so every
    // one is substituted against the same props, states and actions.
    let records = ctx.records;
    let derives = if let Some(cached) = ctx.resolved_derives_cache.get(c.name.as_str()) {
        Rc::clone(cached)
    } else {
        let resolved = match resolved_derives(c) {
            Ok(list) => {
                let rc = Rc::new(list);
                ctx.resolved_derives_cache
                    .insert(c.name.as_str(), Rc::clone(&rc));
                rc
            }
            Err(e) => {
                ctx.errors.push(e);
                Rc::new(c.derives.iter().map(|d| (d, absent(d.span))).collect())
            }
        };
        resolved
    };
    // Visit-owned resources declared on a declarative route component: lift
    // each non-device resource into a root `each` resource keyed by `@rv.id`
    // over the route's active visits, so concurrent visits own independent
    // request lifecycles and cross-entity `replace`/Back retire them cleanly.
    let mut lifted_resources: BTreeMap<String, String> = BTreeMap::new();
    let mut action_resource_lookups: Vec<(String, Expr)> = Vec::new();
    let data_resources: Vec<&ResourceDecl> = c
        .resources
        .iter()
        .filter(|r| !super::reads_device(r))
        .collect();
    let route = ctx
        .route_entry
        .as_ref()
        .filter(|visit| visit.depth == ctx.gates.len())
        .and_then(|visit| {
            let routes = ctx.file.routes.as_ref()?;
            routes
                .rows
                .iter()
                .any(|r| r.name == visit.route)
                .then_some((routes, visit))
        });
    let routed = route.is_some();
    // Every other request the child declares is its instance's own
    // (`owned`): read by its root name at this use.
    let mut owned = super::owned::names(c, n);
    if routed {
        owned.retain(|name, _| c.mutations.iter().any(|m| &m.name == name));
    }
    // A mutation's name is a send's target; a resource's is a `refresh`'s,
    // which an action parameter of the same name does not shadow.
    for (child, root) in &owned {
        child_subst.insert(child.clone(), Expr::Ident(root.clone(), *span));
        if c.mutations.iter().any(|m| &m.name == child) {
            names.insert(child.clone(), root.clone());
        } else {
            lifted_resources.insert(child.clone(), root.clone());
        }
    }
    if let Some((routes_decl, visit)) = route.filter(|_| !data_resources.is_empty()) {
        let entry_var = visit.entry.clone();
        let visits_expr =
            super::routes::route_visits_expr(ctx.file, routes_decl, &visit.route, *span);
        // Actual arguments have already passed through every enclosing
        // component. Evaluate them with the resource family's visit as the binder.
        let visit_row = BTreeMap::from([(entry_var.clone(), "@rv".to_owned())]);
        let mut rename = Subst::values(&visit_row, records);
        let mut visit_subst: BTreeMap<_, _> = child_subst
            .iter()
            .filter(|(name, _)| value_names.contains(*name))
            .map(|(name, value)| (name.clone(), subst_expr(value, &mut rename)))
            .collect();
        for r in &data_resources {
            visit_subst.insert(r.name.clone(), Expr::Ident(lifted(&r.name, n), r.span));
        }
        for (d, dexpr) in derives.iter() {
            let mut vs = Subst::new(&visit_subst, records).with_value_only(&value_names);
            let resolved = subst_expr(dexpr, &mut vs);
            visit_subst.insert(d.name.clone(), resolved);
        }
        let visit_capture = format!("@capture:{n}:visit");
        captures.push((
            Param {
                name: visit_capture.clone(),
                ty: Some(TypeExpr::Named("number".into(), *span)),
                span: *span,
            },
            Expr::Member(
                Box::new(Expr::Ident(entry_var.clone(), *span)),
                "id".into(),
                *span,
            ),
            String::new(),
        ));
        let local: BTreeSet<_> = c
            .states
            .iter()
            .map(|s| lifted(&s.name, n))
            .chain(data_resources.iter().map(|r| lifted(&r.name, n)))
            .collect();
        for r in &data_resources {
            if r.pages.is_some() {
                ctx.refuse(
                    "syntax-resource-pages-for",
                    "route screens and their subsections own one request per visit. Declare the paginated resource in the root and pass its pages and actions as props",
                    r.span,
                );
                continue;
            }
            let lifted_name = lifted(&r.name, n);
            let mut vs = Subst::new(&visit_subst, records).with_value_only(&value_names);
            let r_args: Vec<_> = r.args.iter().map(|a| subst_expr(a, &mut vs)).collect();
            let r_gate = r.gate.as_ref().map(|g| subst_expr(g, &mut vs));
            if r.keep || r.each.is_some() {
                ctx.refuse("syntax-child-request-place", format!(
                    "route resource `{}` owns one request per visit: declare it without `keep` or a second `for`", r.name
                ), r.span);
                continue;
            }
            let mut reads = BTreeSet::new();
            for e in r_args.iter().chain(&r_gate) {
                subst::SubstitutionValue::free_names(e, &mut reads);
            }
            if let Some(name) = reads.iter().find(|name| {
                local.contains(*name)
                    || (name.contains('#')
                        && ctx.extra_states.iter().any(|(s, owner, _)| {
                            matches!(owner, Owner::Arm { .. }) && &s.name == *name
                        }))
            }) {
                let authored = name.split('#').next().unwrap_or(name);
                ctx.refuse(
                    "syntax-child-request-state",
                    format!("route resource `{}` reads visit-local `{authored}`: pass a route parameter or a value available at the root", r.name),
                    r.span,
                );
                continue;
            }
            ctx.extra_resources.push(ResourceDecl {
                name: lifted_name.clone(),
                source: r.source.clone(),
                args: r_args,
                identity: r.identity,
                pages: None,
                each: Some(crate::ast::ResourceEach {
                    item: "@rv".into(),
                    list: visits_expr.clone(),
                    key: Some(Expr::Member(
                        Box::new(Expr::Ident("@rv".into(), r.span)),
                        "id".into(),
                        r.span,
                    )),
                    span: r.span,
                }),
                gate: r_gate,
                shape: r.shape.clone(),
                placeholder: None,
                transient: r.transient,
                keep: false,
                span: r.span,
            });
            let fallback = super::routes::zero_expr_for_type(
                &r.shape,
                r.placeholder.as_ref(),
                ctx.file,
                r.span,
            );
            let view_lookup = super::routes::route_resource_lookup_expr(
                &visits_expr,
                &lifted_name,
                Expr::Member(
                    Box::new(Expr::Ident(entry_var.clone(), r.span)),
                    "id".into(),
                    r.span,
                ),
                fallback.clone(),
                r.span,
            );
            let action_lookup = super::routes::route_resource_lookup_expr(
                &visits_expr,
                &lifted_name,
                Expr::Ident(visit_capture.clone(), r.span),
                fallback,
                r.span,
            );
            ctx.thunks.push(Thunk {
                name: format!("@route_res:{}#{n}", r.name),
                expr: view_lookup.clone(),
                owner,
                instance,
                span: r.span,
            });
            lifted_resources.insert(r.name.clone(), lifted_name);
            child_subst.insert(r.name.clone(), view_lookup);
            action_resource_lookups.push((r.name.clone(), action_lookup));
        }
    }
    let resolve = |map: &BTreeMap<String, Expr>| {
        let mut base = Subst::new(map, records)
            .with_value_only(&value_names)
            .with_resources(&lifted_resources);
        derives
            .iter()
            .map(|(d, expr)| (*d, subst_expr(expr, &mut base)))
            .collect::<Vec<_>>()
    };
    let mut actions = Vec::with_capacity(c.actions.len());
    if !c.actions.is_empty() {
        let mut scope = BTreeMap::new();
        for (p, _, source) in &captures {
            if !source.is_empty() {
                scope.insert(source.clone(), Expr::Ident(p.name.clone(), p.span));
            }
        }
        for st in &c.states {
            scope.insert(
                st.name.clone(),
                Expr::Ident(names[&st.name].clone(), st.span),
            );
        }
        for r in c.resources.iter().filter(|r| super::reads_device(r)) {
            scope.insert(
                r.name.clone(),
                Expr::Ident(super::hoisted(&c.name, &r.name), r.span),
            );
        }
        scope.extend(action_resource_lookups);
        for (name, root) in &owned {
            scope.insert(name.clone(), Expr::Ident(root.clone(), *span));
        }
        for (d, expr) in resolve(&scope) {
            scope.insert(d.name.clone(), expr);
        }
        let mut shared = Subst::new(&scope, records)
            .with_value_only(&value_names)
            .with_resources(&lifted_resources)
            .into_calls(&scope);
        let mut held = BTreeMap::new();
        for a in &c.actions {
            // A parameter hides a component name only in the caller.
            let body = if a.params.iter().any(|p| scope.contains_key(&p.name)) {
                let mut local = scope.clone();
                for p in &a.params {
                    local.remove(&p.name);
                }
                let mut caller = Subst::new(&local, records)
                    .with_value_only(&value_names)
                    .with_resources(&lifted_resources)
                    .into_calls(&scope);
                subst_stmts(&a.body, &mut caller, &names)
            } else {
                subst_stmts(&a.body, &mut shared, &names)
            };
            // Derives and sibling calls are expanded. Marking prop calls
            // exposes their curried arguments to the same scan.
            let body = call_marked(body, &called);
            let mut reads = BTreeSet::new();
            if !captures.is_empty() {
                derives::stmt_reads(&body, &mut reads);
            }
            let mut params = Vec::new();
            let mut args = Vec::new();
            let mut bindings = Vec::new();
            for (p, value, _) in &captures {
                if reads.contains(p.name.as_str()) {
                    params.push(p.clone());
                    args.push(value.clone());
                    bindings.push(p);
                } else if p.ty.is_none() {
                    // A handler can still type a sibling's curried argument
                    // in its scope without passing it at dispatch.
                    ctx.sibling_captures
                        .entry(p.name.clone())
                        .or_insert_with(|| value.clone());
                }
            }
            let name = &names[&a.name];
            if !bindings.is_empty() {
                held.insert(name.as_str(), bindings);
            }
            child_subst.insert(a.name.clone(), Expr::Call(name.clone(), args, *span));
            params.extend(a.params.iter().cloned());
            actions.push(Action {
                name: name.clone(),
                params,
                requires: Vec::new(),
                body,
                span: a.span,
            });
        }
        if !held.is_empty() {
            for action in &mut actions {
                bind_captures(&mut action.body, &held);
            }
        }
    }
    for (derive, expr) in resolve(&child_subst) {
        ctx.thunks.push(Thunk {
            name: lifted(&derive.name, n),
            expr: expr.clone(),
            owner,
            instance,
            span: derive.span,
        });
        child_subst.insert(derive.name.clone(), expr);
    }
    if !owned.is_empty() {
        let thens =
            super::owned::lift(c, n, &owned, &child_subst, &value_names, *span, routed, ctx)?;
        ctx.requests
            .extend(owned.values().map(|r| (r.clone(), (owner, instance))));
        ctx.extra_actions
            .extend(thens.into_iter().map(|a| (a, instance)));
    }
    let mut child = Subst::new(&child_subst, records)
        .with_value_only(&value_names)
        .with_resources(&lifted_resources);
    for st in &c.states {
        ctx.extra_states.push((
            Binding {
                name: names[&st.name].clone(),
                expr: subst_expr(&st.expr, &mut child),
                span: st.span,
            },
            owner,
            instance,
        ));
    }
    ctx.extra_actions
        .extend(actions.into_iter().map(|a| (a, instance)));
    if !children.is_empty() && !c.slot {
        ctx.refuse(
            "syntax-no-slot",
            format!("`{name}` declares no `slot`, so nothing can be indented under it"),
            children[0].span(),
        );
    }
    // The fill is the use site's: inlined in this scope, at each
    // `children` node (or named `@slot` placeholder) of the child's view.
    let fill = (c.slot && !ctx.discarded_slots.contains(name)).then(|| {
        let (default_nodes, named) = split_slot_children(children);
        Rc::new(Fill {
            nodes: default_nodes,
            named,
            subst: subst.map().clone(),
            value_only: subst.value_only.clone(),
            provider_depth: ctx.provides.len(),
            outer: ctx.fill.clone(),
            instance: ctx.instance,
            path: ctx.path.clone(),
        })
    });
    // Inlining can read the original view until the instance needs its own
    // binders, a pruned slot fill or a rewritten prop expression.
    let mut view = if rename {
        Cow::Owned(rename_nodes(
            &c.view,
            &BTreeMap::new(),
            n,
            ctx.discarded_slots,
        ))
    } else {
        Cow::Borrowed(c.view.as_slice())
    };
    if let Err(e) = share_instance_props(c, &mut view, &child_subst, &derives, &value_names, ctx) {
        ctx.refuse(e.id, e.message, e.span);
        return None;
    }
    let provides = c
        .provides
        .iter()
        .map(|b| (b.name.clone(), subst_expr(&b.expr, &mut child)))
        .collect();
    Some(Prepared {
        view,
        subst: child_subst,
        resources: lifted_resources,
        value_only: value_names,
        fill,
        instance,
        provides,
    })
}

fn expr_mentions_free(expr: &Expr, names: &BTreeSet<&str>) -> bool {
    if names.is_empty() {
        return false;
    }
    match expr {
        Expr::Ident(n, _) => names.contains(n.as_str()),
        _ => expr.scoped_operands().any(|(child, binds)| {
            if binds.iter().any(|b| names.contains(b)) {
                let remaining: BTreeSet<&str> = names
                    .iter()
                    .copied()
                    .filter(|n| !binds.contains(n))
                    .collect();
                expr_mentions_free(child, &remaining)
            } else {
                expr_mentions_free(child, names)
            }
        }),
    }
}

/// Share the instance's repeated computed prop and inject reads in its
/// renamed view (`share_view_props`).
fn share_instance_props(
    c: &Component,
    view: &mut Cow<'_, [Node]>,
    child_subst: &BTreeMap<String, Expr>,
    derives: &[(&Binding, Expr)],
    value_names: &BTreeSet<String>,
    ctx: &Ctx<'_>,
) -> Result<(), SyntaxError> {
    let shared: BTreeSet<_> = c
        .props
        .iter()
        .chain(&c.injects)
        .filter(|p| !p.ty.as_ref().is_some_and(is_action))
        .filter(|p| computed(&child_subst[&p.name]))
        .filter(|p| {
            let readers = ctx.clock_readers.get_or_init(|| clock_readers(ctx.file));
            !reads(&child_subst[&p.name]).any(|r| readers.contains(&r))
        })
        .map(|p| p.name.clone())
        .collect();
    if shared.is_empty() {
        return Ok(());
    }
    let derive_map = derives
        .iter()
        .map(|(d, e)| (d.name.clone(), e.clone()))
        .collect();
    let mut derive_subst = Subst::new(&derive_map, ctx.records).with_value_only(value_names);
    let actions = c
        .actions
        .iter()
        .map(|a| a.name.clone())
        .chain(
            c.props
                .iter()
                .chain(&c.injects)
                .filter(|p| p.ty.as_ref().is_some_and(is_action))
                .map(|p| p.name.clone()),
        )
        .collect();
    share_view_props(
        view.to_mut(),
        &mut derive_subst,
        &shared,
        &actions,
        c,
        ctx.file,
        &ctx.component_index,
    )
}

fn computed(mut e: &Expr) -> bool {
    while let Expr::Typed(inner, _, _) = e {
        e = inner;
    }
    !matches!(
        e,
        Expr::Ident(..) | Expr::Number(..) | Expr::Str(..) | Expr::Bool(..) | Expr::None(_)
    )
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Reader<'a> {
    Call(&'a str),
    Derive(&'a str),
}

fn reads(e: &Expr) -> impl Iterator<Item = Reader<'_>> {
    e.walk().filter_map(|e| match e {
        Expr::Call(name, _, _) => Some(Reader::Call(name)),
        Expr::Ident(name, _) => Some(Reader::Derive(name)),
        _ => None,
    })
}

/// Follow dependencies from the clock to its readers once per expansion.
fn clock_readers(file: &File) -> BTreeSet<Reader<'_>> {
    use Reader::{Call, Derive};
    let fns = file.fns.iter().map(|f| (Call(&f.name), &f.body));
    let derives = &file.components[0].derives;
    let mut declared = BTreeSet::new();
    let mut users: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (name, expr) in fns.chain(derives.iter().map(|d| (Derive(&d.name), &d.expr))) {
        if declared.insert(name) {
            for read in reads(expr) {
                users.entry(read).or_default().push(name);
            }
        }
    }
    let mut readers = BTreeSet::new();
    let mut pending = vec![Call("performanceNow")];
    while let Some(name) = pending.pop() {
        readers.insert(name);
        pending.extend(users.remove(&name).unwrap_or_default());
    }
    readers
}

/// Sharing stays within one binding, and so within one evaluation: the plan
/// has no value two bindings read, and only a binding's own refusal unsets
/// it, where a region subject's fails the render. A forwarded argument is one
/// expression wherever the callee reads it, its handlers included, so its
/// `let` is evaluated with it. Handlers keep their event-time reads, and an
/// action reference keeps the shape its callee calls.
#[allow(clippy::too_many_arguments)]
fn share_view_props(
    nodes: &mut [Node],
    derives: &mut Subst<'_, Expr>,
    shared: &BTreeSet<String>,
    actions: &BTreeSet<String>,
    c: &Component,
    file: &File,
    component_index: &std::collections::HashMap<&str, usize>,
) -> Result<(), SyntaxError> {
    let names_action =
        |e: &Expr| matches!(e, Expr::Ident(n, _) | Expr::Call(n, _, _) if actions.contains(n));
    let shared_refs: BTreeSet<&str> = shared.iter().map(String::as_str).collect();
    for node in nodes {
        // The first refusal is kept; the expression it refused stays as it was.
        let mut refused = None;
        let mut share = |e: &Expr| {
            let e = subst_expr(e, derives);
            if !expr_mentions_free(&e, &shared_refs) {
                return e;
            }
            derives::share_props(&e, shared, &c.name).unwrap_or_else(|error| {
                refused.get_or_insert(error);
                e
            })
        };
        match node {
            Node::Element {
                tag,
                positional,
                attrs,
                ..
            } => {
                for e in positional {
                    *e = map_positional(tag, e, &mut share);
                }
                for attr in attrs {
                    if names_action(&attr.value) {
                        continue;
                    }
                    attr.value = map_attr_value(attr, &mut share);
                }
            }
            Node::When { cond, .. } => *cond = share(cond),
            Node::Each { list, key, .. } => {
                *list = share(list);
                *key = share(key);
            }
            Node::Match { subject, .. } => *subject = share(subject),
            Node::MatchArms {
                subject, outcome, ..
            } => {
                *subject = share(subject);
                if let Some(o) = outcome {
                    if let Some(g) = &mut o.gate {
                        **g = share(g);
                    }
                }
            }
            Node::Let { value, .. } => *value = share(value),
            Node::WithStyle { attrs, .. } => {
                for attr in attrs {
                    attr.value = map_attr_value(attr, &mut share);
                }
            }
            Node::Section { attrs, when, .. } => {
                for attr in attrs {
                    attr.value = share(&attr.value);
                }
                if let Some(w) = when {
                    *w = share(w);
                }
            }
            Node::Use { name, args, .. } => {
                let callee = component_index
                    .get(name.as_str())
                    .map(|&idx| &file.components[idx]);
                for arg in args {
                    let value = callee.is_some_and(|c| {
                        c.props
                            .iter()
                            .any(|p| p.name == arg.name && !p.ty.as_ref().is_some_and(is_action))
                    });
                    if value && !names_action(&arg.value) {
                        arg.value = share(&arg.value);
                    }
                }
            }
            Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {}
        }
        if let Some(error) = refused {
            return Err(error);
        }
        for children in node.child_lists_mut() {
            share_view_props(children, derives, shared, actions, c, file, component_index)?;
        }
    }
    Ok(())
}

// The least fixed point matters for cycles: a slot reached again through a
// recursive component only renders a fill if another path reaches `children`.
// Each component is scanned once per newly proven renderer, so empty fills
// cannot cause an unbounded recursive search during the depth preflight.
pub(super) fn discarded_slots(file: &crate::File) -> BTreeSet<String> {
    let mut rendered = BTreeSet::new();
    loop {
        let mut changed = false;
        for component in &file.components {
            if component.slot
                && !rendered.contains(&component.name)
                && renders_fill(&component.view, &rendered)
            {
                rendered.insert(component.name.clone());
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    file.components
        .iter()
        // A slotless component renders no fill either: its children are an
        // error (`syntax-no-slot`), refused before they are copied.
        .filter(|component| !component.slot || !rendered.contains(&component.name))
        .map(|component| component.name.clone())
        .collect()
}

fn renders_fill(nodes: &[Node], rendered: &BTreeSet<String>) -> bool {
    let mut pending: Vec<_> = nodes.iter().collect();
    while let Some(node) = pending.pop() {
        match node {
            Node::Children { .. } | Node::Slot { .. } => return true,
            Node::Element { children, .. }
            | Node::Let { body: children, .. }
            | Node::WithStyle { body: children, .. }
            | Node::Section { body: children, .. } => pending.extend(children),
            Node::When {
                then, otherwise, ..
            } => pending.extend(then.iter().chain(otherwise)),
            Node::Each { body, .. } => pending.extend(body),
            Node::Match { some, none, .. } => pending.extend(some.1.iter().chain(none)),
            Node::MatchArms { arms, .. } => {
                pending.extend(arms.iter().flat_map(|arm| arm.body.iter()))
            }
            Node::Use { name, children, .. } => {
                if !children.is_empty() && rendered.contains(name) {
                    pending.extend(children);
                }
            }
            Node::Empty(_) | Node::Hole(_) => {}
        }
    }
    false
}

/// Return None if the view exceeds the remaining depth budget.
fn needs_rename(
    nodes: &[Node],
    file: &crate::File,
    component_index: &std::collections::HashMap<&str, usize>,
    discarded_slots: &BTreeSet<String>,
    parent_depth: usize,
) -> Option<bool> {
    let mut rename = false;
    let mut pending: Vec<_> = nodes.iter().map(|node| (node, parent_depth)).collect();
    while let Some((node, parent_depth)) = pending.pop() {
        let depth = parent_depth
            + usize::from(!matches!(
                node,
                Node::Use { .. } | Node::Children { .. } | Node::Slot { .. } | Node::Empty(_)
            ));
        if depth > 256 {
            return None;
        }
        match node {
            Node::Element { children, .. }
            | Node::Let { body: children, .. }
            | Node::WithStyle { body: children, .. }
            | Node::Section { body: children, .. } => {
                rename |= !matches!(node, Node::Element { .. });
                pending.extend(children.iter().map(|child| (child, depth)));
            }
            Node::When {
                then, otherwise, ..
            } => {
                pending.extend(then.iter().chain(otherwise).map(|child| (child, depth)));
            }
            Node::Each { body, .. } => {
                rename = true;
                pending.extend(body.iter().map(|child| (child, depth)));
            }
            Node::Match { some, none, .. } => {
                rename = true;
                pending.extend(some.1.iter().chain(none).map(|child| (child, depth)));
            }
            Node::MatchArms { arms, .. } => {
                rename = true;
                pending.extend(
                    arms.iter()
                        .flat_map(|arm| arm.body.iter())
                        .map(|child| (child, depth)),
                );
            }
            // A discarded slot fill is neither renamed nor emitted. Count a
            // fill only when the callee renders it, including forwarded slots.
            Node::Use { name, children, .. } => {
                rename |= !children.is_empty() && discarded_slots.contains(name);
                if let Some(component) = component_index
                    .get(name.as_str())
                    .map(|&idx| &file.components[idx])
                {
                    if component.slot && !discarded_slots.contains(name) {
                        pending.extend(children.iter().map(|child| (child, depth)));
                    }
                }
            }
            Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {}
        }
    }
    Some(rename)
}
