//! Calls of actions (LLP 1089): a call's arguments against its callee's
//! parameters, cut where the call's own begin (D8); a call is a statement
//! and gives no value, and an action is never an argument (D1, D10).

use super::{
    checks, component, err, failure, geometry, ids, infer, lists, literals, records, routes,
    shadows, strings, ComponentTypes, Ref, Scope, Shapes, Stdlib, Ty, TypeError, Types,
};
use contract_syntax::inline::calls::{shown, MARK};
use contract_syntax::{one_spelling_edit, Action, Component, Expanded, Expr, Span, Stmt, UnOp};
use std::collections::{BTreeMap, BTreeSet, HashMap};

// Keep call-specific temporaries out of the recursive frame for other expressions.
#[inline(never)]
pub(super) fn infer_call(
    name: &str,
    args: &[Expr],
    span: Span,
    scope: &Scope,
    shapes: &Shapes,
) -> Result<Ty, TypeError> {
    if name == contract_syntax::COMPOSITE_KEY {
        // Written by the parser, never authored: its two fields, made one text.
        for arg in args {
            crate::infer(arg, scope, shapes)?;
        }
        return Ok(Ty::String);
    }
    if name == "formatId" && !shapes.fns.contains_key(name) {
        return ids::infer_format_id(args, span, scope, shapes);
    }
    if name == "path" && !shapes.fns.contains_key(name) {
        routes::expand_path(args, span, scope, shapes)?;
        return Ok(Ty::String);
    }
    if !shapes.fns.contains_key(name) && strings::is_text_call(name, scope) {
        return strings::check_call(args, span, scope, shapes);
    }
    if let Some(t) = failure::check(name, args, span, scope, shapes) {
        return t;
    }
    if records::is_record_call(name, shapes) {
        return records::infer_record(name, args, span, scope, shapes);
    }
    if let Some((params, ret)) = shapes.fns.get(name) {
        // A `fn` (LLP 1017 P5): typed like a roster call.
        if args.len() != params.len() {
            return err(
                "type-arity",
                checks::call_arity(name, args.len(), params) + &shadows::note(name, None, shapes),
                span,
            );
        }
        for (i, (arg, want)) in args.iter().zip(params).enumerate() {
            let t = infer(arg, scope, shapes)?;
            if !checks::accepts_expr(want, arg, &t, scope, shapes) {
                let hint = ids::mismatch_hint(want, &t);
                return err(
                    "type-argument",
                    format!(
                        "{} expects `{want}`, given `{t}`{}{hint}",
                        contract_syntax::idioms::argument(name, i),
                        shadows::note(name, None, shapes)
                    ),
                    arg.span(),
                );
            }
        }
        return Ok(ret.clone());
    }
    // @ref LLP 1038 D3 — adding roster names must not capture existing
    // scoped action/prop references, e.g. a reader's `open(path)` handler.
    if let Some((target @ (Ref::Action(_) | Ref::Prop(_)), Ty::Action(params))) = scope
        .lookup(name)
        .filter(|_| !routes::value_call(name, args, scope, shapes))
    {
        component::action_call(name, target, params.as_deref(), args, span, scope, shapes)
    } else if let Some(f) = Stdlib::from_name(name).filter(|f| lists::is_list_op(*f)) {
        lists::infer_call(f, args, span, scope, shapes)
    } else if let Some(f) = Stdlib::from_name(name) {
        routes::not_the_router(f, args, scope, shapes, span)?;
        routes::require_table(f, shapes, span)?;
        geometry::check_call(f, args, scope, span)?;
        // Trailing optional parameters (`slice`'s `end`) may be
        // omitted from a call the roster resolved; lowering fills
        // their defaults (LLP 1088 D2).
        if !(f.min_arity()..=f.params().len()).contains(&args.len()) {
            return err(
                "type-arity",
                checks::call_arity(
                    name,
                    args.len(),
                    f.params().iter().enumerate().map(|(i, spec)| {
                        let optional = if i >= f.min_arity() { "?" } else { "" };
                        format!("{}{optional}", checks::roster_spelling(f, spec))
                    }),
                ),
                span,
            );
        }
        let mut given = Vec::with_capacity(args.len());
        for (i, (arg, spec)) in args.iter().zip(f.params()).enumerate() {
            // String literals that end in a digit range (`formatNumber`'s
            // code or fraction digits) dispatch on the style when known so
            // `formatNumber(x, "decimal", n)` asks for a digit literal rather
            // than listing ISO 4217 currency codes.
            let range = spec.rsplit(" | ").next().and_then(|r| r.split_once("..="));
            if let (true, Some(range)) = (spec.starts_with('"'), range) {
                let decimal_style = f == Stdlib::FormatNumber
                    && i == 2
                    && matches!(args.get(1), Some(Expr::Str(s, _)) if s == "decimal");
                let no_third_arg_style = f == Stdlib::FormatNumber
                    && i == 2
                    && matches!(args.get(1), Some(Expr::Str(s, _)) if s == "compact" || s == "percent");
                if decimal_style {
                    if let Expr::Str(..) = arg {
                        literals::currency_code(args, span)?;
                    }
                    literals::digits_argument(name, i, range, arg)?;
                    given.push(Ty::Number);
                    continue;
                }
                if no_third_arg_style {
                    literals::currency_code(args, span)?;
                    given.push(Ty::String);
                    continue;
                }
                if matches!(arg, Expr::Number(..)) {
                    literals::digits_argument(name, i, range, arg)?;
                    given.push(Ty::Number);
                    continue;
                }
            }
            if spec.starts_with('"') {
                let spec = spec
                    .split(" | ")
                    .filter(|c| c.starts_with('"'))
                    .collect::<Vec<_>>()
                    .join(" | ");
                literals::literal_argument(name, i, &spec, arg)?;
                given.push(Ty::String);
                continue;
            }
            if let Some(range) = spec.split_once("..=") {
                literals::digits_argument(name, i, range, arg)?;
                given.push(Ty::Number);
                continue;
            }
            let t = infer(arg, scope, shapes)?;
            given.push(t.clone());
            if !checks::roster_accepts(f, spec, &t) {
                // @ref LLP 1116.016 D5 — the web's `String.prototype.at`.
                let text = if f == Stdlib::At && i == 0 && t.is_string() {
                    ": for text, `s.slice(i, i + 1)`, `\"\"` past the end"
                } else {
                    ""
                };
                return crate::err_for_type(
                    &t,
                    "type-argument",
                    format!(
                        "{} expects `{}`, given `{t}`{text}",
                        contract_syntax::idioms::argument(name, i),
                        checks::roster_spelling(f, spec)
                    ),
                    arg.span(),
                );
            }
        }
        routes::location(f, args, scope, shapes)?;
        if f == Stdlib::FormatNumber {
            literals::currency_code(args, span)?;
        }
        Ok(match (f, given.first()) {
            // `first(list<T>)` is `option<T>` (LLP 1054.000 C4).
            (Stdlib::First, Some(Ty::List(item) | Ty::BoundedList(item, _))) => {
                Ty::Option(item.clone())
            }
            // `at(list<T>, number)` is `option<T>` (LLP 1006 §3).
            (Stdlib::At, Some(Ty::List(item) | Ty::BoundedList(item, _))) => {
                Ty::Option(item.clone())
            }
            _ => Ty::from_roster(f.returns()),
        })
    } else {
        crate::account::other(name, span)?;
        Err(unknown_function(name, scope, shapes, span))
    }
}

