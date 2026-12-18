//! Pre-expansion classification of closed-interface components for unexpanded frontend
//! checking (`LLP 1243.002` D4 / Wave 4).
//!
//! When a component satisfies every closed-interface invariant (complete prop/slot/derive/action
//! types, no `provide`/`inject`/resources/mutations/tasks, pure local actions, acyclic DAG of
//! depth <= 16, and no context-dependent or literal-folded attributes that require caller
//! substitution), `contract_types` retains its `Node::Use` sites unexpanded during checking and
//! validates its body once rather than expanding $O(U \cdot |C|)$ or $O(2^D)$ AST copies.
//!
//! Crucially, closed components whose body has zero `provide`/`inject` and whose slot fills are
//! checked in the caller's scope (`Node::Use.children`) also allow `injects::check_injects` to
//! avoid re-traversing exponential `slot` wrapper trees.

use crate::{ComponentTypes, Ty, Types};
use contract_syntax::{Attr, Component, Expr, File, Node, Stmt};
use std::collections::{BTreeMap, BTreeSet};

/// Tags guaranteed to be self-contained inside a closed-interface component (matching
/// `contract_lower::components_frames::FRAMED_BODY_TAGS`, excluding `scroll`, `svg`, and
/// any ancestor-sensitive tags so lowering is guaranteed to admit them).
const CLOSED_BODY_TAGS: &[&str] = &[
    "view", "column", "row", "text", "image", "hr", "progress", "button", "link",
];

/// Root tags allowed for a closed-interface component checked unexpanded.
const CLOSED_ROOTS: &[&str] = &[
    "view", "column", "row", "text", "progress", "button", "link",
];

/// Attributes whose lowering or validation depends on caller placement or literal folding.
const CLOSED_PLACED_ATTRS: &[&str] = &[
    "-exact-menu-keys",
    "-exact-menu-remove",
    "a11y-merge",
    "action",
    "class",
    "contextTarget",
    "delete",
    "historyswipe",
    "listStyle",
    "navigate",
    "popover",
    "role",
    "surface",
    "swipeLeading",
    "swipeTrailing",
    "wrap-flow",
];

fn closed_attr_ok(a: &Attr) -> bool {
    if CLOSED_PLACED_ATTRS.contains(&a.name.as_str())
        || a.name.starts_with("navigation")
        || a.name.starts_with("aria-")
        || a.name.starts_with(':')
        || a.name.contains(':')
    {
        return false;
    }
    if a.value
        .walk()
        .any(|e| matches!(e, Expr::Ident(id, _) if id == contract_syntax::EXACT_RM_RESOURCE))
    {
        return false;
    }
    // Keep components whose style/prop attributes depend on component inputs/props conservative
    // unless the attribute is a handler (`press=...`) or a simple literal/text/testId binding.
    if matches!(
        a.value,
        Expr::Str(..) | Expr::Number(..) | Expr::Bool(..) | Expr::None(..)
    ) {
        return true;
    }
    if crate::is_handler(&a.name, &a.value) {
        return true;
    }
    // `testId` and `id` take arbitrary computed strings safely without literal style validation.
    matches!(a.name.as_str(), "testId" | "id" | "alt" | "href")
}

fn stmts_pure_local(stmts: &[Stmt]) -> bool {
    stmts.iter().all(|s| match s {
        Stmt::Assign { .. } | Stmt::Let { .. } => true,
        Stmt::If {
            then, otherwise, ..
        } => stmts_pure_local(then) && stmts_pure_local(otherwise),
        Stmt::Match { some, none, .. } => stmts_pure_local(&some.1) && stmts_pure_local(none),
        Stmt::MatchArms { arms, .. } => arms.iter().all(|a| stmts_pure_local(&a.body)),
        _ => false,
    })
}

fn root_element_tag(view: &[Node]) -> Option<&str> {
    if view.len() != 1 {
        return None;
    }
    match &view[0] {
        Node::Element { tag, .. } if CLOSED_ROOTS.contains(&tag.as_str()) => Some(tag.as_str()),
        _ => None,
    }
}

fn direct_use_targets(c: &Component) -> Vec<&str> {
    let mut out = Vec::new();
    for n in Node::walk(&c.view) {
        if let Node::Use { name, .. } = n {
            out.push(name.as_str());
        }
    }
    out
}

