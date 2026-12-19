//! @ref LLP 1092 D9 — a gated task's gate and key are read at commits, not
//! as the clock moves: one that reads `performanceNow()`, directly, through a derive
//! or through a `fn` body, is refused (`analyze-task-gate-clock`).

use super::AnalyzeError;
use contract_syntax::inline::routes::collect_expr_idents;
use contract_syntax::{Component, Expr, FnDecl, Stmt, TaskKind};
use std::collections::{BTreeMap, BTreeSet};

/// Every gate or key of `c`'s tasks that reads the clock.
pub(super) fn check(c: &Component, fns: &[FnDecl]) -> Vec<AnalyzeError> {
    let mut errors = reactive_cycles(c, fns);
    for t in &c.tasks {
        for (what, e) in [("gate", &t.gate), ("key", &t.key)] {
            let Some(e) = e else { continue };
            let mut seen = BTreeSet::new();
            if let Some(at) = clock(e, c, fns, &mut seen, &BTreeSet::new()) {
                errors.push(AnalyzeError {
                    id: "analyze-task-gate-clock",
                    message: format!(
                        "`task {}`'s {what} reads `performanceNow()`{}. A gate is read at commits, not as the clock moves, so an `after` gated on `performanceNow()` cannot be dropped before it fires, and an `every` stops up to an interval late. Gate on state (`toast != \"\"`) and let `after(5000, …)` measure the time",
                        t.name,
                        match at {
                            Through::Direct => String::new(),
                            Through::Derive(d) => format!(" through `{d}`"),
                            Through::Fn(f) => format!(" through `fn {f}`"),
                        }
                    ),
                    span: e.span(),
                    related: Vec::new(),
                });
            }
        }
    }
    // @ref LLP 1125 D2 — a sequence's gate and key as a task's; its `play`
    // arguments are re-read after every commit, not as the clock moves, so
    // one that reads the clock would change at commits only.
    for q in &c.sequences {
        let options = q
            .options
            .iter()
            .map(|(name, e, _)| (name.as_str(), Some(e)));
        let gates = [("gate", q.gate.as_ref()), ("key", q.key.as_ref())];
        let play = [("tracks", Some(&q.tracks))].into_iter().chain(options);
        for (what, e) in gates.into_iter().chain(play) {
            let Some(e) = e else { continue };
            let mut seen = BTreeSet::new();
            let Some(at) = clock(e, c, fns, &mut seen, &BTreeSet::new()) else {
                continue;
            };
            let gate = matches!(what, "gate" | "key");
            let through = match at {
                Through::Direct => String::new(),
                Through::Derive(d) => format!(" through `{d}`"),
                Through::Fn(f) => format!(" through `fn {f}`"),
            };
            errors.push(AnalyzeError {
                id: if gate { "analyze-task-gate-clock" } else { "analyze-sequence-clock" },
                message: if gate {
                    format!("`sequence {}`'s {what} reads `performanceNow()`{through}. A gate is read at commits, not as the clock moves; gate on state (`playing`)", q.name)
                } else {
                    format!("`sequence {}`'s `{what}` reads `performanceNow()`{through}. `play`'s arguments are re-read at commits, not as the clock moves; the runner times each step from the beat, so say where in the pattern a step falls (`beat=`), not when", q.name)
                },
                span: e.span(),
                related: Vec::new(),
            });
        }
    }
    errors
}

enum Through {
    Direct,
    Derive(String),
    Fn(String),
}