/// The prefix of a lifted action's capture parameters.
pub(crate) const CAPTURE: &str = "@capture:";

/// What the expanded root's check of a call needs from the expansion.
#[derive(Default)]
pub(super) struct Bindings<'a> {
    /// The expression and scope behind each hidden curried parameter.
    pub(super) curried: HashMap<&'a str, (&'a Expr, &'a Scope)>,
    /// The types a lifted callee's own component gave its authored parameters.
    pub(super) component_params: &'a [Option<&'a [Ty]>],
}

/// How many of a lifted action's parameters are its hidden captures: they lead.
pub(super) fn capture_count(action: &Action) -> usize {
    action
        .params
        .iter()
        .take_while(|p| p.name.starts_with(CAPTURE))
        .count()
}

pub(super) fn captures(c: &Component) -> Option<std::sync::Arc<[usize]>> {
    c.actions
        .iter()
        .any(|a| capture_count(a) > 0)
        .then(|| c.actions.iter().map(capture_count).collect())
}

impl Scope {
    pub(super) fn action_captures(&self, target: Ref) -> usize {
        match target {
            Ref::Action(i) => self
                .action_captures
                .as_deref()
                .and_then(|counts| counts.get(i as usize))
                .copied()
                .unwrap_or(0),
            _ => 0,
        }
    }
}

