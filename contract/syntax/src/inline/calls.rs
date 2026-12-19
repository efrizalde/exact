//! Action composition (LLP 1089): an action calls an action of its own
//! component, an `action` prop or an injected action, as a statement, where
//! any statement may stand. A host command keeps its name (D1). A call is
//! its callee's statements expanded in place (D2): one commit, every
//! statement reading the state as the action found it, the writes landing
//! in statement order. LLP 1017 §11's tail call is one case of it.
//!
//! Expansion runs in three steps:
//!
//! 1. [`expand_file`], before any component is checked: a call of the same
//!    component becomes a [`Stmt::Call`] holding the callee's statements,
//!    each in its own component's scope (D7). Its parameters are `let`s of
//!    the call's arguments; every name the callee binds is renamed apart.
//! 2. [`resolve`], after lifting: a prop or inject call, which lifting marked
//!    with the action the prop or the `provide` named ([`MARK`]), becomes the
//!    same, the owner's lifted statements run in the owner's scope.
//! 3. [`hygiene`], after the type pass: a caller's own parameters and
//!    binders are renamed apart, so no callee's read of the component's
//!    names is captured by one of them where lowering puts the callee.
//!    The type pass reads the authored names first, so its refusals of a
//!    `let` speak in them.
//!
//! A call's body is closed over its caller's names: only the arguments,
//! and the parameters' `let`s that bind them, are the caller's expressions.
//! Cycles are refused (D4), and so is a body that grows past [`LIMIT`]
//! statements or generated argument bindings, before expansion copies any body.

use super::subst::{subst_expr, subst_outcome_subject, subst_stmts, Subst};
use crate::ast::{Action, BinOp, Component, Expr, File, ShapeDecl, Stmt};
use crate::parser::SyntaxError;
use crate::{Span, HOST_COMMANDS};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// A prop or inject call between lifting and [`resolve`]: the action the
/// prop named, after this prefix (`@` cannot begin an authored name), on a
/// [`Stmt::Call`] with no body yet.
pub const MARK: &str = "@call:";

/// The independent bounds on statements and generated bindings (LLP 1268.000).
pub const LIMIT: usize = 1024;

/// The prefix of a lifted action's capture parameters (`inline.rs`).
const CAPTURE: &str = "@capture:";

/// The lifted pass can start with local calls already expanded. Their
/// leading parameter locals include captures and curried arguments, just
/// like the full argument vector used to build them (LLP 1268.000).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Cost {
    statements: usize,
    bindings: usize,
}

impl Cost {
    fn charge(&mut self, body: &[Stmt], visit: &mut impl FnMut(&Stmt)) {
        self.statements += body.len();
        for stmt in body {
            match stmt {
                Stmt::If {
                    then, otherwise, ..
                } => {
                    self.charge(then, visit);
                    self.charge(otherwise, visit);
                }
                Stmt::Match { some, none, .. } => {
                    self.charge(&some.1, visit);
                    self.charge(none, visit);
                }
                Stmt::MatchArms { arms, .. } => {
                    for arm in arms {
                        self.charge(&arm.body, visit);
                    }
                }
                Stmt::Call { args, body, .. } if !body.is_empty() => {
                    let bindings = args.len().min(body.len());
                    self.bindings += bindings;
                    self.charge(&body[bindings..], visit);
                }
                Stmt::Command { .. } | Stmt::Call { .. } => visit(stmt),
                _ => {}
            }
        }
    }
}

/// Every statement node in `body`, including generated argument bindings.
pub fn size(body: &[Stmt]) -> usize {
    let mut cost = Cost::default();
    cost.charge(body, &mut |_| {});
    cost.statements + cost.bindings
}