/// Where `e` reads the clock, if it does: `performanceNow()` itself, or the first
/// derive or `fn` whose value does.
fn clock<'a>(
    e: &'a Expr,
    c: &'a Component,
    fns: &'a [FnDecl],
    seen: &mut BTreeSet<(&'static str, &'a str)>,
    bound: &BTreeSet<&'a str>,
) -> Option<Through> {
    match e {
        Expr::Call(name, args, _)
            if name == "performanceNow"
                && args.is_empty()
                && !fns.iter().any(|f| f.name == "performanceNow") =>
        {
            Some(Through::Direct)
        }
        Expr::Call(name, args, _) => {
            if let Some(f) = fns.iter().find(|f| &f.name == name) {
                if seen.insert(("fn", &f.name)) {
                    let locals = f.params.iter().map(|p| p.name.as_str()).collect();
                    if clock(&f.body, c, fns, seen, &locals).is_some() {
                        return Some(Through::Fn(shown(name)));
                    }
                }
            }
            args.iter().find_map(|a| clock(a, c, fns, seen, bound))
        }
        Expr::Ident(name, _) if !bound.contains(name.as_str()) => {
            if seen.insert(("derive", name)) {
                if let Some(d) = c.derives.iter().find(|d| d.name == *name) {
                    // A derive's inputs belong to its declaration, not the caller's locals.
                    return clock(&d.expr, c, fns, seen, &BTreeSet::new())
                        .map(|_| Through::Derive(shown(name)));
                }
            }
            None
        }
        _ => e.scoped_operands().find_map(|(x, binds)| {
            if binds.is_empty() {
                return clock(x, c, fns, seen, bound);
            }
            let mut locals = bound.clone();
            locals.extend(binds.iter());
            clock(x, c, fns, seen, &locals)
        }),
    }
}

/// A name as written: a lifted child's `name#N` without its suffix.
fn shown(name: &str) -> String {
    name.split('#').next().unwrap_or(name).to_string()
}

