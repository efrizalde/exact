//! Analysis: what the types do not say.
//!
//! @ref LLP 1004 D2 (effect signatures, region structure)
//! / LLP 1035.005.000 D1 (an action's effects are inferred from its body)
//!
//! After types, a program can still be wrong in ways an implementer would
//! otherwise discover at runtime: a handler naming an action that does not
//! exist or with the wrong number of curried arguments, a `task` ticking an
//! unknown action, or a mutation's `then` sending that mutation. Every
//! rejection carries a stable id and a span.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod arity;
pub mod footprint;
mod gates;
mod properties;
pub use footprint::{
    check_locality, check_only_writes, compute_footprints, expr_read_slots, ActionFootprint,
    EffectFootprint, FrameVerdict, Locality, ProgramFootprints,
};
pub use properties::check_properties;
mod suggestions;
pub use suggestions::{check_suggestions, SuggestionCheck};
mod rereads;
mod sends;
mod shortcuts;
mod vnext;

pub use shortcuts::{
    check_shortcut_keys, check_windows_shortcuts, chord_codes, declares_shortcuts,
};

pub use contract_types::{
    handler_accepts, handler_arity, handler_arity_message, handler_payload, is_handler, HANDLERS,
};

use contract_syntax::{Component, Expr, File, Node, Span};
use contract_types::{Checked, Ref, Scope, Shapes, Ty};
use std::collections::{BTreeMap, BTreeSet};

/// Another authored location needed to understand a rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Related {
    /// Original source identity and token range.
    pub span: Span,
    /// Why this location is relevant.
    pub note: String,
}

/// A typed rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyzeError {
    /// Stable id.
    pub id: &'static str,
    /// What went wrong.
    pub message: String,
    /// Where.
    pub span: Span,
    /// Other declarations or bindings involved in this rejection.
    pub related: Vec<Related>,
}

impl std::fmt::Display for AnalyzeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} [{}] {}", self.span, self.id, self.message)?;
        for related in &self.related {
            write!(f, "\n  {}: {}", related.span, related.note)?;
        }
        Ok(())
    }
}

fn err<T>(id: &'static str, message: impl Into<String>, span: Span) -> Result<T, AnalyzeError> {
    Err(AnalyzeError {
        id,
        message: message.into(),
        span,
        related: Vec::new(),
    })
}

/// Check surface calls against an emitted module interface, before imports merge
/// so each refusal still belongs to its source file. No module is constructed.
/// Every call is checked: one finding never hides another, or another pass's.
pub fn check_surface_arguments(
    file: &File,
    declared: &BTreeMap<String, Vec<String>>,
) -> Result<(), Vec<AnalyzeError>> {
    fn finding(message: String, span: Span) -> AnalyzeError {
        AnalyzeError {
            id: "analyze-surface-arguments",
            message,
            span,
            related: Vec::new(),
        }
    }
    fn walk(nodes: &[Node], declared: &BTreeMap<String, Vec<String>>, out: &mut Vec<AnalyzeError>) {
        for node in Node::walk(nodes) {
            let Node::Element { tag, attrs, .. } = node else {
                continue;
            };
            for attr in attrs
                .iter()
                .filter(|a| tag == "canvas" && a.name == "surface")
            {
                let Expr::Call(name, args, span) = &attr.value else {
                    continue;
                };
                let Some(fields) = declared.get(name) else {
                    out.push(finding(format!("unknown surface `{name}`"), *span));
                    continue;
                };
                for arg in args {
                    if let Expr::NamedArg(field, _, span) = arg {
                        if !fields.contains(field) {
                            out.push(finding(
                                        format!("unknown surface argument `{field}` for `{name}`; the game declares: {} (.shells/surfaces.json, from its last GPU build)", fields.join(", ")),
                                        *span,
                                    ));
                        }
                    }
                }
                if !args.iter().any(|a| matches!(a, Expr::NamedArg(..)))
                    && args.len() > fields.len()
                {
                    out.push(finding(
                        format!(
                            "surface `{name}` expected at most {} arguments ({}), got {}",
                            fields.len(),
                            fields.join(", "),
                            args.len()
                        ),
                        *span,
                    ));
                }
            }
        }
    }
    let mut out = Vec::new();
    for component in &file.components {
        walk(&component.view, declared, &mut out);
    }
    if out.is_empty() {
        Ok(())
    } else {
        Err(out)
    }
}