/// A statement `name(…)` whose name is both a host command and an action,
/// an `action` prop or an injected action of the component it is written
/// in (LLP 1089 D1). It is refused at every
/// statement position, whatever its arguments, in a same-named action too:
/// a host command added later must never silently take a call over.
/// Declaring or binding such a name stays legal.
#[derive(Debug, Clone, PartialEq)]
pub struct Ambiguous {
    /// The call statement.
    pub span: Span,
    /// The name it calls.
    pub name: String,
    /// `action`, `action prop` or `injected action`.
    pub what: &'static str,
    /// The component it is written in.
    pub owner: String,
    /// Where that component declares the name.
    pub declared: Span,
}

impl Ambiguous {
    /// The refusal's id.
    pub const ID: &'static str = "syntax-call-ambiguous";

    /// What the refusal says.
    pub fn message(&self) -> String {
        let (name, owner, what) = (&self.name, &self.owner, self.what);
        let rename = match what {
            "action" => "Rename the action and update its bindings",
            "action prop" => "Rename the prop and update its bindings",
            _ => "Rename the inject and the `provide` that fills it",
        };
        format!(
            "`{name}()` names both a host command and {what} `{owner}.{name}`. {rename}. Call the renamed {what} to invoke it; keep `{name}()` to invoke the host command"
        )
    }
}

