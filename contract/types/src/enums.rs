//! Finite strings: assignment admission differs from expression unification.
use super::{checks, err, infer, Ref, Scope, Shapes, Ty, TypeError};
use contract_syntax::Expr;

pub(super) fn contains(ty: &Ty) -> bool {
    match ty {
        Ty::Enum(_) => true,
        Ty::Option(t) | Ty::List(t) | Ty::BoundedList(t, _) => contains(t),
        Ty::Action(params) => params.as_deref().unwrap_or(&[]).iter().any(contains),
        _ => false,
    }
}

/// Check an already inferred expression against its declared constraints.
pub(super) fn accepts_expr(
    want: &Ty,
    expr: &Expr,
    have: &Ty,
    scope: &Scope,
    shapes: &Shapes,
) -> bool {
    accepts(want, expr, Some(have), scope, shapes, false)
}

pub(super) fn accepts_write(
    want: &Ty,
    expr: &Expr,
    have: &Ty,
    scope: &Scope,
    shapes: &Shapes,
) -> bool {
    accepts(want, expr, Some(have), scope, shapes, true)
}

fn accepts(
    want: &Ty,
    expr: &Expr,
    have: Option<&Ty>,
    scope: &Scope,
    shapes: &Shapes,
    writer: bool,
) -> bool {
    // A compatible inferred type already accounts for every child unless we
    // need a length proof. Mixed enum/literal lists can widen to strings.
    let bounded = want.contains_list_maximum();
    if !bounded && have.is_some_and(|t| checks::can_unify(want, t)) {
        return true;
    }
    let child = |e: &Expr, scope: &Scope| accepts(want, e, None, scope, shapes, writer);
    let constrained = || bounded || contains(want);
    let fits = |have: &Ty| match (want, have) {
        (Ty::BoundedList(item, max), Ty::List(got) | Ty::BoundedList(got, _)) => {
            checks::can_unify(item, got)
                && super::list_maximum::fits(*max, expr, have, scope, shapes, writer)
        }
        (Ty::BoundedList(..), _) => false,
        _ => checks::can_unify(want, have),
    };
    match expr {
        Expr::Ternary(_, a, b, _) if constrained() => child(a, scope) && child(b, scope),
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } if constrained() => {
            let Ok(Ty::Option(t)) = infer(subject, scope, shapes) else {
                return false;
            };
            let mut inner = scope.clone();
            inner.push(vec![(var.clone(), Ref::Local(0), *t)]);
            child(some, &inner) && child(none, scope)
        }
        Expr::Let {
            name, value, body, ..
        } if constrained() => {
            let Ok(t) = infer(value, scope, shapes) else {
                return false;
            };
            let mut inner = scope.clone();
            inner.push(vec![(name.clone(), Ref::Local(0), t)]);
            child(body, &inner)
        }
        _ => match (want, expr, have) {
            (Ty::Enum(values), Expr::Str(value, _), _) => values.contains(value),
            (Ty::Option(inner), Expr::Some(v, _), _) => {
                accepts(inner, v, None, scope, shapes, writer)
            }
            (Ty::BoundedList(_, n), Expr::List(xs, _), _) if xs.len() > *n as usize => false,
            (Ty::List(t) | Ty::BoundedList(t, _), Expr::List(xs, _), _) => {
                xs.iter().all(|x| accepts(t, x, None, scope, shapes, false))
            }
            (_, _, Some(t)) => fits(t),
            // Inference checked the arguments. Resource status reads take precedence over a fn.
            (_, Expr::Call(name, args, span), _)
                if shapes.fns.contains_key(name)
                    && super::failure::check(name, args, *span, scope, shapes).is_none() =>
            {
                fits(&shapes.fns[name].1)
            }
            _ => infer(expr, scope, shapes).is_ok_and(|t| fits(&t)),
        },
    }
}

/// An operand of `==` or `!=`, inferred so that a string literal on the
/// other side is judged against it: a list literal's items, and a `some`'s
/// value, item by item, before the list or option could widen them.
pub(super) fn operand(
    e: &Expr,
    opposite: &Expr,
    scope: &Scope,
    shapes: &Shapes,
) -> Result<Ty, TypeError> {
    let ty = match (e, opposite) {
        (Expr::List(items, _), Expr::List(others, _)) => Ty::List(Box::new(super::lists::literal(
            items,
            |i, item| match others.get(i) {
                Some(other) => operand(item, other, scope, shapes),
                None => infer(item, scope, shapes),
            },
        )?)),
        (Expr::Some(value, _), Expr::Some(other, _)) => {
            let item = operand(value, other, scope, shapes)?;
            super::held::value(&item, value, "`some(…)`")?;
            Ty::Option(Box::new(item))
        }
        _ => {
            let ty = infer(e, scope, shapes)?;
            compare_literal(&ty, opposite, shapes)?;
            return Ok(ty);
        }
    };
    shapes.bounded(&ty, e.span())?;
    Ok(ty)
}

/// A string literal compared with a value of `ty` is one of its enum's
/// members. A comparison with a value that is not a literal is not judged:
/// a dynamic string may be wider than the enum.
pub(super) fn compare_literal(ty: &Ty, expr: &Expr, shapes: &Shapes) -> Result<(), TypeError> {
    match (ty, expr) {
        (Ty::Option(item), Expr::Some(value, _)) => compare_literal(item, value, shapes),
        (Ty::List(item) | Ty::BoundedList(item, _), Expr::List(values, _))
            if item.contains_enum() =>
        {
            (values.iter()).try_for_each(|value| compare_literal(item, value, shapes))
        }
        (Ty::Enum(members), Expr::Str(value, span)) if !members.contains(value) => {
            // In the expanded root a child's body reads its props as the
            // use passed them: the comparison is judged where it was written.
            if let Some(candidate) = &shapes.expanded_comparison {
                candidate.store(true, std::sync::atomic::Ordering::Relaxed);
                return Ok(());
            }
            err(
                "type-enum-comparison",
                format!(
                    "{value:?} is not a declared member of `{ty}`{}",
                    meant(value, members)
                ),
                *span,
            )
        }
        _ => Ok(()),
    }
}