/// The action `e` calls for its value, if it is a call of an action, an
/// action prop or an injected action: what `infer` would type as an action
/// reference (`fn`s and the router's verbs first).
fn action_head<'e>(e: &'e Expr, scope: &Scope, shapes: &Shapes) -> Option<(&'e str, Span)> {
    let Expr::Call(name, args, span) = e else {
        return None;
    };
    if shapes.fns.contains_key(name) || routes::value_call(name, args, scope, shapes) {
        return None;
    }
    matches!(
        scope.lookup(name),
        Some((Ref::Action(_) | Ref::Prop(_), Ty::Action(_)))
    )
    .then_some((name.as_str(), *span))
}

/// The first call of an action inside `e`, at any depth.
fn inside<'e>(e: &'e Expr, scope: &Scope, shapes: &Shapes) -> Option<(&'e str, Span)> {
    e.walk().find_map(|x| action_head(x, scope, shapes))
}

/// An action called for its value in one of `stmt`'s expressions: `let x =
/// save()`, or a call inside an expression (`type-call-value`). A call's
/// own arguments are [`action_arg`]'s.
pub(super) fn called_for_value(stmt: &Stmt, scope: &Scope, shapes: &Shapes) -> Option<TypeError> {
    let exprs: Vec<&Expr> = match stmt {
        Stmt::Let { expr, .. } | Stmt::Assign { expr, .. } => vec![expr],
        Stmt::If { cond: e, .. }
        | Stmt::Match { subject: e, .. }
        | Stmt::MatchArms { subject: e, .. } => vec![e],
        // A call of an action prop holds its arguments to `action_arg`.
        Stmt::Command { name, .. }
            if matches!(scope.lookup(name), Some((Ref::Prop(_), Ty::Action(_)))) =>
        {
            Vec::new()
        }
        Stmt::Send { args, .. } | Stmt::Command { args, .. } => args.iter().collect(),
        Stmt::Call { .. } | Stmt::Refresh { .. } | Stmt::More { .. } | Stmt::Retry { .. } => {
            Vec::new()
        }
    };
    exprs.into_iter().find_map(|e| {
        let (name, span) = inside(e, scope, shapes)?;
        Some(TypeError::new("type-call-value", format!(
                "`{name}(…)` is a call of an action: a call is a statement and returns nothing; compute values with `fn`"
            ), span))
    })
}

fn contains_action(ty: &Ty) -> bool {
    match ty {
        Ty::Action(_) => true,
        Ty::Option(inner) | Ty::List(inner) | Ty::BoundedList(inner, _) => contains_action(inner),
        _ => false,
    }
}

/// An argument that holds an action: a call's arguments are values, and an
/// action is passed only where a view binds it (`type-call-action-arg`).
fn action_arg(
    callee: &str,
    args: &[Expr],
    scope: &Scope,
    shapes: &Shapes,
) -> Result<(), TypeError> {
    for arg in args {
        let named = match arg {
            Expr::Ident(n, _) => matches!(
                scope.lookup(n),
                Some((Ref::Action(_) | Ref::Prop(_), Ty::Action(_)))
            ),
            other => action_head(other, scope, shapes).is_some(),
        };
        if named || infer(arg, scope, shapes).is_ok_and(|ty| contains_action(&ty)) {
            return err(
                "type-call-action-arg",
                format!(
                    "an argument of `{callee}` is an action: a call passes values; call the action itself, or bind it where the view passes it (`go=act`)"
                ),
                arg.span(),
            );
        }
    }
    Ok(())
}

/// Each argument against its parameter's type.
fn arg_types(
    callee: &str,
    args: &[Expr],
    params: &[Ty],
    scope: &Scope,
    shapes: &Shapes,
) -> Result<(), TypeError> {
    for (arg, pt) in args.iter().zip(params) {
        argument_type(callee, arg, pt, scope, shapes, false)?;
    }
    Ok(())
}