fn all_value_props_read(c: &Component, ct: &ComponentTypes) -> bool {
    let mut names = BTreeSet::new();
    for s in &c.states {
        for e in s.expr.walk() {
            if let Expr::Ident(n, _) | Expr::Call(n, _, _) = e {
                names.insert(n.as_str());
            }
        }
    }
    for d in &c.derives {
        for e in d.expr.walk() {
            if let Expr::Ident(n, _) | Expr::Call(n, _, _) = e {
                names.insert(n.as_str());
            }
        }
    }
    fn walk_stmts<'a>(stmts: &'a [Stmt], names: &mut BTreeSet<&'a str>) {
        for s in stmts {
            match s {
                Stmt::Assign { expr, .. } | Stmt::Let { expr, .. } => {
                    for e in expr.walk() {
                        if let Expr::Ident(n, _) | Expr::Call(n, _, _) = e {
                            names.insert(n.as_str());
                        }
                    }
                }
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    for e in cond.walk() {
                        if let Expr::Ident(n, _) | Expr::Call(n, _, _) = e {
                            names.insert(n.as_str());
                        }
                    }
                    walk_stmts(then, names);
                    walk_stmts(otherwise, names);
                }
                Stmt::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    for e in subject.walk() {
                        if let Expr::Ident(n, _) | Expr::Call(n, _, _) = e {
                            names.insert(n.as_str());
                        }
                    }
                    walk_stmts(&some.1, names);
                    walk_stmts(none, names);
                }
                Stmt::MatchArms { subject, arms, .. } => {
                    for e in subject.walk() {
                        if let Expr::Ident(n, _) | Expr::Call(n, _, _) = e {
                            names.insert(n.as_str());
                        }
                    }
                    for a in arms {
                        walk_stmts(&a.body, names);
                    }
                }
                _ => {}
            }
        }
    }
    for a in &c.actions {
        walk_stmts(&a.body, &mut names);
    }
    for n in Node::walk(&c.view) {
        match n {
            Node::Element {
                positional, attrs, ..
            } => {
                for e in positional.iter().chain(attrs.iter().map(|a| &a.value)) {
                    for x in e.walk() {
                        if let Expr::Ident(n, _) | Expr::Call(n, _, _) = x {
                            names.insert(n.as_str());
                        }
                    }
                }
            }
            Node::Use { args, .. } => {
                for a in args {
                    for x in a.value.walk() {
                        if let Expr::Ident(n, _) | Expr::Call(n, _, _) = x {
                            names.insert(n.as_str());
                        }
                    }
                }
            }
            other => {
                for e in other.exprs() {
                    for x in e.walk() {
                        if let Expr::Ident(n, _) | Expr::Call(n, _, _) = x {
                            names.insert(n.as_str());
                        }
                    }
                }
            }
        }
    }
    c.props
        .iter()
        .zip(&ct.props)
        .filter(|(_, ty)| !matches!(ty, Ty::Action(_)))
        .all(|(p, _)| names.contains(p.name.as_str()))
}