/// What analysis established beyond the types. Every rule analysis checks
/// is a rejection or nothing, so this carries no data yet.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Analysis {}

/// Check before merging `use` files so imported declarations cannot claim
/// the app's root slot. @ref LLP 1038 D2/D3.
pub fn check_routes_root(file: &File, root_file: bool) -> Result<(), AnalyzeError> {
    if let Some(routes) = &file.routes {
        if !root_file || file.components.is_empty() {
            return err(
                "analyze-routes-not-root",
                "`routes` belongs to the app's root file",
                routes.span,
            );
        }
    }
    // @ref LLP 1095 D4 — the theme is the app's, declared once at its root;
    // a package's own tokens wait on LLP 1121 D11.
    if let Some(theme) = &file.theme {
        if !root_file {
            return err(
                "analyze-theme-not-root",
                "`theme` belongs to the app's root file: a package's views use the app's names",
                theme.span,
            );
        }
    }
    if let Some(app) = file.app_decl() {
        if !root_file {
            return err(
                "analyze-app-not-root",
                "`app ... uses [...]` belongs to the app's root file",
                app.span,
            );
        }
    }
    Ok(())
}

/// `analyze-read-after-assign` (@ref LLP 1116.003 D6, LLP 1089 D3, LLP
/// 1035.005.002 C2): each read of a state or mutation slot that its action
/// assigned before it on a path to it, in the action's own body or behind a
/// call, including transitive derive dependencies. These are compile errors.
pub fn read_after_assign(checked: &Checked<'_>) -> Vec<AnalyzeError> {
    rereads::check(checked.file, &checked.expanded)
}

/// `analyze-send-assigned` (@ref LLP 1035.005.002 C1): each action that both
/// sends a newest-wins mutation and assigns it on one path, in either order.
/// Lowering reports them as warnings.
pub fn send_assigned(checked: &Checked<'_>) -> Vec<AnalyzeError> {
    sends::send_assigned(&checked.expanded.root)
}

/// The analyzer's remaining warnings: a send and an assignment of one
/// mutation on the same path. Read-after-write findings are refusals.
pub fn warnings(checked: &Checked<'_>) -> Vec<AnalyzeError> {
    send_assigned(checked)
}

/// Analyze the authored file using its type-checked expansion.
pub fn check(checked: &Checked<'_>) -> Result<Analysis, AnalyzeError> {
    check_all(checked).map_err(|mut all| all.swap_remove(0))
}