pub(super) fn argument_type(
    callee: &str,
    arg: &Expr,
    pt: &Ty,
    scope: &Scope,
    shapes: &Shapes,
    binding: bool,
) -> Result<(), TypeError> {
    let t = infer(arg, scope, shapes)?;
    if checks::accepts_expr(pt, arg, &t, scope, shapes) {
        return Ok(());
    }
    let note = if binding {
        super::shadows::note(callee, Some(scope.component()), shapes)
    } else {
        String::new()
    };
    err(
        "type-argument",
        format!(
            "`{}` expects `{pt}`, given `{t}`{}{note}",
            shown(callee),
            super::enums::rejection(pt, arg)
        ),
        arg.span(),
    )
}

/// A call of an action prop or injected action in its component's scope,
/// before lifting resolves it (D7): its arguments are values of the types
/// its declaration gives, all of them when it gives any.
pub(super) fn prop_args(
    name: &str,
    params: Option<&[Ty]>,
    args: &[Expr],
    scope: &Scope,
    shapes: &Shapes,
    span: Span,
) -> Result<(), TypeError> {
    action_arg(name, args, scope, shapes)?;
    for arg in args {
        infer(arg, scope, shapes)?;
    }
    let Some(params) = params else {
        return Ok(());
    };
    if args.len() != params.len() {
        return err(
            "type-call-arity",
            format!(
                "`{name}` takes {} argument(s), given {}",
                params.len(),
                args.len()
            ),
            span,
        );
    }
    arg_types(name, args, params, scope, shapes)
}

/// Whether two types of the same `option` and `list` structure end in
/// different scalar kinds: `number`, `bool`, or a string (`string` and every
/// enum share one kind so enum narrowing through a `string` prop stays valid).
fn different_scalar_kinds(a: &Ty, b: &Ty) -> bool {
    match (a, b) {
        (Ty::Option(a), Ty::Option(b))
        | (Ty::List(a), Ty::List(b))
        | (Ty::List(a), Ty::BoundedList(b, _))
        | (Ty::BoundedList(a, _), Ty::List(b))
        | (Ty::BoundedList(a, _), Ty::BoundedList(b, _)) => different_scalar_kinds(a, b),
        (Ty::Number, Ty::Bool) | (Ty::Bool, Ty::Number) => true,
        (Ty::Number | Ty::Bool, t) | (t, Ty::Number | Ty::Bool) => t.is_string(),
        _ => false,
    }
}

#[test]
fn only_different_scalar_kinds_under_the_same_wrappers_conflict() {
    let first = Ty::Enum(vec!["first".into()]);
    let second = Ty::Enum(vec!["second".into()]);
    let option = |t| Ty::Option(Box::new(t));
    let list = |t| Ty::List(Box::new(t));
    let bounded = |t, n| Ty::BoundedList(Box::new(t), n);
    for (a, b, expected) in [
        (Ty::Number, Ty::String, true),
        (Ty::Bool, Ty::String, true),
        (Ty::Bool, Ty::Number, true),
        (Ty::Number, first.clone(), true),
        (option(list(Ty::Bool)), option(list(first.clone())), true),
        (bounded(Ty::Number, 4), list(Ty::String), true),
        (Ty::Number, Ty::Number, false),
        (Ty::Bool, Ty::Bool, false),
        (Ty::String, Ty::String, false),
        (Ty::String, first.clone(), false),
        (list(first), list(second), false),
        (Ty::Bool, Ty::Unknown, false),
        (Ty::Bool, Ty::Unit, false),
        (Ty::Bool, Ty::Record("Row".into()), false),
        (Ty::Bool, Ty::Action(Some(vec![Ty::Number])), false),
        (Ty::String, option(Ty::Number), false),
        (option(Ty::String), list(Ty::Number), false),
        (list(Ty::String), list(Ty::Unknown), false),
    ] {
        assert_eq!(different_scalar_kinds(&a, &b), expected, "{a} and {b}");
        assert_eq!(different_scalar_kinds(&b, &a), expected, "{b} and {a}");
    }
}

