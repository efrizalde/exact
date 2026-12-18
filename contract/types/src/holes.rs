//! True bidirectional typed-hole (`?`) inference and candidate ranking (`LLP 1223.003` D1).
//!
//! Propagates [`Expected`] top-down through view nodes, element attributes, component uses,
//! action statements, `fn` bodies, `shape`/`enum`/`action` calls, binary siblings, and
//! higher-order callbacks while tracking exact live [`Scope`] bindings (`for` item/index,
//! `match`/`MatchArms` payloads, `let` locals, and `Ref::Action` / `Ref::Prop` actions).
//!
//! Records holes into `sink.holes: BTreeMap<Span, HoleInfo>` using `entry(span).or_insert(...)`
//! over authored components first so authored child scopes always win over expanded roots and
//! lifted `#N` names never leak. Suppresses `type-cannot-infer` cascades on hole-initialized
//! states/params and emits uncapped `type-hole` diagnostics.

use crate::{infer, payload, Ref, Scope, Sink, Ty, TypeError, Types};
use contract_syntax::ast::vnext::{MatchPattern, OutcomeSubject};
use contract_syntax::{BinOp, Component, Expr, File, Node, Span, Stmt, TemplatePart, UnOp};
use std::collections::{BTreeMap, BTreeSet};

/// Structured metadata reported for a single dev-only `?` typed hole (`LLP 1223.003` D1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoleInfo {
    /// Human-readable syntactic context (e.g. `"view node"`, `"press handler"`, `"state count"`).
    pub context: String,
    /// Expected type or slot kind (`"number"`, `"string"`, `"view node"`, `"action(string)"`, etc.).
    pub expected: String,
    /// Visible in-scope bindings `(name, type)` from innermost to outermost (no `#`/`@` internals).
    pub in_scope: Vec<(String, String)>,
    /// Type-compatible in-scope candidate identifiers ranked for immediate substitution.
    pub candidates: Vec<String>,
}