/// Every independent refusal: each component's actions, tasks and view are
/// checked whatever the others found.
pub fn check_all(checked: &Checked<'_>) -> Result<Analysis, Vec<AnalyzeError>> {
    let Checked {
        file,
        types,
        expanded,
    } = checked;
    let mut errors = Vec::new();
    if let Err(e) = check_routes_root(file, true) {
        errors.push(e);
    }
    vnext::check_capabilities(file, &expanded.root, &mut errors);
    let Some(root) = file.components.first() else {
        return Err(vec![AnalyzeError {
            id: "analyze-no-component",
            message: "a file needs a component".into(),
            span: Span::point(1, 1),
            related: Vec::new(),
        }]);
    };
    if !root.props.is_empty() {
        // A helper written above the root becomes the root (LLP 1156.002 D9).
        let below = if file.components.len() > 1 {
            format!(
                "; if `{}` is a helper, move it below the component the app starts from",
                root.name
            )
        } else {
            String::new()
        };
        errors.push(AnalyzeError {
            id: "analyze-root-props",
            message: format!("the root component (the first in the file) takes no props{below}"),
            span: root.span,
            related: Vec::new(),
        });
    }
    // A child may own `state`, `derive`, `action` (LLP 1017 P4c), and its
    // instance's own `resource`s and `mutation`s (LLP 1191 S4b); that it
    // owns no `task` or host-owned source is the type pass's refusal
    // (`type-child-resource`), made before its view is checked.
    for (ci, c) in file.components.iter().enumerate() {
        let ct = &types.components[ci];
        let scoped = if ci == 0 { &expanded.root } else { c };
        let scope = types.component_scope(scoped, ct);
        errors.extend(check_tasks(c));
        // The root's actions with every call expanded: a caller's sends and
        // writes and its callees' are one commit (LLP 1088 D8, LLP 1089 D3,
        // D5, D6).
        errors.extend(check_mutation_continuations(scoped));
        errors.extend(sends::check(scoped));
        if ci == 0 {
            errors.extend(gates::check(scoped, &file.fns));
        }
        let view = View {
            file,
            actions: scoped,
            shapes: &types.shapes,
        };
        errors.extend(check_view(&c.view, &scope, &view));
    }
    errors.extend(check_controls(&expanded.root.view, false).err());
    errors.extend(arity::check(file, types, &expanded.root).err());
    errors.extend(read_after_assign(checked));
    if errors.is_empty() {
        Ok(Analysis {})
    } else {
        Err(errors)
    }
}

/// A synchronous request error can arm another turn at the same clock.
fn check_mutation_continuations(c: &Component) -> Vec<AnalyzeError> {
    let mut errors = Vec::new();
    for m in &c.mutations {
        for (name, span) in m.continuations() {
            let failed = m.failed.as_ref().is_some_and(|(n, _)| n == name);
            let Some(a) = c.actions.iter().find(|a| &a.name == name) else {
                errors.push(AnalyzeError {
                    id: "analyze-unknown-action",
                    message: format!("`{name}` is not an action"),
                    span: *span,
                    related: Vec::new(),
                });
                continue;
            };
            if !failed && !a.params.is_empty() {
                errors.push(AnalyzeError {
                    id: "analyze-handler-arity",
                    message: format!(
                        "`{}` takes {} parameter(s); an answer passes none (read it from `{}`)",
                        a.name,
                        a.params.len(),
                        m.name
                    ),
                    span: *span,
                    related: Vec::new(),
                });
                continue;
            }
            let Some(send) = a
                .effects()
                .into_iter()
                .find(|e| e.send && e.target == m.name)
            else {
                continue;
            };
            let through = match send.call {
                Some((callee, call)) => format!(
                    " (it calls `{}` at line {}, which sends it)",
                    contract_syntax::inline::calls::shown(callee),
                    call.line
                ),
                None => String::new(),
            };
            let message = if failed {
                format!("The failure handler for `{}` cannot send it again{through}. Retry from a separate action after user input", m.name)
            } else {
                format!(
                    "`{}` cannot send `{}`{through}: it runs when that mutation answers. To repeat while a condition holds, declare a root task: `task NAME when COND`, with `every(ms, action)` on the next indented line",
                    a.name, m.name
                )
            };
            errors.push(AnalyzeError {
                id: "analyze-then-self-send",
                message,
                span: send.span,
                related: Vec::new(),
            });
        }
    }
    errors
}