/// A call's own arguments, then the arguments curried where the action was
/// passed, against the callee's parameters after its captures (D8). The
/// callee's body is checked as its own action.
///
/// A lifted action's call of its own component was checked in its component.
/// The expanded root rechecks an argument written in the call when the root
/// types the parameter with another scalar kind than the component did. A
/// curried argument is compared in its binding's scope, where expansion
/// recorded it (`Expanded::curried_args`).
pub(super) fn check(
    stmt: &Stmt,
    lifted: bool,
    names: &crate::actions::Names<'_>,
    ct: &ComponentTypes,
    scope: &Scope,
    shapes: &Shapes,
    bindings: &Bindings<'_>,
) -> Result<(), TypeError> {
    let Stmt::Call {
        action,
        args,
        authored,
        curried,
        binding,
        span,
        ..
    } = stmt
    else {
        return Ok(());
    };
    // Expansion could not resolve it, and said why.
    if action.starts_with(MARK) {
        return Ok(());
    }
    let lifted_own = lifted && binding.is_none();
    // Look up the callee action directly rather than through `scope.lookup`:
    // before `calls::hygiene` renames locals apart, a lifted child action's
    // own `let`, parameter, or `match` binding may share a root action's name.
    let Some(ci) = names.actions.get(action.as_str()).copied() else {
        if lifted_own {
            return Ok(());
        }
        return crate::err_dependent(
            action == "?",
            "syntax-call-target",
            format!("`{}` is not an action", shown(action)),
            *span,
        );
    };
    let types = &ct.actions[ci];
    let captures = scope.action_captures(Ref::Action(ci as u32));
    let own = &types[captures.min(types.len())..];
    let name = shown(action);
    let given = &args[args.len().saturating_sub(*authored)..];
    if lifted_own {
        if own.len() == *authored {
            if let Some(Some(params)) = bindings.component_params.get(ci) {
                for ((arg, pt), component_pt) in given.iter().zip(own).zip(*params) {
                    let at = arg.span();
                    // An argument that does not type is its component's to
                    // refuse, in the scope its author wrote it in.
                    if at.source_id == span.source_id
                        && at.line == span.line
                        && different_scalar_kinds(component_pt, pt)
                        && infer(arg, scope, shapes).is_ok()
                    {
                        argument_type(name, arg, pt, scope, shapes, false)?;
                    }
                }
            }
        }
        return Ok(());
    }
    action_arg(name, given, scope, shapes)?;
    let open = own.len().saturating_sub(*curried);
    if own.len() != curried + authored {
        let message = match binding {
            Some(at) if *curried > 0 => format!(
                "`{name}` takes {open} argument(s) after the {curried} curried at line {}, given {authored}",
                at.line
            ),
            _ => format!("`{name}` takes {open} argument(s), given {authored}"),
        };
        return err("type-call-arity", message, *span);
    }
    arg_types(name, given, &own[*curried..], scope, shapes)?;
    for (arg, pt) in args.iter().skip(captures).take(*curried).zip(own) {
        if let Expr::Ident(n, _) = arg {
            if let Some((bound, binder)) = bindings.curried.get(n.as_str()) {
                argument_type(action, bound, pt, binder, shapes, true)?;
            }
        }
    }
    Ok(())
}

/// A handler also gives the type checker a scope for the curried arguments
/// of unbound siblings. These inputs never become arguments of the handler.
pub(super) struct Handlers<'a> {
    pub(super) actions: HashMap<&'a str, usize>,
    instances: &'a [u32],
    siblings: BTreeMap<u32, Vec<(usize, usize, &'a Expr)>>,
}

impl<'a> Handlers<'a> {
    pub(super) fn new(c: &'a Component, expanded: Option<&'a Expanded>) -> Self {
        let mut actions = HashMap::with_capacity(c.actions.len());
        let mut siblings = BTreeMap::<_, Vec<_>>::new();
        let inputs = expanded.filter(|e| !e.sibling_captures.is_empty());
        for (ai, action) in c.actions.iter().enumerate() {
            actions.entry(action.name.as_str()).or_insert(ai);
            if let Some(e) = inputs {
                for (i, p) in action.params.iter().enumerate() {
                    if let Some(arg) = e.sibling_captures.get(&p.name) {
                        siblings
                            .entry(e.action_instances[ai])
                            .or_default()
                            .push((ai, i, arg));
                    }
                }
            }
        }
        Self {
            actions,
            instances: inputs.map_or(&[], |e| &e.action_instances),
            siblings,
        }
    }