/// Every ambiguous call statement in `file`'s actions, each checked against
/// the component it is written in, before any expansion or lifting.
pub fn ambiguous(file: &File) -> Vec<Ambiguous> {
    fn walk(body: &[Stmt], c: &Component, shapes: &[ShapeDecl], out: &mut Vec<Ambiguous>) {
        for s in body {
            match s {
                Stmt::Command { name, span, .. } if HOST_COMMANDS.contains(&name.as_str()) => {
                    // The primitive `action`, not a shape the file names so.
                    let action = |p: &&crate::ast::Param| {
                        p.name == *name
                            && p.ty.as_ref().is_some_and(|ty| {
                                matches!(ty, crate::TypeExpr::Action(Some(_), _))
                                    || (super::is_action(ty)
                                        && !shapes.iter().any(|s| s.name == "action"))
                            })
                    };
                    let found = c
                        .actions
                        .iter()
                        .find(|a| a.name == *name)
                        .map(|a| ("action", a.span))
                        .or_else(|| c.props.iter().find(action).map(|p| ("action prop", p.span)))
                        .or_else(|| {
                            c.injects
                                .iter()
                                .find(action)
                                .map(|p| ("injected action", p.span))
                        });
                    if let Some((what, declared)) = found {
                        out.push(Ambiguous {
                            span: *span,
                            name: name.clone(),
                            what,
                            owner: c.name.clone(),
                            declared,
                        });
                    }
                }
                Stmt::If {
                    then, otherwise, ..
                } => {
                    walk(then, c, shapes, out);
                    walk(otherwise, c, shapes, out);
                }
                Stmt::Match { some, none, .. } => {
                    walk(&some.1, c, shapes, out);
                    walk(none, c, shapes, out);
                }
                Stmt::MatchArms { arms, .. } => {
                    for arm in arms {
                        walk(&arm.body, c, shapes, out);
                    }
                }
                Stmt::Call { body, .. } => walk(body, c, shapes, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for c in &file.components {
        for a in &c.actions {
            walk(&a.body, c, &file.shapes, &mut out);
        }
    }
    out
}

/// Whether a statement `name(…)` in `c`'s actions calls one of them.
fn calls_own(c: &Component, name: &str) -> bool {
    !HOST_COMMANDS.contains(&name) && c.actions.iter().any(|a| a.name == name)
}

/// Whether any statement of `body`, in a call's body too, is a call `want`
/// accepts.
fn any_call(body: &[Stmt], want: &dyn Fn(&Stmt) -> bool) -> bool {
    body.iter().any(|s| {
        want(s)
            || match s {
                Stmt::If {
                    then, otherwise, ..
                } => any_call(then, want) || any_call(otherwise, want),
                Stmt::Match { some, none, .. } => any_call(&some.1, want) || any_call(none, want),
                Stmt::MatchArms { arms, .. } => arms.iter().any(|arm| any_call(&arm.body, want)),
                Stmt::Call { body, .. } => any_call(body, want),
                _ => false,
            }
    })
}

/// The file with every same-component call expanded, each component's in
/// its own scope, and what could not be. Running it again changes nothing.
pub fn expand_file(file: &File) -> (Cow<'_, File>, Vec<SyntaxError>) {
    let mut checked = Vec::new();
    let records = std::cell::LazyCell::new(|| super::record_constructors(file));
    for (ci, c) in file.components.iter().enumerate() {
        let own = |s: &Stmt| matches!(s, Stmt::Command { name, .. } if calls_own(c, name));
        if c.actions.iter().any(|a| any_call(&a.body, &own)) {
            match Cx::checked(&c.actions, true, file, &records) {
                Ok(cx) => checked.push((ci, cx)),
                Err(error) => return (Cow::Borrowed(file), vec![error]),
            }
        }
    }
    let mut out = Cow::Borrowed(file);
    let mut errors = Vec::new();
    for (ci, mut cx) in checked {
        for (ai, body) in cx.expand() {
            out.to_mut().components[ci].actions[ai].body = body;
        }
        errors.extend(cx.errors);
    }
    dedup(&mut errors);
    (out, errors)
}

/// Resolve every marked prop and inject call in the lifted `actions`, in
/// place: the owner's statements, run where the call stands.
pub(super) fn resolve(
    actions: &mut [Action],
    records: &BTreeSet<String>,
    file: &File,
    curried_args: &mut BTreeMap<String, (Expr, super::Owner)>,
    errors: &mut Vec<SyntaxError>,
) {
    let marked = |s: &Stmt| matches!(s, Stmt::Call { action, .. } if action.starts_with(MARK));
    if !actions.iter().any(|a| any_call(&a.body, &marked)) {
        curried_args.clear();
        return;
    }
    let mut cx = match Cx::checked(actions, false, file, records) {
        Ok(cx) => cx,
        Err(error) => {
            errors.push(error);
            return;
        }
    };
    let bodies: Vec<_> = cx.expand().collect();
    curried_args.retain(|name, _| cx.curried_args.contains(name));
    dedup(&mut cx.errors);
    errors.extend(cx.errors);
    for (ai, body) in bodies {
        actions[ai].body = body;
    }
}

/// Rename every caller's own parameters and binders apart (`name@c{k}`,
/// `name@b{k}`; expansion's are `@s`/`@v` and `@t`/`@u`), the arguments and the parameters' `let`s of its calls with
/// them. A callee reads the component's names in the caller's block, where
/// lowering puts it; renamed, no parameter, `let` or `match` binding of the
/// caller spells one of them.
///
/// `k` is drawn as LLP 1017 §11's tail call drew it, a caller's statements
/// and then each callee's, so a plan built before calls existed keeps its
/// parameters' names, and its bytes (LLP 1089 D8).
pub fn hygiene(actions: &mut [Action], records: &BTreeSet<String>) {
    let mut fresh = 0;
    for action in actions.iter_mut() {
        let (locals, calls) = name_counts(&action.body);
        if calls == 0 {
            continue;
        }
        fresh += 1;
        let k = fresh;
        let mut map = BTreeMap::new();
        for p in action.params.iter_mut().filter(|p| !p.name.contains('@')) {
            let renamed = format!("{}@c{k}", p.name);
            map.insert(p.name.clone(), Expr::Ident(renamed.clone(), p.span));
            p.name = renamed;
        }
        if !map.is_empty() {
            action.body = subst_stmts(
                &action.body,
                &mut Subst::values(&map, records),
                &BTreeMap::new(),
            );
        }
        if locals != 0 {
            apart(&mut action.body, 'b', records, &mut fresh, BTreeMap::new());
        }
        fresh += calls;
    }
}

/// Count the caller's local bindings and the names its calls draw (LLP 1017 §11).
/// Even a caller with nothing to rename advances the counter for later actions.
fn name_counts(body: &[Stmt]) -> (u32, u32) {
    let (mut locals, mut calls) = (0, 0);
    let mut stack: Vec<(&[Stmt], bool)> = Vec::new();
    let mut next = Some((body, false));
    while let Some((block, nested)) = next {
        for stmt in block {
            let names = if nested { &mut calls } else { &mut locals };
            match stmt {
                Stmt::Let { .. } => *names += 1,
                Stmt::If {
                    then, otherwise, ..
                } => {
                    stack.push((then, nested));
                    stack.push((otherwise, nested));
                }
                Stmt::Match { some, none, .. } => {
                    *names += 1;
                    stack.push((&some.1, nested));
                    stack.push((none, nested));
                }
                Stmt::MatchArms { arms, .. } => {
                    for arm in arms {
                        *names += arm.pattern.bindings().len() as u32;
                        stack.push((&arm.body, nested));
                    }
                }
                Stmt::Call { args, body, .. } => {
                    // One name for the call's parameters. Skip their leading `let`s.
                    calls += 1;
                    stack.push((&body[args.len().min(body.len())..], true));
                }
                _ => {}
            }
        }
        next = stack.pop();
    }
    (locals, calls)
}

/// Every `let` and `match` binding in `body` renamed to a name no author
/// can write, its reads with it; a call's body is its own and is left as it
/// is, its arguments and parameters' `let`s renamed with the rest.
fn apart(
    body: &mut [Stmt],
    tag: char,
    records: &BTreeSet<String>,
    fresh: &mut u32,
    mut env: BTreeMap<String, String>,
) {
    fn bind(name: &mut String, tag: char, fresh: &mut u32, env: &mut BTreeMap<String, String>) {
        *fresh += 1;
        let renamed = format!("{name}@{tag}{fresh}");
        let original = std::mem::replace(name, renamed.clone());
        env.insert(original, renamed);
    }

    for stmt in body {
        let mut subst = Subst::values(&env, records);
        let mut apply = |expr: &mut Expr| {
            if !env.is_empty() {
                *expr = subst_expr(expr, &mut subst);
            }
        };
        match stmt {
            Stmt::Let { name, expr, .. } => {
                apply(expr);
                bind(name, tag, fresh, &mut env);
            }
            Stmt::Assign { expr, .. } => apply(expr),
            Stmt::Command { args, .. } | Stmt::Send { args, .. } => {
                args.iter_mut().for_each(apply);
            }
            Stmt::Refresh { target, .. }
            | Stmt::More { target, .. }
            | Stmt::Retry { target, .. } => {
                if let Some(renamed) = env.get(target) {
                    target.clone_from(renamed);
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                apply(cond);
                apart(then, tag, records, fresh, env.clone());
                apart(otherwise, tag, records, fresh, env.clone());
            }
            Stmt::Match {
                subject,
                some,
                none,
                ..
            } => {
                apply(subject);
                let mut some_env = env.clone();
                bind(&mut some.0, tag, fresh, &mut some_env);
                apart(&mut some.1, tag, records, fresh, some_env);
                apart(none, tag, records, fresh, env.clone());
            }
            Stmt::MatchArms {
                subject,
                outcome,
                arms,
                ..
            } => {
                apply(subject);
                if !env.is_empty() {
                    if let Some(outcome) = outcome {
                        *outcome = subst_outcome_subject(outcome, &mut subst);
                    }
                }
                for arm in arms {
                    let mut arm_env = env.clone();
                    if let crate::ast::MatchPattern::Variant { bindings, .. } = &mut arm.pattern {
                        for name in bindings.iter_mut().filter(|name| *name != "_") {
                            bind(name, tag, fresh, &mut arm_env);
                        }
                    }
                    apart(&mut arm.body, tag, records, fresh, arm_env);
                }
            }
            Stmt::Call { args, body, .. } => {
                for param in body.iter_mut().take(args.len()) {
                    if let Stmt::Let { expr, .. } = param {
                        apply(expr);
                    }
                }
                args.iter_mut().for_each(apply);
            }
        }
    }
}

/// Keep one refusal per source site, even if several callers reach it.
fn dedup(errors: &mut Vec<SyntaxError>) {
    let mut seen = BTreeSet::new();
    errors.retain(|e| seen.insert((e.span, e.id, e.message.clone())));
}

#[derive(Default)]
struct Budget {
    expand: bool,
    cost: Cost,
    calls: Vec<(usize, Span)>,
    write: Option<Span>,
}

struct Cx<'a> {
    actions: &'a [Action],
    named: BTreeMap<&'a str, usize>,
    budgets: Vec<Budget>,
    /// Step 1 recognizes local calls. Step 2 expands only the calls lifting marked.
    local: bool,
    records: &'a BTreeSet<String>,
    tags: (char, char),
    fresh: u32,
    errors: Vec<SyntaxError>,
    curried_args: BTreeSet<String>,
}

impl<'a> Cx<'a> {
    fn checked(
        actions: &'a [Action],
        local: bool,
        file: &File,
        records: &'a BTreeSet<String>,
    ) -> Result<Self, SyntaxError> {
        let mut named = BTreeMap::new();
        for (i, action) in actions.iter().enumerate() {
            // As in name lookup, keep the first declaration on a duplicate.
            named.entry(action.name.as_str()).or_insert(i);
        }
        let mut cx = Self {
            actions,
            named,
            budgets: Vec::with_capacity(actions.len()),
            local,
            records,
            tags: if local { ('s', 'v') } else { ('t', 'u') },
            fresh: 0,
            errors: Vec::new(),
            curried_args: BTreeSet::new(),
        };
        let collections = file.names.collections.as_ref();
        for action in actions {
            let mut budget = Budget::default();
            budget.cost.charge(&action.body, &mut |stmt| {
                if let Stmt::Command { span, .. } = stmt {
                    if collections.is_some_and(|c| c.writes.contains_key(span)) {
                        budget.write.get_or_insert(*span);
                    }
                }
                let Some((target, arity)) = cx.target(stmt) else {
                    return;
                };
                budget.expand = true;
                if let Some(&i) = cx.named.get(target) {
                    // The type pass refuses bad arity. It contributes no body.
                    if actions[i].params.len() == arity {
                        budget.calls.push((i, stmt.span()));
                    }
                }
            });
            cx.budgets.push(budget);
        }
        cx.check_sizes()?;
        Ok(cx)
    }

    fn target<'s>(&self, stmt: &'s Stmt) -> Option<(&'s str, usize)> {
        match stmt {
            Stmt::Command { name, args, .. } if self.calls_local(name) => Some((name, args.len())),
            Stmt::Call { action, args, .. } => Some((action.strip_prefix(MARK)?, args.len())),
            _ => None,
        }
    }

    fn calls_local(&self, name: &str) -> bool {
        self.local && !HOST_COMMANDS.contains(&name) && self.named.contains_key(name)
    }

    /// Finish each callee once, then add its full cost at every site. An
    /// unchecked chain can be much deeper than the compiler's stack.
    fn check_sizes(&mut self) -> Result<(), SyntaxError> {
        #[derive(Clone, Copy)]
        enum Visit {
            New,
            Active,
            Done,
        }
        let mut visits = vec![Visit::New; self.actions.len()];
        let mut stack = Vec::new();
        for root in 0..self.actions.len() {
            if matches!(visits[root], Visit::Done) {
                continue;
            }
            let mut first_over = None;
            stack.push((root, 0));
            while let Some((i, next)) = stack.last_mut() {
                let i = *i;
                visits[i] = Visit::Active;
                let Some(&(j, span)) = self.budgets[i].calls.get(*next) else {
                    visits[i] = Visit::Done;
                    stack.pop();
                    continue;
                };
                match visits[j] {
                    Visit::New => {
                        stack.push((j, 0));
                        continue;
                    }
                    Visit::Active => return Err(self.cycle(&stack, j, span)),
                    Visit::Done => {}
                }
                *next += 1;
                let child = self.budgets[j].cost;
                let cost = &mut self.budgets[i].cost;
                cost.statements = cost.statements.saturating_add(child.statements);
                cost.bindings = cost
                    .bindings
                    .saturating_add(child.bindings)
                    .saturating_add(self.actions[j].params.len());
                if i == root && (cost.statements > LIMIT || cost.bindings > LIMIT) {
                    first_over.get_or_insert((span, cost.statements > LIMIT));
                }
            }
            // Report in declaration order, independent of traversal order.
            if let Some((span, statements)) = first_over {
                return Err(self.size_error(root, span, statements));
            }
        }
        Ok(())
    }

    fn cycle(&self, stack: &[(usize, usize)], target: usize, span: Span) -> SyntaxError {
        let mut pending = vec![target];
        let mut seen = BTreeSet::new();
        while let Some(i) = pending.pop() {
            if seen.insert(i) {
                if let Some(span) = self.budgets[i].write {
                    return SyntaxError {
                        id: "syntax-collection-write-cycle",
                        message: "a recursive call reaches this write; move the write to a bounded action".into(),
                        span,
                    };
                }
                pending.extend(self.budgets[i].calls.iter().map(|&(j, _)| j));
            }
        }
        let name = shown(&self.actions[target].name);
        let mut way: Vec<_> = stack
            .iter()
            .map(|&(i, _)| shown(&self.actions[i].name))
            .collect();
        way.push(name);
        SyntaxError {
            id: "syntax-call-cycle",
            message: format!(
                "calling `{name}` comes back to an action already on the way: {}; an action never calls itself, directly or through others",
                way.join(" → ")
            ),
            span,
        }
    }

    // Search the checked graph once, even if many routes reach the same action.
    // A direct site count is evidence of cost, not a claim that calls can be removed.
    fn nested_repeat(
        &self,
        root: usize,
        total: usize,
        unit: &str,
        per_call: impl Fn(usize) -> usize,
    ) -> Option<String> {
        if total == usize::MAX {
            return None;
        }
        let mut parents = vec![None; self.actions.len()];
        parents[root] = Some(root);
        let mut pending = vec![root];
        let mut best = None;
        while let Some(caller) = pending.pop() {
            let mut sites = BTreeMap::<usize, usize>::new();
            for &(target, _) in &self.budgets[caller].calls {
                if parents[target].is_none() {
                    parents[target] = Some(caller);
                    pending.push(target);
                }
                *sites.entry(target).or_default() += 1;
            }
            for (target, count) in sites {
                let score = (count - 1).saturating_mul(per_call(target));
                if score >= total - LIMIT {
                    best = best.max(Some((score, caller, target, count)));
                }
            }
        }
        let (_, mut caller, target, count) = best?;
        let mut route = Vec::new();
        loop {
            route.push(format!("`{}`", shown(&self.actions[caller].name)));
            if caller == root {
                break;
            }
            caller = parents[caller]?;
        }
        route.reverse();
        let name = shown(&self.actions[target].name);
        let each = per_call(target);
        let unit = if each == 1 {
            unit.trim_end_matches('s')
        } else {
            unit
        };
        Some(format!(
            "On {}, the {count} calls to `{name}` add {each} {unit} each.",
            route.join(" → ")
        ))
    }

    fn size_error(&self, root: usize, span: Span, statements: bool) -> SyntaxError {
        let action = &self.actions[root];
        let budget = &self.budgets[root];
        let (total, unit) = if statements {
            (budget.cost.statements, "statements")
        } else {
            (budget.cost.bindings, "argument bindings")
        };
        let caller = shown(&action.name);
        let mut message = if total == usize::MAX {
            format!("`{caller}` expands past the limit of {LIMIT} {unit}. ")
        } else {
            format!("`{caller}` expands to {total} {unit}. The limit is {LIMIT}. ")
        };
        let mut sites = BTreeMap::<usize, usize>::new();
        for &(i, _) in &budget.calls {
            *sites.entry(i).or_default() += 1;
        }
        let per_call = |i: usize| {
            let cost = self.budgets[i].cost;
            if statements {
                cost.statements
            } else {
                cost.bindings.saturating_add(self.actions[i].params.len())
            }
        };
        let repeated = sites
            .into_iter()
            .filter(|&(i, n)| n > 1 && per_call(i) > 0)
            .max_by_key(|&(i, n)| n.saturating_mul(per_call(i)));
        if let Some((i, n)) = repeated {
            let target = &self.actions[i].name;
            let name = shown(target);
            let each = per_call(i);
            if each == usize::MAX {
                message += &format!("The {n} calls to `{name}` each exceed that limit. ");
            } else {
                message += &format!("The {n} calls to `{name}` add {each} each. ");
            }
            if self.dispatches(&action.body, target) {
                message += &format!(
                    "Select the argument with `match` and call `{name}` once when a case matches."
                );
            } else if statements {
                message += &format!("Call `{name}` from fewer places or shorten its body.");
            } else {
                message += &format!("Call `{name}` from fewer places or pass fewer arguments.");
            }
        } else if let Some(detail) = self.nested_repeat(root, total, unit, per_call) {
            message += &detail;
        } else {
            message += "Shorten the call chain or reduce the work in its actions.";
        }
        SyntaxError {
            id: "syntax-call-size",
            message,
            span,
        }
    }

    fn dispatches(&self, body: &[Stmt], target: &str) -> bool {
        let calls = |arm: &[Stmt]| matches!(arm, [s] if self.target(s) == Some((target, 1)));
        match body {
            [Stmt::MatchArms { arms, .. }] => arms.iter().all(|a| calls(&a.body)),
            [Stmt::Match { some, none, .. }] => calls(&some.1) && calls(none),
            _ => {
                // Independent guards can become one selection only if they
                // compare the same key against distinct values.
                let mut key = None;
                let mut values = BTreeSet::new();
                body.iter().all(|s| {
                    let Stmt::If {
                        cond: Expr::Binary(BinOp::Eq, lhs, rhs, _),
                        then,
                        otherwise,
                        ..
                    } = s
                    else {
                        return false;
                    };
                    let (Expr::Ident(name, _), Expr::Str(value, _)) = (&**lhs, &**rhs) else {
                        return false;
                    };
                    *key.get_or_insert(name) == name
                        && values.insert(value)
                        && calls(then)
                        && (otherwise.is_empty() || (body.len() == 1 && calls(otherwise)))
                })
            }
        }
    }

    fn expand(&mut self) -> impl Iterator<Item = (usize, Vec<Stmt>)> + use<'_, 'a> {
        self.actions.iter().enumerate().filter_map(|(i, action)| {
            if !self.budgets[i].expand {
                return None;
            }
            let mut body = action.body.clone();
            self.block(&mut body);
            #[cfg(debug_assertions)]
            if self.errors.is_empty() {
                let mut actual = Cost::default();
                actual.charge(&body, &mut |_| {});
                debug_assert_eq!(self.budgets[i].cost, actual);
            }
            Some((i, body))
        })
    }

    /// A block with every call in it expanded, at every position: a call's
    /// own body too, where step 2 finds the prop calls of a callee of the
    /// same component.
    fn block(&mut self, body: &mut [Stmt]) {
        for stmt in body {
            match stmt {
                Stmt::If {
                    then, otherwise, ..
                } => {
                    self.block(then);
                    self.block(otherwise);
                }
                Stmt::Match { some, none, .. } => {
                    self.block(&mut some.1);
                    self.block(none);
                }
                Stmt::MatchArms { arms, .. } => {
                    for arm in arms {
                        self.block(&mut arm.body);
                    }
                }
                Stmt::Command { name, args, span } if self.calls_local(name) => {
                    let authored = args.len();
                    *stmt = self.call(name, std::mem::take(args), authored, None, *span);
                }
                Stmt::Call {
                    action,
                    args,
                    authored,
                    binding,
                    span,
                    ..
                } if action.starts_with(MARK) => {
                    *stmt = self.call(
                        &action[MARK.len()..],
                        std::mem::take(args),
                        *authored,
                        *binding,
                        *span,
                    );
                }
                Stmt::Call { body, .. } if !self.local => {
                    self.block(body);
                }
                _ => {}
            }
        }
    }

    /// The call of `target` with `args` (`authored` of them the call's own,
    /// the rest held where the action was passed): the callee's parameters
    /// as `let`s of the arguments, then its statements, every name it binds
    /// renamed apart and its own calls expanded in turn. A call that cannot
    /// be expanded keeps no body: its refusal is made here, or by the type
    /// pass from its counts.
    fn call(
        &mut self,
        target: &str,
        args: Vec<Expr>,
        authored: usize,
        binding: Option<Span>,
        span: Span,
    ) -> Stmt {
        let callee = self.named.get(target).map(|&i| &self.actions[i]);
        let captures = callee.map_or(0, |c| {
            c.params
                .iter()
                .take_while(|p| p.name.starts_with(CAPTURE))
                .count()
        });
        let curried = (args.len() - authored).saturating_sub(captures);
        for arg in args.iter().skip(captures).take(curried) {
            if let Expr::Ident(name, _) = arg {
                self.curried_args.insert(name.clone());
            }
        }
        let body = self.body(callee, target, &args, span);
        Stmt::Call {
            action: target.to_string(),
            args,
            body,
            authored,
            curried,
            binding,
            span,
        }
    }

    fn body(
        &mut self,
        callee: Option<&Action>,
        target: &str,
        args: &[Expr],
        span: Span,
    ) -> Vec<Stmt> {
        let Some(callee) = callee else {
            if target != "?" {
                self.errors.push(SyntaxError {
                    id: "syntax-call-target",
                    message: format!("`{target}` is not an action"),
                    span,
                });
            }
            return Vec::new();
        };
        if args.len() != callee.params.len() {
            return Vec::new();
        }
        self.fresh += 1;
        if callee.params.is_empty() && name_counts(&callee.body).0 == 0 {
            let mut body = callee.body.clone();
            self.block(&mut body);
            return body;
        }
        let k = self.fresh;
        let tag = self.tags.0;
        let renamed = |p: &str| format!("{p}@{tag}{k}");
        let map: BTreeMap<String, Expr> = callee
            .params
            .iter()
            .map(|p| (p.name.clone(), Expr::Ident(renamed(&p.name), p.span)))
            .collect();
        let mut own = subst_stmts(
            &callee.body,
            &mut Subst::values(&map, self.records),
            &BTreeMap::new(),
        );
        apart(
            &mut own,
            self.tags.1,
            self.records,
            &mut self.fresh,
            BTreeMap::new(),
        );
        self.block(&mut own);
        let mut body: Vec<Stmt> = callee
            .params
            .iter()
            .zip(args)
            .map(|(p, arg)| Stmt::Let {
                name: renamed(&p.name),
                // A `none` or `[]` is typed by the parameter's declaration,
                // as a use's argument is by its prop's, so the callee's
                // reads of it are not reads of `?`.
                expr: match &p.ty {
                    Some(ty) if super::untyped_leaf(arg) => {
                        Expr::Typed(Box::new(arg.clone()), ty.clone(), arg.span())
                    }
                    _ => arg.clone(),
                },
                span,
            })
            .collect();
        body.extend(own);
        body
    }
}

/// A name as its author wrote it, without its component or view suffix.
pub fn shown(name: &str) -> &str {
    name.split('#').next().unwrap_or(name)
}