fn check_tasks(c: &Component) -> Vec<AnalyzeError> {
    let mut errors = Vec::new();
    // A task's action, and a sequence's `ended=` (LLP 1125 D2): each runs
    // as a timer does, with no arguments.
    let ended = c.sequences.iter().filter_map(|q| q.ended.as_ref());
    for (name, span) in c
        .tasks
        .iter()
        .map(|t| (&t.timer.1, t.timer.2))
        .chain(ended.map(|(n, s)| (n, *s)))
    {
        let result = (|| -> Result<(), AnalyzeError> {
            let Some(a) = c.actions.iter().find(|a| &a.name == name) else {
                return err(
                    "analyze-unknown-action",
                    format!("`{name}` is not an action"),
                    span,
                );
            };
            if !a.params.is_empty() {
                return err(
                    "analyze-handler-arity",
                    format!(
                        "`{}` takes {} parameter(s); a timer passes none",
                        a.name,
                        a.params.len()
                    ),
                    span,
                );
            }
            Ok(())
        })();
        errors.extend(result.err());
    }
    errors
}

/// What the view check reads besides the scope: the file's components, the
/// component whose actions the scope's `Ref::Action`s index, and the shapes.
struct View<'a> {
    file: &'a File,
    actions: &'a Component,
    shapes: &'a Shapes,
}

fn check_view(nodes: &[Node], scope: &Scope, view: &View<'_>) -> Vec<AnalyzeError> {
    let mut errors = Vec::new();
    for n in nodes {
        check_node(n, scope, view, &mut errors);
    }
    errors
}

fn check_node(n: &Node, scope: &Scope, view: &View<'_>, errors: &mut Vec<AnalyzeError>) {
    let file = view.file;
    let result = (|| -> Result<(), AnalyzeError> {
        match n {
            Node::Children { .. } => {}
            Node::Element {
                tag,
                attrs,
                children,
                ..
            } => {
                let control = contract_syntax::payload_control(tag, attrs);
                for a in attrs {
                    if view.shapes.is_host_handler(tag, a) {
                        errors.extend(check_handler(&a.name, &a.value, scope, a.span, control, view).map_err(
                            |mut e| {
                                // A hyphenated tag is a native module's (LLP 1024 D1): an
                                // event's name there is the box's handler, never a prop.
                                if tag.contains('-') && matches!(e.id, "analyze-handler-shape" | "analyze-unknown-action") {
                                    e.message.push_str(&format!("; on `{tag}` `{}` is an event, so give the module prop another name", a.name));
                                }
                                if matches!(a.name.as_str(), "key" | "keydown")
                                    && matches!(e.id, "analyze-handler-shape" | "analyze-unknown-action")
                                    && !matches!(a.value, Expr::Ternary(..))
                                {
                                    e.message.push_str(". Put a list key on the `for` clause. On an element, `keydown` takes a keyboard action.");
                                }
                                e
                            },
                        ).err());
                    }
                }
                errors.extend(check_view(children, scope, view));
            }
            Node::Use {
                name,
                args,
                children,
                span,
            } => {
                errors.extend(check_view(children, scope, view));
                if !file.components.iter().any(|x| &x.name == name) {
                    return err(
                        "analyze-unknown-component",
                        file.unknown_component_message(name),
                        *span,
                    );
                }
                let mut seen = BTreeSet::new();
                for a in args {
                    if !seen.insert(a.name.clone()) {
                        return err(
                            "analyze-duplicate-arg",
                            format!("`{}` given twice", a.name),
                            a.span,
                        );
                    }
                }
            }
            Node::When {
                then, otherwise, ..
            } => {
                errors.extend(check_view(then, scope, view));
                errors.extend(check_view(otherwise, scope, view));
            }
            Node::Each {
                var,
                index,
                list,
                body,
                ..
            } => {
                let t = contract_types::infer(list, scope, view.shapes).ok();
                let item = match t {
                    Some(Ty::List(item) | Ty::BoundedList(item, _)) => *item,
                    _ => Ty::Unknown,
                };
                let mut inner = scope.clone();
                inner.push_each(var, index.as_deref(), item);
                errors.extend(check_view(body, &inner, view));
            }
            Node::Match { some, none, .. } => {
                let mut inner = scope.clone();
                inner.push_region(Some((some.0.clone(), Ref::Bound(0), Ty::Unknown)));
                errors.extend(check_view(&some.1, &inner, view));
                let mut none_scope = scope.clone();
                none_scope.push_region(None);
                errors.extend(check_view(none, &none_scope, view));
            }
            Node::MatchArms { arms, .. } => {
                for arm in arms {
                    let mut inner = scope.clone();
                    inner.push_region(None);
                    let binds: Vec<_> = arm
                        .pattern
                        .bindings()
                        .iter()
                        .filter(|b| b.as_str() != "_")
                        .enumerate()
                        .map(|(i, b)| (b.clone(), Ref::Local(i as u32), Ty::Unknown))
                        .collect();
                    if !binds.is_empty() {
                        inner.push(binds);
                    }
                    errors.extend(check_view(&arm.body, &inner, view));
                }
            }
            Node::Let {
                name, value, body, ..
            } => {
                let ty = contract_types::infer(value, scope, view.shapes).unwrap_or(Ty::Unknown);
                let mut inner = scope.clone();
                inner.push(vec![(name.clone(), Ref::Local(0), ty)]);
                errors.extend(check_view(body, &inner, view));
            }
            Node::WithStyle { body, .. } | Node::Section { body, .. } => {
                errors.extend(check_view(body, scope, view));
            }
            Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {}
        }
        Ok(())
    })();
    errors.extend(result.err());
}

