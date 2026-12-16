//! IEEE-754 / NaN-sound interval & sequence-length refinement checker (`LLP 1223.002` D3).
//!
//! Enforces `where lo..hi` and `where !isEmpty` across `shape` fields, `prop`s,
//! `state`s, `fn` parameters/returns, and `action` parameters with three-valued
//! verdicts (`Proved` / `Refuted` / `Unproved`), NaN-safe 1-level guard narrowing,
//! and transitive refusal on untrusted external ingress (`source`, `resource`,
//! `mutation`, `collection`).

mod domain;
mod eval;

use crate::{infer, Scope, Sink, Ty, TypeError, Types};
use contract_syntax::ast::vnext::{RefinementKind, RefinementTarget, ScalarRefinement};
use contract_syntax::{Component, Expr, File, Node, Span, Stmt, TemplatePart};
use domain::{describe_kind, FactEnv, Interval, SeqFact, VarFact};
use eval::{scope_with, strip_typed};
use std::collections::{BTreeMap, BTreeSet};

/// Entrypoint called from `vnext::check_file` when `vn.refinements` is non-empty.
pub(crate) fn check(
    file: &File,
    types: &Types,
    expanded: &contract_syntax::Expanded,
    refinements: &[ScalarRefinement],
    sink: &mut Sink,
) {
    let mut valid_targets: BTreeMap<RefinementTarget, &ScalarRefinement> = BTreeMap::new();

    // 1. Validate base types for every declared refinement (`type-refinement-type`).
    for r in refinements {
        if let Some(ty) = target_ty(file, types, &r.target) {
            if !kind_matches_ty(&r.kind, &ty) {
                sink.push(TypeError::new(
                    "type-refinement-type",
                    format!(
                        "`{}` has type `{ty}`, which does not admit `where {}`",
                        r.target.describe(),
                        describe_kind(&r.kind)
                    ),
                    r.span,
                ));
                continue;
            }
        }
        valid_targets.insert(r.target.clone(), r);
    }

    if valid_targets.is_empty() {
        return;
    }

    // 2. Refuse refined fields transitively reachable in untrusted external ingress
    // (`source`, `resource`, `mutation`, `collection` — `type-refinement-untrusted-ingress`).
    check_untrusted_ingress(file, types, &valid_targets, sink);

    let mut checker = Checker {
        file,
        types,
        by_target: valid_targets,
        states: FactEnv::new(),
        fn_summaries: BTreeMap::new(),
        sink,
    };

    // 3. Check top-level `fn` bodies & compute acyclic `fn` summaries.
    checker.check_fns();

    // 4. Check top-level `assert` expressions.
    if let Some(vn) = file.names.vnext() {
        let empty = FactEnv::new();
        let scope = Scope::default();
        for a in &vn.asserts {
            checker.check_expr(&a.lhs, &empty, &scope, None);
            if let Some(rhs) = &a.rhs {
                checker.check_expr(rhs, &empty, &scope, None);
            }
        }
        for sc in &vn.assert_scenarios {
            for arg in &sc.args {
                checker.check_expr(&arg.value, &empty, &scope, None);
                let key = RefinementTarget::Prop {
                    component: sc.component.clone(),
                    prop: arg.name.clone(),
                };
                if let Some(r) = checker.by_target.get(&key).copied() {
                    checker.verify_expr(&arg.value, r, &empty, &scope);
                }
            }
            if let Some(comp) = file.components.iter().find(|c| c.name == sc.component) {
                for step in &sc.steps {
                    if let contract_syntax::ast::vnext::AssertStep::Do { action, args, .. } = step {
                        for arg in args {
                            checker.check_expr(arg, &empty, &scope, None);
                        }
                        checker.check_action_call_args(action, args, &empty, &scope, comp);
                    }
                }
            }
        }
        // Check prop defaults against `RefinementTarget::Prop`.
        for ((comp, prop), def_expr) in &vn.prop_defaults {
            let key = RefinementTarget::Prop {
                component: comp.clone(),
                prop: prop.clone(),
            };
            checker.check_expr(def_expr, &empty, &scope, None);
            if let Some(r) = checker.by_target.get(&key).copied() {
                checker.verify_expr(def_expr, r, &empty, &scope);
            }
        }
    }

    // 5. Check every component's states, derives, actions, and views.
    for (ci, c) in file.components.iter().enumerate() {
        let scope = if ci == 0 {
            types.component_scope(&expanded.root, &types.components[0])
        } else {
            types.component_scope(c, &types.components[ci])
        };
        checker.check_component(ci, c, &scope);
    }
}