    pub(super) fn refine_siblings(
        &self,
        ai: usize,
        body: &[Stmt],
        scope: &Scope,
        shapes: &Shapes,
        ct: &mut ComponentTypes,
    ) {
        if self.siblings.is_empty() {
            return;
        }
        let mut supply = |index: usize| {
            if let Some(inputs) = self.siblings.get(&self.instances[index]) {
                for &(sibling, i, arg) in inputs {
                    let ty = &mut ct.actions[sibling][i];
                    if sibling != ai && !ty.is_complete() {
                        if let Ok(t) = infer(arg, scope, shapes) {
                            *ty = t;
                        }
                    }
                }
            }
        };
        supply(ai);
        // An action prop can reach a sibling through several forwarding
        // components. Its expanded body already contains all those calls.
        any_call(body, &mut |name| {
            if let Some(&ci) = self.actions.get(name) {
                supply(ci);
            }
            false
        });
    }
}

/// Visit calls in the expanded body until one matches.
fn any_call(body: &[Stmt], visit: &mut impl FnMut(&str) -> bool) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Call { action, body, .. } => visit(action) || any_call(body, visit),
        Stmt::If {
            then, otherwise, ..
        } => any_call(then, visit) || any_call(otherwise, visit),
        Stmt::Match { some, none, .. } => any_call(&some.1, visit) || any_call(none, visit),
        Stmt::MatchArms { arms, .. } => arms.iter().any(|arm| any_call(&arm.body, visit)),
        Stmt::Let { .. }
        | Stmt::Assign { .. }
        | Stmt::Command { .. }
        | Stmt::Send { .. }
        | Stmt::Refresh { .. }
        | Stmt::More { .. }
        | Stmt::Retry { .. } => false,
    })
}

/// Each call in `body` (not in a call's body: that is its callee's own),
/// with the scope where it stands: what [`refine`] types parameters from.
fn each_call<'b>(
    body: &'b [Stmt],
    scope: &Scope,
    shapes: &Shapes,
    out: &mut Vec<(&'b Stmt, Scope)>,
) {
    let mut scope = scope.clone();
    for stmt in body {
        match stmt {
            Stmt::Let { name, expr, .. } => {
                let ty = infer(expr, &scope, shapes).unwrap_or(Ty::Unknown);
                scope.push(vec![(name.clone(), Ref::Local(0), ty)]);
            }
            Stmt::If {
                then, otherwise, ..
            } => {
                each_call(then, &scope, shapes, out);
                each_call(otherwise, &scope, shapes, out);
            }
            Stmt::Match {
                subject,
                some,
                none,
                ..
            } => {
                let inner = match infer(subject, &scope, shapes) {
                    Ok(Ty::Option(t)) => *t,
                    _ => Ty::Unknown,
                };
                let mut arm = scope.clone();
                arm.push(vec![(some.0.clone(), Ref::Local(0), inner)]);
                each_call(&some.1, &arm, shapes, out);
                each_call(none, &scope, shapes, out);
            }
            Stmt::MatchArms {
                subject,
                outcome,
                arms,
                ..
            } => {
                let kind = crate::match_arms::classify(subject, outcome.as_deref(), &scope, shapes)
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
                    each_call(&arm.body, &inner, shapes, out);
                }
            }
            Stmt::Call { .. } => out.push((stmt, scope.clone())),
            Stmt::Command { span, .. } if shapes.named_origin_add(*span) => {
                scope.push_write_id(*span, 0);
            }
            _ => {}
        }
    }
}