fn check_handler(
    attr: &str,
    value: &Expr,
    scope: &Scope,
    span: Span,
    control: Option<&str>,
    view: &View<'_>,
) -> Result<(), AnalyzeError> {
    let (name, args) = match value {
        Expr::Ident(n, _) => (n.as_str(), &[][..]),
        Expr::Call(n, args, _) => (n.as_str(), args.as_slice()),
        // A handler chosen by a condition is one action that chooses (LLP 1156.002 D8).
        Expr::Ternary(..) => {
            return err(
                "analyze-handler-shape",
                format!("`{attr}=` needs an action name or `action(args)`, not a condition: write one action that chooses, `action pick {{ if cond {{ a() }} else {{ b() }} }}`, and `{attr}=pick`"),
                span,
            )
        }
        _ => {
            return err(
                "analyze-handler-shape",
                format!("`{attr}=` needs an action name or `action(args)`"),
                span,
            )
        }
    };
    let Some((r, t)) = scope.lookup(name) else {
        return err(
            "analyze-unknown-action",
            format!("`{name}` is not an action"),
            span,
        );
    };
    let Ty::Action(params) = t else {
        return err(
            "analyze-unknown-action",
            format!("`{name}` is not an action"),
            span,
        );
    };
    if !matches!(r, Ref::Action(_) | Ref::Prop(_)) {
        return err(
            "analyze-unknown-action",
            format!("`{name}` is not an action"),
            span,
        );
    }
    let given = args.len();
    // A prop of bare `action` type has unknown arity; only a real action is checked.
    if let Ref::Action(index) = r {
        let params = params.as_deref().unwrap_or(&[]);
        let checked_attr = contract_syntax::typed_event(attr, control);
        let valid = handler_accepts(checked_attr, given, params);
        if !valid {
            let declared = view.actions.actions.get(index as usize);
            let params: Vec<(String, Ty)> = declared
                .map(|a| {
                    a.params
                        .iter()
                        .map(|p| p.name.clone())
                        .zip(params.iter().cloned())
                        .collect()
                })
                .unwrap_or_default();
            let arg_types: Vec<Option<Ty>> = args
                .iter()
                .map(|a| contract_types::infer(a, scope, view.shapes).ok())
                .collect();
            return err(
                "analyze-handler-arity",
                handler_arity_message(attr, control, name, args, &params, &arg_types),
                span,
            );
        }
        // Then optionally its `ReorderEvent` (LLP 1094 D2), which
        // `handler_accepts` holds to its type.
        if attr == "reorderdrop"
            && params[given..]
                .get(..2)
                .is_none_or(|p| p != [Ty::String, Ty::Option(Box::new(Ty::String))])
        {
            return err(
                "analyze-handler-type",
                "`reorderdrop` supplies string and option<string>, then optionally a `ReorderEvent`",
                span,
            );
        }
        if matches!(
            attr,
            "pan"
                | "panrelease"
                | "detentrelease"
                | "heightrelease"
                | "transformgeometry"
                | "transformrelease"
        ) && params[given..].iter().any(|ty| *ty != Ty::Number)
        {
            return err(
                "analyze-handler-type",
                format!("`{attr}` supplies only numeric payload parameters"),
                span,
            );
        }
    }
    Ok(())
}