fn kind_matches_ty(kind: &RefinementKind, ty: &Ty) -> bool {
    match kind {
        RefinementKind::Range { .. } => matches!(ty, Ty::Number),
        RefinementKind::NonEmpty => {
            matches!(ty, Ty::String | Ty::List(_) | Ty::BoundedList(_, _))
        }
    }
}

fn target_ty(file: &File, types: &Types, target: &RefinementTarget) -> Option<Ty> {
    match target {
        RefinementTarget::ShapeField { shape, field } => types
            .shapes
            .map
            .get(shape)
            .and_then(|fs| fs.iter().find(|(n, _)| n == field))
            .map(|(_, ty)| ty.clone()),
        RefinementTarget::Prop { component, prop } => {
            let ci = file.components.iter().position(|c| c.name == *component)?;
            let pi = file.components[ci]
                .props
                .iter()
                .position(|p| p.name == *prop)?;
            types.components.get(ci)?.props.get(pi).cloned()
        }
        RefinementTarget::State { component, state } => {
            let ci = file.components.iter().position(|c| c.name == *component)?;
            let si = file.components[ci]
                .states
                .iter()
                .position(|s| s.name == *state)?;
            types.components.get(ci)?.slots.get(si).cloned()
        }
        RefinementTarget::FnParam { func, param } => {
            let f = file.fns.iter().find(|f| f.name == *func)?;
            let pi = f.params.iter().position(|p| p.name == *param)?;
            types.shapes.fns.get(func)?.0.get(pi).cloned()
        }
        RefinementTarget::FnRet { func } => types.shapes.fns.get(func).map(|(_, r)| r.clone()),
        RefinementTarget::ActionParam {
            component,
            action,
            param,
        } => {
            let ci = file.components.iter().position(|c| c.name == *component)?;
            let ai = file.components[ci]
                .actions
                .iter()
                .position(|a| a.name == *action)?;
            let pi = file.components[ci].actions[ai]
                .params
                .iter()
                .position(|p| p.name == *param)?;
            types.components.get(ci)?.actions.get(ai)?.get(pi).cloned()
        }
        RefinementTarget::Data { name } => {
            types.shapes.static_data.get(name).map(|(ty, _)| ty.clone())
        }
    }
}