/// The calls in `c`'s action bodies give an untyped parameter of the
/// callee its type, as a handler's arguments do (D8): `action move(dr, dc)`
/// called only as `move(1, 0)`. A child can supply a capture to an action
/// lifted before it. Revisit that action when the capture becomes known so
/// it can forward the type to its own callee.
pub(super) fn refine(c: &Component, ct: &mut ComponentTypes, types: &Types, names: &Handlers<'_>) {
    let shapes = &types.shapes;
    // One declarations scope for every caller, its callees' types refreshed
    // as calls refine them: building it again for each caller is quadratic
    // in a large root.
    let mut declarations = types.component_scope(c, ct);
    let first_action = declarations.frames[0].names.len() - c.actions.len();
    let mut first_pass = 0..c.actions.len();
    let mut revisit = BTreeSet::new();
    while let Some(ai) = first_pass.next().or_else(|| revisit.pop_first()) {
        if !any_call(&c.actions[ai].body, &mut |_| true) {
            continue;
        }
        #[cfg(test)]
        crate::scope_tests::same_declarations(&declarations, &types.component_scope(c, ct));
        let mut scope = declarations.clone();
        scope.push(
            c.actions[ai]
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    (
                        p.name.clone(),
                        Ref::Param(i as u32),
                        ct.actions[ai][i].clone(),
                    )
                })
                .collect(),
        );
        scope.enter_action();
        let mut calls = Vec::new();
        each_call(&c.actions[ai].body, &scope, shapes, &mut calls);
        let mut refined = Vec::new();
        for (stmt, scope) in calls {
            let Stmt::Call {
                action,
                args,
                authored,
                curried,
                ..
            } = stmt
            else {
                continue;
            };
            let Some(ci) = names.actions.get(action.as_str()).copied() else {
                continue;
            };
            // The whole list when it fits (a lifted callee's captures are
            // passed too); else the call's own, at the cut.
            let captures = declarations.action_captures(Ref::Action(ci as u32));
            let (given, from) = if args.len() == ct.actions[ci].len() {
                (&args[..], 0)
            } else {
                (
                    &args[args.len().saturating_sub(*authored)..],
                    captures + curried,
                )
            };
            for (i, arg) in given.iter().enumerate() {
                let at = from + i;
                if at >= ct.actions[ci].len() {
                    break;
                }
                if let Ok(t) = infer(arg, &scope, shapes) {
                    // Actions are not call arguments (D1). Propagating their
                    // unknown parameter types can double a type at each call.
                    if contains_action(&t)
                        || ct.actions[ci][at].contains_enum()
                        || (c.actions[ci].params[at].ty.is_some()
                            && ct.actions[ci][at].contains_list_maximum())
                    {
                        continue;
                    }
                    if let Some(u) = ct.actions[ci][at].unify(&t) {
                        if ct.actions[ci][at] != u {
                            if ci < first_pass.start
                                && at < captures
                                && !ct.actions[ci][at].is_complete()
                                && u.is_complete()
                            {
                                revisit.insert(ci);
                            }
                            ct.actions[ci][at] = u;
                            refined.push(ci);
                        }
                    }
                }
            }
        }
        // This caller's scope shares the declarations; let it go first, or
        // the refresh copies them.
        drop(scope);
        refined.sort_unstable();
        refined.dedup();
        for ci in refined {
            declarations.retype(first_action + ci, Ty::Action(Some(ct.actions[ci].clone())));
        }
    }
}

/// `-exact-label` unquoted, which reads as a minus and an unknown name: a
/// platform token is a string. Not when a name in scope ends at a later
/// hyphen (`-exact-a-exact-b`): that reads as a subtraction missing its
/// spaces, which the unknown name's own refusal says. The span runs from
/// the minus through the name.
pub(super) fn unquoted_token(
    op: UnOp,
    inner: &Expr,
    scope: &Scope,
    minus: Span,
) -> Option<TypeError> {
    let (UnOp::Neg, Expr::Ident(name, at)) = (op, inner) else {
        return None;
    };
    let subtraction = name
        .match_indices('-')
        .any(|(i, _)| i > "exact".len() && scope.lookup(&name[..i]).is_some());
    if !name.starts_with("exact-") || scope.lookup(name).is_some() || subtraction {
        return None;
    }
    let span = match at.line == minus.line {
        true => Span::at(minus.line, minus.col, at.end_col, minus.source_id),
        false => *at,
    };
    Some(TypeError::new("type-unknown-name", format!("unknown name `{name}`: `-{name}` reads as a minus and a name; if it is a platform token, it is a string: write `\"-{name}\"`"), span))
}