impl HoleInfo {
    /// Format a canonical diagnostic message that preserves full structured details.
    pub fn format_message(&self) -> String {
        let scope_str = if self.in_scope.is_empty() {
            "(none)".to_string()
        } else {
            self.in_scope
                .iter()
                .map(|(n, t)| format!("{n}: {t}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let cand_str = if self.candidates.is_empty() {
            "(none)".to_string()
        } else {
            self.candidates.join(", ")
        };
        format!(
            "typed hole `?` ({}): expected `{}`; candidates: [{}]; in scope: {}",
            self.context, self.expected, cand_str, scope_str
        )
    }

    /// Reconstruct structured [`HoleInfo`] from a canonical `type-hole` diagnostic message.
    pub fn from_message(msg: &str) -> Option<Self> {
        let rest = msg.strip_prefix("typed hole `?` (")?;
        let (context, rest) = rest.split_once("): expected `")?;
        let (expected, rest) = rest.split_once("`; candidates: [")?;
        let (cands_raw, scope_raw) = rest.split_once("]; in scope: ")?;
        let candidates = if cands_raw == "(none)" || cands_raw.is_empty() {
            Vec::new()
        } else {
            cands_raw.split(", ").map(str::to_string).collect()
        };
        let in_scope = if scope_raw == "(none)" || scope_raw.is_empty() {
            Vec::new()
        } else {
            split_top_level_commas(scope_raw)
                .into_iter()
                .filter_map(|entry| {
                    let (n, t) = entry.split_once(": ")?;
                    Some((n.to_string(), t.to_string()))
                })
                .collect()
        };
        Some(Self {
            context: context.to_string(),
            expected: expected.to_string(),
            in_scope,
            candidates,
        })
    }
}

/// Top-down bidirectional expectation pushed into an expression or view hole.
#[derive(Debug, Clone)]
pub(crate) enum Expected {
    /// Any value expression (unconstrained).
    Any,
    /// Specific closed type `Ty`.
    Ty(Ty),
    /// A view tree node (`Node::Hole`).
    ViewNode,
    /// Style attribute or `style=[...]` expression.
    StyleValue,
    /// Number or string (`+`, `<`, template interpolation, `for ... key=...`).
    NumericOrString,
    /// Any list type (`for x in ?`).
    ListOf,
    /// Any option type (`match ?`).
    OptionOf,
    /// A declared view event allows a handler to ignore trailing arguments.
    ViewEvent(Vec<String>),
    /// Event handler action for `event` (and optional element `control` tag).
    ActionFor {
        event: String,
        control: Option<String>,
    },
}

impl Expected {
    fn describe(&self) -> String {
        match self {
            Self::Any => "any".to_string(),
            Self::Ty(ty) => ty.to_string(),
            Self::ViewNode => "node".to_string(),
            Self::StyleValue => "style value".to_string(),
            Self::NumericOrString => "number | string".to_string(),
            Self::ListOf => "T[]".to_string(),
            Self::OptionOf => "option<T>".to_string(),
            Self::ViewEvent(args) => format!("action({})", args.join(", ")),
            Self::ActionFor { event, control } => {
                let params = payload::handler_parameters(event, control.as_deref());
                if params.is_empty() {
                    "action()".to_string()
                } else {
                    let tys: Vec<&str> = params.iter().map(|(_, ty)| *ty).collect();
                    format!("action({})", tys.join(", "))
                }
            }
        }
    }

    fn concrete_ty(&self) -> Option<&Ty> {
        match self {
            Self::Ty(t) if !matches!(t, Ty::Unknown) => Some(t),
            _ => None,
        }
    }
}

/// Run bidirectional hole inference over every authored declaration in `file`
/// (and `expanded.root` as fallback), deduplicating into `sink.holes` and emitting
/// uncapped `type-hole` diagnostics without `type-cannot-infer` cascades.
pub(crate) fn collect_and_report(
    file: &File,
    types: &Types,
    expanded: &contract_syntax::Expanded,
    holes: &[Span],
    sink: &mut Sink,
) {
    let hole_set: BTreeSet<Span> = holes.iter().copied().collect();
    if hole_set.is_empty() {
        return;
    }

    let mut walker = HoleWalker {
        file,
        types,
        holes: &mut sink.holes,
    };

    // 1. Top-level `fn` bodies.
    for f in &file.fns {
        let mut scope = Scope::default();
        let param_tys = types
            .shapes
            .fns
            .get(&f.name)
            .map(|(ps, _)| ps.as_slice())
            .unwrap_or(&[]);
        for (i, p) in f.params.iter().enumerate() {
            let ty = param_tys
                .get(i)
                .cloned()
                .or_else(|| p.ty.as_ref().and_then(|te| types.shapes.resolve(te).ok()))
                .unwrap_or(Ty::Unknown);
            scope = scope_with(&scope, &p.name, Ref::Param(i as u32), ty);
        }
        let ret_exp = types
            .shapes
            .resolve(&f.ret)
            .map(Expected::Ty)
            .unwrap_or(Expected::Any);
        walker.check_expr(&f.body, &ret_exp, &format!("fn {}", f.name), &scope, None);
    }

    // 2. Prop defaults (`vn.prop_defaults`).
    if let Some(vn) = file.names.vnext() {
        let top = Scope::default();
        for ((comp_name, prop_name), def_expr) in &vn.prop_defaults {
            let exp = file
                .components
                .iter()
                .enumerate()
                .find(|(_, c)| c.name == *comp_name)
                .and_then(|(ci, c)| {
                    let pi = c.props.iter().position(|p| p.name == *prop_name)?;
                    types.components.get(ci)?.props.get(pi).cloned()
                })
                .filter(|t| !matches!(t, Ty::Unknown))
                .map(Expected::Ty)
                .unwrap_or(Expected::Any);
            walker.check_expr(
                def_expr,
                &exp,
                &format!("prop default {comp_name}.{prop_name}"),
                &top,
                None,
            );
        }
        // Top-level `assert` & `assert` scenarios.
        for a in &vn.asserts {
            if let Some(rhs) = &a.rhs {
                walker.check_pair(&a.lhs, rhs, "assert", &top, None);
            } else {
                walker.check_expr(&a.lhs, &Expected::Ty(Ty::Bool), "assert", &top, None);
            }
        }
        for sc in &vn.assert_scenarios {
            for arg in &sc.args {
                let exp = lookup_prop_expected(file, types, &sc.component, &arg.name);
                walker.check_expr(
                    &arg.value,
                    &exp,
                    &format!("assert {}.{}", sc.component, arg.name),
                    &top,
                    None,
                );
            }
        }
        // Top-level `preview` bodies.
        for p in &vn.previews {
            for opt in &p.options {
                walker.check_expr(
                    &opt.value,
                    &Expected::Any,
                    &format!("preview option {}", opt.name),
                    &top,
                    None,
                );
            }
            for prov in &p.provides {
                walker.check_expr(
                    &prov.expr,
                    &Expected::Any,
                    &format!("preview provide {}", prov.name),
                    &top,
                    None,
                );
            }
            walker.check_nodes(&p.body, &top, None);
        }
    }

    // 3. Authored components FIRST (authored scopes win over expanded root via `or_insert`).
    for (ci, c) in file.components.iter().enumerate() {
        let Some(ct) = types.components.get(ci) else {
            continue;
        };
        let scope = types.component_scope(c, ct);
        walker.check_component(c, ct, &scope);
    }

    // 4. Expanded root fallback (for any synthesized/lifted hole not already recorded).
    if let Some(root_ct) = types.components.first() {
        let root_scope = types.component_scope(&expanded.root, root_ct);
        walker.check_component(&expanded.root, root_ct, &root_scope);
    }

    // 5. Fallback for any remaining parsed hole span not reached by the AST walk.
    for &sp in &hole_set {
        walker.holes.entry(sp).or_insert_with(|| HoleInfo {
            context: "expression".to_string(),
            expected: "any".to_string(),
            in_scope: Vec::new(),
            candidates: Vec::new(),
        });
    }

    // 6. Suppress `type-cannot-infer` on states/derives/params whose initializer contains a hole,
    // and suppress cascading secondary errors directly on hole spans.
    let mut suppressed_decl_spans: BTreeSet<Span> = BTreeSet::new();
    for c in &file.components {
        for st in &c.states {
            if expr_has_recorded_hole(&st.expr, sink) {
                suppressed_decl_spans.insert(st.span);
                suppressed_decl_spans.insert(st.expr.span());
            }
        }
        for d in &c.derives {
            if expr_has_recorded_hole(&d.expr, sink) {
                suppressed_decl_spans.insert(d.span);
                suppressed_decl_spans.insert(d.expr.span());
            }
        }
    }
    for st in &expanded.root.states {
        if expr_has_recorded_hole(&st.expr, sink) {
            suppressed_decl_spans.insert(st.span);
            suppressed_decl_spans.insert(st.expr.span());
        }
    }
    for d in &expanded.root.derives {
        if expr_has_recorded_hole(&d.expr, sink) {
            suppressed_decl_spans.insert(d.span);
            suppressed_decl_spans.insert(d.expr.span());
        }
    }

    sink.errors.retain(|e| {
        if e.id == "type-cannot-infer"
            && (suppressed_decl_spans.contains(&e.span) || hole_set.contains(&e.span))
        {
            return false;
        }
        !(hole_set.contains(&e.span)
            && matches!(
                e.id,
                "type-cannot-infer"
                    | "type-condition"
                    | "type-template-part"
                    | "type-operand"
                    | "type-prop"
                    | "type-mismatch"
                    | "type-action-arg"
            ))
    });

    // 7. Emit one uncapped `type-hole` diagnostic per recorded hole in source order.
    let emitted: Vec<(Span, String)> = sink
        .holes
        .iter()
        .map(|(&sp, info)| (sp, info.format_message()))
        .collect();
    for (span, message) in emitted {
        sink.push(TypeError::new("type-hole", message, span));
    }
}

fn expr_has_recorded_hole(expr: &Expr, sink: &Sink) -> bool {
    expr.walk()
        .any(|sub| matches!(sub, Expr::Hole(sp) if sink.holes.contains_key(sp)))
}

struct HoleWalker<'a, 'b> {
    file: &'a File,
    types: &'a Types,
    holes: &'b mut BTreeMap<Span, HoleInfo>,
}

impl<'a> HoleWalker<'a, '_> {
    fn record(&mut self, span: Span, expected: &Expected, context: &str, scope: &Scope) {
        self.holes.entry(span).or_insert_with(|| {
            let (in_scope, candidates) = collect_scope_and_candidates(scope, expected);
            HoleInfo {
                context: context.to_string(),
                expected: expected.describe(),
                in_scope,
                candidates,
            }
        });
    }

    fn check_component(&mut self, c: &Component, ct: &crate::ComponentTypes, scope: &Scope) {
        for (i, st) in c.states.iter().enumerate() {
            let exp = match &st.expr {
                Expr::Typed(_, ty_expr, _) => self
                    .types
                    .shapes
                    .resolve(ty_expr)
                    .map(Expected::Ty)
                    .unwrap_or(Expected::Any),
                _ => ct
                    .slots
                    .get(i)
                    .filter(|t| !matches!(t, Ty::Unknown))
                    .cloned()
                    .map(Expected::Ty)
                    .unwrap_or(Expected::Any),
            };
            let inner = match &st.expr {
                Expr::Typed(e, _, _) => e.as_ref(),
                other => other,
            };
            self.check_expr(inner, &exp, &format!("state {}", st.name), scope, Some(c));
        }

        for (i, d) in c.derives.iter().enumerate() {
            let exp = ct
                .derives
                .get(i)
                .filter(|t| !matches!(t, Ty::Unknown))
                .cloned()
                .map(Expected::Ty)
                .unwrap_or(Expected::Any);
            self.check_expr(&d.expr, &exp, &format!("derive {}", d.name), scope, Some(c));
        }

        for r in &c.resources {
            let src_params = self
                .file
                .sources
                .iter()
                .find(|s| s.name == r.source)
                .map(|s| {
                    s.params
                        .iter()
                        .map(|p| {
                            p.ty.as_ref()
                                .and_then(|te| self.types.shapes.resolve(te).ok())
                                .unwrap_or(Ty::Unknown)
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let request = r.pages.as_ref().map(|pages| {
                let shapes = &self.types.shapes;
                let page = shapes.resolve(&r.shape).unwrap_or(Ty::Unknown);
                let cursor = shapes.page_cursor(pages).unwrap_or(Ty::Unknown);
                let next = scope.page_next(pages, &page, &cursor);
                let request = scope.page_args(pages, &cursor);
                self.check_expr(
                    &pages.next,
                    &Expected::Ty(Ty::Option(Box::new(cursor))),
                    &format!("resource {} next", r.name),
                    &next,
                    Some(c),
                );
                request
            });
            for (idx, arg) in r.args.iter().enumerate() {
                let exp = src_params
                    .get(idx)
                    .filter(|t| !matches!(t, Ty::Unknown))
                    .cloned()
                    .map(Expected::Ty)
                    .unwrap_or(Expected::Any);
                self.check_expr(
                    arg,
                    &exp,
                    &format!("resource {}", r.name),
                    request.as_ref().unwrap_or(scope),
                    Some(c),
                );
            }
            if let Some(gate) = &r.gate {
                self.check_expr(
                    gate,
                    &Expected::Ty(Ty::Bool),
                    &format!("resource {} gate", r.name),
                    scope,
                    Some(c),
                );
            }
        }

        for (ai, a) in c.actions.iter().enumerate() {
            let mut ascope = scope.clone();
            let param_tys = ct.actions.get(ai).map(Vec::as_slice).unwrap_or(&[]);
            for (pi, p) in a.params.iter().enumerate() {
                let ty = param_tys
                    .get(pi)
                    .cloned()
                    .or_else(|| {
                        p.ty.as_ref()
                            .and_then(|te| self.types.shapes.resolve(te).ok())
                    })
                    .unwrap_or(Ty::Unknown);
                ascope = scope_with(&ascope, &p.name, Ref::Param(pi as u32), ty);
            }
            for req in &a.requires {
                self.check_expr(
                    &req.expr,
                    &Expected::Ty(Ty::Bool),
                    &format!("action {} requires", a.name),
                    &ascope,
                    Some(c),
                );
            }
            self.check_stmts(&a.body, &ascope, c);
        }

        self.check_nodes(&c.view, scope, Some(c));
    }

    fn check_stmts(&mut self, stmts: &[Stmt], scope: &Scope, c: &Component) {
        let mut scope = scope.clone();
        for s in stmts {
            match s {
                Stmt::Assign { target, expr, .. } => {
                    let exp = scope
                        .lookup(target)
                        .map(|(_, t)| t.clone())
                        .filter(|t| !matches!(t, Ty::Unknown))
                        .map(Expected::Ty)
                        .unwrap_or(Expected::Any);
                    self.check_expr(expr, &exp, &format!("assign {target}"), &scope, Some(c));
                }
                Stmt::Let { name, expr, .. } => {
                    self.check_expr(
                        expr,
                        &Expected::Any,
                        &format!("let {name}"),
                        &scope,
                        Some(c),
                    );
                    let ty = infer(expr, &scope, &self.types.shapes).unwrap_or(Ty::Unknown);
                    scope = scope_with(&scope, name, Ref::Local(0), ty);
                }
                Stmt::Command { name, args, .. }
                | Stmt::Call {
                    action: name, args, ..
                } => {
                    self.check_action_or_cmd_args(name, args, &scope, Some(c));
                }
                Stmt::Send { source, args, .. } => {
                    let src_params: Vec<Ty> = self
                        .file
                        .sources
                        .iter()
                        .find(|s| s.name == *source)
                        .map(|s| {
                            s.params
                                .iter()
                                .map(|p| {
                                    p.ty.as_ref()
                                        .and_then(|te| self.types.shapes.resolve(te).ok())
                                        .unwrap_or(Ty::Unknown)
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    for (i, arg) in args.iter().enumerate() {
                        let exp = src_params
                            .get(i)
                            .filter(|t| !matches!(t, Ty::Unknown))
                            .cloned()
                            .map(Expected::Ty)
                            .unwrap_or(Expected::Any);
                        self.check_expr(arg, &exp, &format!("send {source}"), &scope, Some(c));
                    }
                }
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    self.check_expr(
                        cond,
                        &Expected::Ty(Ty::Bool),
                        "if condition",
                        &scope,
                        Some(c),
                    );
                    self.check_stmts(then, &scope, c);
                    self.check_stmts(otherwise, &scope, c);
                }
                Stmt::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    self.check_expr(
                        subject,
                        &Expected::OptionOf,
                        "match subject",
                        &scope,
                        Some(c),
                    );
                    let inner_ty = match infer(subject, &scope, &self.types.shapes) {
                        Ok(Ty::Option(t)) => *t,
                        _ => Ty::Unknown,
                    };
                    let some_scope = scope_with(&scope, &some.0, Ref::Bound(0), inner_ty);
                    self.check_stmts(&some.1, &some_scope, c);
                    self.check_stmts(none, &scope, c);
                }
                Stmt::MatchArms {
                    subject,
                    outcome,
                    arms,
                    ..
                } => {
                    self.check_expr(subject, &Expected::Any, "match subject", &scope, Some(c));
                    let subj_ty = infer(subject, &scope, &self.types.shapes).ok();
                    for arm in arms {
                        let arm_scope = self.bind_match_arm_scope(
                            &scope,
                            subj_ty.as_ref(),
                            outcome.as_deref(),
                            &arm.pattern,
                        );
                        self.check_stmts(&arm.body, &arm_scope, c);
                    }
                }
                Stmt::Refresh { .. } | Stmt::More { .. } | Stmt::Retry { .. } => {}
            }
        }
    }

    fn check_nodes(&mut self, nodes: &[Node], scope: &Scope, comp: Option<&Component>) {
        for n in nodes {
            match n {
                Node::Hole(span) => {
                    self.record(*span, &Expected::ViewNode, "view node", scope);
                }
                Node::Element {
                    tag,
                    positional,
                    attrs,
                    children,
                    ..
                } => {
                    for p in positional {
                        self.check_expr(
                            p,
                            &Expected::Ty(Ty::String),
                            &format!("{tag} content"),
                            scope,
                            comp,
                        );
                    }
                    for a in attrs {
                        let exp = self.attr_expected(tag, &a.name);
                        self.check_expr(&a.value, &exp, &format!("{tag}.{}", a.name), scope, comp);
                    }
                    self.check_nodes(children, scope, comp);
                }
                Node::Use {
                    name,
                    args,
                    children,
                    ..
                } => {
                    for a in args {
                        let exp = lookup_prop_expected(self.file, self.types, name, &a.name);
                        self.check_expr(&a.value, &exp, &format!("{name}.{}", a.name), scope, comp);
                    }
                    self.check_nodes(children, scope, comp);
                }
                Node::When {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    self.check_expr(cond, &Expected::Ty(Ty::Bool), "when condition", scope, comp);
                    self.check_nodes(then, scope, comp);
                    self.check_nodes(otherwise, scope, comp);
                }
                Node::Each {
                    list,
                    key,
                    var,
                    index,
                    body,
                    ..
                } => {
                    self.check_expr(list, &Expected::ListOf, "for list", scope, comp);
                    let elem_ty = match infer(list, scope, &self.types.shapes) {
                        Ok(Ty::List(t) | Ty::BoundedList(t, _)) => *t,
                        _ => Ty::Unknown,
                    };
                    let mut inner = scope_with(scope, var, Ref::Item(0), elem_ty);
                    if let Some(idx) = index {
                        inner = scope_with(&inner, idx, Ref::Index(0), Ty::Number);
                    }
                    self.check_expr(key, &Expected::NumericOrString, "for key", &inner, comp);
                    self.check_nodes(body, &inner, comp);
                }
                Node::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    self.check_expr(subject, &Expected::OptionOf, "match subject", scope, comp);
                    let inner_ty = match infer(subject, scope, &self.types.shapes) {
                        Ok(Ty::Option(t)) => *t,
                        _ => Ty::Unknown,
                    };
                    let some_scope = scope_with(scope, &some.0, Ref::Bound(0), inner_ty);
                    self.check_nodes(&some.1, &some_scope, comp);
                    self.check_nodes(none, scope, comp);
                }
                Node::MatchArms {
                    subject,
                    outcome,
                    arms,
                    ..
                } => {
                    self.check_expr(subject, &Expected::Any, "match subject", scope, comp);
                    let subj_ty = infer(subject, scope, &self.types.shapes).ok();
                    for arm in arms {
                        let arm_scope = self.bind_match_arm_scope(
                            scope,
                            subj_ty.as_ref(),
                            outcome.as_deref(),
                            &arm.pattern,
                        );
                        self.check_nodes(&arm.body, &arm_scope, comp);
                    }
                }
                Node::Let {
                    name, value, body, ..
                } => {
                    self.check_expr(value, &Expected::Any, &format!("let {name}"), scope, comp);
                    let ty = infer(value, scope, &self.types.shapes).unwrap_or(Ty::Unknown);
                    let inner = scope_with(scope, name, Ref::Local(0), ty);
                    self.check_nodes(body, &inner, comp);
                }
                Node::WithStyle { attrs, body, .. } => {
                    for a in attrs {
                        self.check_expr(
                            &a.value,
                            &Expected::StyleValue,
                            &format!("with style {}", a.name),
                            scope,
                            comp,
                        );
                    }
                    self.check_nodes(body, scope, comp);
                }
                Node::Section {
                    attrs, when, body, ..
                } => {
                    for a in attrs {
                        self.check_expr(
                            &a.value,
                            &Expected::Any,
                            &format!("section {}", a.name),
                            scope,
                            comp,
                        );
                    }
                    if let Some(w) = when {
                        self.check_expr(w, &Expected::Ty(Ty::Bool), "section when", scope, comp);
                    }
                    self.check_nodes(body, scope, comp);
                }
                Node::Children { .. } | Node::Empty(_) | Node::Slot { .. } => {}
            }
        }
    }

    fn attr_expected(&self, tag: &str, attr: &str) -> Expected {
        if let Some(args) = self.types.shapes.view_event(tag, attr) {
            return Expected::ViewEvent(args.to_vec());
        }
        if payload::HANDLERS.contains(&attr) && attr != "resize" {
            return Expected::ActionFor {
                event: attr.to_string(),
                control: Some(tag.to_string()),
            };
        }
        if attr == "style" || self.types.shapes.style_attr.is_some_and(|f| f(attr)) {
            return Expected::StyleValue;
        }
        if matches!(
            attr,
            "disabled"
                | "checked"
                | "selected"
                | "open"
                | "hidden"
                | "virtualized"
                | "a11y-merge"
                | "aria-hidden"
                | "aria-selected"
                | "aria-expanded"
                | "aria-pressed"
                | "aria-disabled"
                | "aria-current"
                | "loop"
                | "muted"
                | "autoplay"
                | "controls"
        ) {
            return Expected::Ty(Ty::Bool);
        }
        if matches!(
            attr,
            "min" | "max" | "step" | "tabindex" | "columns" | "rows" | "line-clamp"
        ) || (attr == "value" && matches!(tag, "meter" | "progress"))
        {
            return Expected::Ty(Ty::Number);
        }
        Expected::Ty(Ty::String)
    }

    fn bind_match_arm_scope(
        &self,
        scope: &Scope,
        subj_ty: Option<&Ty>,
        outcome: Option<&OutcomeSubject>,
        pattern: &MatchPattern,
    ) -> Scope {
        let MatchPattern::Variant {
            variant, bindings, ..
        } = pattern
        else {
            return scope.clone();
        };
        if outcome.is_some() {
            let mut next = scope.clone();
            if let Some(b) = bindings.first().filter(|b| b.as_str() != "_") {
                let ty = match variant.as_str() {
                    "Ok" => subj_ty.cloned().unwrap_or(Ty::Unknown),
                    "Failed" => Ty::Record("Failure".to_string()),
                    _ => Ty::Unknown,
                };
                next = scope_with(&next, b, Ref::Bound(0), ty);
            }
            return next;
        }
        if let Some(Ty::TaggedEnum(enum_name)) = subj_ty {
            if let Some(variants) = self.types.shapes.tagged_enums.get(enum_name) {
                if let Some((_, fields)) = variants.iter().find(|(v, _)| v == variant) {
                    let mut next = scope.clone();
                    for (b, (_, fty)) in bindings.iter().zip(fields.iter()) {
                        if b != "_" {
                            next = scope_with(&next, b, Ref::Bound(0), fty.clone());
                        }
                    }
                    return next;
                }
            }
        }
        scope.clone()
    }

    fn check_pair(
        &mut self,
        a: &Expr,
        b: &Expr,
        context: &str,
        scope: &Scope,
        comp: Option<&Component>,
    ) {
        let ta = if matches!(a, Expr::Hole(_)) {
            None
        } else {
            infer(a, scope, &self.types.shapes)
                .ok()
                .filter(|t| !matches!(t, Ty::Unknown))
        };
        let tb = if matches!(b, Expr::Hole(_)) {
            None
        } else {
            infer(b, scope, &self.types.shapes)
                .ok()
                .filter(|t| !matches!(t, Ty::Unknown))
        };
        let exp_a = tb.map(Expected::Ty).unwrap_or(Expected::Any);
        let exp_b = ta.map(Expected::Ty).unwrap_or(Expected::Any);
        self.check_expr(a, &exp_a, context, scope, comp);
        self.check_expr(b, &exp_b, context, scope, comp);
    }

    fn check_expr(
        &mut self,
        expr: &Expr,
        expected: &Expected,
        context: &str,
        scope: &Scope,
        comp: Option<&Component>,
    ) {
        match expr {
            Expr::Hole(span) => {
                self.record(*span, expected, context, scope);
            }
            Expr::Typed(inner, ty_expr, _) => {
                let exp = self
                    .types
                    .shapes
                    .resolve(ty_expr)
                    .map(Expected::Ty)
                    .unwrap_or_else(|_| expected.clone());
                self.check_expr(inner, &exp, context, scope, comp);
            }
            Expr::Some(inner, _) => {
                let inner_exp = match expected.concrete_ty() {
                    Some(Ty::Option(t)) => Expected::Ty((**t).clone()),
                    _ => Expected::Any,
                };
                self.check_expr(inner, &inner_exp, context, scope, comp);
            }
            Expr::List(items, _) => {
                let elem_exp = match expected.concrete_ty() {
                    Some(Ty::List(t) | Ty::BoundedList(t, _)) => Expected::Ty((**t).clone()),
                    _ => items
                        .iter()
                        .filter(|e| !matches!(e, Expr::Hole(_)))
                        .find_map(|e| {
                            infer(e, scope, &self.types.shapes)
                                .ok()
                                .filter(|t| !matches!(t, Ty::Unknown))
                        })
                        .map(Expected::Ty)
                        .unwrap_or(Expected::Any),
                };
                for item in items {
                    self.check_expr(item, &elem_exp, "list element", scope, comp);
                }
            }
            Expr::Unary(op, inner, _) => {
                let inner_exp = match op {
                    UnOp::Neg => Expected::Ty(Ty::Number),
                    UnOp::Not => Expected::Ty(Ty::Bool),
                };
                self.check_expr(inner, &inner_exp, context, scope, comp);
            }
            Expr::Binary(op, a, b, _) => match op {
                BinOp::And | BinOp::Or => {
                    self.check_expr(a, &Expected::Ty(Ty::Bool), context, scope, comp);
                    self.check_expr(b, &Expected::Ty(Ty::Bool), context, scope, comp);
                }
                BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                    self.check_expr(a, &Expected::Ty(Ty::Number), context, scope, comp);
                    self.check_expr(b, &Expected::Ty(Ty::Number), context, scope, comp);
                }
                BinOp::Add => {
                    if let Some(t @ (Ty::Number | Ty::String)) = expected.concrete_ty() {
                        self.check_expr(a, &Expected::Ty(t.clone()), context, scope, comp);
                        self.check_expr(b, &Expected::Ty(t.clone()), context, scope, comp);
                    } else {
                        let ta = (!matches!(a.as_ref(), Expr::Hole(_)))
                            .then(|| infer(a, scope, &self.types.shapes).ok())
                            .flatten()
                            .filter(|t| !matches!(t, Ty::Unknown));
                        let tb = (!matches!(b.as_ref(), Expr::Hole(_)))
                            .then(|| infer(b, scope, &self.types.shapes).ok())
                            .flatten()
                            .filter(|t| !matches!(t, Ty::Unknown));
                        let exp_a = tb.map(Expected::Ty).unwrap_or(Expected::NumericOrString);
                        let exp_b = ta.map(Expected::Ty).unwrap_or(Expected::NumericOrString);
                        self.check_expr(a, &exp_a, context, scope, comp);
                        self.check_expr(b, &exp_b, context, scope, comp);
                    }
                }
                BinOp::Eq | BinOp::Ne => {
                    self.check_pair(a, b, context, scope, comp);
                }
                BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    let ta = (!matches!(a.as_ref(), Expr::Hole(_)))
                        .then(|| infer(a, scope, &self.types.shapes).ok())
                        .flatten()
                        .filter(|t| !matches!(t, Ty::Unknown));
                    let tb = (!matches!(b.as_ref(), Expr::Hole(_)))
                        .then(|| infer(b, scope, &self.types.shapes).ok())
                        .flatten()
                        .filter(|t| !matches!(t, Ty::Unknown));
                    let exp_a = tb.map(Expected::Ty).unwrap_or(Expected::NumericOrString);
                    let exp_b = ta.map(Expected::Ty).unwrap_or(Expected::NumericOrString);
                    self.check_expr(a, &exp_a, context, scope, comp);
                    self.check_expr(b, &exp_b, context, scope, comp);
                }
            },
            Expr::Ternary(cond, then, els, _) => {
                self.check_expr(cond, &Expected::Ty(Ty::Bool), "condition", scope, comp);
                if expected.concrete_ty().is_some() {
                    self.check_expr(then, expected, context, scope, comp);
                    self.check_expr(els, expected, context, scope, comp);
                } else {
                    self.check_pair(then, els, context, scope, comp);
                }
            }
            Expr::Let {
                name, value, body, ..
            } => {
                self.check_expr(value, &Expected::Any, &format!("let {name}"), scope, comp);
                let ty = infer(value, scope, &self.types.shapes).unwrap_or(Ty::Unknown);
                let inner = scope_with(scope, name, Ref::Local(0), ty);
                self.check_expr(body, expected, context, &inner, comp);
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                self.check_expr(subject, &Expected::OptionOf, "match subject", scope, comp);
                let inner_ty = match infer(subject, scope, &self.types.shapes) {
                    Ok(Ty::Option(t)) => *t,
                    _ => Ty::Unknown,
                };
                let some_scope = scope_with(scope, var, Ref::Bound(0), inner_ty);
                let arm_exp = if expected.concrete_ty().is_some() {
                    expected.clone()
                } else {
                    let ts = (!matches!(some.as_ref(), Expr::Hole(_)))
                        .then(|| infer(some, &some_scope, &self.types.shapes).ok())
                        .flatten()
                        .filter(|t| !matches!(t, Ty::Unknown));
                    let tn = (!matches!(none.as_ref(), Expr::Hole(_)))
                        .then(|| infer(none, scope, &self.types.shapes).ok())
                        .flatten()
                        .filter(|t| !matches!(t, Ty::Unknown));
                    ts.or(tn)
                        .map(Expected::Ty)
                        .unwrap_or_else(|| expected.clone())
                };
                self.check_expr(some, &arm_exp, context, &some_scope, comp);
                self.check_expr(none, &arm_exp, context, scope, comp);
            }
            Expr::EnumMatch {
                subject,
                outcome,
                arms,
                ..
            } => {
                self.check_expr(subject, &Expected::Any, "match subject", scope, comp);
                let subj_ty = infer(subject, scope, &self.types.shapes).ok();
                let arm_exp = if expected.concrete_ty().is_some() {
                    expected.clone()
                } else {
                    arms.iter()
                        .filter(|a| !matches!(a.body, Expr::Hole(_)))
                        .find_map(|a| {
                            let s = self.bind_match_arm_scope(
                                scope,
                                subj_ty.as_ref(),
                                outcome.as_deref(),
                                &a.pattern,
                            );
                            infer(&a.body, &s, &self.types.shapes)
                                .ok()
                                .filter(|t| !matches!(t, Ty::Unknown))
                        })
                        .map(Expected::Ty)
                        .unwrap_or_else(|| expected.clone())
                };
                for arm in arms {
                    let s = self.bind_match_arm_scope(
                        scope,
                        subj_ty.as_ref(),
                        outcome.as_deref(),
                        &arm.pattern,
                    );
                    self.check_expr(&arm.body, &arm_exp, context, &s, comp);
                }
            }
            Expr::Template(parts, _) => {
                for p in parts {
                    if let TemplatePart::Expr(e) = p {
                        self.check_expr(
                            e,
                            &Expected::NumericOrString,
                            "template interpolation",
                            scope,
                            comp,
                        );
                    }
                }
            }
            Expr::EnumVariant {
                enum_name,
                variant,
                args,
                ..
            } => {
                let fields = self
                    .types
                    .shapes
                    .tagged_enums
                    .get(enum_name)
                    .and_then(|vs| vs.iter().find(|(v, _)| v == variant))
                    .map(|(_, fs)| fs.as_slice())
                    .unwrap_or(&[]);
                for (i, arg) in args.iter().enumerate() {
                    let exp = fields
                        .get(i)
                        .map(|(_, t)| Expected::Ty(t.clone()))
                        .unwrap_or(Expected::Any);
                    self.check_expr(
                        arg,
                        &exp,
                        &format!("{enum_name}.{variant} arg"),
                        scope,
                        comp,
                    );
                }
            }
            Expr::Call(name, args, _) => {
                self.check_call_expr(name, args, expected, scope, comp);
            }
            Expr::RecordUpdate { base, fields, span } => {
                self.check_expr(base, expected, "record update base", scope, comp);
                let shape = match infer(base, scope, &self.types.shapes) {
                    Ok(Ty::Record(s)) => Some(s),
                    _ => self.types.shapes.record_update_shape(*span),
                };
                let shape_fields = shape.as_deref().and_then(|s| self.types.shapes.map.get(s));
                for arg in fields {
                    if let Expr::NamedArg(fname, val, _) = arg {
                        let exp = shape_fields
                            .and_then(|fs| fs.iter().find(|(n, _)| n == fname))
                            .map(|(_, t)| Expected::Ty(t.clone()))
                            .unwrap_or(Expected::Any);
                        let ctx = match &shape {
                            Some(s) => format!("{s}.{fname}"),
                            None => format!("with.{fname}"),
                        };
                        self.check_expr(val, &exp, &ctx, scope, comp);
                    }
                }
            }
            Expr::Member(obj, _, _) | Expr::OutcomeIs { subject: obj, .. } => {
                self.check_expr(obj, &Expected::Any, context, scope, comp);
            }
            Expr::NamedArg(_, val, _) | Expr::ParseId { expr: val, .. } => {
                self.check_expr(val, expected, context, scope, comp);
            }
            Expr::Arrow { body, .. } => {
                self.check_expr(body, expected, context, scope, comp);
            }
            Expr::Number(..)
            | Expr::Str(..)
            | Expr::Bool(..)
            | Expr::Ident(..)
            | Expr::None(..) => {}
        }
    }

    fn check_call_expr(
        &mut self,
        name: &str,
        args: &[Expr],
        expected: &Expected,
        scope: &Scope,
        comp: Option<&Component>,
    ) {
        // 1. Shape record constructor (positional, named, or copy-update).
        if let Some(fields) = self.types.shapes.map.get(name) {
            let has_named = args.iter().any(|a| matches!(a, Expr::NamedArg(..)));
            if has_named {
                for arg in args {
                    match arg {
                        Expr::NamedArg(fname, val, _) => {
                            let exp = fields
                                .iter()
                                .find(|(n, _)| n == fname)
                                .map(|(_, t)| Expected::Ty(t.clone()))
                                .unwrap_or(Expected::Any);
                            self.check_expr(val, &exp, &format!("{name}.{fname}"), scope, comp);
                        }
                        other => {
                            self.check_expr(
                                other,
                                &Expected::Ty(Ty::Record(name.to_string())),
                                &format!("{name} base"),
                                scope,
                                comp,
                            );
                        }
                    }
                }
            } else {
                for (i, arg) in args.iter().enumerate() {
                    let (fname, exp) = fields
                        .get(i)
                        .map(|(n, t)| (n.as_str(), Expected::Ty(t.clone())))
                        .unwrap_or(("arg", Expected::Any));
                    self.check_expr(arg, &exp, &format!("{name}.{fname}"), scope, comp);
                }
            }
            return;
        }

        // 2. Top-level `fn` call.
        if let Some((param_tys, _)) = self.types.shapes.fns.get(name) {
            for (i, arg) in args.iter().enumerate() {
                let exp = param_tys
                    .get(i)
                    .filter(|t| !matches!(t, Ty::Unknown))
                    .cloned()
                    .map(Expected::Ty)
                    .unwrap_or(Expected::Any);
                self.check_expr(arg, &exp, &format!("fn {name} arg"), scope, comp);
            }
            return;
        }

        // 3. Higher-order list callbacks (`map`, `filter`, `find`, `some`, `every`, `sortBy`).
        if matches!(
            name,
            "map" | "filter" | "find" | "some" | "every" | "sortBy"
        ) && args.len() >= 2
        {
            self.check_expr(
                &args[0],
                &Expected::ListOf,
                &format!("{name} list"),
                scope,
                comp,
            );
            let elem_ty = match infer(&args[0], scope, &self.types.shapes) {
                Ok(Ty::List(t) | Ty::BoundedList(t, _)) => *t,
                _ => Ty::Unknown,
            };
            if let Expr::Arrow { params, body, .. } = &args[1] {
                let mut cb_scope = scope.clone();
                if let Some(p0) = params.first() {
                    cb_scope = scope_with(&cb_scope, p0, Ref::Item(0), elem_ty);
                }
                if let Some(p1) = params.get(1) {
                    cb_scope = scope_with(&cb_scope, p1, Ref::Index(0), Ty::Number);
                }
                let cb_exp = match name {
                    "filter" | "find" | "some" | "every" => Expected::Ty(Ty::Bool),
                    "sortBy" => Expected::NumericOrString,
                    "map" => match expected.concrete_ty() {
                        Some(Ty::List(t) | Ty::BoundedList(t, _)) => Expected::Ty((**t).clone()),
                        _ => Expected::Any,
                    },
                    _ => Expected::Any,
                };
                self.check_expr(body, &cb_exp, &format!("{name} callback"), &cb_scope, comp);
            } else {
                self.check_expr(
                    &args[1],
                    &Expected::Any,
                    &format!("{name} callback"),
                    scope,
                    comp,
                );
            }
            for extra in &args[2..] {
                self.check_expr(
                    extra,
                    &Expected::Ty(Ty::String),
                    &format!("{name} arg"),
                    scope,
                    comp,
                );
            }
            return;
        }

        // 4. First-order stdlib functions with known parameter types.
        match name {
            "min" | "max" | "floor" | "ceil" | "round" | "toFixed" => {
                for arg in args {
                    self.check_expr(
                        arg,
                        &Expected::Ty(Ty::Number),
                        &format!("{name} arg"),
                        scope,
                        comp,
                    );
                }
                return;
            }
            "trim" | "toLowerCase" | "toUpperCase" | "parseNumber" | "startsWith" | "endsWith"
            | "split" | "replaceAll" => {
                for arg in args {
                    self.check_expr(
                        arg,
                        &Expected::Ty(Ty::String),
                        &format!("{name} arg"),
                        scope,
                        comp,
                    );
                }
                return;
            }
            "at" if args.len() == 2 => {
                self.check_expr(&args[0], &Expected::ListOf, "at list", scope, comp);
                self.check_expr(&args[1], &Expected::Ty(Ty::Number), "at index", scope, comp);
                return;
            }
            "includes" if args.len() == 2 => {
                let recv_exp = match infer(&args[1], scope, &self.types.shapes) {
                    Ok(t) if !matches!(t, Ty::Unknown) => {
                        if matches!(&args[0], Expr::Call(m, _, _) if m == "map") {
                            Expected::Ty(Ty::List(Box::new(t)))
                        } else {
                            Expected::Any
                        }
                    }
                    _ => Expected::Any,
                };
                self.check_expr(&args[0], &recv_exp, "includes receiver", scope, comp);
                let needle_exp = match infer(&args[0], scope, &self.types.shapes) {
                    Ok(Ty::List(t) | Ty::BoundedList(t, _)) => Expected::Ty(*t),
                    Ok(Ty::String) => Expected::Ty(Ty::String),
                    _ => Expected::Any,
                };
                self.check_expr(&args[1], &needle_exp, "includes value", scope, comp);
                return;
            }
            _ => {}
        }

        // 5. Component action / action prop call (e.g. handler `press=setAge(?)`).
        self.check_action_or_cmd_args(name, args, scope, comp);
    }

    fn check_action_or_cmd_args(
        &mut self,
        name: &str,
        args: &[Expr],
        scope: &Scope,
        comp: Option<&Component>,
    ) {
        let action_params: Option<Vec<Ty>> = match scope.lookup(name).map(|(_, t)| t.clone()) {
            Some(Ty::Action(Some(tys))) => Some(tys),
            _ => comp.and_then(|c| {
                let ci = self.file.components.iter().position(|x| x.name == c.name)?;
                let ai = c.actions.iter().position(|a| a.name == name)?;
                self.types.components.get(ci)?.actions.get(ai).cloned()
            }),
        };
        for (i, arg) in args.iter().enumerate() {
            let exp = action_params
                .as_ref()
                .and_then(|ps| ps.get(i))
                .filter(|t| !matches!(t, Ty::Unknown))
                .cloned()
                .map(Expected::Ty)
                .unwrap_or(Expected::Any);
            self.check_expr(arg, &exp, &format!("{name} arg"), scope, comp);
        }
    }
}

fn lookup_prop_expected(file: &File, types: &Types, comp_name: &str, prop_name: &str) -> Expected {
    file.components
        .iter()
        .enumerate()
        .find(|(_, c)| c.name == comp_name)
        .and_then(|(ci, c)| {
            let pi = c.props.iter().position(|p| p.name == prop_name)?;
            types.components.get(ci)?.props.get(pi).cloned()
        })
        .filter(|t| !matches!(t, Ty::Unknown))
        .map(Expected::Ty)
        .unwrap_or(Expected::Any)
}

fn scope_with(scope: &Scope, name: &str, r: Ref, ty: Ty) -> Scope {
    let mut next = scope.clone();
    next.push(vec![(name.to_string(), r, ty)]);
    next
}

fn collect_scope_and_candidates(
    scope: &Scope,
    expected: &Expected,
) -> (Vec<(String, String)>, Vec<String>) {
    // Walk innermost to outermost so inner binders (`for`/`match`/`let`) shadow outer names.
    let mut seen = BTreeSet::new();
    let mut entries: Vec<(String, Ref, Ty)> = Vec::new();
    for frame in scope.frames.iter().rev() {
        for (name, r, ty) in &frame.names {
            if name.contains('#') || name.contains('@') || name.starts_with("__") {
                continue;
            }
            if seen.insert(name.clone()) {
                entries.push((name.clone(), *r, ty.clone()));
            }
        }
    }

    let in_scope: Vec<(String, String)> = entries
        .iter()
        .map(|(n, _, t)| (n.clone(), t.to_string()))
        .collect();

    let mut candidates = Vec::new();
    for (name, r, ty) in &entries {
        let matches = match expected {
            Expected::ViewNode => false,
            Expected::ViewEvent(args) => match (r, ty) {
                (Ref::Action(_) | Ref::Prop(_), Ty::Action(Some(params))) => {
                    crate::native_view::check_handler(params, args).is_ok()
                }
                (Ref::Action(_) | Ref::Prop(_), Ty::Action(None)) => true,
                _ => false,
            },
            Expected::ActionFor { event, .. } => match (r, ty) {
                (Ref::Action(_) | Ref::Prop(_), Ty::Action(Some(params))) => {
                    payload::handler_accepts(event, 0, params)
                }
                (Ref::Action(_) | Ref::Prop(_), Ty::Action(None)) => true,
                _ => false,
            },
            Expected::Ty(Ty::Action(exp_params)) => match (r, ty) {
                (Ref::Action(_) | Ref::Prop(_), Ty::Action(got_params)) => {
                    match (exp_params, got_params) {
                        (Some(ep), Some(gp)) => {
                            ep.len() == gp.len()
                                && ep.iter().zip(gp.iter()).all(|(a, b)| a.unify(b).is_some())
                        }
                        _ => true,
                    }
                }
                _ => false,
            },
            Expected::Ty(target) => {
                !matches!(ty, Ty::Unknown | Ty::Action(_)) && ty.unify(target).is_some()
            }
            Expected::NumericOrString => {
                matches!(ty, Ty::Number | Ty::String | Ty::Enum(_))
            }
            Expected::ListOf => matches!(ty, Ty::List(_) | Ty::BoundedList(_, _)),
            Expected::OptionOf => matches!(ty, Ty::Option(_)),
            Expected::StyleValue => matches!(ty, Ty::String | Ty::Number | Ty::Enum(_)),
            Expected::Any => !matches!(ty, Ty::Unknown | Ty::Action(_)),
        };
        if matches {
            candidates.push(name.clone());
        }
    }

    (in_scope, candidates)
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut start = 0usize;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => in_str = !in_str,
            b'<' | b'(' | b'[' if !in_str => depth += 1,
            b'>' | b')' | b']' if !in_str => depth = depth.saturating_sub(1),
            b',' if !in_str && depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}