/// The expanded root reads each child's body with its uses' arguments in
/// place of its props, which can turn a string read into a literal or narrow
/// it to an enum. When it flagged such a comparison, the root is checked
/// again as written (its actions' parameters as its uses inferred them), and
/// only a comparison the root itself wrote is refused; each child's own were
/// judged when it was checked alone.
pub(super) fn check_authored_root(
    file: &contract_syntax::File,
    expanded: &contract_syntax::Expanded,
    types: &mut super::Types,
    sink: &mut super::Sink,
) {
    let Some(candidate) = types.shapes.expanded_comparison.take() else {
        return;
    };
    if candidate.load(std::sync::atomic::Ordering::Relaxed) {
        let mut root = file.components[0].clone();
        if file.routes.is_some() {
            root.states.insert(0, expanded.root.states[0].clone());
        }
        let mut authored = super::Sink::default();
        super::component::check_component_with(
            &root,
            types,
            expanded.owners.get(..root.states.len()),
            &types.components[0].actions,
            &mut authored,
        );
        let scope = types.component_scope(&expanded.root, &types.components[0]);
        let index = super::uses::component_index(file);
        super::uses::walk_uses(&root.view, &scope, types, file, &index, true, &mut authored);
        for b in &root.provides {
            authored.keep(infer(&b.expr, &scope, &types.shapes));
        }
        for error in authored.errors {
            if error.id == "type-enum-comparison" {
                sink.push(error);
            }
        }
    }
    types.shapes.expanded_comparison = Some(candidate);
}

/// Run `check` over expressions written as they read, with no child body
/// substituted in (route guards, asserts, previews), with every enum
/// comparison judged on the spot instead of deferred to the authored root.
pub(super) fn as_written<R>(types: &mut super::Types, check: impl FnOnce(&super::Types) -> R) -> R {
    let deferred = types.shapes.expanded_comparison.take();
    let out = check(types);
    types.shapes.expanded_comparison = deferred;
    out
}

/// `; did you mean "m"?` when `value` most plausibly misspells one member
/// `m` (the same letters in another case, or one spelling edit away), and
/// nothing when no member or two do: a refusal never guesses.
fn meant(value: &str, members: &[String]) -> String {
    match contract_syntax::suggestion(value, members.iter().map(String::as_str)) {
        Some(m) => format!("; did you mean {m:?}?"),
        None => String::new(),
    }
}

/// The literal in `expr` that `want`'s enum refuses, and the member it
/// misspells, as a clause to append to a refusal; empty when there is none.
pub(super) fn rejection(want: &Ty, expr: &Expr) -> String {
    rejected(want, expr).unwrap_or_default()
}

/// An assignment diagnostic keeps the rejected literal visible through wrappers.
pub(super) fn assignment_error(target: &str, want: &Ty, expr: &Expr, have: &Ty) -> String {
    let mut message = format!("`{target}` is `{want}`, cannot assign `{have}`");
    message.push_str(&super::ids::mismatch_hint(want, have));
    message.push_str(&literal_error(want, expr));
    if let Ty::BoundedList(_, max) = want {
        if matches!(expr, Expr::List(..)) {
            return message;
        }
        if have.list_maximum().is_some_and(|n| n > *max) {
            message.push_str(&format!(
                "; cap the result to at most {max} items with `.slice(0, {max})` (or `.prepend(item, {max})` / `.toggle(item, {max})`), or raise the declared bound on `{target}`"
            ));
        } else if matches!(have, Ty::List(_)) {
            message.push_str(&format!(
                "; cap the list to at most {max} items with `.slice(0, {max})` so it fits `{want}`"
            ));
        }
    }
    message
}

/// A state's initializer that does not fit its declared type, worded as an
/// assignment's refusal is.
pub(super) fn initializer_error(state: &str, want: &Ty, expr: &Expr, have: &Ty) -> String {
    let hint = literal_error(want, expr);
    format!("state `{state}` is declared `{want}`, and its initializer is `{have}`{hint}: start it from a value of the declared type, or declare the type it holds")
}

fn literal_error(want: &Ty, expr: &Expr) -> String {
    let hint = rejection(want, expr);
    match (want, expr) {
        (Ty::BoundedList(_, max), Expr::List(items, _)) if items.len() > *max as usize => {
            let n = items.len();
            format!("{hint}; list length {n} exceeds the declared maximum {max}")
        }
        _ => hint,
    }
}

fn rejected(want: &Ty, expr: &Expr) -> Option<String> {
    match (want, expr) {
        (Ty::Enum(values), Expr::Str(value, _)) if !values.contains(value) => Some(format!(
            "; {value:?} is not a declared member{}",
            meant(value, values)
        )),
        (Ty::Option(inner), Expr::Some(value, _)) => rejected(inner, value),
        (Ty::List(inner) | Ty::BoundedList(inner, _), Expr::List(values, _)) => {
            values.iter().find_map(|v| rejected(inner, v))
        }
        (_, Expr::Ternary(_, some, none, _) | Expr::Match { some, none, .. }) => {
            rejected(want, some).or_else(|| rejected(want, none))
        }
        (_, Expr::Let { body, .. }) => rejected(want, body),
        _ => None,
    }
}