/// Check whether `c` is a strictly closed-interface component that can be checked once
/// without syntactic expansion during `contract_types::check_with_sites`.
fn is_closed_candidate(file: &File, c: &Component, ct: &ComponentTypes) -> bool {
    // Must not be a route component or have any ambient/host-lifted declarations.
    let own = c.resources.is_empty()
        && c.mutations.is_empty()
        && c.tasks.is_empty()
        && c.sequences.is_empty()
        && c.tools.is_empty()
        && c.provides.is_empty()
        && c.injects.is_empty()
        && c.params.list.is_empty()
        && c.anatomy.is_empty()
        && c.requires.is_empty()
        && c.properties.is_empty();
    if !own {
        return false;
    }
    // Every prop, action-prop parameter, local state, derive, and local action parameter must
    // be completely typed from the component's own declaration + body check.
    let props_ok = ct.props.iter().all(|t| match t {
        Ty::Action(Some(params)) => params.iter().all(Ty::is_complete),
        Ty::Action(None) => false,
        other => other.is_complete(),
    });
    let states_ok =
        ct.slots.iter().all(Ty::is_complete) && c.states.iter().all(|s| !c.persists(&s.name));
    let derives_ok = ct.derives.iter().all(Ty::is_complete);
    let actions_ok = ct
        .actions
        .iter()
        .all(|params| params.iter().all(Ty::is_complete))
        && c.actions.iter().all(|a| {
            a.params.iter().all(|p| p.ty.is_some())
                && a.effects()
                    .iter()
                    .all(|e| c.states.iter().any(|s| s.name == e.target))
                && stmts_pure_local(&a.body)
        });
    if !(props_ok && states_ok && derives_ok && actions_ok) {
        return false;
    }
    // Preserve dispatch-time capture evaluation parity for unread props alongside local actions.
    if !c.actions.is_empty() && !all_value_props_read(c, ct) {
        return false;
    }
    // Must not use prop defaults (inlining synthesizes missing default args).
    if c.props
        .iter()
        .any(|p| file.prop_default(&c.name, &p.name).is_some())
    {
        return false;
    }
    // Must have a single safe element root and only safe closed tags/attrs/nodes.
    if root_element_tag(&c.view).is_none() {
        return false;
    }
    let view_ok = Node::walk(&c.view).all(|n| match n {
        Node::Element {
            tag,
            positional,
            attrs,
            ..
        } => {
            let native_button = tag == "button"
                && !attrs.iter().any(|a| {
                    a.name == "appearance" && matches!(&a.value, Expr::Str(s, _) if s == "none")
                });
            let image_prop_src = tag == "image"
                && positional
                    .first()
                    .is_some_and(|e| e.walk().any(|x| matches!(x, Expr::Ident(..))));
            !native_button
                && !image_prop_src
                && CLOSED_BODY_TAGS.contains(&tag.as_str())
                && attrs.iter().all(closed_attr_ok)
        }
        Node::Use { .. } | Node::Children { .. } => true,
        Node::WithStyle { .. }
        | Node::MatchArms { .. }
        | Node::Empty(_)
        | Node::Section { .. }
        | Node::Slot { .. }
        | Node::Hole(_) => false,
        _ => true,
    });
    if !view_ok {
        return false;
    }
    // Keep components with unnamed buttons/controls on the regular path so V11 name checks run.
    // Check that every interactive control inside `c` has a visible label or text child.
    let controls_named = Node::walk(&c.view).all(|n| match n {
        Node::Element {
            tag,
            positional,
            attrs,
            children,
            ..
        } if matches!(tag.as_str(), "button" | "link") => {
            !positional.is_empty()
                || attrs
                    .iter()
                    .any(|a| matches!(a.name.as_str(), "aria-label" | "aria-labelledby"))
                || Node::walk(children)
                    .any(|ch| matches!(ch, Node::Element { tag, .. } if tag == "text"))
        }
        _ => true,
    });
    controls_named
}