// Suggestions change only a refusal's text. Global functions have authored
// names here; lifted child actions do not, so scoped actions only disambiguate.
pub(super) fn unknown_function(
    name: &str,
    scope: &Scope,
    shapes: &Shapes,
    span: Span,
) -> TypeError {
    if name == "now" {
        return TypeError::new(
            "type-now-renamed",
            contract_syntax::idioms::NOW_REFUSED.into(),
            span,
        );
    }
    // The web's list operations and number formatters Contract refuses
    // (LLP 1017.003 §Diagnostics) say what to do instead.
    if let Some(why) = contract_syntax::idioms::refusal(name) {
        return TypeError::new("type-refused-idiom", why, span);
    }
    // @ref LLP 1116.014 D1 — an `empty()` outside a resource's `else` is a list's `[]`.
    if name == crate::placeholder::EMPTY {
        return TypeError::new(
            "type-unknown-function",
            "write `[]` for an empty list; `empty()` is only a resource's `else`".into(),
            span,
        );
    }
    let mut message = format!(
        "`{name}` is not in the stdlib roster and is not an action; data comes from a `resource`"
    );
    // The runner's own sources (the `SOURCE` of runner/src/time.rs, viewport.rs, page.rs,
    // delivery.rs, surface_record.rs, transport.rs, midi.rs), called like functions (for example:
    // `exactTime().epochAtZero`).
    if matches!(
        name,
        "exactTime"
            | "exactViewport"
            | "exactPage"
            | "exactDelivery"
            | "exactSurface"
            | "exactCanvasPerformance"
            | "exactTransport"
            | "exactMIDI"
            | "exactActivities"
    ) {
        let call = if matches!(name, "exactSurface" | "exactCanvasPerformance") {
            format!("{name}(\"world\")")
        } else {
            format!("{name}()")
        };
        message.push_str(&format!(
            "; `{name}` is a source the runner answers: declare `resource r = {call} as shape S` in the \
             root component, with a shape S of the fields you read, and read `r.field`"
        ));
    } else if let Some(candidate) = similar_function(name, scope, shapes) {
        // A method's name is offered as the method (LLP 1116.015 D2).
        let candidate = match candidate {
            "length" => "x.length".to_string(),
            c if contract_syntax::idioms::is_method(c) => format!("x.{c}(…)"),
            c => c.to_string(),
        };
        message.push_str(&format!("; did you mean `{candidate}`?"));
    }
    TypeError::new("type-unknown-function", message, span).dependent_if(name == "?")
}

fn similar_function<'a>(name: &str, scope: &'a Scope, shapes: &'a Shapes) -> Option<&'a str> {
    if !name.is_ascii() || !(3..=64).contains(&name.len()) {
        return None;
    }
    let global = |candidate: &str| {
        contract_syntax::scope::STATUS_CALLS.contains(&candidate)
            || (candidate == "path" && shapes.routes.is_some())
            || shapes.fns.contains_key(candidate)
            || super::Stdlib::from_name(candidate)
                .is_some_and(|f| super::routes::require_table(f, shapes, Span::default()).is_ok())
    };
    let names = shapes
        .fns
        .keys()
        .map(String::as_str)
        .chain(super::Stdlib::ALL.iter().map(|f| f.name()))
        .chain(contract_syntax::scope::STATUS_CALLS.iter().copied())
        .chain(["path"]);
    let mut found = None;
    for candidate in names {
        if !one_spelling_edit(name.as_bytes(), candidate.as_bytes()) || !global(candidate) {
            continue;
        }
        if found.is_some_and(|previous| previous != candidate) {
            return None;
        }
        found = Some(candidate);
    }
    let candidate = found?;
    for frame in &scope.frames {
        for (scoped, _, _) in &frame.names {
            // Expansion can append instance suffixes. The stem is only a
            // conservative ambiguity veto, never an offered correction.
            let authored = scoped.split('#').next().unwrap();
            if authored != candidate
                && one_spelling_edit(name.as_bytes(), authored.as_bytes())
                && matches!(
                    scope.lookup(scoped),
                    Some((Ref::Action(_) | Ref::Prop(_), Ty::Action(_)))
                )
            {
                return None;
            }
        }
    }
    Some(candidate)
}