// Check the expanded tree: a component can supply a canvas's controls.
fn check_controls(nodes: &[Node], in_canvas: bool) -> Result<(), AnalyzeError> {
    for node in nodes {
        match node {
            Node::Element {
                tag,
                attrs,
                children,
                ..
            } => {
                for attr in attrs.iter().filter(|a| a.name == "action") {
                    if !in_canvas || tag != "button" {
                        return err(
                            "analyze-control-parent",
                            "`action` requires a button inside a canvas",
                            attr.span,
                        );
                    }
                }
                check_controls(children, in_canvas || tag == "canvas")?;
            }
            node => {
                for list in node.child_lists() {
                    check_controls(list, in_canvas)?;
                }
            }
        }
    }
    Ok(())
}

/// Advice for reactive resource arguments that depend on the frame clock.
/// State stops the dependency walk: an action samples it once, rather than every frame.
/// @ref LLP 1086 D12 — resource freshness diagnostics.
pub fn resource_clock_warnings(file: &File) -> Vec<AnalyzeError> {
    fn live(expr: &Expr, names: &dyn Fn(&str) -> bool) -> bool {
        match expr {
            Expr::Call(name, _, _) if name == "performanceNow" || names(name) => true,
            Expr::Ident(name, _) => names(name),
            // A `let`'s name is live exactly when its value is.
            Expr::Let {
                name, value, body, ..
            } => {
                let value = live(value, names);
                live(body, &|n| if n == name { value } else { names(n) })
            }
            _ => expr
                .scoped_operands()
                .any(|(e, binds)| live(e, &|name| !binds.contains(name) && names(name))),
        }
    }
    let mut functions = BTreeMap::new();
    // Forward references can need one round per declaration; stop once they settle.
    for _ in 0..=file.fns.len() {
        let mut changed = false;
        for f in &file.fns {
            let value = live(&f.body, &|name| {
                !f.params.iter().any(|p| p.name == name) && functions.get(name) == Some(&true)
            });
            changed |= functions.insert(f.name.clone(), value).unwrap_or(false) != value;
        }
        if !changed {
            break;
        }
    }
    let mut out = Vec::new();
    for c in &file.components {
        let mut scope = functions.clone();
        for binding in &c.states {
            scope.insert(binding.name.clone(), false);
        }
        for _ in 0..=c.derives.len() {
            let mut changed = false;
            for binding in &c.derives {
                let value = live(&binding.expr, &|name| scope.get(name) == Some(&true));
                changed |= scope.insert(binding.name.clone(), value).unwrap_or(false) != value;
            }
            if !changed {
                break;
            }
        }
        for r in &c.resources {
            if r.args
                .iter()
                .any(|e| live(e, &|name| scope.get(name) == Some(&true)))
            {
                out.push(AnalyzeError { id: "analyze-resource-clock", span: r.span, related: Vec::new(),
                    message: format!("resource `{}`: performanceNow() changes its arguments every frame and re-requests data; sample the clock into state in an action, then pass that state (or refresh on one shared timer)", r.name) });
            }
        }
    }
    out
}