fn check_untrusted_ingress(
    file: &File,
    types: &Types,
    by_target: &BTreeMap<RefinementTarget, &ScalarRefinement>,
    sink: &mut Sink,
) {
    let mut refined_shapes: BTreeMap<&str, Vec<&ScalarRefinement>> = BTreeMap::new();
    for (target, r) in by_target {
        if let RefinementTarget::ShapeField { shape, .. } = target {
            refined_shapes.entry(shape.as_str()).or_default().push(r);
        }
    }
    if refined_shapes.is_empty() {
        return;
    }

    let mut check_root = |label: String, ty: &Ty, span: Span| {
        let mut visited = BTreeSet::new();
        let mut reported = BTreeSet::new();
        walk_ingress_ty(
            ty,
            types,
            &refined_shapes,
            &mut visited,
            &mut reported,
            &label,
            span,
            sink,
        );
    };

    for src in &file.sources {
        if let Ok(ty) = types.shapes.resolve(&src.shape) {
            check_root(format!("source `{}`", src.name), &ty, src.span);
        }
    }
    for col in file.collections() {
        let ty = Ty::Record(col.shape.clone());
        check_root(format!("collection `{}`", col.name), &ty, col.span);
    }
    for c in &file.components {
        for r in &c.resources {
            if let Ok(ty) = types.shapes.resolve(&r.shape) {
                check_root(format!("resource `{}.{}`", c.name, r.name), &ty, r.span);
            }
        }
        for m in &c.mutations {
            if let Ok(ty) = types.shapes.resolve(&m.shape) {
                check_root(format!("mutation `{}.{}`", c.name, m.name), &ty, m.span);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_ingress_ty(
    ty: &Ty,
    types: &Types,
    refined_shapes: &BTreeMap<&str, Vec<&ScalarRefinement>>,
    visited: &mut BTreeSet<String>,
    reported: &mut BTreeSet<String>,
    label: &str,
    span: Span,
    sink: &mut Sink,
) {
    match ty {
        Ty::Record(name) => {
            if !visited.insert(format!("shape:{name}")) {
                return;
            }
            if let Some(refs) = refined_shapes.get(name.as_str()) {
                for r in refs {
                    let desc = r.target.describe();
                    if reported.insert(desc.clone()) {
                        sink.push(TypeError::new("type-refinement-untrusted-ingress", format!(
                                "{label} decodes `{desc}` (`where {}`) from untrusted external data, which is not validated against `where` refinements: decode into an unrefined wire shape and validate or clamp at the boundary",
                                describe_kind(&r.kind)
                            ), span));
                    }
                }
            }
            if let Some(fields) = types.shapes.map.get(name) {
                for (_, fty) in fields {
                    walk_ingress_ty(
                        fty,
                        types,
                        refined_shapes,
                        visited,
                        reported,
                        label,
                        span,
                        sink,
                    );
                }
            }
        }
        Ty::Option(inner) | Ty::List(inner) | Ty::BoundedList(inner, _) => {
            walk_ingress_ty(
                inner,
                types,
                refined_shapes,
                visited,
                reported,
                label,
                span,
                sink,
            );
        }
        Ty::TaggedEnum(name) => {
            if !visited.insert(format!("enum:{name}")) {
                return;
            }
            if let Some(variants) = types.shapes.tagged_enums.get(name) {
                for (_, fields) in variants {
                    for (_, fty) in fields {
                        walk_ingress_ty(
                            fty,
                            types,
                            refined_shapes,
                            visited,
                            reported,
                            label,
                            span,
                            sink,
                        );
                    }
                }
            }
        }
        _ => {}
    }
}

struct Checker<'a, 'b> {
    file: &'a File,
    types: &'a Types,
    by_target: BTreeMap<RefinementTarget, &'a ScalarRefinement>,
    fn_summaries: BTreeMap<String, VarFact>,
    /// Declared state invariants. Branches copy only overrides and locals.
    states: FactEnv,
    sink: &'b mut Sink,
}

impl<'a> Checker<'a, '_> {
    fn check_fns(&mut self) {
        // Compute summaries to fixed point (bounded by `fns.len()`, max 64) so arbitrary-depth
        // acyclic helper chains resolve in topological order regardless of declaration order.
        let max_passes = self.file.fns.len().clamp(1, 64);
        for _ in 0..max_passes {
            let mut changed = false;
            for f in &self.file.fns {
                let (env, scope) = self.fn_param_env(f);
                let summary = self
                    .by_target
                    .get(&RefinementTarget::FnRet {
                        func: f.name.clone(),
                    })
                    .map(|r| VarFact::from_kind(&r.kind))
                    .unwrap_or_else(|| self.eval_fact(&f.body, &env, &scope));
                if self.fn_summaries.get(&f.name) != Some(&summary) {
                    self.fn_summaries.insert(f.name.clone(), summary);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        // Check every `fn` body and return refinement once summaries have converged.
        for f in &self.file.fns {
            let (env, scope) = self.fn_param_env(f);
            self.check_expr(&f.body, &env, &scope, None);
            let ret_target = RefinementTarget::FnRet {
                func: f.name.clone(),
            };
            if let Some(r) = self.by_target.get(&ret_target).copied() {
                self.verify_expr(&f.body, r, &env, &scope);
            }
        }
    }

    fn fn_param_env(&self, f: &contract_syntax::FnDecl) -> (FactEnv, Scope) {
        let mut env = FactEnv::new();
        let mut scope = Scope::default();
        let param_tys = self
            .types
            .shapes
            .fns
            .get(&f.name)
            .map(|(ps, _)| ps.as_slice())
            .unwrap_or(&[]);
        for (i, p) in f.params.iter().enumerate() {
            let ty = param_tys.get(i).cloned().unwrap_or(Ty::Unit);
            let target = RefinementTarget::FnParam {
                func: f.name.clone(),
                param: p.name.clone(),
            };
            let fact = self
                .by_target
                .get(&target)
                .map(|r| VarFact::from_kind(&r.kind))
                .unwrap_or_else(|| VarFact::from_ty(&ty));
            env.insert(p.name.clone(), fact);
            scope = scope_with(&scope, &p.name, ty);
        }
        (env, scope)
    }

    fn check_component(&mut self, ci: usize, c: &Component, scope: &Scope) {
        let ct = &self.types.components[ci];
        let mut env = FactEnv::new();

        // Seed props and injects.
        for (i, p) in c.props.iter().enumerate() {
            let ty = ct.props.get(i).cloned().unwrap_or(Ty::Unit);
            let target = RefinementTarget::Prop {
                component: c.name.clone(),
                prop: p.name.clone(),
            };
            let fact = self
                .by_target
                .get(&target)
                .map(|r| VarFact::from_kind(&r.kind))
                .unwrap_or_else(|| VarFact::from_ty(&ty));
            env.insert(p.name.clone(), fact);
        }
        for (j, p) in c.injects.iter().enumerate() {
            let ty = ct.props.get(c.props.len() + j).cloned().unwrap_or(Ty::Unit);
            env.insert(p.name.clone(), VarFact::from_ty(&ty));
        }

        // Check state initializers (using props + previously declared states) and seed states.
        for (i, st) in c.states.iter().enumerate() {
            self.check_expr(&st.expr, &env, scope, Some(c));
            let target = RefinementTarget::State {
                component: c.name.clone(),
                state: st.name.clone(),
            };
            let base = if let Some(r) = self.by_target.get(&target).copied() {
                self.verify_expr(&st.expr, r, &env, scope);
                VarFact::from_kind(&r.kind)
            } else {
                VarFact::from_ty(ct.slots.get(i).unwrap_or(&Ty::Unit))
            };
            env.remove(&st.name);
            self.states.insert(st.name.clone(), base);
        }

        // Seed derives to fixed point (bounded by `derives.len()`, max 64) so arbitrary-depth
        // out-of-order topological derive chains converge before checking derive bodies.
        let max_derive_passes = c.derives.len().clamp(1, 64);
        for _ in 0..max_derive_passes {
            let mut changed = false;
            for d in &c.derives {
                let fact = self.eval_fact(&d.expr, &env, scope);
                if env.get(&d.name) != Some(&fact) {
                    env.insert(d.name.clone(), fact);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for d in &c.derives {
            self.check_expr(&d.expr, &env, scope, Some(c));
        }

        // Check actions with action parameter refinement seeds.
        // Note: `Action.requires` is erased from the shipped Plan (`0 B`) and checked only in
        // build-time `assert` scenarios, so we validate `req.expr` without trusting it to narrow
        // `aenv` — refinement proofs inside an action must come from call-site-checked `where`
        // parameter types or runtime `if` guards (`LLP 1223.002` D3).
        for (ai, a) in c.actions.iter().enumerate() {
            let mut aenv = env.clone();
            let mut ascope = scope.clone();
            let param_tys = ct.actions.get(ai).map(Vec::as_slice).unwrap_or(&[]);
            let mut locals = BTreeSet::new();
            for (pi, p) in a.params.iter().enumerate() {
                let ty = param_tys.get(pi).cloned().unwrap_or(Ty::Unit);
                let target = RefinementTarget::ActionParam {
                    component: c.name.clone(),
                    action: a.name.clone(),
                    param: p.name.clone(),
                };
                let fact = self
                    .by_target
                    .get(&target)
                    .map(|r| VarFact::from_kind(&r.kind))
                    .unwrap_or_else(|| VarFact::from_ty(&ty));
                aenv.insert(p.name.clone(), fact);
                locals.insert(p.name.clone());
                ascope = scope_with(&ascope, &p.name, ty);
            }
            for req in &a.requires {
                self.check_expr(&req.expr, &aenv, &ascope, Some(c));
            }
            self.check_stmts(&a.body, &mut aenv, &ascope, c, &locals);
        }

        // Check view tree.
        self.check_nodes(&c.view, &env, scope, c);
        self.states.clear();
    }

    /// Reset unshadowed component states back to their declared base invariants (and unshadowed
    /// derives to `top`) whenever a called helper action may have mutated component state.
    fn reset_component_state_facts(
        &self,
        env: &mut FactEnv,
        c: &Component,
        locals: &BTreeSet<String>,
    ) {
        for (name, value) in env.iter_mut() {
            if let Some(base) = self.states.get(name).filter(|_| !locals.contains(name)) {
                *value = *base;
            }
        }
        for d in &c.derives {
            if !locals.contains(&d.name) {
                env.insert(d.name.clone(), VarFact::default());
            }
        }
    }

    fn fact(&self, env: &FactEnv, name: &str) -> Option<VarFact> {
        env.get(name).or_else(|| self.states.get(name)).copied()
    }

    /// Join visible names touched in a branch. Untouched states keep their invariant.
    fn join_envs_into(&self, dst: &mut FactEnv, branches: &[&FactEnv]) {
        let keys: BTreeSet<_> = branches.iter().flat_map(|env| env.keys()).collect();
        for name in keys {
            if self.fact(dst, name).is_some() {
                let facts = branches
                    .iter()
                    .map(|env| self.fact(env, name).unwrap_or_default());
                dst.insert(name.clone(), facts.reduce(VarFact::join).unwrap());
            }
        }
    }

    fn check_stmts(
        &mut self,
        stmts: &[Stmt],
        env: &mut FactEnv,
        scope: &Scope,
        c: &Component,
        outer_locals: &BTreeSet<String>,
    ) {
        let mut scope = scope.clone();
        let mut locals = outer_locals.clone();
        for s in stmts {
            match s {
                Stmt::Assign { target, expr, .. } => {
                    self.check_expr(expr, env, &scope, Some(c));
                    let key = RefinementTarget::State {
                        component: c.name.clone(),
                        state: target.clone(),
                    };
                    if let Some(r) = self.by_target.get(&key).copied() {
                        self.verify_expr(expr, r, env, &scope);
                    }
                    // Flow-sensitive update: replace any pre-assignment narrowed fact on `target`
                    // with the RHS's sound post-assignment fact, and invalidate unshadowed derives
                    // that may depend on `target`.
                    let rhs_fact = self.eval_fact(expr, env, &scope);
                    env.insert(target.clone(), rhs_fact);
                    for d in &c.derives {
                        if !locals.contains(&d.name) {
                            env.insert(d.name.clone(), VarFact::default());
                        }
                    }
                }
                Stmt::Let { name, expr, .. } => {
                    self.check_expr(expr, env, &scope, Some(c));
                    let fact = self.eval_fact(expr, env, &scope);
                    env.insert(name.clone(), fact);
                    locals.insert(name.clone());
                    if let Ok(ty) = infer(expr, &scope, &self.types.shapes) {
                        scope = scope_with(&scope, name, ty);
                    }
                }
                Stmt::Call {
                    action, args, body, ..
                } => {
                    for arg in args {
                        self.check_expr(arg, env, &scope, Some(c));
                    }
                    self.check_action_call_args(action, args, env, &scope, c);
                    if !body.is_empty() {
                        self.check_stmts(body, env, &scope, c, &locals);
                    }
                    // Conservatively drop branch-narrowed state facts across helper calls.
                    self.reset_component_state_facts(env, c, &locals);
                }
                Stmt::Command { name, args, .. } => {
                    for arg in args {
                        self.check_expr(arg, env, &scope, Some(c));
                    }
                    self.check_action_call_args(name, args, env, &scope, c);
                    if c.actions.iter().any(|a| a.name == *name) {
                        self.reset_component_state_facts(env, c, &locals);
                    }
                }
                Stmt::Send { args, .. } => {
                    for arg in args {
                        self.check_expr(arg, env, &scope, Some(c));
                    }
                }
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    self.check_expr(cond, env, &scope, Some(c));
                    let mut then_env = self.narrow_true(cond, env, &scope);
                    self.check_stmts(then, &mut then_env, &scope, c, &locals);
                    let mut else_env = self.narrow_false(cond, env, &scope);
                    if !otherwise.is_empty() {
                        self.check_stmts(otherwise, &mut else_env, &scope, c, &locals);
                    }
                    self.join_envs_into(env, &[&then_env, &else_env]);
                }
                Stmt::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    self.check_expr(subject, env, &scope, Some(c));
                    let mut some_env = env.clone();
                    let mut some_scope = scope.clone();
                    let mut some_locals = locals.clone();
                    some_locals.insert(some.0.clone());
                    if let Ok(Ty::Option(inner)) = infer(subject, &scope, &self.types.shapes) {
                        some_env.insert(some.0.clone(), VarFact::from_ty(&inner));
                        some_scope = scope_with(&some_scope, &some.0, *inner);
                    } else {
                        some_env.insert(some.0.clone(), VarFact::default());
                    }
                    self.check_stmts(&some.1, &mut some_env, &some_scope, c, &some_locals);
                    let mut none_env = env.clone();
                    if !none.is_empty() {
                        self.check_stmts(none, &mut none_env, &scope, c, &locals);
                    }
                    self.join_envs_into(env, &[&some_env, &none_env]);
                }
                Stmt::MatchArms { subject, arms, .. } => {
                    self.check_expr(subject, env, &scope, Some(c));
                    let mut post_arms: Vec<FactEnv> = Vec::with_capacity(arms.len());
                    for arm in arms {
                        let mut arm_env = env.clone();
                        let mut arm_scope = scope.clone();
                        let mut arm_locals = locals.clone();
                        for b in arm.pattern.bindings() {
                            if b != "_" {
                                arm_env.insert(b.clone(), VarFact::default());
                                arm_scope = scope_with(&arm_scope, b, Ty::Unknown);
                                arm_locals.insert(b.clone());
                            }
                        }
                        self.check_stmts(&arm.body, &mut arm_env, &arm_scope, c, &arm_locals);
                        post_arms.push(arm_env);
                    }
                    if !post_arms.is_empty() {
                        let refs: Vec<&FactEnv> = post_arms.iter().collect();
                        self.join_envs_into(env, &refs);
                    }
                }
                Stmt::Refresh { .. } | Stmt::More { .. } | Stmt::Retry { .. } => {}
            }
        }
    }

    fn check_nodes(&mut self, nodes: &[Node], env: &FactEnv, scope: &Scope, c: &Component) {
        for n in nodes {
            match n {
                Node::Use {
                    name,
                    args,
                    children,
                    ..
                } => {
                    for a in args {
                        self.check_expr(&a.value, env, scope, Some(c));
                        let key = RefinementTarget::Prop {
                            component: name.clone(),
                            prop: a.name.clone(),
                        };
                        if let Some(r) = self.by_target.get(&key).copied() {
                            self.verify_expr(&a.value, r, env, scope);
                        }
                    }
                    self.check_nodes(children, env, scope, c);
                }
                Node::Element {
                    positional,
                    attrs,
                    children,
                    ..
                } => {
                    for p in positional {
                        self.check_expr(p, env, scope, Some(c));
                    }
                    for a in attrs {
                        self.check_expr(&a.value, env, scope, Some(c));
                    }
                    self.check_nodes(children, env, scope, c);
                }
                Node::When {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    self.check_expr(cond, env, scope, Some(c));
                    let then_env = self.narrow_true(cond, env, scope);
                    self.check_nodes(then, &then_env, scope, c);
                    if !otherwise.is_empty() {
                        let else_env = self.narrow_false(cond, env, scope);
                        self.check_nodes(otherwise, &else_env, scope, c);
                    }
                }
                Node::Let {
                    name, value, body, ..
                } => {
                    self.check_expr(value, env, scope, Some(c));
                    let mut inner = env.clone();
                    let fact = self.eval_fact(value, env, scope);
                    inner.insert(name.clone(), fact);
                    let inner_scope = infer(value, scope, &self.types.shapes)
                        .map(|t| scope_with(scope, name, t))
                        .unwrap_or_else(|_| scope.clone());
                    self.check_nodes(body, &inner, &inner_scope, c);
                }
                Node::Each {
                    list,
                    key,
                    var,
                    index,
                    body,
                    ..
                } => {
                    self.check_expr(list, env, scope, Some(c));
                    self.check_expr(key, env, scope, Some(c));
                    let mut inner = env.clone();
                    let mut inner_scope = scope.clone();
                    if let Ok(Ty::List(elem) | Ty::BoundedList(elem, _)) =
                        infer(list, scope, &self.types.shapes)
                    {
                        inner.insert(var.clone(), VarFact::from_ty(&elem));
                        inner_scope = scope_with(&inner_scope, var, *elem);
                    }
                    if let Some(idx) = index {
                        inner.insert(
                            idx.clone(),
                            VarFact {
                                num: Interval::from_range(0.0, f64::MAX),
                                seq: SeqFact::Unknown,
                            },
                        );
                        inner_scope = scope_with(&inner_scope, idx, Ty::Number);
                    }
                    self.check_nodes(body, &inner, &inner_scope, c);
                }
                Node::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    self.check_expr(subject, env, scope, Some(c));
                    let mut inner = env.clone();
                    let mut inner_scope = scope.clone();
                    if let Ok(Ty::Option(t)) = infer(subject, scope, &self.types.shapes) {
                        inner.insert(some.0.clone(), VarFact::from_ty(&t));
                        inner_scope = scope_with(&inner_scope, &some.0, *t);
                    }
                    self.check_nodes(&some.1, &inner, &inner_scope, c);
                    self.check_nodes(none, env, scope, c);
                }
                Node::MatchArms { subject, arms, .. } => {
                    self.check_expr(subject, env, scope, Some(c));
                    for arm in arms {
                        let mut arm_env = env.clone();
                        let mut arm_scope = scope.clone();
                        for b in arm.pattern.bindings() {
                            if b != "_" {
                                arm_env.insert(b.clone(), VarFact::default());
                                arm_scope = scope_with(&arm_scope, b, Ty::Unknown);
                            }
                        }
                        self.check_nodes(&arm.body, &arm_env, &arm_scope, c);
                    }
                }
                Node::WithStyle { attrs, body, .. } | Node::Section { attrs, body, .. } => {
                    for a in attrs {
                        self.check_expr(&a.value, env, scope, Some(c));
                    }
                    self.check_nodes(body, env, scope, c);
                }
                Node::Children { .. } | Node::Empty(_) | Node::Slot { .. } | Node::Hole(_) => {}
            }
        }
    }

    fn check_expr(&mut self, expr: &Expr, env: &FactEnv, scope: &Scope, comp: Option<&Component>) {
        match expr {
            Expr::Typed(inner, _, _)
            | Expr::ParseId { expr: inner, .. }
            | Expr::Some(inner, _)
            | Expr::Unary(_, inner, _)
            | Expr::Member(inner, _, _)
            | Expr::NamedArg(_, inner, _)
            | Expr::OutcomeIs { subject: inner, .. } => {
                self.check_expr(inner, env, scope, comp);
            }
            Expr::Binary(_, a, b, _) => {
                self.check_expr(a, env, scope, comp);
                self.check_expr(b, env, scope, comp);
            }
            Expr::List(items, _) | Expr::EnumVariant { args: items, .. } => {
                for it in items {
                    self.check_expr(it, env, scope, comp);
                }
            }
            Expr::Template(parts, _) => {
                for p in parts {
                    if let TemplatePart::Expr(e) = p {
                        self.check_expr(e, env, scope, comp);
                    }
                }
            }
            Expr::Ternary(cond, then, els, _) => {
                self.check_expr(cond, env, scope, comp);
                let then_env = self.narrow_true(cond, env, scope);
                self.check_expr(then, &then_env, scope, comp);
                let else_env = self.narrow_false(cond, env, scope);
                self.check_expr(els, &else_env, scope, comp);
            }
            Expr::Let {
                name, value, body, ..
            } => {
                self.check_expr(value, env, scope, comp);
                let mut inner = env.clone();
                inner.insert(name.clone(), self.eval_fact(value, env, scope));
                let inner_scope = infer(value, scope, &self.types.shapes)
                    .map(|t| scope_with(scope, name, t))
                    .unwrap_or_else(|_| scope.clone());
                self.check_expr(body, &inner, &inner_scope, comp);
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                self.check_expr(subject, env, scope, comp);
                let mut inner = env.clone();
                let mut inner_scope = scope.clone();
                if let Ok(Ty::Option(t)) = infer(subject, scope, &self.types.shapes) {
                    inner.insert(var.clone(), VarFact::from_ty(&t));
                    inner_scope = scope_with(&inner_scope, var, *t);
                }
                self.check_expr(some, &inner, &inner_scope, comp);
                self.check_expr(none, env, scope, comp);
            }
            Expr::EnumMatch { subject, arms, .. } => {
                self.check_expr(subject, env, scope, comp);
                for arm in arms {
                    let mut arm_env = env.clone();
                    let mut arm_scope = scope.clone();
                    for b in arm.pattern.bindings() {
                        if b != "_" {
                            arm_env.insert(b.clone(), VarFact::default());
                            arm_scope = scope_with(&arm_scope, b, Ty::Unknown);
                        }
                    }
                    self.check_expr(&arm.body, &arm_env, &arm_scope, comp);
                }
            }
            Expr::Arrow { params, body, .. } => {
                let mut arrow_env = env.clone();
                let mut arrow_scope = scope.clone();
                for p in params {
                    arrow_env.insert(p.clone(), VarFact::default());
                    arrow_scope = scope_with(&arrow_scope, p, Ty::Unknown);
                }
                self.check_expr(body, &arrow_env, &arrow_scope, comp);
            }
            Expr::Call(name, args, _) => {
                for a in args {
                    self.check_expr(a, env, scope, comp);
                }
                // 1. Shape constructor (positional or named).
                if let Some(fields) = self.types.shapes.map.get(name) {
                    let has_named = args.iter().any(|a| matches!(a, Expr::NamedArg(..)));
                    if has_named {
                        for a in args {
                            if let Expr::NamedArg(fname, val, _) = a {
                                let key = RefinementTarget::ShapeField {
                                    shape: name.clone(),
                                    field: fname.clone(),
                                };
                                if let Some(r) = self.by_target.get(&key).copied() {
                                    self.verify_expr(val, r, env, scope);
                                }
                            }
                        }
                    } else {
                        for (val, (fname, _)) in args.iter().zip(fields.iter()) {
                            let key = RefinementTarget::ShapeField {
                                shape: name.clone(),
                                field: fname.clone(),
                            };
                            if let Some(r) = self.by_target.get(&key).copied() {
                                self.verify_expr(val, r, env, scope);
                            }
                        }
                    }
                    return;
                }
                // 2. Top-level `fn` call arguments.
                if let Some(f) = self.file.fns.iter().find(|f| f.name == *name) {
                    for (val, p) in args.iter().zip(&f.params) {
                        let key = RefinementTarget::FnParam {
                            func: name.clone(),
                            param: p.name.clone(),
                        };
                        if let Some(r) = self.by_target.get(&key).copied() {
                            self.verify_expr(val, r, env, scope);
                        }
                    }
                    return;
                }
                // 3. Component action call (e.g. in a handler `press=setAge(x)`).
                if let Some(c) = comp {
                    self.check_action_call_args(name, args, env, scope, c);
                }
            }
            Expr::RecordUpdate { base, fields, span } => {
                self.check_expr(base, env, scope, comp);
                for f in fields {
                    self.check_expr(f, env, scope, comp);
                }
                let shape = self.types.shapes.record_update_shape(*span).or_else(|| {
                    match infer(base, scope, &self.types.shapes) {
                        Ok(Ty::Record(s)) => Some(s),
                        _ => None,
                    }
                });
                let Some(shape) = shape else {
                    // Fail closed if any refined shape field exists and this update's
                    // shape could not be resolved (LLP 1249 D2.3).
                    if self
                        .by_target
                        .keys()
                        .any(|k| matches!(k, RefinementTarget::ShapeField { .. }))
                    {
                        self.sink.push(TypeError::new(
                            "type-refinement-unproved",
                            "cannot resolve record shape for `with { … }` refinement check".into(),
                            *span,
                        ));
                    }
                    return;
                };
                for f in fields {
                    if let Expr::NamedArg(fname, val, _) = f {
                        let key = RefinementTarget::ShapeField {
                            shape: shape.clone(),
                            field: fname.clone(),
                        };
                        if let Some(r) = self.by_target.get(&key).copied() {
                            self.verify_expr(val, r, env, scope);
                        }
                    }
                }
            }
            Expr::Number(..)
            | Expr::Str(..)
            | Expr::Bool(..)
            | Expr::Ident(..)
            | Expr::None(..)
            | Expr::Hole(..) => {}
        }
    }

    fn check_action_call_args(
        &mut self,
        name: &str,
        args: &[Expr],
        env: &FactEnv,
        scope: &Scope,
        c: &Component,
    ) {
        if let Some(act) = c.actions.iter().find(|a| a.name == name) {
            for (val, p) in args.iter().zip(&act.params) {
                let key = RefinementTarget::ActionParam {
                    component: c.name.clone(),
                    action: act.name.clone(),
                    param: p.name.clone(),
                };
                if let Some(r) = self.by_target.get(&key).copied() {
                    self.verify_expr(val, r, env, scope);
                }
            }
        }
    }

    /// Three-valued refinement check (`Proved` / `Refuted` / `Unproved`).
    fn verify_expr(&mut self, expr: &Expr, r: &ScalarRefinement, env: &FactEnv, scope: &Scope) {
        let inner = strip_typed(expr);
        if matches!(inner, Expr::Hole(_)) {
            return;
        }
        let fact = self.eval_fact(inner, env, scope);
        match &r.kind {
            RefinementKind::Range { min, max } => {
                let iv = fact.num;
                if iv.is_finite() && iv.lo >= *min && iv.hi <= *max {
                    return; // Proved!
                }
                if iv.not_nan && (iv.hi < *min || iv.lo > *max) {
                    self.sink.push(TypeError::new(
                        "type-refinement-violated",
                        format!(
                            "`{}` requires `{}`, got `{}`",
                            r.target.describe(),
                            describe_kind(&r.kind),
                            iv.describe()
                        ),
                        inner.span(),
                    ));
                } else {
                    self.sink.push(TypeError::new("type-refinement-unproved", format!(
                            "cannot prove `{}` satisfies `{}` (inferred `{}`): clamp with `max({}, min({}, …))` or guard with `if x >= {} && x <= {}`",
                            r.target.describe(),
                            describe_kind(&r.kind),
                            iv.describe(),
                            exact_num::js(*min),
                            exact_num::js(*max),
                            exact_num::js(*min),
                            exact_num::js(*max),
                        ), inner.span()));
                }
            }
            RefinementKind::NonEmpty => match fact.seq {
                SeqFact::NonEmpty => {} // Proved!
                SeqFact::Empty => {
                    self.sink.push(TypeError::new(
                        "type-refinement-violated",
                        format!(
                            "`{}` requires `!isEmpty`, got empty value",
                            r.target.describe()
                        ),
                        inner.span(),
                    ));
                }
                SeqFact::Unknown => {
                    self.sink.push(TypeError::new("type-refinement-unproved", format!(
                            "cannot prove `{}` is `!isEmpty`: guard with `if !x.isEmpty()` before passing",
                            r.target.describe()
                        ), inner.span()));
                }
            },
        }
    }
}