/// Count how many static use sites target each component across the root, declared route
/// screens, and all reachable components, plus detect whether the call graph contains a
/// high-fanout or deep `slot` chain that would blow up full expansion.
fn reachable_stats<'a>(file: &'a File, types: &'a Types) -> (BTreeMap<&'a str, usize>, bool) {
    let by_name: BTreeMap<&str, &Component> = file
        .components
        .iter()
        .map(|c| (c.name.as_str(), c))
        .collect();
    let mut visited = BTreeSet::new();
    let mut stack = vec![file.components[0].name.as_str()];
    for route_comp in &types.shapes.route_components {
        stack.push(route_comp.as_str());
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut has_multi_slot_use = false;
    while let Some(name) = stack.pop() {
        if !visited.insert(name) {
            continue;
        }
        let Some(&c) = by_name.get(name) else {
            continue;
        };
        let slot_yields = Node::walk(&c.view)
            .filter(|n| matches!(n, Node::Children { .. }))
            .count();
        if slot_yields >= 2 {
            has_multi_slot_use = true;
        }
        for target in direct_use_targets(c) {
            *counts.entry(target).or_default() += 1;
            stack.push(target);
        }
    }
    (counts, has_multi_slot_use)
}

/// Check whether every `Node::Use` of `closed` across `file` sits in a plain container context
/// (never under `button`, `dialog`, `svg`, `table`, `a11y-merge`, `popover`, etc.) and supplies
/// every required prop with a concrete action/value shape, so unexpanded checking is 100%
/// equivalent to full expansion for both `contract_types` and `contract_lower`.
fn all_sites_plain_and_complete(file: &File, closed: &BTreeSet<String>) -> BTreeSet<String> {
    let mut tainted = BTreeSet::new();
    let by_name: BTreeMap<&str, &Component> = file
        .components
        .iter()
        .skip(1)
        .map(|c| (c.name.as_str(), c))
        .collect();
    const PLAIN: &[&str] = &["view", "column", "row"];
    const BAD_TAGS: &[&str] = &[
        "button", "canvas", "dialog", "dl", "g", "list", "ol", "option", "p", "select", "svg",
        "table", "text", "time", "tr", "ul",
    ];
    for c in &file.components {
        let mut stack: Vec<(&Node, bool, bool)> =
            c.view.iter().rev().map(|n| (n, false, false)).collect();
        while let Some((n, plain, bad)) = stack.pop() {
            let (plain, bad) = match n {
                Node::Use {
                    name,
                    args,
                    children,
                    ..
                } => {
                    if closed.contains(name) {
                        let missing_prop = by_name.get(name.as_str()).is_some_and(|target| {
                            target
                                .props
                                .iter()
                                .any(|p| !args.iter().any(|a| a.name == p.name))
                        });
                        let unexpected_children = !children.is_empty()
                            && by_name
                                .get(name.as_str())
                                .is_some_and(|target| !target.slot);
                        if !plain || bad || missing_prop || unexpected_children {
                            tainted.insert(name.clone());
                        }
                    }
                    if !children.is_empty() {
                        stack.extend(children.iter().rev().map(|ch| (ch, plain, bad)));
                    }
                    continue;
                }
                Node::WithStyle { .. } => (plain, true),
                Node::Element { tag, attrs, .. } => {
                    let is_bad = bad
                        || BAD_TAGS.contains(&tag.as_str())
                        || attrs
                            .iter()
                            .any(|a| matches!(a.name.as_str(), "a11y-merge" | "popover" | "role"));
                    (PLAIN.contains(&tag.as_str()) && !is_bad, is_bad)
                }
                _ => (plain, bad),
            };
            for kids in n.child_lists().into_iter().rev() {
                stack.extend(kids.iter().rev().map(|ch| (ch, plain, bad)));
            }
        }
    }
    tainted
}

/// Select the set of closed-interface components in `file` that should stay unexpanded during
/// frontend typechecking (`expand_checked_selective`) to prevent $O(2^D)$ `slot` blowup and
/// $O(U \cdot |C|)$ frontend expansion on large apps (`LLP 1243.002` D4 / Wave 4).
///
/// Conservative by design:
/// - Only activates when the program has no `contextTarget` anchors, no collections, no
///   refinements/asserts/previews/holes/chrome that rely on full expansion, and when at least
///   one closed component either participates in a multi-yield `slot` DAG (defeating $O(2^D)$)
///   or has high static reuse ($\ge 8$ uses, defeating $O(U \cdot |C|)$).
/// - Routed apps are admitted too: route components themselves stay expanded while repeated
///   closed-interface children used across screens stay unexpanded.
pub(crate) fn select_unexpanded(file: &File, types: &Types) -> BTreeSet<String> {
    if file.components.len() <= 1 || !file.collections().is_empty() {
        return BTreeSet::new();
    }
    if let Some(vn) = file.names.vnext() {
        if !vn.chrome.is_empty()
            || !vn.refinements.is_empty()
            || !vn.asserts.is_empty()
            || !vn.assert_scenarios.is_empty()
            || !vn.previews.is_empty()
            || !vn.holes.is_empty()
        {
            return BTreeSet::new();
        }
    }
    let has_anchored = file.components.iter().any(|c| {
        Node::walk(&c.view).any(|n| {
            matches!(n, Node::Element { attrs, .. } if attrs.iter().any(|a| a.name == "contextTarget"))
        })
    });
    if has_anchored {
        return BTreeSet::new();
    }
    // Keep `select_unexpanded` strictly below the Format-6 DAG nesting limit (16) and allow
    // single-use closed wrappers inside multi-yield `slot` DAGs (e.g. Curve D depth-16) so
    // `expand_checked_selective` never blows up exponentially in `contract_types`.
    let (counts, has_multi_slot) = reachable_stats(file, types);
    let max_uses = counts.values().copied().max().unwrap_or(0);
    if !has_multi_slot && max_uses < 8 {
        return BTreeSet::new();
    }

    let mut closed = BTreeSet::new();
    for (ci, c) in file.components.iter().enumerate().skip(1) {
        if types.shapes.route_components.contains(&c.name) {
            continue;
        }
        let use_count = counts.get(c.name.as_str()).copied().unwrap_or(0);
        if use_count < 2 && !(has_multi_slot && use_count >= 1) {
            continue;
        }
        let Some(ct) = types.components.get(ci) else {
            continue;
        };
        if is_closed_candidate(file, c, ct) {
            closed.insert(c.name.clone());
        }
    }
    if closed.is_empty() {
        return closed;
    }

    // Drop any component whose call sites are not in a plain container context or miss props,
    // and ensure every nested `Node::Use` inside a kept component targets another kept component.
    // Also detect slot-wrapper nesting depth: a multi-yield `slot` chain whose root is `W0`
    // nesting `W1` ... `W15` keeps `W0..W15` unexpanded even though each wrapper is referenced
    // once in the caller's slot fill (because each wrapper yields `children` twice, giving 2^D
    // virtual leaves under full expansion).
    let tainted = all_sites_plain_and_complete(file, &closed);
    for name in tainted {
        closed.remove(&name);
    }

    // Prune to a valid acyclic DAG of depth <= 16 where every nested `Node::Use` inside a
    // closed component targets another closed component.
    prune_closed_dag(file, &mut closed);
    closed
}

fn prune_closed_dag(file: &File, keep: &mut BTreeSet<String>) {
    let by_name: BTreeMap<&str, &Component> = file
        .components
        .iter()
        .skip(1)
        .map(|c| (c.name.as_str(), c))
        .collect();
    loop {
        let mut drop_list = Vec::new();
        for name in keep.iter() {
            let Some(&c) = by_name.get(name.as_str()) else {
                drop_list.push(name.clone());
                continue;
            };
            if direct_use_targets(c)
                .into_iter()
                .any(|target| !keep.contains(target))
            {
                drop_list.push(name.clone());
            }
        }
        if drop_list.is_empty() {
            break;
        }
        for name in drop_list {
            keep.remove(&name);
        }
    }
    // Enforce acyclic DAG depth <= 16 (matching Format-6 `FRAMES_FORMAT_DIGEST` validator).
    let names: Vec<String> = keep.iter().cloned().collect();
    let mut color: BTreeMap<&str, u8> = BTreeMap::new();
    let mut depth: BTreeMap<&str, usize> = BTreeMap::new();
    let mut bad = BTreeSet::new();
    fn visit<'a>(
        u: &'a str,
        by_name: &BTreeMap<&'a str, &'a Component>,
        keep: &BTreeSet<String>,
        color: &mut BTreeMap<&'a str, u8>,
        depth: &mut BTreeMap<&'a str, usize>,
        bad: &mut BTreeSet<String>,
    ) -> Option<usize> {
        match color.get(u).copied().unwrap_or(0) {
            1 => {
                bad.insert(u.to_owned());
                return None;
            }
            2 => return depth.get(u).copied(),
            _ => {}
        }
        color.insert(u, 1);
        let mut best = 1usize;
        if let Some(&c) = by_name.get(u) {
            for v in direct_use_targets(c) {
                if !keep.contains(v) {
                    continue;
                }
                match visit(v, by_name, keep, color, depth, bad) {
                    Some(d) if d + 1 <= 16 => best = best.max(d + 1),
                    _ => {
                        bad.insert(u.to_owned());
                        color.insert(u, 2);
                        return None;
                    }
                }
            }
        }
        color.insert(u, 2);
        depth.insert(u, best);
        Some(best)
    }
    for name in &names {
        let _ = visit(
            name.as_str(),
            &by_name,
            keep,
            &mut color,
            &mut depth,
            &mut bad,
        );
    }
    if !bad.is_empty() {
        for name in bad {
            keep.remove(&name);
        }
        prune_closed_dag(file, keep);
    }
}