/// Both change tasks and page requests depend on the free inputs of every
/// derive and resource they read. A write back into that set retriggers them.
fn reactive_cycles(c: &Component, fns: &[FnDecl]) -> Vec<AnalyzeError> {
    let tasks: Vec<_> = c
        .tasks
        .iter()
        .filter(|t| t.kind == TaskKind::Change)
        .collect();
    if tasks.is_empty() && !c.resources.iter().any(|r| r.pages.is_some()) {
        return Vec::new();
    }
    let mut dependencies = BTreeMap::new();
    for d in &c.derives {
        let mut free = BTreeSet::new();
        collect_expr_idents(&d.expr, &mut BTreeSet::new(), &mut free);
        dependencies.insert(d.name.as_str(), free);
    }
    for r in &c.resources {
        dependencies.insert(r.name.as_str(), r.request_reads());
    }
    let inputs = |roots: &BTreeSet<String>| {
        let mut pending: Vec<_> = roots.iter().cloned().collect();
        let mut read = BTreeSet::new();
        while let Some(name) = pending.pop() {
            if read.contains(&name) {
                continue;
            }
            if let Some(more) = dependencies.get(name.as_str()) {
                pending.extend(more.iter().cloned());
            }
            read.insert(name);
        }
        read
    };
    let mut errors = Vec::new();
    for r in &c.resources {
        let Some(pages) = &r.pages else { continue };
        if inputs(&dependencies[r.name.as_str()]).contains(&r.name) {
            errors.push(AnalyzeError {
                id: "analyze-resource-pages-cycle",
                message: format!("`{}` reads its own result or status. Base the request and gate on independent inputs and use the reply parameter in `next`.", shown(&r.name)),
                span: pages.span,
                related: Vec::new(),
            });
        }
        let mut seen = BTreeSet::new();
        let request = BTreeSet::from([pages.cursor.as_str()]);
        let mut next = BTreeSet::from([pages.page.as_str()]);
        next.extend(pages.prev.as_deref());
        if r.args
            .iter()
            .any(|e| clock(e, c, fns, &mut seen, &request).is_some())
            || r.gate
                .as_ref()
                .is_some_and(|e| clock(e, c, fns, &mut seen, &BTreeSet::new()).is_some())
            || clock(&pages.next, c, fns, &mut seen, &next).is_some()
        {
            errors.push(AnalyzeError {
                id: "analyze-resource-pages-clock",
                message: format!("the query for `{}` reads `performanceNow()`. Sample the clock into state in an action so the query stays stable between pages.", shown(&r.name)),
                span: pages.span,
                related: Vec::new(),
            });
        }
    }
    let reads: Vec<_> = tasks
        .iter()
        .map(|t| {
            let mut free = BTreeSet::new();
            for e in t.gate.iter().chain(t.key.iter()) {
                collect_expr_idents(e, &mut BTreeSet::new(), &mut free);
            }
            inputs(&free)
        })
        .collect();
    // `sends` holds the mutations a body sends. Only a send runs a mutation's refreshes and
    // `then`; assigning its result slot writes the slot and nothing more.
    fn effects<'a>(body: &'a [Stmt], out: &mut BTreeSet<&'a str>, sends: &mut BTreeSet<&'a str>) {
        for s in body {
            match s {
                Stmt::Send { target, .. } => {
                    out.insert(target);
                    sends.insert(target);
                }
                Stmt::Assign { target, .. }
                | Stmt::Refresh { target, .. }
                | Stmt::More { target, .. }
                | Stmt::Retry { target, .. } => {
                    out.insert(target);
                }
                Stmt::If {
                    then, otherwise, ..
                } => {
                    effects(then, out, sends);
                    effects(otherwise, out, sends);
                }
                Stmt::Match { some, none, .. } => {
                    effects(&some.1, out, sends);
                    effects(none, out, sends);
                }
                Stmt::MatchArms { arms, .. } => {
                    for arm in arms {
                        effects(&arm.body, out, sends);
                    }
                }
                Stmt::Call { body, .. } => effects(body, out, sends),
                Stmt::Let { .. } | Stmt::Command { .. } => {}
            }
        }
    }
    let writes: Vec<_> = tasks
        .iter()
        .map(|t| {
            let mut out = BTreeSet::new();
            let mut sends = BTreeSet::new();
            if let Some(a) = c.actions.iter().find(|a| a.name == t.timer.1) {
                effects(&a.body, &mut out, &mut sends);
            }
            let mut seen = BTreeSet::new();
            loop {
                let before = seen.len();
                for m in &c.mutations {
                    if !sends.contains(m.name.as_str()) || !seen.insert(m.name.as_str()) {
                        continue;
                    }
                    out.extend(m.refreshes.iter().map(|(n, _)| n.as_str()));
                    for (name, _) in m.continuations() {
                        if let Some(a) = c.actions.iter().find(|a| &a.name == name) {
                            effects(&a.body, &mut out, &mut sends);
                        }
                    }
                }
                if seen.len() == before {
                    break;
                }
            }
            out
        })
        .collect();
    let edges: Vec<Vec<usize>> = writes
        .iter()
        .map(|written| {
            reads
                .iter()
                .enumerate()
                .filter_map(|(i, read)| {
                    written.iter().any(|name| read.contains(*name)).then_some(i)
                })
                .collect()
        })
        .collect();
    for (start, task) in tasks.iter().enumerate() {
        let mut pending = edges[start].clone();
        let mut visited = BTreeSet::new();
        while let Some(i) = pending.pop() {
            if i == start {
                errors.push(AnalyzeError { id: "analyze-change-cycle",
                    message: format!("`task {}` can change its own gate or key through its action or another change task. Use a derive for pure values; a change action must not write or refresh an input of its trigger", task.name),
                    span: task.span, related: Vec::new() });
                break;
            }
            if visited.insert(i) {
                pending.extend(&edges[i]);
            }
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_feed(next: &str, extra: &str) -> Vec<AnalyzeError> {
        let src = format!(
            "component App:
  state step = 1
  resource feed = fetch(cursor)
    pages cursor: number
    next (page, prev) => {next}
    limit 4
    as shape number
  {extra}
  view:
    text \"ok\"
"
        );
        let file = contract_syntax::parse(&src).unwrap();
        let checked = contract_types::check(&file, |_| false).unwrap();
        check(&checked.expanded.root, &file.fns)
    }

    #[test]
    fn page_requests_cannot_change_their_own_identity() {
        let capture = "some(page + step)";
        let action = "action advance\n    more feed";
        assert!(check_feed(capture, action).is_empty());
        for (next, extra, id) in [
            ("some(feed.length)", action, "analyze-resource-pages-cycle"),
            ("some(size)", "derive size = feed.length", "analyze-resource-pages-cycle"),
            ("some(tick)", "derive tick = performanceNow()", "analyze-resource-pages-clock"),
            (capture, "task load key=hasMore(feed):\n    change(increase)\n  action increase\n    step = step + 1", "analyze-change-cycle"),
        ] {
            let errors = check_feed(next, extra);
            assert_eq!(errors.iter().map(|e| e.id).collect::<Vec<_>>(), [id], "{next}");
        }
    }
}
